use libc::{c_char, c_int, c_ulong, c_void};
use std::ffi::CString;
use std::path::Path;
use std::ptr;

const IFNAMSIZ: usize = 16;
const BIOCSBLEN: c_ulong = 0xc0044266;
const BIOCPROMISC: c_ulong = 0x20004269;
const BIOCSETIF: c_ulong = 0x8020426c;
const BIOCSHDRCMPLT: c_ulong = 0x80044275;
const BIOCIMMEDIATE: c_ulong = 0x80044270;
const BPF_ALIGNMENT: usize = 4;
const BPF_HEADER_MIN: usize = 18;

#[repr(C)]
struct IfReq {
    name: [c_char; IFNAMSIZ],
    _value: [u8; 16],
}

struct Handle {
    fd: c_int,
    protocol: u16,
    buffer_len: usize,
    pending: std::sync::Mutex<Pending>,
}

struct Pending {
    bytes: Vec<u8>,
    offset: usize,
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

pub fn supported() -> bool {
    let path = CString::new("/dev/bpf0").expect("literal");
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR) };
    if fd < 0 { false } else { unsafe { libc::close(fd); } true }
}

pub fn open(interface: &str, protocol: u16, promiscuous: bool) -> Result<i64, String> {
    if !Path::new("/dev").exists() { return Err("macOS BPF 设备目录不存在".to_string()); }
    let fd = open_bpf()?;
    let mut buffer_len: c_int = 65536;
    if unsafe { libc::ioctl(fd, BIOCSBLEN, &mut buffer_len) } < 0 {
        unsafe { libc::close(fd); }
        return Err(format!("设置 BPF 缓冲失败: errno={}", errno()));
    }
    // Darwin struct ifreq = 16-byte name + 16-byte sockaddr union. BIOCSETIF encodes sizeof(ifreq)=32.
    let mut ifreq = IfReq { name: [0; IFNAMSIZ], _value: [0; 16] };
    let bytes = interface.as_bytes();
    if bytes.is_empty() || bytes.len() >= IFNAMSIZ {
        unsafe { libc::close(fd); }
        return Err(format!("macOS 网卡名过长或为空: {}", interface));
    }
    for (index, value) in bytes.iter().enumerate() { ifreq.name[index] = *value as c_char; }
    if unsafe { libc::ioctl(fd, BIOCSETIF, &mut ifreq) } < 0 {
        let code = errno(); unsafe { libc::close(fd); }
        return Err(format!("BPF 绑定网卡 {} 失败: errno={}", interface, code));
    }
    let header_complete: c_int = 1;
    unsafe { libc::ioctl(fd, BIOCSHDRCMPLT, &header_complete); }
    let immediate: c_int = 1;
    unsafe { libc::ioctl(fd, BIOCIMMEDIATE, &immediate); }
    if promiscuous { set_promiscuous_fd(fd, true)?; }
    Ok(Box::into_raw(Box::new(Handle {
        fd,
        protocol,
        buffer_len: buffer_len as usize,
        pending: std::sync::Mutex::new(Pending { bytes: Vec::new(), offset: 0 }),
    })) as i64)
}

fn open_bpf() -> Result<c_int, String> {
    for index in 0..256 {
        let path = CString::new(format!("/dev/bpf{}", index)).expect("ascii");
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR) };
        if fd >= 0 { return Ok(fd); }
    }
    Err(format!("无法打开 /dev/bpf*（需要 root 或网络抓包权限，errno={}）", errno()))
}

pub unsafe fn send_direct(handle: i64, data: *const u8, length: usize) -> Result<usize, String> {
    let handle = &*(handle as *mut Handle);
    if data.is_null() || length < 14 { return Err("链路层帧长度不足 14 字节".to_string()); }
    let written = libc::write(handle.fd, data as *const c_void, length);
    if written < 0 { Err(format!("BPF 发送帧失败: errno={}", errno())) } else { Ok(written as usize) }
}

pub fn send(handle: i64, frame: &[u8]) -> Result<usize, String> {
    unsafe { send_direct(handle, frame.as_ptr(), frame.len()) }
}

pub unsafe fn send_batch_direct(handle: i64, frames: &[(*const u8, usize)]) -> Result<usize, String> {
    let handle = &*(handle as *mut Handle);
    let mut sent = 0usize;
    for &(data, length) in frames {
        if data.is_null() || length < 14 { return Err("链路层帧长度不足 14 字节".to_string()); }
        let written = libc::write(handle.fd, data as *const c_void, length);
        if written < 0 { return Err(format!("BPF 批量发送帧失败: errno={}", errno())); }
        if written as usize != length { return Err(format!("BPF 短写: {} != {}", written, length)); }
        sent += 1;
    }
    Ok(sent)
}

pub unsafe fn receive_direct(handle: i64, target: *mut u8, capacity: usize, timeout_ms: i32)
        -> Result<usize, String> {
    let handle = &*(handle as *mut Handle);
    let mut pending = handle.pending.lock().map_err(|_| "BPF pending buffer lock is poisoned".to_string())?;
    receive_pending(handle, &mut pending, target, capacity, timeout_ms)
}

