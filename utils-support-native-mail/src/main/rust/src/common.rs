//! 通用工具：行读写、地址解析、RFC822 信封解析、IMAP 日期格式。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{SystemTime, UNIX_EPOCH};

/// 行读取器：统一缓冲，供 SMTP DATA / IMAP 字面量读取复用。
pub struct LineIo {
    stream: TcpStream,
    buf: Vec<u8>,
    pos: usize,
}

impl LineIo {
    pub fn new(stream: TcpStream) -> Self {
        LineIo { stream, buf: Vec::with_capacity(2048), pos: 0 }
    }

    /// 追加读取到缓冲；EOF 且无新字节返回 0，IO 错误返回 None。
    fn read_more(&mut self) -> Option<usize> {
        let mut chunk = [0u8; 8192];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    if std::env::var_os("RUST_MAIL_TRACE").is_some() {
                        eprintln!("[rust_mail][io] read_more Ok(0) EOF");
                    }
                    return Some(0);
                }
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Some(n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    if std::env::var_os("RUST_MAIL_TRACE").is_some() {
                        eprintln!("[rust_mail][io] read_more Err kind={:?} msg={}", e.kind(), e);
                    }
                    return None;
                }
            }
        }
    }

    fn compact_if_needed(&mut self) {
        if self.pos > 64 * 1024 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
    }

    /// 低层：扫描自 pos 起第一个行尾（\r\n 或行尾 \r / 缓冲末尾），返回该行字节（不含行尾）与是否命中完整行尾。
    fn next_line_bytes(&mut self) -> Option<(Vec<u8>, bool)> {
        loop {
            let rest = &self.buf[self.pos..];
            for i in 0..rest.len() {
                if rest[i] == b'\n' {
                    let mut line = rest[..i].to_vec();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    self.pos += i + 1;
                    self.compact_if_needed();
                    return Some((line, true));
                }
            }
            // 片段可能以 \r 结尾但 \n 未到：先推进一点点避免死循环
            let n = self.read_more()?;
            if n == 0 {
                // 末尾残留（无 \n）
                if self.pos < self.buf.len() {
                    let mut line = self.buf[self.pos..].to_vec();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    let done = self.buf.len();
                    self.pos = done;
                    return Some((line, true));
                }
                return None;
            }
        }
    }

    /// 读一行（去掉 CRLF/ LF）。返回 None 表示连接关闭。
    pub fn read_line(&mut self) -> Option<String> {
        let (bytes, _) = self.next_line_bytes()?;
        Some(String::from_utf8_lossy(&bytes).to_string())
    }

    /// 精确读取 n 字节（IMAP 字面量）。
    pub fn read_exact_n(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            if self.pos < self.buf.len() {
                let take = (n - out.len()).min(self.buf.len() - self.pos);
                out.extend_from_slice(&self.buf[self.pos..self.pos + take]);
                self.pos += take;
                self.compact_if_needed();
                continue;
            }
            let got = self.read_more()?;
            if got == 0 {
                return None;
            }
        }
        Some(out)
    }

    /// SMTP DATA：读完整报文，处理 dot-stuffing，遇到独立 `.` 行结束。
    /// 上限 max 字节；超过返回 Err(true)（过大）。
    pub fn read_data(&mut self, max: usize) -> Result<Vec<u8>, bool> {
        let mut out = Vec::with_capacity(4096);
        loop {
            let Some((line, done)) = self.next_line_bytes() else { return Err(false) };
            if line == b"." {
                return Ok(out);
            }
            if line.len() > 0 && line[0] == b'.' {
                out.extend_from_slice(&line[1..]);
            } else {
                out.extend_from_slice(&line);
            }
            out.push(b'\n');
            out.push(b'\r');
            if out.len() > max {
                return Err(true);
            }
            if !done {
                // 行尾未完整（无换行直接 EOF）——按结束处理
                return Ok(out);
            }
        }
    }
}

/// 写一行（CRLF 结尾）。
pub fn write_line<W: Write>(w: &mut W, s: &str) -> std::io::Result<()> {
    w.write_all(s.as_bytes())?;
    w.write_all(b"\r\n")?;
    w.flush()
}

/// 写原始字节。
pub fn write_raw<W: Write>(w: &mut W, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}

/// 现在的 epoch 毫秒。
pub fn now_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// 取邮件地址的 local-part（@ 之前小写），支持带 <> 的形式。
pub fn local_part(addr: &str) -> Option<String> {
    let a = addr.trim();
    let a = if a.starts_with('<') { a.trim_start_matches('<').trim_end_matches('>') } else { a };
    let at = a.find('@')?;
    let lp = &a[..at];
    let lp = lp.trim();
    if lp.is_empty() {
        return None;
    }
    Some(lp.to_lowercase())
}

/// 邮件信封摘要。
#[derive(Debug, Clone, Default)]
pub struct Envelope {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub message_id: String,
}

/// 解析 RFC822 头部（到空行截止）。
pub fn parse_headers(raw: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut current: Option<(String, String)> = None;
    for raw_line in raw.split(|&b| b == b'\n') {
        let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if line.is_empty() {
            break;
        }
        if (line[0] == b' ' || line[0] == b'\t') && current.is_some() {
            if let Some((_, v)) = current.as_mut() {
                v.push(' ');
                v.push_str(&String::from_utf8_lossy(line).trim_start());
            }
            continue;
        }
        if let Some(colon) = line.iter().position(|&b| b == b':') {
            let name = String::from_utf8_lossy(&line[..colon]).trim().to_lowercase();
            let value = String::from_utf8_lossy(&line[colon + 1..]).trim().to_string();
            if let Some(last) = current.take() {
                out.push(last);
            }
            current = Some((name, value));
        } else if let Some(last) = current.take() {
            out.push(last);
        }
    }
    if let Some(last) = current.take() {
        out.push(last);
    }
    out
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<String> {
    headers.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.clone())
}

