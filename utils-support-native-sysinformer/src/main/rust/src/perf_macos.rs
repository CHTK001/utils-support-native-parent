//! macOS 平台 `perf.snapshot` 实现。
//!
//! * CPU 规格 / CPU 每核占用与内核占比 / 内存统计：直接调用 `libc::sysctlbyname` 与 Mach
//!   `host_processor_info` / `host_statistics64`（动态库内 C API，不再 fork `sysctl`/`top`/`vm_stat`）；
//! * 磁盘 / GPU / 电池：经 `perf_macos_iokit` 直接调用 IOKit / DiskArbitration / CoreFoundation
//!   C API（`IOBlockStorageDriver`、`IOAccelerator`、`AppleSmartBattery`、`DADiskCopyDescription`）
//!   与 POSIX `getfsstat`，不再 fork `diskutil` / `ioreg` / `system_profiler` / `pmset`；
//! * 各分区在 [`collect`] 中用 `std::thread::scope` 并发执行，墙钟时间取最慢一段而非累加；
//! * 受 SIP 与 AppleSMC 私有限制，部分硬件读数（CPU 温度/功耗）仅 root 下经 `powermetrics` 尝试，
//!   可选 `smartctl` 补 SMART 细分；取不到保持 `None`；口径与 Linux/Windows 一致，不填 0 冒充。

use crate::perf::*;
use crate::perf_macos_iokit as iokit;
use std::ffi::CString;

