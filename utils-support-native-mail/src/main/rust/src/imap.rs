//! IMAP4rev1 服务器（RFC 3501 子集）。

use crate::common::{envelope, imap_internal_date, is_num, literal_head, meta_json, parse_imap_date, quote_imap_string, split_head_body, write_line, write_raw, LineIo};
use crate::{auth_user, create_folder, delete_folder, delete_msg, get_raw, list_folders, list_messages, rename_folder, set_flags, store_message, MsgMeta, ServerEntry};
use std::collections::HashSet;
use std::io::{BufWriter, Result, Write};
use std::net::TcpStream;
use std::sync::Arc;

#[derive(Debug, Clone)]
enum Arg {
    Atom(String),
    Quoted(String),
    Literal(Vec<u8>),
    List(Vec<Arg>),
}

impl Arg {
    fn text(&self) -> Option<String> {
        match self {
            Arg::Atom(s) | Arg::Quoted(s) => Some(s.clone()),
            _ => None,
        }
    }
}

pub fn serve(entry: &Arc<ServerEntry>, conn: TcpStream) -> Result<()> {
    let mut io = LineIo::new(conn.try_clone()?);
    let mut w = BufWriter::new(conn);
    let mut user: Option<String> = None;
    let mut authed = false;
    let mut selected: Option<String> = None;
    let mut msgs: Vec<MsgMeta> = Vec::new();

    write_line(&mut w, &format!("* OK {} {} ready", entry.greeting, entry.domain))?;
    loop {
        let Some(line) = io.read_line() else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((tag, rest)) = line.split_once(' ') else {
            write_line(&mut w, "* BAD Missing tag")?;
            continue;
        };
        let tag = tag.to_string();
        if tag == "*" || tag == "+" {
            write_line(&mut w, "* BAD Unexpected untagged command")?;
            continue;
        }
        let rest = rest.trim();
        let (verb, args_str) = match rest.find(' ') {
            Some(i) => (&rest[..i], rest[i + 1..].trim()),
            None => (rest, ""),
        };
        let verb_up = verb.to_ascii_uppercase();
        if trailing_literal_len(args_str).is_some() {
            write_line(&mut w, "+ Ready for literal data")?;
        }
        let args = match tokenize(&mut io, args_str) {
            Some(a) => a,
            None => {
                write_line(&mut w, &format!("{tag} BAD 参数解析失败"))?;
                continue;
            }
        };

        match verb_up.as_str() {
            "CAPABILITY" => {
                write_line(&mut w, "* CAPABILITY IMAP4rev1 AUTH=PLAIN AUTH=LOGIN")?;
                write_line(&mut w, &format!("{tag} OK CAPABILITY completed"))?;
            }
            "NOOP" => write_line(&mut w, &format!("{tag} OK NOOP completed"))?,
            "LOGOUT" => {
                write_line(&mut w, &format!("* BYE {} closing connection", entry.greeting))?;
                write_line(&mut w, &format!("{tag} OK LOGOUT completed"))?;
                break;
            }
            "LOGIN" => {
                let (u, p) = match (args.get(0), args.get(1)) {
                    (Some(a), Some(b)) => (a.text().unwrap_or_default(), b.text().unwrap_or_default()),
                    _ => {
                        write_line(&mut w, &format!("{tag} BAD LOGIN requires 2 args"))?;
                        continue;
                    }
                };
                if auth_user(entry, u.trim(), p.trim()).unwrap_or(false) {
                    authed = true;
                    user = Some(u.trim().to_string());
                    write_line(&mut w, &format!("{tag} OK LOGIN completed"))?;
                } else {
                    write_line(&mut w, &format!("{tag} NO LOGIN failed"))?;
                }
            }
            "AUTHENTICATE" => {
                let mech = args.get(0).and_then(Arg::text).unwrap_or_default().to_ascii_uppercase();
                if mech == "PLAIN" {
                    write_line(&mut w, "+ ")?;
                    let Some(line) = io.read_line() else { break };
                    let raw = crate::common::b64decode(line.trim()).unwrap_or_default();
                    let parts: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
                    let (u, p) = if parts.len() >= 3 {
                        (parts[1], parts[2])
                    } else if parts.len() == 2 {
                        (parts[0], parts[1])
                    } else {
                        (&b""[..], &b""[..])
                    };
                    let uu = String::from_utf8_lossy(u);
                    let pp = String::from_utf8_lossy(p);
                    if !uu.trim().is_empty() && auth_user(entry, uu.trim(), pp.trim()).unwrap_or(false) {
                        authed = true;
                        user = Some(uu.trim().to_string());
                        write_line(&mut w, &format!("{tag} OK AUTHENTICATE completed"))?;
                    } else {
                        write_line(&mut w, &format!("{tag} NO AUTHENTICATE failed"))?;
                    }
                } else {
                    write_line(&mut w, &format!("{tag} NO Unsupported authentication mechanism"))?;
                }
            }
            _ if !authed => {
                write_line(&mut w, &format!("{tag} NO Login required"))?;
            }
            "SELECT" | "EXAMINE" => {
                let Some(folder) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD SELECT requires folder"))?;
                    continue;
                };
                let user = current_user(&user);
                msgs = list_messages(entry, user, &folder).unwrap_or_default();
                selected = Some(normalize_f(&folder));
                let exists = msgs.len();
                let unseen = msgs.iter().filter(|m| !has_flag(&m.flags, "Seen")).count();
                let max_uid = msgs.iter().map(|m| m.uid).max().unwrap_or(0);
                write_line(&mut w, "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)")?;
                write_line(&mut w, &format!("* {exists} EXISTS"))?;
                write_line(&mut w, "* 0 RECENT")?;
                write_line(&mut w, "* OK [UIDVALIDITY 1] UIDs valid")?;
                write_line(&mut w, &format!("* OK [UIDNEXT {}] Predicted next UID", max_uid + 1))?;
                if unseen > 0 {
                    write_line(&mut w, &format!("* OK [UNSEEN {}] First unseen", unseen))?;
                }
                let rw = if verb_up == "EXAMINE" { "READ-ONLY" } else { "READ-WRITE" };
                write_line(&mut w, &format!("{tag} OK [{}] SELECT completed", rw))?;
            }
            "CREATE" => {
                let Some(folder) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD CREATE requires folder"))?;
                    continue;
                };
                create_folder(entry, current_user(&user), &folder).unwrap_or_default();
                write_line(&mut w, &format!("{tag} OK CREATE completed"))?;
            }
            "DELETE" => {
                let Some(folder) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD DELETE requires folder"))?;
                    continue;
                };
                if normalize_f(&folder) == "INBOX" {
                    write_line(&mut w, &format!("{tag} NO Cannot delete INBOX"))?;
                    continue;
                }
                delete_folder(entry, current_user(&user), &folder).unwrap_or_default();
                write_line(&mut w, &format!("{tag} OK DELETE completed"))?;
            }
            "RENAME" => {
                let (from, to) = (args.first().and_then(Arg::text), args.get(1).and_then(Arg::text));
                let (Some(from), Some(to)) = (from, to) else {
                    write_line(&mut w, &format!("{tag} BAD RENAME requires 2 folders"))?;
                    continue;
                };
                rename_folder(entry, current_user(&user), &from, &to).unwrap_or_default();
                write_line(&mut w, &format!("{tag} OK RENAME completed"))?;
            }
            "LIST" | "LSUB" => {
                let all = list_folders(entry, current_user(&user)).unwrap_or_default();
                write_line(&mut w, "* LIST (\\HasNoChildren) \"/\" \"INBOX\"")?;
                for folder in all {
                    if folder == "INBOX" {
                        continue;
                    }
                    write_line(&mut w, &format!("* LIST (\\HasNoChildren) \"/\" {}", quote_imap_string(&folder)))?;
                }
                write_line(&mut w, &format!("{tag} OK LIST completed"))?;
            }
            "STATUS" => {
                let Some(folder) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD STATUS requires folder"))?;
                    continue;
                };
                let list = list_messages(entry, current_user(&user), &folder).unwrap_or_default();
                let messages = list.len();
                let unseen = list.iter().filter(|m| !has_flag(&m.flags, "Seen")).count();
                let max_uid = list.iter().map(|m| m.uid).max().unwrap_or(0);
                write_line(
                    &mut w,
                    &format!(
                        "* STATUS {} (MESSAGES {} RECENT 0 UIDNEXT {} UIDVALIDITY 1 UNSEEN {})",
                        quote_imap_string(&normalize_f(folder)),
                        messages,
                        max_uid + 1,
                        unseen
                    ),
                )?;
                write_line(&mut w, &format!("{tag} OK STATUS completed"))?;
            }
            "EXPUNGE" => {
                if let Some(folder) = selected.clone() {
                    expunge(entry, &mut w, current_user(&user), &folder, &mut msgs)?;
                    write_line(&mut w, &format!("{tag} OK EXPUNGE completed"))?;
                } else {
                    write_line(&mut w, &format!("{tag} NO No mailbox selected"))?;
                }
            }
            "CLOSE" => {
                if let Some(folder) = selected.clone() {
                    expunge(entry, &mut w, current_user(&user), &folder, &mut msgs)?;
                    selected = None;
                    msgs.clear();
                    write_line(&mut w, &format!("{tag} OK CLOSE completed"))?;
                } else {
                    write_line(&mut w, &format!("{tag} NO No mailbox selected"))?;
                }
            }
            "UID" => {
                let Some(sub) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD UID requires subcommand"))?;
                    continue;
                };
                let sub_up = sub.to_ascii_uppercase();
                let sub_args = &args[1..];
                let folder = selected.clone().unwrap_or_default();
                match sub_up.as_str() {
                    "FETCH" => {
                        let Some(set) = sub_args.first().and_then(Arg::text) else {
                            write_line(&mut w, &format!("{tag} BAD UID FETCH requires set"))?;
                            continue;
                        };
                        let items = parse_items(&sub_args[1..]);
                        for idx in uid_set_to_indices(&set, &msgs) {
                            if let Some(m) = msgs.get(idx) {
                                emit_fetch(&mut w, entry, current_user(&user), &folder, m, idx + 1, &items)?;
                            }
                        }
                        write_line(&mut w, &format!("{tag} OK UID FETCH completed"))?;
                    }
                    "STORE" => {
                        let Some(set) = sub_args.first().and_then(Arg::text) else {
                            write_line(&mut w, &format!("{tag} BAD UID STORE requires set"))?;
                            continue;
                        };
                        let indices = uid_set_to_indices(&set, &msgs);
                        let (Some(item), Some(val)) = (sub_args.get(1), sub_args.get(2)) else {
                            write_line(&mut w, &format!("{tag} BAD UID STORE requires item and value"))?;
                            continue;
                        };
                        let silent = store_flags(entry, current_user(&user), &folder, &mut msgs, &indices, item, val);
                        if !silent {
                            for idx in &indices {
                                if let Some(m) = msgs.get(*idx) {
                                    emit_flags_only(&mut w, m, idx + 1)?;
                                }
                            }
                        }
                        write_line(&mut w, &format!("{tag} OK UID STORE completed"))?;
                    }
                    "SEARCH" => {
                        let seqs = do_search(entry, current_user(&user), &folder, &msgs, sub_args);
                        let uids: Vec<usize> = seqs
                            .iter()
                            .filter_map(|s| msgs.get(s.saturating_sub(1)).map(|m| m.uid as usize))
                            .collect();
                        write_untagged_seqs(&mut w, &uids)?;
                        write_line(&mut w, &format!("{tag} OK UID SEARCH completed"))?;
                    }
                    "COPY" => {
                        let Some(set) = sub_args.first().and_then(Arg::text) else {
                            write_line(&mut w, &format!("{tag} BAD UID COPY requires set"))?;
                            continue;
                        };
                        let Some(dest) = sub_args.get(1).and_then(Arg::text) else {
                            write_line(&mut w, &format!("{tag} BAD UID COPY requires folder"))?;
                            continue;
                        };
                        let total = copy_messages(entry, current_user(&user), &folder, &dest, &msgs, &uid_set_to_indices(&set, &msgs));
                        write_line(&mut w, &format!("{tag} OK UID COPY completed ({total})"))?;
                    }
                    _ => write_line(&mut w, &format!("{tag} BAD Unknown UID command"))?,
                }
            }
            "FETCH" => {
                let Some(set) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD FETCH requires set"))?;
                    continue;
                };
                let items = parse_items(&args[1..]);
                let folder = selected.clone().unwrap_or_default();
                for idx in seq_set_to_indices(&set, msgs.len()) {
                    if let Some(m) = msgs.get(idx) {
                        emit_fetch(&mut w, entry, current_user(&user), &folder, m, idx + 1, &items)?;
                    }
                }
                write_line(&mut w, &format!("{tag} OK FETCH completed"))?;
            }
            "STORE" => {
                let Some(set) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD STORE requires set"))?;
                    continue;
                };
                let (Some(item), Some(val)) = (args.get(1), args.get(2)) else {
                    write_line(&mut w, &format!("{tag} BAD STORE requires item and value"))?;
                    continue;
                };
                let folder = selected.clone().unwrap_or_default();
                let indices = seq_set_to_indices(&set, msgs.len());
                let silent = store_flags(entry, current_user(&user), &folder, &mut msgs, &indices, item, val);
                if !silent {
                    for idx in &indices {
                        if let Some(m) = msgs.get(*idx) {
                            emit_flags_only(&mut w, m, idx + 1)?;
                        }
                    }
                }
                write_line(&mut w, &format!("{tag} OK STORE completed"))?;
            }
            "SEARCH" => {
                let folder = selected.clone().unwrap_or_default();
                let seqs = do_search(entry, current_user(&user), &folder, &msgs, &args);
                write_untagged_seqs(&mut w, &seqs)?;
                write_line(&mut w, &format!("{tag} OK SEARCH completed"))?;
            }
            "COPY" => {
                let Some(set) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD COPY requires set"))?;
                    continue;
                };
                let Some(dest) = args.get(1).and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD COPY requires folder"))?;
                    continue;
                };
                let folder = selected.clone().unwrap_or_default();
                let total = copy_messages(entry, current_user(&user), &folder, &dest, &msgs, &seq_set_to_indices(&set, msgs.len()));
                write_line(&mut w, &format!("{tag} OK COPY completed ({total})"))?;
            }
            "APPEND" => {
                let Some(folder) = args.first().and_then(Arg::text) else {
                    write_line(&mut w, &format!("{tag} BAD APPEND requires folder"))?;
                    continue;
                };
                let raw = match args.last() {
                    Some(Arg::Literal(data)) => data.clone(),
                    _ => {
                        write_line(&mut w, &format!("{tag} BAD APPEND requires literal"))?;
                        continue;
                    }
                };
                let env = envelope(&raw);
                let meta = meta_json(&env, None);
                match store_message(entry, current_user(&user), &folder, &meta, &raw) {
                    Ok(id) if id >= 0 => write_line(&mut w, &format!("{tag} OK APPEND completed"))?,
                    _ => write_line(&mut w, &format!("{tag} NO APPEND failed"))?,
                }
            }
            "STARTTLS" => write_line(&mut w, &format!("{tag} NO TLS not available"))?,
            _ => write_line(&mut w, &format!("{tag} BAD Command not implemented"))?,
        }
    }
    Ok(())
}

