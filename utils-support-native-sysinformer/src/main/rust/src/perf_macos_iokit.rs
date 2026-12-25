//! macOS 系统信息直调（CoreFoundation / IOKit / DiskArbitration / POSIX `getfsstat`）。
//!
//! `perf_macos.rs` 用它替代 `diskutil` / `ioreg` / `system_profiler` / `pmset` 子进程：
//! 所有数据都在进程内通过框架 C API 读取，CoreFoundation 对象在 `Drop` 时 `CFRelease`，
//! IOKit 对象在 `Drop` 时 `IOObjectRelease`。
//!
//! * 磁盘：枚举 `IOBlockStorageDriver`（每个物理/虚拟块设备一个）→ 其子节点整盘 `IOMedia`
//!   （`Whole=true`）取 BSD 名/容量/块大小/分区方案；`Statistics` 属性给出累计读写字节；
//!   型号/厂商/固件/协议取 DiskArbitration 的 `DADiskCopyDescription` 或设备 `Device Characteristics`；
//! * 卷：`getfsstat` 列出已挂载文件系统（`/dev/diskN...` → 挂载点），再从该 `IOMedia`
//!   沿 `IOService` 平面向上找到物理整盘（跳过合成的 `AppleAPFSMedia`）；
//! * GPU：枚举 `IOAccelerator`，取 `PerformanceStatistics` 字典（占用率/显存/温度）；
//! * 电池：枚举 `AppleSmartBattery`，直接读属性字典。

#![allow(non_camel_case_types)]

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr;

/* ==================== FFI 声明 ==================== */

type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFIndex = isize;
type CFTypeID = usize;
type io_object_t = u32;
type io_iterator_t = u32;
type io_registry_entry_t = u32;
type DASessionRef = *const c_void;
type DADiskRef = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    fn CFStringGetTypeID() -> CFTypeID;
    fn CFNumberGetTypeID() -> CFTypeID;
    fn CFBooleanGetTypeID() -> CFTypeID;
    fn CFDictionaryGetTypeID() -> CFTypeID;
    fn CFURLGetTypeID() -> CFTypeID;
    fn CFStringCreateWithCString(alloc: CFAllocatorRef, c_str: *const c_char, encoding: u32) -> CFTypeRef;
    fn CFStringGetLength(the_string: CFTypeRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: u32) -> CFIndex;
    fn CFStringGetCString(the_string: CFTypeRef, buffer: *mut c_char, buffer_size: CFIndex, encoding: u32) -> u8;
    fn CFDictionaryGetValue(the_dict: CFTypeRef, key: *const c_void) -> CFTypeRef;
    fn CFDictionaryGetCount(the_dict: CFTypeRef) -> CFIndex;
    fn CFDictionaryGetKeysAndValues(the_dict: CFTypeRef, keys: *mut CFTypeRef, values: *mut CFTypeRef);
    fn CFDataGetTypeID() -> CFTypeID;
    fn CFDataGetLength(data: CFTypeRef) -> CFIndex;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFNumberGetValue(number: CFTypeRef, the_type: CFIndex, value_ptr: *mut c_void) -> u8;
    fn CFBooleanGetValue(boolean: CFTypeRef) -> u8;
    fn CFURLCopyFileSystemPath(an_url: CFTypeRef, path_style: CFIndex) -> CFTypeRef;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(main_port: u32, matching: CFTypeRef, existing: *mut io_iterator_t) -> c_int;
    fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    fn IOObjectRelease(object: io_object_t) -> c_int;
    fn IOObjectConformsTo(object: io_object_t, class_name: *const c_char) -> u8;
    fn IOObjectGetClass(object: io_object_t, class_name: *mut c_char) -> c_int;
    fn IORegistryEntryCreateCFProperties(
        entry: io_registry_entry_t,
        properties: *mut *mut c_void,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> c_int;
    fn IORegistryEntryGetChildIterator(entry: io_registry_entry_t, plane: *const c_char, iterator: *mut io_iterator_t) -> c_int;
    fn IORegistryEntryGetParentEntry(
        entry: io_registry_entry_t,
        plane: *const c_char,
        parent: *mut io_registry_entry_t,
    ) -> c_int;
    fn IORegistryEntryGetName(entry: io_registry_entry_t, name: *mut c_char) -> c_int;
}

#[link(name = "DiskArbitration", kind = "framework")]
extern "C" {
    fn DASessionCreate(allocator: CFAllocatorRef) -> DASessionRef;
    fn DADiskCreateFromBSDName(allocator: CFAllocatorRef, session: DASessionRef, name: *const c_char) -> DADiskRef;
    fn DADiskCopyDescription(disk: DADiskRef) -> CFTypeRef;
}

const UTF8: u32 = 0x0800_0100;
const SINT64: CFIndex = 4;
const DOUBLE: CFIndex = 13;
const URL_POSIX: CFIndex = 0;
const IOSERVICE_PLANE: &[u8] = b"IOService\0";

/* ==================== CoreFoundation 安全封装 ==================== */

