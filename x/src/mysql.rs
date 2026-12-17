//! A MySQL client: the classic protocol over TCP, caching_sha2_password (with the server's RSA key
//! when it asks for the full sign-in) or mysql_native_password, text queries with values written into
//! the SQL safely. No TLS. The session uses ANSI quotes and `||` for joining text, like the others.

use crate::crypto;
use crate::sqldb::{index_column, map_placeholders, tcp, DbErr, Rows, SqlVal};
use std::io::{Read, Write};
use std::net::TcpStream;

pub struct MyConn {
    s: TcpStream,
    seq: u8,
}

const CLIENT_LONG_PASSWORD: u32 = 0x1;
const CLIENT_FOUND_ROWS: u32 = 0x2;
const CLIENT_LONG_FLAG: u32 = 0x4;
const CLIENT_CONNECT_WITH_DB: u32 = 0x8;
const CLIENT_PROTOCOL_41: u32 = 0x200;
const CLIENT_TRANSACTIONS: u32 = 0x2000;
const CLIENT_SECURE_CONNECTION: u32 = 0x8000;
const CLIENT_MULTI_RESULTS: u32 = 0x20000;
const CLIENT_PLUGIN_AUTH: u32 = 0x80000;
const CLIENT_PLUGIN_AUTH_LENENC: u32 = 0x200000;

fn lenenc_int(b: &[u8], i: &mut usize) -> u64 {
    let f = b[*i];
    *i += 1;
    match f {
        0xfc => {
            let v = u16::from_le_bytes([b[*i], b[*i + 1]]) as u64;
            *i += 2;
            v
        }
        0xfd => {
            let v = u32::from_le_bytes([b[*i], b[*i + 1], b[*i + 2], 0]) as u64;
            *i += 3;
            v
        }
        0xfe => {
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[*i..*i + 8]);
            *i += 8;
            u64::from_le_bytes(a)
        }
        x => x as u64,
    }
}

fn lenenc_bytes<'a>(b: &'a [u8], i: &mut usize) -> &'a [u8] {
    let n = lenenc_int(b, i) as usize;
    let s = &b[*i..*i + n];
    *i += n;
    s
}

fn put_lenenc(out: &mut Vec<u8>, n: usize) {
    if n < 251 {
        out.push(n as u8);
    } else if n < 1 << 16 {
        out.push(0xfc);
        out.extend_from_slice(&(n as u16).to_le_bytes());
    } else if n < 1 << 24 {
        out.push(0xfd);
        out.extend_from_slice(&(n as u32).to_le_bytes()[..3]);
    } else {
        out.push(0xfe);
        out.extend_from_slice(&(n as u64).to_le_bytes());
    }
}

fn xor(a: &[u8], b: &[u8]) -> Vec<u8> {
    a.iter().zip(b.iter()).map(|(x, y)| x ^ y).collect()
}

fn sha2_token(password: &str, nonce: &[u8]) -> Vec<u8> {
    if password.is_empty() {
        return vec![];
    }
    let p1 = crypto::sha256(password.as_bytes());
    let p2 = crypto::sha256(&p1);
    let mut x = p2.to_vec();
    x.extend_from_slice(nonce);
    xor(&p1, &crypto::sha256(&x))
}

fn native_token(password: &str, nonce: &[u8]) -> Vec<u8> {
    if password.is_empty() {
        return vec![];
    }
    let p1 = crypto::sha1(password.as_bytes());
    let p2 = crypto::sha1(&p1);
    let mut x = nonce.to_vec();
    x.extend_from_slice(&p2);
    xor(&p1, &crypto::sha1(&x))
}

fn parse_err(p: &[u8]) -> DbErr {
    let code = u16::from_le_bytes([p[1], p[2]]);
    let mut i = 3;
    if p.get(3) == Some(&b'#') {
        i = 9;
    }
    let message = String::from_utf8_lossy(&p[i.min(p.len())..]).into_owned();
    let mut e = DbErr::new(message.clone());
    if code == 1062 {
        // Duplicate entry '…' for key 'users.uq_users_email'
        let key = message.rsplit("for key '").next().unwrap_or("").trim_end_matches('\'');
        let (table, index) = match key.split_once('.') {
            Some((t, i)) => (Some(t), i),
            None => (None, key),
        };
        e.unique = index_column(index, table).or(Some(String::new()));
    }
    e.busy = matches!(code, 1205 | 1213);
    // the server closed the connection: it was idle too long, or the server is stopping
    if matches!(code, 4031 | 1053) {
        e.lost = true;
        e.unsent = true;
    }
    e
}

