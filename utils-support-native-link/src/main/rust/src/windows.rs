use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

type Pcap = c_void;

#[repr(C)]
struct PcapHeader {
    ts_sec: i32,
    ts_usec: i32,
    caplen: u32,
    len: u32,
}

#[repr(C)]
struct PcapIf {
    next: *mut PcapIf,
    name: *mut c_char,
    description: *mut c_char,
    addresses: *mut c_void,
    flags: u32,
}

type OpenLive = unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, *mut c_char) -> *mut Pcap;
type SendPacket = unsafe extern "C" fn(*mut Pcap, *const u8, c_int) -> c_int;
type NextEx = unsafe extern "C" fn(*mut Pcap, *mut *mut PcapHeader, *mut *const u8) -> c_int;
type Close = unsafe extern "C" fn(*mut Pcap);
type FindAllDevs = unsafe extern "C" fn(*mut *mut PcapIf, *mut c_char) -> c_int;
type FreeAllDevs = unsafe extern "C" fn(*mut PcapIf);
type GetErr = unsafe extern "C" fn(*mut Pcap) -> *const c_char;
type SendQueueAlloc = unsafe extern "C" fn(u32) -> *mut PcapSendQueue;
type SendQueueQueue = unsafe extern "C" fn(*mut PcapSendQueue, *const PcapHeader, *const u8) -> c_int;
type SendQueueTransmit = unsafe extern "C" fn(*mut Pcap, *mut PcapSendQueue, c_int) -> u32;
type SendQueueDestroy = unsafe extern "C" fn(*mut PcapSendQueue);

#[repr(C)]
struct PcapSendQueue {
    maxlen: u32,
    len: u32,
    buffer: *mut u8,
}

struct Api {
    _library: *mut c_void,
    open_live: OpenLive,
    send_packet: SendPacket,
    next_ex: NextEx,
    close: Close,
    find_all_devs: FindAllDevs,
    free_all_devs: FreeAllDevs,
    get_err: GetErr,
    sendqueue_alloc: Option<SendQueueAlloc>,
    sendqueue_queue: Option<SendQueueQueue>,
    sendqueue_transmit: Option<SendQueueTransmit>,
    sendqueue_destroy: Option<SendQueueDestroy>,
}

unsafe impl Send for Api {}
unsafe impl Sync for Api {}

struct Handle {
    api: &'static Api,
    pcap: *mut Pcap,
    protocol: u16,
    send_lock: Arc<Mutex<()>>,
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryA(name: *const u8) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

pub fn supported() -> bool {
    api().is_ok()
}

fn api() -> Result<&'static Api, String> {
    match API.get_or_init(load_api) {
        Ok(api) => Ok(api),
        Err(message) => Err(message.clone()),
    }
}

fn load_api() -> Result<Api, String> {
    let names = [b"wpcap.dll\0".as_slice(), b"C:\\Windows\\System32\\Npcap\\wpcap.dll\0".as_slice()];
    let mut library = ptr::null_mut();
    for name in names {
        library = unsafe { LoadLibraryA(name.as_ptr()) };
        if !library.is_null() { break; }
    }
    if library.is_null() {
        return Err("Npcap wpcap.dll 未找到，请安装 Npcap（WinPcap 兼容 API）".to_string());
    }
    unsafe fn symbol<T>(library: *mut c_void, name: &[u8]) -> Result<T, String> {
        let ptr = GetProcAddress(library, name.as_ptr());
        if ptr.is_null() { return Err(format!("Npcap 缺少符号 {}", String::from_utf8_lossy(name))); }
        Ok(std::mem::transmute_copy(&ptr))
    }
    let result = unsafe {
        Ok(Api {
            _library: library,
            open_live: symbol(library, b"pcap_open_live\0")?,
            send_packet: symbol(library, b"pcap_sendpacket\0")?,
            next_ex: symbol(library, b"pcap_next_ex\0")?,
            close: symbol(library, b"pcap_close\0")?,
            find_all_devs: symbol(library, b"pcap_findalldevs\0")?,
            free_all_devs: symbol(library, b"pcap_freealldevs\0")?,
            get_err: symbol(library, b"pcap_geterr\0")?,
            sendqueue_alloc: optional_symbol(library, b"pcap_sendqueue_alloc\0"),
            sendqueue_queue: optional_symbol(library, b"pcap_sendqueue_queue\0"),
            sendqueue_transmit: optional_symbol(library, b"pcap_sendqueue_transmit\0"),
            sendqueue_destroy: optional_symbol(library, b"pcap_sendqueue_destroy\0"),
        })
    };
    if result.is_err() { unsafe { FreeLibrary(library); } }
    result
}

