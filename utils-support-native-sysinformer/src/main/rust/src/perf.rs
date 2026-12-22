//! 主机性能扩展快照（`perf.snapshot` op）——跨平台公共模型与工具。
//!
//! # 定位
//! `HostPerfService`（门户）的「本机三平台」原生采集实现：由 `perf.snapshot` 一次返回与
//! Java `PerfSnapshotVO` 同名（camelCase）的 JSON，Java 侧直接反序列化即可。
//!
//! * Windows → [`crate::perf_platform`]（`perf_windows.rs`）
//! * Linux   → `perf_linux.rs`（`/proc`、`/sys`、块设备首扇区直读，可选 `smartctl`/`nvidia-smi`）
//! * macOS   → `perf_macos.rs`（`sysctlbyname` / Mach / IOKit / DiskArbitration / `getfsstat` 直调，
//!   可选 `powermetrics`（仅 root）/ `smartctl`）
//!
//! # 口径
//! 与 `LinuxPerfScript` / `win-perf-agent.ps1` 一致：**取不到即 `null`，不填 0 冒充**；
//! 列表类字段（`coreUsage` / `volumes` / `engines`）无数据时为空数组。

use serde::Serialize;
use std::process::Command;

/// 主机性能扩展快照（字段与 Java `PerfSnapshotVO` 一一对应）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PerfSnapshot {
    pub source: Option<String>,
    pub collected_at: Option<String>,
    pub cpu: Option<Cpu>,
    pub memory: Option<Memory>,
    pub disks: Vec<Disk>,
    pub gpus: Vec<Gpu>,
    pub batteries: Vec<Battery>,
    pub nets: Vec<Net>,
}

/// 处理器规格与计数器。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Cpu {
    pub vendor: Option<String>,
    pub family: Option<String>,
    pub model: Option<String>,
    pub stepping: Option<String>,
    pub microcode: Option<String>,
    pub sockets: Option<i64>,
    pub physical_cores: Option<i64>,
    pub logical_cores: Option<i64>,
    pub base_mhz: Option<f64>,
    pub virtualization: Option<bool>,
    pub l1_kb: Option<i64>,
    pub l2_kb: Option<i64>,
    pub l3_kb: Option<i64>,
    pub kernel_percent: Option<f64>,
    pub core_usage: Vec<f64>,
    pub core_kernel: Vec<f64>,
    pub temperature_limit_c: Option<f64>,
    pub current_mhz: Option<f64>,
    pub avg_freq_mhz: Option<f64>,
    pub max_freq_mhz: Option<f64>,
    pub power_w: Option<f64>,
    pub pl1_w: Option<f64>,
    pub pl2_w: Option<f64>,
    pub pl1_time_window_ms: Option<i64>,
    pub pl2_time_window_ms: Option<i64>,
    pub tdp_w: Option<f64>,
    pub core_voltage_v: Option<f64>,
    pub ring_freq_mhz: Option<f64>,
    pub ring_max_freq_mhz: Option<f64>,
    pub ring_min_freq_mhz: Option<f64>,
    pub ring_ratio: Option<f64>,
    pub avg_effective_freq_mhz: Option<f64>,
    pub temperature_c: Option<f64>,
    pub core_temps_c: Vec<f64>,
    pub instruction_sets: Vec<String>,
}

/// 内存构成。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Memory {
    pub total_bytes: Option<i64>,
    pub visible_bytes: Option<i64>,
    pub hardware_reserved_bytes: Option<i64>,
    pub available_bytes: Option<i64>,
    pub cache_bytes: Option<i64>,
    pub committed_bytes: Option<i64>,
    pub commit_limit_bytes: Option<i64>,
    pub pool_paged_bytes: Option<i64>,
    pub pool_nonpaged_bytes: Option<i64>,
    pub modified_bytes: Option<i64>,
    pub standby_bytes: Option<i64>,
    pub free_bytes: Option<i64>,
    pub compressed_bytes: Option<i64>,
}