/// A value written as a MySQL literal (backslash escapes are on in the session).
fn literal(v: &SqlVal) -> String {
    match v {
        SqlVal::Null => "NULL".into(),
        SqlVal::Integer(n) => n.to_string(),
        SqlVal::Real(f) => {
            if f.is_finite() {
                format!("{:?}", f)
            } else {
                "NULL".into()
            }
        }
        SqlVal::Text(s) => {
            let mut o = String::with_capacity(s.len() + 2);
            o.push('\'');
            for ch in s.chars() {
                match ch {
                    '\0' => o.push_str("\\0"),
                    '\'' => o.push_str("\\'"),
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    '\r' => o.push_str("\\r"),
                    '\x1a' => o.push_str("\\Z"),
                    c => o.push(c),
                }
            }
            o.push('\'');
            o
        }
        SqlVal::Blob(b) => format!("X'{}'", crypto::hex(b)),
    }
}

impl MyConn {
    pub fn connect(host: &str, port: u16, user: &str, password: &str, db: &str) -> Result<MyConn, DbErr> {
        let s = tcp(host, port)?;
        let mut c = MyConn { s, seq: 0 };
        let hs = c.read_packet()?;
        if hs.first() == Some(&0xff) {
            return Err(parse_err(&hs));
        }
        if hs.first() != Some(&10) {
            return Err(DbErr::new("the database doesn't speak MySQL protocol 10"));
        }
        let mut i = 1;
        while i < hs.len() && hs[i] != 0 {
            i += 1;
        }
        i += 1 + 4;
        let mut nonce = hs[i..i + 8].to_vec();
        i += 8 + 1;
        let caps_lo = u16::from_le_bytes([hs[i], hs[i + 1]]) as u32;
        i += 2 + 1 + 2;
        let caps_hi = u16::from_le_bytes([hs[i], hs[i + 1]]) as u32;
        i += 2;
        let server_caps = caps_lo | (caps_hi << 16);
        let auth_len = hs[i] as usize;
        i += 1 + 10;
        let part2 = (auth_len.saturating_sub(8)).max(13);
        let end = (i + part2).min(hs.len());
        nonce.extend_from_slice(&hs[i..end]);
        nonce.truncate(20);
        i = end;
        let mut plugin = String::from("mysql_native_password");
        if server_caps & CLIENT_PLUGIN_AUTH != 0 && i < hs.len() {
            let start = i;
            while i < hs.len() && hs[i] != 0 {
                i += 1;
            }
            plugin = String::from_utf8_lossy(&hs[start..i]).into_owned();
        }
        let token = match plugin.as_str() {
            "caching_sha2_password" => sha2_token(password, &nonce),
            _ => {
                plugin = "mysql_native_password".into();
                native_token(password, &nonce)
            }
        };
        let flags = CLIENT_LONG_PASSWORD
            | CLIENT_FOUND_ROWS
            | CLIENT_LONG_FLAG
            | CLIENT_CONNECT_WITH_DB
            | CLIENT_PROTOCOL_41
            | CLIENT_TRANSACTIONS
            | CLIENT_SECURE_CONNECTION
            | CLIENT_MULTI_RESULTS
            | CLIENT_PLUGIN_AUTH
            | CLIENT_PLUGIN_AUTH_LENENC;
        let mut p = Vec::new();
        p.extend_from_slice(&flags.to_le_bytes());
        p.extend_from_slice(&(16u32 << 20).to_le_bytes());
        p.push(45); // utf8mb4_general_ci
        p.extend_from_slice(&[0u8; 23]);
        p.extend_from_slice(user.as_bytes());
        p.push(0);
        put_lenenc(&mut p, token.len());
        p.extend_from_slice(&token);
        p.extend_from_slice(db.as_bytes());
        p.push(0);
        p.extend_from_slice(plugin.as_bytes());
        p.push(0);
        c.write_packet(&p)?;
        c.finish_auth(password, &mut plugin, &mut nonce)?;
        // the session: ANSI quotes, || joins text, strict writes, utf8mb4, UTC
        c.query(
            "SET NAMES utf8mb4, time_zone = '+00:00', sql_mode = 'ANSI_QUOTES,PIPES_AS_CONCAT,STRICT_TRANS_TABLES,NO_ENGINE_SUBSTITUTION,ERROR_FOR_DIVISION_BY_ZERO'",
            &[],
        )?;
        Ok(c)
    }

