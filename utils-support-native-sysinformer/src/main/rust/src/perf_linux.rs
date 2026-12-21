//! Linux 平台 `perf.snapshot` 实现：`/proc`、`/sys` 直接读取 + 可选外部工具（`lsblk` / `smartctl` / `nvidia-smi`）。
//!
//! 口径与 `LinuxPerfScript`（远程 Linux 探针脚本）一致：取不到即 `None`，不填 0 冒充；
//! 需要两个采样点的指标（CPU 使用率、磁盘吞吐、网卡吞吐、RAPL 功耗）在一次调用内完成
//! 「采样 A → 等 450ms → 采样 B」，保证单次 `perf.snapshot` 返回值自洽。

use crate::perf::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 采样窗口（毫秒）。
const WINDOW_MS: u64 = 450;

/// 单次采样快照（用于差分）。
#[derive(Default)]
struct Sample {
    /// 每核 [user, nice, system, idle, iowait, irq, softirq, steal]（`cpu` 聚合行在 [0]）
    cpu: Vec<[u64; 8]>,
    /// 设备名 → [reads, sectors_read, writes, sectors_written, io_ms]
    disk: HashMap<String, [u64; 5]>,
    /// 网卡名 → (rx_bytes, tx_bytes)（读自 `/proc/net/dev`）
    net: BTreeMap<String, (u64, u64)>,
    /// RAPL 顶层域能量（微焦）
    rapl: Vec<(String, u64)>,
}

/// 读一个小文本文件并去空白。
fn read_trim(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// 读数字文件（u64）。
fn read_u64(p: impl AsRef<Path>) -> Option<u64> {
    read_trim(p).and_then(|s| s.parse().ok())
}

/// 读数字文件（f64）。
fn read_f64(p: impl AsRef<Path>) -> Option<f64> {
    read_trim(p).and_then(|s| s.parse().ok())
}

/// 解析 `/proc/stat` 的 CPU 时间行。
fn parse_stat() -> Vec<[u64; 8]> {
    let mut out = Vec::new();
    let Ok(text) = fs::read_to_string("/proc/stat") else {
        return out;
    };
    for line in text.lines() {
        if !line.starts_with("cpu") {
            continue;
        }
        let mut it = line.split_whitespace();
        let name = it.next().unwrap_or("");
        // 只接受 "cpu" 或 "cpuN"
        if name != "cpu" && name[3..].parse::<u32>().is_err() {
            continue;
        }
        let mut arr = [0u64; 8];
        for (i, v) in it.take(8).enumerate() {
            arr[i] = v.parse().unwrap_or(0);
        }
        out.push(arr);
    }
    out
}

/// 解析 `/proc/diskstats`。
fn parse_diskstats() -> HashMap<String, [u64; 5]> {
    let mut out = HashMap::new();
    let Ok(text) = fs::read_to_string("/proc/diskstats") else {
        return out;
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 14 {
            continue;
        }
        let g = |i: usize| f[i].parse::<u64>().unwrap_or(0);
        out.insert(
            f[2].to_string(),
            [g(3), g(5), g(7), g(9), g(12)],
        );
    }
    out
}

/// 解析 `/proc/net/dev`。
fn parse_netdev() -> BTreeMap<String, (u64, u64)> {
    let mut out = BTreeMap::new();
    let Ok(text) = fs::read_to_string("/proc/net/dev") else {
        return out;
    };
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name == "Inter-|" || name.starts_with("face") {
            continue;
        }
        let f: Vec<&str> = rest.split_whitespace().collect();
        if f.len() >= 9 {
            let rx = f[0].parse::<u64>().unwrap_or(0);
            let tx = f[8].parse::<u64>().unwrap_or(0);
            out.insert(name.to_string(), (rx, tx));
        }
    }
    out
}

/// 读 RAPL 顶层域能量（`/sys/class/powercap/intel-rapl:N`）。
fn read_rapl_energy() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/sys/class/powercap") else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        // 只取顶层域（intel-rapl:0），子域 intel-rapl:0:0 不计入整包功耗
        if !name.starts_with("intel-rapl:") || name.matches(':').count() != 1 {
            continue;
        }
        if let Some(v) = read_u64(e.path().join("energy_uj")) {
            out.push((name, v));
        }
    }
    out
}

/// 采样一次。
fn take_sample() -> Sample {
    Sample {
        cpu: parse_stat(),
        disk: parse_diskstats(),
        net: parse_netdev(),
        rapl: read_rapl_energy(),
    }
}

