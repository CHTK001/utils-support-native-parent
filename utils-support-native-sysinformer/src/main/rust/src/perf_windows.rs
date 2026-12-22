//! Windows 平台 `perf.snapshot` 实现：WMI（Win32_Processor / 存储命名空间 / GPU 性能计数器 /
//! PerfOS 内存 / 电池 WMI 类）+ CPUID + registry + 可选 `nvidia-smi`。
//!
//! 口径与 `win-perf-agent.ps1` 一致：WMI 查询失败或字段为空时保持 `None`，不填 0 冒充。

use crate::perf::*;
use std::collections::{BTreeMap, HashMap};

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
};

type Row = HashMap<String, wmi::Variant>;

fn v_str(r: &Row, k: &str) -> Option<String> {
    match r.get(k) {
        Some(wmi::Variant::String(s)) => {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        _ => None,
    }
}

fn v_u64(r: &Row, k: &str) -> Option<u64> {
    match r.get(k) {
        Some(wmi::Variant::UI8(x)) => Some(*x),
        Some(wmi::Variant::UI4(x)) => Some(*x as u64),
        Some(wmi::Variant::UI2(x)) => Some(*x as u64),
        Some(wmi::Variant::UI1(x)) => Some(*x as u64),
        Some(wmi::Variant::I8(x)) if *x >= 0 => Some(*x as u64),
        Some(wmi::Variant::I4(x)) if *x >= 0 => Some(*x as u64),
        Some(wmi::Variant::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn v_i64(r: &Row, k: &str) -> Option<i64> {
    match r.get(k) {
        Some(wmi::Variant::I8(x)) => Some(*x),
        Some(wmi::Variant::I4(x)) => Some(*x as i64),
        Some(wmi::Variant::UI8(x)) => Some(*x as i64),
        Some(wmi::Variant::UI4(x)) => Some(*x as i64),
        Some(wmi::Variant::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn v_f64(r: &Row, k: &str) -> Option<f64> {
    match r.get(k) {
        Some(wmi::Variant::R8(x)) => Some(*x),
        Some(wmi::Variant::R4(x)) => Some(*x as f64),
        Some(wmi::Variant::UI8(x)) => Some(*x as f64),
        Some(wmi::Variant::UI4(x)) => Some(*x as f64),
        Some(wmi::Variant::UI2(x)) => Some(*x as f64),
        Some(wmi::Variant::UI1(x)) => Some(*x as f64),
        Some(wmi::Variant::I8(x)) => Some(*x as f64),
        Some(wmi::Variant::I4(x)) => Some(*x as f64),
        Some(wmi::Variant::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn v_bool(r: &Row, k: &str) -> Option<bool> {
    match r.get(k) {
        Some(wmi::Variant::Bool(b)) => Some(*b),
        _ => None,
    }
}

/// 执行 WMI 查询，失败返回空列表（单项能力失败不影响其它分区）。
fn query(conn: &wmi::WMIConnection, sql: &str) -> Vec<Row> {
    conn.raw_query::<Row>(sql).unwrap_or_default()
}

/// 在指定命名空间连接上执行查询（连接由调用方复用，避免每条查询重建 COM 连接）。
fn query_on(conn: Option<&wmi::WMIConnection>, sql: &str) -> Vec<Row> {
    match conn {
        Some(c) => c.raw_query::<Row>(sql).unwrap_or_default(),
        None => Vec::new(),
    }
}

/* ==================== CPU ==================== */

/// CPUID 基本信息：`(family_hex, model_hex, stepping)` 与指令集列表。
fn cpuid_basics() -> (Option<String>, Option<String>, Option<String>, Vec<String>) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__cpuid, __cpuid_count};
        let mut sets: Vec<String> = Vec::new();
        let mut push = |s: &str| {
            if !sets.iter().any(|x| x == s) {
                sets.push(s.to_string());
            }
        };
        unsafe {
            let l0 = __cpuid(0);
            let max_basic = l0.eax;
            let l1 = __cpuid(1);
            let eax = l1.eax;
            let stepping = eax & 0xF;
            let mut family = (eax >> 8) & 0xF;
            let mut model = (eax >> 4) & 0xF;
            let ext_family = (eax >> 20) & 0xFF;
            let ext_model = (eax >> 16) & 0xF;
            if family == 0xF {
                family += ext_family;
            }
            if family == 0x6 || family == 0xF {
                model += ext_model << 4;
            }
            let edx = l1.edx;
            let ecx = l1.ecx;
            for (bit, name) in [
                (0, "fpu"), (1, "vme"), (2, "de"), (3, "pse"), (4, "tsc"), (5, "msr"), (6, "pae"),
                (7, "mce"), (8, "cx8"), (9, "apic"), (11, "sep"), (12, "mtrr"), (13, "pge"),
                (14, "mca"), (15, "cmov"), (16, "pat"), (17, "pse36"), (19, "clflush"), (23, "mmx"),
                (24, "fxsr"), (25, "sse"), (26, "sse2"),
            ] {
                if (edx >> bit) & 1 != 0 {
                    push(name);
                }
            }
            for (bit, name) in [
                (0, "sse3"), (1, "pclmulqdq"), (9, "ssse3"), (12, "fma"), (13, "cx16"),
                (19, "sse4_1"), (20, "sse4_2"), (22, "movbe"), (23, "popcnt"), (25, "aes"),
                (26, "xsave"), (28, "avx"), (29, "f16c"), (30, "rdrand"), (31, "hypervisor"),
            ] {
                if (ecx >> bit) & 1 != 0 {
                    push(name);
                }
            }
            if max_basic >= 7 {
                let l7 = __cpuid_count(7, 0);
                for (bit, name) in [
                    (3, "bmi1"), (5, "avx2"), (8, "bmi2"), (9, "erms"), (10, "invpcid"),
                    (16, "avx512f"), (17, "avx512dq"), (18, "rdseed"), (19, "adx"),
                    (21, "avx512ifma"), (26, "avx512pf"), (27, "avx512er"), (28, "avx512cd"),
                    (29, "sha_ni"), (30, "avx512bw"), (31, "avx512vl"),
                ] {
                    if (l7.ebx >> bit) & 1 != 0 {
                        push(name);
                    }
                }
                for (bit, name) in [
                    (1, "avx512vbmi"), (6, "avx512_vbmi2"), (8, "gfni"), (9, "vaes"),
                    (10, "vpclmulqdq"), (11, "avx512_vnni"), (12, "avx512_bitalg"), (14, "avx512_vpopcntdq"),
                ] {
                    if (l7.ecx >> bit) & 1 != 0 {
                        push(name);
                    }
                }
            }
            let ext = __cpuid(0x8000_0000);
            if ext.eax >= 0x8000_0001 {
                let e1 = __cpuid(0x8000_0001);
                if (e1.edx >> 29) & 1 != 0 {
                    push("lm");
                }
                if (e1.edx >> 20) & 1 != 0 {
                    push("nx");
                }
                if (e1.edx >> 26) & 1 != 0 {
                    push("pdpe1gb");
                }
                if (e1.edx >> 27) & 1 != 0 {
                    push("rdtscp");
                }
                if (e1.ecx >> 5) & 1 != 0 {
                    push("abm");
                }
                if (e1.ecx >> 6) & 1 != 0 {
                    push("sse4a");
                }
                if (e1.ecx >> 2) & 1 != 0 {
                    push("svm");
                }
            }
            if ext.eax >= 0x8000_0007 {
                let e7 = __cpuid(0x8000_0007);
                if (e7.edx >> 8) & 1 != 0 {
                    push("invariant_tsc");
                }
            }
            return (
                Some(format!("0x{family:X}")),
                Some(format!("0x{model:X}")),
                Some(stepping.to_string()),
                sets,
            );
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (None, None, None, Vec::new())
    }
}

/// CPUID 确定性缓存参数（Intel leaf 4 / AMD leaf 0x8000001D）：返回 `(l1_kb, l2_kb, l3_kb)`。
///
/// L1 没有 WMI 属性（`Win32_Processor` 只给 L2/L3），由 CPUID 取每个逻辑核的
/// 数据缓存 + 指令缓存之和；L2/L3 作为 WMI 缺失时的兜底。
fn cpuid_caches() -> (Option<i64>, Option<i64>, Option<i64>) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__cpuid, __cpuid_count};
        unsafe {
            let l0 = __cpuid(0);
            let ext = __cpuid(0x8000_0000);
            let probe = |leaf: u32| -> (u64, u64, u64) {
                let (mut l1, mut l2, mut l3) = (0u64, 0u64, 0u64);
                for sub in 0..16u32 {
                    let r = __cpuid_count(leaf, sub);
                    let ty = r.eax & 0x1F;
                    if ty == 0 {
                        break;
                    }
                    let level = (r.eax >> 5) & 0x7;
                    let ways = ((r.ebx >> 22) & 0x3FF) as u64 + 1;
                    let parts = ((r.ebx >> 12) & 0x3FF) as u64 + 1;
                    let line = (r.ebx & 0xFFF) as u64 + 1;
                    let sets = r.ecx as u64 + 1;
                    let kb = ways * parts * line * sets / 1024;
                    match level {
                        1 => l1 += kb,
                        2 => l2 = l2.max(kb),
                        3 => l3 = l3.max(kb),
                        _ => {}
                    }
                }
                (l1, l2, l3)
            };
            let (mut l1, mut l2, mut l3) = if l0.eax >= 4 { probe(4) } else { (0, 0, 0) };
            if l1 == 0 && l2 == 0 && l3 == 0 && ext.eax >= 0x8000_001D {
                let r = probe(0x8000_001D);
                l1 = r.0;
                l2 = r.1;
                l3 = r.2;
            }
            return (
                if l1 > 0 { Some(l1 as i64) } else { None },
                if l2 > 0 { Some(l2 as i64) } else { None },
                if l3 > 0 { Some(l3 as i64) } else { None },
            );
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (None, None, None)
    }
}

/// 微码版本：注册表 `HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0\Update Revision`。
fn cpu_microcode() -> Option<String> {
    unsafe {
        let mut hkey = HKEY::default();
        let sub: Vec<u16> = "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0\0".encode_utf16().collect();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = [0u8; 16];
        let mut len = buf.len() as u32;
        let mut ty = REG_VALUE_TYPE::default();
        let name: Vec<u16> = "Update Revision\0".encode_utf16().collect();
        let rc = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        );
        let _ = RegCloseKey(hkey);
        if rc != ERROR_SUCCESS || len < 4 {
            return None;
        }
        // Update Revision 是 8 字节 REG_BINARY：低 4 字节为 0 时，高 4 字节才是修订号（本机实测 00 00 00 00 EA 00 00 00 → 0xEA）
        let lo = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let rev = if lo == 0 && len >= 8 {
            u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]])
        } else {
            lo
        };
        if rev == 0 || rev == u32::MAX {
            None
        } else {
            Some(format!("0x{rev:X}"))
        }
    }
}

fn fill_cpu(snap: &mut PerfSnapshot, wmi: &wmi::WMIConnection, wmi_root: Option<&wmi::WMIConnection>) {
    let rows = query(wmi, "SELECT Name, Manufacturer, NumberOfCores, NumberOfLogicalProcessors, MaxClockSpeed, CurrentClockSpeed, CurrentVoltage, L2CacheSize, L3CacheSize, VirtualizationFirmwareEnabled, VMMonitorModeExtensions FROM Win32_Processor");
    let mut cpu = Cpu::default();
    let (family, model, stepping, sets) = cpuid_basics();
    cpu.family = family;
    cpu.model = model;
    cpu.stepping = stepping;
    cpu.microcode = cpu_microcode();
    cpu.instruction_sets = sets;
    if let Some(r) = rows.first() {
        cpu.vendor = v_str(r, "Manufacturer");
        cpu.sockets = Some(rows.len() as i64);
        let mut phys = 0i64;
        let mut logical = 0i64;
        let mut max_mhz = 0f64;
        let mut cur_sum = 0f64;
        let mut cur_n = 0i64;
        let mut l2 = 0i64;
        let mut l3 = 0i64;
        let mut virt = None;
        let mut volt: Option<f64> = None;
        for row in &rows {
            phys += v_u64(row, "NumberOfCores").unwrap_or(0) as i64;
            logical += v_u64(row, "NumberOfLogicalProcessors").unwrap_or(0) as i64;
            if let Some(v) = v_f64(row, "MaxClockSpeed") {
                max_mhz = max_mhz.max(v);
            }
            if let Some(v) = v_f64(row, "CurrentClockSpeed") {
                cur_sum += v;
                cur_n += 1;
            }
            l2 = l2.max(v_u64(row, "L2CacheSize").unwrap_or(0) as i64);
            l3 = l3.max(v_u64(row, "L3CacheSize").unwrap_or(0) as i64);
            if virt.is_none() {
                virt = v_bool(row, "VirtualizationFirmwareEnabled").or_else(|| v_bool(row, "VMMonitorModeExtensions"));
            }
            if volt.is_none() {
                if let Some(cv) = v_u64(row, "CurrentVoltage") {
                    if cv > 0 {
                        let v = if cv & 0x80 != 0 { (cv & 0x7F) as f64 / 10.0 } else { cv as f64 / 10.0 };
                        if v > 0.2 && v < 3.0 {
                            volt = Some((v * 1000.0).round() / 1000.0);
                        }
                    }
                }
            }
        }
        if phys > 0 {
            cpu.physical_cores = Some(phys);
        }
        if logical > 0 {
            cpu.logical_cores = Some(logical);
        }
        if l2 > 0 {
            cpu.l2_kb = Some(l2);
        }
        if l3 > 0 {
            cpu.l3_kb = Some(l3);
        }
        cpu.virtualization = virt;
        cpu.core_voltage_v = volt;
        if max_mhz > 0.0 {
            cpu.max_freq_mhz = Some(round1(max_mhz));
            cpu.base_mhz = Some(round1(max_mhz));
        }
        if cur_n > 0 {
            cpu.current_mhz = Some(round1(cur_sum / cur_n as f64));
        }
    }
    // 缓存：L1 无 WMI 属性（取 CPUID 确定性缓存参数），L2/L3 仅在 WMI 缺失时由 CPUID 兜底
    let (cl1, cl2, cl3) = cpuid_caches();
    cpu.l1_kb = cl1;
    if cpu.l2_kb.is_none() {
        cpu.l2_kb = cl2;
    }
    if cpu.l3_kb.is_none() {
        cpu.l3_kb = cl3;
    }
    // 每核使用率 / 内核占比（PerfOS_Processor 格式化计数器）
    let procs = query(wmi, "SELECT Name, PercentProcessorTime, PercentPrivilegedTime FROM Win32_PerfFormattedData_PerfOS_Processor");
    let mut total_cpu = None;
    let mut total_kernel = None;
    let mut cores: Vec<(u32, f64, f64)> = Vec::new();
    for r in &procs {
        let Some(name) = v_str(r, "Name") else {
            continue;
        };
        let usage = v_f64(r, "PercentProcessorTime");
        let kernel = v_f64(r, "PercentPrivilegedTime");
        if name == "_Total" {
            total_cpu = usage;
            total_kernel = kernel;
        } else if let Ok(n) = name.parse::<u32>() {
            cores.push((n, usage.unwrap_or(0.0), kernel.unwrap_or(0.0)));
        }
    }
    cores.sort_by_key(|c| c.0);
    for (_, u, k) in &cores {
        cpu.core_usage.push(round1((*u).clamp(0.0, 100.0)));
        cpu.core_kernel.push(round1((*k).clamp(0.0, 100.0)));
    }
    cpu.kernel_percent = total_kernel.map(|v| round1(v.clamp(0.0, 100.0)));
    if cpu.current_mhz.is_none() {
        cpu.current_mhz = total_cpu.map(|_| 0.0).filter(|_| false);
    }
    // 平均频率：Processor Information 的 ProcessorFrequency（MHz），失败回落 currentMhz
    if let Some(freq) = query(
        wmi,
        "SELECT Name, ProcessorFrequency FROM Win32_PerfFormattedData_Counters_ProcessorInformation WHERE Name='_Total'",
    )
    .first()
    .and_then(|r| v_f64(r, "ProcessorFrequency"))
    {
        if freq > 0.0 {
            cpu.avg_freq_mhz = Some(round1(freq));
            if cpu.current_mhz.is_none() {
                cpu.current_mhz = Some(round1(freq));
            }
        }
    }
    if cpu.avg_freq_mhz.is_none() {
        cpu.avg_freq_mhz = cpu.current_mhz;
    }
    // 温度 / 温度上限：MSAcpi_ThermalZoneTemperature（十分之一开尔文）
    // 虚拟机/部分 BIOS 会给出占位热区（如 CriticalTripPoint=2940 → 20.85 °C）；只采信
    // CriticalTripPoint 落在 40~130 °C 的热区的当前温度，避免把占位值当成 CPU 温度。
    let zones = query_on(wmi_root, "SELECT InstanceName, CurrentTemperature, CriticalTripPoint FROM MSAcpi_ThermalZoneTemperature");
    let mut temps: Vec<f64> = Vec::new();
    let mut temp_any: Option<f64> = None;
    let mut limit: Option<f64> = None;
    for z in &zones {
        let crit = v_f64(z, "CriticalTripPoint").map(|raw| raw / 10.0 - 273.15).filter(|c| (40.0..=130.0).contains(c));
        if let Some(c) = crit {
            limit = Some(limit.map_or(c, |v: f64| v.min(c)));
        }
        if let Some(raw) = v_f64(z, "CurrentTemperature") {
            let c = round1(raw / 10.0 - 273.15);
            if (5.0..=120.0).contains(&c) {
                if crit.is_some() {
                    temps.push(c);
                }
                if temp_any.is_none() {
                    temp_any = Some(c);
                }
            }
        }
    }
    if temps.is_empty() {
        if let Some(c) = temp_any {
            temps.push(c);
        }
    }
    cpu.temperature_c = temps.first().copied();
    cpu.core_temps_c = temps;
    cpu.temperature_limit_c = limit.map(round1);
    snap.cpu = Some(cpu);
}

/* ==================== 内存 ==================== */

fn fill_memory(snap: &mut PerfSnapshot, wmi: &wmi::WMIConnection) {
    let mut mem = Memory::default();
    if let Some(r) = query(wmi, "SELECT AvailableBytes, CommittedBytes, CommitLimit, CacheBytes, PoolPagedBytes, PoolNonpagedBytes, ModifiedPageListBytes, StandbyCacheCoreBytes, StandbyCacheNormalPriorityBytes, StandbyCacheReserveBytes, FreeAndZeroPageListBytes FROM Win32_PerfFormattedData_PerfOS_Memory").first() {
        let avail = v_u64(r, "AvailableBytes");
        let free = v_u64(r, "FreeAndZeroPageListBytes");
        mem.available_bytes = avail.map(|v| v as i64);
        mem.free_bytes = free.map(|v| v as i64);
        mem.committed_bytes = v_u64(r, "CommittedBytes").map(|v| v as i64);
        mem.commit_limit_bytes = v_u64(r, "CommitLimit").map(|v| v as i64);
        mem.cache_bytes = v_u64(r, "CacheBytes").map(|v| v as i64);
        mem.pool_paged_bytes = v_u64(r, "PoolPagedBytes").map(|v| v as i64);
        mem.pool_nonpaged_bytes = v_u64(r, "PoolNonpagedBytes").map(|v| v as i64);
        mem.modified_bytes = v_u64(r, "ModifiedPageListBytes").map(|v| v as i64);
        let standby = v_u64(r, "StandbyCacheCoreBytes").unwrap_or(0)
            + v_u64(r, "StandbyCacheNormalPriorityBytes").unwrap_or(0)
            + v_u64(r, "StandbyCacheReserveBytes").unwrap_or(0);
        if standby > 0 {
            mem.standby_bytes = Some(standby as i64);
        }
    }
    // 物理内存总量 + 硬件保留（物理内存条合计 - OS 可见）
    let (total, reserved) = memory_total_from_wmi(wmi);
    mem.total_bytes = total.map(|v| v as i64);
    mem.visible_bytes = total.map(|v| v as i64);
    mem.hardware_reserved_bytes = reserved.map(|v| v as i64);
    // 已压缩：Memory Compression 进程的私有工作集（Windows 10/11 真实读数，无该进程时为 None）
    let proc_rows = query(wmi, "SELECT Name, WorkingSetPrivate FROM Win32_PerfFormattedData_PerfProc_Process");
    for r in &proc_rows {
        if v_str(r, "Name").map(|n| n.eq_ignore_ascii_case("Memory Compression")).unwrap_or(false) {
            if let Some(v) = v_u64(r, "WorkingSetPrivate") {
                mem.compressed_bytes = Some(v as i64);
                break;
            }
        }
    }
    snap.memory = Some(mem);
}

/// 物理内存总量（GlobalMemoryStatusEx）与硬件保留（内存条合计 - 总量）。
fn memory_total_from_wmi(wmi: &wmi::WMIConnection) -> (Option<u64>, Option<u64>) {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut st = MemoryStatusEx { length: std::mem::size_of::<MemoryStatusEx>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut st) } == 0 {
        return (None, None);
    }
    let total = st.total_phys;
    let mem_rows = query(wmi, "SELECT Capacity FROM Win32_PhysicalMemory");
    let sum_cap: u64 = mem_rows.iter().filter_map(|r| v_u64(r, "Capacity")).sum();
    let reserved = if sum_cap > 0 && sum_cap >= total { Some(sum_cap - total) } else { None };
    (Some(total), reserved)
}

/* ==================== 磁盘 ==================== */

/// 把 `MSFT_PhysicalDisk.MediaType` 数字映射为文本。
fn media_type_text(v: Option<u64>) -> Option<String> {
    match v {
        Some(3) => Some("HDD".to_string()),
        Some(4) => Some("SSD".to_string()),
        Some(5) => Some("SCM".to_string()),
        _ => None,
    }
}

/// 把 `MSFT_PhysicalDisk.BusType` 数字映射为文本。
fn bus_type_text(v: Option<u64>) -> Option<String> {
    match v {
        Some(1) => Some("SCSI".to_string()),
        Some(2) => Some("ATAPI".to_string()),
        Some(3) => Some("ATA".to_string()),
        Some(6) => Some("FibreChannel".to_string()),
        Some(7) => Some("USB".to_string()),
        Some(8) => Some("RAID".to_string()),
        Some(9) => Some("iSCSI".to_string()),
        Some(10) => Some("SAS".to_string()),
        Some(11) => Some("SATA".to_string()),
        Some(12) => Some("SD".to_string()),
        Some(13) => Some("MMC".to_string()),
        Some(14) => Some("Virtual".to_string()),
        Some(15) => Some("FileBackedVirtual".to_string()),
        Some(16) => Some("StorageSpaces".to_string()),
        Some(17) => Some("NVMe".to_string()),
        Some(18) => Some("SCM".to_string()),
        Some(19) => Some("UFS".to_string()),
        _ => None,
    }
}

/// 把 `MSFT_PhysicalDisk.HealthStatus` 数字映射为文本。
fn health_text(v: Option<u64>) -> Option<String> {
    match v {
        Some(0) => Some("Healthy".to_string()),
        Some(1) => Some("Warning".to_string()),
        Some(2) => Some("Unhealthy".to_string()),
        _ => None,
    }
}

/// 从 PDH/WMI 实例名 `"0 C: D: E:"` 取整盘序号。
fn disk_instance_index(name: &str) -> Option<String> {
    let t = name.trim();
    if t.starts_with('_') {
        return None;
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

/* -------- NVMe SMART/Health 日志（`IOCTL_STORAGE_QUERY_PROPERTY` 直调，不经 WMI / smartctl） -------- */

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
/// `STORAGE_PROPERTY_ID.StorageAdapterProtocolSpecificProperty`
const STORAGE_PROPERTY_ADAPTER_PROTOCOL_SPECIFIC: u32 = 49;
/// `STORAGE_PROTOCOL_TYPE.ProtocolTypeNvme`
const NVME_PROTOCOL_TYPE: u32 = 3;
/// `NVME_STORAGE_PROTOCOL_DATA_TYPE.NVMeDataTypeIdentify`
const NVME_DATA_TYPE_IDENTIFY: u32 = 1;
/// `NVME_STORAGE_PROTOCOL_DATA_TYPE.NVMeDataTypeLogPage`
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
/// SMART / Health Information（NVMe 日志页 0x02）
const NVME_LOG_SMART_HEALTH: u32 = 0x02;
/// Identify Controller（CNS = 0x01）
const NVME_IDENTIFY_CONTROLLER: u32 = 0x01;

/// `STORAGE_PROTOCOL_SPECIFIC_DATA`（10 个 DWORD = 40 字节）。
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct StorageProtocolSpecificData {
    protocol_type: u32,
    data_type: u32,
    protocol_data_request_value: u32,
    protocol_data_request_sub_value: u32,
    protocol_data_offset: u32,
    protocol_data_length: u32,
    fixed_protocol_return_data: u32,
    protocol_data_request_sub_value2: u32,
    protocol_data_request_sub_value3: u32,
    protocol_data_request_sub_value4: u32,
}

/// `IOCTL_STORAGE_QUERY_PROPERTY` 的协议查询输入：`PropertyId(4) + QueryType(4) + STORAGE_PROTOCOL_SPECIFIC_DATA(40)`。
///
/// 本机（Windows 10 19045 + Samsung SSD 980 NVMe）实测：协议数据必须紧跟 `QueryType`（偏移 8）放置；
/// 按 `sizeof(STORAGE_PROPERTY_QUERY)` = 12 对齐放置会返回 `ERROR_INVALID_PARAMETER (87)`。
#[repr(C)]
struct ProtocolQueryInput {
    property_id: u32,
    query_type: u32,
    psd: StorageProtocolSpecificData,
}

/// 打开 `\\.\PhysicalDriveN` 发一次 NVMe 协议查询（Identify / Log Page），返回数据区。
fn nvme_protocol_query(index: u32, data_type: u32, request_value: u32, data_len: usize) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    let path: Vec<u16> = format!("\\\\.\\PhysicalDrive{index}\0").encode_utf16().collect();
    let open = |access: u32| unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    // 查询类 IOCTL 不需要读写权限：先以 0 权限打开，失败再退回读写权限
    let handle: HANDLE = match open(0) {
        Ok(h) => h,
        Err(_) => match open(0xC000_0000) {
            Ok(h) => h,
            Err(_) => return None,
        },
    };
    let input = ProtocolQueryInput {
        property_id: STORAGE_PROPERTY_ADAPTER_PROTOCOL_SPECIFIC,
        query_type: 0, // PropertyStandardQuery
        psd: StorageProtocolSpecificData {
            protocol_type: NVME_PROTOCOL_TYPE,
            data_type,
            protocol_data_request_value: request_value,
            protocol_data_request_sub_value: 0,
            protocol_data_offset: std::mem::size_of::<StorageProtocolSpecificData>() as u32,
            protocol_data_length: data_len as u32,
            ..Default::default()
        },
    };
    let mut out = vec![0u8; 48 + data_len + 64];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&input as *const ProtocolQueryInput as *const std::ffi::c_void),
            std::mem::size_of::<ProtocolQueryInput>() as u32,
            Some(out.as_mut_ptr() as *mut std::ffi::c_void),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok.ok()?;
    // 输出：STORAGE_PROTOCOL_DATA_DESCRIPTOR（Version 4 + Size 4 + PSD 40）；
    // 数据区起点 = 8 + ProtocolDataOffset（从 PSD 起算，通常 40 → 48）
    if out.len() < 48 {
        return None;
    }
    let pdo = u32::from_le_bytes([out[24], out[25], out[26], out[27]]) as usize;
    let pdl = u32::from_le_bytes([out[28], out[29], out[30], out[31]]) as usize;
    let start = 8usize.checked_add(pdo)?;
    let len = pdl.min(data_len);
    let end = start.checked_add(len)?;
    if pdl == 0 || end > out.len() || end > returned as usize {
        return None;
    }
    Some(out[start..end].to_vec())
}

fn nvme_le16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn nvme_le32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// NVMe 128 位小端计数 → i64（超出饱和）。
fn nvme_le128_i64(b: &[u8], off: usize) -> Option<i64> {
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

/// 用 NVMe SMART/Health 日志页（512 字节）与 Identify Controller 覆盖/补齐磁盘字段。
///
/// * Composite Temperature → `temperatureC`；传感器 1..8 分别填 `sensor1C`/`sensor2C`，最高有效传感器 → `temperatureMaxC`；
/// * Percentage Used → `wearPercent`；Available Spare / Threshold → `sparePercent`/`spareThresholdPercent`；
/// * Data Units Read/Written、Host Read/Write Commands、Controller Busy Time、Power Cycles、Power On Hours、
///   Unsafe Shutdowns、Media Errors、Error Log Entries、Warning/Critical Composite Temperature Time、
///   Thermal Management T1/T2 计数与时长 → 对应字段；
/// * Critical Warning ≠ 0 → `health = "Warning"`；Identify Controller 的 CCTEMP → `criticalTemperatureC`。
fn apply_nvme_smart(d: &mut Disk, index: u32) {
    let Some(log) = nvme_protocol_query(index, NVME_DATA_TYPE_LOG_PAGE, NVME_LOG_SMART_HEALTH, 512) else {
        return;
    };
    if log.len() < 232 {
        return;
    }
    if let Some(t) = nvme_kelvin_to_c(nvme_le16(&log, 1)) {
        d.temperature_c = Some(t);
    }
    d.spare_percent = Some(log[3] as f64);
    d.spare_threshold_percent = Some(log[4] as f64);
    d.wear_percent = Some(log[5] as f64);
    d.data_units_read = nvme_le128_i64(&log, 32);
    d.data_units_written = nvme_le128_i64(&log, 48);
    d.host_read_commands = nvme_le128_i64(&log, 64);
    d.host_write_commands = nvme_le128_i64(&log, 80);
    d.controller_busy_minutes = nvme_le128_i64(&log, 96);
    d.power_cycles = nvme_le128_i64(&log, 112);
    d.power_on_hours = nvme_le128_i64(&log, 128);
    d.unsafe_shutdowns = nvme_le128_i64(&log, 144);
    d.media_errors = nvme_le128_i64(&log, 160);
    d.error_log_entries = nvme_le128_i64(&log, 176);
    d.warning_temp_time_min = Some(nvme_le32(&log, 192) as i64);
    d.critical_temp_time_min = Some(nvme_le32(&log, 196) as i64);
    let mut hottest: Option<f64> = None;
    for i in 0..8 {
        if let Some(c) = nvme_kelvin_to_c(nvme_le16(&log, 200 + i * 2)) {
            if i == 0 {
                d.sensor1_c = Some(c);
            } else if i == 1 {
                d.sensor2_c = Some(c);
            }
            hottest = Some(hottest.map_or(c, |h: f64| h.max(c)));
        }
    }
    if let Some(h) = hottest {
        d.temperature_max_c = Some(d.temperature_max_c.map_or(h, |t| t.max(h)));
    }
    d.thermal_mgmt_t1_transitions = Some(nvme_le32(&log, 216) as i64);
    d.thermal_mgmt_t2_transitions = Some(nvme_le32(&log, 220) as i64);
    d.thermal_mgmt_t1_time_min = Some(nvme_le32(&log, 224) as i64);
    d.thermal_mgmt_t2_time_min = Some(nvme_le32(&log, 228) as i64);
    if log[0] != 0 {
        d.health = Some("Warning".to_string());
    }
    if let Some(id) = nvme_protocol_query(index, NVME_DATA_TYPE_IDENTIFY, NVME_IDENTIFY_CONTROLLER, 4096) {
        if id.len() >= 270 {
            if let Some(c) = nvme_kelvin_to_c(nvme_le16(&id, 268)) {
                d.critical_temperature_c = Some(c);
            }
        }
    }
}

fn fill_disks(snap: &mut PerfSnapshot, wmi: &wmi::WMIConnection, storage: Option<&wmi::WMIConnection>) {
    // MSFT_* 类位于 root\Microsoft\Windows\Storage 命名空间（不是默认的 root\cimv2）
    let phys = query_on(
        storage,
        "SELECT ObjectId, DeviceId, FriendlyName, SerialNumber, MediaType, BusType, HealthStatus, Size, FirmwareVersion, LogicalSectorSize, PhysicalSectorSize FROM MSFT_PhysicalDisk",
    );
    // 存储可靠性计数器（与 Get-StorageReliabilityCounter 同源）：MSFT_StorageReliabilityCounter 不能直接实例查询，
    // 只能经关联类 MSFT_PhysicalDiskToStorageReliabilityCounter 按 ObjectId 取（本机实测直接 SELECT 返回 0 行）。
    let wql_escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut rel_by_id: HashMap<String, Row> = HashMap::new();
    for r in &phys {
        let (Some(id), Some(oid)) = (v_u64(r, "DeviceId").map(|v| v.to_string()), v_str(r, "ObjectId")) else {
            continue;
        };
        let sql = format!(
            "ASSOCIATORS OF {{MSFT_PhysicalDisk.ObjectId=\"{}\"}} WHERE AssocClass=MSFT_PhysicalDiskToStorageReliabilityCounter",
            wql_escape(&oid)
        );
        if let Some(rc) = query_on(storage, &sql).into_iter().next() {
            rel_by_id.insert(id, rc);
        }
    }
    let disks_meta = query_on(storage, "SELECT Number, PartitionStyle FROM MSFT_Disk");
    let parts = query_on(storage, "SELECT DiskNumber, DriveLetter, Size FROM MSFT_Partition");
    // 性能数据：格式化（速率/活跃/响应）与原始（累计字节）
    let perf_disk = query(
        wmi,
        "SELECT Name, PercentDiskTime, AvgDisksecPerTransfer, DiskReadBytesPersec, DiskWriteBytesPersec FROM Win32_PerfFormattedData_PerfDisk_PhysicalDisk",
    );
    let raw_disk = query(
        wmi,
        "SELECT Name, DiskReadBytesPersec, DiskWriteBytesPersec FROM Win32_PerfRawData_PerfDisk_PhysicalDisk",
    );
    let mut perf_by_idx: HashMap<String, &Row> = HashMap::new();
    for r in &perf_disk {
        if let Some(name) = v_str(r, "Name") {
            if let Some(idx) = disk_instance_index(&name) {
                perf_by_idx.insert(idx, r);
            }
        }
    }
    let mut raw_by_idx: HashMap<String, &Row> = HashMap::new();
    for r in &raw_disk {
        if let Some(name) = v_str(r, "Name") {
            if let Some(idx) = disk_instance_index(&name) {
                raw_by_idx.insert(idx, r);
            }
        }
    }
    // 盘符 → 分区表
    let mut letters_by_disk: HashMap<String, Vec<String>> = HashMap::new();
    for p in &parts {
        let disk_no = v_u64(p, "DiskNumber").map(|v| v.to_string());
        let letter = v_str(p, "DriveLetter");
        if let (Some(dn), Some(l)) = (disk_no, letter) {
            // MSFT_Partition.DriveLetter 是带填充空格的字符串（"C "，无盘符时为 " "）
            let t = l.trim();
            if t.len() == 1 && t.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
                letters_by_disk.entry(dn).or_default().push(format!("{t}:"));
            }
        }
    }
    let mut style_by_disk: HashMap<String, String> = HashMap::new();
    for m in &disks_meta {
        let no = v_u64(m, "Number").map(|v| v.to_string());
        // MSFT_Disk.PartitionStyle 枚举：0=Unknown 1=MBR 2=GPT（本机实测 GPT 盘为 2）
        let style = match v_u64(m, "PartitionStyle") {
            Some(1) => Some("MBR".to_string()),
            Some(2) => Some("GPT".to_string()),
            _ => None,
        };
        if let (Some(n), Some(s)) = (no, style) {
            style_by_disk.insert(n, s);
        }
    }
    let mut out = Vec::new();
    let mut idx = 0i64;
    for r in &phys {
        let mut d = Disk::default();
        d.index = Some(idx);
        idx += 1;
        let dev_id = v_u64(r, "DeviceId").map(|v| v.to_string());
        d.device = Some(format!("PhysicalDrive{}", dev_id.clone().unwrap_or_else(|| "0".to_string())));
        d.model = v_str(r, "FriendlyName");
        d.serial = v_str(r, "SerialNumber");
        d.firmware = v_str(r, "FirmwareVersion");
        d.media_type = media_type_text(v_u64(r, "MediaType"));
        d.bus_type = bus_type_text(v_u64(r, "BusType"));
        d.size_bytes = v_u64(r, "Size").map(|v| v as i64);
        d.health = health_text(v_u64(r, "HealthStatus"));
        d.logical_sector_bytes = v_u64(r, "LogicalSectorSize").filter(|v| *v > 0).map(|v| v as i64);
        d.physical_sector_bytes = v_u64(r, "PhysicalSectorSize").filter(|v| *v > 0).map(|v| v as i64);
        if let Some(id) = &dev_id {
            if let Some(rc) = rel_by_id.get(id) {
                if let Some(t) = v_f64(rc, "Temperature") {
                    // 虚拟盘（Msft Virtual Disk）的可靠性计数器把温度回报为 0，按无效值过滤；真实盘温度恒 > 0
                    if t > 0.0 && t <= 120.0 {
                        d.temperature_c = Some(round1(t));
                    }
                }
                if let Some(t) = v_f64(rc, "TemperatureMax") {
                    if t > 0.0 && t <= 150.0 {
                        d.temperature_max_c = Some(round1(t));
                    }
                }
                if let Some(w) = v_f64(rc, "Wear") {
                    d.wear_percent = Some(w);
                }
                if let Some(h) = v_u64(rc, "PowerOnHours") {
                    d.power_on_hours = Some(h as i64);
                }
                if let Some(c) = v_u64(rc, "StartStopCycleCount") {
                    d.power_cycles = Some(c as i64);
                }
                d.read_errors_uncorrected = v_f64(rc, "ReadErrorsUncorrected");
                d.write_errors_uncorrected = v_f64(rc, "WriteErrorsUncorrected");
            }
            if let Ok(no) = id.parse::<u32>() {
                // NVMe 盘直读 SMART/Health 日志页，补齐 WMI 可靠性计数器不暴露的字段（非 NVMe 盘跳过）
                if matches!(d.bus_type.as_deref(), Some("NVMe") | None) {
                    apply_nvme_smart(&mut d, no);
                }
            }
            if let Some(style) = style_by_disk.get(id) {
                d.partition_style = Some(style.clone());
            }
            if let Some(ls) = letters_by_disk.get(id) {
                let mut v = ls.clone();
                v.sort();
                v.dedup();
                d.volumes = v;
            }
            if let Some(pr) = perf_by_idx.get(id) {
                d.active_percent = v_f64(pr, "PercentDiskTime").map(|v| round1(v.clamp(0.0, 100.0)));
                d.avg_response_ms = v_f64(pr, "AvgDisksecPerTransfer").map(|s| round2(s * 1000.0));
                d.read_kbps = v_f64(pr, "DiskReadBytesPersec").map(|v| round1(v / 1024.0));
                d.write_kbps = v_f64(pr, "DiskWriteBytesPersec").map(|v| round1(v / 1024.0));
            }
            if let Some(rr) = raw_by_idx.get(id) {
                d.read_total_bytes = v_u64(rr, "DiskReadBytesPersec").map(|v| v as i64);
                d.write_total_bytes = v_u64(rr, "DiskWriteBytesPersec").map(|v| v as i64);
            }
        }
        out.push(d);
    }
    snap.disks = out;
}

/* ==================== GPU ==================== */

/// 从 `pid_..._luid_0xAAAA_0xBBBB_phys_0_eng_0_engtype_3D` 提取 `(luid, engine_type)`。
fn parse_engine_instance(name: &str) -> Option<(String, String)> {
    let luid_pos = name.find("_luid_")? + "_luid_".len();
    let phys_pos = name[luid_pos..].find("_phys_")? + luid_pos;
    let luid = name[luid_pos..phys_pos].to_string();
    let type_pos = name.find("_engtype_").map(|p| p + "_engtype_".len()).unwrap_or(name.len());
    let ty = name.get(type_pos..).unwrap_or("").trim();
    let ty = if ty.is_empty() { "Other".to_string() } else { ty.to_string() };
    Some((luid, ty))
}

/// 从 `luid_0xAAAA_0xBBBB_phys_0` 提取 luid。
fn parse_memory_instance(name: &str) -> Option<String> {
    let rest = name.strip_prefix("luid_")?;
    let phys_pos = rest.find("_phys_")?;
    Some(rest[..phys_pos].to_string())
}

/// 按 PS 代理同口径聚合 GPU 引擎与显存（主 LUID = 专用+共享显存最大者）。
fn gpu_engine_usage(wmi: &wmi::WMIConnection) -> (Option<f64>, Vec<Engine>, Option<i64>, Option<i64>) {
    let engines_rows = query(
        wmi,
        "SELECT Name, UtilizationPercentage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine",
    );
    let mut by_luid: BTreeMap<String, (usize, BTreeMap<String, f64>)> = BTreeMap::new();
    for r in &engines_rows {
        let Some(name) = v_str(r, "Name") else {
            continue;
        };
        let Some((luid, ty)) = parse_engine_instance(&name) else {
            continue;
        };
        let u = v_f64(r, "UtilizationPercentage").unwrap_or(0.0);
        let e = by_luid.entry(luid).or_insert_with(|| (0, BTreeMap::new()));
        e.0 += 1;
        *e.1.entry(ty).or_insert(0.0) += u;
    }
    let mem_rows = query(
        wmi,
        "SELECT Name, DedicatedUsage, SharedUsage FROM Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory",
    );
    let mut mem_by_luid: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for r in &mem_rows {
        let Some(name) = v_str(r, "Name") else {
            continue;
        };
        let Some(luid) = parse_memory_instance(&name) else {
            continue;
        };
        let ded = v_u64(r, "DedicatedUsage").unwrap_or(0) as i64;
        let shr = v_u64(r, "SharedUsage").unwrap_or(0) as i64;
        let e = mem_by_luid.entry(luid).or_insert((0, 0));
        e.0 += ded;
        e.1 += shr;
    }
    let mut primary: Option<String> = None;
    let mut best = i64::MIN;
    for (k, (ded, shr)) in &mem_by_luid {
        let score = ded + shr;
        if score > best {
            best = score;
            primary = Some(k.clone());
        }
    }
    if primary.is_none() || best <= 0 {
        let mut best_count = 0usize;
        for (k, (cnt, _)) in &by_luid {
            if *cnt > best_count {
                best_count = *cnt;
                primary = Some(k.clone());
            }
        }
    }
    let Some(pl) = primary else {
        return (None, Vec::new(), None, None);
    };
    let mut engines: Vec<Engine> = Vec::new();
    let mut usage: Option<f64> = None;
    if let Some((_, map)) = by_luid.get(&pl) {
        let mut list: Vec<(String, f64)> = map
            .iter()
            .map(|(t, u)| (t.clone(), round1(u.min(100.0))))
            .collect();
        list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let sum: f64 = list.iter().map(|(_, u)| *u).sum();
        usage = Some(round1(sum.min(100.0)));
        engines = list
            .into_iter()
            .map(|(t, u)| Engine { kind: t, utilization: Some(u) })
            .collect();
    }
    let (ded, shr) = mem_by_luid.get(&pl).copied().unwrap_or((0, 0));
    (usage, engines, if mem_by_luid.contains_key(&pl) { Some(ded) } else { None }, if mem_by_luid.contains_key(&pl) { Some(shr) } else { None })
}

/// 虚拟显示适配器名称过滤（OrayIddDriver / GameViewer / Basic Display 等）。
fn is_virtual_display(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["virtual", "idd", "parsec", "remote", "basic display", "basic render", "gameviewer", "oray", "mirage", "citrix", "vmware", "hyper-v", "qxl", "cirrus", "luminon"]
        .iter()
        .any(|k| n.contains(k))
}

/// 把 WMI `DriverDate`（`20240814000000.000000-000`）格式化为 `yyyy-MM-dd`。
fn format_wmi_date(s: &str) -> Option<String> {
    let t: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if t.len() >= 8 {
        Some(format!("{}-{}-{}", &t[0..4], &t[4..6], &t[6..8]))
    } else {
        None
    }
}

/// 读 nvidia-smi 的 CSV 输出。
fn nvidia_rows() -> Vec<Vec<String>> {
    let query = "name,memory.total,memory.used,utilization.gpu,temperature.gpu,fan.speed,power.draw,power.limit,clocks.current.graphics,clocks.max.graphics,clocks.current.memory,clocks.max.memory,driver_version";
    let qarg = format!("--query-gpu={query}");
    let Some(text) = cmd_output("nvidia-smi", &[qarg.as_str(), "--format=csv,noheader,nounits"]) else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(',').map(|s| s.trim().to_string()).collect())
        .collect()
}

