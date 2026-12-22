//! SMTP 服务器（RFC 5321 子集）。

use crate::common::{b64decode, envelope, local_part, meta_json, now_millis, write_line, LineIo};
use crate::{auth_user, store_message, ServerEntry};
use std::io::{BufWriter, Result, Write};
use std::net::TcpStream;
use std::sync::Arc;

/// 连接入口。
pub fn serve(entry: &Arc<ServerEntry>, conn: TcpStream) -> Result<()> {
    // Windows 上 `try_clone` 的副本与原句柄共享同一 socket；读写分别落在
    // 两个副本上时，读副本必须先于写副本存活。这里让 reader 持原句柄、
    // writer 持克隆，避免读端在写端 drop 时被连带关闭。
    let writer_stream = conn.try_clone()?;
    let mut io = LineIo::new(conn);
    let mut w = BufWriter::new(writer_stream);
    let mut authed = false;
    let mut mail_from: Option<String> = None;
    let mut rcpt: Vec<String> = Vec::new();

    write_line(&mut w, &format!("220 {} {}", entry.domain, entry.greeting))?;
    if std::env::var_os("RUST_MAIL_TRACE").is_some() {
        eprintln!("[rust_mail][smtp] greeting sent");
    }
    loop {
        let Some(line) = io.read_line() else {
            if std::env::var_os("RUST_MAIL_TRACE").is_some() {
                eprintln!("[rust_mail][smtp] read_line None (EOF)");
            }
            break;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (verb, rest) = split_verb(line);
        let verb_up = verb.to_ascii_uppercase();
        if std::env::var_os("RUST_MAIL_TRACE").is_some() {
            eprintln!("[rust_mail][smtp] <- {:?}", line);
        }
        match verb_up.as_str() {
            "EHLO" | "HELO" => ehlo(&mut w, entry, &verb_up)?,
            "AUTH" => {
                if do_auth(entry, &mut io, &mut w, &rest)? {
                    authed = true;
                }
            }
            "MAIL" => {
                if !authed {
                    write_line(&mut w, "530 5.7.0 Authentication required")?;
                    continue;
                }
                if let Some(from) = parse_mail_from(&rest) {
                    mail_from = Some(from);
                    write_line(&mut w, "250 2.1.0 Ok")?;
                } else {
                    write_line(&mut w, "501 5.5.4 Syntax: MAIL FROM:<address>")?;
                }
            }
            "RCPT" => {
                if !authed {
                    write_line(&mut w, "530 5.7.0 Authentication required")?;
                    continue;
                }
                if mail_from.is_none() {
                    write_line(&mut w, "503 5.5.1 Error: need MAIL command first")?;
                    continue;
                }
                if let Some(addr) = parse_rcpt(&rest) {
                    rcpt.push(addr);
                    write_line(&mut w, "250 2.1.5 Ok")?;
                } else {
                    write_line(&mut w, "501 5.5.4 Syntax: RCPT TO:<address>")?;
                }
            }
            "DATA" => {
                if !authed {
                    write_line(&mut w, "530 5.7.0 Authentication required")?;
                    continue;
                }
                if mail_from.is_none() || rcpt.is_empty() {
                    write_line(&mut w, "503 5.5.1 Error: need MAIL and RCPT first")?;
                    continue;
                }
                write_line(&mut w, "354 End data with <CR><LF>.<CR><LF>")?;
                match io.read_data(entry.max_size) {
                    Ok(raw) => {
                        let env = envelope(&raw);
                        let meta = meta_json(&env, Some(now_millis()));
                        let mut users: Vec<String> = Vec::new();
                        for addr in &rcpt {
                            if let Some(u) = local_part(addr) {
                                if !users.contains(&u) {
                                    users.push(u);
                                }
                            }
                        }
                        if users.is_empty() {
                            write_line(&mut w, "552 5.1.3 Error: no valid recipients")?;
                        } else {
                            let mut delivered = 0usize;
                            for u in &users {
                                match store_message(entry, u, "INBOX", &meta, &raw) {
                                    Ok(id) if id >= 0 => delivered += 1,
                                    _ => {}
                                }
                            }
                            if delivered == users.len() {
                                write_line(&mut w, "250 2.0.0 Ok: queued")?;
                            } else {
                                write_line(&mut w, "451 4.3.0 Error: temporary failure delivering mail")?;
                            }
                        }
                        mail_from = None;
                        rcpt.clear();
                    }
                    Err(_too_big) => {
                        write_line(&mut w, "552 5.3.4 Message size exceeds fixed limit")?;
                        mail_from = None;
                        rcpt.clear();
                    }
                }
            }
            "RSET" => {
                mail_from = None;
                rcpt.clear();
                write_line(&mut w, "250 2.0.0 Ok")?;
            }
            "NOOP" => write_line(&mut w, "250 2.0.0 Ok")?,
            "VRFY" => write_line(&mut w, "252 2.0.0 Cannot VRFY user")?,
            "EXPN" => write_line(&mut w, "502 5.5.1 Command not implemented")?,
            "HELP" => write_line(&mut w, "214 2.0.0 Help")?,
            "QUIT" => {
                write_line(&mut w, "221 2.0.0 Bye")?;
                break;
            }
            _ => write_line(&mut w, "500 5.5.2 Command unrecognized")?,
        }
    }
    if std::env::var_os("RUST_MAIL_TRACE").is_some() {
        eprintln!("[rust_mail][smtp] loop ended");
    }
    Ok(())
}

fn split_verb(line: &str) -> (String, String) {
    match line.find(' ') {
        Some(i) => (line[..i].to_string(), line[i + 1..].trim().to_string()),
        None => (line.to_string(), String::new()),
    }
}

fn ehlo<W: Write>(w: &mut W, entry: &ServerEntry, verb: &str) -> Result<()> {
    if verb == "EHLO" {
        write_line(w, &format!("250-{}", entry.domain))?;
        write_line(w, "250-AUTH PLAIN LOGIN")?;
        write_line(w, &format!("250-SIZE {}", entry.max_size))?;
        write_line(w, "250 OK")?;
    } else {
        write_line(w, &format!("250 {}", entry.domain))?;
    }
    Ok(())
}

/// 解析 MAIL 后的地址。
fn parse_mail_from(rest: &str) -> Option<String> {
    let rest = rest.trim_start();
    let from = rest.strip_prefix("FROM:")?;
    extract_angle_addr(from)
}

/// 解析 RCPT 后的地址。
fn parse_rcpt(rest: &str) -> Option<String> {
    let rest = rest.trim_start();
    let to = rest.strip_prefix("TO:")?;
    extract_angle_addr(to)
}

/// 从 "<a@b>" 或 "a@b" 提取地址串。
fn extract_angle_addr(s: &str) -> Option<String> {
    let s = s.trim();
    if s.starts_with('<') {
        let end = s.find('>')?;
        let inner = &s[1..end];
        if inner.contains('@') {
            return Some(inner.to_string());
        }
        return None;
    }
    if s.contains('@') {
        return Some(s.split_whitespace().next()?.to_string());
    }
    None
}

/// AUTH 处理器；返回是否认证成功。
fn do_auth(entry: &ServerEntry, io: &mut LineIo, w: &mut BufWriter<TcpStream>, rest: &str) -> Result<bool> {
    // 机制名大小写不敏感，但 base64 载荷大小写敏感：不能整体 upper 化 rest。
    let (mech, payload) = match rest.find(|c: char| c.is_ascii_whitespace()) {
        Some(i) => (rest[..i].to_ascii_uppercase(), rest[i + 1..].trim().to_string()),
        None => (rest.trim().to_ascii_uppercase(), String::new()),
    };
    if mech == "PLAIN" {
        let payload = payload.trim();
        if payload.is_empty() {
            write_line(w, "334")?;
            let line = io.read_line().ok_or(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "closed"))?;
            return verify_plain(entry, line.trim(), w);
        }
        return verify_plain(entry, payload, w);
    }
    if mech == "LOGIN" {
        write_line(w, "334 VXNlcm5hbWU6")?; // "Username:"
        let u = io.read_line().ok_or(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "closed"))?;
        write_line(w, "334 UGFzc3dvcmQ6")?; // "Password:"
        let p = io.read_line().ok_or(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "closed"))?;
        return match (b64decode(u.trim()), b64decode(p.trim())) {
            (Some(uu), Some(pp)) => {
                let user = String::from_utf8_lossy(&uu);
                let pass = String::from_utf8_lossy(&pp);
                let ok = auth_user(entry, user.trim(), pass.trim()).unwrap_or(false);
                if ok {
                    write_line(w, "235 2.7.0 Authentication successful")?;
                } else {
                    write_line(w, "535 5.7.8 Authentication credentials invalid")?;
                }
                Ok(ok)
            }
            _ => {
                write_line(w, "501 5.5.2 Cannot decode authentication credentials")?;
                Ok(false)
            }
        }
    }
    write_line(w, "504 5.5.1 Unsupported authentication mechanism")?;
    Ok(false)
}

fn verify_plain(entry: &ServerEntry, cred: &str, w: &mut BufWriter<TcpStream>) -> Result<bool> {
    match b64decode(cred) {
        Some(raw) => {
            let parts: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
            let (user, pass) = if parts.len() >= 3 {
                (parts[1], parts[2])
            } else if parts.len() == 2 {
                (parts[0], parts[1])
            } else {
                write_line(w, "501 5.5.2 Invalid AUTH PLAIN payload")?;
                return Ok(false);
            };
            let ok = auth_user(entry, &String::from_utf8_lossy(user), &String::from_utf8_lossy(pass)).unwrap_or(false);
            if ok {
                write_line(w, "235 2.7.0 Authentication successful")?;
            } else {
                write_line(w, "535 5.7.8 Authentication credentials invalid")?;
            }
            Ok(ok)
        }
        None => {
            write_line(w, "501 5.5.2 Cannot decode authentication credentials")?;
            Ok(false)
        }
    }
}
