//! LAN neighbor discovery for scatter prefiltering.
//!
//! Purpose: before scatter's route mode does 254 TCP connects (most of them timing
//! out), ask the link layer which of those addresses actually exist on this L2
//! segment. This module **only narrows the candidate set**; it never claims an
//! address is reachable — the caller still has to connect.
//!
//! Fail-open is a contract, not a nicety: ARP does not cross routers, so a peer
//! behind a router is absent from every neighbor table here. Returning an empty
//! list means "I could not tell", and the caller keeps its full candidate set.
//!
//! Three platform paths, no extra crates (the workspace builds offline):
//! * Linux:   `UDP connect` per address to trigger ARP, then read `/proc/net/arp`
//!            — milliseconds for a whole /24.
//! * Windows: reported as unsupported. `SendARP` needs ~3.2 s per address on a
//!            Hyper-V virtual switch and still returns nothing for reached hosts
//!            (measured: gateway, this machine and TCP-reachable peers all
//!            miss), and a raw-socket ARP frame would need Npcap plus
//!            administrator rights. Honest "unknown" beats a slow wrong answer.
//! * macOS:   reported as unsupported (needs sysctl(NET_RT_FLAGS) + sockaddr parsing).
//!
//! Triggering matters: a neighbor table only holds entries for hosts this machine
//! talked to recently. Without a probe round it is mostly empty, and using it as-is
//! would filter out every quiet but live host.

use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;

/// A neighbor that answered for one of the requested addresses.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ArpEntry {
    /// IPv4 address in dotted decimal.
    pub ip: String,
    /// MAC address (`aa:bb:cc:dd:ee:ff`).
    pub mac: String,
}

// ==================== JNI entry points ====================

/// Whether this platform can read the local neighbor table cheaply.
///
/// The prefilter is only worth calling where the answer is both cheap and
/// trustworthy. Windows and macOS report `false` so the caller skips the whole
/// prefilter instead of paying for a call that returns "unknown".
#[no_mangle]
pub extern "system" fn Java_com_chua_arp_support_bridge_RustArpBridge_isSupported<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jboolean {
    #[cfg(target_os = "linux")]
    {
        jni::sys::JNI_TRUE
    }
    #[cfg(not(target_os = "linux"))]
    {
        jni::sys::JNI_FALSE
    }
}

/// Probe the given addresses and return the neighbors that answered.
///
/// * `hosts_json` — JSON array of dotted-decimal addresses.
/// * `timeout_ms` — budget for the trigger + table read round.
///
/// Returns a JSON array of `{"ip","mac"}`. An empty array means "could not
/// determine" — the caller MUST keep its candidates in that case.
#[no_mangle]
pub extern "system" fn Java_com_chua_arp_support_bridge_RustArpBridge_probeNeighbors<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    hosts_json: JString<'local>,
    timeout_ms: jint,
) -> jstring {
    let text: String = match env.get_string(&hosts_json) {
        Ok(s) => s.into(),
        Err(_) => return to_jstring(&mut env, "[]"),
    };
    let hosts: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    if hosts.is_empty() {
        return to_jstring(&mut env, "[]");
    }
    let found = probe_neighbors_internal(&hosts, timeout_ms.max(50) as u64);
    match serde_json::to_string(&found) {
        Ok(json) => to_jstring(&mut env, &json),
        Err(_) => to_jstring(&mut env, "[]"),
    }
}

/// Library version, for diagnostics and capability reporting.
#[no_mangle]
pub extern "system" fn Java_com_chua_arp_support_bridge_RustArpBridge_getVersion<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    to_jstring(&mut env, "0.1.0")
}

// ==================== Core ====================

fn probe_neighbors_internal(hosts: &[String], timeout_ms: u64) -> Vec<ArpEntry> {
    let mut found = resolve(hosts, timeout_ms);
    found.sort_by(|a, b| a.ip.cmp(&b.ip));
    found.dedup_by(|a, b| a.ip == b.ip);
    found
}

// ==================== Windows: reported unsupported (see module docs) ====================

#[cfg(windows)]
fn resolve(_hosts: &[String], _timeout_ms: u64) -> Vec<ArpEntry> {
    // Measured on Windows 11 over a Hyper-V external switch: `SendARP` costs
    // ~3.2 s per address and returns nothing even for the gateway, this machine
    // and TCP-reachable peers. A raw ARP frame would need Npcap + admin rights,
    // which this project does not take as a dependency. Returning "unknown"
    // keeps the caller on the pure-TCP path, which is correct and faster.
    Vec::new()
}

// ==================== Linux: trigger ARP, then read /proc/net/arp ====================

#[cfg(target_os = "linux")]
fn resolve(hosts: &[String], timeout_ms: u64) -> Vec<ArpEntry> {
    trigger_resolution(hosts);
    // Replies land asynchronously; a short window is enough on a switched LAN and
    // keeps the whole prefilter well under the TCP probe it replaces.
    std::thread::sleep(std::time::Duration::from_millis(timeout_ms.min(500)));

    let table = read_proc_arp();
    if table.is_empty() {
        // Nothing to judge by: report "unknown" so the caller keeps its candidates.
        return Vec::new();
    }
    let wanted: std::collections::HashSet<&str> = hosts.iter().map(|h| h.as_str()).collect();
    table
        .into_iter()
        .filter(|e| wanted.contains(e.ip.as_str()))
        .collect()
}

/// A `UDP connect` sends nothing but does force a route + neighbor lookup, which is
/// exactly the ARP request we want. Failures are ignored on purpose: one unreachable
/// address must not abort the batch.
#[cfg(target_os = "linux")]
fn trigger_resolution(hosts: &[String]) {
    use std::net::UdpSocket;
    for host in hosts {
        if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
            let _ = socket.connect(format!("{}:9", host));
        }
    }
}

/// Parse `/proc/net/arp`: `IP address  HW type  Flags  HW address  Mask  Device`.
#[cfg(target_os = "linux")]
fn read_proc_arp() -> Vec<ArpEntry> {
    let mut out = Vec::new();
    if let Ok(text) = std::fs::read_to_string("/proc/net/arp") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 4 {
                continue;
            }
            // Flags bit 0x2 = ATF_COM (complete); incomplete entries carry no MAC.
            let flags = u32::from_str_radix(cols[2].trim_start_matches("0x"), 16).unwrap_or(0);
            if flags & 0x2 == 0 {
                continue;
            }
            let mac = cols[3];
            if mac == "00:00:00:00:00:00" {
                continue;
            }
            out.push(ArpEntry {
                ip: cols[0].to_string(),
                mac: mac.to_string(),
            });
        }
    }
    out
}

// ==================== macOS / others: report unsupported ====================

#[cfg(not(any(windows, target_os = "linux")))]
fn resolve(_hosts: &[String], _timeout_ms: u64) -> Vec<ArpEntry> {
    // macOS neighbor enumeration needs sysctl(NET_RT_FLAGS) plus sockaddr parsing.
    // Until that lands, reporting "unknown" is the honest answer: the caller keeps
    // its full candidate set and the TCP probe decides, which is correct but slower.
    Vec::new()
}

// ==================== Helpers ====================

fn to_jstring(env: &mut JNIEnv<'_>, value: &str) -> jstring {
    env.new_string(value)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
