//! Native process/session executor used by `com.chua.common.support.lang.cmd`.
//!
//! The library exposes a small C ABI. Java owns decoding, line splitting, output
//! replay and the `CmdSession` state machine; this library owns process creation,
//! the two pipe handles, tree termination and the direct-child exit status.
//!
//! Contract notes:
//! - `cmd_native_read` blocks until bytes are available or the pipe reaches EOF.
//! - `cmd_native_wait` only waits for the direct child, never for pipe EOF.
//! - `cmd_native_close` kills the whole tree and waits for the direct child.
//! - Every returned string must be released with `cmd_native_free_string`.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::io::{Read, Write};
use std::os::raw::{c_char, c_int};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const STATE_RUNNING: i32 = 0;
const STATE_EXITED: i32 = 1;
const STATE_TIMED_OUT: i32 = 2;

static REGISTRY: OnceLock<Mutex<HashMap<i64, Arc<Session>>>> = OnceLock::new();
static LAST_ERROR: Mutex<String> = Mutex::new(String::new());
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

fn registry() -> &'static Mutex<HashMap<i64, Arc<Session>>> {
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn set_error(message: impl Into<String>) {
    if let Ok(mut error) = LAST_ERROR.lock() {
        *error = message.into();
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn guard<T>(fallback: T, action: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)) {
        Ok(value) => value,
        Err(_) => {
            set_error("native panic");
            fallback
        }
    }
}

fn get_session(handle: i64) -> Option<Arc<Session>> {
    registry().lock().ok()?.get(&handle).cloned()
}

struct Session {
    pid: u32,
    child: Mutex<Option<Child>>,
    stdout: Mutex<Option<ChildStdout>>,
    stderr: Mutex<Option<ChildStderr>>,
    state: AtomicI32,
    exit_code: AtomicI32,
    timed_out: AtomicBool,
    end_ms: AtomicI64,
    #[cfg(unix)]
    pgid: i32,
    #[cfg(windows)]
    job: Option<win::Job>,
}

fn set_terminal(session: &Session, code: i32) {
    let new_state = if session.timed_out.load(Ordering::SeqCst) {
        STATE_TIMED_OUT
    } else {
        STATE_EXITED
    };
    if session.state.swap(new_state, Ordering::SeqCst) == STATE_RUNNING {
        session.exit_code.store(code, Ordering::SeqCst);
        session.end_ms.store(now_ms(), Ordering::SeqCst);
    }
}

fn reap_once(session: &Session) -> Option<i32> {
    let code = {
        let mut guard = session.child.lock().ok()?;
        match guard.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
                _ => None,
            },
            None => None,
        }
    };
    if let Some(code) = code {
        set_terminal(session, code);
    }
    code
}

fn kill_tree(session: &Session, _graceful: bool) {
    #[cfg(windows)]
    {
        if let Some(job) = &session.job {
            win::terminate(job);
            return;
        }
    }
    #[cfg(unix)]
    {
        let signal = if _graceful { libc::SIGTERM } else { libc::SIGKILL };
        let rc = unsafe { libc::kill(-session.pgid, signal) };
        if rc == 0 {
            return;
        }
    }
    if let Ok(mut guard) = session.child.lock() {
        if let Some(child) = guard.as_mut() {
            let _ = child.kill();
        }
    }
}

