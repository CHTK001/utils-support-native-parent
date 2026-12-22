//! POP3 服务器（RFC 1939）。

use crate::common::{split_head_body, write_line, LineIo};
use crate::{auth_user, delete_msg, get_raw, list_messages, MsgMeta, ServerEntry};
use std::io::{BufWriter, Result, Write};
use std::net::TcpStream;
use std::sync::Arc;

pub fn serve(entry: &Arc<ServerEntry>, conn: TcpStream) -> Result<()> {
    let mut io = LineIo::new(conn.try_clone()?);
    let mut w = BufWriter::new(conn);
    let mut user: Option<String> = None;
    let mut authed = false;
    let mut msgs: Vec<MsgMeta> = Vec::new();
    let mut deleted: Vec<bool> = Vec::new();
    // QUIT 时待落删的 (id) 集合
    let mut to_delete: Vec<i64> = Vec::new();

    write_line(&mut w, &format!("+OK POP3 {} ready", entry.domain))?;
    loop {
        let Some(line) = io.read_line() else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (verb, rest) = split_verb(line);
        let v = verb.to_ascii_uppercase();
        match v.as_str() {
            "USER" => {
                if authed {
                    write_line(&mut w, "-ERR Already authenticated")?;
                } else {
                    user = Some(rest.trim().to_string());
                    write_line(&mut w, "+OK")?;
                }
            }
            "PASS" => {
                if authed {
                    write_line(&mut w, "-ERR Already authenticated")?;
                } else if let Some(u) = &user {
                    let ok = auth_user(entry, u, rest.trim()).unwrap_or(false);
                    if ok {
                        authed = true;
                        msgs = list_messages(entry, u, "INBOX").unwrap_or_default();
                        deleted = vec![false; msgs.len()];
                        to_delete.clear();
                        write_line(&mut w, "+OK mailbox locked")?;
                    } else {
                        write_line(&mut w, "-ERR [AUTH] Invalid username or password")?;
                    }
                } else {
                    write_line(&mut w, "-ERR No USER first")?;
                }
            }
            "STAT" if authed => {
                let (n, size) = stats(&msgs, &deleted);
                write_line(&mut w, &format!("+OK {n} {size}"))?;
            }
            "LIST" if authed => {
                if rest.trim().is_empty() {
                    let rows = alive(&msgs, &deleted);
                    write_line(&mut w, &format!("+OK {} messages", rows.len()))?;
                    for (idx, m) in rows {
                        write_line(&mut w, &format!("{} {}", idx, m.size))?;
                    }
                    write_line(&mut w, ".")?;
                } else if let Ok(n) = rest.trim().parse::<usize>() {
                    match lookup(n, &msgs, &deleted) {
                        Some(m) => write_line(&mut w, &format!("+OK {} {}", n, m.size))?,
                        None => write_line(&mut w, "-ERR no such message")?,
                    }
                } else {
                    write_line(&mut w, "-ERR invalid message number")?;
                }
            }
            "UIDL" if authed => {
                if rest.trim().is_empty() {
                    let rows = alive(&msgs, &deleted);
                    write_line(&mut w, &format!("+OK {} messages", rows.len()))?;
                    for (idx, m) in rows {
                        write_line(&mut w, &format!("{} {}", idx, m.uid))?;
                    }
                    write_line(&mut w, ".")?;
                } else if let Ok(n) = rest.trim().parse::<usize>() {
                    match lookup(n, &msgs, &deleted) {
                        Some(m) => write_line(&mut w, &format!("+OK {} {}", n, m.uid))?,
                        None => write_line(&mut w, "-ERR no such message")?,
                    }
                } else {
                    write_line(&mut w, "-ERR invalid message number")?;
                }
            }
            "RETR" if authed => {
                match rest.trim().parse::<usize>() {
                    Ok(n) if n >= 1 && n <= msgs.len() && !deleted[n - 1] => {
                        let m = &msgs[n - 1];
                        match get_raw(entry, current_user(&user).unwrap_or(""), "INBOX", m.id) {
                            Ok(Some(raw)) => {
                                write_line(&mut w, &format!("+OK {} octets", raw.len()))?;
                                // 逐行 dot-stuff 输出
                                dot_write(&mut w, &raw)?;
                                write_line(&mut w, ".")?;
                            }
                            _ => write_line(&mut w, "-ERR message unavailable")?,
                        }
                    }
                    _ => write_line(&mut w, "-ERR no such message")?,
                }
            }
            "TOP" if authed => {
                let args: Vec<&str> = rest.split_whitespace().collect();
                match (args.first().and_then(|s| s.parse::<usize>().ok()), args.get(1).and_then(|s| s.parse::<usize>().ok())) {
                    (Some(n), Some(k)) if n >= 1 && n <= msgs.len() && !deleted[n - 1] => {
                        let m = &msgs[n - 1];
                        match get_raw(entry, current_user(&user).unwrap_or(""), "INBOX", m.id) {
                            Ok(Some(raw)) => {
                                let (head, body) = split_head_body(&raw);
                                write_line(&mut w, "+OK")?;
                                dot_write(&mut w, head)?;
                                let lines = body.split(|&b| b == b'\n').take(k);
                                for line in lines {
                                    dot_write(&mut w, line)?;
                                }
                                write_line(&mut w, ".")?;
                            }
                            _ => write_line(&mut w, "-ERR message unavailable")?,
                        }
                    }
                    _ => write_line(&mut w, "-ERR no such message")?,
                }
            }
            "DELE" if authed => {
                match rest.trim().parse::<usize>() {
                    Ok(n) if n >= 1 && n <= msgs.len() => {
                        if deleted[n - 1] {
                            write_line(&mut w, "-ERR message already deleted")?;
                        } else {
                            deleted[n - 1] = true;
                            to_delete.push(msgs[n - 1].id);
                            write_line(&mut w, "+OK message deleted")?;
                        }
                    }
                    _ => write_line(&mut w, "-ERR no such message")?,
                }
            }
            "RSET" if authed => {
                deleted = vec![false; msgs.len()];
                to_delete.clear();
                write_line(&mut w, "+OK")?;
            }
            "NOOP" if authed => write_line(&mut w, "+OK")?,
            "NOOP" => write_line(&mut w, "+OK")?,
            "QUIT" => {
                if let Some(u) = current_user(&user) {
                    for id in &to_delete {
                        let _ = delete_msg(entry, u, "INBOX", *id);
                    }
                }
                write_line(&mut w, "+OK POP3 server signing off")?;
                break;
            }
            "CAPA" => {
                write_line(&mut w, "+OK Capability list follows")?;
                write_line(&mut w, "TOP")?;
                write_line(&mut w, "UIDL")?;
                write_line(&mut w, "USER")?;
                write_line(&mut w, ".")?;
            }
            _ => write_line(&mut w, "-ERR command not recognized")?,
        }
    }
    Ok(())
}

