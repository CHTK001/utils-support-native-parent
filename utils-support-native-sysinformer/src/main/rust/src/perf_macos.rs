//! macOS 平台 `perf.snapshot` 实现：`sysctl` / `vm_stat` / `top` / `diskutil` / `ioreg` /
//! `system_profiler` / `pmset` 等系统自带命令 + sysinfo（CPU 每核使用率）。
//!
//! 受 SIP 与 AppleSMC 私有限制，部分硬件读数（CPU 温度/功耗）仅 root 下经 `powermetrics` 尝试，
//! 取不到保持 `None`；口径与 Linux/Windows 一致，不填 0 冒充。

use crate::perf::*;

fn sysctl(key: &str) -> Option<String> {
    cmd_output("/usr/sbin/sysctl", &["-n", key])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn sysctl_u64(key: &str) -> Option<u64> {
    sysctl(key).and_then(|s| s.parse().ok())
}

/// 十进制文本 → 十六进制文本（`0x` 前缀）。
fn hex_text(s: &str) -> String {
    match s.trim().parse::<u64>() {
        Ok(n) => format!("0x{n:X}"),
        Err(_) => s.trim().to_string(),
    }
}

/// 把 `2048.00M` / `1.50G` / `512K` 这类容量文本转成字节。
fn size_text_bytes(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches('.').trim();
    let (num, mult) = if let Some(v) = t.strip_suffix('G') {
        (v, 1024.0 * 1024.0 * 1024.0)
    } else if let Some(v) = t.strip_suffix('M') {
        (v, 1024.0 * 1024.0)
    } else if let Some(v) = t.strip_suffix('K') {
        (v, 1024.0)
    } else if let Some(v) = t.strip_suffix('B') {
        (v, 1.0)
    } else {
        (t, 1.0)
    };
    num.trim().parse::<f64>().ok().map(|x| (x * mult) as u64)
}

/// 运行一条命令并转成 plist（解析失败返回 None）。
fn plist_of(prog: &str, args: &[&str]) -> Option<plist::Value> {
    let out = std::process::Command::new(prog).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    plist::Value::from_reader_xml(out.stdout.as_slice()).ok()
}

/* ==================== CPU ==================== */

fn fill_cpu(snap: &mut PerfSnapshot) {
    let mut cpu = Cpu::default();
    let brand = sysctl("machdep.cpu.brand_string");
    let vendor = sysctl("machdep.cpu.vendor").or_else(|| {
        brand
            .as_ref()
            .filter(|b| b.to_ascii_lowercase().contains("apple"))
            .map(|_| "Apple".to_string())
    });
    cpu.vendor = vendor;
    if let Some(f) = sysctl("machdep.cpu.family") {
        cpu.family = Some(hex_text(&f));
    }
    if let Some(m) = sysctl("machdep.cpu.model") {
        cpu.model = Some(hex_text(&m));
    }
    cpu.stepping = sysctl("machdep.cpu.stepping");
    // 微码：Intel Mac 的 sysctl 可能不暴露该键，取不到保持 None
    cpu.microcode = sysctl("machdep.cpu.microcode_version").map(|v| hex_text(&v));
    cpu.sockets = Some(sysctl_u64("hw.packages").unwrap_or(1) as i64);
    cpu.physical_cores = sysctl_u64("hw.physicalcpu").map(|v| v as i64);
    cpu.logical_cores = sysctl_u64("hw.logicalcpu").map(|v| v as i64);
    // 频率：Intel Mac 有 hw.cpufrequency；Apple Silicon 无此键
    cpu.base_mhz = sysctl_u64("hw.cpufrequency").map(|hz| round1(hz as f64 / 1_000_000.0));
    cpu.max_freq_mhz = sysctl_u64("hw.cpufrequency_max").map(|hz| round1(hz as f64 / 1_000_000.0));
    cpu.current_mhz = cpu.base_mhz;
    cpu.avg_freq_mhz = cpu.base_mhz;
    let l1i = sysctl_u64("hw.l1icachesize").unwrap_or(0);
    let l1d = sysctl_u64("hw.l1dcachesize").unwrap_or(0);
    if l1i + l1d > 0 {
        cpu.l1_kb = Some(((l1i + l1d) / 1024) as i64);
    }
    cpu.l2_kb = sysctl_u64("hw.l2cachesize").filter(|v| *v > 0).map(|v| (v / 1024) as i64);
    cpu.l3_kb = sysctl_u64("hw.l3cachesize").filter(|v| *v > 0).map(|v| (v / 1024) as i64);
    cpu.virtualization = sysctl("kern.hv_support").map(|v| v == "1");
    // 指令集特性（Intel: machdep.cpu.features / leaf7_features；Apple Silicon 可能缺省）
    let mut sets: Vec<String> = Vec::new();
    for key in ["machdep.cpu.features", "machdep.cpu.leaf7_features"] {
        if let Some(v) = sysctl(key) {
            for f in v.split_whitespace() {
                let name = f.to_ascii_lowercase().replace('.', "_");
                if !name.is_empty() && !sets.iter().any(|x| x == &name) {
                    sets.push(name);
                }
            }
        }
    }
    cpu.instruction_sets = sets;

    // 使用率 / 每核使用率：sysinfo（macOS 走 host_processor_info，与系统监视器一致）
    let (cores, summary) = crate::common::cpu_all();
    for c in &cores {
        cpu.core_usage.push(round1(c.usage.clamp(0.0, 100.0) as f64));
    }
    if cpu.logical_cores.is_none() && !cores.is_empty() {
        cpu.logical_cores = Some(cores.len() as i64);
    }
    if cpu.physical_cores.is_none() {
        cpu.physical_cores = cpu.logical_cores;
    }
    // 内核态占比：top 第二采样段的 "CPU usage: x% user, y% sys, z% idle"
    if let Some(text) = cmd_output("/usr/bin/top", &["-l", "2", "-n", "0", "-s", "1"]) {
        let line = text.lines().filter(|l| l.contains("CPU usage:")).last();
        if let Some(line) = line {
            let after = line.split("CPU usage:").nth(1).unwrap_or("");
            for part in after.split(',') {
                let p = part.trim();
                if let Some(v) = p.strip_suffix("% sys") {
                    cpu.kernel_percent = v.trim().parse::<f64>().ok().map(round1);
                }
            }
        }
    }

    // 功耗 / 温度：仅 root 下尝试 powermetrics（AppleSMC 私有，不保证可用）
    #[cfg(unix)]
    unsafe {
        if libc::geteuid() == 0 && which("powermetrics") {
            if let Some(text) = cmd_output(
                "/usr/bin/powermetrics",
                &["-n", "1", "-i", "200", "--samplers", "smc,cpu_power"],
            ) {
                for line in text.lines() {
                    let t = line.trim();
                    if let Some(v) = t.strip_prefix("CPU die temperature:") {
                        let num: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                        if let Ok(c) = num.parse::<f64>() {
                            cpu.temperature_c = Some(round1(c));
                        }
                    } else if let Some(v) = t.strip_prefix("CPU Power:") {
                        let num: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                        if let Ok(mw) = num.parse::<f64>() {
                            cpu.power_w = Some(round1(mw / 1000.0));
                        }
                    }
                }
            }
        }
    }
    let _ = summary;
    snap.cpu = Some(cpu);
}

/* ==================== 内存 ==================== */

/// 解析 `vm_stat` 输出：返回 (页大小, 键 → 页数)。
fn parse_vm_stat(text: &str) -> (u64, std::collections::HashMap<String, u64>) {
    let mut page = sysctl_u64("hw.pagesize").unwrap_or(4096);
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        if line.contains("page size of") {
            if let Some(pos) = line.find("page size of") {
                let rest = &line[pos + "page size of".len()..];
                let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = digits.parse::<u64>() {
                    page = v;
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let num: String = v.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = num.parse::<u64>() {
                map.insert(k.trim().to_string(), n);
            }
        }
    }
    (page, map)
}

fn fill_memory(snap: &mut PerfSnapshot) {
    let total = sysctl_u64("hw.memsize");
    let Some(vm_text) = cmd_output("/usr/bin/vm_stat", &[]) else {
        if let Some(t) = total {
            let mut m = Memory::default();
            m.total_bytes = Some(t as i64);
            m.visible_bytes = Some(t as i64);
            snap.memory = Some(m);
        }
        return;
    };
    let (ps, vm) = parse_vm_stat(&vm_text);
    let pages = |k: &str| vm.get(k).copied().unwrap_or(0);
    let b = |p: u64| (p * ps) as i64;
    let mut mem = Memory::default();
    mem.total_bytes = total.map(|v| v as i64);
    mem.visible_bytes = total.map(|v| v as i64);
    mem.hardware_reserved_bytes = Some(0);
    let free = pages("Pages free");
    let inactive = pages("Pages inactive");
    let speculative = pages("Pages speculative");
    let purgeable = pages("Pages purgeable");
    let wired = pages("Pages wired down");
    let compressor = pages("Pages occupied by compressor");
    let file_backed = pages("File-backed pages");
    let anonymous = pages("Pages anonymous") + if vm.contains_key("Pages anonymous") { 0 } else { pages("Anonymous pages") };
    let _ = anonymous;
    mem.free_bytes = Some(b(free));
    mem.available_bytes = Some(b(free + inactive + speculative + purgeable));
    mem.standby_bytes = Some(b(inactive));
    mem.cache_bytes = Some(b(file_backed + purgeable));
    mem.modified_bytes = Some(b(purgeable));
    mem.compressed_bytes = Some(b(compressor));
    let anon = pages("Anonymous pages");
    mem.committed_bytes = Some(b(anon + wired + compressor));
    // swap：sysctl vm.swapusage → "total = 2048.00M  used = ...  free = ..."
    let mut swap_total = 0u64;
    if let Some(sw) = sysctl("vm.swapusage") {
        for part in sw.split_whitespace() {
            if part == "=" {
                continue;
            }
            let _ = part;
        }
        if let Some(pos) = sw.find("total = ") {
            let rest = &sw[pos + "total = ".len()..];
            let tok = rest.split_whitespace().next().unwrap_or("");
            swap_total = size_text_bytes(tok).unwrap_or(0);
        }
    }
    if let Some(t) = total {
        mem.commit_limit_bytes = Some((t + swap_total) as i64);
    }
    snap.memory = Some(mem);
}

/* ==================== 磁盘 ==================== */

fn dict_str(d: &plist::Dictionary, key: &str) -> Option<String> {
    d.get(key).and_then(|v| v.as_string()).map(|s| s.to_string()).filter(|s| !s.is_empty())
}

fn dict_u64(d: &plist::Dictionary, key: &str) -> Option<u64> {
    d.get(key).and_then(|v| v.as_unsigned_integer().or_else(|| v.as_signed_integer().map(|x| x as u64)))
}

fn dict_bool(d: &plist::Dictionary, key: &str) -> Option<bool> {
    d.get(key).and_then(|v| v.as_boolean())
}

/// `diskutil list -plist` 中的一台整盘/合成盘。
struct RawDisk {
    id: String,
    size: Option<u64>,
    partitions: Vec<(Option<String>, Option<String>)>, // (mount points...)
    apfs_stores: Vec<String>,
}

fn diskutil_list() -> Vec<RawDisk> {
    let mut out = Vec::new();
    let Some(pl) = plist_of("/usr/sbin/diskutil", &["list", "-plist"]) else {
        return out;
    };
    let Some(root) = pl.as_dictionary() else {
        return out;
    };
    let Some(arr) = root.get("AllDisksAndPartitions").and_then(|v| v.as_array()) else {
        return out;
    };
    for item in arr {
        let Some(d) = item.as_dictionary() else {
            continue;
        };
        let Some(id) = dict_str(d, "DeviceIdentifier") else {
            continue;
        };
        let mut mounts: Vec<(Option<String>, Option<String>)> = Vec::new();
        if let Some(mp) = dict_str(d, "MountPoint") {
            mounts.push((Some(mp), None));
        }
        if let Some(parts) = d.get("Partitions").and_then(|v| v.as_array()) {
            for p in parts {
                if let Some(pd) = p.as_dictionary() {
                    if let Some(mp) = dict_str(pd, "MountPoint") {
                        mounts.push((Some(mp), dict_str(pd, "VolumeName")));
                    }
                }
            }
        }
        let mut stores = Vec::new();
        if let Some(arr) = d.get("APFSPhysicalStores").and_then(|v| v.as_array()) {
            for st in arr {
                if let Some(sd) = st.as_dictionary() {
                    if let Some(s) = dict_str(sd, "APFSPhysicalStore") {
                        stores.push(s);
                    }
                }
            }
        }
        out.push(RawDisk { id, size: dict_u64(d, "Size"), partitions: mounts, apfs_stores: stores });
    }
    out
}

/// 从 `disk0s2` 取整盘 id `disk0`。
fn whole_disk_of(part: &str) -> String {
    // disk<数字>s<数字>...
    let bytes = part.as_bytes();
    if let Some(s_pos) = part.rfind('s') {
        if s_pos > 4 && bytes[..s_pos].iter().all(|c| c.is_ascii_alphanumeric()) {
            return part[..s_pos].to_string();
        }
    }
    part.to_string()
}

fn fill_disks(snap: &mut PerfSnapshot) {
    let raw = diskutil_list();
    if raw.is_empty() {
        return;
    }
    // 合成盘（APFS）的挂载点挂到其物理盘上
    let mut apfs_mounts: std::collections::HashMap<String, Vec<(String, Option<String>)>> = std::collections::HashMap::new();
    for r in &raw {
        if !r.apfs_stores.is_empty() {
            for store in &r.apfs_stores {
                let parent = whole_disk_of(store);
                let slot = apfs_mounts.entry(parent).or_default();
                for (mp, vol) in &r.partitions {
                    if let Some(mp) = mp {
                        if !mp.starts_with("/System/Volumes/") {
                            slot.push((mp.clone(), vol.clone()));
                        }
                    }
                }
            }
        }
    }
    // system_profiler 的磁盘序列号/型号（可选，失败忽略）
    let mut sp_info: std::collections::HashMap<String, (Option<String>, Option<String>, Option<String>, Option<String>)> = std::collections::HashMap::new();
    if let Some(text) = cmd_output("/usr/sbin/system_profiler", &["SPStorageDataType", "-json"]) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(items) = v.get("SPStorageDataType").and_then(|x| x.as_array()) {
                for grp in items {
                    if let Some(list) = grp.get("_items").and_then(|x| x.as_array()) {
                        for it in list {
                            if let Some(bsd) = it.get("bsd_name").and_then(|x| x.as_str()) {
                                let get = |k: &str| it.get(k).and_then(|x| x.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                                sp_info.insert(
                                    bsd.to_string(),
                                    (get("device_model"), get("device_serial"), get("revision"), get("media_type")),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    // 块设备累计 IO：ioreg 的 IOBlockStorageDriver Statistics（一次基线 + 一次采样）
    let sample_io = || -> Vec<(String, f64, f64, f64, f64)> {
        let mut out = Vec::new();
        let Some(pl) = plist_of("/usr/sbin/ioreg", &["-r", "-c", "IOBlockStorageDriver", "-k", "Statistics", "-a"]) else {
            return out;
        };
        let Some(arr) = pl.as_array() else {
            return out;
        };
        for item in arr {
            let Some(d) = item.as_dictionary() else {
                continue;
            };
            let name = dict_str(d, "IORegistryEntryName").unwrap_or_default();
            let Some(st) = d.get("Statistics").and_then(|v| v.as_dictionary()) else {
                continue;
            };
            let f = |k: &str| st.get(k).and_then(|v| v.as_unsigned_integer().or_else(|| v.as_signed_integer().map(|x| x as u64))).unwrap_or(0) as f64;
            out.push((name, f("Bytes (Read)"), f("Bytes (Write)"), f("Operations (Read)"), f("Operations (Write)")));
        }
        out
    };
    let io_a = sample_io();
    std::thread::sleep(std::time::Duration::from_millis(450));
    let io_b = sample_io();

    let mut disks = Vec::new();
    let mut idx = 0i64;
    for (ri, r) in raw.iter().enumerate() {
        if !r.apfs_stores.is_empty() {
            continue; // 合成盘并入物理盘
        }
        let Some(info_pl) = plist_of("/usr/sbin/diskutil", &["info", "-plist", &r.id]) else {
            continue;
        };
        let Some(info) = info_pl.as_dictionary() else {
            continue;
        };
        let bus_raw = dict_str(info, "BusProtocol");
        // 跳过 DMG / 虚拟盘
        if bus_raw.as_deref().map(|b| b.eq_ignore_ascii_case("Virtual")).unwrap_or(false)
            && dict_str(info, "MediaName").is_none()
            && dict_str(info, "DeviceModel").is_none()
        {
            continue;
        }
        let mut d = Disk::default();
        d.index = Some(idx);
        idx += 1;
        d.device = Some(r.id.clone());
        let model = dict_str(info, "DeviceModel")
            .or_else(|| dict_str(info, "MediaName"))
            .or_else(|| sp_info.get(&r.id).and_then(|x| x.0.clone()));
        d.model = model;
        d.serial = sp_info.get(&r.id).and_then(|x| x.1.clone());
        d.firmware = sp_info.get(&r.id).and_then(|x| x.2.clone());
        d.size_bytes = dict_u64(info, "TotalSize").or(r.size).map(|v| v as i64);
        // 扇区大小：diskutil info -plist 的 DeviceBlockSize（逻辑）/ PhysicalBlockSize（物理，部分系统版本才给）
        d.logical_sector_bytes = dict_u64(info, "DeviceBlockSize").filter(|v| *v > 0).map(|v| v as i64);
        d.physical_sector_bytes = dict_u64(info, "PhysicalBlockSize").filter(|v| *v > 0).map(|v| v as i64);
        d.bus_type = bus_raw.map(|b| match b.as_str() {
            "PCI-Express" => "NVMe".to_string(),
            other => other.to_string(),
        });
        d.media_type = dict_bool(info, "SolidState").map(|s| if s { "SSD".to_string() } else { "HDD".to_string() }).or_else(|| {
            sp_info.get(&r.id).and_then(|x| x.3.clone()).map(|m| {
                let l = m.to_ascii_lowercase();
                if l.contains("solid") { "SSD".to_string() } else { "HDD".to_string() }
            })
        });
        if let Some(smart) = dict_str(info, "SmartStatus") {
            if smart != "Not Supported" {
                d.health = Some(smart);
            }
        }
        d.partition_style = dict_str(info, "PartitionMapPartitionType").map(|s| s.to_ascii_uppercase());
        // 卷
        let mut vols: Vec<String> = Vec::new();
        for (mp, _) in &r.partitions {
            if let Some(mp) = mp {
                if !mp.starts_with("/System/Volumes/") && !vols.contains(mp) {
                    vols.push(mp.clone());
                }
            }
        }
        if let Some(extra) = apfs_mounts.get(&r.id) {
            for (mp, _) in extra {
                if !vols.contains(mp) {
                    vols.push(mp.clone());
                }
            }
        }
        vols.sort();
        d.volumes = vols;
        // IO 速率 / 累计（按 ioreg 节点名包含型号或第一个未匹配项分配）
        if !io_b.is_empty() {
            let pick_io = io_b.iter().position(|(name, ..)| {
                d.model.as_ref().map(|m| !m.is_empty() && (name.contains(m.as_str()) || m.contains(name.as_str()))).unwrap_or(false)
            }).or_else(|| if ri == 0 || io_b.len() <= 1 { Some(0) } else { None });
            if let Some(pos) = pick_io {
                let b = &io_b[pos];
                d.read_total_bytes = Some(b.1 as i64);
                d.write_total_bytes = Some(b.2 as i64);
                if let Some(a) = io_a.iter().find(|x| x.0 == b.0) {
                    d.read_kbps = Some(round1((b.1 - a.1).max(0.0) / 1024.0 / 0.45));
                    d.write_kbps = Some(round1((b.2 - a.2).max(0.0) / 1024.0 / 0.45));
                }
            }
        }
        // SMART（macOS 需 brew install smartmontools：/usr/local/sbin 或 /opt/homebrew/bin；PATH 中有才用）
        if which("smartctl") {
            let dev = format!("/dev/{}", r.id);
            if let Some(json) = cmd_output("smartctl", &["-j", "-a", &dev]) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) {
                    apply_smart_json(&mut d, &v);
                }
            }
        }
        disks.push(d);
    }
    snap.disks = disks;
}

/* ==================== GPU ==================== */

/// 从 `system_profiler SPDisplaysDataType -json` 取显示适配器。
fn gpus_from_system_profiler() -> Vec<Gpu> {
    let mut out = Vec::new();
    let Some(text) = cmd_output("/usr/sbin/system_profiler", &["SPDisplaysDataType", "-json"]) else {
        return out;
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else {
        return out;
    };
    let Some(arr) = root.get("SPDisplaysDataType").and_then(|v| v.as_array()) else {
        return out;
    };
    for item in arr {
        let name = item
            .get("sppci_model")
            .or_else(|| item.get("_name"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let Some(name) = name else {
            continue;
        };
        let vendor_raw = item.get("sppci_vendor").and_then(|v| v.as_str()).unwrap_or("");
        let vendor = if vendor_raw.to_ascii_lowercase().contains("apple") || name.to_ascii_lowercase().contains("apple") {
            "Apple"
        } else if vendor_raw.to_ascii_lowercase().contains("amd") || name.to_ascii_lowercase().contains("radeon") {
            "AMD"
        } else if vendor_raw.to_ascii_lowercase().contains("intel") {
            "Intel"
        } else {
            vendor_raw
        };
        let mut g = Gpu::default();
        g.name = Some(name);
        g.vendor = if vendor.is_empty() { None } else { Some(vendor.to_string()) };
        // 显存：spdisplays_vram 形如 "4 GB" / "8 GB"（Apple Silicon 为统一内存）
        if let Some(vram) = item.get("spdisplays_vram").and_then(|v| v.as_str()) {
            let norm = vram.replace("GB", "G").replace("MB", "M");
            g.memory_total = size_text_bytes(&norm).map(|b| b as i64);
        }
        if let Some(drv) = item.get("spdisplays_gmux-version").and_then(|v| v.as_str()) {
            g.driver_version = Some(drv.to_string());
        }
        out.push(g);
    }
    out
}

/// IOKit `IOAccelerator/PerformanceStatistics`（使用率 / 显存占用量）。
fn fill_gpu_iokit(gpus: &mut Vec<Gpu>) {
    let Some(text) = cmd_output("/usr/sbin/ioreg", &["-r", "-c", "IOAccelerator", "-w", "0"]) else {
        return;
    };
    // 逐段找 "PerformanceStatistics" = {...} 里的 "Device Utilization %" = N
    let mut from = 0usize;
    while let Some(rel) = text[from..].find("\"PerformanceStatistics\"") {
        let pos = from + rel;
        from = pos + 20;
        let Some(open_rel) = text[pos..].find('{') else {
            continue;
        };
        let open = pos + open_rel;
        let Some(close) = text[open..].find('}').map(|x| open + x) else {
            continue;
        };
        let dict = &text[open..close];
        let extract = |key: &str| -> Option<f64> {
            let p = dict.find(key)?;
            let rest = &dict[p + key.len()..];
            let num: String = rest
                .chars()
                .skip_while(|c| !c.is_ascii_digit() && *c != '-')
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            num.parse::<f64>().ok()
        };
        let usage = extract("\"Device Utilization %\"");
        let mem_used = extract("\"In use system memory\"");
        let temp = extract("\"Temperature(C)\"");
        if let Some(g) = gpus.first_mut() {
            if g.usage_percent.is_none() {
                g.usage_percent = usage.map(round1);
            }
            if g.memory_used.is_none() {
                g.memory_used = mem_used.map(|v| v as i64);
            }
            if g.temperature_c.is_none() {
                g.temperature_c = temp.map(round1);
            }
        }
    }
}

fn fill_gpus(snap: &mut PerfSnapshot) {
    let mut gpus = gpus_from_system_profiler();
    fill_gpu_iokit(&mut gpus);
    snap.gpus = gpus;
}

/* ==================== 电池 ==================== */

fn fill_batteries(snap: &mut PerfSnapshot) {
    let mut out = Vec::new();
    // ioreg 的 AppleSmartBattery（XML plist）
    if let Some(pl) = plist_of("/usr/sbin/ioreg", &["-r", "-c", "AppleSmartBattery", "-a"]) {
        let items: Vec<&plist::Value> = match &pl {
            plist::Value::Array(a) => a.iter().collect(),
            other => vec![other],
        };
        let mut idx = 0usize;
        for item in items {
            let Some(d) = item.as_dictionary() else {
                continue;
            };
            let name = dict_str(d, "DeviceName").or_else(|| dict_str(d, "BatterySerialNumber")).unwrap_or_else(|| format!("BAT{}", idx));
            if dict_str(d, "DeviceName").is_none() && d.get("CurrentCapacity").is_none() && d.get("MaxCapacity").is_none() {
                continue;
            }
            idx += 1;
            let mut bat = Battery::default();
            bat.name = Some(name.clone());
            bat.model = Some(name);
            let max_cap = dict_u64(d, "MaxCapacity").or_else(|| dict_u64(d, "AppleRawMaxCapacity"));
            let cur_cap = dict_u64(d, "CurrentCapacity").or_else(|| dict_u64(d, "AppleRawCurrentCapacity"));
            let design = dict_u64(d, "DesignCapacity");
            let pct = match (cur_cap, max_cap) {
                (Some(c), Some(m)) if m > 0 => Some(round1(100.0 * c as f64 / m as f64)),
                _ => None,
            };
            bat.percentage = pct;
            bat.full_charge_mah = max_cap.map(|v| v as f64);
            bat.design_mah = design.map(|v| v as f64);
            bat.cycle_count = dict_u64(d, "CycleCount").map(|v| v as i64);
            // AppleSmartBattery.Temperature：常见口径是 0.01 °C（3030 → 30.3 °C），
            // 部分机型给 0.01 K；先按 0.01 °C 解释，落在合理区间才采用，否则尝试开尔文换算。
            if let Some(t) = dict_u64(d, "Temperature") {
                let centi_c = t as f64 / 100.0;
                let c = if (0.0..=100.0).contains(&centi_c) {
                    centi_c
                } else {
                    t as f64 / 100.0 - 273.15
                };
                if (-20.0..=100.0).contains(&c) {
                    bat.temperature_c = Some(round1(c));
                }
            }
            if let Some(v) = dict_u64(d, "Voltage") {
                if v > 0 {
                    bat.voltage_v = Some((v as f64 / 1000.0 * 1000.0).round() / 1000.0);
                }
            }
            let charging = dict_bool(d, "IsCharging").unwrap_or(false);
            let external = dict_bool(d, "ExternalConnected").unwrap_or(false);
            let discharging = !charging && !external && pct.map(|p| p < 100.0).unwrap_or(false);
            let state = if charging {
                "charging"
            } else if discharging {
                "discharging"
            } else if pct.map(|p| p >= 100.0).unwrap_or(false) {
                "full"
            } else {
                "idle"
            };
            bat.state = Some(state.to_string());
            // 剩余时间（分钟 → 秒）；AppleSmartBattery 在放电时给 TimeRemaining（分钟），充满给 0/65535
            if let Some(min) = dict_u64(d, "TimeRemaining") {
                let secs = min.saturating_mul(60) as i64;
                if state == "discharging" && min > 0 && min < 65535 {
                    bat.time_to_empty_sec = Some(secs);
                } else if state == "charging" && min > 0 && min < 65535 {
                    bat.time_to_full_sec = Some(secs);
                }
            }
            bat.serial = dict_str(d, "BatterySerialNumber").or_else(|| dict_str(d, "Serial"));
            bat.manufacturer = dict_str(d, "Manufacturer");
            out.push(bat);
        }
    }
    // 兜底：pmset -g batt
    if out.is_empty() {
        if let Some(text) = cmd_output("/usr/bin/pmset", &["-g", "batt"]) {
            for line in text.lines() {
                if !line.contains("InternalBattery") && !line.contains("Battery") {
                    continue;
                }
                // 例：-InternalBattery-0 (id=1234567) 80%; discharging; 4:12 remaining present: true
                let pct = line
                    .split(';')
                    .next()
                    .and_then(|s| s.split_whitespace().rev().find(|w| w.ends_with('%')))
                    .and_then(|w| w.trim_end_matches('%').parse::<f64>().ok());
                let state_raw = line.split(';').nth(1).map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
                let state = if state_raw.contains("discharging") {
                    "discharging"
                } else if state_raw.contains("charging") {
                    "charging"
                } else if state_raw.contains("charged") {
                    "full"
                } else {
                    "idle"
                };
                let mut bat = Battery::default();
                bat.name = Some("InternalBattery".to_string());
                bat.percentage = pct;
                bat.state = Some(state.to_string());
                out.push(bat);
                break;
            }
        }
    }
    snap.batteries = out;
}

/// 采集一次 macOS 性能扩展快照。
pub(crate) fn collect() -> Result<PerfSnapshot, String> {
    let mut snap = PerfSnapshot::default();
    snap.source = Some("local-macos".to_string());
    fill_cpu(&mut snap);
    fill_memory(&mut snap);
    fill_disks(&mut snap);
    fill_gpus(&mut snap);
    fill_batteries(&mut snap);
    // 网卡吞吐：sysinfo Networks 两次刷新
    snap.nets = nets_rates(450);
    Ok(snap)
}