/// 自有 CF 对象：Drop 时 `CFRelease`。
struct Cf(CFTypeRef);

impl Cf {
    fn new(v: CFTypeRef) -> Option<Cf> {
        if v.is_null() {
            None
        } else {
            Some(Cf(v))
        }
    }
    fn p(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

fn cf_string_of(v: CFTypeRef) -> Option<String> {
    unsafe {
        let len = CFStringGetLength(v);
        let max = CFStringGetMaximumSizeForEncoding(len, UTF8) + 1;
        if max <= 0 {
            return None;
        }
        let mut buf = vec![0u8; max as usize];
        if CFStringGetCString(v, buf.as_mut_ptr() as *mut c_char, max, UTF8) == 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Some(String::from_utf8_lossy(&buf[..end]).into_owned())
    }
}

/// CFString / CFURL 转字符串（CFURL 取 POSIX 路径）。
pub(crate) fn cf_str(v: CFTypeRef) -> Option<String> {
    if v.is_null() {
        return None;
    }
    unsafe {
        let tid = CFGetTypeID(v);
        if tid == CFStringGetTypeID() {
            return cf_string_of(v);
        }
        if tid == CFURLGetTypeID() {
            let s = CFURLCopyFileSystemPath(v, URL_POSIX);
            if s.is_null() {
                return None;
            }
            let out = cf_string_of(s);
            CFRelease(s);
            return out;
        }
        None
    }
}

/// CFNumber / CFBoolean / CFString 转 i64（浮点 CFNumber 截断取整）。
pub(crate) fn cf_i64(v: CFTypeRef) -> Option<i64> {
    if v.is_null() {
        return None;
    }
    unsafe {
        let tid = CFGetTypeID(v);
        if tid == CFNumberGetTypeID() {
            let mut x: i64 = 0;
            if CFNumberGetValue(v, SINT64, &mut x as *mut i64 as *mut c_void) != 0 {
                return Some(x);
            }
            let mut d: f64 = 0.0;
            if CFNumberGetValue(v, DOUBLE, &mut d as *mut f64 as *mut c_void) != 0 {
                return Some(d as i64);
            }
            return None;
        }
        if tid == CFBooleanGetTypeID() {
            return Some(if CFBooleanGetValue(v) != 0 { 1 } else { 0 });
        }
        if tid == CFStringGetTypeID() {
            return cf_string_of(v).and_then(|s| s.trim().parse::<i64>().ok());
        }
        None
    }
}

/// CFNumber / CFBoolean / CFString 转 f64。
pub(crate) fn cf_f64(v: CFTypeRef) -> Option<f64> {
    if v.is_null() {
        return None;
    }
    unsafe {
        let tid = CFGetTypeID(v);
        if tid == CFNumberGetTypeID() {
            let mut d: f64 = 0.0;
            if CFNumberGetValue(v, DOUBLE, &mut d as *mut f64 as *mut c_void) != 0 {
                return Some(d);
            }
            return None;
        }
        if tid == CFBooleanGetTypeID() {
            return Some(if CFBooleanGetValue(v) != 0 { 1.0 } else { 0.0 });
        }
        if tid == CFStringGetTypeID() {
            return cf_string_of(v).and_then(|s| s.trim().parse::<f64>().ok());
        }
        None
    }
}

/// CFBoolean / CFNumber / CFString 转 bool。
pub(crate) fn cf_bool(v: CFTypeRef) -> Option<bool> {
    if v.is_null() {
        return None;
    }
    unsafe {
        let tid = CFGetTypeID(v);
        if tid == CFBooleanGetTypeID() {
            return Some(CFBooleanGetValue(v) != 0);
        }
        if tid == CFNumberGetTypeID() {
            return cf_i64(v).map(|x| x != 0);
        }
        if tid == CFStringGetTypeID() {
            return cf_string_of(v).map(|s| {
                let t = s.trim().to_ascii_lowercase();
                matches!(t.as_str(), "1" | "true" | "yes" | "on")
            });
        }
        None
    }
}

/// 从字典键取值（借用，不转移所有权；dict 非字典或键不存在返回 null）。
pub(crate) fn dict_get(dict: CFTypeRef, key: &str) -> CFTypeRef {
    if dict.is_null() {
        return ptr::null();
    }
    let Ok(ck) = CString::new(key) else { return ptr::null() };
    unsafe {
        if CFGetTypeID(dict) != CFDictionaryGetTypeID() {
            return ptr::null();
        }
        let k = CFStringCreateWithCString(ptr::null(), ck.as_ptr(), UTF8);
        if k.is_null() {
            return ptr::null();
        }
        let v = CFDictionaryGetValue(dict, k);
        CFRelease(k);
        v
    }
}

pub(crate) fn dict_str(dict: CFTypeRef, key: &str) -> Option<String> {
    cf_str(dict_get(dict, key)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub(crate) fn dict_u64(dict: CFTypeRef, key: &str) -> Option<u64> {
    cf_i64(dict_get(dict, key)).filter(|v| *v >= 0).map(|v| v as u64)
}

pub(crate) fn dict_f64(dict: CFTypeRef, key: &str) -> Option<f64> {
    cf_f64(dict_get(dict, key))
}

pub(crate) fn dict_bool(dict: CFTypeRef, key: &str) -> Option<bool> {
    cf_bool(dict_get(dict, key))
}

/// 枚举字典的全部 `(key, value)` 借用对（不转移所有权，dict 非字典或为空返回空表）。
///
/// 用于 `KextManagerCopyLoadedKextInfo` 这类“以 bundle id 为键”的字典遍历。
pub(crate) fn dict_entries(dict: CFTypeRef) -> Vec<(CFTypeRef, CFTypeRef)> {
    if dict.is_null() {
        return Vec::new();
    }
    unsafe {
        if CFGetTypeID(dict) != CFDictionaryGetTypeID() {
            return Vec::new();
        }
        let n = CFDictionaryGetCount(dict);
        if n <= 0 {
            return Vec::new();
        }
        let mut keys: Vec<CFTypeRef> = vec![ptr::null(); n as usize];
        let mut vals: Vec<CFTypeRef> = vec![ptr::null(); n as usize];
        CFDictionaryGetKeysAndValues(dict, keys.as_mut_ptr(), vals.as_mut_ptr());
        keys.into_iter().zip(vals.into_iter()).collect()
    }
}

/* ==================== IOKit 对象封装 ==================== */

/// 自有 IOKit 对象：Drop 时 `IOObjectRelease`。
struct IoObj(io_object_t);

impl IoObj {
    fn conforms(&self, class: &str) -> bool {
        CString::new(class).map(|c| unsafe { IOObjectConformsTo(self.0, c.as_ptr()) != 0 }).unwrap_or(false)
    }
    fn class_name(&self) -> String {
        let mut buf = [0u8; 128];
        let kr = unsafe { IOObjectGetClass(self.0, buf.as_mut_ptr() as *mut c_char) };
        if kr != 0 {
            return String::new();
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).into_owned()
    }
    fn reg_name(&self) -> String {
        let mut buf = [0u8; 128];
        let kr = unsafe { IORegistryEntryGetName(self.0, buf.as_mut_ptr() as *mut c_char) };
        if kr != 0 {
            return String::new();
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).into_owned()
    }
    fn props(&self) -> Option<Cf> {
        let mut p: *mut c_void = ptr::null_mut();
        let kr = unsafe { IORegistryEntryCreateCFProperties(self.0, &mut p, ptr::null(), 0) };
        if kr != 0 || p.is_null() {
            return None;
        }
        Some(Cf(p as CFTypeRef))
    }
    fn parent(&self) -> Option<IoObj> {
        let mut p: io_registry_entry_t = 0;
        let kr = unsafe { IORegistryEntryGetParentEntry(self.0, IOSERVICE_PLANE.as_ptr() as *const c_char, &mut p) };
        if kr == 0 && p != 0 {
            Some(IoObj(p))
        } else {
            None
        }
    }
    fn children(&self) -> Vec<IoObj> {
        let mut out = Vec::new();
        let mut iter: io_iterator_t = 0;
        let kr = unsafe { IORegistryEntryGetChildIterator(self.0, IOSERVICE_PLANE.as_ptr() as *const c_char, &mut iter) };
        if kr != 0 || iter == 0 {
            return out;
        }
        loop {
            let c = unsafe { IOIteratorNext(iter) };
            if c == 0 {
                break;
            }
            out.push(IoObj(c));
        }
        unsafe { IOObjectRelease(iter) };
        out
    }
}

impl Drop for IoObj {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

/// 枚举匹配某 IOKit 类（含子类）的全部服务。
fn matching(class: &str) -> Vec<IoObj> {
    let Ok(c) = CString::new(class) else { return Vec::new() };
    let mut out = Vec::new();
    unsafe {
        let m = IOServiceMatching(c.as_ptr());
        if m.is_null() {
            return out;
        }
        let mut iter: io_iterator_t = 0;
        // IOServiceGetMatchingServices 消费 matching 字典引用，无需再释放
        let kr = IOServiceGetMatchingServices(0, m as CFTypeRef, &mut iter);
        if kr != 0 || iter == 0 {
            return out;
        }
        loop {
            let o = IOIteratorNext(iter);
            if o == 0 {
                break;
            }
            out.push(IoObj(o));
        }
        IOObjectRelease(iter);
    }
    out
}

/* ==================== DiskArbitration ==================== */

struct DaSession(DASessionRef);

impl DaSession {
    fn new() -> Option<DaSession> {
        let s = unsafe { DASessionCreate(ptr::null()) };
        if s.is_null() {
            None
        } else {
            Some(DaSession(s))
        }
    }
    fn description(&self, bsd: &str) -> Option<Cf> {
        let c = CString::new(bsd).ok()?;
        unsafe {
            let disk = DADiskCreateFromBSDName(ptr::null(), self.0, c.as_ptr());
            if disk.is_null() {
                return None;
            }
            let d = DADiskCopyDescription(disk);
            CFRelease(disk);
            Cf::new(d)
        }
    }
}

impl Drop for DaSession {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

/* ==================== 磁盘 ==================== */

/// 一台物理/虚拟整盘（`IOBlockStorageDriver` 的直接子节点整盘 `IOMedia`）。
#[derive(Default)]
pub(crate) struct DiskInfo {
    pub bsd: String,
    pub size_bytes: Option<u64>,
    pub logical_sector: Option<u64>,
    pub physical_sector: Option<u64>,
    pub content: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub protocol: Option<String>,
    pub solid_state: Option<bool>,
}

/// `IOBlockStorageDriver.Statistics` 的一次采样（累计值；键不存在记 0）。
#[derive(Clone, Copy, Default)]
pub(crate) struct DiskIo {
    pub read_bytes: f64,
    pub write_bytes: f64,
    pub read_ops: f64,
    pub write_ops: f64,
    /// 读/写总耗时（纳秒，`Total Time (Read/Write)`），用于算使用率与平均响应时间。
    pub read_ns: f64,
    pub write_ns: f64,
}

/// 读 `IOBlockStorageDriver` 的 `Statistics` 字典：累计字节、操作数与耗时。
pub(crate) fn disk_io_counters() -> HashMap<String, DiskIo> {
    let mut out = HashMap::new();
    for drv in matching("IOBlockStorageDriver") {
        let kids = drv.children();
        let mut bsd: Option<String> = None;
        for k in &kids {
            if !k.conforms("IOMedia") {
                continue;
            }
            let Some(p) = k.props() else { continue };
            if dict_bool(p.p(), "Whole") == Some(true) {
                bsd = dict_str(p.p(), "BSD Name");
                if bsd.is_some() {
                    break;
                }
            }
        }
        let (Some(bsd), Some(p)) = (bsd, drv.props()) else { continue };
        let st = dict_get(p.p(), "Statistics");
        if st.is_null() {
            continue;
        }
        let f = |k: &str| cf_f64(dict_get(st, k)).unwrap_or(0.0);
        out.insert(
            bsd,
            DiskIo {
                read_bytes: f("Bytes (Read)"),
                write_bytes: f("Bytes (Write)"),
                read_ops: f("Operations (Read)"),
                write_ops: f("Operations (Write)"),
                read_ns: f("Total Time (Read)"),
                write_ns: f("Total Time (Write)"),
            },
        );
    }
    out
}

/// 磁盘映像 / DMG（`IOHDIXHDDrive`、`IODiskImageBlockStorageDevice`、`KDI*` 驱动链）不是物理盘。
fn is_disk_image_driver(drv: &IoObj) -> bool {
    if drv.class_name().to_ascii_lowercase().contains("diskimage") {
        return true;
    }
    let mut cur = drv.parent();
    for _ in 0..6 {
        let Some(node) = cur.as_ref() else { break };
        let cls = node.class_name();
        let lc = cls.to_ascii_lowercase();
        if lc.contains("diskimage") || lc.contains("iohdix") || cls.starts_with("KDI") {
            return true;
        }
        cur = node.parent();
    }
    false
}

/// 向上找 `Device Characteristics` 字典（IOBlockStorageDevice 的介质特性）。
fn device_characteristics(drv: &IoObj) -> Option<Cf> {
    let mut cur = drv.parent();
    for _ in 0..3 {
        let node = cur.as_ref()?;
        if let Some(p) = node.props() {
            let dc = dict_get(p.p(), "Device Characteristics");
            if !dc.is_null() {
                unsafe { CFRetain(dc) };
                return Cf::new(dc);
            }
        }
        cur = node.parent();
    }
    None
}

/// 枚举全部物理/虚拟整盘（`IOBlockStorageDriver` → 整盘 `IOMedia`），带 DA 描述与介质特性。
pub(crate) fn physical_disks() -> Vec<DiskInfo> {
    let session = DaSession::new();
    let mut out = Vec::new();
    for drv in matching("IOBlockStorageDriver") {
        if is_disk_image_driver(&drv) {
            continue;
        }
        let kids = drv.children();
        let mut found: Option<DiskInfo> = None;
        for k in &kids {
            if !k.conforms("IOMedia") {
                continue;
            }
            let Some(p) = k.props() else { continue };
            if dict_bool(p.p(), "Whole") != Some(true) {
                continue;
            }
            let Some(bsd) = dict_str(p.p(), "BSD Name") else { continue };
            let mut d = DiskInfo { bsd: bsd.clone(), ..Default::default() };
            d.size_bytes = dict_u64(p.p(), "Size");
            d.logical_sector = dict_u64(p.p(), "Preferred Block Size").filter(|v| *v > 0);
            d.physical_sector = dict_u64(p.p(), "Physical Block Size").filter(|v| *v > 0).or_else(|| {
                dict_u64(p.p(), "Physical Block Size (Log)").filter(|v| *v > 0)
            });
            d.content = dict_str(p.p(), "Content");
            if let Some(chars) = device_characteristics(&drv) {
                let cp = chars.p();
                d.model = dict_str(cp, "Product Name");
                d.firmware = dict_str(cp, "Product Revision Level");
                d.serial = dict_str(cp, "Serial Number").or_else(|| dict_str(cp, "Serial"));
                // IOBlockStorageDevice 的 Device Characteristics："Medium Type" = "Solid State" / "Rotational"
                // （CI 实测：VirtIO 盘为 Solid State，VEERTU SATA 盘为 Rotational，磁盘映像无此键）
                d.solid_state = dict_str(cp, "Medium Type").and_then(|m| {
                    let l = m.to_ascii_lowercase();
                    if l.contains("solid") {
                        Some(true)
                    } else if l.contains("rotational") {
                        Some(false)
                    } else {
                        None
                    }
                });
            }
            if let Some(desc) = session.as_ref().and_then(|s| s.description(&bsd)) {
                let dp = desc.p();
                // 磁盘映像（DMG）即使挂了 IOBlockStorageDriver 也不是物理盘
                if dict_str(dp, "DADeviceModel").as_deref() == Some("Disk Image") {
                    break;
                }
                // DiskArbitration 描述优先（型号/协议与 diskutil 同源）
                if let Some(m) = dict_str(dp, "DADeviceModel").or_else(|| dict_str(dp, "DAMediaName")) {
                    d.model = Some(m);
                }
                if let Some(v) = dict_str(dp, "DADeviceRevision") {
                    d.firmware = Some(v);
                }
                if let Some(v) = dict_str(dp, "DADeviceProtocol") {
                    d.protocol = Some(v);
                }
                if let Some(v) = dict_u64(dp, "DAMediaBlockSize").filter(|v| *v > 0) {
                    if d.logical_sector.is_none() {
                        d.logical_sector = Some(v);
                    }
                }
            }
            // 型号空时退回 IOMedia 的 "Media Name" / 驱动名
            if d.model.is_none() {
                d.model = dict_str(p.p(), "Media Name").or_else(|| Some(drv.reg_name())).filter(|s| !s.is_empty());
            }
            found = Some(d);
            break;
        }
        if let Some(d) = found {
            out.push(d);
        }
    }
    out
}

/// `getfsstat`：已挂载的磁盘卷（返回 `(BSD 设备名, 挂载点)`）。
fn mount_table() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let n = libc::getfsstat(ptr::null_mut(), 0, libc::MNT_NOWAIT);
        if n <= 0 {
            return out;
        }
        let cap = n as usize + 8;
        let mut buf: Vec<libc::statfs> = Vec::with_capacity(cap);
        let got = libc::getfsstat(
            buf.as_mut_ptr(),
            (cap * std::mem::size_of::<libc::statfs>()) as c_int,
            libc::MNT_NOWAIT,
        );
        if got <= 0 {
            return out;
        }
        buf.set_len(got as usize);
        for st in &buf {
            let from = cstr_bytes(&st.f_mntfromname);
            let on = cstr_bytes(&st.f_mntonname);
            if let Some(bsd) = from.strip_prefix("/dev/") {
                if bsd.starts_with("disk") && bsd.len() > 4 {
                    out.push((bsd.to_string(), on));
                }
            }
        }
    }
    out
}

fn cstr_bytes(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf.iter().map(|&c| c as u8).collect();
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// 从某个 `IOMedia` 沿 `IOService` 平面向上，找到它所属的物理整盘 BSD 名
/// （跳过合成的 `AppleAPFSMedia` —— 它的父链会经过 `AppleAPFSContainer` 回到物理分区）。
fn physical_whole_of(entry: &IoObj) -> Option<String> {
    let mut cur: Option<IoObj> = None;
    for _ in 0..16 {
        let node = cur.as_ref().unwrap_or(entry);
        if node.conforms("IOMedia") && !node.conforms("AppleAPFSMedia") {
            if let Some(p) = node.props() {
                if dict_bool(p.p(), "Whole") == Some(true) {
                    if let Some(b) = dict_str(p.p(), "BSD Name") {
                        return Some(b);
                    }
                }
            }
        }
        let next = node.parent()?;
        cur = Some(next);
    }
    None
}

/// 卷挂载点 → 物理整盘 BSD 名（`disk3s1s1` 这类快照设备若不在 IOMedia 中，逐级去掉 `s<N>` 再找）。
pub(crate) fn mounted_volumes() -> HashMap<String, Vec<String>> {
    let mounts = mount_table();
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    if mounts.is_empty() {
        return out;
    }
    let media = matching("IOMedia");
    let mut by_bsd: HashMap<String, usize> = HashMap::new();
    for (i, m) in media.iter().enumerate() {
        if let Some(p) = m.props() {
            if let Some(b) = dict_str(p.p(), "BSD Name") {
                by_bsd.entry(b).or_insert(i);
            }
        }
    }
    for (bsd, mount) in &mounts {
        if mount.starts_with("/System/Volumes/") {
            continue;
        }
        // 直接命中，或逐级去掉尾部 s<N>（例如磁盘映像/快照设备）
        let mut probe = bsd.clone();
        let mut idx: Option<usize> = None;
        loop {
            if let Some(&i) = by_bsd.get(&probe) {
                idx = Some(i);
                break;
            }
            match probe.rfind('s') {
                Some(pos) if pos > 4 && probe[pos + 1..].chars().all(|c| c.is_ascii_digit()) && !probe[pos + 1..].is_empty() => {
                    probe.truncate(pos);
                }
                _ => break,
            }
        }
        let Some(i) = idx else { continue };
        let Some(whole) = physical_whole_of(&media[i]) else { continue };
        let slot = out.entry(whole).or_default();
        if !slot.iter().any(|x| x == mount) {
            slot.push(mount.clone());
        }
    }
    out
}

/* ==================== GPU ==================== */

#[derive(Default)]
pub(crate) struct GpuInfo {
    pub name: Option<String>,
    pub vendor: Option<String>,
    pub driver_version: Option<String>,
    pub memory_total: Option<i64>,
    pub usage_percent: Option<f64>,
    pub memory_used: Option<i64>,
    pub temperature_c: Option<f64>,
}

fn gpu_vendor_of(name: &str, raw: &str) -> Option<String> {
    let n = name.to_ascii_lowercase();
    let r = raw.to_ascii_lowercase();
    if n.contains("apple") || r.contains("apple") {
        Some("Apple".to_string())
    } else if n.contains("radeon") || n.contains("amd") || r.contains("amd") {
        Some("AMD".to_string())
    } else if n.contains("intel") || r.contains("intel") {
        Some("Intel".to_string())
    } else if !raw.is_empty() {
        Some(raw.to_string())
    } else {
        None
    }
}

/// `sysctlbyname` 字符串值（GPU 型号兜底用）。
fn sysctl_string(key: &str) -> Option<String> {
    let c = CString::new(key).ok()?;
    unsafe {
        let mut len: libc::size_t = 0;
        if libc::sysctlbyname(c.as_ptr(), ptr::null_mut(), &mut len, ptr::null_mut(), 0) != 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        if libc::sysctlbyname(c.as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut len, ptr::null_mut(), 0) != 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

/// 枚举 `IOAccelerator`：`PerformanceStatistics` 给出占用率/显存/温度，型号取节点属性或父节点。
pub(crate) fn gpus() -> Vec<GpuInfo> {
    let mut out = Vec::new();
    for acc in matching("IOAccelerator") {
        let Some(p) = acc.props() else { continue };
        let pp = p.p();
        let stats = dict_get(pp, "PerformanceStatistics");
        let usage = dict_f64(stats, "Device Utilization %");
        let mem_used = dict_f64(stats, "In use system memory").map(|v| v as i64);
        let temp = dict_f64(stats, "Temperature(C)");
        // 型号：IOAccelerator 自身或其 provider（IOPCIDevice / IOPlatformDevice）上的 model
        let cls = acc.class_name();
        let mut name = dict_str(pp, "model").or_else(|| dict_str(pp, "Model")).or_else(|| dict_str(pp, "IOGLBundleName"));
        if name.is_none() && cls.contains("Paravirt") {
            // 虚拟化 GPU（AppleParavirtGPU / AppleParavirtAccelerator）无 model 属性
            name = Some("Apple Paravirtualized Graphics Device".to_string());
        }
        let mut vendor_raw = dict_str(pp, "vendor").or_else(|| dict_str(pp, "manufacturer")).unwrap_or_default();
        let mut vram_mb = dict_u64(pp, "VRAM,totalMB").or_else(|| dict_u64(pp, "vram-total-size")).map(|v| v as i64);
        let mut driver = dict_str(pp, "CFBundleShortVersionString").or_else(|| dict_str(pp, "driver-version"));
        if name.is_none() || vram_mb.is_none() || driver.is_none() {
            let mut cur = acc.parent();
            for _ in 0..4 {
                let Some(node) = cur.as_ref() else { break };
                if let Some(np) = node.props() {
                    let npp = np.p();
                    if name.is_none() {
                        name = dict_str(npp, "model").or_else(|| dict_str(npp, "Model"));
                    }
                    if vendor_raw.is_empty() {
                        vendor_raw = dict_str(npp, "manufacturer").or_else(|| dict_str(npp, "vendor")).unwrap_or_default();
                    }
                    if vram_mb.is_none() {
                        vram_mb = dict_u64(npp, "VRAM,totalMB").map(|v| v as i64);
                    }
                    if driver.is_none() {
                        driver = dict_str(npp, "IOGLBundleName");
                    }
                }
                cur = node.parent();
            }
        }
        if name.is_none() && cfg!(target_arch = "aarch64") {
            // Apple Silicon 的 GPU 即 SoC 品牌（AGXAccelerator 等未必暴露 model 属性）
            name = sysctl_string("machdep.cpu.brand_string");
        }
        if name.is_none() && !cls.is_empty() {
            name = Some(cls);
        }
        let name = name.filter(|s| !s.is_empty());
        let vendor = name.as_deref().and_then(|n| gpu_vendor_of(n, &vendor_raw));
        out.push(GpuInfo {
            name,
            vendor,
            driver_version: driver,
            memory_total: vram_mb,
            usage_percent: usage,
            memory_used: mem_used,
            temperature_c: temp,
        });
    }
    out
}

/* ==================== 电池 ==================== */

#[derive(Default)]
pub(crate) struct BatteryInfo {
    pub name: String,
    pub percentage: Option<f64>,
    pub full_charge_mah: Option<f64>,
    pub design_mah: Option<f64>,
    pub cycle_count: Option<i64>,
    pub temperature_c: Option<f64>,
    pub voltage_v: Option<f64>,
    pub state: String,
    pub time_to_empty_sec: Option<i64>,
    pub time_to_full_sec: Option<i64>,
    pub serial: Option<String>,
    pub manufacturer: Option<String>,
    pub chemistry: Option<String>,
    pub manufacture_date: Option<String>,
}

/// 枚举 `AppleSmartBattery` 节点属性（与 `ioreg -r -c AppleSmartBattery -a` 同源）。
pub(crate) fn batteries() -> Vec<BatteryInfo> {
    let mut out = Vec::new();
    for b in matching("AppleSmartBattery") {
        let Some(p) = b.props() else { continue };
        let pp = p.p();
        let device_name = dict_str(pp, "DeviceName");
        let serial_no = dict_str(pp, "BatterySerialNumber").or_else(|| dict_str(pp, "Serial"));
        let max_cap = dict_u64(pp, "MaxCapacity").or_else(|| dict_u64(pp, "AppleRawMaxCapacity"));
        let cur_cap = dict_u64(pp, "CurrentCapacity").or_else(|| dict_u64(pp, "AppleRawCurrentCapacity"));
        let design = dict_u64(pp, "DesignCapacity");
        if device_name.is_none() && cur_cap.is_none() && max_cap.is_none() {
            continue;
        }
        let name = device_name.clone().or_else(|| serial_no.clone()).unwrap_or_else(|| format!("BAT{}", out.len()));
        let pct = match (cur_cap, max_cap) {
            (Some(c), Some(m)) if m > 0 => Some((100.0 * c as f64 / m as f64 * 10.0).round() / 10.0),
            _ => None,
        };
        let mut info = BatteryInfo {
            name,
            percentage: pct,
            full_charge_mah: max_cap.map(|v| v as f64),
            design_mah: design.map(|v| v as f64),
            cycle_count: dict_u64(pp, "CycleCount").map(|v| v as i64),
            serial: serial_no,
            manufacturer: dict_str(pp, "Manufacturer"),
            ..Default::default()
        };
        // AppleSmartBattery.Temperature：常见口径是 0.01 °C（3030 → 30.3 °C），
        // 部分机型给 0.01 K；先按 0.01 °C 解释，落在合理区间才采用，否则尝试开尔文换算。
        if let Some(t) = dict_i64_signed(pp, "Temperature") {
            let centi_c = t as f64 / 100.0;
            let c = if (0.0..=100.0).contains(&centi_c) { centi_c } else { t as f64 / 100.0 - 273.15 };
            if (-20.0..=100.0).contains(&c) {
                info.temperature_c = Some((c * 10.0).round() / 10.0);
            }
        }
        if let Some(v) = dict_i64_signed(pp, "Voltage") {
            if v > 0 {
                info.voltage_v = Some((v as f64 / 1000.0 * 1000.0).round() / 1000.0);
            }
        }
        let charging = dict_bool(pp, "IsCharging").unwrap_or(false);
        let external = dict_bool(pp, "ExternalConnected").unwrap_or(false);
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
        info.state = state.to_string();
        // 化学类型：顶层 "Chemistry"，或嵌套 BatteryData.chemistry（真机 ioreg 两处都见过）。
        info.chemistry = dict_str(pp, "Chemistry").or_else(|| {
            let bd = dict_get(pp, "BatteryData");
            dict_str(bd, "chemistry")
        });
        // 出厂日期：AppleSmartBattery."ManufactureDate" 为打包 u32：year=((v>>9)&0x7F)+1980, month=(v>>5)&0x0F, day=v&0x1F；
        // 仅当解出的年月日落在合理范围才采用，否则留 null（不猜测/不冒充）。
        if let Some(v) = dict_u64(pp, "ManufactureDate") {
            let v = v as u32;
            let year = ((v >> 9) & 0x7F) + 1980;
            let month = (v >> 5) & 0x0F;
            let day = v & 0x1F;
            if (1990..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day) {
                info.manufacture_date = Some(format!("{year:04}-{month:02}-{day:02}"));
            }
        }
        // 剩余时间（分钟 → 秒）；放电给 TimeRemaining，充满给 0/65535
        if let Some(min) = dict_i64_signed(pp, "TimeRemaining") {
            if min > 0 && min < 65535 {
                let secs = min.saturating_mul(60);
                if state == "discharging" {
                    info.time_to_empty_sec = Some(secs);
                } else if state == "charging" {
                    info.time_to_full_sec = Some(secs);
                }
            }
        }
        out.push(info);
    }
    out
}

fn dict_i64_signed(dict: CFTypeRef, key: &str) -> Option<i64> {
    cf_i64(dict_get(dict, key))
}

/* ==================== 内核扩展（KextManager） ==================== */

/// 已加载内核扩展的原始信息（来自 IOKit `KextManagerCopyLoadedKextInfo`）。
pub(crate) struct LoadedKext {
    /// bundle id（`CFBundleIdentifier`，缺省时取字典键）。
    pub(crate) identifier: String,
    /// `OSBundlePath`（内核里存的路径提示，不保证仍存在）。
    pub(crate) path: Option<String>,
    /// `OSBundleLoadAddress`：内核基址。
    pub(crate) base_address: Option<u64>,
    /// `OSBundleLoadSize`：加载大小（字节）。
    pub(crate) size: Option<u64>,
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    /// `<IOKit/kext/KextManager.h>`：读取已加载 kext 信息。
    ///
    /// 两个参数传 `NULL` 表示“全部 kext / 全部键”；返回的字典以 bundle id 为键，
    /// 值为该 kext 的信息字典，调用方持有所有权（`CFRelease`）。
    fn KextManagerCopyLoadedKextInfo(
        kext_identifiers: CFTypeRef,
        info_keys: CFTypeRef,
    ) -> CFTypeRef;
}

/// CFNumber 按位当 u64 取（内核地址 > i64::MAX 时 `cf_i64` 会因负值被过滤）。
fn cf_u64_bits(v: CFTypeRef) -> Option<u64> {
    if v.is_null() {
        return None;
    }
    unsafe {
        if CFGetTypeID(v) == CFNumberGetTypeID() {
            let mut x: i64 = 0;
            if CFNumberGetValue(v, SINT64, &mut x as *mut i64 as *mut c_void) != 0 {
                return Some(x as u64);
            }
        }
    }
    cf_i64(v).map(|x| x as u64)
}

/// 原生枚举当前已加载的内核扩展（等价 `kmutil showloaded` / `kextstat`）。
///
/// 数据源为 IOKit `KextManagerCopyLoadedKextInfo(NULL, NULL)`，属公开 API；
/// 返回字典以 bundle id 为键，值为信息字典（`CFBundleIdentifier` /
/// `OSBundlePath` / `OSBundleLoadAddress` / `OSBundleLoadSize`）。
///
/// # 返回值
/// 成功返回 `Ok(kext 列表)`；CF 调用返回空时返回错误描述。
pub(crate) fn loaded_kexts() -> Result<Vec<LoadedKext>, String> {
    let raw = unsafe { KextManagerCopyLoadedKextInfo(ptr::null(), ptr::null()) };
    let dict = Cf::new(raw).ok_or_else(|| {
        format!(
            "KextManagerCopyLoadedKextInfo 返回空（{}）",
            std::io::Error::last_os_error()
        )
    })?;
    let mut out = Vec::new();
    for (k, v) in dict_entries(dict.p()) {
        if v.is_null() {
            continue;
        }
        let identifier = dict_str(v, "CFBundleIdentifier").or_else(|| cf_str(k));
        let Some(identifier) = identifier else { continue };
        out.push(LoadedKext {
            identifier,
            path: dict_str(v, "OSBundlePath"),
            base_address: cf_u64_bits(dict_get(v, "OSBundleLoadAddress")),
            size: cf_u64_bits(dict_get(v, "OSBundleLoadSize")),
        });
    }
    Ok(out)
}

/// 取 IORegistry 中 `AppleSMBIOS` 节点发布的原始 SMBIOS 结构表（`SMBIOS` 属性，CFData）。
///
/// Intel Mac（含 VMware/Veertu 虚拟机）上 `com.apple.driver.AppleSMBIOS` 会把固件的
/// SMBIOS 结构表（Type 0/1/16/17/…）原样导出为该节点的一个 data 属性，用户态可读——
/// 这是 macOS 上**不启子进程**就能拿到物理内存条（Type 17）的公开读取路径，
/// 取代 `system_profiler SPMemoryDataType`。Apple Silicon 没有该节点 → 返回 `None`。
///
/// # 返回值
/// 结构表原始字节；无节点 / 无该属性 / 非 CFData 时返回 `None`
pub(crate) fn smbios_table() -> Option<Vec<u8>> {
    for svc in matching("AppleSMBIOS") {
        let Some(props) = svc.props() else { continue };
        let v = dict_get(props.p(), "SMBIOS");
        if v.is_null() {
            continue;
        }
        unsafe {
            if CFGetTypeID(v) != CFDataGetTypeID() {
                continue;
            }
            let len = CFDataGetLength(v);
            if len <= 0 {
                continue;
            }
            let p = CFDataGetBytePtr(v);
            if p.is_null() {
                continue;
            }
            return Some(std::slice::from_raw_parts(p, len as usize).to_vec());
        }
    }
    None
}