fn split_verb(line: &str) -> (String, String) {
    match line.find(' ') {
        Some(i) => (line[..i].to_string(), line[i + 1..].trim().to_string()),
        None => (line.to_string(), String::new()),
    }
}

fn current_user(user: &Option<String>) -> Option<&str> {
    user.as_deref()
}

fn stats(msgs: &[MsgMeta], deleted: &[bool]) -> (usize, i64) {
    let mut n = 0usize;
    let mut size = 0i64;
    for (i, m) in msgs.iter().enumerate() {
        if !deleted[i] {
            n += 1;
            size += m.size;
        }
    }
    (n, size)
}

/// 存活消息：序号（1-based）与元数据。
fn alive<'a>(msgs: &'a [MsgMeta], deleted: &[bool]) -> Vec<(usize, &'a MsgMeta)> {
    let mut out = Vec::new();
    for (i, m) in msgs.iter().enumerate() {
        if !deleted[i] {
            out.push((i + 1, m));
        }
    }
    out
}

fn lookup<'a>(n: usize, msgs: &'a [MsgMeta], deleted: &[bool]) -> Option<&'a MsgMeta> {
    if n >= 1 && n <= msgs.len() && !deleted[n - 1] {
        Some(&msgs[n - 1])
    } else {
        None
    }
}

/// 逐行输出（含 LR），行首 `.` 加倍。
fn dot_write<W: Write>(w: &mut W, bytes: &[u8]) -> std::io::Result<()> {
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let line = &bytes[start..i];
            let line = if line.last() == Some(&b'\r') { &line[..line.len() - 1] } else { line };
            if !line.is_empty() && line[0] == b'.' as u8 {
                w.write_all(b".")?;
            }
            w.write_all(line)?;
            w.write_all(b"\r\n")?;
            start = i + 1;
        }
    }
    if start < bytes.len() {
        let line = &bytes[start..];
        let line = if line.last() == Some(&b'\r') { &line[..line.len() - 1] } else { line };
        if !line.is_empty() && line[0] == b'.' as u8 {
            w.write_all(b".")?;
        }
        w.write_all(line)?;
        w.write_all(b"\r\n")?;
    }
    w.flush()
}