    fn finish_auth(&mut self, password: &str, plugin: &mut String, nonce: &mut Vec<u8>) -> Result<(), DbErr> {
        loop {
            let p = self.read_packet()?;
            match p.first() {
                Some(0x00) => return Ok(()),
                Some(0xff) => return Err(parse_err(&p)),
                Some(0xfe) => {
                    // switch to another sign-in method
                    let mut i = 1;
                    while i < p.len() && p[i] != 0 {
                        i += 1;
                    }
                    *plugin = String::from_utf8_lossy(&p[1..i]).into_owned();
                    let mut n = p[(i + 1).min(p.len())..].to_vec();
                    if n.last() == Some(&0) {
                        n.pop();
                    }
                    *nonce = n;
                    let token = match plugin.as_str() {
                        "caching_sha2_password" => sha2_token(password, nonce),
                        "mysql_native_password" => native_token(password, nonce),
                        "mysql_clear_password" => {
                            return Err(DbErr::new("the database wants the password in clear text, which this x won't send without TLS"));
                        }
                        other => return Err(DbErr::new(format!("the database asks for a sign-in this x can't do: {}", other))),
                    };
                    self.write_packet(&token)?;
                }
                Some(0x01) => {
                    let data = &p[1..];
                    match data.first() {
                        Some(3) => {} // fast sign-in worked; OK follows
                        Some(4) => {
                            // full sign-in: ask for the server's public key
                            self.write_packet(&[2])?;
                        }
                        _ if data.starts_with(b"-----BEGIN") => {
                            let pem = String::from_utf8_lossy(data).into_owned();
                            let mut pw = password.as_bytes().to_vec();
                            pw.push(0);
                            let x: Vec<u8> = pw.iter().enumerate().map(|(k, b)| b ^ nonce[k % nonce.len()]).collect();
                            let enc = crypto::rsa_oaep_sha1(&pem, &x).map_err(DbErr::new)?;
                            self.write_packet(&enc)?;
                        }
                        _ => return Err(DbErr::new("the database sent a sign-in step this x doesn't know")),
                    }
                }
                _ => return Err(DbErr::new("the database sent a sign-in reply this x doesn't know")),
            }
        }
    }

    fn read_packet(&mut self) -> Result<Vec<u8>, DbErr> {
        let mut out = Vec::new();
        loop {
            let mut head = [0u8; 4];
            self.s.read_exact(&mut head)?;
            let len = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
            self.seq = head[3].wrapping_add(1);
            let start = out.len();
            out.resize(start + len, 0);
            self.s.read_exact(&mut out[start..])?;
            if len < 0xff_ffff {
                return Ok(out);
            }
        }
    }

    fn write_packet(&mut self, data: &[u8]) -> Result<(), DbErr> {
        let mut out = Vec::with_capacity(data.len() + 8);
        let mut chunks = data.chunks(0xff_ffff).peekable();
        if data.is_empty() {
            out.extend_from_slice(&[0, 0, 0, self.seq]);
            self.seq = self.seq.wrapping_add(1);
        }
        while let Some(c) = chunks.next() {
            let n = c.len() as u32;
            out.extend_from_slice(&n.to_le_bytes()[..3]);
            out.push(self.seq);
            self.seq = self.seq.wrapping_add(1);
            out.extend_from_slice(c);
            if chunks.peek().is_none() && c.len() == 0xff_ffff {
                out.extend_from_slice(&[0, 0, 0, self.seq]);
                self.seq = self.seq.wrapping_add(1);
            }
        }
        self.s.write_all(&out)?;
        Ok(())
    }