/// 列出目录（按路径排序，结果稳定）。
fn list_dir(dir: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// `/proc/cpuinfo` 的静态信息。
#[derive(Default)]
struct CpuInfo {
    vendor: Option<String>,
    family: Option<String>,
    model: Option<String>,
    stepping: Option<String>,
    microcode: Option<String>,
    flags: Vec<String>,
    sockets: HashSet<String>,
    core_ids: HashSet<(String, String)>,
    logical: i64,
    first_mhz: Option<f64>,
}

fn parse_cpuinfo() -> CpuInfo {
    let mut info = CpuInfo::default();
    let Ok(text) = fs::read_to_string("/proc/cpuinfo") else {
        return info;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k.is_empty() {
            continue;
        }
        match k {
            "processor" => info.logical += 1,
            "vendor_id" if info.vendor.is_none() => info.vendor = Some(v.to_string()),
            "cpu family" if info.family.is_none() => info.family = Some(hex_text(v)),
            "model" if info.model.is_none() => info.model = Some(hex_text(v)),
            "stepping" if info.stepping.is_none() => info.stepping = Some(v.to_string()),
            "microcode" if info.microcode.is_none() => info.microcode = Some(hex_text(v)),
            "cpu MHz" if info.first_mhz.is_none() => info.first_mhz = v.parse().ok(),
            "flags" if info.flags.is_empty() || info.flags.len() < 8 => {
                info.flags = v.split_whitespace().map(|s| s.to_string()).collect();
            }
            "physical id" => {
                info.sockets.insert(v.to_string());
            }
            "core id" => {
                let phys = "0".to_string();
                info.core_ids.insert((phys, v.to_string()));
            }
            _ => {}
        }
    }
    info
}

/// 十进制文本 → 十六进制文本（`0x` 前缀，大写数字）。
fn hex_text(s: &str) -> String {
    match s.trim().parse::<u64>() {
        Ok(n) => format!("0x{n:X}"),
        Err(_) => s.trim().to_string(),
    }
}

/// 解析 "32K" / "1024K" / "1M" 为 KB。
fn size_to_kb(s: &str) -> Option<i64> {
    let t = s.trim().to_ascii_uppercase();
    if t.is_empty() {
        return None;
    }
    if let Some(v) = t.strip_suffix('K') {
        v.trim().parse::<f64>().ok().map(|x| x as i64)
    } else if let Some(v) = t.strip_suffix('M') {
        v.trim().parse::<f64>().ok().map(|x| (x * 1024.0) as i64)
    } else {
        t.parse::<f64>().ok().map(|x| (x / 1024.0) as i64)
    }
}

/// 缓存大小：`(l1_kb, l2_kb, l3_kb)`。
fn cache_sizes() -> (Option<i64>, Option<i64>, Option<i64>) {
    let mut l1 = 0i64;
    let mut l2 = 0i64;
    let mut l3 = 0i64;
    let mut has2 = false;
    let mut has3 = false;
    for idx in list_dir("/sys/devices/system/cpu/cpu0/cache") {
        let level = read_trim(idx.join("level")).and_then(|s| s.parse::<i32>().ok());
        let size = read_trim(idx.join("size")).as_deref().and_then(size_to_kb);
        match (level, size) {
            (Some(1), Some(kb)) => l1 += kb,
            (Some(2), Some(kb)) => {
                l2 = l2.max(kb);
                has2 = true;
            }
            (Some(3), Some(kb)) => {
                l3 = l3.max(kb);
                has3 = true;
            }
            _ => {}
        }
    }
    (
        if l1 > 0 { Some(l1) } else { None },
        if has2 { Some(l2) } else { None },
        if has3 { Some(l3) } else { None },
    )
}

/// 汇总 CPU 静态 + 动态字段。
fn fill_cpu(snap: &mut PerfSnapshot, a: &Sample, b: &Sample, dt: f64) {
    let mut cpu = Cpu::default();
    let info = parse_cpuinfo();
    cpu.vendor = info.vendor.clone();
    cpu.family = info.family.clone();
    cpu.model = info.model.clone();
    cpu.stepping = info.stepping.clone();
    cpu.microcode = info.microcode.clone();
    let sockets = if info.sockets.is_empty() { 1 } else { info.sockets.len() as i64 };
    cpu.sockets = Some(sockets);
    cpu.logical_cores = if info.logical > 0 { Some(info.logical) } else { None };
    // 物理核：优先 (physical id, core id) 去重；否则按 logical / 每插槽线程数推断
    if !info.core_ids.is_empty() {
        cpu.physical_cores = Some(info.core_ids.len() as i64);
    } else if info.logical > 0 {
        cpu.physical_cores = Some(info.logical);
    }
    cpu.virtualization = Some(info.flags.iter().any(|f| f == "vmx" || f == "svm"));
    cpu.instruction_sets = info.flags.clone();
    if !info.flags.is_empty() {
        // flags 末尾可能有重复项，去重保序
        let mut seen = HashSet::new();
        cpu.instruction_sets.retain(|f| seen.insert(f.clone()));
    }
    let (l1, l2, l3) = cache_sizes();
    cpu.l1_kb = l1;
    cpu.l2_kb = l2;
    cpu.l3_kb = l3;

    // 频率：cpufreq（kHz）优先，缺失回落到 cpuinfo 的 cpu MHz
    let cur: Vec<u64> = list_dir("/sys/devices/system/cpu")
        .into_iter()
        .filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("cpu") && n.to_string_lossy()[3..].parse::<u32>().is_ok()).unwrap_or(false))
        .filter_map(|p| read_u64(p.join("cpufreq/scaling_cur_freq")))
        .collect();
    if !cur.is_empty() {
        let avg = cur.iter().sum::<u64>() as f64 / cur.len() as f64 / 1000.0;
        cpu.current_mhz = Some(round1(avg));
        cpu.avg_freq_mhz = Some(round1(avg));
    } else if let Some(m) = info.first_mhz {
        cpu.current_mhz = Some(round1(m));
        cpu.avg_freq_mhz = Some(round1(m));
    }
    let base = read_u64("/sys/devices/system/cpu/cpu0/cpufreq/base_frequency")
        .map(|k| k as f64 / 1000.0)
        .or(info.first_mhz);
    cpu.base_mhz = base.map(round1);
    let maxf = read_u64("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")
        .map(|k| k as f64 / 1000.0);
    cpu.max_freq_mhz = maxf.map(round1);

    // CPU 使用率 / 内核占比（两次采样差分）
    if a.cpu.len() >= 2 && b.cpu.len() == a.cpu.len() {
        let mut total_sum = 0u64;
        let mut kernel_sum = 0u64;
        for i in 1..a.cpu.len() {
            let d: Vec<u64> = (0..8).map(|j| b.cpu[i][j].saturating_sub(a.cpu[i][j])).collect();
            let total: u64 = d.iter().sum();
            if total == 0 {
                cpu.core_usage.push(0.0);
                cpu.core_kernel.push(0.0);
                continue;
            }
            let idle = d[3] + d[4];
            let kern = d[2] + d[5] + d[6];
            total_sum += total;
            kernel_sum += kern;
            cpu.core_usage.push(round1((100.0 * (total - idle) as f64 / total as f64).clamp(0.0, 100.0)));
            cpu.core_kernel.push(round1((100.0 * kern as f64 / total as f64).clamp(0.0, 100.0)));
        }
        if total_sum > 0 {
            cpu.kernel_percent = Some(round1(100.0 * kernel_sum as f64 / total_sum as f64));
        }
    }
    let _ = dt;

    // 温度 / 电压 / 温度上限：hwmon（coretemp / k10temp / zenpower / cpu_thermal）
    let mut cpu_temp: Option<f64> = None;
    let mut core_temps: Vec<f64> = Vec::new();
    let mut limit: Option<f64> = None;
    let mut voltage: Option<f64> = None;
    for h in list_dir("/sys/class/hwmon") {
        let name = read_trim(h.join("name")).unwrap_or_default().to_ascii_lowercase();
        let is_cpu_chip = name.contains("coretemp")
            || name.contains("k10temp")
            || name.contains("zenpower")
            || name.contains("cpu_thermal")
            || name.contains("soc_thermal");
        for f in list_dir(h.to_string_lossy().as_ref()) {
            let Some(fname) = f.file_name().map(|n| n.to_string_lossy().to_string()) else {
                continue;
            };
            if is_cpu_chip && fname.starts_with("temp") && fname.ends_with("_input") {
                if let Some(raw) = read_f64(&f) {
                    let c = round1(raw / 1000.0);
                    let base = fname.trim_end_matches("_input");
                    let label = read_trim(h.join(format!("{base}_label"))).unwrap_or_default();
                    let label_l = label.to_ascii_lowercase();
                    if label_l.contains("package") || label_l.contains("tdie") || label_l.contains("tctl") || label_l.contains("phys id 0") {
                        if cpu_temp.is_none() {
                            cpu_temp = Some(c);
                        }
                    } else if label_l.starts_with("core") || label_l.starts_with("physical id") {
                        core_temps.push(c);
                    }
                    if cpu_temp.is_none() && core_temps.is_empty() {
                        cpu_temp = Some(c);
                    }
                    for suf in ["_crit", "_max"] {
                        if let Some(t) = read_f64(h.join(format!("{base}{suf}"))) {
                            let tc = t / 1000.0;
                            if (40.0..=130.0).contains(&tc) {
                                limit = Some(limit.map_or(tc, |v: f64| v.max(tc)));
                            }
                        }
                    }
                }
            } else if fname.starts_with("in") && fname.ends_with("_input") {
                let base = fname.trim_end_matches("_input");
                let label = read_trim(h.join(format!("{base}_label"))).unwrap_or_default().to_ascii_lowercase();
                if voltage.is_none() && (label.contains("vcore") || label.contains("cpu") || name.contains("coretemp")) {
                    if let Some(raw) = read_f64(&f) {
                        // hwmon 电压单位毫伏
                        if (200.0..=2500.0).contains(&raw) {
                            voltage = Some((raw / 1000.0 * 1000.0).round() / 1000.0);
                        }
                    }
                }
            }
        }
    }
    // thermal_zone 兜底（温度 + critical trip 上限）
    for z in list_dir("/sys/class/thermal") {
        let Some(zname) = z.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if !zname.starts_with("thermal_zone") {
            continue;
        }
        let ty = read_trim(z.join("type")).unwrap_or_default().to_ascii_lowercase();
        if let Some(raw) = read_f64(z.join("temp")) {
            let c = raw / 1000.0;
            if (5.0..=125.0).contains(&c) && cpu_temp.is_none() && (ty.contains("x86_pkg") || ty.contains("cpu") || ty.contains("acpitz") || ty.contains("soc")) {
                cpu_temp = Some(round1(c));
            }
        }
        for tf in list_dir(z.to_string_lossy().as_ref()) {
            let Some(tn) = tf.file_name().map(|n| n.to_string_lossy().to_string()) else {
                continue;
            };
            if tn.starts_with("trip_point_") && tn.ends_with("_type") {
                if read_trim(&tf).map(|t| t == "critical").unwrap_or(false) {
                    let base = tn.trim_end_matches("_type");
                    if let Some(t) = read_f64(z.join(format!("{base}_temp"))) {
                        let tc = t / 1000.0;
                        if (40.0..=130.0).contains(&tc) {
                            limit = Some(limit.map_or(tc, |v: f64| v.max(tc)));
                        }
                    }
                }
            }
        }
    }
    cpu.temperature_c = cpu_temp;
    cpu.core_temps_c = core_temps;
    cpu.temperature_limit_c = limit;
    cpu.core_voltage_v = voltage;

    // RAPL：功耗（两次能量差）+ PL1/PL2
    if a.rapl.len() == b.rapl.len() && !a.rapl.is_empty() && dt > 0.01 {
        let mut sum_w = 0.0f64;
        let mut any = false;
        for (i, (_, eb)) in b.rapl.iter().enumerate() {
            if let Some((_, ea)) = a.rapl.iter().find(|(n, _)| n == &b.rapl[i].0) {
                let de = eb.saturating_sub(*ea) as f64; // 微焦
                sum_w += de / 1_000_000.0 / dt;
                any = true;
            }
        }
        if any && sum_w > 0.0 {
            cpu.power_w = Some(round1(sum_w));
        }
    }
    let rapl0 = Path::new("/sys/class/powercap/intel-rapl:0");
    let limit_uw = |i: usize| read_f64(rapl0.join(format!("constraint_{i}_power_limit_uw")));
    let window_us = |i: usize| read_u64(rapl0.join(format!("constraint_{i}_time_window_us")));
    cpu.pl1_w = limit_uw(0).map(|v| round1(v / 1_000_000.0));
    cpu.pl1_time_window_ms = window_us(0).map(|v| (v / 1000) as i64);
    cpu.pl2_w = limit_uw(1).map(|v| round1(v / 1_000_000.0));
    cpu.pl2_time_window_ms = window_us(1).map(|v| (v / 1000) as i64);

    snap.cpu = Some(cpu);
}