/// nvidia-smi 温度上限（部分驱动支持 `temperature.gpu.tlimit`）。
fn nvidia_tlimits() -> Vec<Option<f64>> {
    let Some(text) = cmd_output(
        "nvidia-smi",
        &["--query-gpu=temperature.gpu.tlimit", "--format=csv,noheader,nounits"],
    ) else {
        return Vec::new();
    };
    text.lines().map(|l| l.trim().parse::<f64>().ok()).collect()
}

fn fill_gpus(snap: &mut PerfSnapshot, wmi: &wmi::WMIConnection) {
    let rows = query(
        wmi,
        "SELECT Name, AdapterCompatibility, DriverVersion, DriverDate, AdapterRAM FROM Win32_VideoController",
    );
    let (usage, engines, ded, shr) = gpu_engine_usage(wmi);
    let nv = nvidia_rows();
    let tl = nvidia_tlimits();
    let mut out: Vec<Gpu> = Vec::new();
    let mut nv_idx = 0usize;
    let mut first_real = true;
    for r in &rows {
        let Some(name) = v_str(r, "Name") else {
            continue;
        };
        if is_virtual_display(&name) {
            continue;
        }
        let compat = v_str(r, "AdapterCompatibility").unwrap_or_default();
        let vendor = if compat.to_ascii_lowercase().contains("nvidia") || name.to_ascii_lowercase().contains("nvidia") || name.to_ascii_lowercase().contains("geforce") || name.to_ascii_lowercase().contains("quadro") {
            "NVIDIA"
        } else if compat.to_ascii_lowercase().contains("advanced micro") || compat.to_ascii_lowercase().contains("amd") || compat.to_ascii_lowercase().contains("radeon") {
            "AMD"
        } else if compat.to_ascii_lowercase().contains("intel") {
            "Intel"
        } else if compat.to_ascii_lowercase().contains("apple") {
            "Apple"
        } else {
            compat.as_str()
        };
        let mut g = Gpu::default();
        g.name = Some(name.clone());
        g.vendor = if vendor.is_empty() { None } else { Some(vendor.to_string()) };
        g.driver_version = v_str(r, "DriverVersion");
        g.driver_date = v_str(r, "DriverDate").as_deref().and_then(format_wmi_date);
        let ram = v_u64(r, "AdapterRAM").unwrap_or(0);
        if ram > 0 {
            g.memory_total = Some(ram as i64);
        }
        if first_real {
            g.usage_percent = usage;
            g.engines = engines.clone();
            if ded.is_some() && ded != Some(0) {
                g.memory_used = ded;
            }
            g.shared_used = shr;
            first_real = false;
        }
        if vendor == "NVIDIA" && nv_idx < nv.len() {
            let f = &nv[nv_idx];
            if f.len() >= 13 {
                let num = |i: usize| f[i].parse::<f64>().ok().filter(|v| v.is_finite());
                let mib = |i: usize| num(i).map(|v| (v * 1_048_576.0) as i64);
                if let Some(v) = mib(1) {
                    g.memory_total = Some(v);
                }
                if let Some(v) = mib(2) {
                    if g.memory_used.is_none() {
                        g.memory_used = Some(v);
                    }
                }
                if let Some(v) = num(3) {
                    if g.usage_percent.is_none() {
                        g.usage_percent = Some(v);
                    }
                }
                g.temperature_c = num(4);
                g.max_temperature_c = tl.get(nv_idx).copied().flatten();
                g.fan_percent = num(5);
                g.power_w = num(6);
                g.power_limit_w = num(7);
                g.core_freq_mhz = num(8);
                g.max_core_freq_mhz = num(9);
                g.mem_freq_mhz = num(10);
                g.max_mem_freq_mhz = num(11);
                if !f[12].is_empty() && g.driver_version.is_none() {
                    g.driver_version = Some(f[12].clone());
                }
            }
            nv_idx += 1;
        }
        out.push(g);
    }
    // 没有任何真实适配器但 nvidia-smi 有输出时，直接用 nvidia-smi 补一条
    if out.is_empty() && !nv.is_empty() {
        let f = &nv[0];
        if f.len() >= 13 {
            let mut g = Gpu::default();
            g.name = Some(f[0].clone());
            g.vendor = Some("NVIDIA".to_string());
            let num = |i: usize| f[i].parse::<f64>().ok().filter(|v| v.is_finite());
            g.memory_total = num(1).map(|v| (v * 1_048_576.0) as i64);
            g.memory_used = num(2).map(|v| (v * 1_048_576.0) as i64);
            g.usage_percent = num(3);
            g.temperature_c = num(4);
            g.max_temperature_c = tl.first().copied().flatten();
            g.fan_percent = num(5);
            g.power_w = num(6);
            g.power_limit_w = num(7);
            g.core_freq_mhz = num(8);
            g.max_core_freq_mhz = num(9);
            g.mem_freq_mhz = num(10);
            g.max_mem_freq_mhz = num(11);
            g.driver_version = if f[12].is_empty() { None } else { Some(f[12].clone()) };
            out.push(g);
        }
    }
    snap.gpus = out;
}

