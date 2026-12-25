//! macOS 平台实现（`libproc` + `sysctl` + CoreFoundation/IOKit 直调，**零子进程**）。
//!
//! # 契约
//! 本文件只需实现一个入口：`call(op, args) -> JSON`，返回值必须是
//! `crate::model::Envelope` 的序列化结果。**不支持的能力必须返回
//! `Envelope { ok: false, error: ... }`**（用 [`unsupported`] 生成），
//! 不要返回空集合——"不支持"与"支持但为空"调用方必须能区分。
//!
//! # 本文件的边界
//! 只放**平台专属**逻辑。三平台一致的字段请走 `crate::common`，
//! 不要复制一份。
//!
//! # macOS 的能力约束（务必先读）
//! macOS 是三平台里能力最弱的：
//!
//! * `libproc`（`proc_listpids` / `proc_pidinfo` / `proc_pidpath` / `proc_pidfdinfo`）
//!   对**同 uid 或 root** 可读，这是本文件的主力接口；
//! * 读取**其他进程**的镜像/内存映射/栈需要 `task_for_pid`，受 SIP 与代码签名限制，
//!   普通签名进程拿不到，因此这些能力对非自身进程一律显式返回不支持；
//! * 事件订阅需要 EndpointSecurity 框架的 Apple 授权 entitlement，本模块拿不到，
//!   **不会用轮询伪装成事件**；
//! * 硬件传感器需要访问 SMC（IOKit 私有接口），无公开 API。
//!
//! 拿不到的能力一律返回"不支持 + 具体原因"，绝不返回编造的 0 或空集合。
//!
//! # 参数与返回
//! `args` 是 JSON 对象字符串，用 `serde_json` 解析；缺字段一律按 `None` 处理，
//! 不允许 panic。所有对外错误都转成 `Envelope::err`，不 panic 跨 FFI 边界。

use crate::common;
use crate::model::{
    unsupported, ActionKind, ActionResult, BatteryInfo, CredentialInfo, DiskIo, Envelope, EnvVar,
    GpuInfo, HandleInfo, KernelModuleInfo, MappingInfo, MemoryModule, ModuleInfo, ProcessDetail,
    ServiceInfo, SocketInfo, ThreadInfo,
};
use crate::PLATFORM;

use std::ffi::CStr;
use std::io::Error;
use std::process;
use std::ptr;

use serde::Serialize;
use serde_json::Value;

/// 序列化失败时的兜底响应：不以空串或空指针返回，避免调用方分不清"失败"与"空结果"。
const FALLBACK_ERR: &str = r#"{"ok":false,"data":null,"error":"结果序列化失败"}"#;

// ============================================================================
// 0. 通用小工具
// ============================================================================

/// 构造成功信封的 JSON。
///
/// # 参数
/// * `data` - 任意可序列化的结果
///
/// # 返回值
/// `Envelope::ok(data)` 的 JSON 串；序列化失败时返回兜底错误 JSON
fn ok_json<T: Serialize>(data: T) -> String {
    match serde_json::to_string(&Envelope::ok(data)) {
        Ok(s) => s,
        Err(_) => FALLBACK_ERR.to_string(),
    }
}

/// 构造失败信封的 JSON。
///
/// # 参数
/// * `error` - 失败原因，任意可显示类型
///
/// # 返回值
/// `Envelope::err(error)` 的 JSON 串
fn err_json<E: std::fmt::Display>(error: E) -> String {
    match serde_json::to_string(&Envelope::<()>::err(error)) {
        Ok(s) => s,
        Err(_) => FALLBACK_ERR.to_string(),
    }
}

/// 标准"平台不支持"错误，附带具体原因。
///
/// # 参数
/// * `op` - 操作名
/// * `reason` - 具体原因（需 root / 需 task_for_pid / 需 entitlement 等）
///
/// # 返回值
/// 失败信封的 JSON 串
fn unsupported_reason(op: &str, reason: &str) -> String {
    err_json(format!("{}；原因: {}", unsupported(op, PLATFORM), reason))
}

/// 解析 args JSON。空串或非法 JSON 一律按"无参数"处理，不 panic。
///
/// # 参数
/// * `args` - JSON 对象字符串，可为空
///
/// # 返回值
/// 解析出的 `Value`；失败时为 `Value::Null`
fn parse_args(args: &str) -> Value {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return Value::Null;
    }
    serde_json::from_str::<Value>(trimmed).unwrap_or(Value::Null)
}

/// 从参数对象里取整数，兼容数字与数字字符串两种写法。
///
/// # 参数
/// * `args` - 参数对象
/// * `keys` - 依次尝试的键名
///
/// # 返回值
/// 首个命中的整数值
fn arg_i64(args: &Value, keys: &[&str]) -> Option<i64> {
    for key in keys {
        match args.get(*key) {
            Some(Value::Number(n)) => {
                if let Some(v) = n.as_i64() {
                    return Some(v);
                }
                if let Some(v) = n.as_u64() {
                    return i64::try_from(v).ok();
                }
                if let Some(v) = n.as_f64() {
                    return Some(v as i64);
                }
            }
            Some(Value::String(s)) => {
                if let Ok(v) = s.trim().parse::<i64>() {
                    return Some(v);
                }
            }
            _ => {}
        }
    }
    None
}

/// 从参数对象里取字符串。数字会被转成其十进制文本。
///
/// # 参数
/// * `args` - 参数对象
/// * `keys` - 依次尝试的键名
///
/// # 返回值
/// 首个命中的字符串；空串视为未提供
fn arg_str(args: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        match args.get(*key) {
            Some(Value::String(s)) => {
                if !s.trim().is_empty() {
                    return Some(s.clone());
                }
            }
            Some(Value::Number(n)) => {
                return Some(n.to_string());
            }
            _ => {}
        }
    }
    None
}

/// 从参数对象里取布尔值，兼容 `true/false/1/0`。
///
/// # 参数
/// * `args` - 参数对象
/// * `keys` - 依次尝试的键名
///
/// # 返回值
/// 首个命中的布尔值
fn arg_bool(args: &Value, keys: &[&str]) -> Option<bool> {
    for key in keys {
        match args.get(*key) {
            Some(Value::Bool(b)) => {
                return Some(*b);
            }
            Some(Value::String(s)) => {
                let lower = s.trim().to_ascii_lowercase();
                if lower == "true" || lower == "1" {
                    return Some(true);
                }
                if lower == "false" || lower == "0" {
                    return Some(false);
                }
            }
            _ => {}
        }
    }
    None
}

/// 取必填的 `pid` 参数。
///
/// # 参数
/// * `args` - 参数对象
///
/// # 返回值
/// 进程 ID；缺失或超出 i32 范围时返回错误描述
fn require_pid(args: &Value) -> Result<i32, String> {
    match arg_i64(args, &["pid"]) {
        Some(v) => i32::try_from(v).map_err(|_| format!("pid 超出 i32 范围: {}", v)),
        None => Err("缺少参数 pid".to_string()),
    }
}

/// 最近一次系统调用的 errno 文本。
///
/// # 返回值
/// errno 的可读描述
fn last_errno() -> String {
    Error::last_os_error().to_string()
}

/// 读小端/本机序 u32（本机序，与内核写入一致）。
///
/// # 参数
/// * `buf` - 原始字节缓冲
/// * `off` - 偏移
///
/// # 返回值
/// 越界时返回 `None`
fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    if off + 4 > buf.len() {
        return None;
    }
    let mut b = [0u8; 4];
    b.copy_from_slice(&buf[off..off + 4]);
    Some(u32::from_ne_bytes(b))
}

/// 读本机序 u64。
///
/// # 参数
/// * `buf` - 原始字节缓冲
/// * `off` - 偏移
///
/// # 返回值
/// 越界时返回 `None`
fn read_u64(buf: &[u8], off: usize) -> Option<u64> {
    if off + 8 > buf.len() {
        return None;
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&buf[off..off + 8]);
    Some(u64::from_ne_bytes(b))
}

/// 从字节缓冲的指定偏移读 NUL 结尾字符串。
///
/// # 参数
/// * `buf` - 原始字节缓冲
/// * `off` - 起始偏移
/// * `max` - 最多看多少字节
///
/// # 返回值
/// 去掉首尾空白的字符串；空白串或越界返回 `None`
fn read_cstr(buf: &[u8], off: usize, max: usize) -> Option<String> {
    if off >= buf.len() {
        return None;
    }
    let end = std::cmp::min(off.saturating_add(max), buf.len());
    let slice = &buf[off..end];
    let nul = slice.iter().position(|c| *c == 0).unwrap_or(slice.len());
    let text = String::from_utf8_lossy(&slice[..nul]).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

// ============================================================================
// 1. libproc：进程 BSD 信息
// ============================================================================

/// `struct proc_bsdinfo`（PROC_PIDTBSDINFO）里本实现关心的字段。
///
/// 只保留稳定可用的部分；结构体尾部字段在历史版本里是**追加**的，因此用偏移 +
/// 长度校验的方式读取，字段缺失时返回 `None` 而不是读出垃圾。
struct BsdInfo {
    /// 父进程 ID。
    ppid: i32,
    /// 有效用户 ID（`pbi_uid`）。
    uid: u32,
    /// 有效组 ID（`pbi_gid`）。
    gid: u32,
    /// 真实用户 ID。
    ruid: u32,
    /// 真实组 ID。
    rgid: u32,
    /// 进程状态码（SIDL=1 / SRUN=2 / SSLEEP=3 / SSTOP=4 / SZOMB=5）。
    status: u32,
    /// nice 值。
    nice: i32,
    /// 已打开文件数（含 socket/pipe 等 fd）。
    nfiles: u32,
    /// 启动秒。
    start_sec: u64,
    /// 启动微秒。
    start_usec: u64,
    /// 短命令名（16 字节）。
    comm: Option<String>,
}

/// 读取进程的 BSD 信息。
///
/// # 参数
/// * `pid` - 进程 ID
///
/// # 返回值
/// 解析出的信息；进程不存在或无权限时返回错误描述
fn bsd_info(pid: i32) -> Result<BsdInfo, String> {
    let mut buf = [0u8; 256];
    let rc = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len() as i32,
        )
    };
    if rc <= 0 {
        return Err(proc_err(pid, "PROC_PIDTBSDINFO"));
    }
    Ok(parse_bsd_info(&buf[..rc as usize]))
}