fn current_user(user: &Option<String>) -> &str {
    user.as_deref().unwrap_or("")
}

fn normalize_f(f: impl AsRef<str>) -> String {
    let s = f.as_ref().trim();
    if s.eq_ignore_ascii_case("INBOX") {
        "INBOX".to_string()
    } else {
        s.to_string()
    }
}

// ==================== 参数解析 ====================

/// 判断命令行是否以同步字面量长度标记 `{n}` 结尾。
fn trailing_literal_len(s: &str) -> Option<usize> {
    let t = s.trim_end();
    if !t.ends_with('}') {
        return None;
    }
    let open = t.rfind('{')?;
    let inner = &t[open + 1..t.len() - 1];
    if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    inner.parse().ok()
}

fn tokenize(io: &mut LineIo, s: &str) -> Option<Vec<Arg>> {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            let mut depth = 1;
            let mut inner = String::new();
            i += 1;
            while i < chars.len() && depth > 0 {
                if chars[i] == '(' {
                    depth += 1;
                } else if chars[i] == ')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                if depth > 0 {
                    inner.push(chars[i]);
                }
                i += 1;
            }
            out.push(Arg::List(tokenize(io, &inner)?));
            continue;
        }
        if c == '"' {
            let mut q = String::new();
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 1;
                    if i < chars.len() {
                        q.push(chars[i]);
                    }
                    i += 1;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                q.push(chars[i]);
                i += 1;
            }
            out.push(Arg::Quoted(q));
            continue;
        }
        if c == '{' {
            let mut num = String::new();
            i += 1;
            while i < chars.len() && chars[i] != '}' {
                if !chars[i].is_numeric() {
                    return None;
                }
                num.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            let n: usize = num.parse().ok()?;
            let data = io.read_exact_n(n)?;
            out.push(Arg::Literal(data));
            continue;
        }
        // atom：遇到 [ 则连同方括号内（可含空格/括号）一起取完，如 BODY.PEEK[HEADER.FIELDS (FROM TO)]
        let mut atom = String::new();
        while i < chars.len() {
            let ch = chars[i];
            if ch == '[' {
                let mut depth = 0i32;
                while i < chars.len() {
                    let ch2 = chars[i];
                    atom.push(ch2);
                    if ch2 == '[' {
                        depth += 1;
                    } else if ch2 == ']' {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
                continue;
            }
            if ch.is_whitespace() || ch == '(' || ch == ')' || ch == '"' || ch == '{' || ch == '}' {
                break;
            }
            atom.push(ch);
            i += 1;
        }
        if !atom.is_empty() {
            out.push(Arg::Atom(atom));
        }
    }
    Some(out)
}

// ==================== 序列集合 ====================

/// 展开 `a`, `a:b`, `a:*`, `*` 序列集合 → 值列表（上限 max），升序去重。
pub fn expand_set(set: &str, max: usize) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for part in set.split(',') {
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once(':') {
            let lo = if a.trim() == "*" { max } else { a.trim().parse::<usize>().unwrap_or(0) };
            let hi = if b.trim() == "*" { max } else { b.trim().parse::<usize>().unwrap_or(lo) };
            if lo == 0 || hi == 0 || lo > hi {
                continue;
            }
            for v in lo..=hi.min(max) {
                if v >= 1 {
                    out.push(v);
                }
            }
        } else if part.trim() == "*" {
            if max >= 1 {
                out.push(max);
            }
        } else if let Ok(v) = part.trim().parse::<usize>() {
            if v >= 1 && v <= max {
                out.push(v);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn seq_set_to_indices(set: &str, len: usize) -> Vec<usize> {
    expand_set(set, len).into_iter().map(|v| v - 1).collect()
}

fn uid_set_to_indices(set: &str, msgs: &[MsgMeta]) -> Vec<usize> {
    let max_uid = msgs.iter().map(|m| m.uid).max().unwrap_or(0) as usize;
    let vals = expand_set(set, max_uid);
    let mut out = Vec::new();
    for (idx, m) in msgs.iter().enumerate() {
        if vals.contains(&(m.uid as usize)) {
            out.push(idx);
        }
    }
    out
}

// ==================== FETCH ====================

fn parse_items(args: &[Arg]) -> Vec<String> {
    let mut items = Vec::new();
    let mut push_one = |a: &str| match a.to_ascii_uppercase().as_str() {
        "ALL" => items.extend(["FLAGS", "INTERNALDATE", "RFC822.SIZE", "ENVELOPE"].map(String::from)),
        "FAST" => items.extend(["FLAGS", "INTERNALDATE", "RFC822.SIZE"].map(String::from)),
        "FULL" => items.extend(["FLAGS", "INTERNALDATE", "RFC822.SIZE", "ENVELOPE", "BODYSTRUCTURE"].map(String::from)),
        _ => items.push(a.to_string()),
    };
    for a in args {
        match a {
            Arg::Atom(atom) => push_one(atom),
            Arg::List(inner) => {
                for i in inner {
                    if let Arg::Atom(x) = i {
                        push_one(x);
                    }
                }
            }
            _ => {}
        }
    }
    items
}

fn emit_fetch<W: Write>(w: &mut W, entry: &ServerEntry, user: &str, folder: &str, m: &MsgMeta, seq: usize, items: &[String]) -> Result<()> {
    write!(w, "* {seq} FETCH (")?;
    let mut first = true;
    for item in items {
        let up = item.to_ascii_uppercase();
        if !first {
            write!(w, " ")?;
        }
        first = false;
        if up == "UID" {
            write!(w, "UID {}", m.uid)?;
        } else if up == "FLAGS" {
            write!(w, "FLAGS {}", flags_imap(&m.flags))?;
        } else if up == "RFC822.SIZE" {
            write!(w, "RFC822.SIZE {}", m.size)?;
        } else if up == "INTERNALDATE" {
            write!(w, "INTERNALDATE \"{}\"", imap_internal_date(m.internal_date))?;
        } else if up == "ENVELOPE" {
            write!(w, "ENVELOPE {}", envelope_imap(m))?;
        } else if up == "BODY" || up == "BODYSTRUCTURE" {
            write!(w, "{} {}", up, body_structure(m))?;
        } else if up == "RFC822" {
            write_literal_item(w, "RFC822", entry, user, folder, m, LiteralKind::Raw)?;
        } else if up == "RFC822.HEADER" {
            write_literal_item(w, "RFC822.HEADER", entry, user, folder, m, LiteralKind::Head)?;
        } else if up == "RFC822.TEXT" {
            write_literal_item(w, "RFC822.TEXT", entry, user, folder, m, LiteralKind::Body)?;
        } else if up.starts_with("BODY[") || up.starts_with("BODY.PEEK[") {
            let kind = if up.contains("HEADER") {
                LiteralKind::Head
            } else if up.contains("TEXT") && !up.contains("HEADER") {
                LiteralKind::Body
            } else {
                LiteralKind::Raw
            };
            write_literal_item(w, item, entry, user, folder, m, kind)?;
        }
    }
    write!(w, ")\r\n")?;
    w.flush()
}

#[derive(Clone, Copy)]
enum LiteralKind {
    Raw,
    Head,
    Body,
}

fn write_literal_item<W: Write>(w: &mut W, label: &str, entry: &ServerEntry, user: &str, folder: &str, m: &MsgMeta, kind: LiteralKind) -> Result<()> {
    match get_raw(entry, user, folder, m.id).unwrap_or_default() {
        Some(raw) => {
            let data: Vec<u8> = match kind {
                LiteralKind::Raw => raw,
                LiteralKind::Head => split_head_body(&raw).0.to_vec(),
                LiteralKind::Body => split_head_body(&raw).1.to_vec(),
            };
            write!(w, "{} ", label)?;
            literal_head(w, data.len())?;
            write_raw(w, &data)
        }
        None => write!(w, "{} NIL", label).map_err(Into::into),
    }
}

fn emit_flags_only<W: Write>(w: &mut W, m: &MsgMeta, seq: usize) -> Result<()> {
    write!(w, "* {seq} FETCH (FLAGS {})\r\n", flags_imap(&m.flags))?;
    w.flush()
}

fn flags_imap(flags: &str) -> String {
    let parts: Vec<String> = flags.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        "()".to_string()
    } else {
        format!("({})", parts.join(" "))
    }
}

fn envelope_imap(m: &MsgMeta) -> String {
    let subject = if m.subject.is_empty() { "NIL".to_string() } else { quote_imap_string(&m.subject) };
    let date = if m.date.is_empty() { "NIL".to_string() } else { quote_imap_string(&m.date) };
    let from = addr_list(&m.from);
    let to = addr_list(&m.to);
    let msgid = if m.message_id.is_empty() { "NIL".to_string() } else { quote_imap_string(&m.message_id) };
    format!("({date} {subject} {from} NIL {from} {to} NIL NIL NIL {msgid})")
}

fn addr_list(s: &str) -> String {
    if s.trim().is_empty() {
        return "NIL".to_string();
    }
    let mut out = Vec::new();
    for part in s.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, addr) = if let Some(open) = part.rfind('<') {
            let name = part[..open].trim().trim_matches('"').trim();
            let addr = part[open + 1..].trim_end_matches('>').trim().to_string();
            (if name.is_empty() { None } else { Some(name.to_string()) }, addr)
        } else {
            (None, part.to_string())
        };
        let (local, host) = match addr.rfind('@') {
            Some(i) => (addr[..i].to_string(), addr[i + 1..].to_string()),
            None => (addr.clone(), String::new()),
        };
        let n = name.map(|x| quote_imap_string(&x)).unwrap_or_else(|| "NIL".to_string());
        let l = if local.is_empty() { "NIL".to_string() } else { quote_imap_string(&local) };
        let h = if host.is_empty() { "NIL".to_string() } else { quote_imap_string(&host) };
        out.push(format!("({n} NIL {l} {h})"));
    }
    if out.is_empty() {
        return "NIL".to_string();
    }
    format!("({})", out.join(" "))
}

fn body_structure(m: &MsgMeta) -> String {
    format!("(\"text\" \"plain\" (\"charset\" \"us-ascii\") NIL NIL \"7BIT\" {} NIL)", m.size)
}

// ==================== STORE / EXPUNGE / COPY / SEARCH ====================

fn store_flags(_entry: &ServerEntry, user: &str, folder: &str, msgs: &mut [MsgMeta], indices: &[usize], item: &Arg, val: &Arg) -> bool {
    let item_text = item.text().unwrap_or_default().to_ascii_uppercase();
    let flags = flags_value(val);
    let silent = item_text.ends_with(".SILENT");
    for &idx in indices {
        if let Some(m) = msgs.get_mut(idx) {
            let cur: Vec<String> = m.flags.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            let mut set: HashSet<String> = cur.into_iter().collect();
            if item_text.starts_with("+FLAGS") {
                for f in &flags {
                    set.insert(f.clone());
                }
            } else if item_text.starts_with("-FLAGS") {
                for f in &flags {
                    set.remove(f);
                }
            } else {
                set = flags.iter().cloned().collect();
            }
            let mut v: Vec<String> = set.into_iter().collect();
            v.sort();
            m.flags = v.join(",");
            let _ = set_flags(_entry, user, folder, m.id, &m.flags);
        }
    }
    silent
}

/// 解析标志值：`(\Seen \Deleted)` → ["\\Seen", "\\Deleted"]（保留反斜杠）。
fn flags_value(val: &Arg) -> Vec<String> {
    match val {
        Arg::List(inner) => inner.iter().filter_map(Arg::text).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        Arg::Atom(s) | Arg::Quoted(s) => {
            let s = s.trim();
            if s.starts_with('(') && s.ends_with(')') {
                s[1..s.len() - 1].split_whitespace().map(|t| t.to_string()).collect()
            } else if s.is_empty() {
                Vec::new()
            } else {
                vec![s.to_string()]
            }
        }
        _ => Vec::new(),
    }
}

fn has_flag(flags: &str, flag: &str) -> bool {
    flags.split(',').any(|f| {
        let f = f.trim();
        f == flag || f == format!("\\{flag}")
    })
}

fn expunge<W: Write>(entry: &ServerEntry, w: &mut W, user: &str, folder: &str, msgs: &mut Vec<MsgMeta>) -> Result<()> {
    if !msgs.iter().any(|m| has_flag(&m.flags, "Deleted")) {
        return Ok(());
    }
    let mut seq = 1usize;
    for idx in 0..msgs.len() {
        let id = msgs[idx].id;
        if has_flag(&msgs[idx].flags, "Deleted") {
            let _ = delete_msg(entry, user, folder, id);
            write!(w, "* {seq} EXPUNGE\r\n")?;
            w.flush()?;
        } else {
            seq += 1;
        }
    }
    *msgs = list_messages(entry, user, folder).unwrap_or_default();
    Ok(())
}

fn copy_messages(entry: &ServerEntry, user: &str, from_folder: &str, dest: &str, msgs: &[MsgMeta], indices: &[usize]) -> usize {
    let mut total = 0usize;
    for &idx in indices {
        if let Some(m) = msgs.get(idx) {
            if let Some(raw) = get_raw(entry, user, from_folder, m.id).unwrap_or_default() {
                let env = envelope(&raw);
                let meta = meta_json(&env, Some(m.internal_date));
                if let Ok(id) = store_message(entry, user, dest, &meta, &raw) {
                    if id >= 0 {
                        total += 1;
                    }
                }
            }
        }
    }
    total
}

fn write_untagged_seqs<W: Write>(w: &mut W, seqs: &[usize]) -> Result<()> {
    let joined: Vec<String> = seqs.iter().map(|s| s.to_string()).collect();
    write!(w, "* SEARCH {}\r\n", joined.join(" "))?;
    w.flush()
}

fn do_search(entry: &ServerEntry, user: &str, folder: &str, msgs: &[MsgMeta], args: &[Arg]) -> Vec<usize> {
    let mut pos = 0usize;
    let Some(expr) = parse_search(args, &mut pos) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, m) in msgs.iter().enumerate() {
        if eval_search(entry, user, folder, m, idx + 1, &expr) {
            out.push(idx + 1);
        }
    }
    out
}

