//! SMBIOS 结构表解析（纯逻辑、跨平台共用、可离线单测）。
//!
//! 同一套 Type 17（Memory Device）解析被两个数据源复用：
//! * Linux：内核导出的原始表 `/sys/firmware/dmi/tables/DMI`（需 root）；
//! * macOS(Intel)：IORegistry 中 `AppleSMBIOS` 节点的 `SMBIOS` 属性（CFData，同样是原始结构表，
//!   由 `com.apple.driver.AppleSMBIOS` 导出）；Apple Silicon 无此节点。
//!
//! 之所以单独成文件：Linux 旧实现把 Type 17 的字段偏移整体写错了 6 字节
//! （`0x06/0x0A/0x0C` 当作 Size/Locator/Type），在真实表上会把已安装条读成 Size=0xFFFF
//! （未知）而被全部跳过，最终错误地返回“没有已安装内存条”。macOS 探针取到的真实 Type 17
//! 确认正确偏移为 `0x0C/0x10/0x12/0x15/0x17/0x18/0x1C`（DMTF SMBIOS Reference Spec）。
//! 这里统一实现并用合成表做单测锁死偏移。

use crate::model::MemoryModule;

/// 从 SMBIOS 结构表中解析已安装的物理内存条（Type 17 Memory Device）。
///
/// Type 17 关键字段偏移（SMBIOS Reference Spec）：
/// * `0x0C` Size（WORD）：bit15=1 时单位为 KB，否则 MB；`0`=空槽，`0xFFFF`=未知，
///   `0x7FFF`=改用 `0x1C` 的 Extended Size（DWORD，MB，SMBIOS 2.7+）；
/// * `0x10` Device Locator（字符串索引，1 起）；
/// * `0x12` Memory Type（枚举，见 [`memory_type_name`]）；
/// * `0x15` Speed（WORD，MT/s）；
/// * `0x17` Manufacturer（字符串索引）；
/// * `0x18` Serial Number（字符串索引）；
/// * `0x1C` Extended Size（DWORD，MB，仅当 Size=0x7FFF 时有效）。
///
/// 结构体之后是字符串区：以 NUL 结尾的若干字符串，末尾再加一个 NUL（即**双 NUL** 结束）；
/// 没有字符串时格式化区之后紧跟两个 NUL。必须按双 NUL 跳过，否则会 off-by-one，
/// 把第二个 NUL 当成下一结构起点，解析出 `type=0 len=3` 之类的垃圾并漏掉后续 Type 17。
///
/// # 参数
/// * `raw` - SMBIOS 结构表字节（内核 / IOKit 导出的完整表）
///
/// # 返回值
/// 已安装内存条列表；空槽（Size=0）与尺寸未知（0xFFFF）的条目跳过，不记为 0
pub(crate) fn memory_modules_from_table(raw: &[u8]) -> Vec<MemoryModule> {
    let mut out: Vec<MemoryModule> = Vec::new();
    let mut off = 0usize;
    while off + 4 <= raw.len() {
        let stype = raw[off];
        let slen = raw[off + 1] as usize;
        if slen < 4 || off + slen > raw.len() {
            break;
        }
        let mut next = off + slen;
        if next + 1 < raw.len() && raw[next] == 0 && raw[next + 1] == 0 {
            next += 2;
        } else {
            while next + 1 < raw.len() && !(raw[next] == 0 && raw[next + 1] == 0) {
                next += 1;
            }
            next = (next + 2).min(raw.len());
        }
        let strbase = off + slen;

        if stype == 17 && slen >= 0x13 {
            let size_raw = u16::from_le_bytes([raw[off + 0x0C], raw[off + 0x0D]]);
            let capacity = decode_capacity(size_raw, slen, raw, off);
            let mem_type = memory_type_name(raw[off + 0x12]);
            let speed = if slen >= 0x17 {
                let s = u16::from_le_bytes([raw[off + 0x15], raw[off + 0x16]]);
                if s == 0 || s == 0xFFFF {
                    None
                } else {
                    Some(s as u32)
                }
            } else {
                None
            };
            let idx_loc = raw[off + 0x10] as usize;
            let idx_man = if slen > 0x17 { raw[off + 0x17] as usize } else { 0 };
            let idx_ser = if slen > 0x18 { raw[off + 0x18] as usize } else { 0 };
            // 容量为空的条目是空插槽，跳过而不是记为 0
            if let Some(cap) = capacity {
                out.push(MemoryModule {
                    slot: smbios_string(raw, strbase, idx_loc)
                        .unwrap_or_else(|| format!("slot{}", out.len())),
                    capacity: cap,
                    memory_type: mem_type,
                    speed_mhz: speed,
                    manufacturer: smbios_string(raw, strbase, idx_man),
                    serial: smbios_string(raw, strbase, idx_ser),
                });
            }
        }
        if next <= off {
            break;
        }
        off = next;
    }
    out
}