/// 按 `struct proc_bsdinfo` 的固定偏移解析字节缓冲。
///
/// # 参数
/// * `buf` - `proc_pidinfo` 写入的缓冲（长度以返回值为准）
///
/// # 返回值
/// 解析结果，缺字段时用安全默认值（`0` / `None`）
fn parse_bsd_info(buf: &[u8]) -> BsdInfo {
    BsdInfo {
        ppid: read_u32(buf, 16).map(|v| v as i32).unwrap_or(0),
        uid: read_u32(buf, 20).unwrap_or(0),
        gid: read_u32(buf, 24).unwrap_or(0),
        ruid: read_u32(buf, 28).unwrap_or(0),
        rgid: read_u32(buf, 32).unwrap_or(0),
        status: read_u32(buf, 4).unwrap_or(0),
        nice: read_u32(buf, 116).map(|v| v as i32).unwrap_or(0),
        nfiles: read_u32(buf, 96).unwrap_or(0),
        start_sec: read_u64(buf, 120).unwrap_or(0),
        start_usec: read_u64(buf, 128).unwrap_or(0),
        // pbi_comm 位于偏移 48，长度 MAXCOMLEN=16
        comm: read_cstr(buf, 48, libc::MAXCOMLEN),
    }
}

/// 把 BSD 状态码翻译成模型里的状态串。
///
/// # 参数
/// * `code` - `pbi_status`
///
/// # 返回值
/// running / sleeping / stopped / zombie / idle / unknown
fn status_str(code: u32) -> String {
    match code {
        1 => "idle".to_string(),
        2 => "running".to_string(),
        3 => "sleeping".to_string(),
        4 => "stopped".to_string(),
        5 => "zombie".to_string(),
        _ => "unknown".to_string(),
    }
}

/// 由 nice 值给出调度优先级类别。
///
/// macOS 的实时调度类（SCHED_FIFO/SCHED_RR）需 `task_for_pid` 才能读他进程，
/// 这里只按 nice 给出相对高低，不冒充实时类。
///
/// # 参数
/// * `nice` - nice 值
///
/// # 返回值
/// high / low / normal
fn priority_class(nice: i32) -> String {
    if nice < 0 {
        "high".to_string()
    } else if nice > 0 {
        "low".to_string()
    } else {
        "normal".to_string()
    }
}

/// 由 BSD 启动时间字段计算 Unix 毫秒。
///
/// # 参数
/// * `sec` - 启动秒
/// * `usec` - 启动微秒
///
/// # 返回值
/// 毫秒时间戳；`sec` 为 0（struct 尾部字段缺失）时返回 `None`
fn start_time_ms(sec: u64, usec: u64) -> Option<i64> {
    if sec == 0 {
        return None;
    }
    Some((sec as i64) * 1000 + (usec as i64) / 1000)
}

/// 取进程会话 ID（Unix 语义的 session）。
///
/// # 参数
/// * `pid` - 进程 ID
///
/// # 返回值
/// 会话 ID；进程不存在时返回 `None`
fn session_id_of(pid: i32) -> Option<u32> {
    let sid = unsafe { libc::getsid(pid) };
    if sid < 0 {
        None
    } else {
        u32::try_from(sid).ok()
    }
}

/// 统一的 libproc 调用失败描述，按 errno 给出可执行的原因。
///
/// # 参数
/// * `pid` - 目标进程
/// * `what` - 失败的调用名
///
/// # 返回值
/// 失败描述
fn proc_err(pid: i32, what: &str) -> String {
    match Error::last_os_error().raw_os_error() {
        Some(libc::ESRCH) => format!("进程 {} 不存在", pid),
        Some(libc::EPERM) => {
            format!("读取进程 {} 的 {} 需要与目标同 uid 或 root 权限", pid, what)
        }
        _ => format!("读取进程 {} 的 {} 失败: {}", pid, what, last_errno()),
    }
}

/// 取进程可执行文件路径（`proc_pidpath`）。
///
/// # 参数
/// * `pid` - 进程 ID
///
/// # 返回值
/// 可执行文件路径；取不到返回 `None`
fn pid_path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let rc = unsafe {
        libc::proc_pidpath(
            pid,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len() as u32,
        )
    };
    if rc <= 0 {
        return None;
    }
    read_cstr(&buf, 0, buf.len())
}

/// 用 libproc 补齐一条进程记录的 macOS 可读字段。
///
/// 补齐 `ppid` / `uid` / `gid` / `status` / `priority` / `priority_class` /
/// `session_id` / `handle_count` / `start_time_ms`；读不到的保持原值，不写死 0。
///
/// # 参数
/// * `p` - 待补齐的进程详情，原地修改
fn enrich_process(p: &mut ProcessDetail) {
    if let Ok(b) = bsd_info(p.pid) {
        if b.ppid > 0 {
            p.ppid = Some(b.ppid);
        }
        if let Ok(uid) = i32::try_from(b.uid) {
            p.uid = Some(uid);
        }
        if let Ok(gid) = i32::try_from(b.gid) {
            p.gid = Some(gid);
        }
        p.status = status_str(b.status);
        p.priority = Some(b.nice);
        p.priority_class = Some(priority_class(b.nice));
        if let Some(ms) = start_time_ms(b.start_sec, b.start_usec) {
            p.start_time_ms = Some(ms);
        }
        if b.nfiles > 0 {
            p.handle_count = Some(b.nfiles);
        }
        if p.name.is_empty() {
            if let Some(comm) = b.comm.clone() {
                p.name = comm;
            }
        }
        if p.user.is_none() {
            p.user = common::user_name(b.uid);
        }
    }
    if p.exe_path.is_none() {
        p.exe_path = pid_path(p.pid);
    }
    p.session_id = session_id_of(p.pid);
}

// ============================================================================
// 3. process.* 实现
// ============================================================================

/// `process.list`：在 sysinfo 基线上补齐 macOS 可读字段。
///
/// # 返回值
/// 进程详情列表的 JSON 信封
fn op_process_list() -> String {
    let mut list = common::sysinfo_processes();
    for p in list.iter_mut() {
        enrich_process(p);
    }
    ok_json(list)
}

/// `process.detail`：按 pid 返回单个进程详情。
///
/// # 参数
/// * `args` - 需含 `pid`
///
/// # 返回值
/// 进程详情 JSON 信封
fn op_process_detail(args: &Value) -> String {
    let pid = match require_pid(args) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    let mut list = common::sysinfo_processes();
    match list.iter().position(|p| p.pid == pid) {
        Some(idx) => {
            let mut detail = list.remove(idx);
            enrich_process(&mut detail);
            ok_json(detail)
        }
        None => err_json(format!(
            "进程 {} 不在进程列表内（可能已退出或对当前用户不可见）",
            pid
        )),
    }
}

/// 列出进程的 fd 表（PROC_PIDLISTFDS）。
///
/// `proc_pidinfo` 在缓冲区为 NULL 时返回所需字节数；缓冲区被打满时翻倍重试。
///
/// # 参数
/// * `pid` - 进程 ID
///
/// # 返回值
/// `(fd, fdtype)` 列表；进程不存在或无权限时返回错误描述
fn list_fds(pid: i32) -> Result<Vec<(i32, u32)>, String> {
    let need = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            ptr::null_mut(),
            0,
        )
    };
    let mut cap = if need > 0 { need as usize + 64 } else { 4096 };
    for _ in 0..3 {
        let mut buf = vec![0u8; cap];
        let rc = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDLISTFDS,
                0,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len() as i32,
            )
        };
        if rc < 0 {
            return Err(proc_err(pid, "PROC_PIDLISTFDS"));
        }
        let used = rc as usize;
        if used == 0 {
            return Ok(Vec::new());
        }
        if used < buf.len() {
            return Ok(parse_fd_list(&buf[..used]));
        }
        cap = cap.saturating_mul(2);
    }
    Err(format!("进程 {} 的 fd 列表过大，三次扩容后仍未读全", pid))
}

/// 解析 `PROC_PIDLISTFDS` 返回的 `struct proc_fdinfo` 数组（每项 8 字节）。
///
/// # 参数
/// * `bytes` - 原始缓冲
///
/// # 返回值
/// `(fd, fdtype)` 列表
fn parse_fd_list(bytes: &[u8]) -> Vec<(i32, u32)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= bytes.len() {
        let fd = read_u32(bytes, off).map(|v| v as i32).unwrap_or(-1);
        let fdtype = read_u32(bytes, off + 4).unwrap_or(u32::MAX);
        if fd >= 0 {
            out.push((fd, fdtype));
        }
        off += 8;
    }
    out
}