/// 解析 `/proc/meminfo` 为 KB 值表。
fn parse_meminfo() -> HashMap<String, i64> {
    let mut out = HashMap::new();
    let Ok(text) = fs::read_to_string("/proc/meminfo") else {
        return out;
    };
    for line in text.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let v = rest.split_whitespace().next().and_then(|x| x.parse::<i64>().ok());
        if let Some(v) = v {
            out.insert(k.trim().to_string(), v);
        }
    }
    out
}

/// `/proc/iomem` 中 `System RAM` 区间总字节数（物理可用地址范围合计）。
///
/// 非 root 时内核可能把地址清零导致合计为 0，调用方按「无差值」处理。
fn iomem_system_ram_bytes() -> i64 {
    let Ok(text) = fs::read_to_string("/proc/iomem") else {
        return 0;
    };
    let mut total = 0i64;
    for line in text.lines() {
        let Some((range, rest)) = line.split_once(" : ") else {
            continue;
        };
        if rest.trim() != "System RAM" {
            continue;
        }
        let Some((a, b)) = range.trim().split_once('-') else {
            continue;
        };
        if let (Ok(s), Ok(e)) = (u64::from_str_radix(a.trim(), 16), u64::from_str_radix(b.trim(), 16)) {
            if e >= s {
                total = total.saturating_add((e - s + 1) as i64);
            }
        }
    }
    total
}