enum SearchExpr {
    All,
    Seen,
    Unseen,
    Deleted,
    Undeleted,
    Flagged,
    Unflagged,
    Answered,
    Unanswered,
    Draft,
    Undraft,
    From(String),
    To(String),
    Subject(String),
    Body(String),
    Text(String),
    Header(String, String),
    Since(i64),
    Before(i64),
    SentSince(i64),
    SentBefore(i64),
    UidSet(Vec<usize>),
    SeqSet(Vec<usize>),
    Not(Box<SearchExpr>),
    Or(Box<SearchExpr>, Box<SearchExpr>),
}

fn parse_search(args: &[Arg], pos: &mut usize) -> Option<SearchExpr> {
    let a = args.get(*pos)?.text()?;
    *pos += 1;
    let up = a.to_ascii_uppercase();
    match up.as_str() {
        "ALL" => Some(SearchExpr::All),
        "SEEN" => Some(SearchExpr::Seen),
        "UNSEEN" => Some(SearchExpr::Unseen),
        "DELETED" => Some(SearchExpr::Deleted),
        "UNDELETED" => Some(SearchExpr::Undeleted),
        "FLAGGED" => Some(SearchExpr::Flagged),
        "UNFLAGGED" => Some(SearchExpr::Unflagged),
        "ANSWERED" => Some(SearchExpr::Answered),
        "UNANSWERED" => Some(SearchExpr::Unanswered),
        "DRAFT" => Some(SearchExpr::Draft),
        "UNDRAFT" => Some(SearchExpr::Undraft),
        "KEYWORD" | "UNKEYWORD" => {
            let k = args.get(*pos)?.text()?;
            *pos += 1;
            Some(SearchExpr::Header("x-flag".into(), k))
        }
        "FROM" | "TO" | "SUBJECT" | "BODY" | "TEXT" => {
            let q = args.get(*pos)?.text()?;
            *pos += 1;
            match up.as_str() {
                "FROM" => Some(SearchExpr::From(q)),
                "TO" => Some(SearchExpr::To(q)),
                "SUBJECT" => Some(SearchExpr::Subject(q)),
                "BODY" => Some(SearchExpr::Body(q)),
                _ => Some(SearchExpr::Text(q)),
            }
        }
        "HEADER" => {
            let name = args.get(*pos)?.text()?;
            let val = args.get(*pos + 1)?.text()?;
            *pos += 2;
            Some(SearchExpr::Header(name, val))
        }
        "SINCE" | "BEFORE" | "SENTSINCE" | "SENTBEFORE" => {
            let d = args.get(*pos)?.text()?;
            *pos += 1;
            let secs = parse_imap_date(&d)?;
            match up.as_str() {
                "SINCE" => Some(SearchExpr::Since(secs)),
                "BEFORE" => Some(SearchExpr::Before(secs)),
                "SENTSINCE" => Some(SearchExpr::SentSince(secs)),
                _ => Some(SearchExpr::SentBefore(secs)),
            }
        }
        "UID" => {
            let set = args.get(*pos)?.text()?;
            *pos += 1;
            Some(SearchExpr::UidSet(expand_set(&set, i32::MAX as usize)))
        }
        "NOT" => Some(SearchExpr::Not(Box::new(parse_search(args, pos)?))),
        "OR" => {
            let l = Box::new(parse_search(args, pos)?);
            let r = Box::new(parse_search(args, pos)?);
            Some(SearchExpr::Or(l, r))
        }
        _ => Some(SearchExpr::SeqSet(expand_set(&a, i32::MAX as usize))),
    }
}