unsafe fn optional_symbol<T>(library: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = GetProcAddress(library, name.as_ptr());
    if ptr.is_null() { None } else { Some(std::mem::transmute_copy(&ptr)) }
}

pub fn open(name: &str, protocol: u16, promiscuous: bool) -> Result<i64, String> {
    let api = api()?;
    let device = resolve_device(api, name)?;
    let c_device = CString::new(device).map_err(|_| "Npcap 网卡名含 NUL".to_string())?;
    let mut errbuf = [0i8; 512];
    let pcap = unsafe { (api.open_live)(c_device.as_ptr(), 65536, if promiscuous { 1 } else { 0 }, 1, errbuf.as_mut_ptr()) };
    if pcap.is_null() {
        let message = unsafe { CStr::from_ptr(errbuf.as_ptr()).to_string_lossy().into_owned() };
        return Err(format!("Npcap 打开网卡失败: {}", message));
    }
    Ok(Box::into_raw(Box::new(Handle { api, pcap, protocol, send_lock: Arc::new(Mutex::new(())) })) as i64)
}

fn resolve_device(api: &Api, requested: &str) -> Result<String, String> {
    if requested.starts_with("\\Device\\NPF_") { return Ok(requested.to_string()); }
    let mut list = ptr::null_mut();
    let mut err = [0i8; 512];
    let rc = unsafe { (api.find_all_devs)(&mut list, err.as_mut_ptr()) };
    if rc != 0 { return Err("Npcap 无法枚举网卡".to_string()); }
    let mut current = list;
    let mut found = None;
    while !current.is_null() {
        unsafe {
            let name = CStr::from_ptr((*current).name).to_string_lossy();
            let description = if (*current).description.is_null() { "".into() } else { CStr::from_ptr((*current).description).to_string_lossy() };
            if name == requested || description == requested { found = Some(name.into_owned()); break; }
            current = (*current).next;
        }
    }
    unsafe { (api.free_all_devs)(list); }
    found.ok_or_else(|| format!("Npcap 网卡不存在: {}", requested))
}

pub unsafe fn send_direct(handle: i64, frame: *const u8, length: usize) -> Result<usize, String> {
    let handle = &*(handle as *mut Handle);
    let _guard = handle.send_lock.lock().map_err(|_| "Npcap send queue lock is poisoned".to_string())?;
    if frame.is_null() || length < 14 { return Err("链路层帧长度不足 14 字节".to_string()); }
    let rc = (handle.api.send_packet)(handle.pcap, frame, length as c_int);
    if rc != 0 { return Err(last_error(handle)); }
    Ok(length)
}

pub fn send(handle: i64, frame: &[u8]) -> Result<usize, String> { unsafe { send_direct(handle, frame.as_ptr(), frame.len()) } }