unsafe fn receive_pending(handle: &Handle, pending: &mut Pending, target: *mut u8,
                          capacity: usize, timeout_ms: i32) -> Result<usize, String> {
    if target.is_null() || capacity < 14 { return Err("接收目标 buffer 无效或空间不足".to_string()); }
    loop {
        if let Some((frame, next)) = next_bpf_frame(pending)? {
            let frame_len = frame.len();
            if frame_len > capacity { return Err(format!("接收帧超过目标空间: {} > {}", frame_len, capacity)); }
            ptr::copy_nonoverlapping(frame.as_ptr(), target, frame_len);
            pending.offset = next;
            if next >= pending.bytes.len() {
                pending.bytes.clear();
                pending.offset = 0;
            }
            if frame_len >= 14 && (handle.protocol == 0x0003
                    || u16::from_be_bytes([*target.add(12), *target.add(13)]) == handle.protocol) {
                return Ok(frame_len);
            }
            continue;
        }
        let mut descriptor = libc::pollfd { fd: handle.fd, events: libc::POLLIN, revents: 0 };
        loop {
            let ready = libc::poll(&mut descriptor, 1, timeout_ms);
            if ready < 0 && errno() == libc::EINTR { continue; }
            if ready < 0 { return Err(format!("BPF 等待帧失败: errno={}", errno())); }
            if ready == 0 { return Ok(0); }
            break;
        }
        // Darwin requires read(2)'s buffer to be exactly BIOCGBLEN/BIOCSBLEN bytes.
        // Passing a larger buffer returns EINVAL even though the pointer is valid.
        pending.bytes.resize(handle.buffer_len, 0);
        let read = libc::read(handle.fd, pending.bytes.as_mut_ptr() as *mut c_void, pending.bytes.len());
        if read < 0 {
            pending.bytes.clear();
            pending.offset = 0;
            let code = errno();
            if code == libc::EAGAIN || code == libc::EWOULDBLOCK { return Ok(0); }
            return Err(format!("BPF 接收帧失败: errno={}", code));
        }
        if read == 0 { pending.bytes.clear(); return Ok(0); }
        pending.bytes.truncate(read as usize);
        pending.offset = 0;
    }
}

fn next_bpf_frame(pending: &Pending) -> Result<Option<(&[u8], usize)>, String> {
    if pending.offset >= pending.bytes.len() { return Ok(None); }
    let offset = pending.offset;
    let rest = &pending.bytes[offset..];
    // XNU's bpf_hdr uses timeval32 on LP64: caplen@8, datalen@12, hdrlen@16.
    // The C struct can have tail padding (sizeof == 20), while bh_hdrlen is 18
    // or a larger aligned value. Applications must use bh_hdrlen, not sizeof.
    if rest.len() < BPF_HEADER_MIN { return Err("BPF 返回的帧头不完整".to_string()); }
    let frame_len = u32::from_ne_bytes([rest[8], rest[9], rest[10], rest[11]]) as usize;
    let header_len = u16::from_ne_bytes([rest[16], rest[17]]) as usize;
    let end = offset.checked_add(header_len).and_then(|value| value.checked_add(frame_len))
        .ok_or_else(|| "BPF 帧长度溢出".to_string())?;
    if header_len < BPF_HEADER_MIN || end > pending.bytes.len() {
        return Err("BPF 返回的帧边界无效".to_string());
    }
    let aligned_len = (header_len + frame_len + BPF_ALIGNMENT - 1) & !(BPF_ALIGNMENT - 1);
    Ok(Some((&pending.bytes[offset + header_len..end], offset + aligned_len)))
}

pub fn receive(handle: i64, timeout_ms: i32) -> Result<Option<Vec<u8>>, String> {
    let mut data = vec![0u8; 65536];
    let length = unsafe { receive_direct(handle, data.as_mut_ptr(), data.len(), timeout_ms)? };
    if length == 0 { return Ok(None); }
    data.truncate(length); Ok(Some(data))
}

pub unsafe fn receive_batch_direct(handle: i64, target: *mut u8, capacity: usize,
                                   max_frames: usize, timeout_ms: i32,
                                   lengths: &mut [i32]) -> Result<usize, String> {
    if target.is_null() || capacity < 14 || max_frames == 0 { return Ok(0); }
    let limit = max_frames.min(lengths.len());
    let mut total = 0usize;
    let mut received_count = 0usize;
    let handle = &*(handle as *mut Handle);
    let mut pending = handle.pending.lock().map_err(|_| "BPF pending buffer lock is poisoned".to_string())?;
    for index in 0..limit {
        if total >= capacity { break; }
        let received = receive_pending(handle, &mut pending, target.add(total), capacity - total,
                                       if index == 0 { timeout_ms } else { 0 })?;
        if received == 0 { break; }
        lengths[index] = received as i32;
        total += received;
        received_count += 1;
    }
    Ok(received_count)
}

pub fn set_promiscuous(handle: i64, enabled: bool) -> Result<(), String> {
    let handle = unsafe { &*(handle as *mut Handle) };
    set_promiscuous_fd(handle.fd, enabled)
}

fn set_promiscuous_fd(fd: c_int, enabled: bool) -> Result<(), String> {
    if enabled {
        if unsafe { libc::ioctl(fd, BIOCPROMISC) } < 0 {
            return Err(format!("BPF 开启混杂模式失败: errno={}", errno()));
        }
        Ok(())
    } else {
        Err("macOS BPF 混杂模式只能在 LinkSocket.open(options.promiscuous) 时设置；请关闭并重新打开 socket".to_string())
    }
}

pub fn close(handle: i64) -> Result<(), String> {
    let boxed = unsafe { Box::from_raw(handle as *mut Handle) };
    if unsafe { libc::close(boxed.fd) } < 0 { return Err(format!("关闭 BPF 失败: errno={}", errno())); }
    Ok(())
}

fn errno() -> i32 { unsafe { *libc::__error() } }