/// 读取单个 vnode fd 的路径（PROC_PIDFDVNODEPATHINFO）。
///
/// 结构为 `struct vnode_fdinfo`（32 字节）后跟 `char pvip_path[MAXPATHLEN]`。
///
/// # 参数
/// * `pid` - 进程 ID
/// * `fd` - fd 号
///
/// # 返回值
/// `(是否目录, 路径)`；读不到时返回 `(false, None)`
fn vnode_path(pid: i32, fd: i32) -> (bool, Option<String>) {
    /// `PROC_PIDFDVNODEPATHINFO`
    const PROC_PIDFDVNODEPATHINFO: i32 = 2;
    /// vnode 路径结构：32 字节定长头 + MAXPATHLEN(1024)
    const VNODE_BUF: usize = 32 + 1024;
    let mut buf = vec![0u8; VNODE_BUF];
    let rc = unsafe {
        libc::proc_pidfdinfo(
            pid,
            fd,
            PROC_PIDFDVNODEPATHINFO,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len() as i32,
        )
    };
    if rc <= 0 {
        return (false, None);
    }
    // pvi_type 位于偏移 28，VDIR=2
    let is_dir = read_u32(&buf, 28) == Some(2);
    (is_dir, read_cstr(&buf, 32, 1024))
}

/// 读取单个 fd 的打开标志（`struct proc_fileinfo.fi_open_flags`）。
///
/// # 参数
/// * `pid` - 进程 ID
/// * `fd` - fd 号
///
/// # 返回值
/// 以 `0x` 开头的十六进制标志串
fn fd_access(pid: i32, fd: i32) -> Option<String> {
    /// `PROC_PIDFDVNODEINFO`
    const PROC_PIDFDVNODEINFO: i32 = 1;
    /// `struct vnode_fdinfo` 定长部分
    const VNODE_HDR: usize = 32;
    let mut buf = vec![0u8; VNODE_HDR];
    let rc = unsafe {
        libc::proc_pidfdinfo(
            pid,
            fd,
            PROC_PIDFDVNODEINFO,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len() as i32,
        )
    };
    if rc <= 0 {
        return None;
    }
    read_u32(&buf, 0).map(|flags| format!("0x{:x}", flags))
}

/// 把 fd 类型翻译成模型里的 kind，并尽量取到目标名。
///
/// # 参数
/// * `pid` - 进程 ID
/// * `fd` - fd 号
/// * `fdtype` - `PROX_FDTYPE_*`
///
/// # 返回值
/// `(kind, name)`
fn fd_kind_and_name(pid: i32, fd: i32, fdtype: u32) -> (String, Option<String>) {
    match fdtype as i32 {
        libc::PROX_FDTYPE_VNODE => {
            let (is_dir, path) = vnode_path(pid, fd);
            if is_dir {
                ("directory".to_string(), path)
            } else {
                ("file".to_string(), path)
            }
        }
        libc::PROX_FDTYPE_SOCKET => ("socket".to_string(), None),
        libc::PROX_FDTYPE_PIPE => ("pipe".to_string(), None),
        libc::PROX_FDTYPE_KQUEUE => ("event".to_string(), None),
        libc::PROX_FDTYPE_FSEVENTS => ("event".to_string(), None),
        libc::PROX_FDTYPE_PSHM => ("unknown".to_string(), None),
        libc::PROX_FDTYPE_PSEM => ("unknown".to_string(), None),
        libc::PROX_FDTYPE_ATALK => ("socket".to_string(), None),
        libc::PROX_FDTYPE_NETPOLICY => ("unknown".to_string(), None),
        libc::PROX_FDTYPE_CHANNEL => ("unknown".to_string(), None),
        libc::PROX_FDTYPE_NEXUS => ("unknown".to_string(), None),
        _ => ("unknown".to_string(), None),
    }
}

/// `process.handles`：列出进程 fd（对同 uid 或 root 可用，无需 task_for_pid）。
///
/// # 参数
/// * `args` - 需含 `pid`
///
/// # 返回值
/// [`HandleInfo`] 列表的 JSON 信封
fn op_process_handles(args: &Value) -> String {
    let pid = match require_pid(args) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    let fds = match list_fds(pid) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    let mut out = Vec::with_capacity(fds.len());
    for (fd, fdtype) in fds {
        let (kind, name) = fd_kind_and_name(pid, fd, fdtype);
        out.push(HandleInfo {
            id: fd.to_string(),
            kind,
            name,
            access: fd_access(pid, fd),
            ref_count: None,
        });
    }
    ok_json(out)
}

/// `process.credential`：进程凭据。
///
/// macOS 没有 Windows 的令牌概念，`token_type` / `impersonation_level` /
/// `privileges` 一律为空；`elevated` 以"有效 uid 是否为 0（root）"表达。
///
/// # 参数
/// * `args` - 需含 `pid`
///
/// # 返回值
/// [`CredentialInfo`] 的 JSON 信封
fn op_process_credential(args: &Value) -> String {
    let pid = match require_pid(args) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    let b = match bsd_info(pid) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    let credentials = CredentialInfo {
        owner: common::user_name(b.uid),
        // macOS 无令牌：下列字段没有对应语义，保持空而不是硬填
        token_type: None,
        impersonation_level: None,
        integrity_level: None,
        elevated: Some(b.uid == 0),
        // 进程附加组需 task_for_pid 才能枚举，不伪造
        groups: Vec::new(),
        privileges: Vec::new(),
        capabilities: Vec::new(),
        seccomp: None,
        no_new_privs: None,
        security_label: None,
        // entitlements 需 codesign 解析目标签名，且对他进程多为不可读，不伪造
        entitlements: Vec::new(),
    };
    // ruid/rgid 仅用于校验读取成功，不进模型（模型无真实 uid 字段）
    let _ = (b.ruid, b.rgid);
    ok_json(credentials)
}

/// 列出本进程已加载的镜像（`_dyld_*`）。
///
/// # 返回值
/// 模块列表
///
/// `libc` 把 `_dyld_*` 系列标为 deprecated 并建议 `mach2` crate，但本模块依赖里
/// 没有 `mach2`（`Cargo.toml` 不允许改），故沿用 `libc` 的稳定声明。
#[allow(deprecated)]
fn self_modules() -> Vec<ModuleInfo> {
    let count = unsafe { libc::_dyld_image_count() };
    let mut out = Vec::new();
    let mut i = 0u32;
    while i < count {
        let name_ptr = unsafe { libc::_dyld_get_image_name(i) };
        let path = if name_ptr.is_null() {
            None
        } else {
            let cstr = unsafe { CStr::from_ptr(name_ptr) };
            Some(cstr.to_string_lossy().into_owned())
        };
        let header = unsafe { libc::_dyld_get_image_header(i) };
        let base = header as u64;
        let name = match path.as_deref() {
            Some(p) => p.rsplit('/').next().unwrap_or("").to_string(),
            None => String::new(),
        };
        out.push(ModuleInfo {
            name,
            path,
            base_address: if base == 0 {
                None
            } else {
                Some(format!("0x{:x}", base))
            },
            size: None,
            version: None,
            company: None,
            description: None,
            signature: None,
        });
        i += 1;
    }
    out
}

/// `process.modules`：已加载模块。
///
/// 仅本进程可用 `_dyld_image_count`；其他进程需
/// `task_for_pid` + `task_info(TASK_DYLD_INFO)` + `mach_vm_read` 读远端
/// `dyld_all_image_infos`，受 SIP 与代码签名限制。
///
/// # 参数
/// * `args` - 可选 `pid`，缺省为本进程
///
/// # 返回值
/// [`ModuleInfo`] 列表的 JSON 信封
fn op_process_modules(args: &Value) -> String {
    let self_pid = process::id() as i32;
    let pid = arg_i64(args, &["pid"])
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(self_pid);
    if pid != self_pid {
        return unsupported_reason(
            "process.modules",
            "读取其他进程已加载镜像需 task_for_pid + task_info(TASK_DYLD_INFO) + mach_vm_read，\
             受 SIP 与代码签名限制对普通进程不可用；仅支持查询本进程（_dyld_image_count）",
        );
    }
    ok_json(self_modules())
}

/// 列出进程线程 ID（PROC_PIDLISTTHREADS）。
///
/// # 参数
/// * `pid` - 进程 ID
///
/// # 返回值
/// 线程信息列表；每项的详细信息（优先级/CPU 时间）需 task_for_pid，故留空
fn threads_of(pid: i32) -> Result<Vec<ThreadInfo>, String> {
    /// `PROC_PIDLISTTHREADS`
    const PROC_PIDLISTTHREADS: i32 = 6;
    let need = unsafe {
        libc::proc_pidinfo(
            pid,
            PROC_PIDLISTTHREADS,
            0,
            ptr::null_mut(),
            0,
        )
    };
    if need <= 0 {
        return Err(proc_err(pid, "PROC_PIDLISTTHREADS"));
    }
    let mut buf = vec![0u8; need as usize + 64];
    let rc = unsafe {
        libc::proc_pidinfo(
            pid,
            PROC_PIDLISTTHREADS,
            0,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len() as i32,
        )
    };
    if rc <= 0 {
        return Err(proc_err(pid, "PROC_PIDLISTTHREADS"));
    }
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= rc as usize {
        // 64 位系统上 PROC_PIDLISTTHREADS 每项为 uint64 的 thread id
        let tid = read_u64(&buf, off).unwrap_or(0);
        if tid != 0 {
            out.push(ThreadInfo {
                tid: tid as i64,
                pid,
                status: None,
                priority: None,
                user_time_ms: None,
                kernel_time_ms: None,
                start_address: None,
                stack_base: None,
                wait_reason: None,
                name: None,
            });
        }
        off += 8;
    }
    Ok(out)
}

