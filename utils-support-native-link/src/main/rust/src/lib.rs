//! Link-layer generic frame socket with JNI bindings.
//!
//! * Linux: `AF_PACKET` + `SOCK_RAW` bound to one interface. Exposes a socket-like
//!   handle (`open` / `send` / `receive` / `setPromiscuous` / `close`) for complete
//!   Ethernet II (with optional 802.1Q/802.1ad VLAN tags) frames.
//! * Windows: raw L2 frame I/O uses the Npcap `wpcap.dll` API when it is
//!   installed; the **neighbor table** path is implemented via the built-in
//!   `GetIpNetTable` API — see `neighbor.rs`.
//! * macOS: raw L2 frame I/O uses `/dev/bpf*` when the process has permission;
//!   the neighbor-table path is implemented with `sysctl(NET_RT_FLAGS)`.
//!   The Java object model (`LinkFrame`, `LinkAddress`, ...) works everywhere.
//!
//! Handle encoding (jlong): high 32 bits = interface index, low 32 bits = socket fd.
//! No heap state is kept across the JNI boundary, so a concurrent `close` can only
//! produce EBADF on another thread, never a use-after-free.

mod neighbor;

#[cfg(windows)]
mod windows;
#[cfg(target_os = "macos")]
mod macos;

use jni::objects::{JByteArray, JByteBuffer, JClass, JIntArray, JObjectArray, JString};
#[allow(unused_imports)]
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

unsafe fn send_direct(handle: jlong, data: *const u8, length: usize) -> Result<usize, String> {
    #[cfg(target_os = "linux")]
    { return linux::send_direct(handle, data, length); }
    #[cfg(windows)]
    { return windows::send_direct(handle, data, length); }
    #[cfg(target_os = "macos")]
    { return macos::send_direct(handle, data, length); }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { let _ = (handle, data, length); Err("当前平台不支持链路层原始 socket".to_string()) }
}

unsafe fn receive_direct(handle: jlong, data: *mut u8, capacity: usize, timeout_ms: jint)
        -> Result<usize, String> {
    #[cfg(target_os = "linux")]
    { return linux::receive_direct(handle, data, capacity, timeout_ms); }
    #[cfg(windows)]
    { return windows::receive_direct(handle, data, capacity, timeout_ms); }
    #[cfg(target_os = "macos")]
    { return macos::receive_direct(handle, data, capacity, timeout_ms); }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { let _ = (handle, data, capacity, timeout_ms); Err("当前平台不支持链路层原始 socket".to_string()) }
}

unsafe fn send_batch_direct(handle: jlong, frames: &[(*const u8, usize)]) -> Result<usize, String> {
    #[cfg(target_os = "linux")]
    { return linux::send_batch_direct(handle, frames); }
    #[cfg(windows)]
    { return windows::send_batch_direct(handle, frames); }
    #[cfg(target_os = "macos")]
    { return macos::send_batch_direct(handle, frames); }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { let _ = (handle, frames); Err("当前平台不支持链路层原始 socket".to_string()) }
}

unsafe fn receive_batch_direct(handle: jlong, data: *mut u8, capacity: usize,
                               max_frames: usize, timeout_ms: jint,
                               lengths: &mut [i32]) -> Result<usize, String> {
    #[cfg(target_os = "linux")]
    { return linux::receive_batch_direct(handle, data, capacity, max_frames, timeout_ms, lengths); }
    #[cfg(windows)]
    { return windows::receive_batch_direct(handle, data, capacity, max_frames, timeout_ms, lengths); }
    #[cfg(target_os = "macos")]
    { return macos::receive_batch_direct(handle, data, capacity, max_frames, timeout_ms, lengths); }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { let _ = (handle, data, capacity, max_frames, timeout_ms, lengths); Err("当前平台不支持链路层原始 socket".to_string()) }
}

unsafe fn set_promiscuous_handle(handle: jlong, enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    { return linux::set_promiscuous(handle, enabled); }
    #[cfg(windows)]
    { return windows::set_promiscuous(handle, enabled); }
    #[cfg(target_os = "macos")]
    { return macos::set_promiscuous(handle, enabled); }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { let _ = (handle, enabled); Err("当前平台不支持链路层原始 socket".to_string()) }
}

unsafe fn close_handle(handle: jlong) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    { return linux::close(handle); }
    #[cfg(windows)]
    { return windows::close(handle); }
    #[cfg(target_os = "macos")]
    { return macos::close(handle); }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { let _ = handle; Err("当前平台不支持链路层原始 socket".to_string()) }
}

/// Library version returned to Java diagnostics.
const VERSION: &str = "0.1.0";