/// 解析 Type 17 Size 字段为字节数。空槽（0）与未知（0xFFFF）返回 `None`；
/// `0x7FFF` 时改用 SMBIOS 2.7+ 的 Extended Size（0x1C，DWORD，单位 MB）。
fn decode_capacity(size_raw: u16, slen: usize, raw: &[u8], off: usize) -> Option<u64> {
    if size_raw == 0 || size_raw == 0xFFFF {
        None
    } else if size_raw == 0x7FFF {
        if slen >= 0x20 && off + 0x20 <= raw.len() {
            let ext = u32::from_le_bytes([
                raw[off + 0x1C],
                raw[off + 0x1D],
                raw[off + 0x1E],
                raw[off + 0x1F],
            ]);
            if ext == 0 || ext == 0xFFFF_FFFF {
                None
            } else {
                Some(ext as u64 * 1024 * 1024)
            }
        } else {
            None
        }
    } else if (size_raw & 0x8000) != 0 {
        Some((size_raw & 0x7FFF) as u64 * 1024)
    } else {
        Some(size_raw as u64 * 1024 * 1024)
    }
}

/// Memory Type 代码 → 名称（DMTF SMBIOS Type 17 内存类型表）。未定义/未使用码返回 `None`。
fn memory_type_name(code: u8) -> Option<String> {
    let name = match code {
        0x01 => "Other",
        0x03 => "DRAM",
        0x0F => "SDRAM",
        0x12 => "DDR",
        0x13 => "DDR2",
        0x14 => "DDR2 FB-DIMM",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        0x24 => "HBM3",
        // 0x02 Unknown、0x1F Logical non-volatile device 及未定义码不命名
        _ => return None,
    };
    Some(name.to_string())
}

