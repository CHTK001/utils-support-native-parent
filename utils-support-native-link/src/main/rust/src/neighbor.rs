//! 平台支持判定与邻居表读取的 JNI 入口。

use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;

/// 当前平台是否支持「低成本读取邻居表」。
///
/// Linux（/proc/net/arp）、Windows（GetIpNetTable）与 macOS
/// （sysctl(NET_RT_FLAGS)）都支持。
#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_neighborSupported<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jboolean {
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    {
        jni::sys::JNI_TRUE
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        jni::sys::JNI_FALSE
    }
}

/// 读出本机邻居表中「已确认存在」的主机（IPv4），返回 JSON 数组。
///
/// * `trigger_json` — 需要主动探测的地址；实现会先对它们发一遍包触发 ARP 解析。
/// * `wait_ms`      — 触发后等待邻居表回填的时间。
///
/// 返回 `[{"ip":"...","mac":"..."}]`。空数组表示「无法判断」，调用方必须保留原候选集。
#[no_mangle]
pub extern "system" fn Java_com_chua_link_support_bridge_RustLinkBridge_neighborProbe<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    trigger_json: JString<'local>,
    wait_ms: jint,
) -> jstring {
    let text: String = match env.get_string(&trigger_json) {
        Ok(value) => value.into(),
        Err(_) => return to_jstring(&mut env, "[]"),
    };
    let hosts: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    let entries = probe_neighbors(&hosts, wait_ms.max(0) as u64);
    match serde_json::to_string(&entries) {
        Ok(json) => to_jstring(&mut env, &json),
        Err(_) => to_jstring(&mut env, "[]"),
    }
}

/// 邻居条目（与 Java 侧 ArpNeighbor 对应）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NeighborEntry {
    /// IPv4 点分十进制。
    pub ip: String,
    /// MAC（`aa:bb:cc:dd:ee:ff`）；平台未提供时为空串。
    pub mac: String,
}

/// 触发一轮 ARP 解析并读取邻居表。
fn probe_neighbors(hosts: &[String], wait_ms: u64) -> Vec<NeighborEntry> {
    trigger(hosts);
    if wait_ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(wait_ms.min(1000)));
    }
    read_neighbors(hosts)
}

/// 对每个地址发一个 UDP 包，让内核/协议栈发起 ARP 解析。
///
/// 使用 UDP 而不是 TCP：UDP 的 connect + send 不会建立状态机，也不会因为端口关闭
/// 而等待重传；目的只是产生一次 L2 地址解析请求。
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn trigger(hosts: &[String]) {
    use std::net::UdpSocket;
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(value) => value,
        Err(_) => return,
    };
    let _ = socket.set_nonblocking(true);
    for host in hosts {
        // 端口 9 只为触发解析，失败无妨
        let _ = socket.send_to(&[0u8], format!("{}:9", host));
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn trigger(_hosts: &[String]) {
    // 其它平台未实现
}

// ==================== Linux：/proc/net/arp ====================

#[cfg(target_os = "linux")]
fn read_neighbors(hosts: &[String]) -> Vec<NeighborEntry> {
    let text = match std::fs::read_to_string("/proc/net/arp") {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };
    let wanted: std::collections::HashSet<&str> = hosts.iter().map(|h| h.as_str()).collect();
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        // Flags 0x2 = ATF_COM（完整条目）；incomplete 条目 MAC 全是 0
        let flags = u32::from_str_radix(cols[2].trim_start_matches("0x"), 16).unwrap_or(0);
        if flags & 0x2 == 0 {
            continue;
        }
        let mac = cols[3];
        if mac == "00:00:00:00:00:00" {
            continue;
        }
        let ip = cols[0];
        if wanted.contains(ip) {
            out.push(NeighborEntry {
                ip: ip.to_string(),
                mac: mac.to_string(),
            });
        }
    }
    out
}

// ==================== Windows：GetIpNetTable ====================

