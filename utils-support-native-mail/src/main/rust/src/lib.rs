//! Rust 邮件服务器：SMTP / POP3 / IMAP 线协议（JNI cdylib）。
//!
//! 监听与协议状态机全部在 Rust 侧；邮件存取、标志位、文件夹与账号校验经
//! Java 侧 `MailEngineStore`（common-starter `Engine` 落库）向上回调。
//!
//! 句柄 = 注册表索引。生命周期：`open`（创建 entry + 存 Java 回调全局引用）
//! → `start`（绑定端口、拉起 accept 线程）→ `stop`（摘流）→ `close`（释放）。

mod common;
mod imap;
mod pop3;
mod smtp;

use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jarray, jboolean, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::{JNIEnv, JavaVM};
use serde::Deserialize;
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

// ==================== 注册表 ====================

static NEXT_ID: AtomicI64 = AtomicI64::new(1);

fn registry() -> &'static Mutex<HashMap<i64, Arc<ServerEntry>>> {
    static REG: OnceLock<Mutex<HashMap<i64, Arc<ServerEntry>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// jbyte (i8) <-> u8 视图转换。
fn to_jbytes(b: &[u8]) -> &[i8] {
    unsafe { std::slice::from_raw_parts(b.as_ptr() as *const i8, b.len()) }
}

fn to_ubytes(b: &[i8]) -> Vec<u8> {
    b.iter().map(|&x| x as u8).collect()
}

/// 一个协议服务器运行时。
pub(crate) struct ServerEntry {
    protocol: i64,
    stop: AtomicBool,
    port: Mutex<Option<u16>>,
    active: AtomicI32,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    store: GlobalRef,
    jvm: JavaVM,
    domain: String,
    greeting: String,
    timeout: Duration,
    max_size: usize,
}

impl ServerEntry {
    fn with_env<R>(&self, f: impl FnOnce(&mut JNIEnv<'_>) -> jni::errors::Result<R>) -> Result<R, String> {
        let mut guard = self.jvm.attach_current_thread().map_err(|e| e.to_string())?;
        f(&mut guard).map_err(|e| {
            let _ = guard.exception_clear();
            e.to_string()
        })
    }
}

// ==================== 配置 ====================

fn default_domain() -> String { "localhost".into() }
fn default_greeting() -> String { "CHUA Mail Server".into() }
fn default_timeout() -> u64 { 300 }
fn default_max() -> u64 { 26214400 }

#[derive(Deserialize)]
struct Config {
    #[serde(default = "default_domain")]
    domain: String,
    #[serde(default = "default_greeting")]
    greeting: String,
    #[serde(default = "default_timeout", rename = "timeoutSecs")]
    timeout_secs: u64,
    #[serde(default = "default_max", rename = "maxMessageSize")]
    max_message_size: u64,
}

// ==================== 存储向上回调 ====================

#[derive(Debug, Clone, serde::Deserialize)]
pub struct MsgMeta {
    pub id: i64,
    pub uid: i64,
    pub size: i64,
    #[serde(default)]
    pub flags: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub date: String,
    #[serde(default, rename = "messageId")]
    pub message_id: String,
    #[serde(default, rename = "internalDate")]
    pub internal_date: i64,
}

/// 投递/追加一封邮件，返回新邮件 id。
pub(crate) fn store_message(entry: &ServerEntry, user: &str, folder: &str, meta: &str, raw: &[u8]) -> Result<i64, String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let m = env.new_string(meta)?;
        let r = env.new_byte_array(raw.len() as i32)?;
        env.set_byte_array_region(&r, 0, to_jbytes(raw))?;
        let ret = env.call_method(
            entry.store.as_obj(),
            "storeMessage",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)J",
            &[JValue::Object(&u), JValue::Object(&f), JValue::Object(&m), JValue::Object(&r)],
        )?;
        ret.j()
    })
}