/// 从原始报文解析信封摘要。
pub fn envelope(raw: &[u8]) -> Envelope {
    let headers = parse_headers(raw);
    Envelope {
        subject: header(&headers, "subject").unwrap_or_default(),
        from: header(&headers, "from").unwrap_or_default(),
        to: header(&headers, "to").unwrap_or_default(),
        cc: header(&headers, "cc").unwrap_or_default(),
        date: header(&headers, "date").unwrap_or_default(),
        message_id: header(&headers, "message-id").unwrap_or_default(),
    }
}

/// 构造发送给 Java storeMessage 的 metaJson。
pub fn meta_json(env: &Envelope, internal_date_millis: Option<i64>) -> String {
    let idate = internal_date_millis.unwrap_or_else(now_millis);
    let s = |v: &String| serde_json::to_string(v).unwrap_or_else(|_| "\"\"".into());
    format!(
        "{{\"subject\":{},\"from\":{},\"to\":{},\"cc\":{},\"date\":{},\"messageId\":{},\"internalDate\":{}}}",
        s(&env.subject), s(&env.from), s(&env.to), s(&env.cc), s(&env.date), s(&env.message_id), idate
    )
}

/// IMAP 内部日期格式：`d-MMM-yyyy HH:mm:ss +0000`。
pub fn imap_internal_date(millis: i64) -> String {
    let secs = millis / 1000;
    let days = secs / 86400;
    let rem = secs % 86400;
    let (hh, mi, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, m, d) = civil_from_days(days);
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    format!("{d:02}-{month}-{y} {hh:02}:{mi:02}:{ss:02} +0000")
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as i64, d as i64)
}

/// 解析 "d-MMM-yyyy"（IMAP 日期）为 epoch 秒。
pub fn parse_imap_date(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let day: i64 = parts[0].parse().ok()?;
    let month = match parts[1].to_ascii_lowercase().as_str() {
        "jan" => 1, "feb" => 2, "mar" => 3, "apr" => 4, "may" => 5, "jun" => 6,
        "jul" => 7, "aug" => 8, "sep" => 9, "oct" => 10, "nov" => 11, "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[2].parse().ok()?;
    Some(days_from_civil(year, month, day) * 86400)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// IMAP 字面量响应头：`{size}\r\n`。
pub fn literal_head(w: &mut impl Write, size: usize) -> std::io::Result<()> {
    write!(w, "{{{}}}\r\n", size)?;
    w.flush()
}

/// IMAP 字符串值。
pub fn quote_imap_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// 是否全数字。
pub fn is_num(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Base64 解码（标准字母表，容忍换行/空白）。
pub fn b64decode(s: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 256] = &{
        let mut t = [255u8; 256];
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut i = 0usize;
        while i < alphabet.len() {
            t[alphabet[i] as usize] = i as u8;
            i += 1;
        }
        t
    };
    let clean: Vec<u8> = s.bytes().filter(|&b| b != b'\n' && b != b'\r' && b != b' ' && b != b'\t').collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    let mut i = 0usize;
    while i < clean.len() {
        let a = TABLE[clean[i] as usize] as u32;
        if a == 255 { return None; }
        let b = if i + 1 < clean.len() { TABLE[clean[i + 1] as usize] as u32 } else { 0 };
        let c = if i + 2 < clean.len() { TABLE[clean[i + 2] as usize] as u32 } else { 0 };
        let d = if i + 3 < clean.len() { TABLE[clean[i + 3] as usize] as u32 } else { 0 };
        if ((i + 1) < clean.len() && b == 255) || ((i + 2) < clean.len() && c == 255) || ((i + 3) < clean.len() && d == 255) {
            // 允许末尾 = (对应的 255 只在 6 位全 0 场景；此处按宽松处理)
        }
        let n = (a << 18) | (b.min(63) << 12) | (c.min(63) << 6) | d.min(63);
        out.push((n >> 16) as u8);
        if i + 2 < clean.len() && clean[i + 2] != b'=' {
            out.push((n >> 8) as u8);
        }
        if i + 3 < clean.len() && clean[i + 3] != b'=' {
            out.push(n as u8);
        }
        i += 4;
    }
    Some(out)
}

/// 把 RFC822 报文切出头部区（到空行）。
pub fn split_head_body(raw: &[u8]) -> (&[u8], &[u8]) {
    for i in 0..raw.len() {
        if raw[i] == b'\n' {
            // 检查是否空行
            if raw[i + 1..].is_empty() || raw[i + 1] == b'\n' || (raw[i + 1] == b'\r' && raw.get(i + 2) == Some(&b'\n')) {
                let head_end = i + 1;
                let body_start = if raw.get(i + 1) == Some(&b'\r') && raw.get(i + 2) == Some(&b'\n') { i + 3 } else { i + 2 };
                return (&raw[..head_end], &raw[body_start.min(raw.len())..]);
            }
        }
    }
    (raw, &[][..])
}