/// `process.threads`：线程列表。
///
/// # 参数
/// * `args` - 需含 `pid`
///
/// # 返回值
/// [`ThreadInfo`] 列表的 JSON 信封
fn op_process_threads(args: &Value) -> String {
    let pid = match require_pid(args) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    match threads_of(pid) {
        Ok(v) => ok_json(v),
        Err(e) => err_json(e),
    }
}

/// 跳过缓冲中的一条 NUL 结尾字符串，返回下一条的起点。
///
/// # 参数
/// * `buf` - 缓冲
/// * `from` - 起始偏移
///
/// # 返回值
/// 下一个偏移；`from` 越界时返回缓冲长度
fn skip_cstr(buf: &[u8], from: usize) -> usize {
    if from >= buf.len() {
        return buf.len();
    }
    match buf[from..].iter().position(|c| *c == 0) {
        Some(p) => from + p + 1,
        None => buf.len(),
    }
}

/// 解析 `sysctl KERN_PROCARGS2` 的结果，提取环境变量。
///
/// 布局：`int argc` → 可执行路径（NUL 结尾）→ 若干对齐 NUL → `argc` 个
/// argv（NUL 结尾）→ 环境变量（NUL 结尾，以空串收尾）。
///
/// # 参数
/// * `buf` - 内核写入的缓冲
///
/// # 返回值
/// 环境变量列表；布局不符时返回空列表而不是乱报
fn parse_procargs2(buf: &[u8]) -> Vec<EnvVar> {
    if buf.len() < 4 {
        return Vec::new();
    }
    let argc = read_u32(buf, 0).unwrap_or(0) as usize;
    let mut off = 4usize;
    // 可执行路径
    off = skip_cstr(buf, off);
    // 对齐用的连续 NUL
    while off < buf.len() && buf[off] == 0 {
        off += 1;
    }
    // argv
    for _ in 0..argc {
        if off >= buf.len() {
            return Vec::new();
        }
        off = skip_cstr(buf, off);
    }
    let mut out = Vec::new();
    while off < buf.len() {
        if buf[off] == 0 {
            break;
        }
        let end = match buf[off..].iter().position(|c| *c == 0) {
            Some(p) => off + p,
            None => buf.len(),
        };
        let text = String::from_utf8_lossy(&buf[off..end]).into_owned();
        if let Some(eq) = text.find('=') {
            if eq > 0 {
                out.push(EnvVar {
                    key: text[..eq].to_string(),
                    value: text[eq + 1..].to_string(),
                });
            }
        }
        off = end + 1;
    }
    out
}

/// 统一的 `sysctl` 失败描述。
///
/// # 参数
/// * `pid` - 目标进程
/// * `what` - 失败的调用名
///
/// # 返回值
/// 失败描述
fn env_err(pid: i32, what: &str) -> String {
    match Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => format!(
            "读取进程 {} 的 {} 需要 root 权限（非 root 只能读取自身 uid 的进程）",
            pid, what
        ),
        Some(libc::ESRCH) => format!("进程 {} 不存在", pid),
        _ => format!("读取进程 {} 的 {} 失败: {}", pid, what, last_errno()),
    }
}