/// 列出指定文件夹的邮件摘要（JSON 数组 → Vec<MsgMeta>）。
pub(crate) fn list_messages(entry: &ServerEntry, user: &str, folder: &str) -> Result<Vec<MsgMeta>, String> {
    let json = entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let ret = env.call_method(
            entry.store.as_obj(),
            "listMessages",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&u), JValue::Object(&f)],
        )?;
        let s: JString = ret.l()?.into();
        env.get_string(&s).map(|x| String::from(x))
    })?;
    serde_json::from_str(&json).map_err(|e| format!("listMessages JSON 解析失败: {e}"))
}

/// 取一封邮件原始字节。
pub(crate) fn get_raw(entry: &ServerEntry, user: &str, folder: &str, id: i64) -> Result<Option<Vec<u8>>, String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let ret = env.call_method(
            entry.store.as_obj(),
            "getRaw",
            "(Ljava/lang/String;Ljava/lang/String;J)[B",
            &[JValue::Object(&u), JValue::Object(&f), JValue::Long(id)],
        )?;
        let obj: JObject = ret.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let arr: JByteArray = unsafe { JByteArray::from_raw(obj.as_raw() as jarray) };
        let len = env.get_array_length(&arr)?;
        let mut out = vec![0i8; len as usize];
        env.get_byte_array_region(&arr, 0, &mut out)?;
        Ok(Some(to_ubytes(&out)))
    })
}

/// 邮件是否存在（保留的存储回调能力，供后续协议扩展使用）。
#[allow(dead_code)]
pub(crate) fn exists_msg(entry: &ServerEntry, user: &str, folder: &str, id: i64) -> Result<bool, String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let ret = env.call_method(
            entry.store.as_obj(),
            "exists",
            "(Ljava/lang/String;Ljava/lang/String;J)Z",
            &[JValue::Object(&u), JValue::Object(&f), JValue::Long(id)],
        )?;
        ret.z()
    })
}

/// 覆盖标志位。
pub(crate) fn set_flags(entry: &ServerEntry, user: &str, folder: &str, id: i64, flags: &str) -> Result<(), String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let g = env.new_string(flags)?;
        let _ = env.call_method(
            entry.store.as_obj(),
            "setFlags",
            "(Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;)V",
            &[JValue::Object(&u), JValue::Object(&f), JValue::Long(id), JValue::Object(&g)],
        )?;
        Ok(())
    })
}

/// 删除一封邮件。
pub(crate) fn delete_msg(entry: &ServerEntry, user: &str, folder: &str, id: i64) -> Result<(), String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let _ = env.call_method(
            entry.store.as_obj(),
            "delete",
            "(Ljava/lang/String;Ljava/lang/String;J)V",
            &[JValue::Object(&u), JValue::Object(&f), JValue::Long(id)],
        )?;
        Ok(())
    })
}

/// 账号校验。
pub(crate) fn auth_user(entry: &ServerEntry, user: &str, password: &str) -> Result<bool, String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let p = env.new_string(password)?;
        let ret = env.call_method(
            entry.store.as_obj(),
            "authUser",
            "(Ljava/lang/String;Ljava/lang/String;)Z",
            &[JValue::Object(&u), JValue::Object(&p)],
        )?;
        ret.z()
    })
}

/// 列出用户全部文件夹。
pub(crate) fn list_folders(entry: &ServerEntry, user: &str) -> Result<Vec<String>, String> {
    let json = entry.with_env(|env| {
        let u = env.new_string(user)?;
        let ret = env.call_method(
            entry.store.as_obj(),
            "listFolders",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&u)],
        )?;
        let s: JString = ret.l()?.into();
        env.get_string(&s).map(|x| String::from(x))
    })?;
    serde_json::from_str(&json).map_err(|e| format!("listFolders JSON 解析失败: {e}"))
}

pub(crate) fn create_folder(entry: &ServerEntry, user: &str, folder: &str) -> Result<(), String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let _ = env.call_method(
            entry.store.as_obj(),
            "createFolder",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&u), JValue::Object(&f)],
        )?;
        Ok(())
    })
}

