//! A PostgreSQL client: protocol 3.0 over TCP, SCRAM-SHA-256, MD5 or plain password sign-in,
//! queries through the extended protocol with text values. No TLS.

use crate::crypto;
use crate::sqldb::{index_column, map_placeholders, tcp, DbErr, Rows, SqlVal};
use base64::Engine;
use std::io::{Read, Write};
use std::net::TcpStream;

pub struct PgConn {
    s: TcpStream,
}

fn put_i32(b: &mut Vec<u8>, v: i32) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn put_i16(b: &mut Vec<u8>, v: i16) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn cstr(b: &mut Vec<u8>, s: &str) {
    b.extend_from_slice(s.as_bytes());
    b.push(0);
}

fn msg(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
    out.push(tag);
    put_i32(out, body.len() as i32 + 4);
    out.extend_from_slice(body);
}

fn be32(b: &[u8]) -> i32 {
    i32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn be16(b: &[u8]) -> i16 {
    i16::from_be_bytes([b[0], b[1]])
}

/// Reads a NUL-terminated string at `*i`.
fn read_cstr(b: &[u8], i: &mut usize) -> String {
    let start = *i;
    while *i < b.len() && b[*i] != 0 {
        *i += 1;
    }
    let s = String::from_utf8_lossy(&b[start..*i]).into_owned();
    *i += 1;
    s
}

fn parse_error(b: &[u8]) -> DbErr {
    let mut i = 0;
    let (mut code, mut message, mut detail, mut constraint, mut table) = (String::new(), String::new(), String::new(), String::new(), String::new());
    while i < b.len() && b[i] != 0 {
        let t = b[i];
        i += 1;
        let v = read_cstr(b, &mut i);
        match t {
            b'C' => code = v,
            b'M' => message = v,
            b'D' => detail = v,
            b'n' => constraint = v,
            b't' => table = v,
            _ => {}
        }
    }
    let mut e = DbErr::new(if detail.is_empty() { message.clone() } else { format!("{} ({})", message, detail) });
    if code == "23505" {
        e.unique = index_column(&constraint, if table.is_empty() { None } else { Some(&table) }).or(Some(String::new()));
    }
    e.busy = matches!(code.as_str(), "40001" | "40P01" | "55P03");
    // the server is closing the connection (shut down, or the session ended by an admin): what
    // was sent is not done
    if code.starts_with("57P") {
        e.lost = true;
        e.unsent = true;
    }
    e
}

/// The type OID a value is sent as: whole numbers as int8, numbers as float8, bytes as bytea; text
/// and null take the type the query gives them.
fn oid(v: &SqlVal) -> i32 {
    match v {
        SqlVal::Integer(_) => 20,
        SqlVal::Real(_) => 701,
        SqlVal::Blob(_) => 17,
        _ => 0,
    }
}

fn text_of(v: &SqlVal) -> Option<Vec<u8>> {
    match v {
        SqlVal::Null => None,
        SqlVal::Integer(n) => Some(n.to_string().into_bytes()),
        SqlVal::Real(f) => Some(
            if f.is_nan() {
                "NaN".to_string()
            } else if f.is_infinite() {
                if *f > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() }
            } else {
                format!("{}", f)
            }
            .into_bytes(),
        ),
        SqlVal::Text(s) => Some(s.clone().into_bytes()),
        SqlVal::Blob(b) => Some(format!("\\x{}", crypto::hex(b)).into_bytes()),
    }
}

fn value_of(oid: i32, raw: &[u8]) -> SqlVal {
    let s = || String::from_utf8_lossy(raw).into_owned();
    match oid {
        16 => SqlVal::Integer(if raw.first() == Some(&b't') { 1 } else { 0 }),
        20 | 21 | 23 | 26 => s().parse::<i64>().map(SqlVal::Integer).unwrap_or_else(|_| SqlVal::Text(s())),
        700 | 701 => s().parse::<f64>().map(SqlVal::Real).unwrap_or_else(|_| SqlVal::Text(s())),
        1700 => {
            let t = s();
            if t.contains(['.', 'e', 'E']) {
                t.parse::<f64>().map(SqlVal::Real).unwrap_or(SqlVal::Text(t))
            } else {
                t.parse::<i64>().map(SqlVal::Integer).or_else(|_| t.parse::<f64>().map(SqlVal::Real)).unwrap_or(SqlVal::Text(t))
            }
        }
        17 => {
            let t = s();
            let h = t.trim_start_matches("\\x");
            let bytes: Vec<u8> = (0..h.len() / 2).filter_map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()).collect();
            SqlVal::Blob(bytes)
        }
        _ => SqlVal::Text(s()),
    }
}