/* ==================== 电池 ==================== */

/// 电池化学代码（4 字节 ASCII 整数）→ 可读文本。
fn battery_chemistry(v: Option<u64>) -> Option<String> {
    let n = v?;
    let bytes = n.to_le_bytes();
    let code: String = bytes.iter().filter(|b| (32..=126).contains(*b)).map(|b| *b as char).collect::<String>().to_ascii_uppercase();
    match code.as_str() {
        "LION" => Some("锂离子 (Li-ion)".to_string()),
        "LIP" => Some("锂聚合物 (Li-Po)".to_string()),
        "NIMH" => Some("镍氢 (NiMH)".to_string()),
        "NICD" => Some("镍镉 (NiCd)".to_string()),
        "PBAC" => Some("铅酸 (Pb-Ac)".to_string()),
        "" => None,
        other => Some(other.to_string()),
    }
}

/// 电池出厂日期（`yyyyMMdd` 或 `yyyy-MM-dd`）→ `yyyy-MM-dd`。
fn battery_date(v: Option<u64>) -> Option<String> {
    let n = v?;
    let s = n.to_string();
    if s.len() == 8 {
        Some(format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8]))
    } else {
        None
    }
}

fn fill_batteries(snap: &mut PerfSnapshot, wmi: &wmi::WMIConnection, wmi_root: Option<&wmi::WMIConnection>) {
    let wb = query(wmi, "SELECT Name, EstimatedChargeRemaining, BatteryStatus, DesignVoltage FROM Win32_Battery");
    if wb.is_empty() {
        // 台式机/服务器无电池：不再额外查询 ROOT\WMI 的 6 个电池类
        return;
    }
    let bs = query_on(wmi_root, "SELECT Charging, Discharging, PowerOnline, Voltage, Rate, RemainingCapacity FROM BatteryStatus");
    let bt = query_on(wmi_root, "SELECT Temperature FROM BatteryTemperature");
    let bc = query_on(wmi_root, "SELECT CycleCount FROM BatteryCycleCount");
    let bf = query_on(wmi_root, "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity");
    let bi = query_on(wmi_root, "SELECT DesignedCapacity, ManufactureName, SerialNumber, Chemistry, ManufactureDate FROM BatteryStaticData");
    let mut out = Vec::new();
    for (i, b) in wb.iter().enumerate() {
        let mut bat = Battery::default();
        let name = v_str(b, "Name").unwrap_or_else(|| "System Battery".to_string());
        bat.name = Some(name.clone());
        bat.model = Some(name);
        let pct = v_f64(b, "EstimatedChargeRemaining");
        bat.percentage = pct;
        let st = bs.get(i);
        let charging = st.and_then(|s| v_bool(s, "Charging")).unwrap_or(false);
        let discharging = st.and_then(|s| v_bool(s, "Discharging")).unwrap_or(false);
        let online = st.and_then(|s| v_bool(s, "PowerOnline")).unwrap_or(false);
        let state = if charging {
            "charging"
        } else if discharging {
            "discharging"
        } else if pct.map(|p| p >= 99.0).unwrap_or(false) && (st.is_none() || online) {
            "full"
        } else if online {
            "charging"
        } else {
            "idle"
        };
        bat.state = Some(state.to_string());
        let volt = st
            .and_then(|s| v_f64(s, "Voltage"))
            .filter(|v| *v > 0.0)
            .map(|v| (v / 1000.0 * 1000.0).round() / 1000.0)
            .or_else(|| v_f64(b, "DesignVoltage").filter(|v| *v > 0.0).map(|v| (v / 1000.0 * 1000.0).round() / 1000.0));
        bat.voltage_v = volt;
        if let Some(s) = bi.get(i) {
            bat.design_mah = v_f64(s, "DesignedCapacity");
            bat.manufacturer = v_str(s, "ManufactureName");
            bat.serial = v_str(s, "SerialNumber");
            bat.chemistry = battery_chemistry(v_u64(s, "Chemistry"));
            bat.manufacture_date = battery_date(v_u64(s, "ManufactureDate"));
        }
        if let Some(f) = bf.get(i) {
            bat.full_charge_mah = v_f64(f, "FullChargedCapacity");
        }
        if let Some(c) = bc.get(i) {
            bat.cycle_count = v_i64(c, "CycleCount");
        }
        if let Some(t) = bt.get(i) {
            if let Some(raw) = v_f64(t, "Temperature") {
                if raw > 2731.0 {
                    bat.temperature_c = Some(round1(raw / 10.0 - 273.15));
                }
            }
        }
        if let Some(s) = st {
            let rem = v_f64(s, "RemainingCapacity");
            let rate = v_f64(s, "Rate");
            if let (Some(rc), Some(rt)) = (rem, rate) {
                if rt > 0.0 {
                    if state == "discharging" && rc > 0.0 {
                        bat.time_to_empty_sec = Some((rc / rt * 3600.0).round() as i64);
                    } else if state == "charging" {
                        if let Some(full) = bat.full_charge_mah {
                            if full > rc {
                                bat.time_to_full_sec = Some(((full - rc) / rt * 3600.0).round() as i64);
                            }
                        }
                    }
                }
            }
        }
        out.push(bat);
    }
    snap.batteries = out;
}