fn eval_search(entry: &ServerEntry, user: &str, folder: &str, m: &MsgMeta, seq: usize, expr: &SearchExpr) -> bool {
    match expr {
        SearchExpr::All => true,
        SearchExpr::Seen => has_flag(&m.flags, "Seen"),
        SearchExpr::Unseen => !has_flag(&m.flags, "Seen"),
        SearchExpr::Deleted => has_flag(&m.flags, "Deleted"),
        SearchExpr::Undeleted => !has_flag(&m.flags, "Deleted"),
        SearchExpr::Flagged => has_flag(&m.flags, "Flagged"),
        SearchExpr::Unflagged => !has_flag(&m.flags, "Flagged"),
        SearchExpr::Answered => has_flag(&m.flags, "Answered"),
        SearchExpr::Unanswered => !has_flag(&m.flags, "Answered"),
        SearchExpr::Draft => has_flag(&m.flags, "Draft"),
        SearchExpr::Undraft => !has_flag(&m.flags, "Draft"),
        SearchExpr::From(q) => contains_ci(&m.from, q),
        SearchExpr::To(q) => contains_ci(&m.to, q),
        SearchExpr::Subject(q) => contains_ci(&m.subject, q),
        SearchExpr::Header(name, val) => match get_raw(entry, user, folder, m.id).unwrap_or_default() {
            Some(raw) => {
                let headers = crate::common::parse_headers(&raw);
                headers.iter().any(|(n, v)| n == &name.to_ascii_lowercase() && v.to_lowercase().contains(&val.to_lowercase()))
            }
            None => false,
        },
        SearchExpr::Body(q) | SearchExpr::Text(q) => match get_raw(entry, user, folder, m.id).unwrap_or_default() {
            Some(raw) => String::from_utf8_lossy(&raw).to_lowercase().contains(&q.to_lowercase()),
            None => false,
        },
        SearchExpr::Since(secs) => m.internal_date / 1000 >= *secs,
        SearchExpr::Before(secs) => m.internal_date / 1000 < *secs,
        SearchExpr::SentSince(secs) => parse_email_date(&m.date).unwrap_or(m.internal_date / 1000) >= *secs,
        SearchExpr::SentBefore(secs) => parse_email_date(&m.date).unwrap_or(m.internal_date / 1000) < *secs,
        SearchExpr::UidSet(vals) => vals.contains(&(m.uid as usize)),
        SearchExpr::SeqSet(vals) => vals.contains(&seq),
        SearchExpr::Not(inner) => !eval_search(entry, user, folder, m, seq, inner),
        SearchExpr::Or(l, r) => eval_search(entry, user, folder, m, seq, l) || eval_search(entry, user, folder, m, seq, r),
    }
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// 粗略解析 RFC 2822 Date → epoch 秒。
fn parse_email_date(date: &str) -> Option<i64> {
    let toks: Vec<&str> = date.split_whitespace().collect();
    let idx = toks.iter().position(|t| is_num(t.trim_end_matches(',')))?;
    let day = toks[idx].trim_end_matches(',').parse::<i64>().ok()?;
    let mon = toks.get(idx + 1)?;
    let year = toks.get(idx + 2)?.parse::<i64>().ok()?;
    let base = parse_imap_date(&format!("{day}-{mon}-{year}"))?;
    let time = toks.get(idx + 3).and_then(|t| parse_hms(t)).unwrap_or(0);
    Some(base + time)
}

fn parse_hms(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let sec: i64 = parts[2].parse().ok()?;
    Some(h * 3600 + m * 60 + sec)
}