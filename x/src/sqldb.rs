//! One connection type for the three databases X stores data in: SQLite (a file), PostgreSQL and
//! MySQL (over their own wire protocols, in pg.rs and mysql.rs). The data model is the same in all
//! three: times and dates are ISO text, bools are 0/1, ids are integers or ULID text.

use std::cell::{Cell, RefCell};

pub type SqlVal = rusqlite::types::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialect {
    Lite,
    Pg,
    My,
}

#[derive(Debug, Clone, Default)]
pub struct DbErr {
    pub msg: String,
    /// The column of the unique index a write broke.
    pub unique: Option<String>,
    /// A lock or deadlock: the same statement may work if tried again.
    pub busy: bool,
    /// The connection is gone.
    pub lost: bool,
    /// ... and the server said so before running the statement, which can be sent again.
    pub unsent: bool,
}

impl std::fmt::Display for DbErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl DbErr {
    pub fn new(msg: impl Into<String>) -> DbErr {
        DbErr { msg: msg.into(), ..Default::default() }
    }
}

impl From<std::io::Error> for DbErr {
    fn from(e: std::io::Error) -> DbErr {
        DbErr { lost: true, ..DbErr::new(format!("the database connection failed: {}", e)) }
    }
}

#[derive(Debug, Default)]
pub struct Rows {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<SqlVal>>,
    pub affected: u64,
    pub last_id: i64,
}

enum Inner {
    Lite(rusqlite::Connection),
    Pg(RefCell<crate::pg::PgConn>),
    My(RefCell<crate::mysql::MyConn>),
}

pub struct Db {
    pub dialect: Dialect,
    inner: Inner,
    /// Open transactions: the first is BEGIN, the rest savepoints.
    depth: Cell<u32>,
    /// The tables written to, when kept (tests empty only those).
    touched: RefCell<Option<std::collections::BTreeSet<String>>>,
    /// A server's address, to connect again.
    url: Option<String>,
    /// The connection was lost: connect again before the next statement.
    broken: Cell<bool>,
    /// When the connection was last used: one idle for long is checked first.
    last: Cell<Option<std::time::Instant>>,
}