/// 汇总内存字段。
fn fill_memory(snap: &mut PerfSnapshot) {
    let m = parse_meminfo();
    if m.is_empty() {
        return;
    }
    let kb = |k: &str| m.get(k).map(|v| v.saturating_mul(1024));
    let mut mem = Memory::default();
    let total = kb("MemTotal");
    let free = kb("MemFree");
    let cached = m.get("Cached").copied().unwrap_or(0).saturating_add(m.get("SReclaimable").copied().unwrap_or(0));
    let avail = kb("MemAvailable").or_else(|| Some(free.unwrap_or(0) + cached));
    mem.total_bytes = total;
    mem.visible_bytes = total;
    // 硬件保留 = /proc/iomem 的 System RAM 合计 − MemTotal（差值在合理范围才采信，否则记 0）
    if let Some(t) = total {
        let ram = iomem_system_ram_bytes();
        mem.hardware_reserved_bytes = Some(if ram > t && ram - t <= ram / 3 { ram - t } else { 0 });
    }
    mem.free_bytes = free;
    mem.available_bytes = avail;
    mem.cache_bytes = Some(cached.saturating_mul(1024));
    if let (Some(a), Some(f)) = (avail, free) {
        mem.standby_bytes = Some((a - f).max(0));
    }
    mem.modified_bytes = Some((m.get("Dirty").copied().unwrap_or(0) + m.get("Writeback").copied().unwrap_or(0)).saturating_mul(1024));
    mem.committed_bytes = kb("Committed_AS");
    mem.commit_limit_bytes = kb("CommitLimit");
    mem.pool_paged_bytes = kb("Slab");
    mem.pool_nonpaged_bytes = kb("SUnreclaim");
    mem.compressed_bytes = kb("Zswap").or(Some(0));
    snap.memory = Some(mem);
}

