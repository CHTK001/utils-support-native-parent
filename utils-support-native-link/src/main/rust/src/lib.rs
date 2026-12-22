//! Link-layer generic frame socket with JNI bindings.
//!
//! * Linux: `AF_PACKET` + `SOCK_RAW` bound to one interface. Exposes a socket-like
//!   handle (`open` / `send` / `receive` / `setPromiscuous` / `close`) for complete
//!   Ethernet II (with optional 802.1Q/802.1ad VLAN tags) frames.
//! * Windows: raw L2 frame I/O is still unsupported (it would need Npcap plus
//!   elevation), but the **neighbor table** path is implemented via the built-in
//!   `GetIpNetTable` API — see `neighbor.rs`. That is what scatter's ARP
//!   prefilter needs on Windows.
//! * macOS: raw L2 frame I/O is still unsupported (it would need BPF plus
//!   elevation), but the neighbor-table path is implemented with
//!   `sysctl(NET_RT_FLAGS)` for scatter's ARP prefilter. The Java object model
//!   (`LinkFrame`, `LinkAddress`, ...) still works everywhere.
//!
//! Handle encoding (jlong): high 32 bits = interface index, low 32 bits = socket fd.
//! No heap state is kept across the JNI boundary, so a concurrent `close` can only
//! produce EBADF on another thread, never a use-after-free.

mod neighbor;

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

/// Library version returned to Java diagnostics.
const VERSION: &str = "0.1.0";

// ==================== JNI entry points ====================

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_isSupported<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jboolean {
    if cfg!(target_os = "linux") {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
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
    #[cfg(not(target_os = "linux"))]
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
    #[cfg(not(target_os = "linux"))]
    {
        let _ = bytes;
        throw_io(&mut env, "当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
        -1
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
    #[cfg(not(target_os = "linux"))]
    {
        let _ = timeout_ms;
        throw_io(&mut env, "当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
        std::ptr::null_mut()
    }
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
    #[cfg(target_os = "linux")]
    {
        if let Err(message) = linux::set_promiscuous(handle, enabled != 0) {
            throw_io(&mut env, &message);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = enabled;
        throw_io(&mut env, "当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_closeSocket<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let mut env = env;
        if let Err(message) = linux::close(handle) {
            throw_io(&mut env, &message);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (env, handle);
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
    use std::mem::size_of;
    use std::ptr;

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
    const PACKET_MR_PROMISC: u16 = 1;
    const PACKET_IGNORE_OUTGOING: c_int = 23;
    const TP_STATUS_VLAN_VALID: u32 = 0x10;
    const TP_STATUS_VLAN_TPID_VALID: u32 = 0x40;
    const POLLIN: i16 = 0x001;
    const POLLERR: i16 = 0x008;
    const POLLHUP: i16 = 0x010;
    const POLLNVAL: i16 = 0x020;
    const EINTR: i32 = 4;
    const EAGAIN: i32 = 11;
    const EWOULDBLOCK: i32 = 11;
    const MAX_FRAME_SIZE: usize = 65536;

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
        // Linux 4.20+ 可忽略本机发出的回环帧；旧内核失败可忽略（仍可工作，只是会收到自己发出的帧）。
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
        // 请求 PACKET_AUXDATA：内核会把被 VLAN 卸载剥离的 802.1Q/802.1ad 标签放在控制消息里，
        // receive() 读取后把它重新拼回以太网帧，保证 LinkSocket.receive 交付完整链路层帧。
        unsafe {
            setsockopt(
                fd,
                SOL_PACKET,
                PACKET_AUXDATA,
                &one as *const c_int as *const c_void,
                size_of::<c_int>() as SockLen,
            );
        }
        Ok(encode_handle(fd, ifindex as i32))
    }

    /// 发送完整以太网帧。
    pub fn send(handle: i64, frame: &[u8]) -> Result<usize, String> {
        if frame.len() < 14 {
            return Err(format!("链路层帧长度不足 14 字节: {}", frame.len()));
        }
        let fd = decode_fd(handle);
        let ifindex = decode_ifindex(handle);
        // sockaddr_ll.sll_protocol 使用帧头最外层 EtherType（VLAN 帧即 0x8100），
        // 与 wire 上的外层协议类型保持一致。
        let ether_type = u16::from_be_bytes([frame[12], frame[13]]);
        let mut target_addr = [0u8; 8];
        target_addr[..6].copy_from_slice(&frame[..6]);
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
                frame.as_ptr() as *const c_void,
                frame.len(),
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

    /// 按超时接收一帧；`timeout_ms < 0` 表示无限等待。
    pub fn receive(handle: i64, timeout_ms: i32) -> Result<Option<Vec<u8>>, String> {
        let fd = decode_fd(handle);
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
                return Ok(None);
            }
            if (poll_fd.revents & POLLNVAL) != 0 {
                return Err("链路层 socket 已关闭".to_string());
            }
            let mut buffer = vec![0u8; MAX_FRAME_SIZE];
            let mut control = [0u8; 256];
            let mut iov = IoVec {
                iov_base: buffer.as_mut_ptr() as *mut c_void,
                iov_len: buffer.len(),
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
                    return Ok(None);
                }
                if (poll_fd.revents & (POLLERR | POLLHUP)) != 0 {
                    return Err(format!(
                        "接收链路层帧失败（socket 异常）: errno={}",
                        code
                    ));
                }
                return Err(format!("接收链路层帧失败: errno={}", code));
            }
            buffer.truncate(received as usize);
            let used_control = msg.msg_controllen.min(control.len());
            if let Some((tpid, tci)) = parse_vlan_auxdata(&control[..used_control]) {
                if buffer.len() >= 14 {
                    let mut framed = Vec::with_capacity(buffer.len() + 4);
                    framed.extend_from_slice(&buffer[..12]);
                    framed.extend_from_slice(&tpid.to_be_bytes());
                    framed.extend_from_slice(&tci.to_be_bytes());
                    framed.extend_from_slice(&buffer[12..]);
                    buffer = framed;
                }
            }
            return Ok(Some(buffer));
        }
    }

    /// 动态开关混杂模式。
    pub fn set_promiscuous(handle: i64, enabled: bool) -> Result<(), String> {
        apply_promiscuous(decode_fd(handle), decode_ifindex(handle), enabled)
    }

    /// 关闭底层文件描述符。
    pub fn close(handle: i64) -> Result<(), String> {
        let fd = decode_fd(handle);
        if unsafe { sys_close(fd) } < 0 {
            return Err(format!("关闭链路层 socket 失败: errno={}", errno()));
        }
        Ok(())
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

    fn encode_handle(fd: c_int, ifindex: i32) -> i64 {
        ((ifindex as i64) << 32) | ((fd as u32) as i64)
    }

    fn decode_fd(handle: i64) -> c_int {
        (handle & 0xFFFF_FFFF) as u32 as c_int
    }

    fn decode_ifindex(handle: i64) -> i32 {
        (handle >> 32) as i32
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