impl PgConn {
    pub fn connect(host: &str, port: u16, user: &str, password: &str, db: &str) -> Result<PgConn, DbErr> {
        let s = tcp(host, port)?;
        let mut c = PgConn { s };
        let mut body = Vec::new();
        put_i32(&mut body, 196608);
        for (k, v) in [("user", user), ("database", db), ("client_encoding", "UTF8"), ("DateStyle", "ISO"), ("application_name", "x")] {
            cstr(&mut body, k);
            cstr(&mut body, v);
        }
        body.push(0);
        let mut m = Vec::new();
        put_i32(&mut m, body.len() as i32 + 4);
        m.extend(body);
        c.s.write_all(&m)?;
        // sign-in
        let mut bare = String::new();
        let mut cnonce = String::new();
        let mut expect_sig: Vec<u8> = Vec::new();
        loop {
            let (t, b) = c.read_msg()?;
            match t {
                b'R' => {
                    let code = be32(&b[0..4]);
                    match code {
                        0 => {}
                        3 => {
                            let mut p = Vec::new();
                            cstr(&mut p, password);
                            c.send(b'p', &p)?;
                        }
                        5 => {
                            let inner = crypto::hex(&crypto::md5(format!("{}{}", password, user).as_bytes()));
                            let mut x = inner.into_bytes();
                            x.extend_from_slice(&b[4..8]);
                            let mut p = Vec::new();
                            cstr(&mut p, &format!("md5{}", crypto::hex(&crypto::md5(&x))));
                            c.send(b'p', &p)?;
                        }
                        10 => {
                            let mut i = 4;
                            let mut mechs = Vec::new();
                            while i < b.len() && b[i] != 0 {
                                mechs.push(read_cstr(&b, &mut i));
                            }
                            if !mechs.iter().any(|m| m == "SCRAM-SHA-256") {
                                return Err(DbErr::new(format!("the database asks for a sign-in this x can't do: {}", mechs.join(", "))));
                            }
                            cnonce = base64::engine::general_purpose::STANDARD.encode(crypto::random_bytes(18));
                            bare = format!("n=,r={}", cnonce);
                            let first = format!("n,,{}", bare);
                            let mut p = Vec::new();
                            cstr(&mut p, "SCRAM-SHA-256");
                            put_i32(&mut p, first.len() as i32);
                            p.extend_from_slice(first.as_bytes());
                            c.send(b'p', &p)?;
                        }
                        11 => {
                            let sf = String::from_utf8_lossy(&b[4..]).into_owned();
                            let get = |k: &str| sf.split(',').find_map(|kv| kv.strip_prefix(&format!("{}=", k))).unwrap_or("").to_string();
                            let (r, salt, iters) = (get("r"), get("s"), get("i").parse::<u32>().unwrap_or(4096));
                            if !r.starts_with(&cnonce) {
                                return Err(DbErr::new("the database's sign-in reply doesn't match"));
                            }
                            let salt = base64::engine::general_purpose::STANDARD.decode(salt.as_bytes()).map_err(|_| DbErr::new("bad SCRAM salt"))?;
                            let salted = crypto::pbkdf2_sha256(password.as_bytes(), &salt, iters);
                            let client_key = crypto::hmac_sha256(&salted, b"Client Key");
                            let stored = crypto::sha256(&client_key);
                            let without = format!("c=biws,r={}", r);
                            let auth = format!("{},{},{}", bare, sf, without);
                            let sig = crypto::hmac_sha256(&stored, auth.as_bytes());
                            let proof: Vec<u8> = client_key.iter().zip(sig.iter()).map(|(a, b)| a ^ b).collect();
                            let server_key = crypto::hmac_sha256(&salted, b"Server Key");
                            expect_sig = crypto::hmac_sha256(&server_key, auth.as_bytes()).to_vec();
                            let fin = format!("{},p={}", without, base64::engine::general_purpose::STANDARD.encode(proof));
                            c.send(b'p', fin.as_bytes())?;
                        }
                        12 => {
                            let sf = String::from_utf8_lossy(&b[4..]).into_owned();
                            let v = sf.split(',').find_map(|kv| kv.strip_prefix("v=")).unwrap_or("");
                            let got = base64::engine::general_purpose::STANDARD.decode(v.as_bytes()).unwrap_or_default();
                            if got != expect_sig {
                                return Err(DbErr::new("the database's sign-in signature is wrong"));
                            }
                        }
                        _ => return Err(DbErr::new(format!("the database asks for a sign-in this x can't do (method {})", code))),
                    }
                }
                b'E' => return Err(parse_error(&b)),
                b'Z' => return Ok(c),
                _ => {}
            }
        }
    }

    fn send(&mut self, tag: u8, body: &[u8]) -> Result<(), DbErr> {
        let mut out = Vec::new();
        msg(&mut out, tag, body);
        self.s.write_all(&out)?;
        Ok(())
    }