/// 物理磁盘。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Disk {
    pub index: Option<i64>,
    pub device: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub bus_type: Option<String>,
    pub media_type: Option<String>,
    pub size_bytes: Option<i64>,
    pub health: Option<String>,
    pub partition_style: Option<String>,
    pub volumes: Vec<String>,
    pub active_percent: Option<f64>,
    pub avg_response_ms: Option<f64>,
    pub read_kbps: Option<f64>,
    pub write_kbps: Option<f64>,
    pub read_total_bytes: Option<i64>,
    pub write_total_bytes: Option<i64>,
    pub temperature_c: Option<f64>,
    pub temperature_max_c: Option<f64>,
    pub critical_temperature_c: Option<f64>,
    pub wear_percent: Option<f64>,
    pub power_on_hours: Option<i64>,
    pub power_cycles: Option<i64>,
    pub unsafe_shutdowns: Option<i64>,
    pub spare_percent: Option<f64>,
    pub spare_threshold_percent: Option<f64>,
    pub read_errors_uncorrected: Option<f64>,
    pub write_errors_uncorrected: Option<f64>,
    pub media_errors: Option<i64>,
    pub error_log_entries: Option<i64>,
    pub controller_busy_minutes: Option<i64>,
    pub host_read_commands: Option<i64>,
    pub host_write_commands: Option<i64>,
    pub data_units_read: Option<i64>,
    pub data_units_written: Option<i64>,
    pub sensor1_c: Option<f64>,
    pub sensor2_c: Option<f64>,
    pub warning_temp_time_min: Option<i64>,
    pub critical_temp_time_min: Option<i64>,
    pub thermal_mgmt_t1_transitions: Option<i64>,
    pub thermal_mgmt_t2_transitions: Option<i64>,
    pub thermal_mgmt_t1_time_min: Option<i64>,
    pub thermal_mgmt_t2_time_min: Option<i64>,
    pub logical_sector_bytes: Option<i64>,
    pub physical_sector_bytes: Option<i64>,
}

/// 显示适配器。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Gpu {
    pub name: Option<String>,
    pub vendor: Option<String>,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub usage_percent: Option<f64>,
    pub memory_total: Option<i64>,
    pub memory_used: Option<i64>,
    pub shared_used: Option<i64>,
    pub temperature_c: Option<f64>,
    pub max_temperature_c: Option<f64>,
    pub fan_percent: Option<f64>,
    pub power_w: Option<f64>,
    pub power_limit_w: Option<f64>,
    pub core_freq_mhz: Option<f64>,
    pub max_core_freq_mhz: Option<f64>,
    pub mem_freq_mhz: Option<f64>,
    pub max_mem_freq_mhz: Option<f64>,
    pub direct_x_version: Option<String>,
    pub engines: Vec<Engine>,
}

/// GPU 引擎利用率。
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct Engine {
    #[serde(rename = "type")]
    pub kind: String,
    pub utilization: Option<f64>,
}

/// 电池。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Battery {
    pub name: Option<String>,
    pub percentage: Option<f64>,
    pub state: Option<String>,
    pub voltage_v: Option<f64>,
    pub full_charge_mah: Option<f64>,
    pub design_mah: Option<f64>,
    pub cycle_count: Option<i64>,
    pub temperature_c: Option<f64>,
    pub manufacture_date: Option<String>,
    pub time_to_empty_sec: Option<i64>,
    pub time_to_full_sec: Option<i64>,
    pub chemistry: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
}

/// 网络接口实时吞吐。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Net {
    pub name: String,
    pub rx_kbps: Option<f64>,
    pub tx_kbps: Option<f64>,
}