/* ==================== 网络 ==================== */

fn fill_nets(snap: &mut PerfSnapshot) {
    // Windows 上 sysinfo 的 Networks 两次刷新即可得到每条网卡的实时吞吐
    snap.nets = nets_rates(0);
}

/// 采集一次 Windows 性能扩展快照。
pub(crate) fn collect() -> Result<PerfSnapshot, String> {
    let mut snap = PerfSnapshot::default();
    snap.source = Some("local-windows".to_string());
    // 分段耗时（诊断用）：设环境变量 SYSINFORMER_PERF_TRACE=1 时向 stderr 打点
    let trace = std::env::var_os("SYSINFORMER_PERF_TRACE").is_some();
    let mut mark_at = std::time::Instant::now();
    macro_rules! mark {
        ($name:expr) => {
            if trace {
                eprintln!("[perf] {}: {} ms", $name, mark_at.elapsed().as_millis());
                mark_at = std::time::Instant::now();
            }
        };
    }
    let wmi = wmi::WMIConnection::new().map_err(|e| format!("连接 WMI 失败: {e}"))?;
    mark!("connect-cimv2");
    let wmi_root = wmi::WMIConnection::with_namespace_path("ROOT\\WMI").ok();
    let storage = wmi::WMIConnection::with_namespace_path("ROOT\\Microsoft\\Windows\\Storage").ok();
    mark!("connect-root-wmi+storage");
    fill_cpu(&mut snap, &wmi, wmi_root.as_ref());
    mark!("cpu");
    fill_memory(&mut snap, &wmi);
    mark!("memory");
    fill_disks(&mut snap, &wmi, storage.as_ref());
    mark!("disks");
    fill_gpus(&mut snap, &wmi);
    mark!("gpus");
    fill_batteries(&mut snap, &wmi, wmi_root.as_ref());
    mark!("batteries");
    fill_nets(&mut snap);
    mark!("nets");
    Ok(snap)
}