/// 直接调用 `sysctlbyname` 取原始字节（失败返回 `None`）。
fn sysctl_raw(key: &str) -> Option<Vec<u8>> {
    let c = CString::new(key).ok()?;
    let mut len: libc::size_t = 0;
    unsafe {
        if libc::sysctlbyname(c.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) != 0 || len == 0 {
            return None;
        }
    }
    let mut buf = vec![0u8; len];
    unsafe {
        if libc::sysctlbyname(
            c.as_ptr(),
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
    }
    buf.truncate(len);
    Some(buf)
}

/// `sysctl -n <key>` 等价物：字符串值（去尾 NUL 与空白），空串视为 `None`。
fn sysctl(key: &str) -> Option<String> {
    let b = sysctl_raw(key)?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    let s = String::from_utf8_lossy(&b[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// `sysctl -n <key>` 等价物：整数/布尔（4 或 8 字节小端二进制，或文本数字）。
fn sysctl_u64(key: &str) -> Option<u64> {
    let b = sysctl_raw(key)?;
    match b.len() {
        8 => Some(u64::from_ne_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])),
        4 => Some(u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as u64),
        _ => sysctl(key).and_then(|s| s.parse::<u64>().ok()),
    }
}

/// Mach `host_processor_info(PROCESSOR_CPU_LOAD_INFO)`：每逻辑核 [user, system, idle, nice] tick。
#[allow(deprecated)]
fn cpu_ticks() -> Option<Vec<[u32; 4]>> {
    unsafe {
        let host = libc::mach_host_self();
        let mut count: libc::natural_t = 0;
        let mut info: libc::processor_info_array_t = std::ptr::null_mut();
        let mut info_count: libc::mach_msg_type_number_t = 0;
        let kr = libc::host_processor_info(
            host,
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut count,
            &mut info,
            &mut info_count,
        );
        if kr != 0 || info.is_null() || count == 0 {
            return None;
        }
        let n = count as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let base = info.add(i * libc::CPU_STATE_MAX as usize);
            out.push([
                *base as u32,
                *base.add(1) as u32,
                *base.add(2) as u32,
                *base.add(3) as u32,
            ]);
        }
        let _ = libc::vm_deallocate(
            libc::mach_task_self(),
            info as libc::vm_address_t,
            (info_count as usize) * std::mem::size_of::<libc::integer_t>(),
        );
        Some(out)
    }
}

/// Mach `host_statistics64(HOST_VM_INFO64)`：虚拟机内存页统计（`vm_stat` 同源）。
#[allow(deprecated)]
fn vm_stats() -> Option<libc::vm_statistics64_data_t> {
    unsafe {
        let host = libc::mach_host_self();
        let mut st: libc::vm_statistics64_data_t = std::mem::zeroed();
        let mut count = (std::mem::size_of::<libc::vm_statistics64_data_t>()
            / std::mem::size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
        let kr = libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            &mut st as *mut libc::vm_statistics64_data_t as libc::host_info64_t,
            &mut count,
        );
        if kr == 0 {
            Some(st)
        } else {
            None
        }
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
    // machdep.cpu.family / model / stepping / microcode_version 是整型 sysctl（4 字节二进制），
    // 必须按数值读取再格式化；按字符串读会把二进制字节当文本（CI 实测 Intel runner 得到乱码）。
    cpu.family = sysctl_u64("machdep.cpu.family").map(|v| format!("0x{v:X}"));
    cpu.model = sysctl_u64("machdep.cpu.model").map(|v| format!("0x{v:X}"));
    cpu.stepping = sysctl_u64("machdep.cpu.stepping").map(|v| v.to_string());
    // 微码：Intel Mac 的 sysctl 可能不暴露该键；0 / 0xFFFFFFFF 为"未知"哨兵，取不到或哨兵都保持 None
    cpu.microcode = sysctl_u64("machdep.cpu.microcode_version")
        .filter(|v| *v != 0 && *v != 0xFFFF_FFFF)
        .map(|v| format!("0x{v:X}"));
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
    cpu.virtualization = sysctl_u64("kern.hv_support").map(|v| v != 0);
    // 指令集特性（Intel: machdep.cpu.features / leaf7_features；Apple Silicon 无这两个 x86 键）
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
    // Apple Silicon：用 hw.optional.* 布尔键补齐特性/指令集（键不存在时自动跳过）
    for (key, name) in [
        ("hw.optional.floatingpoint", "floatingpoint"),
        ("hw.optional.neon", "neon"),
        ("hw.optional.neon_hpfp", "neon_hpfp"),
        ("hw.optional.neon_fp16", "neon_fp16"),
        ("hw.optional.arm64", "arm64"),
        ("hw.optional.armv8_crc32", "crc32"),
        ("hw.optional.armv8_crypto", "crypto"),
        ("hw.optional.armv8_gpi", "gpi"),
        ("hw.optional.armv8_1_atomics", "atomics"),
        ("hw.optional.armv8_2_fhm", "fhm"),
        ("hw.optional.armv8_2_sha512", "sha512"),
        ("hw.optional.armv8_2_sha3", "sha3"),
        ("hw.optional.armv8_2_crc32", "crc32_armv82"),
        ("hw.optional.armv8_2_dotprod", "dotprod"),
        ("hw.optional.armv8_2_fp16", "fp16"),
        ("hw.optional.arm.FEAT_AES", "feat_aes"),
        ("hw.optional.arm.FEAT_SHA1", "feat_sha1"),
        ("hw.optional.arm.FEAT_SHA256", "feat_sha256"),
        ("hw.optional.arm.FEAT_SHA512", "feat_sha512"),
        ("hw.optional.arm.FEAT_SHA3", "feat_sha3"),
        ("hw.optional.arm.FEAT_CRC32", "feat_crc32"),
        ("hw.optional.arm.FEAT_PMULL", "feat_pmull"),
        ("hw.optional.arm.FEAT_LSE", "feat_lse"),
        ("hw.optional.arm.FEAT_DotProd", "feat_dotprod"),
        ("hw.optional.arm.FEAT_FHM", "feat_fhm"),
        ("hw.optional.arm.FEAT_FP16", "feat_fp16"),
        ("hw.optional.arm.FEAT_DPB", "feat_dpb"),
        ("hw.optional.arm.FEAT_LRCPC", "feat_lrcpc"),
        ("hw.optional.arm.FEAT_FlagM", "feat_flagm"),
        ("hw.optional.arm.FEAT_MTE", "feat_mte"),
        ("hw.optional.arm.FEAT_JSCVT", "feat_jscvt"),
        ("hw.optional.arm.FEAT_FRINTTS", "feat_frintts"),
        ("hw.optional.arm.FEAT_SB", "feat_sb"),
    ] {
        if sysctl_u64(key).map(|v| v != 0).unwrap_or(false) && !sets.iter().any(|x| x == name) {
            sets.push(name.to_string());
        }
    }
    cpu.instruction_sets = sets;

    // 每核使用率 / 内核占比：Mach host_processor_info 两次采样（不 fork top / sysctl）
    if let Some(first) = cpu_ticks() {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if let Some(second) = cpu_ticks() {
            let mut sum_total = 0u64;
            let mut sum_sys = 0u64;
            for (a, b) in first.iter().zip(second.iter()) {
                let d: Vec<u64> = (0..4).map(|i| b[i].saturating_sub(a[i]) as u64).collect();
                let total: u64 = d.iter().sum();
                if total == 0 {
                    cpu.core_usage.push(0.0);
                    cpu.core_kernel.push(0.0);
                    continue;
                }
                let idle = d[libc::CPU_STATE_IDLE as usize];
                let sys = d[libc::CPU_STATE_SYSTEM as usize];
                sum_total += total;
                sum_sys += sys;
                cpu.core_usage
                    .push(round1((100.0 * (total - idle) as f64 / total as f64).clamp(0.0, 100.0)));
                cpu.core_kernel.push(round1((100.0 * sys as f64 / total as f64).clamp(0.0, 100.0)));
            }
            if sum_total > 0 {
                cpu.kernel_percent = Some(round1(100.0 * sum_sys as f64 / sum_total as f64));
            }
        }
    }
    if cpu.logical_cores.is_none() && !cpu.core_usage.is_empty() {
        cpu.logical_cores = Some(cpu.core_usage.len() as i64);
    }
    if cpu.physical_cores.is_none() {
        cpu.physical_cores = cpu.logical_cores;
    }
    // 兜底：Mach 调用失败时退回 sysinfo
    if cpu.core_usage.is_empty() {
        let (cores, _summary) = crate::common::cpu_all();
        for c in &cores {
            cpu.core_usage.push(round1(c.usage.clamp(0.0, 100.0) as f64));
        }
        if cpu.logical_cores.is_none() && !cores.is_empty() {
            cpu.logical_cores = Some(cores.len() as i64);
        }
        if cpu.physical_cores.is_none() {
            cpu.physical_cores = cpu.logical_cores;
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
    snap.cpu = Some(cpu);
}

/* ==================== 内存 ==================== */

fn fill_memory(snap: &mut PerfSnapshot) {
    let total = sysctl_u64("hw.memsize");
    let Some(vm) = vm_stats() else {
        if let Some(t) = total {
            let mut m = Memory::default();
            m.total_bytes = Some(t as i64);
            m.visible_bytes = Some(t as i64);
            m.hardware_reserved_bytes = Some(0);
            snap.memory = Some(m);
        }
        return;
    };
    let ps = sysctl_u64("hw.pagesize").unwrap_or(4096);
    let b = |p: u32| (p as u64 * ps) as i64;
    let mut mem = Memory::default();
    mem.total_bytes = total.map(|v| v as i64);
    mem.visible_bytes = total.map(|v| v as i64);
    mem.hardware_reserved_bytes = Some(0);
    // 与 vm_stat 文本同源（Pages free / inactive / speculative / purgeable / wired down /
    // occupied by compressor / File-backed / Anonymous）
    let free = vm.free_count;
    let inactive = vm.inactive_count;
    let speculative = vm.speculative_count;
    let purgeable = vm.purgeable_count;
    let wired = vm.wire_count;
    let compressor = vm.compressor_page_count;
    let file_backed = vm.external_page_count;
    let anon = vm.internal_page_count;
    mem.free_bytes = Some(b(free));
    mem.available_bytes = Some(b(free.saturating_add(inactive).saturating_add(speculative).saturating_add(purgeable)));
    mem.standby_bytes = Some(b(inactive));
    mem.cache_bytes = Some(b(file_backed.saturating_add(purgeable)));
    mem.modified_bytes = Some(b(purgeable));
    mem.compressed_bytes = Some(b(compressor));
    mem.committed_bytes = Some(b(anon.saturating_add(wired).saturating_add(compressor)));
    // swap：sysctl vm.swapusage → "total = 2048.00M  used = ...  free = ..."
    let mut swap_total = 0u64;
    if let Some(sw) = sysctl("vm.swapusage") {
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

/// 物理磁盘：`IOBlockStorageDriver` 枚举 + `Statistics` 两次采样 + `getfsstat` 卷映射。
///
/// 合成 APFS 盘（`AppleAPFSMedia`）不在这里出现：`IOBlockStorageDriver` 只挂在真实
/// （含虚拟）块设备上，APFS 卷的挂载点经父链归并到其物理整盘（见 `iokit::mounted_volumes`）。
fn fill_disks(snap: &mut PerfSnapshot) {
    let t0 = std::time::Instant::now();
    let io_a = iokit::disk_io_counters();
    std::thread::sleep(std::time::Duration::from_millis(450));
    let io_b = iokit::disk_io_counters();
    let secs = t0.elapsed().as_secs_f64().max(0.001);
    let raw = iokit::physical_disks();
    if raw.is_empty() {
        return;
    }
    let vols = iokit::mounted_volumes();
    let mut disks = Vec::new();
    let mut idx = 0i64;
    for r in &raw {
        let mut d = Disk::default();
        d.index = Some(idx);
        idx += 1;
        d.device = Some(r.bsd.clone());
        d.model = r.model.clone();
        d.serial = r.serial.clone();
        d.firmware = r.firmware.clone();
        d.size_bytes = r.size_bytes.map(|v| v as i64);
        d.logical_sector_bytes = r.logical_sector.map(|v| v as i64);
        d.physical_sector_bytes = r.physical_sector.map(|v| v as i64);
        d.bus_type = r.protocol.as_deref().map(|b| match b {
            "PCI-Express" => "NVMe".to_string(),
            other => other.to_string(),
        });
        d.media_type = r.solid_state.map(|s| if s { "SSD".to_string() } else { "HDD".to_string() });
        // 整盘 IOMedia 的 Content：GUID_partition_scheme=GPT、FDisk_partition_scheme=MBR、Apple_partition_scheme=APM
        d.partition_style = r
            .content
            .as_deref()
            .and_then(|c| match c {
                "GUID_partition_scheme" => Some("GPT"),
                "FDisk_partition_scheme" => Some("MBR"),
                "Apple_partition_scheme" => Some("APM"),
                _ => None,
            })
            .map(|s| s.to_string());
        let mut mounts = vols.get(&r.bsd).cloned().unwrap_or_default();
        mounts.sort();
        mounts.dedup();
        d.volumes = mounts;
        // 块设备累计 IO：IOBlockStorageDriver.Statistics 两次采样求速率/使用率/平均响应
        if let Some(b) = io_b.get(&r.bsd) {
            d.read_total_bytes = Some(b.read_bytes as i64);
            d.write_total_bytes = Some(b.write_bytes as i64);
            if let Some(a) = io_a.get(&r.bsd) {
                let db = (b.read_bytes - a.read_bytes).max(0.0);
                let dw = (b.write_bytes - a.write_bytes).max(0.0);
                d.read_kbps = Some(round1(db / 1024.0 / secs));
                d.write_kbps = Some(round1(dw / 1024.0 / secs));
                // Total Time (Read/Write) 单位为纳秒：忙时占比（截断到 100%）与每次操作平均耗时
                let busy_ns = (b.read_ns - a.read_ns).max(0.0) + (b.write_ns - a.write_ns).max(0.0);
                let ops = (b.read_ops - a.read_ops).max(0.0) + (b.write_ops - a.write_ops).max(0.0);
                d.active_percent = Some(((100.0 * busy_ns / (secs * 1e9)).clamp(0.0, 100.0) * 10.0).round() / 10.0);
                if ops > 0.0 {
                    d.avg_response_ms = Some((busy_ns / ops / 1e6 * 100.0).round() / 100.0);
                }
            }
        }
        // SMART（macOS 需 brew install smartmontools：/usr/local/sbin 或 /opt/homebrew/bin；PATH 中有才用）
        if which("smartctl") {
            let dev = format!("/dev/{}", r.bsd);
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

/// 显示适配器：`IOAccelerator` 节点（`PerformanceStatistics` 给出占用率/显存/温度）。
fn fill_gpus(snap: &mut PerfSnapshot) {
    let mut gpus = Vec::new();
    for g in iokit::gpus() {
        let mut x = Gpu::default();
        x.name = g.name;
        x.vendor = g.vendor;
        x.driver_version = g.driver_version;
        x.memory_total = g.memory_total;
        x.usage_percent = g.usage_percent.map(round1);
        x.memory_used = g.memory_used;
        x.temperature_c = g.temperature_c.map(round1);
        gpus.push(x);
    }
    snap.gpus = gpus;
}

/* ==================== 电池 ==================== */

/// 电池：`AppleSmartBattery` 节点属性（与 `ioreg -r -c AppleSmartBattery -a` 同源）。
fn fill_batteries(snap: &mut PerfSnapshot) {
    let mut out = Vec::new();
    for b in iokit::batteries() {
        let mut bat = Battery::default();
        bat.name = Some(b.name.clone());
        bat.model = Some(b.name);
        bat.percentage = b.percentage;
        bat.full_charge_mah = b.full_charge_mah;
        bat.design_mah = b.design_mah;
        bat.cycle_count = b.cycle_count;
        bat.temperature_c = b.temperature_c;
        bat.voltage_v = b.voltage_v;
        bat.state = Some(b.state);
        bat.time_to_empty_sec = b.time_to_empty_sec;
        bat.time_to_full_sec = b.time_to_full_sec;
        bat.serial = b.serial;
        bat.manufacturer = b.manufacturer;
        bat.chemistry = b.chemistry;
        bat.manufacture_date = b.manufacture_date;
        out.push(bat);
    }
    snap.batteries = out;
}

/// 采集一次 macOS 性能扩展快照。
///
/// 六个分区并发执行：CPU/内存走 Mach/sysctl 直读（~200ms 采样），磁盘/GPU/电池全走
/// IOKit / DiskArbitration / POSIX 直调，网卡走 sysinfo 采样（各含 450ms 窗口），
/// 互相重叠，总耗时约等于最慢一段而非相加。
pub(crate) fn collect() -> Result<PerfSnapshot, String> {
    let (cpu, memory, disks, gpus, batteries, nets) = std::thread::scope(|s| {
        let t_cpu = s.spawn(|| {
            let mut x = PerfSnapshot::default();
            fill_cpu(&mut x);
            x.cpu
        });
        let t_mem = s.spawn(|| {
            let mut x = PerfSnapshot::default();
            fill_memory(&mut x);
            x.memory
        });
        let t_disk = s.spawn(|| {
            let mut x = PerfSnapshot::default();
            fill_disks(&mut x);
            x.disks
        });
        let t_gpu = s.spawn(|| {
            let mut x = PerfSnapshot::default();
            fill_gpus(&mut x);
            x.gpus
        });
        let t_bat = s.spawn(|| {
            let mut x = PerfSnapshot::default();
            fill_batteries(&mut x);
            x.batteries
        });
        let t_net = s.spawn(|| nets_rates(450));
        (
            t_cpu.join().unwrap_or(None),
            t_mem.join().unwrap_or(None),
            t_disk.join().unwrap_or_default(),
            t_gpu.join().unwrap_or_default(),
            t_bat.join().unwrap_or_default(),
            t_net.join().unwrap_or_default(),
        )
    });
    let mut snap = PerfSnapshot::default();
    snap.source = Some("local-macos".to_string());
    snap.collected_at = Some(crate::perf::now_utc_text());
    snap.cpu = cpu;
    snap.memory = memory;
    snap.disks = disks;
    snap.gpus = gpus;
    snap.batteries = batteries;
    snap.nets = nets;
    Ok(snap)
}