/// 读取进程环境变量（`sysctl KERN_PROCARGS2`）。
///
/// # 参数
/// * `pid` - 进程 ID
///
/// # 返回值
/// 环境变量列表；无权限时返回错误描述
fn env_of(pid: i32) -> Result<Vec<EnvVar>, String> {
    let mut argmax: libc::c_int = 0;
    let mut argmax_len = std::mem::size_of::<libc::c_int>();
    let mut mib_argmax = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let rc = unsafe {
        libc::sysctl(
            mib_argmax.as_mut_ptr(),
            mib_argmax.len() as u32,
            &mut argmax as *mut libc::c_int as *mut libc::c_void,
            &mut argmax_len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || argmax <= 0 {
        return Err(format!("读取内核参数 KERN_ARGMAX 失败: {}", last_errno()));
    }
    let mut buf = vec![0u8; argmax as usize];
    let mut buf_len = buf.len();
    let mut mib_args = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let rc2 = unsafe {
        libc::sysctl(
            mib_args.as_mut_ptr(),
            mib_args.len() as u32,
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut buf_len,
            ptr::null_mut(),
            0,
        )
    };
    if rc2 != 0 {
        return Err(env_err(pid, "KERN_PROCARGS2"));
    }
    if buf_len > buf.len() {
        buf_len = buf.len();
    }
    Ok(parse_procargs2(&buf[..buf_len]))
}

/// `process.env`：环境变量。
///
/// # 参数
/// * `args` - 需含 `pid`
///
/// # 返回值
/// [`EnvVar`] 列表的 JSON 信封
fn op_process_env(args: &Value) -> String {
    let pid = match require_pid(args) {
        Ok(v) => v,
        Err(e) => {
            return err_json(e);
        }
    };
    match env_of(pid) {
        Ok(v) => ok_json(v),
        Err(e) => err_json(e),
    }
}

/// 读取本进程的内存映射（`mach_vm_region`）。
///
/// 只对本进程可行：`mach_vm_region` 需要目标 task port，他进程走 `task_for_pid`。
/// 返回的 `info` 是 `natural_t` 数组，前三个 natural 依次为
/// protection / max_protection / inheritance。
///
/// # 返回值
/// 映射列表；首个 region 就失败时返回错误描述
///
/// `libc::mach_task_self` 被标为 deprecated（建议 `mach2` crate），但依赖里没有
/// `mach2`，故沿用 `libc` 声明。
#[allow(deprecated)]
fn self_mappings() -> Result<Vec<MappingInfo>, String> {
    /// `VM_REGION_BASIC_INFO_64`
    const VM_REGION_BASIC_INFO_64: i32 = 9;
    /// `KERN_SUCCESS`
    const KERN_SUCCESS: i32 = 0;
    /// `KERN_INVALID_ADDRESS`：区域遍历的正常结束标志
    const KERN_INVALID_ADDRESS: i32 = 1;
    /// 单个进程最多收集的区域数，防御性上限，避免异常时死循环
    const MAX_REGIONS: usize = 200_000;

    let task = unsafe { libc::mach_task_self() };
    let pid = process::id() as i32;
    let mut out: Vec<MappingInfo> = Vec::new();
    let mut address: u64 = 0;
    loop {
        let mut size: u64 = 0;
        let mut info = [0i32; 12];
        let mut count: u32 = info.len() as u32;
        let mut object_name: u32 = 0;
        let kr = unsafe {
            mach_vm_region(
                task,
                &mut address,
                &mut size,
                VM_REGION_BASIC_INFO_64,
                info.as_mut_ptr(),
                &mut count,
                &mut object_name,
            )
        };
        if object_name != 0 {
            unsafe {
                mach_port_deallocate(task, object_name);
            }
        }
        if kr == KERN_INVALID_ADDRESS {
            break;
        }
        if kr != KERN_SUCCESS {
            if out.is_empty() {
                return Err(format!("mach_vm_region 失败（kern_return={}）", kr));
            }
            break;
        }
        let protection = info.first().copied().unwrap_or(0);
        let path = region_path(pid, address);
        out.push(MappingInfo {
            base_address: format!("0x{:x}", address),
            size,
            protection: prot_str(protection),
            kind: mapping_kind(path.as_deref(), protection),
            path,
        });
        if size == 0 || out.len() >= MAX_REGIONS {
            break;
        }
        address = address.wrapping_add(size);
    }
    Ok(out)
}

/// 取包含指定地址的映射对应的文件路径（`proc_regionfilename`）。
///
/// # 参数
/// * `pid` - 进程 ID
/// * `address` - 区域内地址
///
/// # 返回值
/// 文件路径；匿名映射返回 `None`
fn region_path(pid: i32, address: u64) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let rc = unsafe {
        libc::proc_regionfilename(
            pid,
            address,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len() as u32,
        )
    };
    if rc <= 0 {
        return None;
    }
    read_cstr(&buf, 0, buf.len())
}

/// 把 `vm_prot_t` 掩码转成 `rwx` 三字符串。
///
/// # 参数
/// * `prot` - 权限掩码（VM_PROT_READ=1 / WRITE=2 / EXECUTE=4）
///
/// # 返回值
/// 形如 `r-x` 的串
fn prot_str(prot: i32) -> String {
    let read = if prot & 1 != 0 { 'r' } else { '-' };
    let write = if prot & 2 != 0 { 'w' } else { '-' };
    let execute = if prot & 4 != 0 { 'x' } else { '-' };
    format!("{}{}{}", read, write, execute)
}

/// 推断映射类别。
///
/// # 参数
/// * `path` - 映射文件路径
/// * `prot` - 权限掩码
///
/// # 返回值
/// image / mapped / private / stack / heap / unknown
fn mapping_kind(path: Option<&str>, prot: i32) -> String {
    match path {
        Some(p) if p.starts_with('/') => {
            if p.contains(".dylib") || p.starts_with("/usr/lib") || p.starts_with("/System") {
                "image".to_string()
            } else {
                "mapped".to_string()
            }
        }
        Some(_) => "mapped".to_string(),
        None => {
            // 无路径的匿名区域：无执行权限时按私有数据区归类
            if prot & 4 == 0 {
                "private".to_string()
            } else {
                "unknown".to_string()
            }
        }
    }
}

/// `process.mappings`：内存映射。
///
/// # 参数
/// * `args` - 可选 `pid`，缺省为本进程
///
/// # 返回值
/// [`MappingInfo`] 列表的 JSON 信封
fn op_process_mappings(args: &Value) -> String {
    let self_pid = process::id() as i32;
    let pid = match arg_i64(args, &["pid"]) {
        Some(v) => match i32::try_from(v) {
            Ok(p) => p,
            Err(_) => {
                return err_json(format!("pid 超出 i32 范围: {}", v));
            }
        },
        None => self_pid,
    };
    if pid != self_pid {
        return unsupported_reason(
            "process.mappings",
            "读取其他进程的内存映射需 task_for_pid（受 SIP 与代码签名限制）；\
             仅支持查询本进程（mach_vm_region）",
        );
    }
    match self_mappings() {
        Ok(v) => ok_json(v),
        Err(e) => err_json(e),
    }
}

/// `process.stack`：栈回溯。
///
/// 本模块不做远程内存读取，因此他进程用户态栈与内核态栈都返回不支持。
///
/// # 参数
/// * `args` - 含 `pid` / `tid` / `kernel`
///
/// # 返回值
/// 一律为失败信封（附带具体原因）
fn op_process_stack(args: &Value) -> String {
    let kernel = arg_bool(args, &["kernel"]).unwrap_or(false);
    if kernel {
        return unsupported_reason(
            "process.stack",
            "内核态栈需通过内核扩展（kext）或内核调试器获取，用户态库无此能力",
        );
    }
    unsupported_reason(
        "process.stack",
        "读取其他进程的用户态栈需 task_for_pid（受 SIP 与代码签名限制）并对目标内存做 \
         mach_vm_read；本模块不实现远程栈回溯，也不返回伪造帧",
    )
}

// ============================================================================
// 4. 系统级能力
// ============================================================================

/// 读取每块磁盘的累计 IO（IOKit `IOBlockStorageDriver/Statistics`）。
///
/// `iostat` 只输出速率，没有累计字节数，因此这里走 IOKit 属性。
///
/// # 返回值
/// 磁盘 IO 列表；无法解析时返回空列表（由调用方转成明确的不支持说明）
fn disks_io() -> Result<Vec<DiskIo>, String> {
    // 纯 IOKit 原生：复用 perf.snapshot 已验证的 IOBlockStorageDriver Statistics 采集器，
    // 不调用 `ioreg` 等外部命令。
    let mut out: Vec<DiskIo> = Vec::new();
    for (name, c) in crate::perf_macos_iokit::disk_io_counters() {
        if c.read_bytes <= 0.0 && c.write_bytes <= 0.0 {
            continue;
        }
        out.push(DiskIo {
            name,
            read_bytes: c.read_bytes.max(0.0) as u64,
            written_bytes: c.write_bytes.max(0.0) as u64,
            read_count: c.read_ops.max(0.0) as u64,
            write_count: c.write_ops.max(0.0) as u64,
            queue_depth: None,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// `disk.io`：每磁盘累计 IO。
///
/// # 返回值
/// [`DiskIo`] 列表的 JSON 信封
fn op_disk_io() -> String {
    match disks_io() {
        Ok(v) if !v.is_empty() => ok_json(v),
        Ok(_) => err_json(
            "无法从 IOKit 读取块设备统计：ioreg 未返回 IOBlockStorageDriver 的 Statistics 字典",
        ),
        Err(e) => err_json(e),
    }
}

/// 根据加速器节点名推断 GPU 厂商。
///
/// # 参数
/// * `node` - IOKit 节点名
///
/// # 返回值
/// apple / amd / intel / nvidia / unknown
fn gpu_vendor(node: &str) -> String {
    let upper = node.to_ascii_uppercase();
    if upper.contains("AGX") || upper.contains("APPLE") {
        "apple".to_string()
    } else if upper.contains("AMD") || upper.contains("RADEON") {
        "amd".to_string()
    } else if upper.contains("GEFORCE") || upper.contains("NVIDIA") {
        "nvidia".to_string()
    } else if upper.contains("INTEL") {
        "intel".to_string()
    } else {
        "unknown".to_string()
    }
}

/// 读取 GPU 统计（IOKit `IOAccelerator/PerformanceStatistics`）。
///
/// # 返回值
/// GPU 列表；无法解析时返回空列表
fn gpus() -> Result<Vec<GpuInfo>, String> {
    // 纯 IOKit 原生：复用 perf.snapshot 已验证的 IOAccelerator 采集器（同一 IOKit 对象，原生遍历），
    // 不调用 `ioreg` 等外部命令。无原生接口的字段（power_w）保持 None。
    let mut out: Vec<GpuInfo> = Vec::new();
    for g in crate::perf_macos_iokit::gpus() {
        let name = g.name.clone().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        out.push(GpuInfo {
            vendor: g.vendor.clone().unwrap_or_else(|| gpu_vendor(&name)),
            name,
            memory_total: g.memory_total.and_then(|v| u64::try_from(v).ok()),
            memory_used: g.memory_used.and_then(|v| u64::try_from(v).ok()),
            usage: g.usage_percent.map(|v| v as f32),
            temperature_c: g.temperature_c.map(|v| v as f32),
            power_w: None,
            driver_version: g.driver_version.clone(),
        });
    }
    Ok(out)
}

/// `gpu.list`：GPU 列表。
///
/// # 返回值
/// [`GpuInfo`] 列表的 JSON 信封
fn op_gpu_list() -> String {
    match gpus() {
        Ok(v) if !v.is_empty() => ok_json(v),
        Ok(_) => {
            err_json("无法从 IOKit 读取 GPU 统计：ioreg 未返回 IOAccelerator 的性能统计字典")
        }
        Err(e) => err_json(e),
    }
}

/// `battery.list`：电池信息，纯 IOKit（`AppleSmartBattery`）原生采集，不调用 `pmset` 等外部命令。
///
/// 复用 perf.snapshot 已验证的 [`crate::perf_macos_iokit::batteries`] 采集器，映射到本模块的
/// [`BatteryInfo`]（name/percentage/state/time_to_*）。桌面 Mac（mini / iMac / Pro）无电池设备，
/// 返回空列表（正确结果，不是失败）。
///
/// # 返回值
/// 电池列表；无电池设备时返回空列表
fn op_battery_list() -> String {
    let mut out: Vec<BatteryInfo> = crate::perf_macos_iokit::batteries()
        .into_iter()
        .map(|b| BatteryInfo {
            name: b.name,
            percentage: b.percentage.map(|v| v as f32),
            state: b.state,
            time_to_empty_sec: b.time_to_empty_sec.and_then(|v| u64::try_from(v).ok()),
            time_to_full_sec: b.time_to_full_sec.and_then(|v| u64::try_from(v).ok()),
        })
        .collect();
    // 按名称排序，与 Linux / Windows 侧的 `battery.list` 顺序契约对齐。
    out.sort_by(|a, b| a.name.cmp(&b.name));
    ok_json(out)
}

/// `sensor.list`：硬件传感器。
///
/// # 返回值
/// 一律为失败信封（macOS 需访问 SMC）
fn op_sensor_list() -> String {
    unsupported_reason(
        "sensor.list",
        "硬件传感器需通过 AppleSMC（IOKit 私有接口，结构未公开）读取，无公开 API 且通常需 root；\
         不编造温度/风扇数据",
    )
}

/// 读 `sysctl` 的 u64 值（`sysctlbyname`）。
///
/// # 参数
/// * `key` - sysctl 名（如 `hw.memsize`）
///
/// # 返回值
/// 数值；键不存在或返回长度不是 8 字节时返回 `None`
fn sysctl_u64_value(key: &str) -> Option<u64> {
    let c = std::ffi::CString::new(key).ok()?;
    let mut val: u64 = 0;
    let mut len = std::mem::size_of::<u64>() as libc::size_t;
    let rc = unsafe {
        libc::sysctlbyname(
            c.as_ptr(),
            &mut val as *mut u64 as *mut libc::c_void,
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc == 0 && len as usize == std::mem::size_of::<u64>() {
        Some(val)
    } else {
        None
    }
}

/// `memory.modules`：物理内存条（纯原生，不启 `system_profiler` 子进程）。
///
/// 数据源优先级：
/// 1. **SMBIOS Type 17**：Intel Mac（含虚拟机）上 IORegistry 的 `AppleSMBIOS` 节点把固件
///    SMBIOS 表原样导出为 `SMBIOS` data 属性，用户态可读（见 `perf_macos_iokit::smbios_table`），
///    交给 `crate::smbios::memory_modules_from_table` 解析，得到逐槽位的
///    容量 / 类型 / 频率 / 厂商 / 序列号——与 `system_profiler SPMemoryDataType` 同源、零子进程。
/// 2. 无该节点（Apple Silicon 统一内存，或极少数不发布 SMBIOS 的机型）时降级：
///    * `aarch64`（Apple Silicon，统一内存、无独立内存条）→ 返回空列表（属正常结果）；
///    * `x86_64` 且确实拿不到 SMBIOS 表 → 返回单条聚合项（`slot = "Memory"`、
///      `capacity = sysctl hw.memsize`，其余字段 `None`），不猜型号/频率/序列号。
///
/// # 返回值
/// [`MemoryModule`] 列表的 JSON 信封；连 `hw.memsize` 都读不到时返回错误信封
fn op_memory_modules() -> String {
    if let Some(raw) = crate::perf_macos_iokit::smbios_table() {
        let mods = crate::smbios::memory_modules_from_table(&raw);
        if !mods.is_empty() {
            return ok_json(mods);
        }
    }
    let Some(total) = sysctl_u64_value("hw.memsize").filter(|v| *v > 0) else {
        return err_json("既无 SMBIOS Type 17 记录（AppleSMBIOS 节点缺失或表内无内存设备），读取 sysctl hw.memsize 也失败");
    };
    if cfg!(target_arch = "aarch64") {
        return ok_json(Vec::<MemoryModule>::new());
    }
    ok_json(vec![MemoryModule {
        slot: "Memory".to_string(),
        capacity: total,
        memory_type: None,
        speed_mhz: None,
        manufacturer: None,
        serial: None,
    }])
}

/* ---------- CoreFoundation plist 解析（launchd 作业定义） ---------- */

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataCreate(
        allocator: *const std::ffi::c_void,
        bytes: *const u8,
        length: isize,
    ) -> *const std::ffi::c_void;
    fn CFPropertyListCreateWithData(
        allocator: *const std::ffi::c_void,
        plist_data: *const std::ffi::c_void,
        options: usize,
        format: *mut usize,
        error: *mut *mut std::ffi::c_void,
    ) -> *const std::ffi::c_void;
    fn CFGetTypeID(cf: *const std::ffi::c_void) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(the_array: *const std::ffi::c_void) -> isize;
    fn CFArrayGetValueAtIndex(the_array: *const std::ffi::c_void, idx: isize) -> *const std::ffi::c_void;
    fn CFRelease(cf: *const std::ffi::c_void);
}

/// 读取并解析 plist 文件（XML 与二进制 plist 均由 CoreFoundation 解析）。
///
/// # 参数
/// * `path` - plist 文件路径
///
/// # 返回值
/// CF 属性表根对象（retained，调用方负责 `CFRelease`）；读文件失败或格式不认识返回 `None`
fn plist_read_file(path: &std::path::Path) -> Option<*const std::ffi::c_void> {
    let bytes = std::fs::read(path).ok()?;
    unsafe {
        let data = CFDataCreate(ptr::null(), bytes.as_ptr(), bytes.len() as isize);
        if data.is_null() {
            return None;
        }
        // options = kCFPropertyListImmutable(0)；format / error 不需要
        let plist = CFPropertyListCreateWithData(
            ptr::null(),
            data,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
        );
        CFRelease(data);
        if plist.is_null() {
            None
        } else {
            Some(plist)
        }
    }
}

/// launchd 作业定义 plist 所在目录（高优先级在前，重复 `Label` 先到先得）。
fn launchd_plist_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(home).join("Library/LaunchAgents"));
    }
    for d in [
        "/Library/LaunchAgents",
        "/Library/LaunchDaemons",
        // macOS 13+ 系统内容卷把部分 Apple 自带作业放在 /Library/Apple 下（实测各有数条 plist）
        "/Library/Apple/System/Library/LaunchAgents",
        "/Library/Apple/System/Library/LaunchDaemons",
        "/System/Library/LaunchAgents",
        "/System/Library/LaunchDaemons",
    ] {
        dirs.push(std::path::PathBuf::from(d));
    }
    dirs
}

/// 枚举全部进程的「可执行路径 → pid」（`libproc`：`proc_listpids` + `proc_pidpath`）。
///
/// 同一路径出现多个进程时取枚举到的第一个；取不到路径的进程跳过。
fn process_path_map() -> std::collections::HashMap<String, i32> {
    const PROC_ALL_PIDS: u32 = 1;
    let mut map = std::collections::HashMap::new();
    let pidsz = std::mem::size_of::<i32>();
    let need = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, ptr::null_mut(), 0) };
    if need <= 0 {
        return map;
    }
    // 两次调用之间可能有新进程出现，留 64 个余量
    let cap = (need as usize) / pidsz + 64;
    let mut buf: Vec<i32> = vec![0; cap];
    let got = unsafe {
        libc::proc_listpids(
            PROC_ALL_PIDS,
            0,
            buf.as_mut_ptr() as *mut libc::c_void,
            (buf.len() * pidsz) as libc::c_int,
        )
    };
    if got <= 0 {
        return map;
    }
    let n = ((got as usize) / pidsz).min(buf.len());
    for &pid in &buf[..n] {
        if pid <= 0 {
            continue;
        }
        if let Some(path) = pid_path(pid) {
            map.entry(path).or_insert(pid);
        }
    }
    map
}

/// 由解释器启动的作业（Program 指向 shell 等）：其可执行路径会与任意 shell 进程撞路径，
/// 不做 pid 匹配，避免把无关的 shell 进程当成本作业的运行实例。
const LAUNCHD_INTERPRETERS: &[&str] = &[
    "/bin/sh",
    "/bin/bash",
    "/bin/zsh",
    "/bin/csh",
    "/bin/tcsh",
    "/bin/ksh",
    "/usr/bin/python3",
    "/usr/bin/perl",
    "/usr/bin/ruby",
    "/usr/bin/osascript",
];

/// 把一份 launchd 作业 plist 字典转成一条 [`ServiceInfo`]。
///
/// # 参数
/// * `dict` - plist 根对象（应为字典；非字典时各取值函数返回 `None` 而跳过）
/// * `procs` - 进程路径 → pid 表（用于判定运行态）
///
/// # 返回值
/// 服务项；plist 没有 `Label` 时返回 `None`
fn service_info_from_plist(
    dict: *const std::ffi::c_void,
    procs: &std::collections::HashMap<String, i32>,
) -> Option<ServiceInfo> {
    use crate::perf_macos_iokit::{cf_bool, cf_str, dict_bool, dict_get, dict_str};

    let label = dict_str(dict, "Label")?;
    // 可执行路径：Program 优先，其次 ProgramArguments[0]（只认绝对路径）
    let program = dict_str(dict, "Program")
        .or_else(|| {
            let arr = dict_get(dict, "ProgramArguments");
            if arr.is_null() || unsafe { CFGetTypeID(arr) != CFArrayGetTypeID() } {
                return None;
            }
            if unsafe { CFArrayGetCount(arr) } <= 0 {
                return None;
            }
            cf_str(unsafe { CFArrayGetValueAtIndex(arr, 0) })
        })
        .map(|p| p.trim().to_string())
        .filter(|p| p.starts_with('/'));

    let disabled = dict_bool(dict, "Disabled").unwrap_or(false);
    let run_at_load = dict_bool(dict, "RunAtLoad").unwrap_or(false);
    // KeepAlive 既可以是 bool，也可以是字典（条件保活）；字典存在即视为常驻
    let keep_raw = dict_get(dict, "KeepAlive");
    let keep_alive = !keep_raw.is_null() && cf_bool(keep_raw).unwrap_or(true);

    let start_type = if disabled {
        "disabled"
    } else if run_at_load || keep_alive {
        "auto"
    } else {
        "manual"
    };

    let pid = program
        .as_deref()
        .filter(|p| !LAUNCHD_INTERPRETERS.contains(p))
        .and_then(|p| procs.get(p).copied());

    Some(ServiceInfo {
        name: label.clone(),
        display_name: label,
        state: if pid.is_some() { "running" } else { "stopped" }.to_string(),
        start_type: start_type.to_string(),
        account: dict_str(dict, "UserName"),
        binary_path: program,
        is_driver: Some(false),
        pid,
    })
}

/// `service.list`：launchd 服务列表（原生枚举，不启 `launchctl` 子进程）。
///
/// launchd 没有公开的枚举 API（`launchctl list` 走私有 XPC 协议）。这里扫描 launchd 的
/// 作业定义 plist 目录（`~/Library/LaunchAgents`、`/Library/LaunchAgents`、`/Library/LaunchDaemons`、
/// `/System/Library/LaunchAgents`、`/System/Library/LaunchDaemons`），用 CoreFoundation
/// `CFPropertyListCreateWithData` 解析（XML/二进制 plist 通吃）取
/// `Label` / `Program` / `ProgramArguments[0]` / `UserName` / `Disabled` / `RunAtLoad` / `KeepAlive`；
/// 运行态用 libproc（`proc_listpids` + `proc_pidpath`）把进程可执行路径与作业可执行路径
/// 精确匹配得到 pid。
///
/// 局限（不猜测）：`start_type` 仅按 `Disabled`→`disabled`、`RunAtLoad|KeepAlive`→`auto`、
/// 其余→`manual` 归类；解释器（`/bin/sh` 等）启动的作业不做进程匹配；无 plist 的匿名作业
/// （launchd 内部 job）不在列表内。
///
/// # 返回值
/// [`ServiceInfo`] 列表的 JSON 信封
fn op_service_list() -> String {
    let procs = process_path_map();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<ServiceInfo> = Vec::new();
    for dir in launchd_plist_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<std::path::PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|x| x == "plist").unwrap_or(false))
            .collect();
        files.sort();
        for f in files {
            let Some(obj) = plist_read_file(&f) else { continue };
            if let Some(si) = service_info_from_plist(obj, &procs) {
                if seen.insert(si.name.clone()) {
                    out.push(si);
                }
            }
            unsafe { CFRelease(obj) };
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    ok_json(out)
}