#[cfg(windows)]
fn read_neighbors(hosts: &[String]) -> Vec<NeighborEntry> {
    use std::ffi::c_void;

    #[repr(C)]
    struct MibIpNetRow {
        dw_index: u32,
        dw_phys_addr_len: u32,
        b_phys_addr: [u8; 8],
        dw_addr: u32,
        dw_type: u32,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetIpNetTable(table: *mut c_void, size: *mut u32, order: i32) -> u32;
    }

    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const ROW_SIZE: usize = std::mem::size_of::<MibIpNetRow>();

    let wanted: std::collections::HashSet<&str> = hosts.iter().map(|h| h.as_str()).collect();
    let mut size: u32 = 0;
    // 第一次调用只为拿所需字节数（返回 122 属预期）
    let rc = unsafe { GetIpNetTable(std::ptr::null_mut(), &mut size, 0) };
    if rc != ERROR_INSUFFICIENT_BUFFER && rc != 0 {
        return Vec::new();
    }
    if size == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u8; size as usize];
    let rc = unsafe { GetIpNetTable(buffer.as_mut_ptr() as *mut c_void, &mut size, 0) };
    if rc != 0 {
        return Vec::new();
    }
    if buffer.len() < 4 {
        return Vec::new();
    }
    let count = u32::from_ne_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
    let header = 4usize;
    let mut out = Vec::new();
    for i in 0..count {
        let offset = header + i * ROW_SIZE;
        if offset + ROW_SIZE > buffer.len() {
            break;
        }
        let phys_len = u32::from_ne_bytes([
            buffer[offset + 4],
            buffer[offset + 5],
            buffer[offset + 6],
            buffer[offset + 7],
        ]) as usize;
        let mac_bytes = &buffer[offset + 8..offset + 16];
        let usable = phys_len.min(mac_bytes.len());
        if usable == 0 || mac_bytes[..usable].iter().all(|b| *b == 0) {
            // incomplete 条目：还没有 MAC，不能当成「主机存在」
            continue;
        }
        let addr = u32::from_ne_bytes([
            buffer[offset + 16],
            buffer[offset + 17],
            buffer[offset + 18],
            buffer[offset + 19],
        ]);
        // dwAddr 是网络字节序
        let octets = addr.to_ne_bytes();
        let ip = format!("{}.{}.{}.{}", octets[0], octets[1], octets[2], octets[3]);
        if wanted.contains(ip.as_str()) {
            let mac = mac_bytes[..usable]
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(":");
            out.push(NeighborEntry { ip, mac });
        }
    }
    out
}

// ==================== macOS：sysctl(NET_RT_FLAGS) + rt_msghdr2 ====================