/// 判断磁盘设备名是否需要跳过（虚拟/只读/非物理块设备）。
fn skip_block(name: &str) -> bool {
    ["loop", "ram", "zram", "sr", "fd", "dm-", "md"].iter().any(|p| name.starts_with(p))
}

/// 根据设备路径推断总线类型。
fn infer_bus(name: &str, real: &str) -> Option<String> {
    let n = name.to_ascii_lowercase();
    if n.starts_with("nvme") {
        return Some("NVMe".to_string());
    }
    if n.starts_with("mmcblk") {
        return Some("MMC".to_string());
    }
    if real.contains("/usb") {
        return Some("USB".to_string());
    }
    if real.contains("virtio") || n.starts_with("vd") {
        return Some("Virtual".to_string());
    }
    if real.contains("/ata") || real.contains("ahci") || real.contains("/sata") {
        return Some("SATA".to_string());
    }
    None
}

/// lsblk `-P` 行解析：`KEY="value" KEY2="value2"`。
fn parse_lsblk_pairs(line: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = line.trim();
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().to_string();
        let after = &rest[eq + 1..];
        if let Some(stripped) = after.strip_prefix('"') {
            if let Some(end) = stripped.find('"') {
                out.insert(key, stripped[..end].to_string());
                rest = stripped[end + 1..].trim_start();
                continue;
            }
        }
        break;
    }
    out
}

/// lsblk 设备树：name → (pkname, mountpoint)。
fn lsblk_tree() -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Some(text) = cmd_output("lsblk", &["-nr", "-o", "NAME,PKNAME,MOUNTPOINT"]) else {
        return out;
    };
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let parts: Vec<&str> = t.splitn(3, char::is_whitespace).collect();
        let name = parts.first().copied().unwrap_or("").to_string();
        let mut rest = t[name.len()..].trim_start();
        let parent;
        if parts.len() >= 2 && !rest.is_empty() && !rest.starts_with('/') {
            let (p, r) = rest.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim_start())).unwrap_or((rest, ""));
            parent = p.to_string();
            rest = r;
        } else {
            parent = String::new();
        }
        out.insert(name, (parent, rest.trim().to_string()));
    }
    out
}

/// 判断设备树节点是否属于指定整盘（沿 PKNAME 回溯）。
fn descends_from(dev: &str, disk: &str, tree: &HashMap<String, (String, String)>) -> bool {
    let mut cur = dev.to_string();
    for _ in 0..8 {
        if cur == disk {
            return true;
        }
        match tree.get(&cur) {
            Some((p, _)) if !p.is_empty() => cur = p.clone(),
            _ => break,
        }
    }
    false
}