/// `kernel.modules`：内核扩展列表。
///
/// 走 IOKit `KextManagerCopyLoadedKextInfo`（公开 API，见 `<IOKit/kext/KextManager.h>`），
/// 取代 `kmutil showloaded` / `kextstat` 子进程；返回字典以 bundle id 为键，
/// 每项信息字典给出 `OSBundlePath` / `OSBundleLoadAddress` / `OSBundleLoadSize`。
///
/// # 返回值
/// [`KernelModuleInfo`] 列表的 JSON 信封
fn op_kernel_modules() -> String {
    match crate::perf_macos_iokit::loaded_kexts() {
        Ok(list) => ok_json(
            list.into_iter()
                .map(|k| KernelModuleInfo {
                    name: k.identifier,
                    path: k.path,
                    base_address: k.base_address.map(|v| format!("0x{:x}", v)),
                    size: k.size,
                })
                .collect::<Vec<_>>(),
        ),
        Err(e) => err_json(format!("无法列出内核扩展：{}", e)),
    }
}

/// `socket.list` 的 libproc flavor：`PROC_PIDFDSOCKETINFO`（XNU `bsd/sys/proc_info.h`）。
const PROC_PIDFDSOCKETINFO: i32 = 3;

/// `SOCKINFO_IN`：非 TCP 的 IPv4/IPv6 套接字（UDP 等）。
const SOCKINFO_IN: i32 = 1;