pub(crate) fn delete_folder(entry: &ServerEntry, user: &str, folder: &str) -> Result<(), String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let f = env.new_string(folder)?;
        let _ = env.call_method(
            entry.store.as_obj(),
            "deleteFolder",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&u), JValue::Object(&f)],
        )?;
        Ok(())
    })
}

pub(crate) fn rename_folder(entry: &ServerEntry, user: &str, from: &str, to: &str) -> Result<(), String> {
    entry.with_env(|env| {
        let u = env.new_string(user)?;
        let a = env.new_string(from)?;
        let b = env.new_string(to)?;
        let _ = env.call_method(
            entry.store.as_obj(),
            "renameFolder",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&u), JValue::Object(&a), JValue::Object(&b)],
        )?;
        Ok(())
    })
}

// ==================== accept 循环 ====================

fn handle_connection(entry: &Arc<ServerEntry>, conn: TcpStream) {
    let _ = conn.set_nodelay(true);
    let _ = conn.set_read_timeout(Some(entry.timeout));
    let _ = conn.set_write_timeout(Some(entry.timeout));
    let trace = std::env::var_os("RUST_MAIL_TRACE").is_some();
    if trace {
        eprintln!("[rust_mail] handle_connection protocol={}", entry.protocol);
    }
    let result = match entry.protocol {
        1 => smtp::serve(entry, conn),
        2 => pop3::serve(entry, conn),
        3 => imap::serve(entry, conn),
        _ => Ok(()),
    };
    if let Err(e) = result {
        // 连接级错误：忽略（客户端断开 / 超时是常态）
        if trace {
            eprintln!("[rust_mail] serve error: {e}");
        }
    }
}