/// macOS 邻居表读取。
///
/// 走 `sysctl(CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO)`：
/// 内核返回一串 `rt_msghdr2` 记录，每条后面跟若干 `sockaddr`。
/// `RTA_DST` 是目标地址、`RTA_GATEWAY` 是链路层地址（AF_LINK、含 MAC）。
///
/// 只认带 AF_LINK 网关记录（真实 MAC）的条目——只表示「路由存在」的记录不算主机。
#[cfg(target_os = "macos")]
fn read_neighbors(hosts: &[String]) -> Vec<NeighborEntry> {
    use std::ffi::c_void;

    extern "C" {
        fn sysctl(name: *mut i32, namelen: u32, oldp: *mut c_void, oldlenp: *mut usize,
                  newp: *mut c_void, newlen: usize) -> i32;
    }

    // <sys/sysctl.h> / <net/route.h>
    const CTL_NET: i32 = 4;
    const PF_ROUTE: i32 = 17;
    const AF_INET: i32 = 2;
    // Darwin sysctl(CTL_NET, PF_ROUTE, ...): NET_RT_FLAGS = 2。
    // 6 是 NET_RT_IFLIST2，返回网卡列表而不是邻居路由项。
    const NET_RT_FLAGS: i32 = 2;
    const RTF_LLINFO: i32 = 0x400;
    const RTA_DST: i32 = 0x1;
    const RTA_GATEWAY: i32 = 0x2;
    const AF_LINK: u8 = 18;
    // rt_msghdr2 固定部分（macOS 64 位）：176 字节
    const RT_MSGHDR2_LEN: usize = 176;
    // if_msghdr/sockaddr 对齐到 4 字节
    const SA_ALIGN: usize = 4;

    let mut mib = [CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO];
    let mut size: usize = 0;
    // 先探所需大小
    let rc = unsafe {
        sysctl(mib.as_mut_ptr(), mib.len() as u32, std::ptr::null_mut(), &mut size,
               std::ptr::null_mut(), 0)
    };
    if rc != 0 || size == 0 {
        return Vec::new();
    }
    let mut buffer = vec![0u8; size];
    let rc = unsafe {
        sysctl(mib.as_mut_ptr(), mib.len() as u32, buffer.as_mut_ptr() as *mut c_void,
               &mut size, std::ptr::null_mut(), 0)
    };
    if rc != 0 {
        return Vec::new();
    }
    buffer.truncate(size);

    let wanted: std::collections::HashSet<&str> = hosts.iter().map(|h| h.as_str()).collect();
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + RT_MSGHDR2_LEN <= buffer.len() {
        let msg_len = u16::from_ne_bytes([buffer[offset], buffer[offset + 1]]) as usize;
        if msg_len < RT_MSGHDR2_LEN || offset + msg_len > buffer.len() {
            break;
        }
        let addrs = i32::from_ne_bytes([
            buffer[offset + 12],
            buffer[offset + 13],
            buffer[offset + 14],
            buffer[offset + 15],
        ]);
        let mut cursor = offset + RT_MSGHDR2_LEN;
        let end = offset + msg_len;
        let mut dst_ip: Option<String> = None;
        let mut gateway_mac: Option<String> = None;

        // sockaddr 按 RTAX 顺序出现（DST=0, GATEWAY=1, ...）
        let mut index = 0;
        while cursor + 2 <= end {
            let sa_len = buffer[cursor] as usize;
            let sa_family = buffer[cursor + 1];
            if sa_len < 2 || cursor + sa_len > end {
                break;
            }
            let is_present = (addrs & (1 << index)) != 0;
            if is_present {
                if index == 0 && sa_family == AF_INET as u8 && sa_len >= 8 {
                    // sockaddr_in: len(1) family(1) port(2) addr(4)
                    let ip = format!("{}.{}.{}.{}", buffer[cursor + 4], buffer[cursor + 5],
                                     buffer[cursor + 6], buffer[cursor + 7]);
                    dst_ip = Some(ip);
                } else if index == 1 && sa_family == AF_LINK && sa_len >= 8 {
                    // sockaddr_dl: len(1) family(1) index(2) type(1) nlen(1) alen(1) slen(1) data...
                    let nlen = buffer[cursor + 5] as usize;
                    let alen = buffer[cursor + 6] as usize;
                    let mac_start = cursor + 8 + nlen;
                    if alen >= 6 && mac_start + alen <= end {
                        let mac = buffer[mac_start..mac_start + alen]
                            .iter()
                            .map(|b| format!("{:02x}", b))
                            .collect::<Vec<_>>()
                            .join(":");
                        gateway_mac = Some(mac);
                    }
                }
            }
            let advance = (sa_len + SA_ALIGN - 1) / SA_ALIGN * SA_ALIGN;
            cursor += advance;
            index += 1;
        }
        if let (Some(ip), Some(mac)) = (dst_ip, gateway_mac) {
            if wanted.contains(ip.as_str()) {
                out.push(NeighborEntry { ip, mac });
            }
        }
        offset += msg_len;
    }
    out
}

// ==================== 其它平台：未实现 ====================

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn read_neighbors(_hosts: &[String]) -> Vec<NeighborEntry> {
    Vec::new()
}

/// 转 JNI 字符串。
fn to_jstring(env: &mut JNIEnv<'_>, value: &str) -> jstring {
    env.new_string(value)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