/// `SOCKINFO_TCP`：TCP 套接字。
const SOCKINFO_TCP: i32 = 2;

/// `INI_IPV6`（同 `INP_IPV6`）：`insi_vflag` 的 IPv6 位。
const INI_IPV6: u8 = 0x2;

/// `struct proc_fileinfo`（24 字节）。
#[repr(C)]
struct ProcFileinfo {
    fi_openflags: u32,
    fi_status: u32,
    fi_offset: i64,
    fi_type: i32,
    fi_guardflags: u32,
}

/// `struct vinfo_stat`（136 字节）。
#[repr(C)]
struct VinfoStat {
    vst_dev: u32,
    vst_mode: u16,
    vst_nlink: u16,
    vst_ino: u64,
    vst_uid: u32,
    vst_gid: u32,
    vst_atime: i64,
    vst_atimensec: i64,
    vst_mtime: i64,
    vst_mtimensec: i64,
    vst_ctime: i64,
    vst_ctimensec: i64,
    vst_birthtime: i64,
    vst_birthtimensec: i64,
    vst_size: i64,
    vst_blocks: i64,
    vst_blksize: i32,
    vst_flags: u32,
    vst_gen: u32,
    vst_rdev: u32,
    vst_qspare: [i64; 2],
}

/// `struct sockbuf_info`（24 字节）。
#[repr(C)]
struct SockbufInfo {
    sbi_cc: u32,
    sbi_hiwat: u32,
    sbi_mbcnt: u32,
    sbi_mbmax: u32,
    sbi_lowat: u32,
    sbi_flags: i16,
    sbi_timeo: i16,
}

/// `struct in_sockinfo` 尾部的 IPv4 字段。
#[repr(C)]
struct InsiV4 {
    in4_tos: u8,
}

/// `struct in_sockinfo` 尾部的 IPv6 字段。
#[repr(C)]
struct InsiV6 {
    in6_hlim: u8,
    in6_cksum: i32,
    in6_ifindex: u16,
    in6_hops: i16,
}

/// `struct in_sockinfo`（80 字节）。
#[repr(C)]
struct RawInSockinfo {
    insi_fport: i32,
    insi_lport: i32,
    insi_gencnt: u64,
    insi_flags: u32,
    insi_flow: u32,
    insi_vflag: u8,
    insi_ip_ttl: u8,
    rfu_1: u32,
    insi_faddr: [u8; 16],
    insi_laddr: [u8; 16],
    insi_v4: InsiV4,
    insi_v6: InsiV6,
}

/// `struct tcp_sockinfo`（120 字节）。
#[repr(C)]
struct RawTcpSockinfo {
    tcpsi_ini: RawInSockinfo,
    tcpsi_state: i32,
    tcpsi_timer: [i32; 4],
    tcpsi_mss: i32,
    tcpsi_flags: u32,
    rfu_1: u32,
    tcpsi_tp: u64,
}

/// `struct socket_info`（768 字节；`soi_proto` 联合体按最大成员 528 字节占位）。
#[repr(C)]
struct RawSocketInfo {
    soi_stat: VinfoStat,
    soi_so: u64,
    soi_pcb: u64,
    soi_type: i32,
    soi_protocol: i32,
    soi_family: i32,
    soi_options: i16,
    soi_linger: i16,
    soi_state: i16,
    soi_qlen: i16,
    soi_incqlen: i16,
    soi_qlimit: i16,
    soi_timeo: i16,
    soi_error: u16,
    soi_oobmark: u32,
    soi_rcv: SockbufInfo,
    soi_snd: SockbufInfo,
    soi_kind: i32,
    rfu_1: u32,
    soi_proto: [u8; 528],
}

/// `struct socket_fdinfo`（792 字节）= `proc_fileinfo` + `socket_info`。
#[repr(C)]
struct RawSocketFdinfo {
    pfi: ProcFileinfo,
    psi: RawSocketInfo,
}

// 编译期校验布局与 XNU 头文件 sizeof 一致：字段/对齐写错会直接编译失败。
const _: () = {
    assert!(std::mem::size_of::<ProcFileinfo>() == 24);
    assert!(std::mem::size_of::<VinfoStat>() == 136);
    assert!(std::mem::size_of::<SockbufInfo>() == 24);
    assert!(std::mem::size_of::<RawInSockinfo>() == 80);
    assert!(std::mem::size_of::<RawTcpSockinfo>() == 120);
    assert!(std::mem::size_of::<RawSocketInfo>() == 768);
    assert!(std::mem::size_of::<RawSocketFdinfo>() == 792);
};

/// 把 `in_sockinfo` 的 16 字节地址字段转成文本。
///
/// IPv4 存在 `in4in6_addr` 的末 4 字节（前 12 字节为填充）；IPv6 用全部 16 字节。
fn sockaddr_text(addr: &[u8; 16], v6: bool) -> String {
    if v6 {
        std::net::Ipv6Addr::from(*addr).to_string()
    } else {
        format!("{}.{}.{}.{}", addr[12], addr[13], addr[14], addr[15])
    }
}

/// `TSI_S_*`（TCP 状态码）转状态名。
fn tcp_state_name(state: i32) -> &'static str {
    match state {
        0 => "CLOSED",
        1 => "LISTEN",
        2 => "SYN_SENT",
        3 => "SYN_RECEIVED",
        4 => "ESTABLISHED",
        5 => "CLOSE_WAIT",
        6 => "FIN_WAIT_1",
        7 => "CLOSING",
        8 => "LAST_ACK",
        9 => "FIN_WAIT_2",
        10 => "TIME_WAIT",
        11 => "RESERVED",
        _ => "UNKNOWN",
    }
}

/// 用 libproc 原生枚举 TCP/UDP 套接字（取代 `lsof -n -P -i`）。
///
/// 对每个进程 `PROC_PIDLISTFDS` 取 fd 表，挑出 `PROX_FDTYPE_SOCKET`，
/// 再 `PROC_PIDFDSOCKETINFO` 读 `struct socket_fdinfo`；仅保留 TCP/UDP
/// （与 lsof `-i` 的覆盖面对齐）。无权读 fd 表的进程跳过（同 lsof 行为）。
///
/// # 参数
/// * `pid` - 可选进程 ID，给定时只列该进程
///
/// # 返回值
/// 套接字列表
fn sockets(pid: Option<i32>) -> Result<Vec<SocketInfo>, String> {
    let pids: Vec<i32> = match pid {
        Some(p) => vec![p],
        None => common::sysinfo_processes().into_iter().map(|p| p.pid).collect(),
    };
    let mut out = Vec::new();
    for p in pids {
        let fds = match list_fds(p) {
            Ok(v) => v,
            Err(_) => continue,
        };
        for (fd, fdtype) in fds {
            if fdtype as i32 != libc::PROX_FDTYPE_SOCKET {
                continue;
            }
            let mut info: RawSocketFdinfo = unsafe { std::mem::zeroed() };
            let rc = unsafe {
                libc::proc_pidfdinfo(
                    p,
                    fd,
                    PROC_PIDFDSOCKETINFO,
                    &mut info as *mut RawSocketFdinfo as *mut libc::c_void,
                    std::mem::size_of::<RawSocketFdinfo>() as i32,
                )
            };
            if rc <= 0 {
                continue;
            }
            let psi = &info.psi;
            let (proto_base, state, insi): (&str, String, &RawInSockinfo) = match psi.soi_kind {
                SOCKINFO_TCP => {
                    let tcp = unsafe { &*(psi.soi_proto.as_ptr() as *const RawTcpSockinfo) };
                    (
                        "tcp",
                        tcp_state_name(tcp.tcpsi_state).to_string(),
                        &tcp.tcpsi_ini,
                    )
                }
                SOCKINFO_IN => {
                    // 非 TCP 的 IP 套接字（UDP 等）；lsof -i 只列 TCP/UDP，其余协议跳过
                    if psi.soi_protocol != 17 {
                        continue;
                    }
                    (
                        "udp",
                        "UNKNOWN".to_string(),
                        unsafe { &*(psi.soi_proto.as_ptr() as *const RawInSockinfo) },
                    )
                }
                _ => continue,
            };
            let v6 = (insi.insi_vflag & INI_IPV6) != 0;
            let protocol = if v6 {
                format!("{}6", proto_base)
            } else {
                proto_base.to_string()
            };
            let lport = u16::from_be(insi.insi_lport as u16);
            let fport = u16::from_be(insi.insi_fport as u16);
            let local = format!("{}:{}", sockaddr_text(&insi.insi_laddr, v6), lport);
            let remote = if fport == 0 || insi.insi_faddr == [0u8; 16] {
                None
            } else {
                Some(format!("{}:{}", sockaddr_text(&insi.insi_faddr, v6), fport))
            };
            out.push(SocketInfo {
                protocol,
                local,
                remote,
                state,
                pid: Some(p),
                inode: Some(psi.soi_stat.vst_ino),
            });
        }
    }
    Ok(out)
}

/// `socket.list`：套接字/网络连接。
///
/// # 参数
/// * `args` - 可选 `pid`
///
/// # 返回值
/// [`SocketInfo`] 列表的 JSON 信封
fn op_socket_list(args: &Value) -> String {
    let pid = arg_i64(args, &["pid"]).and_then(|v| i32::try_from(v).ok());
    match sockets(pid) {
        Ok(v) => ok_json(v),
        Err(e) => err_json(e),
    }
}