/// The parts of `postgres://user:password@host:5432/name` or `mysql://...`.
#[derive(Debug, PartialEq)]
pub struct DbUrl {
    pub dialect: Dialect,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub name: String,
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn is_url(s: &str) -> bool {
    s.starts_with("postgres://") || s.starts_with("postgresql://") || s.starts_with("mysql://")
}

pub fn parse_url(u: &str) -> Result<DbUrl, String> {
    let (scheme, rest) = u.split_once("://").ok_or("a database URL looks like postgres://user:password@host:5432/name")?;
    let dialect = match scheme {
        "postgres" | "postgresql" => Dialect::Pg,
        "mysql" => Dialect::My,
        _ => return Err(format!("unknown database '{}' (postgres or mysql)", scheme)),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    for kv in query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        if (k == "sslmode" && !matches!(v, "disable" | "allow" | "prefer")) || (k == "ssl-mode" && !v.eq_ignore_ascii_case("disabled")) {
            return Err("this x can't use TLS for the database: connect to it on the same machine or through an SSH tunnel".into());
        }
    }
    let (auth, hostpart) = match rest.rsplit_once('@') {
        Some((a, h)) => (a, h),
        None => ("", rest),
    };
    let (user, password) = match auth.split_once(':') {
        Some((u, p)) => (pct_decode(u), pct_decode(p)),
        None => (pct_decode(auth), String::new()),
    };
    let (hostport, name) = match hostpart.split_once('/') {
        Some((h, n)) => (h, pct_decode(n)),
        None => (hostpart, String::new()),
    };
    let default_port = if dialect == Dialect::Pg { 5432 } else { 3306 };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.contains('[') => (h.to_string(), p.parse::<u16>().map_err(|_| format!("'{}' is not a port", p))?),
        _ => (hostport.to_string(), default_port),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let host = if host.is_empty() { "localhost".to_string() } else { host };
    if name.is_empty() {
        return Err("the database URL needs a database name at the end: .../name".into());
    }
    Ok(DbUrl { dialect, host, port, user, password, name })
}

/// A database to print: a URL without its password.
pub fn show_target(t: &str) -> String {
    match parse_url(t) {
        Ok(u) => format!("{}://{}@{}:{}/{}", if u.dialect == Dialect::Pg { "postgres" } else { "mysql" }, u.user, u.host, u.port, u.name),
        Err(_) if is_url(t) => "(a database URL)".into(),
        Err(_) => t.to_string(),
    }
}

pub fn tcp(host: &str, port: u16) -> Result<std::net::TcpStream, DbErr> {
    use std::net::ToSocketAddrs;
    let addrs: Vec<_> = (host, port).to_socket_addrs().map_err(|e| DbErr::new(format!("can't find the database host {}: {}", host, e)))?.collect();
    let mut last = None;
    for a in addrs {
        match std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(10)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(DbErr::new(format!(
        "can't connect to the database at {}:{}: {}",
        host,
        port,
        last.map(|e| e.to_string()).unwrap_or_else(|| "no address".into())
    )))
}

fn lite_err(e: rusqlite::Error) -> DbErr {
    let msg = e.to_string();
    let unique = msg.strip_prefix("UNIQUE constraint failed: ").map(|rest| rest.split(',').next().unwrap_or("").split('.').nth(1).unwrap_or("").trim().to_string());
    let busy = matches!(&e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DatabaseBusy || f.code == rusqlite::ErrorCode::DatabaseLocked);
    DbErr { msg, unique, busy, ..Default::default() }
}

/// The column in an index name X made: `uq_users_email` on table users → `email`.
pub fn index_column(index: &str, table: Option<&str>) -> Option<String> {
    let rest = index.strip_prefix("uq_")?;
    match table {
        Some(t) => rest.strip_prefix(&format!("{}_", t)).map(|s| s.to_string()),
        None => Some(rest.to_string()),
    }
}

impl Db {
    pub fn lite(c: rusqlite::Connection) -> Db {
        Db { dialect: Dialect::Lite, inner: Inner::Lite(c), depth: Cell::new(0), touched: RefCell::new(None), url: None, broken: Cell::new(false), last: Cell::new(None) }
    }

    pub fn connect(url: &str) -> Result<Db, String> {
        let u = parse_url(url)?;
        let inner = match u.dialect {
            Dialect::Pg => Inner::Pg(RefCell::new(crate::pg::PgConn::connect(&u.host, u.port, &u.user, &u.password, &u.name).map_err(|e| e.msg)?)),
            Dialect::My => Inner::My(RefCell::new(crate::mysql::MyConn::connect(&u.host, u.port, &u.user, &u.password, &u.name).map_err(|e| e.msg)?)),
            Dialect::Lite => unreachable!(),
        };
        Ok(Db { dialect: u.dialect, inner, depth: Cell::new(0), touched: RefCell::new(None), url: Some(url.to_string()), broken: Cell::new(false), last: Cell::new(None) })
    }

    pub fn as_lite(&self) -> Option<&rusqlite::Connection> {
        match &self.inner {
            Inner::Lite(c) => Some(c),
            _ => None,
        }
    }

    /// Runs one exchange with a server. A lost connection is made again first; one idle for over
    /// 30 seconds is checked first (MySQL closes idle ones). A statement the server refused
    /// because it was closing the connection is sent once more, outside transactions.
    fn guard<T>(&self, f: impl Fn() -> Result<T, DbErr>) -> Result<T, DbErr> {
        self.ready()?;
        let mut r = f();
        if let Err(e) = &r {
            if e.lost && e.unsent && self.depth.get() == 0 && self.reconnect().is_ok() {
                r = f();
            }
        }
        self.last.set(Some(std::time::Instant::now()));
        if let Err(e) = &r {
            if e.lost {
                self.broken.set(true);
            }
        }
        r
    }

    fn ready(&self) -> Result<(), DbErr> {
        if !self.broken.get() {
            let idle = self.last.get().map_or(false, |t| t.elapsed() > std::time::Duration::from_secs(30));
            if self.closed() || (idle && self.depth.get() == 0 && !self.ping()) {
                self.broken.set(true);
            }
        }
        if self.broken.get() {
            if self.depth.get() > 0 {
                return Err(DbErr { lost: true, ..DbErr::new("the database connection was lost during a transaction") });
            }
            self.reconnect()?;
        }
        Ok(())
    }

    fn closed(&self) -> bool {
        match &self.inner {
            Inner::Lite(_) => false,
            Inner::Pg(c) => c.borrow().closed(),
            Inner::My(c) => c.borrow().closed(),
        }
    }

    fn ping(&self) -> bool {
        match &self.inner {
            Inner::Lite(_) => true,
            Inner::Pg(c) => c.borrow_mut().ping(),
            Inner::My(c) => c.borrow_mut().ping(),
        }
    }

    fn reconnect(&self) -> Result<(), DbErr> {
        let u = parse_url(self.url.as_deref().unwrap_or("")).map_err(DbErr::new)?;
        match &self.inner {
            Inner::Lite(_) => {}
            Inner::Pg(c) => *c.borrow_mut() = crate::pg::PgConn::connect(&u.host, u.port, &u.user, &u.password, &u.name)?,
            Inner::My(c) => *c.borrow_mut() = crate::mysql::MyConn::connect(&u.host, u.port, &u.user, &u.password, &u.name)?,
        }
        self.broken.set(false);
        Ok(())
    }

    /// From now on, keeps the names of the tables rows are added to.
    pub fn track(&self) {
        *self.touched.borrow_mut() = Some(Default::default());
    }

    /// The tables rows were added to since the last call.
    pub fn take_touched(&self) -> Vec<String> {
        self.touched.borrow_mut().as_mut().map(|t| std::mem::take(t).into_iter().collect()).unwrap_or_default()
    }

    fn note(&self, sql: &str) {
        if let Some(t) = self.touched.borrow_mut().as_mut() {
            let head = sql.trim_start().get(..7).unwrap_or("").to_ascii_uppercase();
            if head.starts_with("INSERT") || head.starts_with("REPLACE") {
                if let Some(name) = sql.split('"').nth(1) {
                    t.insert(name.to_string());
                }
            }
        }
    }

    pub fn query(&self, sql: &str, params: &[SqlVal]) -> Result<Rows, DbErr> {
        self.note(sql);
        match &self.inner {
            Inner::Lite(c) => {
                let mut st = c.prepare_cached(sql).map_err(lite_err)?;
                let cols: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
                let n = cols.len();
                let mut out = Rows { cols, ..Default::default() };
                if n == 0 {
                    out.affected = st.execute(rusqlite::params_from_iter(params.iter())).map_err(lite_err)? as u64;
                    out.last_id = c.last_insert_rowid();
                    return Ok(out);
                }
                let mut rows = st.query(rusqlite::params_from_iter(params.iter())).map_err(lite_err)?;
                while let Some(r) = rows.next().map_err(lite_err)? {
                    let mut vals = Vec::with_capacity(n);
                    for i in 0..n {
                        vals.push(r.get::<_, SqlVal>(i).map_err(lite_err)?);
                    }
                    out.rows.push(vals);
                }
                Ok(out)
            }
            Inner::Pg(c) => self.guard(|| c.borrow_mut().query(sql, params)),
            Inner::My(c) => self.guard(|| c.borrow_mut().query(sql, params)),
        }
    }

    pub fn exec(&self, sql: &str, params: &[SqlVal]) -> Result<u64, DbErr> {
        match &self.inner {
            Inner::Lite(c) => {
                self.note(sql);
                let mut st = c.prepare_cached(sql).map_err(lite_err)?;
                Ok(st.execute(rusqlite::params_from_iter(params.iter())).map_err(lite_err)? as u64)
            }
            _ => Ok(self.query(sql, params)?.affected),
        }
    }

    /// The first column of the first row, or null.
    pub fn scalar(&self, sql: &str, params: &[SqlVal]) -> Result<SqlVal, DbErr> {
        Ok(self.query(sql, params)?.rows.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or(SqlVal::Null))
    }

    /// Runs an INSERT into a table with an integer id and gives the new id.
    pub fn insert_id(&self, sql: &str, params: &[SqlVal]) -> Result<i64, DbErr> {
        self.note(sql);
        match &self.inner {
            Inner::Lite(c) => {
                self.exec(sql, params)?;
                Ok(c.last_insert_rowid())
            }
            Inner::Pg(c) => {
                let sql = format!("{} RETURNING id", sql);
                let r = self.guard(|| c.borrow_mut().query(&sql, params))?;
                Ok(match r.rows.first().and_then(|r| r.first()) {
                    Some(SqlVal::Integer(n)) => *n,
                    _ => 0,
                })
            }
            Inner::My(c) => Ok(self.guard(|| c.borrow_mut().query(sql, params))?.last_id),
        }
    }

    /// Several statements, separated by `;` at line ends.
    pub fn batch(&self, sql: &str) -> Result<(), DbErr> {
        match &self.inner {
            Inner::Lite(c) => c.execute_batch(sql).map_err(lite_err),
            Inner::Pg(c) => self.guard(|| c.borrow_mut().simple(sql)),
            Inner::My(c) => {
                for st in split_statements(sql) {
                    self.guard(|| c.borrow_mut().query(&st, &[]))?;
                }
                Ok(())
            }
        }
    }

    /// Ends any transaction left open, as after a crash in a test.
    pub fn reset(&self) {
        if self.depth.get() > 0 {
            self.depth.set(0);
            if !self.broken.get() {
                let _ = self.batch("ROLLBACK");
            }
        }
    }

    /// Starts a transaction, or a savepoint inside one.
    pub fn begin(&self) -> Result<(), DbErr> {
        let d = self.depth.get();
        let sql = if d == 0 && self.dialect != Dialect::Lite { "BEGIN".to_string() } else { format!("SAVEPOINT x_sp{}", d) };
        self.batch(&sql)?;
        self.depth.set(d + 1);
        Ok(())
    }

    /// Ends what `begin` started: keeps its changes, or undoes them.
    pub fn finish(&self, keep: bool) -> Result<(), DbErr> {
        let d = self.depth.get().saturating_sub(1);
        self.depth.set(d);
        if self.broken.get() {
            // the server ended the transaction when the connection went
            return Err(DbErr { lost: true, ..DbErr::new("the database connection was lost during a transaction") });
        }
        let sql = if d == 0 && self.dialect != Dialect::Lite {
            if keep { "COMMIT".to_string() } else { "ROLLBACK".to_string() }
        } else if keep {
            format!("RELEASE SAVEPOINT x_sp{}", d)
        } else {
            format!("ROLLBACK TO SAVEPOINT x_sp{d}; RELEASE SAVEPOINT x_sp{d}", d = d)
        };
        self.batch(&sql)
    }
}

/// Splits SQL text into statements at `;` outside quotes.
pub fn split_statements(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in sql.chars() {
        match quote {
            Some(q) => {
                cur.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' | '`' => {
                    quote = Some(ch);
                    cur.push(ch);
                }
                ';' => {
                    if !cur.trim().is_empty() {
                        out.push(cur.trim().to_string());
                    }
                    cur.clear();
                }
                _ => cur.push(ch),
            },
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Calls `f` for each `?` placeholder outside quotes, giving its number from 1; returns the new text.
pub fn map_placeholders(sql: &str, mut f: impl FnMut(usize) -> String) -> (String, usize) {
    let mut out = String::with_capacity(sql.len() + 16);
    let mut n = 0;
    let mut quote: Option<char> = None;
    for ch in sql.chars() {
        match quote {
            Some(q) => {
                out.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' | '`' => {
                    quote = Some(ch);
                    out.push(ch);
                }
                '?' => {
                    n += 1;
                    out.push_str(&f(n));
                }
                _ => out.push(ch),
            },
        }
    }
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against real servers: X_TEST_PG / X_TEST_MY hold their URLs (cargo test -- --ignored).
    fn live(var: &str) {
        let url = match std::env::var(var) {
            Ok(u) => u,
            Err(_) => return,
        };
        let db = Db::connect(&url).unwrap_or_else(|e| panic!("{}: {}", var, e));
        db.batch("DROP TABLE IF EXISTS x_probe;\nCREATE TABLE x_probe (id BIGINT, name TEXT, score DOUBLE PRECISION, data TEXT);\n").unwrap();
        let n = db.exec("INSERT INTO x_probe (id, name, score, data) VALUES (?, ?, ?, ?)", &[SqlVal::Integer(1), SqlVal::Text("it's \\ \"ok\" ?".into()), SqlVal::Real(2.5), SqlVal::Null]).unwrap();
        assert_eq!(n, 1);
        let r = db.query("SELECT id, name, score, data, COUNT(*) OVER () AS total FROM x_probe WHERE name = ? AND id = ?", &[SqlVal::Text("it's \\ \"ok\" ?".into()), SqlVal::Integer(1)]).unwrap();
        assert_eq!(r.rows.len(), 1, "{:?}", r);
        assert_eq!(r.rows[0][0], SqlVal::Integer(1));
        assert_eq!(r.rows[0][1], SqlVal::Text("it's \\ \"ok\" ?".into()));
        assert_eq!(r.rows[0][2], SqlVal::Real(2.5));
        assert_eq!(r.rows[0][3], SqlVal::Null);
        db.begin().unwrap();
        db.exec("UPDATE x_probe SET name = ? WHERE id = ?", &[SqlVal::Text("changed".into()), SqlVal::Integer(1)]).unwrap();
        db.begin().unwrap();
        db.exec("UPDATE x_probe SET name = ? WHERE id = ?", &[SqlVal::Text("undone".into()), SqlVal::Integer(1)]).unwrap();
        db.finish(false).unwrap();
        db.finish(true).unwrap();
        assert_eq!(db.scalar("SELECT name FROM x_probe WHERE id = ?", &[SqlVal::Integer(1)]).unwrap(), SqlVal::Text("changed".into()));
        let e = db.query("SELECT nope FROM x_probe", &[]).unwrap_err();
        assert!(!e.msg.is_empty());
        // still usable after an error
        assert_eq!(db.scalar("SELECT COUNT(*) FROM x_probe", &[]).unwrap(), SqlVal::Integer(1));
        db.batch("DROP TABLE x_probe").unwrap();
    }

    #[test]
    #[ignore]
    fn live_servers() {
        live("X_TEST_PG");
        live("X_TEST_MY");
    }

    #[test]
    fn urls() {
        let u = parse_url("postgres://me:p%40ss@db.example:6543/shop").unwrap();
        assert_eq!(u, DbUrl { dialect: Dialect::Pg, host: "db.example".into(), port: 6543, user: "me".into(), password: "p@ss".into(), name: "shop".into() });
        let u = parse_url("mysql://root@localhost/app").unwrap();
        assert_eq!((u.dialect, u.port, u.password.as_str()), (Dialect::My, 3306, ""));
        assert!(parse_url("postgres://a:b@h/db?sslmode=require").is_err());
        assert!(parse_url("postgres://a:b@h").is_err());
    }

    #[test]
    fn placeholders_and_statements() {
        let (s, n) = map_placeholders("SELECT '?' , \"a?\" FROM t WHERE a = ? AND b LIKE ? ESCAPE '\\'", |i| format!("${}", i));
        assert_eq!(s, "SELECT '?' , \"a?\" FROM t WHERE a = $1 AND b LIKE $2 ESCAPE '\\'");
        assert_eq!(n, 2);
        assert_eq!(split_statements("CREATE TABLE a (x TEXT DEFAULT ';');\nCREATE INDEX b ON a (x);\n"), vec!["CREATE TABLE a (x TEXT DEFAULT ';')", "CREATE INDEX b ON a (x)"]);
    }
}