/// 取某条命令的 stdout（仅成功 exit 0 时返回）。
///
/// # 参数
/// * `prog` - 可执行文件名
/// * `args` - 参数列表
///
/// # 返回值
/// 标准输出文本；命令不存在或失败返回 `None`
pub(crate) fn cmd_output(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// PATH 中是否存在某可执行文件。
///
/// # 参数
/// * `prog` - 可执行文件名（Windows 自动补 `.exe`）
///
/// # 返回值
/// 存在返回 true
pub(crate) fn which(prog: &str) -> bool {
    let mut names = vec![prog.to_string()];
    if cfg!(target_os = "windows") {
        names.push(format!("{prog}.exe"));
    }
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        for n in &names {
            if dir.join(n).is_file() {
                return true;
            }
        }
    }
    false
}

/// 采集时间戳（UTC，ISO-8601 `YYYY-MM-DDTHH:MM:SSZ`）。
/// 由 `std::time::UNIX_EPOCH` 起算，纯整数历法换算（Howard Hinnant civil_from_days），
/// 不引入 chrono；上层 `NativePerfCollector` 会按本机时区覆盖，此值仅用于 native 独立调用时的自洽时间戳。
pub(crate) fn now_utc_text() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    fmt_utc(secs)
}

/// Unix 秒 → UTC ISO-8601 `YYYY-MM-DDTHH:MM:SSZ`（纯函数，便于单测历法换算）。
pub(crate) fn fmt_utc(secs: i64) -> String {
    let (days, sod) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// 从 Unix 天数（1970-01-01=0）推公历年月日。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 用 sysinfo 两次采样计算每网卡实时吞吐（kbps）。
///
/// # 参数
/// * `window_ms` - 采样窗口（毫秒）
///
/// # 返回值
/// 网卡吞吐列表（按名称排序）
pub(crate) fn nets_rates(window_ms: u64) -> Vec<Net> {
    use sysinfo::Networks;
    let mut nets = Networks::new_with_refreshed_list();
    if window_ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(window_ms));
    }
    nets.refresh(true);
    let secs = (window_ms.max(1) as f64) / 1000.0;
    let mut out: Vec<Net> = nets
        .list()
        .iter()
        .map(|(name, data)| Net {
            name: name.clone(),
            rx_kbps: Some(round2(data.received() as f64 * 8.0 / 1000.0 / secs)),
            tx_kbps: Some(round2(data.transmitted() as f64 * 8.0 / 1000.0 / secs)),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 四舍五入保留两位小数。
pub(crate) fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// 四舍五入保留一位小数。
pub(crate) fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn num_of(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_i64().map(|x| x as f64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn u64_at(v: &serde_json::Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_u64().map(|x| x as i64)).or_else(|| v.as_f64().map(|x| x as i64))
}

/// 把 `smartctl -j -a` 的 JSON 合并进磁盘读数（Linux / macOS 共用）。
///
/// 只填 JSON 里确实给出的字段，其余保持 `None`；NVMe 健康日志与 ATA SMART 属性表都处理。
pub(crate) fn apply_smart_json(d: &mut Disk, root: &serde_json::Value) {
    if let Some(v) = root.get("model_name").and_then(|x| x.as_str()) {
        if d.model.is_none() && !v.trim().is_empty() {
            d.model = Some(v.trim().to_string());
        }
    }
    if let Some(v) = root.get("serial_number").and_then(|x| x.as_str()) {
        if d.serial.is_none() && !v.trim().is_empty() {
            d.serial = Some(v.trim().to_string());
        }
    }
    if let Some(v) = root.get("firmware_version").and_then(|x| x.as_str()) {
        if d.firmware.is_none() && !v.trim().is_empty() {
            d.firmware = Some(v.trim().to_string());
        }
    }
    if d.size_bytes.is_none() {
        if let Some(v) = root.pointer("/user_capacity/bytes").and_then(u64_at) {
            d.size_bytes = Some(v);
        }
    }
    if let Some(v) = root.pointer("/smart_status/passed").and_then(|x| x.as_bool()) {
        d.health = Some(if v { "Healthy".to_string() } else { "Unhealthy".to_string() });
    }
    if let Some(v) = root.pointer("/temperature/current").and_then(num_of) {
        d.temperature_c = Some(v);
    }
    if let Some(v) = root.get("power_cycle_count").and_then(u64_at) {
        d.power_cycles = Some(v);
    }
    if let Some(v) = root.pointer("/power_on_time/hours").and_then(u64_at) {
        d.power_on_hours = Some(v);
    }
    if let Some(v) = root.get("logical_block_size").and_then(u64_at) {
        if v > 0 {
            d.logical_sector_bytes = Some(v);
        }
    }
    if let Some(v) = root.get("physical_block_size").and_then(u64_at) {
        if v > 0 {
            d.physical_sector_bytes = Some(v);
        }
    }
    if let Some(v) = root.get("rotation_rate").and_then(u64_at) {
        if d.media_type.is_none() {
            d.media_type = Some(if v == 0 { "SSD".to_string() } else { "HDD".to_string() });
        }
    }
    // NVMe 健康日志
    if let Some(log) = root.get("nvme_smart_health_information_log") {
        if let Some(v) = log.get("temperature").and_then(num_of) {
            let c = if v > 200.0 { v - 273.15 } else { v };
            d.temperature_c = Some(round1(c));
        }
        if let Some(v) = log.get("available_spare").and_then(num_of) {
            d.spare_percent = Some(v);
        }
        if let Some(v) = log.get("available_spare_threshold").and_then(num_of) {
            d.spare_threshold_percent = Some(v);
        }
        if let Some(v) = log.get("percentage_used").and_then(num_of) {
            d.wear_percent = Some(v);
        }
        if let Some(v) = log.get("data_units_read").and_then(u64_at) {
            d.data_units_read = Some(v);
        }
        if let Some(v) = log.get("data_units_written").and_then(u64_at) {
            d.data_units_written = Some(v);
        }
        if let Some(v) = log.get("host_read_commands").and_then(u64_at) {
            d.host_read_commands = Some(v);
        }
        if let Some(v) = log.get("host_write_commands").and_then(u64_at) {
            d.host_write_commands = Some(v);
        }
        if let Some(v) = log.get("controller_busy_time").and_then(u64_at) {
            d.controller_busy_minutes = Some(v);
        }
        if let Some(v) = log.get("power_cycles").and_then(u64_at) {
            d.power_cycles = Some(v);
        }
        if let Some(v) = log.get("power_on_hours").and_then(u64_at) {
            d.power_on_hours = Some(v);
        }
        if let Some(v) = log.get("unsafe_shutdowns").and_then(u64_at) {
            d.unsafe_shutdowns = Some(v);
        }
        if let Some(v) = log.get("media_errors").and_then(u64_at) {
            d.media_errors = Some(v);
        }
        if let Some(v) = log.get("num_err_log_entries").and_then(u64_at) {
            d.error_log_entries = Some(v);
        }
        if let Some(v) = log.get("warning_temp_time").and_then(u64_at) {
            d.warning_temp_time_min = Some(v);
        }
        if let Some(v) = log.get("critical_comp_time").and_then(u64_at) {
            d.critical_temp_time_min = Some(v);
        }
        if let Some(v) = log.get("temp_sensor_1").and_then(num_of) {
            if v > 0.0 {
                d.sensor1_c = Some(round1(if v > 200.0 { v - 273.15 } else { v }));
            }
        }
        if let Some(v) = log.get("temp_sensor_2").and_then(num_of) {
            if v > 0.0 {
                d.sensor2_c = Some(round1(if v > 200.0 { v - 273.15 } else { v }));
            }
        }
        if let Some(v) = log.get("thermal_mgmt_t1_transitions").and_then(u64_at) {
            d.thermal_mgmt_t1_transitions = Some(v);
        }
        if let Some(v) = log.get("thermal_mgmt_t2_transitions").and_then(u64_at) {
            d.thermal_mgmt_t2_transitions = Some(v);
        }
        if let Some(v) = log.get("thermal_mgmt_t1_total_time").and_then(u64_at) {
            d.thermal_mgmt_t1_time_min = Some(v);
        }
        if let Some(v) = log.get("thermal_mgmt_t2_total_time").and_then(u64_at) {
            d.thermal_mgmt_t2_time_min = Some(v);
        }
    }
    // ATA SMART 属性表（仅 NVMe 未给出的项）
    if d.temperature_c.is_none() || d.power_on_hours.is_none() || d.power_cycles.is_none() {
        if let Some(table) = root.pointer("/ata_smart_attributes/table").and_then(|x| x.as_array()) {
            for item in table {
                let Some(id) = item.get("id").and_then(u64_at) else {
                    continue;
                };
                let raw = item.pointer("/raw/value").and_then(u64_at);
                match id {
                    // 5 Reallocated_Sector_Ct / 197 Current_Pending_Sector / 198 Offline_Uncorrectable
                    5 | 197 | 198 => {
                        if let Some(v) = raw {
                            let cur = d.read_errors_uncorrected.unwrap_or(0.0) + v as f64;
                            d.read_errors_uncorrected = Some(cur);
                        }
                    }
                    9 => {
                        if d.power_on_hours.is_none() {
                            if let Some(v) = raw {
                                d.power_on_hours = Some(v);
                            }
                        }
                    }
                    12 => {
                        if d.power_cycles.is_none() {
                            if let Some(v) = raw {
                                d.power_cycles = Some(v);
                            }
                        }
                    }
                    177 | 231 => {
                        if d.wear_percent.is_none() {
                            if let Some(v) = item.get("value").and_then(u64_at) {
                                d.wear_percent = Some((100 - v.clamp(0, 100)) as f64);
                            }
                        }
                    }
                    194 | 190 => {
                        if d.temperature_c.is_none() {
                            if let Some(v) = raw {
                                d.temperature_c = Some((v & 0xFF) as f64);
                            }
                        }
                    }
                    187 | 188 => {
                        if let Some(v) = raw {
                            let cur = d.write_errors_uncorrected.unwrap_or(0.0) + v as f64;
                            d.write_errors_uncorrected = Some(cur);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/* ==================== NVMe SMART/Health 日志解析（跨平台共享） ==================== */
//
// Windows 经 `IOCTL_STORAGE_QUERY_PROPERTY`、Linux 经 `NVME_IOCTL_ADMIN_CMD` 各自取到
// NVMe SMART/Health Information Log（512B）与 Identify Controller（4KB）后，统一调用本模块解析。
// 字节布局见 NVMe Base Spec “SMART / Health Information Log” 与 “Identify Controller Data Structure”。
// 口径与其它字段一致：取不到即 `None`，不填 0 冒充。

fn nvme_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn nvme_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// NVMe 128 位小端计数 → i64（超出饱和）。
fn nvme_u128_i64(b: &[u8], off: usize) -> Option<i64> {
    let arr: [u8; 16] = b.get(off..off + 16)?.try_into().ok()?;
    let v = u128::from_le_bytes(arr);
    Some(if v > i64::MAX as u128 { i64::MAX } else { v as i64 })
}

/// NVMe 温度（开尔文）→ 摄氏度；0 表示未上报。
fn nvme_kelvin_to_c(k: u16) -> Option<f64> {
    if k == 0 {
        return None;
    }
    let c = k as f64 - 273.0;
    if (-20.0..=150.0).contains(&c) {
        Some(round1(c))
    } else {
        None
    }
}

/// 解析 NVMe SMART/Health Information Log（LID 0x02，512 字节）填入磁盘字段。
pub(crate) fn apply_nvme_health_log(d: &mut Disk, log: &[u8]) {
    if log.len() < 232 {
        return;
    }
    if let Some(t) = nvme_kelvin_to_c(nvme_u16(log, 1)) {
        d.temperature_c = Some(t);
    }
    d.spare_percent = Some(log[3] as f64);
    d.spare_threshold_percent = Some(log[4] as f64);
    d.wear_percent = Some(log[5] as f64);
    d.data_units_read = nvme_u128_i64(log, 32);
    d.data_units_written = nvme_u128_i64(log, 48);
    d.host_read_commands = nvme_u128_i64(log, 64);
    d.host_write_commands = nvme_u128_i64(log, 80);
    d.controller_busy_minutes = nvme_u128_i64(log, 96);
    d.power_cycles = nvme_u128_i64(log, 112);
    d.power_on_hours = nvme_u128_i64(log, 128);
    d.unsafe_shutdowns = nvme_u128_i64(log, 144);
    d.media_errors = nvme_u128_i64(log, 160);
    d.error_log_entries = nvme_u128_i64(log, 176);
    d.warning_temp_time_min = Some(nvme_u32(log, 192) as i64);
    d.critical_temp_time_min = Some(nvme_u32(log, 196) as i64);
    // 温度传感器 1..8（开尔文）：分别填 sensor1C/sensor2C，最高有效传感器并入 temperatureMaxC
    let mut hottest: Option<f64> = None;
    for i in 0..8 {
        if let Some(c) = nvme_kelvin_to_c(nvme_u16(log, 200 + i * 2)) {
            if i == 0 {
                d.sensor1_c = Some(c);
            } else if i == 1 {
                d.sensor2_c = Some(c);
            }
            hottest = Some(hottest.map_or(c, |h| h.max(c)));
        }
    }
    if let Some(h) = hottest {
        d.temperature_max_c = Some(d.temperature_max_c.map_or(h, |t| t.max(h)));
    }
    d.thermal_mgmt_t1_transitions = Some(nvme_u32(log, 216) as i64);
    d.thermal_mgmt_t2_transitions = Some(nvme_u32(log, 220) as i64);
    d.thermal_mgmt_t1_time_min = Some(nvme_u32(log, 224) as i64);
    d.thermal_mgmt_t2_time_min = Some(nvme_u32(log, 228) as i64);
    // Critical Warning（偏移 0 位图）非 0 → 健康状态降级为 Warning
    if log[0] != 0 {
        d.health = Some("Warning".to_string());
    }
}

/// 从 NVMe Identify Controller（4KB）解析 Critical Composite Temperature（偏移 268，开尔文）。
pub(crate) fn apply_nvme_identify_cctemp(d: &mut Disk, id: &[u8]) {
    if id.len() >= 270 {
        if let Some(c) = nvme_kelvin_to_c(nvme_u16(id, 268)) {
            d.critical_temperature_c = Some(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fmt_utc;

    #[test]
    fn fmt_utc_matches_unix_vectors() {
        // 期望值由独立实现（.NET DateTimeOffset.FromUnixTimeSeconds）对账，覆盖纪元边界、
        // 世纪、闰年闰日（2000-02-29、2024-02-29）、闰年前一日与跨年。
        assert_eq!(fmt_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(fmt_utc(1), "1970-01-01T00:00:01Z");
        assert_eq!(fmt_utc(86_399), "1970-01-01T23:59:59Z");
        assert_eq!(fmt_utc(86_400), "1970-01-02T00:00:00Z");
        assert_eq!(fmt_utc(946_684_800), "2000-01-01T00:00:00Z");
        assert_eq!(fmt_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(fmt_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(fmt_utc(1_704_067_200), "2024-01-01T00:00:00Z");
        assert_eq!(fmt_utc(1_709_164_799), "2024-02-28T23:59:59Z");
        assert_eq!(fmt_utc(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(fmt_utc(1_735_689_600), "2025-01-01T00:00:00Z");
    }

    #[test]
    fn fmt_utc_negative_pre_epoch() {
        // 1969-12-31T23:59:59Z（负秒，div_euclid/rem_euclid 保证不倒退到错误日期）
        assert_eq!(fmt_utc(-1), "1969-12-31T23:59:59Z");
    }
}