/// accept 循环：直接持有监听器（非阻塞），不再每轮 `try_clone`。
///
/// <p>Windows 上 `TcpListener::try_clone` 得到的是新的 socket 句柄，
/// 阻塞模式不随原监听器继承，`accept()` 会永久阻塞，导致 `stop` 的
/// `join` 死锁。这里把原始监听器 move 进线程，保留 `set_nonblocking(true)`，
/// 每轮 `WouldBlock` 后睡 50ms 并检查 `stop` 标志，即可在 50ms 内退出。</p>
fn accept_loop(entry: Arc<ServerEntry>, listener: TcpListener) {
    loop {
        if entry.stop.load(Ordering::Relaxed) {
            break;
        }
        match listener.accept() {
            Ok((conn, _)) => {
                // Windows 上 accept 的套接字会继承监听器的非阻塞模式；连接必须
                // 切回阻塞 + 读超时，否则协议读会立刻拿到 WSAEWOULDBLOCK(10035)。
                let _ = conn.set_nonblocking(false);
                entry.active.fetch_add(1, Ordering::Relaxed);
                let e2 = Arc::clone(&entry);
                std::thread::spawn(move || {
                    handle_connection(&e2, conn);
                    e2.active.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                if entry.stop.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

// ==================== JNI 入口 ====================

/// 构造配置 JSON 并创建 entry（未启动）。
fn do_open(env: &mut JNIEnv, protocol: jint, config: &JString, store: &JObject) -> Result<i64, String> {
    if !(1..=3).contains(&protocol) {
        return Err(format!("无效的协议代码: {protocol}"));
    }
    let cfg_str: String = env.get_string(config).map_err(|e| format!("读取配置失败: {e}"))?.into();
    let cfg: Config = serde_json::from_str(&cfg_str).map_err(|e| format!("配置 JSON 解析失败: {e}"))?;
    if store.is_null() {
        return Err("store 回调对象不能为 null".into());
    }
    let store_ref = env.new_global_ref(store).map_err(|e| format!("创建全局引用失败: {e}"))?;
    let jvm = env.get_java_vm().map_err(|e| format!("获取 JavaVM 失败: {e}"))?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let entry = Arc::new(ServerEntry {
        protocol: protocol as i64,
        stop: AtomicBool::new(false),
        port: Mutex::new(None),
        active: AtomicI32::new(0),
        join: Mutex::new(None),
        store: store_ref,
        jvm,
        domain: cfg.domain,
        greeting: cfg.greeting,
        timeout: Duration::from_secs(cfg.timeout_secs.max(1)),
        max_size: cfg.max_message_size.max(1) as usize,
    });
    registry().lock().unwrap().insert(id, entry);
    Ok(id)
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_nativeSupported<'local>(
    _env: JNIEnv<'local>, _class: JClass,
) -> jboolean {
    JNI_TRUE
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_nativeVersion<'local>(
    env: JNIEnv<'local>, _class: JClass,
) -> jstring {
    match env.new_string("0.1.0") {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_open<'local>(
    mut env: JNIEnv<'local>, _class: JClass, protocol: jint, config: JString, store: JObject,
) -> jlong {
    match do_open(&mut env, protocol, &config, &store) {
        Ok(id) => id,
        Err(msg) => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", msg);
            -1
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_start<'local>(
    mut env: JNIEnv<'local>, _class: JClass, handle: jlong, host: JString, port: jint,
) {
    let entry = match registry().lock().unwrap().get(&handle).cloned() {
        Some(e) => e,
        None => {
            let _ = env.throw_new("java/lang/IllegalStateException", "句柄无效: ".to_string() + &handle.to_string());
            return;
        }
    };
    let host: String = match env.get_string(&host) {
        Ok(s) => s.into(),
        Err(_) => "0.0.0.0".into(),
    };
    let bind_port = port as u16;
    entry.stop.store(false, Ordering::Relaxed);
    let listener = match TcpListener::bind((host.as_str(), bind_port)) {
        Ok(l) => l,
        Err(e) => {
            let _ = env.throw_new("java/net/BindException", format!("{host}:{bind_port} {}: {e}", e.kind()));
            return;
        }
    };
    let _ = listener.set_nonblocking(true);
    let actual = listener.local_addr().map(|a| a.port()).unwrap_or(bind_port);
    *entry.port.lock().unwrap() = Some(actual);
    let e2 = Arc::clone(&entry);
    let th = std::thread::spawn(move || accept_loop(e2, listener));
    *entry.join.lock().unwrap() = Some(th);
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_stop<'local>(
    env: JNIEnv<'local>, _class: JClass, handle: jlong,
) {
    let Some(entry) = registry().lock().unwrap().get(&handle).cloned() else { return };
    entry.stop.store(true, Ordering::Relaxed);
    let th = entry.join.lock().unwrap().take();
    if let Some(th) = th {
        let _ = th.join();
    }
    *entry.port.lock().unwrap() = None;
    let _ = env; // env unused
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_isRunning<'local>(
    _env: JNIEnv<'local>, _class: JClass, handle: jlong,
) -> jboolean {
    let Some(entry) = registry().lock().unwrap().get(&handle).cloned() else { return JNI_FALSE };
    if entry.stop.load(Ordering::Relaxed) {
        return JNI_FALSE;
    }
    if entry.port.lock().unwrap().is_some() {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_getPort<'local>(
    _env: JNIEnv<'local>, _class: JClass, handle: jlong,
) -> jint {
    let Some(entry) = registry().lock().unwrap().get(&handle).cloned() else { return -1 };
    let g = entry.port.lock().unwrap();
    g.map(|p| p as jint).unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_getActiveConnections<'local>(
    _env: JNIEnv<'local>, _class: JClass, handle: jlong,
) -> jint {
    let Some(entry) = registry().lock().unwrap().get(&handle).cloned() else { return 0 };
    entry.active.load(Ordering::Relaxed).max(0)
}

#[no_mangle]
pub extern "system" fn Java_com_chua_mail_support_bridge_RustMailBridge_close<'local>(
    env: JNIEnv<'local>, _class: JClass, handle: jlong,
) {
    let entry = match registry().lock().unwrap().remove(&handle) {
        Some(e) => e,
        None => return,
    };
    entry.stop.store(true, Ordering::Relaxed);
    if let Some(th) = entry.join.lock().unwrap().take() {
        let _ = th.join();
    }
    let _ = env;
}