    fn read_msg(&mut self) -> Result<(u8, Vec<u8>), DbErr> {
        let mut head = [0u8; 5];
        self.s.read_exact(&mut head)?;
        let len = be32(&head[1..5]) as usize;
        let mut body = vec![0u8; len.saturating_sub(4)];
        self.s.read_exact(&mut body)?;
        Ok((head[0], body))
    }

    /// One statement with `?` placeholders.
    pub fn query(&mut self, sql: &str, params: &[SqlVal]) -> Result<Rows, DbErr> {
        let (sql, n) = map_placeholders(sql, |i| format!("${}", i));
        if n != params.len() {
            return Err(DbErr::new(format!("the query has {} placeholders and {} values: {}", n, params.len(), sql)));
        }
        let mut out = Vec::new();
        let mut b = Vec::new();
        cstr(&mut b, "");
        cstr(&mut b, &sql);
        put_i16(&mut b, params.len() as i16);
        for p in params {
            put_i32(&mut b, oid(p));
        }
        msg(&mut out, b'P', &b);
        let mut b = Vec::new();
        cstr(&mut b, "");
        cstr(&mut b, "");
        put_i16(&mut b, 0);
        put_i16(&mut b, params.len() as i16);
        for p in params {
            match text_of(p) {
                None => put_i32(&mut b, -1),
                Some(t) => {
                    put_i32(&mut b, t.len() as i32);
                    b.extend(t);
                }
            }
        }
        put_i16(&mut b, 0);
        msg(&mut out, b'B', &b);
        msg(&mut out, b'D', &[b'P', 0]);
        let mut b = Vec::new();
        cstr(&mut b, "");
        put_i32(&mut b, 0);
        msg(&mut out, b'E', &b);
        msg(&mut out, b'S', &[]);
        self.s.write_all(&out)?;
        self.read_result()
    }

    fn read_result(&mut self) -> Result<Rows, DbErr> {
        let mut rows = Rows::default();
        let mut types: Vec<i32> = Vec::new();
        let mut error: Option<DbErr> = None;
        loop {
            // a server that closes the connection says why first
            let (t, b) = match self.read_msg() {
                Ok(m) => m,
                Err(e) => return Err(error.unwrap_or_else(|| e.into())),
            };
            match t {
                b'T' => {
                    let n = be16(&b[0..2]) as usize;
                    let mut i = 2;
                    rows.cols.clear();
                    types.clear();
                    for _ in 0..n {
                        let name = read_cstr(&b, &mut i);
                        let ty = be32(&b[i + 6..i + 10]);
                        i += 18;
                        rows.cols.push(name);
                        types.push(ty);
                    }
                }
                b'D' => {
                    let n = be16(&b[0..2]) as usize;
                    let mut i = 2;
                    let mut vals = Vec::with_capacity(n);
                    for k in 0..n {
                        let len = be32(&b[i..i + 4]);
                        i += 4;
                        if len < 0 {
                            vals.push(SqlVal::Null);
                        } else {
                            let raw = &b[i..i + len as usize];
                            i += len as usize;
                            vals.push(value_of(*types.get(k).unwrap_or(&25), raw));
                        }
                    }
                    rows.rows.push(vals);
                }
                b'C' => {
                    let tag = String::from_utf8_lossy(&b).trim_end_matches('\0').to_string();
                    if let Some(n) = tag.rsplit(' ').next().and_then(|x| x.parse::<u64>().ok()) {
                        rows.affected = n;
                    }
                }
                b'E' => error = Some(parse_error(&b)),
                b'Z' => break,
                _ => {}
            }
        }
        match error {
            Some(e) => Err(e),
            None => Ok(rows),
        }
    }

    /// Whether the server has closed the connection while it was idle: it sends an error first,
    /// then closes. Looks without waiting.
    pub fn closed(&self) -> bool {
        if self.s.set_nonblocking(true).is_err() {
            return true;
        }
        let mut b = [0u8; 1];
        let r = self.s.peek(&mut b);
        let _ = self.s.set_nonblocking(false);
        match r {
            Ok(0) => true,
            Ok(_) => b[0] == b'E',
            Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
        }
    }

    /// Whether the connection still works.
    pub fn ping(&mut self) -> bool {
        if self.send(b'S', &[]).is_err() {
            return false;
        }
        let _ = self.s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let ok = loop {
            match self.read_msg() {
                Ok((b'Z', _)) => break true,
                Ok((b'E', _)) => break false,
                Ok(_) => continue,
                Err(_) => break false,
            }
        };
        let _ = self.s.set_read_timeout(None);
        ok
    }

    /// Statements without values, several at once.
    pub fn simple(&mut self, sql: &str) -> Result<(), DbErr> {
        let mut b = Vec::new();
        cstr(&mut b, sql);
        self.send(b'Q', &b)?;
        self.read_result().map(|_| ())
    }
}

impl Drop for PgConn {
    fn drop(&mut self) {
        let _ = self.send(b'X', &[]);
    }
}