/// 从 SMBIOS 字符串区按 1 起的索引取字符串。
///
/// # 参数
/// * `raw` - 整个 SMBIOS 表
/// * `strbase` - 该结构的字符串区起点（= 结构起点 + 格式化区长度）
/// * `idx` - 1 起的索引，0 表示无
///
/// # 返回值
/// 字符串；索引无效或内容为空时返回 `None`
pub(crate) fn smbios_string(raw: &[u8], strbase: usize, idx: usize) -> Option<String> {
    if idx == 0 {
        return None;
    }
    let mut cur = 1usize;
    let mut p = strbase;
    while p < raw.len() {
        let end = raw[p..].iter().position(|c| *c == 0).map(|x| p + x)?;
        if cur == idx {
            let s = String::from_utf8_lossy(&raw[p..end]).trim().to_string();
            return if s.is_empty() { None } else { Some(s) };
        }
        // 双 NUL 表示字符串区结束
        if end + 1 >= raw.len() || raw[end + 1] == 0 {
            return None;
        }
        p = end + 1;
        cur += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一条 Type 17 记录：格式化区 40 字节（覆盖到 Extended Size 区），加字符串区。
    /// 偏移与 macOS 探针实测的真实记录一致（size@0x0C、locator@0x10、type@0x12、speed@0x15…）。
    fn type17(
        handle: u16,
        size: u16,
        ext_size: u32,
        loc_idx: u8,
        mtype: u8,
        speed: u16,
        man_idx: u8,
        ser_idx: u8,
        strings: &[&[u8]],
    ) -> Vec<u8> {
        let mut v = vec![0u8; 40];
        v[0x00] = 17;
        v[0x01] = 40; // slen
        v[2..4].copy_from_slice(&handle.to_le_bytes());
        v[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
        v[0x10] = loc_idx;
        v[0x12] = mtype;
        v[0x15..0x17].copy_from_slice(&speed.to_le_bytes());
        v[0x17] = man_idx;
        v[0x18] = ser_idx;
        v[0x1C..0x20].copy_from_slice(&ext_size.to_le_bytes());
        for s in strings {
            v.extend_from_slice(s);
            v.push(0);
        }
        v.push(0); // 双 NUL 结束字符串区
        v
    }

    #[test]
    fn parses_two_installed_devices_with_full_fields() {
        let mut table = Vec::new();
        table.extend(type17(9, 3072, 0, 1, 0x1A, 1600, 2, 3, &[b"DIMM0", b"Corsair", b"SRL123"]));
        table.extend(type17(10, 0x7FFF, 8192, 1, 0x22, 4800, 0, 0, &[b"DIMM1"]));
        // 空槽（Size=0）应被跳过
        table.extend(type17(11, 0, 0, 1, 0x1A, 0, 0, 0, &[b"DIMM2"]));
        // Type 127 结束表
        table.extend([127u8, 4, 0x7F, 0, 0, 0]);

        let mods = memory_modules_from_table(&table);
        assert_eq!(mods.len(), 2, "只应保留两条已安装内存条，实得 {}", mods.len());
        assert_eq!(mods[0].slot, "DIMM0");
        assert_eq!(mods[0].capacity, 3072 * 1024 * 1024);
        assert_eq!(mods[0].memory_type.as_deref(), Some("DDR4"));
        assert_eq!(mods[0].speed_mhz, Some(1600));
        assert_eq!(mods[0].manufacturer.as_deref(), Some("Corsair"));
        assert_eq!(mods[0].serial.as_deref(), Some("SRL123"));
        assert_eq!(mods[1].slot, "DIMM1");
        assert_eq!(mods[1].capacity, 8192 * 1024 * 1024, "Extended Size 应生效");
        assert_eq!(mods[1].memory_type.as_deref(), Some("DDR5"));
        assert_eq!(mods[1].speed_mhz, Some(4800));
        assert_eq!(mods[1].manufacturer, None);
    }

    #[test]
    fn kb_unit_and_unknown_size() {
        // Size bit15=1 → 单位 KB；0xFFFF → 未知，跳过
        let mut table = Vec::new();
        table.extend(type17(1, 0x8000 | 512, 0, 1, 0x18, 1333, 0, 0, &[b"Bank0"]));
        table.extend(type17(2, 0xFFFF, 0, 1, 0x18, 0, 0, 0, &[b"Bank1"]));
        table.extend([127u8, 4, 0x7F, 0, 0, 0]);
        let mods = memory_modules_from_table(&table);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].capacity, 512 * 1024, "bit15 置位时单位是 KB");
        assert_eq!(mods[0].slot, "Bank0");
    }

    #[test]
    fn empty_locator_falls_back_to_index_slot() {
        // 探针实测虚拟机 Type 17 的 Device Locator 指向空白字符串 " "，应回退为 slot{N}
        let mut table = Vec::new();
        table.extend(type17(9, 3072, 0, 1, 0x02, 1600, 2, 2, &[b" ", b"0x0000", b"None"]));
        table.extend([127u8, 4, 0x7F, 0, 0, 0]);
        let mods = memory_modules_from_table(&table);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].slot, "slot0");
        assert_eq!(mods[0].memory_type, None, "0x02 Unknown 不命名");
        assert_eq!(mods[0].speed_mhz, Some(1600));
    }

    #[test]
    fn no_type17_returns_empty() {
        // 只有一条 Type 0 + Type 127，没有任何内存记录
        let mut table = Vec::new();
        table.extend([0u8, 4, 0, 0, 0, 0]);
        table.extend([127u8, 4, 0x7F, 0, 0, 0]);
        assert!(memory_modules_from_table(&table).is_empty());
    }
}