    /// One statement with `?` placeholders.
    pub fn query(&mut self, sql: &str, params: &[SqlVal]) -> Result<Rows, DbErr> {
        let (sql, n) = map_placeholders(sql, |i| params.get(i - 1).map(literal).unwrap_or_else(|| "NULL".into()));
        if n != params.len() {
            return Err(DbErr::new(format!("the query has {} placeholders and {} values: {}", n, params.len(), sql)));
        }
        self.seq = 0;
        let mut p = vec![0x03u8];
        p.extend_from_slice(sql.as_bytes());
        self.write_packet(&p)?;
        let first = self.read_packet()?;
        match first.first() {
            Some(0x00) => {
                let mut i = 1;
                let affected = lenenc_int(&first, &mut i);
                let last = lenenc_int(&first, &mut i);
                Ok(Rows { affected, last_id: last as i64, ..Default::default() })
            }
            Some(0xff) => Err(parse_err(&first)),
            Some(0xfb) => Err(DbErr::new("the database asked for a local file")),
            _ => {
                let mut i = 0;
                let n = lenenc_int(&first, &mut i) as usize;
                let mut rows = Rows::default();
                let mut kinds: Vec<(u8, u16)> = Vec::with_capacity(n);
                for _ in 0..n {
                    let c = self.read_packet()?;
                    let mut i = 0;
                    for _ in 0..4 {
                        lenenc_bytes(&c, &mut i);
                    }
                    let name = String::from_utf8_lossy(lenenc_bytes(&c, &mut i)).into_owned();
                    lenenc_bytes(&c, &mut i);
                    lenenc_int(&c, &mut i);
                    let charset = u16::from_le_bytes([c[i], c[i + 1]]);
                    let ty = c[i + 6];
                    rows.cols.push(name);
                    kinds.push((ty, charset));
                }
                // the end of the column list
                let eof = self.read_packet()?;
                if eof.first() == Some(&0xff) {
                    return Err(parse_err(&eof));
                }
                loop {
                    let r = self.read_packet()?;
                    if r.first() == Some(&0xfe) && r.len() < 9 {
                        break;
                    }
                    if r.first() == Some(&0xff) {
                        return Err(parse_err(&r));
                    }
                    let mut i = 0;
                    let mut vals = Vec::with_capacity(n);
                    for k in 0..n {
                        if r[i] == 0xfb {
                            i += 1;
                            vals.push(SqlVal::Null);
                            continue;
                        }
                        let raw = lenenc_bytes(&r, &mut i);
                        let (ty, cs) = kinds[k];
                        let s = || String::from_utf8_lossy(raw).into_owned();
                        vals.push(match ty {
                            1 | 2 | 3 | 8 | 9 | 13 => s().parse::<i64>().map(SqlVal::Integer).unwrap_or_else(|_| SqlVal::Text(s())),
                            4 | 5 => s().parse::<f64>().map(SqlVal::Real).unwrap_or_else(|_| SqlVal::Text(s())),
                            0 | 246 => {
                                let t = s();
                                if t.contains('.') {
                                    t.parse::<f64>().map(SqlVal::Real).unwrap_or(SqlVal::Text(t))
                                } else {
                                    t.parse::<i64>().map(SqlVal::Integer).unwrap_or(SqlVal::Text(t))
                                }
                            }
                            249..=252 | 253 | 254 | 15 if cs == 63 => SqlVal::Blob(raw.to_vec()),
                            _ => SqlVal::Text(s()),
                        });
                    }
                    rows.rows.push(vals);
                }
                Ok(rows)
            }
        }
    }
}

impl MyConn {
    /// Whether the server has closed the connection while it was idle: anything it sends unasked
    /// is the error it gives before closing. Looks without waiting.
    pub fn closed(&self) -> bool {
        if self.s.set_nonblocking(true).is_err() {
            return true;
        }
        let mut b = [0u8; 1];
        let r = self.s.peek(&mut b);
        let _ = self.s.set_nonblocking(false);
        match r {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
        }
    }

    /// Whether the connection still works.
    pub fn ping(&mut self) -> bool {
        self.seq = 0;
        if self.write_packet(&[0x0e]).is_err() {
            return false;
        }
        let _ = self.s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let ok = matches!(self.read_packet(), Ok(p) if p.first() == Some(&0));
        let _ = self.s.set_read_timeout(None);
        ok
    }
}

impl Drop for MyConn {
    fn drop(&mut self) {
        self.seq = 0;
        let _ = self.write_packet(&[0x01]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals() {
        assert_eq!(literal(&SqlVal::Text("it's \\ \"x\"\n".into())), "'it\\'s \\\\ \\\"x\\\"\\n'");
        assert_eq!(literal(&SqlVal::Integer(-5)), "-5");
        assert_eq!(literal(&SqlVal::Blob(vec![1, 255])), "X'01ff'");
        assert_eq!(literal(&SqlVal::Null), "NULL");
    }
}