// ============================================================================
// 5. 动作
// ============================================================================

/// 向进程发送信号。
///
/// # 参数
/// * `pid` - 目标进程
/// * `sig` - 信号编号
///
/// # 返回值
/// 成功返回 `Ok(())`，失败返回错误描述
fn send_signal(pid: i32, sig: i32) -> Result<(), String> {
    let rc = unsafe { libc::kill(pid, sig) };
    if rc == 0 {
        Ok(())
    } else {
        Err(signal_err(pid))
    }
}

/// 信号发送失败的可读原因。
///
/// # 参数
/// * `pid` - 目标进程
///
/// # 返回值
/// 失败描述
fn signal_err(pid: i32) -> String {
    match Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => {
            format!("无权限向进程 {} 发送信号（需与目标同 uid 或 root）", pid)
        }
        Some(libc::ESRCH) => format!("进程 {} 不存在", pid),
        _ => format!("向进程 {} 发送信号失败: {}", pid, last_errno()),
    }
}

/// 设置进程 nice 值（优先级）。
///
/// # 参数
/// * `pid` - 目标进程
/// * `nice` - nice 值，越小优先级越高
///
/// # 返回值
/// 成功返回 `Ok(())`，失败返回错误描述
fn set_nice(pid: i32, nice: i32) -> Result<(), String> {
    let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) };
    if rc == 0 {
        return Ok(());
    }
    Err(match Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => format!(
            "无权限设置进程 {} 的优先级（提高优先级需 root，降低优先级才允许同 uid）",
            pid
        ),
        Some(libc::ESRCH) => format!("进程 {} 不存在", pid),
        _ => format!("设置进程 {} 的优先级失败: {}", pid, last_errno()),
    })
}

/// 把动作名归一化成 [`ActionKind`]。
///
/// 同时接受驼峰枚举名与下划线小写名，便于 Java 侧自由传参。
///
/// # 参数
/// * `raw` - 原始动作名
///
/// # 返回值
/// 匹配到的动作类型；无法识别返回 `None`
fn parse_action_kind(raw: &str) -> Option<ActionKind> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "terminate" | "terminateprocess" | "terminate_process" | "kill" | "killprocess" => {
            Some(ActionKind::TerminateProcess)
        }
        "suspend" | "suspendprocess" | "suspend_process" => Some(ActionKind::SuspendProcess),
        "resume" | "resumeprocess" | "resume_process" => Some(ActionKind::ResumeProcess),
        "setpriority" | "set_priority" | "priority" | "setnice" => Some(ActionKind::SetPriority),
        "suspendthread" | "suspend_thread" => Some(ActionKind::SuspendThread),
        "resumethread" | "resume_thread" => Some(ActionKind::ResumeThread),
        "setaffinity" | "set_affinity" => Some(ActionKind::SetAffinity),
        "closehandle" | "close_handle" => Some(ActionKind::CloseHandle),
        _ => None,
    }
}

/// `action.exec`：终止/挂起/恢复/设置优先级。
///
/// 注入类与线程级动作不在本模块能力范围内，一律显式不支持。
///
/// # 参数
/// * `args` - 含 `kind` / `target`（进程 ID）/ 可选 `arg`（set_priority 的 nice 值）
///
/// # 返回值
/// [`ActionResult`] 的 JSON 信封；动作不支持时是 `ok=false` 信封
fn op_action_exec(args: &Value) -> String {
    let raw_kind = match arg_str(args, &["kind", "action"]) {
        Some(v) => v,
        None => {
            return err_json("action.exec 缺少参数 kind");
        }
    };
    let target = match arg_str(args, &["target", "pid"]) {
        Some(v) => v,
        None => match arg_i64(args, &["target", "pid"]) {
            Some(v) => v.to_string(),
            None => {
                return err_json("action.exec 缺少参数 target（进程 ID）");
            }
        },
    };
    let pid = match target.trim().parse::<i32>() {
        Ok(v) => v,
        Err(_) => {
            return err_json(format!("action.exec 的 target 不是合法进程 ID: {}", target));
        }
    };
    let kind = match parse_action_kind(&raw_kind) {
        Some(k) => k,
        None => {
            return err_json(format!("无法识别的动作类型: {}", raw_kind));
        }
    };

    let result: Result<(), String> = match kind {
        ActionKind::TerminateProcess => send_signal(pid, libc::SIGKILL),
        ActionKind::SuspendProcess => send_signal(pid, libc::SIGSTOP),
        ActionKind::ResumeProcess => send_signal(pid, libc::SIGCONT),
        ActionKind::SetPriority => {
            let nice = arg_i64(args, &["arg", "nice", "priority"]).unwrap_or(0) as i32;
            set_nice(pid, nice)
        }
        ActionKind::SuspendThread | ActionKind::ResumeThread => {
            return unsupported_reason(
                "action.exec(线程挂起/恢复)",
                "macOS 无按线程挂起/恢复的用户态接口，需 task_for_pid + thread_suspend，\
                 受 SIP 与代码签名限制",
            );
        }
        ActionKind::SetAffinity => {
            return unsupported_reason(
                "action.exec(设置 CPU 亲和性)",
                "macOS 不提供进程级 CPU 亲和性设置（无 sched_setaffinity 等价接口）",
            );
        }
        ActionKind::CloseHandle => {
            return unsupported_reason(
                "action.exec(关闭句柄)",
                "跨进程关闭 fd 需注入或 ptrace 级能力，本模块不做注入类动作",
            );
        }
        ActionKind::EmptyWorkingSet | ActionKind::EmptySystemWorkingSets => {
            return unsupported_reason(
                "action.exec(释放工作集)",
                "工作集（Working Set）是 Windows 概念，macOS 无对应接口",
            );
        }
    };

    let action = ActionResult {
        kind,
        target,
        ok: result.is_ok(),
        error: result.err(),
    };
    ok_json(action)
}

// ============================================================================
// 6. 事件
// ============================================================================

/// `events.*`：事件驱动。
///
/// macOS 上没有授权就不可能拿到真实的事件流；这里明确不支持，
/// **不用轮询伪装成事件**。
///
/// # 参数
/// * `op` - 具体的 events 操作名
///
/// # 返回值
/// 一律为失败信封
fn op_events(op: &str) -> String {
    unsupported_reason(
        op,
        "事件驱动需 EndpointSecurity 框架及其 Apple 授权 entitlement\
         （com.apple.developer.endpoint-security.client），本模块未持有该签名授权；\
         不以轮询伪装成事件",
    )
}

// ============================================================================
// 7. 平台入口
// ============================================================================

// libSystem 里的 mach 接口。`mach_vm_region` 用于枚举本进程内存区域，
// `mach_port_deallocate` 回收 `mach_vm_region` 返回的对象端口。
//
// 这两个符号 `libc` 未导出（`libc` 只导出 `mach_vm_map` 等被标记 deprecated 的
// 子集），因此在这里自行声明；`cargo check` 不链接，真实链接由 libSystem 提供。
#[link(name = "System")]
extern "C" {
    /// 枚举目标任务的虚拟内存区域。
    ///
    /// # 参数
    /// * `target_task` - 目标任务端口
    /// * `address` - 入参为起始地址，出参为下一区域起始地址
    /// * `size` - 出参：区域大小
    /// * `flavor` - 信息结构类型，取 `VM_REGION_BASIC_INFO_64`
    /// * `info` - 出参：`natural_t` 数组
    /// * `info_cnt` - 入参为数组容量，出参为实际写入个数
    /// * `object_name` - 出参：区域对象端口，需由调用方释放
    ///
    /// # 返回值
    /// `kern_return_t`
    fn mach_vm_region(
        target_task: u32,
        address: *mut u64,
        size: *mut u64,
        flavor: i32,
        info: *mut i32,
        info_cnt: *mut u32,
        object_name: *mut u32,
    ) -> i32;

    /// 释放 mach 端口名。
    ///
    /// # 参数
    /// * `task` - 目标端口所在的任务
    /// * `name` - 端口名
    ///
    /// # 返回值
    /// `kern_return_t`
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
}

/// 平台入口：按 op 分发。
///
/// # 参数
/// * `op` - 操作名
/// * `args` - JSON 参数，无参时为空串
///
/// # 返回值
/// 序列化后的 `Envelope`
pub fn call(op: &str, args: &str) -> String {
    let value = parse_args(args);
    match op {
        // ---------- 进程 ----------
        "process.list" => op_process_list(),
        "process.tree" => ok_json(common::process_tree()),
        "process.detail" => op_process_detail(&value),
        "process.handles" => op_process_handles(&value),
        "process.credential" => op_process_credential(&value),
        "process.modules" => op_process_modules(&value),
        "process.threads" => op_process_threads(&value),
        "process.env" => op_process_env(&value),
        "process.mappings" => op_process_mappings(&value),
        "process.stack" => op_process_stack(&value),

        // ---------- 系统 ----------
        "disk.io" => op_disk_io(),
        "gpu.list" => op_gpu_list(),
        "battery.list" => op_battery_list(),
        "sensor.list" => op_sensor_list(),
        "memory.modules" => op_memory_modules(),
        "kernel.modules" => op_kernel_modules(),
        "service.list" => op_service_list(),
        "socket.list" => op_socket_list(&value),

        // ---------- 动作与事件 ----------
        "action.exec" => op_action_exec(&value),
        "events.start" | "events.poll" | "events.stop" => op_events(op),

        other => err_json(unsupported(other, PLATFORM)),
    }
}