/// 汇总磁盘字段。
fn fill_disks(snap: &mut PerfSnapshot, a: &Sample, b: &Sample, dt: f64) {
    // 挂载点：设备名 → 挂载点列表
    let mut mounts: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(text) = fs::read_to_string("/proc/mounts") {
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 2 {
                if let Some(dev) = f[0].strip_prefix("/dev/") {
                    mounts.entry(dev.to_string()).or_default().push(f[1].to_string());
                }
            }
        }
    }
    // 分区：分区名 → 整盘名
    let mut part_parent: HashMap<String, String> = HashMap::new();
    for blk in list_dir("/sys/block") {
        let Some(bn) = blk.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        for p in list_dir(blk.to_string_lossy().as_ref()) {
            if p.join("partition").is_file() {
                if let Some(pn) = p.file_name().map(|n| n.to_string_lossy().to_string()) {
                    part_parent.insert(pn, bn.clone());
                }
            }
        }
    }
    // lsblk 兜底：整盘属性（-P 成对格式，MODEL 可含空格）
    let mut ls_info: HashMap<String, HashMap<String, String>> = HashMap::new();
    if which("lsblk") {
        if let Some(text) = cmd_output("lsblk", &["-dn", "-P", "-o", "NAME,SERIAL,MODEL,REV,PTTYPE"]) {
            for line in text.lines() {
                let m = parse_lsblk_pairs(line);
                if let Some(n) = m.get("NAME") {
                    ls_info.insert(n.clone(), m);
                }
            }
        }
    }
    let tree = lsblk_tree();
    let has_smartctl = which("smartctl");

    let mut disks = Vec::new();
    let mut idx = 0i64;
    for blk in list_dir("/sys/block") {
        let Some(bn) = blk.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if skip_block(&bn) || blk.join("partition").is_file() {
            continue;
        }
        let mut d = Disk::default();
        d.index = Some(idx);
        idx += 1;
        d.device = Some(bn.clone());
        if let Some(sz) = read_u64(blk.join("size")) {
            d.size_bytes = Some((sz * 512) as i64);
        }
        let rot = read_u64(blk.join("queue/rotational"));
        d.logical_sector_bytes = read_u64(blk.join("queue/logical_block_size")).map(|v| v as i64);
        d.physical_sector_bytes = read_u64(blk.join("queue/physical_block_size")).map(|v| v as i64);
        let real = fs::canonicalize(&blk).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let bus = infer_bus(&bn, &real);
        if let Some(r) = rot {
            if r == 0 || bus.as_deref() != Some("Virtual") {
                d.media_type = Some(if r == 0 { "SSD".to_string() } else { "HDD".to_string() });
            }
        }
        d.bus_type = bus;
        let devdir = blk.join("device");
        d.model = read_trim(devdir.join("model")).filter(|s| !s.is_empty());
        d.serial = read_trim(devdir.join("serial")).filter(|s| !s.is_empty());
        let fw = read_trim(devdir.join("firmware_rev")).or_else(|| read_trim(devdir.join("rev")));
        d.firmware = fw.filter(|s| !s.is_empty());
        if let Some(info) = ls_info.get(&bn) {
            if d.model.is_none() {
                d.model = info.get("MODEL").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            }
            if d.serial.is_none() {
                d.serial = info.get("SERIAL").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            }
            if d.firmware.is_none() {
                d.firmware = info.get("REV").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            }
            if let Some(pt) = info.get("PTTYPE").map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()) {
                d.partition_style = Some(pt);
            }
        }
        // 卷 / 挂载点
        let mut volumes: Vec<String> = Vec::new();
        for (part, parent) in &part_parent {
            if parent == &bn {
                if let Some(mps) = mounts.get(part) {
                    for mp in mps {
                        if !volumes.contains(mp) {
                            volumes.push(mp.clone());
                        }
                    }
                }
            }
        }
        if let Some(mps) = mounts.get(&bn) {
            for mp in mps {
                if !volumes.contains(mp) {
                    volumes.push(mp.clone());
                }
            }
        }
        for (name, (_, mp)) in &tree {
            if mp.starts_with('/') && descends_from(name, &bn, &tree) && !volumes.contains(mp) {
                volumes.push(mp.clone());
            }
        }
        volumes.sort();
        d.volumes = volumes;
        // 计数器差分
        if let (Some(sa), Some(sb)) = (a.disk.get(&bn), b.disk.get(&bn)) {
            let d_read = sb[1].saturating_sub(sa[1]);
            let d_write = sb[3].saturating_sub(sa[3]);
            let d_io = sb[4].saturating_sub(sa[4]);
            if dt > 0.01 {
                d.read_kbps = Some(round2(d_read as f64 * 512.0 / 1024.0 / dt));
                d.write_kbps = Some(round2(d_write as f64 * 512.0 / 1024.0 / dt));
                d.active_percent = Some(round1((100.0 * d_io as f64 / (dt * 1000.0)).clamp(0.0, 100.0)));
                let io_count = sb[0].saturating_sub(sa[0]) + sb[2].saturating_sub(sa[2]);
                if io_count > 0 {
                    d.avg_response_ms = Some(round2(d_io as f64 / io_count as f64));
                }
            }
            d.read_total_bytes = Some((sb[1] * 512) as i64);
            d.write_total_bytes = Some((sb[3] * 512) as i64);
        }
        // SMART（smartctl 存在时）
        if has_smartctl {
            let dev = format!("/dev/{bn}");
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

/// NVIDIA GPU（nvidia-smi，可选字段缺失时返回 None）。
fn fill_nvidia_gpus() -> Vec<Gpu> {
    let mut out = Vec::new();
    if !which("nvidia-smi") {
        return out;
    }
    let query = "name,memory.total,memory.used,utilization.gpu,temperature.gpu,fan.speed,power.draw,power.limit,clocks.current.graphics,clocks.max.graphics,clocks.current.memory,clocks.max.memory,driver_version";
    let qarg = format!("--query-gpu={query}");
    let Some(text) = cmd_output("nvidia-smi", &[qarg.as_str(), "--format=csv,noheader,nounits"]) else {
        return out;
    };
    let mut v = parse_nvidia_csv(&text);
    // 温度上限（部分驱动支持 temperature.gpu.tlimit）
    if let Some(tt) = cmd_output(
        "nvidia-smi",
        &["--query-gpu=temperature.gpu.tlimit", "--format=csv,noheader,nounits"],
    ) {
        for (i, line) in tt.lines().enumerate() {
            if let Some(g) = v.get_mut(i) {
                if let Some(t) = parse_smi_num(line) {
                    g.max_temperature_c = Some(t);
                }
            }
        }
    }
    out.append(&mut v);
    out
}

fn parse_smi_num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t.contains("N/A") || t.contains("Not Supported") {
        return None;
    }
    t.parse::<f64>().ok()
}