fn close_session(session: &Arc<Session>, graceful: bool) -> i32 {
    if session.state.load(Ordering::SeqCst) == STATE_RUNNING {
        kill_tree(session, graceful);
        if graceful {
            let deadline = Instant::now() + Duration::from_millis(200);
            while Instant::now() < deadline && session.state.load(Ordering::SeqCst) == STATE_RUNNING {
                reap_once(session);
                if session.state.load(Ordering::SeqCst) != STATE_RUNNING {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if session.state.load(Ordering::SeqCst) == STATE_RUNNING {
                kill_tree(session, false);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while session.state.load(Ordering::SeqCst) == STATE_RUNNING {
            reap_once(session);
            if session.state.load(Ordering::SeqCst) != STATE_RUNNING {
                break;
            }
            if Instant::now() >= deadline {
                kill_tree(session, false);
                reap_once(session);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if session.state.load(Ordering::SeqCst) == STATE_RUNNING {
            kill_tree(session, false);
            reap_once(session);
            set_terminal(session, -1);
        }
    }
    // 直接子进程已退出时仍要清掉可能残留的后代。
    kill_tree(session, false);
    0
}

fn wait_impl(handle: i64, timeout_ms: i64) -> i32 {
    let Some(session) = get_session(handle) else {
        set_error("unknown session");
        return -1;
    };
    let begin = Instant::now();
    loop {
        if session.state.load(Ordering::SeqCst) != STATE_RUNNING {
            return 0;
        }
        if reap_once(&session).is_some() {
            return 0;
        }
        if timeout_ms >= 0 && begin.elapsed().as_millis() as i64 >= timeout_ms {
            return 1;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn read_impl(handle: i64, stderr: bool, buf: *mut u8, cap: i64) -> i32 {
    if buf.is_null() || cap <= 0 {
        set_error("read buffer is null or empty");
        return -1;
    }
    let Some(session) = get_session(handle) else {
        set_error("unknown session");
        return -1;
    };
    if stderr {
        read_pipe(&session.stderr, buf, cap)
    } else {
        read_pipe(&session.stdout, buf, cap)
    }
}

fn read_pipe<R: Read>(pipe: &Mutex<Option<R>>, buf: *mut u8, cap: i64) -> i32 {
    let mut guard = match pipe.lock() {
        Ok(value) => value,
        Err(_) => return -1,
    };
    let Some(reader) = guard.as_mut() else {
        return 0;
    };
    let slice = unsafe { std::slice::from_raw_parts_mut(buf, cap as usize) };
    loop {
        match reader.read(slice) {
            Ok(count) => return count as i32,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                set_error(format!("read pipe failed: {error}"));
                return -1;
            }
        }
    }
}

fn tree_alive_impl(handle: i64) -> bool {
    let Some(session) = get_session(handle) else {
        return false;
    };
    if session.state.load(Ordering::SeqCst) == STATE_RUNNING {
        return true;
    }
    #[cfg(windows)]
    {
        if let Some(job) = &session.job {
            return win::active(job) > 0;
        }
    }
    #[cfg(unix)]
    {
        let rc = unsafe { libc::kill(-session.pgid, 0) };
        if rc == 0 {
            return true;
        }
        if std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) {
            return true;
        }
    }
    false
}

fn decode_records(ptr: *const u8, len: i64, name: &str) -> Result<Vec<String>, String> {
    if ptr.is_null() || len <= 0 {
        return Ok(Vec::new());
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    let text = String::from_utf8(bytes.to_vec()).map_err(|error| format!("{name} is not utf-8: {error}"))?;
    Ok(text.split('\0').map(|part| part.to_owned()).collect())
}

fn read_c_string(ptr: *const c_char, name: &str) -> Result<String, String> {
    if ptr.is_null() {
        return Err(format!("{name} is null"));
    }
    unsafe {
        CStr::from_ptr(ptr)
            .to_str()
            .map(|value| value.to_owned())
            .map_err(|error| format!("{name} is not utf-8: {error}"))
    }
}

fn read_optional_c_string(ptr: *const c_char, name: &str) -> Result<Option<String>, String> {
    if ptr.is_null() {
        return Ok(None);
    }
    read_c_string(ptr, name).map(Some)
}

fn open_impl(
    program: *const c_char,
    args_ptr: *const u8,
    args_len: i64,
    cwd: *const c_char,
    env_ptr: *const u8,
    env_len: i64,
    inherit_env: c_int,
    stdin_ptr: *const u8,
    stdin_len: i64,
    timeout_ms: i64,
) -> i64 {
    let program = match read_c_string(program, "program") {
        Ok(value) => value,
        Err(error) => {
            set_error(error);
            return 0;
        }
    };
    let args = match decode_records(args_ptr, args_len, "args") {
        Ok(value) => value,
        Err(error) => {
            set_error(error);
            return 0;
        }
    };
    let cwd = match read_optional_c_string(cwd, "cwd") {
        Ok(value) => value,
        Err(error) => {
            set_error(error);
            return 0;
        }
    };
    let env_entries = match decode_records(env_ptr, env_len, "env") {
        Ok(value) => value,
        Err(error) => {
            set_error(error);
            return 0;
        }
    };
    let mut environment = Vec::with_capacity(env_entries.len());
    for entry in env_entries {
        if entry.is_empty() {
            continue;
        }
        match entry.split_once('=') {
            Some((name, value)) => environment.push((name.to_owned(), value.to_owned())),
            None => {
                set_error(format!("invalid environment entry: {entry}"));
                return 0;
            }
        }
    }
    let stdin_data = if stdin_ptr.is_null() {
        None
    } else if stdin_len < 0 {
        set_error("stdin length is negative");
        return 0;
    } else {
        Some(unsafe { std::slice::from_raw_parts(stdin_ptr, stdin_len as usize) }.to_vec())
    };

    let mut command = Command::new(&program);
    command.args(&args);
    if let Some(directory) = cwd {
        command.current_dir(directory);
    }
    if inherit_env == 0 {
        command.env_clear();
    }
    for (name, value) in environment {
        command.env(name, value);
    }
    command
        .stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }

    let mut child = match command.spawn() {
        Ok(value) => value,
        Err(error) => {
            set_error(format!("spawn {program} failed: {error}"));
            return 0;
        }
    };
    let pid = child.id();

    #[cfg(windows)]
    let job = win::create_and_assign(pid);

    match stdin_data {
        Some(data) => {
            if let Some(mut stdin) = child.stdin.take() {
                thread::spawn(move || {
                    let _ = stdin.write_all(&data);
                    let _ = stdin.flush();
                });
            }
        }
        None => {
            drop(child.stdin.take());
        }
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let session = Arc::new(Session {
        pid,
        child: Mutex::new(Some(child)),
        stdout: Mutex::new(stdout),
        stderr: Mutex::new(stderr),
        state: AtomicI32::new(STATE_RUNNING),
        exit_code: AtomicI32::new(-1),
        timed_out: AtomicBool::new(false),
        end_ms: AtomicI64::new(0),
        #[cfg(unix)]
        pgid: pid as i32,
        #[cfg(windows)]
        job,
    });

    if timeout_ms > 0 {
        let weak = Arc::downgrade(&session);
        thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
            loop {
                let Some(current) = weak.upgrade() else {
                    return;
                };
                if current.state.load(Ordering::SeqCst) != STATE_RUNNING {
                    return;
                }
                if Instant::now() >= deadline {
                    current.timed_out.store(true, Ordering::SeqCst);
                    kill_tree(&current, false);
                    return;
                }
                drop(current);
                thread::sleep(Duration::from_millis(20));
            }
        });
    }

    if let Ok(mut sessions) = registry().lock() {
        sessions.insert(id, session);
    }
    id
}

fn dispose_impl(handle: i64) {
    let removed = registry().lock().ok().and_then(|mut sessions| sessions.remove(&handle));
    if let Some(session) = removed {
        if session.state.load(Ordering::SeqCst) == STATE_RUNNING {
            close_session(&session, false);
        }
        kill_tree(&session, false);
    }
}

fn shutdown_impl() {
    let sessions: Vec<Arc<Session>> = match registry().lock() {
        Ok(mut registry) => registry.drain().map(|(_, session)| session).collect(),
        Err(_) => return,
    };
    for session in sessions {
        if session.state.load(Ordering::SeqCst) == STATE_RUNNING {
            close_session(&session, false);
        }
        kill_tree(&session, false);
    }
}

fn last_error_string() -> *mut c_char {
    let message = LAST_ERROR
        .lock()
        .map(|value| value.clone())
        .unwrap_or_default();
    match CString::new(message) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn cmd_native_version() -> *mut c_char {
    guard(std::ptr::null_mut(), || {
        let value = format!(
            "chua_native_cmd {} ({}-{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        CString::new(value).map(|text| text.into_raw()).unwrap_or(std::ptr::null_mut())
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_open(
    program: *const c_char,
    args_ptr: *const u8,
    args_len: i64,
    cwd: *const c_char,
    env_ptr: *const u8,
    env_len: i64,
    inherit_env: c_int,
    stdin_ptr: *const u8,
    stdin_len: i64,
    timeout_ms: i64,
) -> i64 {
    guard(0, || {
        open_impl(
            program, args_ptr, args_len, cwd, env_ptr, env_len, inherit_env, stdin_ptr, stdin_len, timeout_ms,
        )
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_read(handle: i64, stderr: c_int, buf: *mut u8, cap: i64) -> c_int {
    guard(-1, || read_impl(handle, stderr != 0, buf, cap))
}

#[no_mangle]
pub extern "C" fn cmd_native_wait(handle: i64, timeout_ms: i64) -> c_int {
    guard(-1, || wait_impl(handle, timeout_ms))
}

#[no_mangle]
pub extern "C" fn cmd_native_close(handle: i64, graceful: c_int) -> c_int {
    guard(-1, || match get_session(handle) {
        Some(session) => close_session(&session, graceful != 0),
        None => {
            set_error("unknown session");
            -1
        }
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_state(handle: i64) -> c_int {
    guard(-1, || match get_session(handle) {
        Some(session) => session.state.load(Ordering::SeqCst),
        None => -1,
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_exit_code(handle: i64) -> c_int {
    guard(-1, || match get_session(handle) {
        Some(session) => session.exit_code.load(Ordering::SeqCst),
        None => -1,
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_pid(handle: i64) -> i64 {
    guard(-1, || match get_session(handle) {
        Some(session) => session.pid as i64,
        None => -1,
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_tree_alive(handle: i64) -> c_int {
    guard(0, || if tree_alive_impl(handle) { 1 } else { 0 })
}

#[no_mangle]
pub extern "C" fn cmd_native_timed_out(handle: i64) -> c_int {
    guard(0, || match get_session(handle) {
        Some(session) => {
            if session.timed_out.load(Ordering::SeqCst) {
                1
            } else {
                0
            }
        }
        None => 0,
    })
}

#[no_mangle]
pub extern "C" fn cmd_native_last_error() -> *mut c_char {
    guard(std::ptr::null_mut(), last_error_string)
}

#[no_mangle]
pub extern "C" fn cmd_native_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}

#[no_mangle]
pub extern "C" fn cmd_native_dispose(handle: i64) {
    guard((), || dispose_impl(handle))
}

#[no_mangle]
pub extern "C" fn cmd_native_shutdown() {
    guard((), shutdown_impl)
}

#[no_mangle]
pub extern "C" fn cmd_native_session_count() -> c_int {
    guard(0, || {
        registry()
            .lock()
            .map(|sessions| sessions.len() as c_int)
            .unwrap_or(0)
    })
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::null_mut;

    type Handle = *mut c_void;

    #[repr(C)]
    struct BasicAccounting {
        total_user_time: i64,
        total_kernel_time: i64,
        this_period_user_time: i64,
        this_period_kernel_time: i64,
        total_page_fault_count: u32,
        total_processes: u32,
        active_processes: u32,
        total_terminated_processes: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn QueryInformationJobObject(
            job: Handle,
            info_class: u32,
            info: *mut c_void,
            info_length: u32,
            return_length: *mut u32,
        ) -> i32;
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
        fn CloseHandle(object: Handle) -> i32;
    }

    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION: u32 = 1;

    pub struct Job(Handle);

    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                TerminateJobObject(self.0, 1);
                CloseHandle(self.0);
            }
        }
    }

    pub fn create_and_assign(pid: u32) -> Option<Job> {
        unsafe {
            let job = CreateJobObjectW(null_mut(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if process.is_null() {
                CloseHandle(job);
                return None;
            }
            let assigned = AssignProcessToJobObject(job, process);
            CloseHandle(process);
            if assigned == 0 {
                CloseHandle(job);
                return None;
            }
            Some(Job(job))
        }
    }

    pub fn terminate(job: &Job) {
        unsafe {
            TerminateJobObject(job.0, 1);
        }
    }

    pub fn active(job: &Job) -> u32 {
        unsafe {
            let mut info: BasicAccounting = std::mem::zeroed();
            let mut returned = 0u32;
            let ok = QueryInformationJobObject(
                job.0,
                JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION,
                &mut info as *mut _ as *mut c_void,
                size_of::<BasicAccounting>() as u32,
                &mut returned,
            );
            if ok == 0 {
                0
            } else {
                info.active_processes
            }
        }
    }
}