pub unsafe fn send_batch_direct(handle: i64, frames: &[(*const u8, usize)]) -> Result<usize, String> {
    if frames.is_empty() { return Ok(0); }
    let handle = &*(handle as *mut Handle);
    let _guard = handle.send_lock.lock().map_err(|_| "Npcap send queue lock is poisoned".to_string())?;
    let Some(alloc) = handle.api.sendqueue_alloc else { return send_batch_loop(handle, frames); };
    let Some(queue_packet) = handle.api.sendqueue_queue else { return send_batch_loop(handle, frames); };
    let Some(transmit) = handle.api.sendqueue_transmit else { return send_batch_loop(handle, frames); };
    let Some(destroy) = handle.api.sendqueue_destroy else { return send_batch_loop(handle, frames); };
    let total = frames.iter().try_fold(0usize, |sum, (_, len)| {
        sum.checked_add(*len)?.checked_add(std::mem::size_of::<PcapHeader>())
    })
        .ok_or_else(|| "Npcap batch frame 总长度溢出".to_string())?;
    if total == 0 || total > u32::MAX as usize { return send_batch_loop(handle, frames); }
    let queue = alloc(total as u32);
    if queue.is_null() { return send_batch_loop(handle, frames); }
    let mut headers: Vec<PcapHeader> = Vec::with_capacity(frames.len());
    for &(data, length) in frames {
        if data.is_null() || length < 14 || length > u32::MAX as usize { destroy(queue); return send_batch_loop(handle, frames); }
        headers.push(PcapHeader { ts_sec: 0, ts_usec: 0, caplen: length as u32, len: length as u32 });
        if queue_packet(queue, headers.last().unwrap() as *const PcapHeader, data) != 0 {
            destroy(queue);
            return send_batch_loop(handle, frames);
        }
    }
    let bytes = transmit(handle.pcap, queue, 0) as usize;
    destroy(queue);
    let expected = frames.iter().map(|(_, length)| length + std::mem::size_of::<PcapHeader>()).sum::<usize>();
    if bytes == 0 && !frames.is_empty() { return Err(last_error(handle)); }
    if bytes > expected { return Err(format!("Npcap send queue returned invalid byte count: {} > {}", bytes, expected)); }
    let mut sent = 0usize;
    let mut consumed = 0usize;
    for &(_, length) in frames {
        let queue_bytes = length + std::mem::size_of::<PcapHeader>();
        if consumed.saturating_add(queue_bytes) > bytes { break; }
        consumed += queue_bytes;
        sent += 1;
    }
    Ok(sent)
}

unsafe fn send_batch_loop(handle: &Handle, frames: &[(*const u8, usize)]) -> Result<usize, String> {
    let mut sent = 0usize;
    for &(data, length) in frames {
        let rc = (handle.api.send_packet)(handle.pcap, data, length as c_int);
        if rc != 0 { return Err(last_error(handle)); }
        sent += 1;
    }
    Ok(sent)
}

pub unsafe fn receive_direct(handle: i64, target: *mut u8, capacity: usize, timeout_ms: i32) -> Result<usize, String> {
    let handle = &*(handle as *mut Handle);
    if target.is_null() || capacity < 14 { return Err("接收目标 buffer 无效或空间不足".to_string()); }
    let deadline = if timeout_ms >= 0 {
        Some(Instant::now() + Duration::from_millis(timeout_ms as u64))
    } else {
        None
    };
    loop {
        if deadline.is_some_and(|value| Instant::now() >= value) { return Ok(0); }
        let mut header = ptr::null_mut();
        let mut data = ptr::null();
        let rc = (handle.api.next_ex)(handle.pcap, &mut header, &mut data);
        if rc == 0 {
            if deadline.is_some_and(|value| Instant::now() >= value) { return Ok(0); }
            if timeout_ms == 0 { return Ok(0); }
            continue;
        }
        if rc < 0 { return Err(last_error(handle)); }
        let header = &*header;
        let length = header.caplen as usize;
        if length > capacity { return Err(format!("接收帧超过目标空间: {} > {}", length, capacity)); }
        if handle.protocol != 0x0003 && length >= 14 && u16::from_be_bytes([*data.add(12), *data.add(13)]) != handle.protocol { continue; }
        std::ptr::copy_nonoverlapping(data, target, length);
        return Ok(length);
    }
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
    for index in 0..limit {
        if total >= capacity { break; }
        let received = receive_direct(handle, target.add(total), capacity - total,
                                      if index == 0 { timeout_ms } else { 0 })?;
        if received == 0 { break; }
        lengths[index] = received as i32;
        total += received;
        received_count += 1;
    }
    Ok(received_count)
}

pub fn set_promiscuous(_handle: i64, enabled: bool) -> Result<(), String> {
    let _ = enabled;
    Err("Npcap 混杂模式只能在 LinkSocket.open(options.promiscuous) 时设置；请关闭并重新打开 socket".to_string())
}

pub fn close(handle: i64) -> Result<(), String> {
    let boxed = unsafe { Box::from_raw(handle as *mut Handle) };
    unsafe { (boxed.api.close)(boxed.pcap); }
    Ok(())
}

fn last_error(handle: &Handle) -> String {
    unsafe { CStr::from_ptr((handle.api.get_err)(handle.pcap)).to_string_lossy().into_owned() }
}