fn parse_nvidia_csv(text: &str) -> Vec<Gpu> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if f.len() < 13 || f[0].is_empty() {
            continue;
        }
        let mib = |s: &str| parse_smi_num(s).map(|v| (v * 1_048_576.0) as i64);
        let mut g = Gpu::default();
        g.name = Some(f[0].to_string());
        g.vendor = Some("NVIDIA".to_string());
        g.memory_total = mib(f[1]);
        g.memory_used = mib(f[2]);
        g.usage_percent = parse_smi_num(f[3]);
        g.temperature_c = parse_smi_num(f[4]);
        g.fan_percent = parse_smi_num(f[5]);
        g.power_w = parse_smi_num(f[6]);
        g.power_limit_w = parse_smi_num(f[7]);
        g.core_freq_mhz = parse_smi_num(f[8]);
        g.max_core_freq_mhz = parse_smi_num(f[9]);
        g.mem_freq_mhz = parse_smi_num(f[10]);
        g.max_mem_freq_mhz = parse_smi_num(f[11]);
        if !f[12].is_empty() && !f[12].contains("N/A") {
            g.driver_version = Some(f[12].to_string());
        }
        out.push(g);
    }
    out
}

/// DRM 显卡（AMD / Intel 等 sysfs 可读的字段）。
fn fill_drm_gpus() -> Vec<Gpu> {
    let mut out = Vec::new();
    for c in list_dir("/sys/class/drm") {
        let Some(cn) = c.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if !cn.starts_with("card") || cn.contains('-') {
            continue;
        }
        let dev = c.join("device");
        if !dev.exists() {
            continue;
        }
        let vendor_id = read_trim(dev.join("vendor")).unwrap_or_default().to_ascii_lowercase();
        let vendor = match vendor_id.as_str() {
            "0x10de" => "nvidia",
            "0x1002" | "0x1022" => "amd",
            "0x8086" => "intel",
            "0x106b" => "apple",
            _ => continue, // 虚拟 VGA（cirrus / qxl / vmware 等）不计入 GPU 列表
        };
        let device_id = read_trim(dev.join("device")).unwrap_or_default();
        let driver = fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
        let mut g = Gpu::default();
        g.name = Some(format!("{} GPU ({})", vendor.to_uppercase(), device_id));
        g.vendor = Some(vendor.to_string());
        g.driver_version = driver;
        g.usage_percent = read_f64(dev.join("gpu_busy_percent"));
        g.memory_total = read_u64(dev.join("mem_info_vram_total")).map(|v| v as i64);
        g.memory_used = read_u64(dev.join("mem_info_vram_used")).map(|v| v as i64);
        // 共享显存（AMD amdgpu 的 GTT 占用；其它驱动无对应 sysfs 属性时保持 null）
        g.shared_used = read_u64(dev.join("mem_info_gtt_used")).map(|v| v as i64);
        for h in list_dir(dev.join("hwmon").to_string_lossy().as_ref()) {
            if let Some(t) = read_f64(h.join("temp1_input")) {
                g.temperature_c = Some(round1(t / 1000.0));
            }
            if let Some(p) = read_f64(h.join("power1_average")).or_else(|| read_f64(h.join("power1_input"))) {
                g.power_w = Some(round1(p / 1_000_000.0));
            }
            if let Some(f) = read_f64(h.join("freq1_input")) {
                g.core_freq_mhz = Some(round1(f / 1_000_000.0));
            }
            if let Some(f) = read_f64(h.join("freq2_input")) {
                g.mem_freq_mhz = Some(round1(f / 1_000_000.0));
            }
        }
        out.push(g);
    }
    out
}