// ==================== JNI entry points ====================

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_isSupported<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jboolean {
    #[cfg(target_os = "linux")]
    { return JNI_TRUE; }
    #[cfg(windows)]
    { return if windows::supported() { JNI_TRUE } else { JNI_FALSE }; }
    #[cfg(target_os = "macos")]
    { return if macos::supported() { JNI_TRUE } else { JNI_FALSE }; }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { JNI_FALSE }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_getVersion<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    to_jstring(&mut env, VERSION)
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_openSocket<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    interface_name: JString<'local>,
    protocol: jint,
    promiscuous: jboolean,
) -> jlong {
    let name: String = match env.get_string(&interface_name) {
        Ok(value) => value.into(),
        Err(_) => {
            throw_io(&mut env, "读取网卡名称失败");
            return 0;
        }
    };
    #[cfg(target_os = "linux")]
    {
        match linux::open(&name, (protocol & 0xFFFF) as u16, promiscuous != 0) {
            Ok(handle) => handle,
            Err(message) => {
                throw_io(&mut env, &message);
                0
            }
        }
    }
    #[cfg(windows)]
    {
        match windows::open(&name, (protocol & 0xFFFF) as u16, promiscuous != 0) {
            Ok(handle) => handle,
            Err(message) => { throw_io(&mut env, &message); 0 }
        }
    }
    #[cfg(target_os = "macos")]
    {
        match macos::open(&name, (protocol & 0xFFFF) as u16, promiscuous != 0) {
            Ok(handle) => handle,
            Err(message) => { throw_io(&mut env, &message); 0 }
        }
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = (name, protocol, promiscuous);
        throw_io(&mut env, "当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
        0
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_sendFrame<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    frame: JByteArray<'local>,
) -> jint {
    if handle == 0 {
        throw_io(&mut env, "链路层 socket 句柄无效");
        return -1;
    }
    let bytes = match env.convert_byte_array(frame) {
        Ok(value) => value,
        Err(_) => {
            throw_io(&mut env, "读取待发送帧字节失败");
            return -1;
        }
    };
    #[cfg(target_os = "linux")]
    {
        match linux::send(handle, &bytes) {
            Ok(written) => written as jint,
            Err(message) => {
                throw_io(&mut env, &message);
                -1
            }
        }
    }
    #[cfg(windows)]
    {
        match windows::send(handle, &bytes) {
            Ok(written) => written as jint,
            Err(message) => { throw_io(&mut env, &message); -1 }
        }
    }
    #[cfg(target_os = "macos")]
    {
        match macos::send(handle, &bytes) {
            Ok(written) => written as jint,
            Err(message) => { throw_io(&mut env, &message); -1 }
        }
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = bytes;
        throw_io(&mut env, "当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
        -1
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_sendFrameDirect<'local>(
    mut env: JNIEnv<'local>, _class: JClass<'local>, handle: jlong, frame: JByteBuffer<'local>,
    offset: jint, length: jint,
) -> jint {
    if handle == 0 { throw_io(&mut env, "链路层 socket 句柄无效"); return -1; }
    if offset < 0 || length < 14 { throw_io(&mut env, "direct frame offset/length 无效"); return -1; }
    let ptr = match env.get_direct_buffer_address(&frame) { Ok(p) => p, Err(_) => { throw_io(&mut env, "要求 direct ByteBuffer"); return -1; } };
    let cap = match env.get_direct_buffer_capacity(&frame) { Ok(v) => v, Err(_) => { throw_io(&mut env, "读取 direct ByteBuffer 容量失败"); return -1; } };
    let end = offset as usize + length as usize;
    if end > cap { throw_io(&mut env, "direct frame 超出 ByteBuffer 容量"); return -1; }
    let result = unsafe { send_direct(handle, ptr.add(offset as usize), length as usize) };
    match result { Ok(value) => value as jint, Err(message) => { throw_io(&mut env, &message); -1 } }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_sendBatchDirect<'local>(
    mut env: JNIEnv<'local>, _class: JClass<'local>, handle: jlong, frames: JObjectArray<'local>,
    offsets: JIntArray<'local>, lengths: JIntArray<'local>,
) -> jint {
    if handle == 0 { throw_io(&mut env, "链路层 socket 句柄无效"); return -1; }
    let count = match env.get_array_length(&frames) {
        Ok(value) => value as usize,
        Err(_) => { throw_io(&mut env, "读取 frame 数组长度失败"); return -1; }
    };
    let offsets_len = env.get_array_length(&offsets).ok().map(|value| value as usize);
    let lengths_len = env.get_array_length(&lengths).ok().map(|value| value as usize);
    if offsets_len != Some(count) || lengths_len != Some(count) {
        throw_io(&mut env, "frame offsets/lengths 数组长度不一致");
        return -1;
    }
    let mut offset_values = vec![0; count];
    let mut length_values = vec![0; count];
    if env.get_int_array_region(&offsets, 0, &mut offset_values).is_err()
            || env.get_int_array_region(&lengths, 0, &mut length_values).is_err() {
        throw_io(&mut env, "读取 frame offsets/lengths 失败");
        return -1;
    }
    let mut pointers = Vec::with_capacity(count);
    for index in 0..count {
        let object = match env.get_object_array_element(&frames, index as i32) {
            Ok(value) => value,
            Err(_) => { throw_io(&mut env, "读取 direct frame 对象失败"); return -1; }
        };
        let buffer = JByteBuffer::from(object);
        let pointer = match env.get_direct_buffer_address(&buffer) {
            Ok(value) => value,
            Err(_) => { throw_io(&mut env, "batch frame 必须是 direct ByteBuffer"); return -1; }
        };
        let capacity = match env.get_direct_buffer_capacity(&buffer) {
            Ok(value) => value,
            Err(_) => { throw_io(&mut env, "读取 batch direct buffer 容量失败"); return -1; }
        };
        let offset = offset_values[index];
        let length = length_values[index];
        if offset < 0 || length < 14 || (offset as usize).saturating_add(length as usize) > capacity {
            throw_io(&mut env, "batch direct frame offset/length 无效");
            return -1;
        }
        pointers.push((unsafe { pointer.add(offset as usize) } as *const u8, length as usize));
    }
    match unsafe { send_batch_direct(handle, &pointers) } {
        Ok(sent) => sent as jint,
        Err(message) => { throw_io(&mut env, &message); -1 }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_receiveFrame<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    timeout_ms: jint,
) -> jbyteArray {
    if handle == 0 {
        throw_io(&mut env, "链路层 socket 句柄无效");
        return std::ptr::null_mut();
    }
    #[cfg(target_os = "linux")]
    {
        match linux::receive(handle, timeout_ms) {
            Ok(Some(bytes)) => match env.byte_array_from_slice(&bytes) {
                Ok(array) => array.into_raw(),
                Err(_) => {
                    throw_io(&mut env, "构造接收帧字节数组失败");
                    std::ptr::null_mut()
                }
            },
            Ok(None) => std::ptr::null_mut(),
            Err(message) => {
                throw_io(&mut env, &message);
                std::ptr::null_mut()
            }
        }
    }
    #[cfg(windows)]
    {
        match windows::receive(handle, timeout_ms) {
            Ok(Some(bytes)) => match env.byte_array_from_slice(&bytes) { Ok(array) => array.into_raw(), Err(_) => { throw_io(&mut env, "构造接收帧字节数组失败"); std::ptr::null_mut() } },
            Ok(None) => std::ptr::null_mut(), Err(message) => { throw_io(&mut env, &message); std::ptr::null_mut() }
        }
    }
    #[cfg(target_os = "macos")]
    {
        match macos::receive(handle, timeout_ms) {
            Ok(Some(bytes)) => match env.byte_array_from_slice(&bytes) { Ok(array) => array.into_raw(), Err(_) => { throw_io(&mut env, "构造接收帧字节数组失败"); std::ptr::null_mut() } },
            Ok(None) => std::ptr::null_mut(), Err(message) => { throw_io(&mut env, &message); std::ptr::null_mut() }
        }
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = timeout_ms;
        throw_io(&mut env, "当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
        std::ptr::null_mut()
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_receiveFrameDirect<'local>(
    mut env: JNIEnv<'local>, _class: JClass<'local>, handle: jlong, frame: JByteBuffer<'local>,
    offset: jint, capacity: jint, timeout_ms: jint,
) -> jint {
    if handle == 0 { throw_io(&mut env, "链路层 socket 句柄无效"); return -1; }
    if offset < 0 || capacity < 14 { throw_io(&mut env, "direct receive offset/capacity 无效"); return -1; }
    let ptr = match env.get_direct_buffer_address(&frame) { Ok(p) => p, Err(_) => { throw_io(&mut env, "要求 direct ByteBuffer"); return -1; } };
    let cap = match env.get_direct_buffer_capacity(&frame) { Ok(v) => v, Err(_) => { throw_io(&mut env, "读取 direct ByteBuffer 容量失败"); return -1; } };
    let length = capacity as usize;
    if offset as usize + length > cap { throw_io(&mut env, "direct receive 超出 ByteBuffer 容量"); return -1; }
    let result = unsafe { receive_direct(handle, ptr.add(offset as usize), length, timeout_ms) };
    match result { Ok(value) => value as jint, Err(message) => { throw_io(&mut env, &message); -1 } }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_receiveBatchDirect<'local>(
    mut env: JNIEnv<'local>, _class: JClass<'local>, handle: jlong, frame: JByteBuffer<'local>,
    offset: jint, capacity: jint, max_frames: jint, timeout_ms: jint, lengths: JIntArray<'local>,
) -> jint {
    if handle == 0 { throw_io(&mut env, "链路层 socket 句柄无效"); return -1; }
    if offset < 0 || capacity < 14 || max_frames < 0 {
        throw_io(&mut env, "direct receive batch 参数无效");
        return -1;
    }
    let array_len = match env.get_array_length(&lengths) {
        Ok(value) => value as usize,
        Err(_) => { throw_io(&mut env, "读取 receive batch lengths 长度失败"); return -1; }
    };
    let requested = (max_frames as usize).min(array_len);
    if requested == 0 { return 0; }
    let ptr = match env.get_direct_buffer_address(&frame) {
        Ok(value) => value,
        Err(_) => { throw_io(&mut env, "要求 direct ByteBuffer"); return -1; }
    };
    let direct_capacity = match env.get_direct_buffer_capacity(&frame) {
        Ok(value) => value,
        Err(_) => { throw_io(&mut env, "读取 direct ByteBuffer 容量失败"); return -1; }
    };
    if offset as usize + capacity as usize > direct_capacity {
        throw_io(&mut env, "direct receive batch 超出 ByteBuffer 容量");
        return -1;
    }
    let mut values = vec![0i32; requested];
    let count = match unsafe { receive_batch_direct(handle, ptr.add(offset as usize), capacity as usize,
                                                    requested, timeout_ms, &mut values) } {
        Ok(value) => value,
        Err(message) => { throw_io(&mut env, &message); return -1; }
    };
    if env.set_int_array_region(&lengths, 0, &values[..count]).is_err() {
        throw_io(&mut env, "写回 receive batch lengths 失败");
        return -1;
    }
    count as jint
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_setPromiscuous<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    enabled: jboolean,
) {
    if handle == 0 {
        throw_io(&mut env, "链路层 socket 句柄无效");
        return;
    }
    if let Err(message) = unsafe { set_promiscuous_handle(handle, enabled != 0) } {
        throw_io(&mut env, &message);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_closeSocket<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    if let Err(message) = unsafe { close_handle(handle) } {
        throw_io(&mut env, &message);
    }
}

// ==================== Helpers ====================

fn to_jstring(env: &mut JNIEnv<'_>, value: &str) -> jstring {
    env.new_string(value)
        .map(|string| string.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn throw_io(env: &mut JNIEnv<'_>, message: &str) {
    let _ = env.throw_new("java/io/IOException", message);
}

// ==================== Linux AF_PACKET implementation ====================

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{c_char, c_int, c_void, CString};
    use std::collections::HashMap;
    use std::mem::size_of;
    use std::ptr;
    use std::sync::atomic::{fence, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    type SockLen = u32;
    type Nfds = u64;

    #[repr(C)]
    struct SockAddrLl {
        sll_family: u16,
        sll_protocol: u16,
        sll_ifindex: i32,
        sll_hatype: u16,
        sll_pkttype: u8,
        sll_halen: u8,
        sll_addr: [u8; 8],
    }

    #[repr(C)]
    struct PacketMreq {
        mr_ifindex: i32,
        mr_type: u16,
        mr_alen: u16,
        mr_address: [u8; 8],
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    #[repr(C)]
    struct IoVec {
        iov_base: *mut c_void,
        iov_len: usize,
    }

    #[repr(C)]
    struct MsgHdr {
        msg_name: *mut c_void,
        msg_namelen: u32,
        msg_iov: *mut IoVec,
        msg_iovlen: usize,
        msg_control: *mut c_void,
        msg_controllen: usize,
        msg_flags: c_int,
    }

    #[repr(C)]
    struct MMsgHdr {
        msg_hdr: MsgHdr,
        msg_len: u32,
    }

    struct RxRing {
        map: *mut u8,
        map_len: usize,
        block_size: usize,
        block_count: usize,
        block_index: usize,
        packet_count: usize,
        packet_index: usize,
        packet_offset: usize,
        protocol: u16,
    }

    unsafe impl Send for RxRing {}
    unsafe impl Sync for RxRing {}

    struct RxEntry {
        ifindex: i32,
        ring: Arc<Mutex<RxRing>>,
    }

    impl Drop for RxRing {
        fn drop(&mut self) {
            unsafe { libc_unmap(self.map, self.map_len); }
        }
    }

    static RX_RINGS: OnceLock<Mutex<HashMap<c_int, RxEntry>>> = OnceLock::new();

    fn rx_rings() -> &'static Mutex<HashMap<c_int, RxEntry>> {
        RX_RINGS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    extern "C" {
        fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
        fn bind(sockfd: c_int, addr: *const SockAddrLl, addrlen: SockLen) -> c_int;
        fn sendto(
            sockfd: c_int,
            buf: *const c_void,
            len: usize,
            flags: c_int,
            dest_addr: *const SockAddrLl,
            addrlen: SockLen,
        ) -> isize;
        fn recvmsg(sockfd: c_int, msg: *mut MsgHdr, flags: c_int) -> isize;
        fn sendmmsg(sockfd: c_int, msgvec: *mut MMsgHdr, vlen: u32, flags: c_int) -> c_int;
        #[link_name = "close"]
        fn sys_close(fd: c_int) -> c_int;
        fn poll(fds: *mut PollFd, nfds: Nfds, timeout: c_int) -> c_int;
        fn setsockopt(
            sockfd: c_int,
            level: c_int,
            optname: c_int,
            optval: *const c_void,
            optlen: SockLen,
        ) -> c_int;
        fn if_nametoindex(ifname: *const c_char) -> u32;
        fn __errno_location() -> *mut c_int;
    }

    const AF_PACKET: c_int = 17;
    const SOCK_RAW: c_int = 3;
    const SOCK_CLOEXEC: c_int = 0x80000;
    const SOL_PACKET: c_int = 263;
    const PACKET_ADD_MEMBERSHIP: c_int = 1;
    const PACKET_DROP_MEMBERSHIP: c_int = 2;
    const PACKET_AUXDATA: c_int = 8;
    const PACKET_VERSION: c_int = 10;
    const PACKET_RX_RING: c_int = 5;
    const TPACKET_V3: c_int = 2;
    const TP_STATUS_USER: u32 = 1;
    const TP_STATUS_VLAN_VALID: u32 = 0x10;
    const TP_STATUS_VLAN_TPID_VALID: u32 = 0x40;
    const PACKET_MR_PROMISC: u16 = 1;
    const PACKET_IGNORE_OUTGOING: c_int = 23;
    const POLLIN: i16 = 0x001;
    const POLLERR: i16 = 0x008;
    const POLLHUP: i16 = 0x010;
    const POLLNVAL: i16 = 0x020;
    const EINTR: i32 = 4;
    const EAGAIN: i32 = 11;
    const EWOULDBLOCK: i32 = 11;
    const MAX_FRAME_SIZE: usize = 65536;
    const RX_BLOCK_SIZE: usize = 1 << 20;
    const RX_BLOCK_COUNT: usize = 8;
    const RX_FRAME_SIZE: usize = 2048;

    fn errno() -> i32 {
        unsafe { *__errno_location() }
    }

    /// 打开并绑定一个 AF_PACKET 原始套接字，返回编码后的句柄。
    pub fn open(ifname: &str, protocol: u16, promiscuous: bool) -> Result<i64, String> {
        let c_name = CString::new(ifname)
            .map_err(|_| format!("网卡名称包含非法 NUL 字符: {}", ifname))?;
        let ifindex = unsafe { if_nametoindex(c_name.as_ptr()) };
        if ifindex == 0 {
            return Err(format!(
                "网卡不存在或无法获取接口索引: {} (errno={})",
                ifname,
                errno()
            ));
        }
        let protocol_be = protocol.to_be();
        let fd = unsafe {
            socket(
                AF_PACKET,
                SOCK_RAW | SOCK_CLOEXEC,
                protocol_be as c_int,
            )
        };
        if fd < 0 {
            return Err(format!(
                "创建 AF_PACKET 原始套接字失败（需要 root/CAP_NET_RAW）: errno={}",
                errno()
            ));
        }
        let address = SockAddrLl {
            sll_family: AF_PACKET as u16,
            sll_protocol: protocol_be,
            sll_ifindex: ifindex as i32,
            sll_hatype: 0,
            sll_pkttype: 0,
            sll_halen: 0,
            sll_addr: [0u8; 8],
        };
        if unsafe {
            bind(
                fd,
                &address,
                size_of::<SockAddrLl>() as SockLen,
            )
        } < 0
        {
            let code = errno();
            unsafe {
                sys_close(fd);
            }
            return Err(format!(
                "绑定网卡 {} 失败: errno={}",
                ifname, code
            ));
        }
        if promiscuous {
            if let Err(message) = apply_promiscuous(fd, ifindex as i32, true) {
                unsafe {
                    sys_close(fd);
                }
                return Err(message);
            }
        }
        // 物理网卡可忽略本机发出的帧；loopback smoke/诊断需要回读自己的注入帧，
        // 因此不能在 lo/lo0 上设置 PACKET_IGNORE_OUTGOING。
        if !ifname.eq_ignore_ascii_case("lo") && !ifname.eq_ignore_ascii_case("lo0") {
            let one: c_int = 1;
            unsafe {
                setsockopt(
                    fd,
                    SOL_PACKET,
                    PACKET_IGNORE_OUTGOING,
                    &one as *const c_int as *const c_void,
                    size_of::<c_int>() as SockLen,
                );
            }
        }
        // 请求 PACKET_AUXDATA：内核会把被 VLAN 卸载剥离的 802.1Q/802.1ad 标签放在控制消息里，
        // receive() 读取后把它重新拼回以太网帧，保证 LinkSocket.receive 交付完整链路层帧。
        let one: c_int = 1;
        unsafe {
            setsockopt(
                fd,
                SOL_PACKET,
                PACKET_AUXDATA,
                &one as *const c_int as *const c_void,
                size_of::<c_int>() as SockLen,
            );
        }
        if let Ok(ring) = create_rx_ring(fd, ifindex as i32, protocol) {
            if let Ok(mut rings) = rx_rings().lock() {
                rings.insert(fd, RxEntry { ifindex: ifindex as i32, ring: Arc::new(Mutex::new(ring)) });
            } else {
                disable_rx_ring(fd);
            }
        }
        Ok(encode_handle(fd, ifindex as i32))
    }

    /// 发送完整以太网帧。
    pub fn send(handle: i64, frame: &[u8]) -> Result<usize, String> {
        unsafe { send_direct(handle, frame.as_ptr(), frame.len()) }
    }

    pub unsafe fn send_direct(handle: i64, frame: *const u8, frame_len: usize) -> Result<usize, String> {
        if frame_len < 14 || frame.is_null() {
            return Err(format!("链路层帧长度不足 14 字节: {}", frame_len));
        }
        let fd = decode_fd(handle);
        let ifindex = decode_ifindex(handle);
        // sockaddr_ll.sll_protocol 使用帧头最外层 EtherType（VLAN 帧即 0x8100），
        // 与 wire 上的外层协议类型保持一致。
        let ether_type = u16::from_be_bytes([*frame.add(12), *frame.add(13)]);
        let mut target_addr = [0u8; 8];
        std::ptr::copy_nonoverlapping(frame, target_addr.as_mut_ptr(), 6);
        let address = SockAddrLl {
            sll_family: AF_PACKET as u16,
            sll_protocol: ether_type.to_be(),
            sll_ifindex: ifindex,
            sll_hatype: 0,
            sll_pkttype: 0,
            sll_halen: 6,
            sll_addr: target_addr,
        };
        let written = unsafe {
            sendto(
                fd,
                frame as *const c_void,
                frame_len,
                0,
                &address,
                size_of::<SockAddrLl>() as SockLen,
            )
        };
        if written < 0 {
            return Err(format!("发送链路层帧失败: errno={}", errno()));
        }
        Ok(written as usize)
    }

    pub unsafe fn send_batch_direct(handle: i64, frames: &[(*const u8, usize)]) -> Result<usize, String> {
        if frames.is_empty() { return Ok(0); }
        let fd = decode_fd(handle);
        let ifindex = decode_ifindex(handle);
        let mut total_sent = 0usize;
        for batch in frames.chunks(1024) {
            let mut addresses = Vec::with_capacity(batch.len());
            let mut iovs = Vec::with_capacity(batch.len());
            for &(frame, length) in batch {
                if frame.is_null() || length < 14 { return Err("链路层帧长度不足 14 字节".to_string()); }
                let ether_type = u16::from_be_bytes([*frame.add(12), *frame.add(13)]);
                let mut target_addr = [0u8; 8];
                std::ptr::copy_nonoverlapping(frame, target_addr.as_mut_ptr(), 6);
                addresses.push(SockAddrLl {
                    sll_family: AF_PACKET as u16,
                    sll_protocol: ether_type.to_be(),
                    sll_ifindex: ifindex,
                    sll_hatype: 0,
                    sll_pkttype: 0,
                    sll_halen: 6,
                    sll_addr: target_addr,
                });
                iovs.push(IoVec { iov_base: frame as *mut c_void, iov_len: length });
            }
            let mut messages = Vec::with_capacity(batch.len());
            for index in 0..batch.len() {
                messages.push(MMsgHdr {
                    msg_hdr: MsgHdr {
                        msg_name: (&mut addresses[index]) as *mut SockAddrLl as *mut c_void,
                        msg_namelen: size_of::<SockAddrLl>() as u32,
                        msg_iov: &mut iovs[index],
                        msg_iovlen: 1,
                        msg_control: std::ptr::null_mut(),
                        msg_controllen: 0,
                        msg_flags: 0,
                    },
                    msg_len: 0,
                });
            }
            let sent = sendmmsg(fd, messages.as_mut_ptr(), messages.len() as u32, 0);
            if sent < 0 { return Err(format!("批量发送链路层帧失败: errno={}", errno())); }
            total_sent += sent as usize;
            if sent as usize != batch.len() { break; }
        }
        Ok(total_sent)
    }

    /// 按超时接收一帧；`timeout_ms < 0` 表示无限等待。
    pub fn receive(handle: i64, timeout_ms: i32) -> Result<Option<Vec<u8>>, String> {
        let mut buffer = vec![0u8; MAX_FRAME_SIZE + 4];
        let received = unsafe { receive_direct(handle, buffer.as_mut_ptr(), buffer.len(), timeout_ms)? };
        if received == 0 { return Ok(None); }
        buffer.truncate(received);
        Ok(Some(buffer))
    }

    pub unsafe fn receive_direct(handle: i64, target: *mut u8, capacity: usize, timeout_ms: i32)
            -> Result<usize, String> {
        if target.is_null() || capacity < 14 {
            return Err("接收目标 buffer 无效或空间不足".to_string());
        }
        let fd = decode_fd(handle);
        let ifindex = decode_ifindex(handle);
        if let Some(ring) = get_rx_ring(fd, ifindex)? {
            let mut ring = ring.lock().map_err(|_| "接收 ring 锁已损坏".to_string())?;
            let mut lengths = [0i32; 1];
            if !wait_ring(fd, &ring, timeout_ms)? { return Ok(0); }
            let protocol = ring.protocol;
            let count = ring_receive(&mut ring, protocol, target, capacity, 1, &mut lengths)?;
            return Ok(if count == 0 { 0 } else { lengths[0] as usize });
        }
        let timeout = if timeout_ms < 0 { -1 } else { timeout_ms };
        loop {
            let mut poll_fd = PollFd {
                fd,
                events: POLLIN,
                revents: 0,
            };
            let ready = unsafe { poll(&mut poll_fd, 1, timeout) };
            if ready < 0 {
                let code = errno();
                if code == EINTR {
                    continue;
                }
                return Err(format!("轮询链路层 socket 失败: errno={}", code));
            }
            if ready == 0 {
                return Ok(0);
            }
            if (poll_fd.revents & POLLNVAL) != 0 {
                return Err("链路层 socket 已关闭".to_string());
            }
            let mut control = [0u8; 256];
            let mut iov = IoVec {
                iov_base: target as *mut c_void,
                iov_len: capacity,
            };
            let mut msg = MsgHdr {
                msg_name: ptr::null_mut(),
                msg_namelen: 0,
                msg_iov: &mut iov,
                msg_iovlen: 1,
                msg_control: control.as_mut_ptr() as *mut c_void,
                msg_controllen: control.len(),
                msg_flags: 0,
            };
            let received = unsafe { recvmsg(fd, &mut msg, 0) };
            if received < 0 {
                let code = errno();
                if code == EINTR {
                    continue;
                }
                if code == EAGAIN || code == EWOULDBLOCK {
                    return Ok(0);
                }
                if (poll_fd.revents & (POLLERR | POLLHUP)) != 0 {
                    return Err(format!(
                        "接收链路层帧失败（socket 异常）: errno={}",
                        code
                    ));
                }
                return Err(format!("接收链路层帧失败: errno={}", code));
            }
            let used_control = msg.msg_controllen.min(control.len());
            if let Some((tpid, tci)) = parse_vlan_auxdata(&control[..used_control]) {
                let raw_len = received as usize;
                if raw_len < 14 || raw_len + 4 > capacity {
                    return Err("接收目标 buffer 无法容纳还原后的 VLAN 帧".to_string());
                }
                std::ptr::copy(target.add(12), target.add(16), raw_len - 12);
                std::ptr::write(target.add(12), (tpid >> 8) as u8);
                std::ptr::write(target.add(13), tpid as u8);
                std::ptr::write(target.add(14), (tci >> 8) as u8);
                std::ptr::write(target.add(15), tci as u8);
                return Ok(raw_len + 4);
            }
            return Ok(received as usize);
        }
    }

    pub unsafe fn receive_batch_direct(handle: i64, target: *mut u8, capacity: usize,
                                       max_frames: usize, timeout_ms: i32,
                                       lengths: &mut [i32]) -> Result<usize, String> {
        if target.is_null() || capacity < 14 || max_frames == 0 { return Ok(0); }
        let fd = decode_fd(handle);
        let ifindex = decode_ifindex(handle);
        if let Some(ring) = get_rx_ring(fd, ifindex)? {
            let mut ring = ring.lock().map_err(|_| "接收 ring 锁已损坏".to_string())?;
            if !wait_ring(fd, &ring, timeout_ms)? { return Ok(0); }
            let protocol = ring.protocol;
            return ring_receive(&mut ring, protocol, target, capacity, max_frames, lengths);
        }
        let count = max_frames.min(lengths.len());
        let mut total = 0usize;
        let mut received_count = 0usize;
        for index in 0..count {
            let remaining = capacity.saturating_sub(total);
            if remaining < 14 { break; }
            let timeout = if index == 0 { timeout_ms } else { 0 };
            let received = receive_direct(handle, target.add(total), remaining, timeout)?;
            if received == 0 { break; }
            lengths[index] = received as i32;
            total += received;
            received_count += 1;
        }
        Ok(received_count)
    }

    /// 动态开关混杂模式。
    pub fn set_promiscuous(handle: i64, enabled: bool) -> Result<(), String> {
        apply_promiscuous(decode_fd(handle), decode_ifindex(handle), enabled)
    }

    /// 关闭底层文件描述符。
    pub fn close(handle: i64) -> Result<(), String> {
        let fd = decode_fd(handle);
        let ifindex = decode_ifindex(handle);
        let ring = remove_rx_ring(fd, ifindex)?;
        if unsafe { sys_close(fd) } < 0 {
            return Err(format!("关闭链路层 socket 失败: errno={}", errno()));
        }
        drop(ring);
        Ok(())
    }

    fn create_rx_ring(fd: c_int, _ifindex: i32, protocol: u16) -> Result<RxRing, String> {
        let version = TPACKET_V3;
        if unsafe { setsockopt(fd, SOL_PACKET, PACKET_VERSION, &version as *const c_int as *const c_void,
                               size_of::<c_int>() as SockLen) } < 0 {
            return Err(format!("设置 TPACKET_V3 失败: errno={}", errno()));
        }
        // struct tpacket_req3: block_size, block_nr, frame_size, frame_nr,
        // retire_blk_tov, sizeof_priv, feature_req_word.
        let mut request = [0u32; 7];
        request[0] = RX_BLOCK_SIZE as u32;
        request[1] = RX_BLOCK_COUNT as u32;
        request[2] = RX_FRAME_SIZE as u32;
        request[3] = ((RX_BLOCK_SIZE * RX_BLOCK_COUNT) / RX_FRAME_SIZE) as u32;
        request[4] = 20;
        if unsafe { setsockopt(fd, SOL_PACKET, PACKET_RX_RING, request.as_ptr() as *const c_void,
                               (request.len() * size_of::<u32>()) as SockLen) } < 0 {
            disable_rx_ring(fd);
            return Err(format!("创建 PACKET_RX_RING 失败: errno={}", errno()));
        }
        let map_len = RX_BLOCK_SIZE * RX_BLOCK_COUNT;
        let map = unsafe { libc_mmap(map_len, fd) };
        if map.is_null() {
            disable_rx_ring(fd);
            return Err("映射 PACKET_RX_RING 失败".to_string());
        }
        Ok(RxRing { map, map_len, block_size: RX_BLOCK_SIZE, block_count: RX_BLOCK_COUNT,
                    block_index: 0, packet_count: 0, packet_index: 0, packet_offset: 0,
                    protocol })
    }

    fn get_rx_ring(fd: c_int, ifindex: i32) -> Result<Option<Arc<Mutex<RxRing>>>, String> {
        let rings = rx_rings().lock().map_err(|_| "接收 ring 注册表锁已损坏".to_string())?;
        Ok(rings.get(&fd).filter(|entry| entry.ifindex == ifindex).map(|entry| entry.ring.clone()))
    }

    fn remove_rx_ring(fd: c_int, ifindex: i32) -> Result<Option<Arc<Mutex<RxRing>>>, String> {
        let mut rings = rx_rings().lock().map_err(|_| "接收 ring 注册表锁已损坏".to_string())?;
        let matches = rings.get(&fd).is_some_and(|entry| entry.ifindex == ifindex);
        if matches { Ok(rings.remove(&fd).map(|entry| entry.ring)) } else { Ok(None) }
    }

    fn wait_ring(fd: c_int, ring: &RxRing, timeout_ms: i32) -> Result<bool, String> {
        let deadline = (timeout_ms >= 0).then(|| Instant::now() + Duration::from_millis(timeout_ms as u64));
        loop {
            let block = unsafe { ring.map.add(ring.block_index * ring.block_size) };
            if ring.packet_index < ring.packet_count
                    || unsafe { std::ptr::read_volatile(block.add(8) as *const u32) } & TP_STATUS_USER != 0 {
                return Ok(true);
            }
            if timeout_ms == 0 { return Ok(false); }
            let remaining = deadline.map(|limit| {
                if Instant::now() >= limit { 0 } else { (limit - Instant::now()).as_millis().max(1) as i32 }
            });
            if remaining == Some(0) { return Ok(false); }
            let slice = remaining.map(|value| value.min(100)).unwrap_or(100);
            let mut poll_fd = PollFd { fd, events: POLLIN, revents: 0 };
            let ready = unsafe { poll(&mut poll_fd, 1, slice) };
            if ready > 0 {
                if poll_fd.revents & POLLNVAL != 0 { return Err("链路层 socket 已关闭".to_string()); }
                return Ok(true);
            }
            if ready < 0 && errno() != EINTR { return Err(format!("轮询接收 ring 失败: errno={}", errno())); }
        }
    }

    fn ring_receive(ring: &mut RxRing, protocol: u16, mut target: *mut u8, mut capacity: usize,
                    max_frames: usize, lengths: &mut [i32]) -> Result<usize, String> {
        let limit = max_frames.min(lengths.len());
        let mut count = 0usize;
        while count < limit {
            let block = unsafe { ring.map.add(ring.block_index * ring.block_size) };
            let block_status = unsafe { block.add(8) as *mut u32 };
            let status = unsafe { std::ptr::read_volatile(block_status) };
            if ring.packet_count == 0 {
                if status & TP_STATUS_USER == 0 { break; }
                fence(Ordering::Acquire);
                ring.packet_count = unsafe { *(block.add(12) as *const u32) } as usize;
                ring.packet_index = 0;
                ring.packet_offset = unsafe { *(block.add(16) as *const u32) } as usize;
            }
            if ring.packet_index >= ring.packet_count {
                fence(Ordering::Release);
                unsafe { std::ptr::write_volatile(block_status, 0); }
                ring.block_index = (ring.block_index + 1) % ring.block_count;
                ring.packet_count = 0;
                continue;
            }
            while ring.packet_index < ring.packet_count && count < limit {
                let packet = unsafe { block.add(ring.packet_offset) };
                let snap_len = unsafe { *(packet.add(12) as *const u32) } as usize;
                let mac_offset = unsafe { *(packet.add(24) as *const u16) } as usize;
                let packet_status = unsafe { *(packet.add(20) as *const u32) };
                let frame = unsafe { packet.add(mac_offset) };
                let vlan = packet_status & TP_STATUS_VLAN_VALID != 0;
                let frame_len = snap_len + if vlan { 4 } else { 0 };
                if snap_len < 14 {
                    advance_packet(ring, block, packet);
                    continue;
                }
                let outer_tpid = if vlan && packet_status & TP_STATUS_VLAN_TPID_VALID != 0 {
                    u16::from_ne_bytes(unsafe { *(packet.add(36) as *const [u8; 2]) })
                } else { 0x8100 };
                let ether = if vlan {
                    outer_tpid
                } else {
                    unsafe { u16::from_be_bytes([*frame.add(12), *frame.add(13)]) }
                };
                if protocol == 0x0003 || ether == protocol {
                    if frame_len > capacity {
                        if count == 0 { return Err(format!("批量接收缓冲区不足: need={}, remaining={}", frame_len, capacity)); }
                        break;
                    }
                    unsafe { std::ptr::copy_nonoverlapping(frame, target, snap_len); }
                    if vlan {
                        unsafe {
                            std::ptr::copy(target.add(12), target.add(16), snap_len - 12);
                            std::ptr::write(target.add(12), (outer_tpid >> 8) as u8);
                            std::ptr::write(target.add(13), outer_tpid as u8);
                            let tci = u16::from_ne_bytes(*(packet.add(32) as *const [u8; 2]));
                            std::ptr::write(target.add(14), (tci >> 8) as u8);
                            std::ptr::write(target.add(15), tci as u8);
                        }
                    }
                    lengths[count] = frame_len as i32;
                    target = unsafe { target.add(frame_len) };
                    capacity -= frame_len;
                    count += 1;
                }
                advance_packet(ring, block, packet);
            }
            if ring.packet_index >= ring.packet_count {
                fence(Ordering::Release);
                unsafe { std::ptr::write_volatile(block_status, 0); }
                ring.block_index = (ring.block_index + 1) % ring.block_count;
                ring.packet_count = 0;
            } else if count >= limit || capacity < 14 {
                break;
            }
        }
        Ok(count)
    }

    fn advance_packet(ring: &mut RxRing, block: *mut u8, packet: *mut u8) {
        let next = unsafe { *(packet as *const u32) } as usize;
        ring.packet_index += 1;
        if next > 0 {
            ring.packet_offset += next;
        } else {
            ring.packet_offset = ring.block_size;
            ring.packet_index = ring.packet_count;
        }
        let _ = block;
    }

    unsafe fn libc_mmap(length: usize, fd: c_int) -> *mut u8 {
        extern "C" { fn mmap(addr: *mut c_void, length: usize, prot: c_int, flags: c_int, fd: c_int, offset: isize) -> *mut c_void; }
        const PROT_READ: c_int = 1;
        const PROT_WRITE: c_int = 2;
        const MAP_SHARED: c_int = 1;
        let map = mmap(std::ptr::null_mut(), length, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        if map as isize == -1 { std::ptr::null_mut() } else { map as *mut u8 }
    }

    unsafe fn libc_unmap(map: *mut u8, length: usize) {
        extern "C" { fn munmap(addr: *mut c_void, length: usize) -> c_int; }
        let _ = munmap(map as *mut c_void, length);
    }

    fn disable_rx_ring(fd: c_int) {
        let zero = [0u32; 7];
        unsafe {
            setsockopt(fd, SOL_PACKET, PACKET_RX_RING, zero.as_ptr() as *const c_void,
                       (zero.len() * size_of::<u32>()) as SockLen);
            let version = 0i32;
            setsockopt(fd, SOL_PACKET, PACKET_VERSION, &version as *const i32 as *const c_void,
                       size_of::<i32>() as SockLen);
        }
    }

    fn encode_handle(fd: c_int, ifindex: i32) -> i64 {
        ((ifindex as i64) << 32) | ((fd as u32) as i64)
    }

    fn decode_fd(handle: i64) -> c_int {
        (handle & 0xFFFF_FFFF) as u32 as c_int
    }

    fn decode_ifindex(handle: i64) -> i32 {
        (handle >> 32) as i32
    }

    fn apply_promiscuous(fd: c_int, ifindex: i32, enabled: bool) -> Result<(), String> {
        let mreq = PacketMreq {
            mr_ifindex: ifindex,
            mr_type: PACKET_MR_PROMISC,
            mr_alen: 0,
            mr_address: [0u8; 8],
        };
        let option = if enabled {
            PACKET_ADD_MEMBERSHIP
        } else {
            PACKET_DROP_MEMBERSHIP
        };
        let rc = unsafe {
            setsockopt(
                fd,
                SOL_PACKET,
                option,
                &mreq as *const PacketMreq as *const c_void,
                size_of::<PacketMreq>() as SockLen,
            )
        };
        if rc < 0 {
            return Err(format!(
                "设置/取消混杂模式失败: errno={}",
                errno()
            ));
        }
        Ok(())
    }

    /// 从 recvmsg 控制消息解析 PACKET_AUXDATA 中的 VLAN TPID/TCI。
    ///
    /// 内核在 `__netif_receive_skb_core` 中会先把 802.1Q/802.1ad 标签转成 skb 元数据；
    /// AF_PACKET 的 `SOCK_RAW` 在未启用 `PACKET_AUXDATA` 时收到的是去标签后的帧。
    /// 启用后可从 `tpacket_auxdata.tp_vlan_tci/tp_vlan_tpid` 还原原始 VLAN 头。
    fn parse_vlan_auxdata(control: &[u8]) -> Option<(u16, u16)> {
        let align = size_of::<usize>();
        let align_up = |len: usize| (len + align - 1) & !(align - 1);
        let header_len = align_up(16);
        let mut offset = 0usize;
        while offset + header_len <= control.len() {
            let cmsg_len = read_usize(control, offset)?;
            let cmsg_level = read_i32(control, offset + size_of::<usize>())?;
            let cmsg_type = read_i32(control, offset + size_of::<usize>() + 4)?;
            if cmsg_len < header_len || offset + cmsg_len > control.len() {
                break;
            }
            let aux_offset = offset + header_len;
            if cmsg_level == SOL_PACKET
                && cmsg_type == PACKET_AUXDATA
                && cmsg_len >= header_len + 20
            {
                let status = read_u32(control, aux_offset)?;
                if status & TP_STATUS_VLAN_VALID != 0 {
                    let tci = read_u16(control, aux_offset + 16)?;
                    let tpid_raw = read_u16(control, aux_offset + 18)?;
                    let tpid = if status & TP_STATUS_VLAN_TPID_VALID != 0 && tpid_raw != 0 {
                        tpid_raw
                    } else {
                        0x8100
                    };
                    return Some((tpid, tci));
                }
            }
            let step = align_up(cmsg_len as usize);
            if step == 0 {
                break;
            }
            offset += step;
        }
        None
    }

    fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
        let slice = data.get(offset..offset + 2)?;
        Some(u16::from_ne_bytes([slice[0], slice[1]]))
    }

    fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
        let slice = data.get(offset..offset + 4)?;
        Some(u32::from_ne_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    fn read_i32(data: &[u8], offset: usize) -> Option<i32> {
        read_u32(data, offset).map(|value| value as i32)
    }

    fn read_usize(data: &[u8], offset: usize) -> Option<usize> {
        let slice = data.get(offset..offset + size_of::<usize>())?;
        let mut bytes = [0u8; size_of::<usize>()];
        bytes.copy_from_slice(slice);
        Some(usize::from_ne_bytes(bytes))
    }
}