/// 汇总 GPU：nvidia-smi 优先，其余 DRM 卡按厂商保留。
fn fill_gpus(snap: &mut PerfSnapshot) {
    let nv = fill_nvidia_gpus();
    let has_nv = !nv.is_empty();
    let mut gpus = nv;
    for g in fill_drm_gpus() {
        if has_nv && g.vendor.as_deref() == Some("nvidia") {
            continue;
        }
        gpus.push(g);
    }
    snap.gpus = gpus;
}

/// 汇总电池（`/sys/class/power_supply/BAT*`）。
fn fill_batteries(snap: &mut PerfSnapshot) {
    let mut out = Vec::new();
    for b in list_dir("/sys/class/power_supply") {
        let Some(bn) = b.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if !(bn.starts_with("BAT") || bn.eq_ignore_ascii_case("battery")) {
            continue;
        }
        let ty = read_trim(b.join("type")).unwrap_or_default();
        if !ty.eq_ignore_ascii_case("Battery") {
            continue;
        }
        let mut bat = Battery::default();
        bat.name = Some(bn);
        bat.state = read_trim(b.join("status")).map(|s| s.to_ascii_lowercase());
        bat.percentage = read_f64(b.join("capacity"));
        bat.voltage_v = read_f64(b.join("voltage_now")).map(|v| round1(v / 1_000_000.0));
        let charge_full = read_f64(b.join("charge_full")).map(|v| round1(v / 1000.0));
        let energy_full = read_f64(b.join("energy_full")).map(|v| round1(v / 1000.0));
        bat.full_charge_mah = charge_full.or(energy_full);
        bat.design_mah = read_f64(b.join("charge_full_design")).map(|v| round1(v / 1000.0))
            .or_else(|| read_f64(b.join("energy_full_design")).map(|v| round1(v / 1000.0)));
        bat.cycle_count = read_u64(b.join("cycle_count")).map(|v| v as i64);
        bat.temperature_c = read_f64(b.join("temp")).map(|v| round1(v / 10.0));
        bat.chemistry = read_trim(b.join("technology")).filter(|s| !s.is_empty());
        bat.manufacturer = read_trim(b.join("manufacturer")).filter(|s| !s.is_empty());
        bat.model = read_trim(b.join("model_name")).filter(|s| !s.is_empty());
        bat.serial = read_trim(b.join("serial_number")).filter(|s| !s.is_empty());
        bat.time_to_empty_sec = read_u64(b.join("time_to_empty_now")).map(|v| v as i64);
        bat.time_to_full_sec = read_u64(b.join("time_to_full_now")).map(|v| v as i64);
        out.push(bat);
    }
    snap.batteries = out;
}

/// 汇总网卡实时吞吐（`/proc/net/dev` 两次采样差分）。
fn fill_nets(snap: &mut PerfSnapshot, a: &Sample, b: &Sample, dt: f64) {
    if dt <= 0.01 {
        return;
    }
    let mut out = Vec::new();
    for (name, (rb, tb)) in &b.net {
        let Some((ra, ta)) = a.net.get(name) else {
            continue;
        };
        out.push(Net {
            name: name.clone(),
            rx_kbps: Some(round2(rb.saturating_sub(*ra) as f64 * 8.0 / 1000.0 / dt)),
            tx_kbps: Some(round2(tb.saturating_sub(*ta) as f64 * 8.0 / 1000.0 / dt)),
        });
    }
    snap.nets = out;
}

/// 采集一次 Linux 性能扩展快照。
pub(crate) fn collect() -> Result<PerfSnapshot, String> {
    let mut snap = PerfSnapshot::default();
    snap.source = Some("local-linux".to_string());
    let t0 = Instant::now();
    let a = take_sample();
    let t1 = Instant::now();
    std::thread::sleep(Duration::from_millis(WINDOW_MS));
    let b = take_sample();
    let t2 = Instant::now();
    let dt = t2.duration_since(t1).as_secs_f64().max(0.05);
    let _ = t0;
    fill_cpu(&mut snap, &a, &b, dt);
    fill_memory(&mut snap);
    fill_disks(&mut snap, &a, &b, dt);
    fill_gpus(&mut snap);
    fill_batteries(&mut snap);
    fill_nets(&mut snap, &a, &b, dt);
    Ok(snap)
}
