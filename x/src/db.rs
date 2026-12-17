// Storage: schema from models, rows, queries, and row-scope expressions compiled to SQL.

use crate::ast::*;
use crate::interp::{err, Ctx, Flow, XR};
use crate::program::Program;
use crate::timeutil as tu;
use crate::value::*;
use indexmap::IndexMap;
use crate::sqldb::{Db, DbErr, Dialect, SqlVal};
use std::collections::HashMap;
use std::rc::Rc;

// ---------------------------------------------------------------- schema

fn col_type(k: &Kind, prog: &Program) -> &'static str {
    match k {
        Kind::Scalar(Sc::Int) | Kind::Scalar(Sc::Bool) | Kind::Scalar(Sc::Dur) => "INTEGER",
        Kind::Scalar(Sc::Num) => "REAL",
        Kind::BelongsTo(t) => {
            if prog.model(t).map_or(false, |m| m.ulid) {
                "TEXT"
            } else {
                "INTEGER"
            }
        }
        Kind::Extern(_) => "INTEGER",
        _ => "TEXT",
    }
}

fn literal_default(f: &Field) -> Option<String> {
    match &f.default {
        Some(Expr::Lit(Lit::Int(n), _)) => Some(n.to_string()),
        Some(Expr::Lit(Lit::Num(n), _)) => Some(n.to_string()),
        Some(Expr::Lit(Lit::Bool(b), _)) => Some(if *b { "1".into() } else { "0".into() }),
        Some(Expr::Name(n, _)) if matches!(f.kind, Kind::Enum(_)) => Some(format!("'{}'", n.replace('\'', "''"))),
        Some(Expr::Str(segs, _)) if segs.len() == 1 => match &segs[0] {
            StrSeg::Lit(s) => Some(format!("'{}'", s.replace('\'', "''"))),
            _ => None,
        },
        _ => None,
    }
}

fn index_cols(m: &Model, names: &[String]) -> Vec<String> {
    names.iter().map(|n| m.field(n).map(|f| f.column()).unwrap_or_else(|| n.clone())).collect()
}

/// Creates missing tables, columns and indexes. Never drops or renames; returns notes about differences.
/// The key that signs private file links: `X_KEY`, else one made at random and kept in the database.
pub fn app_secret(db: &Db) -> String {
    if let Ok(k) = std::env::var("X_KEY") {
        if !k.trim().is_empty() {
            return k.trim().to_string();
        }
    }
    let get = || match db.scalar("SELECT value FROM x_meta WHERE \"key\" = 'secret'", &[]) {
        Ok(SqlVal::Text(k)) => Some(k),
        _ => None,
    };
    if let Some(k) = get() {
        return k;
    }
    let k = crate::files::random_name(48);
    let _ = db.exec(&insert_ignore(db.dialect, "x_meta (\"key\", value) VALUES ('secret', ?)"), &[SqlVal::Text(k.clone())]);
    get().unwrap_or(k)
}

/// An INSERT that skips a row whose key is taken: `rest` is `table (cols) VALUES (...)`.
pub fn insert_ignore(d: Dialect, rest: &str) -> String {
    match d {
        Dialect::Lite => format!("INSERT OR IGNORE INTO {}", rest),
        Dialect::Pg => format!("INSERT INTO {} ON CONFLICT DO NOTHING", rest),
        Dialect::My => format!("INSERT IGNORE INTO {}", rest),
    }
}

/// The most characters a text field takes, when its limit is a number.
fn text_limit(f: &Field) -> Option<i64> {
    match &f.hi {
        Some(Expr::Lit(Lit::Int(n), _)) => Some(*n),
        _ => None,
    }
}

/// A column's type. MySQL indexes only the start of long text, so short text is VARCHAR there.
fn sql_type(f: &Field, prog: &Program, d: Dialect) -> String {
    let generic = col_type(&f.kind, prog);
    match (d, generic) {
        (Dialect::Lite, g) => g.to_string(),
        (_, "INTEGER") => "BIGINT".into(),
        (Dialect::Pg, "REAL") => "DOUBLE PRECISION".into(),
        (Dialect::My, "REAL") => "DOUBLE".into(),
        (Dialect::Pg, _) => "TEXT".into(),
        _ => match &f.kind {
            Kind::Scalar(Sc::Time) | Kind::Scalar(Sc::Date) => "VARCHAR(32)".into(),
            Kind::BelongsTo(_) => "VARCHAR(64)".into(),
            Kind::Enum(_) => "VARCHAR(100)".into(),
            Kind::Scalar(Sc::Phone) | Kind::Scalar(Sc::Color) => "VARCHAR(64)".into(),
            Kind::Scalar(Sc::Email) | Kind::Scalar(Sc::Password) => "VARCHAR(255)".into(),
            Kind::Scalar(Sc::Text) => match text_limit(f) {
                Some(n) if n <= 255 => format!("VARCHAR({})", n.max(1)),
                _ => "LONGTEXT".into(),
            },
            _ => "LONGTEXT".into(),
        },
    }
}

/// MySQL text that an index can take only the first 191 characters of.
fn my_wide(ty: &str) -> bool {
    ty == "LONGTEXT" || ty.strip_prefix("VARCHAR(").and_then(|r| r.trim_end_matches(')').parse::<i64>().ok()).map_or(false, |n| n > 191)
}

fn id_def(ulid: bool, d: Dialect) -> &'static str {
    match (d, ulid) {
        (Dialect::Lite, true) => "id TEXT PRIMARY KEY",
        (Dialect::Lite, false) => "id INTEGER PRIMARY KEY AUTOINCREMENT",
        (Dialect::Pg, true) => "id TEXT PRIMARY KEY",
        (Dialect::Pg, false) => "id BIGSERIAL PRIMARY KEY",
        (Dialect::My, true) => "id VARCHAR(64) PRIMARY KEY",
        (Dialect::My, false) => "id BIGINT AUTO_INCREMENT PRIMARY KEY",
    }
}

fn table_end(d: Dialect) -> &'static str {
    if d == Dialect::My {
        " ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin"
    } else {
        ""
    }
}

/// MySQL takes a default for long text only as an expression.
fn default_sql(d: Dialect, ty: &str, v: &str) -> String {
    if d == Dialect::My && ty == "LONGTEXT" {
        format!(" DEFAULT ({})", v)
    } else {
        format!(" DEFAULT {}", v)
    }
}

fn texts(r: Result<crate::sqldb::Rows, DbErr>, col: usize) -> Vec<String> {
    r.map(|r| {
        r.rows
            .into_iter()
            .filter_map(|row| match row.into_iter().nth(col) {
                Some(SqlVal::Text(s)) => Some(s),
                _ => None,
            })
            .collect()
    })
    .unwrap_or_default()
}

fn table_exists(db: &Db, table: &str) -> Result<bool, String> {
    let sql = match db.dialect {
        Dialect::Lite => "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?",
        Dialect::Pg => "SELECT count(*) FROM information_schema.tables WHERE table_schema = current_schema() AND table_name = ?",
        Dialect::My => "SELECT count(*) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = ?",
    };
    Ok(matches!(db.scalar(sql, &[SqlVal::Text(table.into())]).map_err(|e| e.msg)?, SqlVal::Integer(n) if n > 0))
}

fn table_columns(db: &Db, table: &str) -> Result<Vec<String>, String> {
    match db.dialect {
        Dialect::Lite => {
            let r = db.query(&format!("PRAGMA table_info(\"{}\")", table), &[]).map_err(|e| e.msg)?;
            Ok(texts(Ok(r), 1))
        }
        Dialect::Pg => {
            let r = db.query("SELECT column_name FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = ?", &[SqlVal::Text(table.into())]).map_err(|e| e.msg)?;
            Ok(texts(Ok(r), 0))
        }
        Dialect::My => {
            let r = db.query("SELECT column_name FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = ?", &[SqlVal::Text(table.into())]).map_err(|e| e.msg)?;
            Ok(texts(Ok(r), 0))
        }
    }
}

/// The index names of a MySQL table (MySQL has no CREATE INDEX IF NOT EXISTS).
fn index_names(db: &Db, table: &str) -> Vec<String> {
    if db.dialect != Dialect::My {
        return vec![];
    }
    texts(db.query("SELECT DISTINCT index_name FROM information_schema.statistics WHERE table_schema = DATABASE() AND table_name = ?", &[SqlVal::Text(table.into())]), 0)
}

/// X's own tables: sign-in tokens, jobs, schedules and settings.
fn x_tables(db: &Db, prog: &Program) -> String {
    let d = db.dialect;
    if d == Dialect::Lite {
        return "CREATE TABLE IF NOT EXISTS x_tokens (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id, name TEXT, hash TEXT NOT NULL, expires_at TEXT, last_used_at TEXT, created_at TEXT);
CREATE INDEX IF NOT EXISTS ix_x_tokens_user ON x_tokens (user_id);
CREATE TABLE IF NOT EXISTS x_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, args TEXT, run_at TEXT, tries INTEGER DEFAULT 0, status TEXT DEFAULT 'queued', last_error TEXT, locked_until TEXT, created_at TEXT);
CREATE INDEX IF NOT EXISTS ix_x_jobs_run ON x_jobs (status, run_at);
CREATE TABLE IF NOT EXISTS x_schedule (name TEXT PRIMARY KEY, last_run TEXT);
CREATE TABLE IF NOT EXISTS x_meta (key TEXT PRIMARY KEY, value TEXT);
"
        .into();
    }
    let ulid_users = prog.auth.as_ref().and_then(|a| prog.model(&a.user)).map_or(false, |m| m.ulid);
    let (id, txt, short, tt, end) = if d == Dialect::Pg {
        ("id BIGSERIAL PRIMARY KEY", "TEXT", "TEXT", "TEXT", "")
    } else {
        ("id BIGINT AUTO_INCREMENT PRIMARY KEY", "LONGTEXT", "VARCHAR(191)", "VARCHAR(32)", table_end(d))
    };
    let uid = if !ulid_users {
        "BIGINT"
    } else if d == Dialect::Pg {
        "TEXT"
    } else {
        "VARCHAR(64)"
    };
    let mut sql = format!(
        "CREATE TABLE IF NOT EXISTS x_tokens ({id}, user_id {uid}, name {short}, hash {short} NOT NULL, expires_at {tt}, last_used_at {tt}, created_at {tt}){end};
CREATE TABLE IF NOT EXISTS x_jobs ({id}, name {short} NOT NULL, args {txt}, run_at {tt}, tries BIGINT DEFAULT 0, status {short} DEFAULT 'queued', last_error {txt}, locked_until {tt}, created_at {tt}){end};
CREATE TABLE IF NOT EXISTS x_schedule (name {short} PRIMARY KEY, last_run {tt}){end};
CREATE TABLE IF NOT EXISTS x_meta (\"key\" {short} PRIMARY KEY, value {txt}){end};
"
    );
    if d == Dialect::Pg {
        sql.push_str("CREATE INDEX IF NOT EXISTS ix_x_tokens_user ON x_tokens (user_id);\nCREATE INDEX IF NOT EXISTS ix_x_jobs_run ON x_jobs (status, run_at);\n");
    } else {
        if !index_names(db, "x_tokens").iter().any(|n| n == "ix_x_tokens_user") {
            sql.push_str("CREATE INDEX ix_x_tokens_user ON x_tokens (user_id);\n");
        }
        if !index_names(db, "x_jobs").iter().any(|n| n == "ix_x_jobs_run") {
            sql.push_str("CREATE INDEX ix_x_jobs_run ON x_jobs (status, run_at);\n");
        }
    }
    sql
}

/// Removes every table in the database: for `x test` against a server.
pub fn drop_all(db: &Db) -> Result<(), String> {
    match db.dialect {
        Dialect::Lite => Ok(()),
        Dialect::Pg => db.batch("DROP SCHEMA public CASCADE; CREATE SCHEMA public;").map_err(|e| e.msg),
        Dialect::My => {
            let names = texts(db.query("SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE()", &[]), 0);
            for n in names {
                db.batch(&format!("DROP TABLE IF EXISTS \"{}\"", n)).map_err(|e| e.msg)?;
            }
            Ok(())
        }
    }
}

/// Empties the tables a test added rows to and restarts their ids: between tests against a server.
pub fn empty_all(db: &Db) -> Result<(), String> {
    if db.dialect == Dialect::Lite {
        return Ok(());
    }
    let names: Vec<String> = db.take_touched().into_iter().filter(|n| n != "x_meta").collect();
    if names.is_empty() {
        return Ok(());
    }
    if db.dialect == Dialect::Pg {
        let list: Vec<String> = names.iter().map(|n| format!("\"{}\"", n)).collect();
        db.batch(&format!("TRUNCATE {} RESTART IDENTITY", list.join(", "))).map_err(|e| e.msg)
    } else {
        for n in names {
            db.batch(&format!("TRUNCATE TABLE \"{}\"", n)).map_err(|e| e.msg)?;
        }
        Ok(())
    }
}

pub fn migrate(db: &Db, prog: &Program) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    let d = db.dialect;
    let mut sql = String::new();
    let time_ty = if d == Dialect::My { "VARCHAR(32)" } else { "TEXT" };
    let mut link_ix: Vec<String> = Vec::new();
    for m in prog.models.iter().filter(|m| !m.ext) {
        let exists = table_exists(db, &m.table)?;
        let have_ix = if exists { index_names(db, &m.table) } else { vec![] };
        let ix_col = |c: &str| -> String {
            let wide = d == Dialect::My && m.fields.iter().any(|f| f.is_column() && f.column() == c && my_wide(&sql_type(f, prog, d)));
            if wide {
                format!("\"{}\"(191)", c)
            } else {
                format!("\"{}\"", c)
            }
        };
        let create_index = |sql: &mut String, unique: bool, name: &str, cols: &str| {
            let u = if unique { "UNIQUE " } else { "" };
            if d != Dialect::My {
                sql.push_str(&format!("CREATE {}INDEX IF NOT EXISTS \"{}\" ON \"{}\" ({});\n", u, name, m.table, cols));
            } else if !have_ix.iter().any(|h| h == name) {
                sql.push_str(&format!("CREATE {}INDEX \"{}\" ON \"{}\" ({});\n", u, name, m.table, cols));
            }
        };
        let mut cols: Vec<(String, String, Option<String>)> = Vec::new();
        for f in m.fields.iter().filter(|f| f.is_column()) {
            cols.push((f.column(), sql_type(f, prog, d), literal_default(f)));
        }
        cols.push(("created_at".into(), time_ty.into(), None));
        cols.push(("updated_at".into(), time_ty.into(), None));
        if m.soft {
            cols.push(("deleted_at".into(), time_ty.into(), None));
        }
        if !exists {
            let mut defs = vec![id_def(m.ulid, d).to_string()];
            for (c, t, dv) in &cols {
                defs.push(match dv {
                    Some(v) => format!("\"{}\" {}{}", c, t, default_sql(d, t, v)),
                    None => format!("\"{}\" {}", c, t),
                });
            }
            sql.push_str(&format!("CREATE TABLE \"{}\" ({}){};\n", m.table, defs.join(", "), table_end(d)));
        } else {
            let have = table_columns(db, &m.table)?;
            for (c, t, dv) in &cols {
                if !have.contains(c) {
                    sql.push_str(&match dv {
                        Some(v) => format!("ALTER TABLE \"{}\" ADD COLUMN \"{}\" {}{};\n", m.table, c, t, default_sql(d, t, v)),
                        None => format!("ALTER TABLE \"{}\" ADD COLUMN \"{}\" {};\n", m.table, c, t),
                    });
                    notes.push(format!("added column {}.{}", m.table, c));
                }
            }
            for h in &have {
                if h != "id" && !cols.iter().any(|c| &c.0 == h) {
                    notes.push(format!("column {}.{} is no longer in model {} (kept; drop it yourself if it should go)", m.table, h, m.name));
                }
            }
        }
        for f in m.fields.iter().filter(|f| f.is_column()) {
            let c = f.column();
            if f.unique {
                create_index(&mut sql, true, &format!("uq_{}_{}", m.table, c), &ix_col(&c));
            } else if f.index || matches!(f.kind, Kind::BelongsTo(_) | Kind::Extern(_)) {
                create_index(&mut sql, false, &format!("ix_{}_{}", m.table, c), &ix_col(&c));
            }
        }
        for (unique, names) in &m.indexes {
            let cs = index_cols(m, names);
            let name = format!("{}_{}_{}", if *unique { "uq" } else { "ix" }, m.table, cs.join("_"));
            let list: Vec<String> = cs.iter().map(|c| ix_col(c)).collect();
            create_index(&mut sql, *unique, &name, &list.join(", "));
        }
        for f in &m.fields {
            if let Kind::Link(target, li) = &f.kind {
                let a = li.my_col.clone().min(li.other_col.clone());
                let b = li.my_col.clone().max(li.other_col.clone());
                if d == Dialect::Lite {
                    sql.push_str(&format!(
                        "CREATE TABLE IF NOT EXISTS \"{t}\" (\"{a}\" INTEGER NOT NULL, \"{b}\" INTEGER NOT NULL, created_at TEXT, PRIMARY KEY (\"{a}\", \"{b}\"));\nCREATE INDEX IF NOT EXISTS \"ix_{t}_{b}\" ON \"{t}\" (\"{b}\");\n",
                        t = li.table,
                        a = a,
                        b = b
                    ));
                    continue;
                }
                let other_ulid = prog.model(target).map_or(false, |o| o.ulid);
                let id_ty = |ulid: bool| {
                    if !ulid {
                        "BIGINT"
                    } else if d == Dialect::My {
                        "VARCHAR(64)"
                    } else {
                        "TEXT"
                    }
                };
                let ty_of = |col: &str| id_ty(if col == li.my_col { m.ulid } else { other_ulid });
                sql.push_str(&format!(
                    "CREATE TABLE IF NOT EXISTS \"{t}\" (\"{a}\" {at} NOT NULL, \"{b}\" {bt} NOT NULL, created_at {tt}, PRIMARY KEY (\"{a}\", \"{b}\")){end};\n",
                    t = li.table,
                    a = a,
                    b = b,
                    at = ty_of(&a),
                    bt = ty_of(&b),
                    tt = time_ty,
                    end = table_end(d)
                ));
                let name = format!("ix_{}_{}", li.table, b);
                if d == Dialect::Pg {
                    sql.push_str(&format!("CREATE INDEX IF NOT EXISTS \"{}\" ON \"{}\" (\"{}\");\n", name, li.table, b));
                } else if !link_ix.contains(&name) && !index_names(db, &li.table).contains(&name) {
                    sql.push_str(&format!("CREATE INDEX \"{}\" ON \"{}\" (\"{}\");\n", name, li.table, b));
                }
                link_ix.push(name);
            }
        }
    }
    sql.push_str(&x_tables(db, prog));
    db.batch(&sql).map_err(|e| e.msg)?;
    Ok(notes)
}

/// Opens the database: a SQLite file, or a PostgreSQL or MySQL server named by a URL.
pub fn open(target: &str, zone: &'static crate::tz::Zone) -> Result<Db, String> {
    if crate::sqldb::is_url(target) {
        return Db::connect(target);
    }
    let c = rusqlite::Connection::open(target).map_err(|e| format!("can't open the database {}: {}", target, e))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;").map_err(|e| e.to_string())?;
    let db = Db::lite(c);
    add_fns(&db, zone)?;
    Ok(db)
}

/// SQL functions X's SQLite queries use: `x_off(t)`, the app zone's offset in minutes at a stored
/// UTC time. PostgreSQL knows the zones itself; for MySQL the offsets are written into the query.
pub fn add_fns(db: &Db, zone: &'static crate::tz::Zone) -> Result<(), String> {
    use rusqlite::functions::FunctionFlags;
    let db = match db.as_lite() {
        Some(c) => c,
        None => return Ok(()),
    };
    db.create_scalar_function("x_off", 1, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, move |ctx| {
        let t: Option<String> = ctx.get(0)?;
        Ok(t.and_then(|t| tu::parse_time(&t, 0)).map(|ms| zone.offset_ms(ms) / 60_000))
    })
    .map_err(|e| e.to_string())
}

/// The app zone's offset (seconds) in 2010 and each change until 2050, for MySQL queries.
fn zone_changes(z: &crate::tz::Zone) -> &'static (i64, Vec<(i64, i64)>) {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, &'static (i64, Vec<(i64, i64)>)>>> = OnceLock::new();
    let mut g = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    if let Some(v) = g.get(&z.name) {
        return v;
    }
    let v: &'static (i64, Vec<(i64, i64)>) = Box::leak(Box::new(z.transitions(1_262_304_000, 2_524_608_000)));
    g.insert(z.name.clone(), v);
    v
}

// ---------------------------------------------------------------- SQL expressions

#[derive(Clone, Debug)]
pub enum Ty {
    Bool,
    /// A condition, as comparisons give: true or false in SQL. Bool is a 0/1 value.
    Pred,
    Num,
    Text,
    Time,
    Date,
    Enum(u32),
    Row(Option<u32>),
    Json,
    Link,
    Other,
}

#[derive(Clone)]
pub struct Rel {
    pub model: u32,
    pub alias: String,
    pub from: String,
    pub cond: String,
    pub params: Vec<SqlVal>,
}

#[derive(Clone)]
pub enum SE {
    Sql(String, Vec<SqlVal>, Ty),
    Outer(Value),
    Rel(Rel),
}

pub struct Cx {
    pub model: u32,
    pub alias: String,
    pub depth: u32,
    pub env: Env,
    pub binds: HashMap<String, Value>,
    pub link: bool,
    pub guard: u32,
}

impl Cx {
    fn sub(&self, model: u32) -> Cx {
        Cx {
            model,
            alias: format!("t{}", self.depth + 1),
            depth: self.depth + 1,
            env: self.env.clone(),
            binds: HashMap::new(),
            link: false,
            guard: self.guard,
        }
    }
}

fn ty_of(k: &Kind, ctx: &Ctx) -> Ty {
    match k {
        Kind::Scalar(Sc::Bool) => Ty::Bool,
        Kind::Scalar(Sc::Int) | Kind::Scalar(Sc::Num) | Kind::Scalar(Sc::Dur) => Ty::Num,
        Kind::Scalar(Sc::Time) => Ty::Time,
        Kind::Scalar(Sc::Date) => Ty::Date,
        Kind::Scalar(Sc::Json) | Kind::Record(_) | Kind::List(_) | Kind::Map => Ty::Json,
        Kind::Scalar(_) => Ty::Text,
        Kind::Enum(n) => ctx.enum_idx(n).map(Ty::Enum).unwrap_or(Ty::Text),
        Kind::BelongsTo(t) => Ty::Row(ctx.model_idx(t)),
        Kind::Extern(_) => Ty::Row(None),
        _ => Ty::Other,
    }
}

const ROW_COLS: [&str; 4] = ["id", "created_at", "updated_at", "deleted_at"];

/// A stored file from its JSON (`{path, name, mime, size}`), as kept in a column or a job's arguments.
pub fn file_from_json(j: &serde_json::Value, public: bool) -> Value {
    match j["path"].as_str() {
        Some(p) if !p.is_empty() => Value::File(Rc::new(FileVal {
            path: p.to_string(),
            name: j["name"].as_str().unwrap_or("").to_string(),
            mime: j["mime"].as_str().unwrap_or("").to_string(),
            size: j["size"].as_i64().unwrap_or(0),
            public,
            data: None,
        })),
        _ => Value::Null,
    }
}

impl<'a> Ctx<'a> {
    pub fn sqlv(&self, v: &Value) -> SqlVal {
        match v {
            Value::Enum(..) => SqlVal::Text(self.show(v)),
            Value::List(_) | Value::Map(_) => SqlVal::Text(self.plain_json(v).to_string()),
            Value::File(f) => SqlVal::Text(
                serde_json::json!({"path": f.path, "name": f.name, "mime": f.mime, "size": f.size, "public": f.public}).to_string(),
            ),
            _ => sql_of_simple(v),
        }
    }

    pub fn model(&self, m: u32) -> &'static Model {
        &self.prog.models[m as usize]
    }

    /// Whether a bare name read on a row of model m means one of its members.
    pub fn row_has(&self, m: u32, name: &str) -> bool {
        let md = self.model(m);
        md.field(name).is_some()
            || md.computed(name).is_some()
            || md.fns.get(name).map_or(false, |f| f.params.iter().all(|p| p.default.is_some() || p.nullable))
            || ROW_COLS.contains(&name)
            || md.fields.iter().any(|f| f.is_column() && f.column() == name)
            || (name == "is_admin" && self.is_auth_model(m))
    }

    pub fn is_auth_model(&self, m: u32) -> bool {
        self.prog.auth.as_ref().map_or(false, |a| a.user == self.model(m).name)
    }

    fn refs_row(&self, e: &Expr, cx: &Cx) -> bool {
        match e {
            Expr::Name(n, _) => {
                if cx.binds.contains_key(n) || n == "self" {
                    return false;
                }
                if n == "link" && cx.link {
                    return true;
                }
                self.row_has(cx.model, n)
            }
            Expr::Lit(..) | Expr::Lambda(..) | Expr::Api(_) => false,
            Expr::Str(segs, _) => segs.iter().any(|s| matches!(s, StrSeg::Expr(x) if self.refs_row(x, cx))),
            Expr::Match(s, arms, _) => {
                s.as_ref().map_or(false, |x| self.refs_row(x, cx)) || arms.iter().any(|a| a.pats.iter().any(|p| self.refs_row(p, cx)))
            }
            Expr::Transaction(..) => false,
            Expr::Tuple(xs, _) | Expr::List(xs, _) => xs.iter().any(|x| self.refs_row(x, cx)),
            Expr::Map(es, _) => es.iter().any(|(_, x)| self.refs_row(x, cx)),
            Expr::Member(b, _, _, _) => self.refs_row(b, cx),
            Expr::Call(c, args, kw, _) => {
                if let Expr::Name(f, _) = c.as_ref() {
                    if self.model(cx.model).fns.contains_key(f) {
                        return true;
                    }
                }
                self.refs_row(c, cx) || args.iter().any(|a| self.refs_row(&a.e, cx)) || kw.iter().any(|(_, x)| self.refs_row(x, cx))
            }
            Expr::Index(a, b, _) | Expr::Bin(_, a, b, _) | Expr::AssignE(a, b, _) => self.refs_row(a, cx) || self.refs_row(b, cx),
            Expr::Pick(b, _, _) => self.refs_row(b, cx),
            Expr::Not(x, _) | Expr::Neg(x, _) | Expr::Spread(x, _) => self.refs_row(x, cx),
            Expr::Range(a, b, _) => a.as_ref().map_or(false, |x| self.refs_row(x, cx)) || b.as_ref().map_or(false, |x| self.refs_row(x, cx)),
            Expr::Tern(a, b, c, _) => self.refs_row(a, cx) || self.refs_row(b, cx) || self.refs_row(c, cx),
            Expr::Iff(x, c, _) => self.refs_row(x, cx) || self.refs_row(c, cx),
        }
    }

    fn rel_se(&self, owner_alias: &str, f: &Field, depth: u32) -> Option<SE> {
        let a = format!("t{}", depth + 1);
        match &f.kind {
            Kind::HasMany(t, back) => {
                let mi = self.model_idx(t)?;
                let tm = self.model(mi);
                let mut cond = format!("{a}.\"{back}_id\" = {o}.id", a = a, back = back, o = owner_alias);
                if tm.soft {
                    cond.push_str(&format!(" AND {}.deleted_at IS NULL", a));
                }
                Some(SE::Rel(Rel { model: mi, alias: a.clone(), from: format!("\"{}\" {}", tm.table, a), cond, params: vec![] }))
            }
            Kind::Link(t, li) => {
                let mi = self.model_idx(t)?;
                let tm = self.model(mi);
                let l = format!("lk{}", depth + 1);
                let mut cond = format!("{l}.\"{my}\" = {o}.id", l = l, my = li.my_col, o = owner_alias);
                if tm.soft {
                    cond.push_str(&format!(" AND {}.deleted_at IS NULL", a));
                }
                Some(SE::Rel(Rel {
                    model: mi,
                    alias: a.clone(),
                    from: format!("\"{}\" {} JOIN \"{}\" {} ON {}.\"{}\" = {}.id", tm.table, a, li.table, l, l, li.other_col, a),
                    cond,
                    params: vec![],
                }))
            }
            _ => None,
        }
    }

    fn se_sql(&self, se: SE) -> XR<(String, Vec<SqlVal>, Ty)> {
        match se {
            SE::Sql(s, p, t) => Ok((s, p, t)),
            SE::Outer(v) => {
                let ty = match &v {
                    Value::Bool(_) => Ty::Bool,
                    Value::Int(_) | Value::Num(_) => Ty::Num,
                    Value::Time(_) => Ty::Time,
                    Value::Date(_) => Ty::Date,
                    Value::Enum(e, _) => Ty::Enum(*e),
                    Value::Row(r) => Ty::Row(Some(r.borrow().model)),
                    _ => Ty::Text,
                };
                if v.is_null() {
                    return Ok(("NULL".into(), vec![], Ty::Other));
                }
                if let Value::List(_) | Value::Range(..) | Value::Query(_) = v {
                    return Err(self.bug("a list can't be used as a value in a query"));
                }
                Ok(("?".into(), vec![self.sqlv(&v)], ty))
            }
            SE::Rel(r) => Ok((format!("EXISTS (SELECT 1 FROM {} WHERE {})", r.from, r.cond), r.params, Ty::Pred)),
        }
    }

    pub fn dialect(&self) -> Dialect {
        self.db.dialect
    }

    /// `col LIKE ?`, ignoring case in every database.
    pub fn like_sql(&self, col: &str) -> String {
        match self.dialect() {
            Dialect::Lite => format!("{} LIKE ?", col),
            Dialect::Pg => format!("CAST({} AS TEXT) ILIKE ?", col),
            Dialect::My => format!("LOWER({}) LIKE LOWER(?)", col),
        }
    }

    pub fn insert_ignore(&self, rest: &str) -> String {
        insert_ignore(self.dialect(), rest)
    }

    /// A condition used as a value: PostgreSQL keeps conditions apart from numbers.
    fn pred_value(&self, s: String, t: Ty) -> (String, Ty) {
        match t {
            Ty::Pred if self.dialect() == Dialect::Pg => (format!("CAST({} AS INTEGER)", s), Ty::Bool),
            Ty::Pred => (s, Ty::Bool),
            other => (s, other),
        }
    }

    /// `==` and `!=` in PostgreSQL and MySQL, where null equals null as it does in X.
    fn eq_sql(&self, eq: bool, l: SE, r: SE) -> XR<SE> {
        let d = self.dialect();
        // a value on one side goes on the right
        let (l, r) = if matches!(l, SE::Outer(_)) { (r, l) } else { (l, r) };
        if let SE::Outer(v) = &r {
            if v.is_null() {
                let (cs, cp, ct) = self.se_sql(l)?;
                let (cs, _) = self.pred_value(cs, ct);
                return Ok(SE::Sql(format!("({} IS {}NULL)", cs, if eq { "" } else { "NOT " }), cp, Ty::Pred));
            }
        }
        let known = matches!(&r, SE::Outer(_));
        let (ls, lp, lt) = self.se_sql(l)?;
        let (rs, rp, rt) = self.se_sql(r)?;
        let (ls, _) = self.pred_value(ls, lt);
        let (rs, _) = self.pred_value(rs, rt);
        let mut params = lp.clone();
        params.extend(rp);
        let sql = match (d, eq) {
            (Dialect::My, true) => format!("({} <=> {})", ls, rs),
            (Dialect::My, false) => format!("(NOT ({} <=> {}))", ls, rs),
            // = can use an index; the second half makes a null column false, not unknown
            (_, true) if known => {
                params.extend(lp);
                format!("({l} = {r} AND {l} IS NOT NULL)", l = ls, r = rs)
            }
            (_, true) => format!("({} IS NOT DISTINCT FROM {})", ls, rs),
            (_, false) => format!("({} IS DISTINCT FROM {})", ls, rs),
        };
        Ok(SE::Sql(sql, params, Ty::Pred))
    }

    /// The app zone's offset in minutes at a stored time, as SQL, for MySQL; and how many times
    /// `s` is in it.
    fn my_offset(&self, s: &str) -> (String, usize) {
        let z = self.zone();
        if let Some(off) = z.fixed_min() {
            return (off.to_string(), 0);
        }
        let (first, changes) = zone_changes(z);
        let mut out = String::from("(CASE");
        let mut prev = *first;
        for (at, o) in changes.iter() {
            out.push_str(&format!(" WHEN {} < '{}' THEN {}", s, tu::store_time(at * 1000), prev / 60));
            prev = *o;
        }
        out.push_str(&format!(" ELSE {} END)", prev / 60));
        (out, changes.len())
    }

    /// A stored time as the app zone's wall-clock time, as SQL for PostgreSQL or MySQL; and how
    /// many times `s` is in it.
    fn local_sql(&self, s: &str) -> (String, usize) {
        let z = self.zone();
        match self.dialect() {
            Dialect::Pg => match z.fixed_min() {
                Some(off) => (format!("(CAST({} AS TIMESTAMP) + INTERVAL '{} minutes')", s, off), 1),
                None => (format!("((CAST({} AS TIMESTAMP) AT TIME ZONE 'UTC') AT TIME ZONE '{}')", s, z.name.replace('\'', "''")), 1),
            },
            _ => {
                let (off, n) = self.my_offset(s);
                (format!("DATE_ADD(CAST({} AS DATETIME(3)), INTERVAL {} MINUTE)", s, off), n + 1)
            }
        }
    }

    /// A subquery for `IN (...)`. MySQL takes no LIMIT there, and can't read the table an UPDATE
    /// or DELETE changes, except through a derived table.
    fn in_subquery(&self, inner: String, wrap: bool) -> String {
        if self.dialect() == Dialect::My && wrap {
            format!("SELECT id FROM ({}) AS xq", inner)
        } else {
            inner
        }
    }

    /// SQL that is true when the value is truthy.
    fn truthy_sql(&self, se: SE) -> XR<(String, Vec<SqlVal>)> {
        match se {
            SE::Outer(v) => Ok((if v.truthy() { "(1=1)".into() } else { "(1=0)".into() }, vec![])),
            SE::Rel(r) => Ok((format!("EXISTS (SELECT 1 FROM {} WHERE {})", r.from, r.cond), r.params)),
            SE::Sql(s, p, t) => Ok(match t {
                Ty::Pred => (s, p),
                Ty::Bool if self.dialect() == Dialect::Lite => (format!("COALESCE({}, 0)", s), p),
                Ty::Bool => (format!("COALESCE({}, 0) <> 0", s), p),
                Ty::Num => (format!("COALESCE({}, 0) != 0", s), p),
                Ty::Text | Ty::Json => (format!("COALESCE({}, '') != ''", s), p),
                _ => (format!("{} IS NOT NULL", s), p),
            }),
        }
    }

    /// Compiles one expression over the rows of cx.model.
    pub fn sq(&mut self, cx: &mut Cx, e: &'static Expr) -> XR<SE> {
        if !self.refs_row(e, cx) {
            let env = cx.env.clone();
            let v = if cx.binds.is_empty() {
                self.eval(e, &env)?
            } else {
                let env2 = new_env(Some(&env), None, true);
                for (k, v) in &cx.binds {
                    set_var(&env2, k, v.clone());
                }
                self.eval(e, &env2)?
            };
            return Ok(SE::Outer(v));
        }
        cx.guard += 1;
        if cx.guard > 60 {
            return Err(self.bug("a computed field refers to itself"));
        }
        let r = self.sq_inner(cx, e);
        cx.guard -= 1;
        r
    }

    fn sq_name(&mut self, cx: &mut Cx, n: &str) -> XR<SE> {
        if n == "link" && cx.link {
            return Ok(SE::Sql("l".into(), vec![], Ty::Link));
        }
        let md = self.model(cx.model);
        let a = cx.alias.clone();
        if let Some(f) = md.field(n) {
            if let Some(rel) = self.rel_se(&a, f, cx.depth) {
                return Ok(rel);
            }
            if matches!(f.kind, Kind::ExternMany(_)) {
                return Err(self.bug(format!("'{}' is a list of an extern model and can't be used in a query", n)));
            }
            return Ok(SE::Sql(format!("{}.\"{}\"", a, f.column()), vec![], ty_of(&f.kind, self)));
        }
        if ROW_COLS.contains(&n) {
            let ty = if n == "id" { Ty::Num } else { Ty::Time };
            return Ok(SE::Sql(format!("{}.\"{}\"", a, n), vec![], ty));
        }
        if let Some(f) = md.fields.iter().find(|f| f.is_column() && f.column() == n) {
            let _ = f;
            return Ok(SE::Sql(format!("{}.\"{}\"", a, n), vec![], Ty::Num));
        }
        if let Some(ce) = md.computed(n) {
            return self.sq(cx, ce);
        }
        if let Some(f) = md.fns.get(n) {
            if let FnBody::Expr(body) = &f.body {
                let saved = std::mem::take(&mut cx.binds);
                for p in &f.params {
                    if let Some(d) = &p.default {
                        let v = self.eval(d, &cx.env.clone())?;
                        cx.binds.insert(p.name.clone(), v);
                    } else {
                        cx.binds.insert(p.name.clone(), Value::Null);
                    }
                }
                let r = self.sq(cx, body);
                cx.binds = saved;
                return r;
            }
            return Err(self.bug(format!("'{}' has a block body and can't be used in a query", n)));
        }
        if n == "is_admin" && self.is_auth_model(cx.model) {
            if let Some(adm) = self.prog.auth.as_ref().and_then(|a| a.admin.as_ref()) {
                return self.sq(cx, adm);
            }
        }
        Err(self.bug(format!("{} has no field '{}'", md.name, n)))
    }

    fn sq_inner(&mut self, cx: &mut Cx, e: &'static Expr) -> XR<SE> {
        match e {
            Expr::Name(n, _) => self.sq_name(cx, n),
            Expr::Member(base, name, _, _) => {
                let b = self.sq(cx, base)?;
                self.sq_member(cx, b, name, None)
            }
            Expr::Call(callee, args, kwargs, _) => match callee.as_ref() {
                Expr::Member(base, name, _, _) => {
                    let b = self.sq(cx, base)?;
                    self.sq_member(cx, b, name, Some((args.as_slice(), kwargs.as_slice())))
                }
                Expr::Name(f, _) => {
                    let md = self.model(cx.model);
                    let fd = match md.fns.get(f) {
                        Some(fd) => fd,
                        None => return Err(self.bug(format!("'{}' can't run inside a query", f))),
                    };
                    let body = match &fd.body {
                        FnBody::Expr(b) => b,
                        _ => return Err(self.bug(format!("'{}' has a block body and can't be used in a query", f))),
                    };
                    let env = cx.env.clone();
                    let hints = self.param_hints(fd);
                    let vals = self.eval_args(args, &env, &hints)?;
                    let kw = self.eval_kwargs(kwargs, &env, Some(fd))?;
                    let saved = std::mem::take(&mut cx.binds);
                    let mut it = vals.into_iter();
                    for p in &fd.params {
                        let v = match it.next() {
                            Some(v) => v,
                            None => match kw.iter().find(|k| k.0 == p.name) {
                                Some(k) => k.1.clone(),
                                None => match &p.default {
                                    Some(d) => self.eval(d, &env)?,
                                    None => Value::Null,
                                },
                            },
                        };
                        cx.binds.insert(p.name.clone(), v);
                    }
                    let r = self.sq(cx, body);
                    cx.binds = saved;
                    r
                }
                _ => Err(self.bug("this call can't run inside a query")),
            },
            Expr::Bin(op, a, b, _) => self.sq_bin(cx, *op, a, b),
            Expr::Not(x, _) => {
                let s = self.sq(cx, x)?;
                let (sql, p) = self.truthy_sql(s)?;
                Ok(SE::Sql(format!("NOT ({})", sql), p, Ty::Pred))
            }
            Expr::Neg(x, _) => {
                let (s, p, t) = self.sq(cx, x).and_then(|v| self.se_sql(v))?;
                Ok(SE::Sql(format!("(-{})", s), p, t))
            }
            Expr::Tern(c, a, b, _) => {
                let sc = self.sq(cx, c)?;
                let (cs, mut cp) = self.truthy_sql(sc)?;
                let (as_, ap, at) = self.sq(cx, a).and_then(|v| self.se_sql(v))?;
                let (bs, bp, _) = self.sq(cx, b).and_then(|v| self.se_sql(v))?;
                cp.extend(ap);
                cp.extend(bp);
                Ok(SE::Sql(format!("(CASE WHEN {} THEN {} ELSE {} END)", cs, as_, bs), cp, at))
            }
            Expr::Iff(x, c, _) => {
                let env = cx.env.clone();
                if self.eval(c, &env)?.truthy() {
                    self.sq(cx, x)
                } else {
                    Ok(SE::Outer(Value::Null))
                }
            }
            Expr::Match(Some(subj), arms, _) => {
                let (ss, sp, _) = self.sq(cx, subj).and_then(|v| self.se_sql(v))?;
                let mut sql = String::from("(CASE");
                let mut params = Vec::new();
                for arm in arms.iter() {
                    let res = match arm.body.first() {
                        Some(Stmt::Expr(x)) if arm.body.len() == 1 => x,
                        _ => return Err(self.bug("a match inside a query needs one value per arm")),
                    };
                    let (rs, rp, _) = self.sq(cx, res).and_then(|v| self.se_sql(v))?;
                    if arm.pats.is_empty() {
                        sql.push_str(&format!(" ELSE {}", rs));
                        params.extend(rp);
                    } else {
                        for p in &arm.pats {
                            let pv = match p {
                                Expr::Name(n, _) => self.any_enum_value(n, None).map(SE::Outer),
                                _ => None,
                            };
                            let pv = match pv {
                                Some(v) => v,
                                None => self.sq(cx, p)?,
                            };
                            let (ps, pp, _) = self.se_sql(pv)?;
                            sql.push_str(&format!(" WHEN {} IS {} THEN {}", ss, ps, rs));
                            params.extend(sp.clone());
                            params.extend(pp);
                            params.extend(rp.clone());
                        }
                    }
                }
                sql.push_str(" END)");
                Ok(SE::Sql(sql, params, Ty::Other))
            }
            _ => Err(self.bug("this expression can't run inside a query")),
        }
    }

    fn sq_member(&mut self, cx: &mut Cx, b: SE, name: &str, call: Option<ArgList>) -> XR<SE> {
        match b {
            SE::Outer(v) => {
                let env = cx.env.clone();
                Ok(SE::Outer(self.member(v, name, call, &env)?))
            }
            SE::Rel(r) => self.sq_rel(cx, r, name, call),
            SE::Sql(_, p, Ty::Link) => {
                let ty = if name == "created_at" { Ty::Time } else { Ty::Other };
                Ok(SE::Sql(format!("l.\"{}\"", name), p, ty))
            }
            SE::Sql(s, p, Ty::Row(Some(m2))) => {
                if name == "id" {
                    return Ok(SE::Sql(s, p, Ty::Num));
                }
                let mut sub = cx.sub(m2);
                let inner = match call {
                    None => self.sq_name(&mut sub, name)?,
                    Some(_) => return Err(self.bug(format!("'{}(...)' on a related row can't run inside a query", name))),
                };
                let tm = self.model(m2);
                let a = sub.alias.clone();
                match inner {
                    SE::Sql(is, ip, ity) => {
                        let mut params = ip;
                        params.extend(p);
                        Ok(SE::Sql(format!("(SELECT {} FROM \"{}\" {} WHERE {}.id = {})", is, tm.table, a, a, s), params, ity))
                    }
                    SE::Rel(mut r) => {
                        // a relation of the related row: its owner is the related row's id
                        r.cond = r.cond.replace(&format!("{}.id", a), &s);
                        r.params.extend(p);
                        Ok(SE::Rel(r))
                    }
                    SE::Outer(v) => Ok(SE::Outer(v)),
                }
            }
            SE::Sql(s, p, ty) => {
                let env = cx.env.clone();
                let args = match call {
                    Some(c) => self.eval_args(c.0, &env, &[])?,
                    None => vec![],
                };
                let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
                match name {
                    "contains" | "starts" | "ends" => {
                        let a = arg(0);
                        if a.is_null() {
                            return Ok(SE::Outer(Value::Bool(true)));
                        }
                        let t = self.show(&a).replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                        let pat = match name {
                            "contains" => format!("%{}%", t),
                            "starts" => format!("{}%", t),
                            _ => format!("%{}", t),
                        };
                        let mut params = p;
                        params.push(SqlVal::Text(pat));
                        let sql = match self.dialect() {
                            Dialect::Lite => format!("({} LIKE ? ESCAPE '\\')", s),
                            Dialect::Pg => format!("({} ILIKE ? ESCAPE '\\')", s),
                            Dialect::My => format!("(LOWER({}) LIKE LOWER(?))", s),
                        };
                        Ok(SE::Sql(sql, params, Ty::Pred))
                    }
                    "lower" => Ok(SE::Sql(format!("lower({})", s), p, Ty::Text)),
                    "upper" => Ok(SE::Sql(format!("upper({})", s), p, Ty::Text)),
                    "trim" => Ok(SE::Sql(format!("trim({})", s), p, Ty::Text)),
                    "len" | "length" => Ok(SE::Sql(format!("{}({})", if self.dialect() == Dialect::My { "CHAR_LENGTH" } else { "length" }, s), p, Ty::Num)),
                    "value" | "text" => Ok(SE::Sql(s, p, ty)),
                    "date" if matches!(ty, Ty::Time) && self.dialect() != Dialect::Lite => {
                        let (local, n) = self.local_sql(&s);
                        let params: Vec<SqlVal> = (0..n).flat_map(|_| p.clone()).collect();
                        let sql = if self.dialect() == Dialect::Pg { format!("to_char({}, 'YYYY-MM-DD')", local) } else { format!("DATE_FORMAT({}, '%Y-%m-%d')", local) };
                        Ok(SE::Sql(sql, params, Ty::Date))
                    }
                    "year" | "month" | "day" | "hour" if matches!(ty, Ty::Time | Ty::Date) && self.dialect() != Dialect::Lite => {
                        let (local, n) = if matches!(ty, Ty::Time) {
                            self.local_sql(&s)
                        } else if self.dialect() == Dialect::Pg {
                            (format!("CAST({} AS TIMESTAMP)", s), 1)
                        } else {
                            (format!("CAST({} AS DATETIME)", s), 1)
                        };
                        let params: Vec<SqlVal> = (0..n).flat_map(|_| p.clone()).collect();
                        let sql = if self.dialect() == Dialect::Pg {
                            format!("CAST(EXTRACT({} FROM {}) AS BIGINT)", name.to_uppercase(), local)
                        } else {
                            format!("{}({})", if name == "day" { "DAYOFMONTH".to_string() } else { name.to_uppercase() }, local)
                        };
                        Ok(SE::Sql(sql, params, Ty::Num))
                    }
                    "date" if matches!(ty, Ty::Time) => match self.zone().fixed_min() {
                        Some(off) => Ok(SE::Sql(format!("date({}, '{:+} minutes')", s, off), p, Ty::Date)),
                        None => {
                            let mut params = p.clone();
                            params.extend(p);
                            Ok(SE::Sql(format!("date({}, x_off({}) || ' minutes')", s, s), params, Ty::Date))
                        }
                    },
                    "year" | "month" | "day" | "hour" if matches!(ty, Ty::Time | Ty::Date) => {
                        let f = match name {
                            "year" => "%Y",
                            "month" => "%m",
                            "day" => "%d",
                            _ => "%H",
                        };
                        let fixed = if matches!(ty, Ty::Time) { self.zone().fixed_min() } else { Some(0) };
                        match fixed {
                            Some(off) => Ok(SE::Sql(format!("CAST(strftime('{}', {}, '{:+} minutes') AS INTEGER)", f, s, off), p, Ty::Num)),
                            None => {
                                let mut params = p.clone();
                                params.extend(p);
                                Ok(SE::Sql(format!("CAST(strftime('{}', {}, x_off({}) || ' minutes') AS INTEGER)", f, s, s), params, Ty::Num))
                            }
                        }
                    }
                    _ if matches!(ty, Ty::Json) => {
                        let mut params = p;
                        match self.dialect() {
                            Dialect::Pg => {
                                params.push(SqlVal::Text(name.to_string()));
                                Ok(SE::Sql(format!("(CAST({} AS JSONB) ->> CAST(? AS TEXT))", s), params, Ty::Other))
                            }
                            Dialect::My => {
                                params.push(SqlVal::Text(format!("$.{}", name)));
                                Ok(SE::Sql(format!("JSON_UNQUOTE(JSON_EXTRACT({}, ?))", s), params, Ty::Other))
                            }
                            Dialect::Lite => {
                                params.push(SqlVal::Text(format!("$.{}", name)));
                                Ok(SE::Sql(format!("json_extract({}, ?)", s), params, Ty::Other))
                            }
                        }
                    }
                    _ => Err(self.bug(format!("'.{}' can't run inside a query", name))),
                }
            }
        }
    }

    fn sq_rel(&mut self, cx: &mut Cx, r: Rel, name: &str, call: Option<ArgList>) -> XR<SE> {
        let f = call.and_then(|c| c.0.first()).map(|a| &a.e);
        let cond_of = |me: &mut Self, cx: &mut Cx, r: &Rel, f: Option<&'static Expr>| -> XR<(String, Vec<SqlVal>)> {
            let mut where_ = r.cond.clone();
            let mut params = r.params.clone();
            if let Some(f) = f {
                let mut sub = Cx {
                    model: r.model,
                    alias: r.alias.clone(),
                    depth: cx.depth + 1,
                    env: cx.env.clone(),
                    binds: HashMap::new(),
                    link: false,
                    guard: cx.guard,
                };
                let se = me.sq(&mut sub, f)?;
                if let SE::Outer(Value::Null) = se {
                } else {
                    let (cs, cp) = me.truthy_sql(se)?;
                    where_ = format!("{} AND ({})", where_, cs);
                    params.extend(cp);
                }
            }
            Ok((where_, params))
        };
        match name {
            "any" | "exists" => {
                let (w, p) = cond_of(self, cx, &r, f)?;
                Ok(SE::Sql(format!("EXISTS (SELECT 1 FROM {} WHERE {})", r.from, w), p, Ty::Pred))
            }
            "empty" | "none" => {
                let (w, p) = cond_of(self, cx, &r, f)?;
                Ok(SE::Sql(format!("NOT EXISTS (SELECT 1 FROM {} WHERE {})", r.from, w), p, Ty::Pred))
            }
            "count" => {
                let (w, p) = cond_of(self, cx, &r, f)?;
                Ok(SE::Sql(format!("(SELECT COUNT(*) FROM {} WHERE {})", r.from, w), p, Ty::Num))
            }
            "where" | "filter" => {
                let (w, p) = cond_of(self, cx, &r, f)?;
                Ok(SE::Rel(Rel { cond: w, params: p, ..r }))
            }
            "sum" | "max" | "min" | "avg" => {
                let f = match f {
                    Some(f) => f,
                    None => return Err(self.bug(format!("{} takes a field", name))),
                };
                let mut sub = Cx {
                    model: r.model,
                    alias: r.alias.clone(),
                    depth: cx.depth + 1,
                    env: cx.env.clone(),
                    binds: HashMap::new(),
                    link: false,
                    guard: cx.guard,
                };
                let (fs, fp, ty) = self.sq(&mut sub, f).and_then(|v| self.se_sql(v))?;
                let mut params = fp;
                params.extend(r.params.clone());
                let agg = name.to_uppercase();
                let sql = if name == "sum" {
                    format!("(SELECT COALESCE(SUM({}), 0) FROM {} WHERE {})", fs, r.from, r.cond)
                } else {
                    format!("(SELECT {}({}) FROM {} WHERE {})", agg, fs, r.from, r.cond)
                };
                Ok(SE::Sql(sql, params, ty))
            }
            "map" => {
                let f = match f {
                    Some(f) => f,
                    None => return Err(self.bug("map takes a field")),
                };
                let mut sub = Cx {
                    model: r.model,
                    alias: r.alias.clone(),
                    depth: cx.depth + 1,
                    env: cx.env.clone(),
                    binds: HashMap::new(),
                    link: false,
                    guard: cx.guard,
                };
                let (fs, fp, ty) = self.sq(&mut sub, f).and_then(|v| self.se_sql(v))?;
                let mut params = fp;
                params.extend(r.params.clone());
                Ok(SE::Sql(format!("(SELECT {} FROM {} WHERE {})", fs, r.from, r.cond), params, ty))
            }
            _ => Err(self.bug(format!("'.{}' on a relation can't run inside a query", name))),
        }
    }

    fn sq_bin(&mut self, cx: &mut Cx, op: BinOp, a: &'static Expr, b: &'static Expr) -> XR<SE> {
        match op {
            BinOp::And | BinOp::Or => {
                let l = self.sq(cx, a)?;
                let r = self.sq(cx, b)?;
                // fold constant sides
                if let SE::Outer(v) = &l {
                    return Ok(match (op, v.truthy()) {
                        (BinOp::And, false) => SE::Outer(Value::Bool(false)),
                        (BinOp::Or, true) => SE::Outer(Value::Bool(true)),
                        _ => r,
                    });
                }
                if let SE::Outer(v) = &r {
                    return Ok(match (op, v.truthy()) {
                        (BinOp::And, false) => SE::Outer(Value::Bool(false)),
                        (BinOp::Or, true) => SE::Outer(Value::Bool(true)),
                        _ => l,
                    });
                }
                let (ls, mut lp) = self.truthy_sql(l)?;
                let (rs, rp) = self.truthy_sql(r)?;
                lp.extend(rp);
                Ok(SE::Sql(format!("({} {} {})", ls, if op == BinOp::And { "AND" } else { "OR" }, rs), lp, Ty::Pred))
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let (l, r) = self.sq_pair(cx, a, b)?;
                if let (SE::Outer(x), SE::Outer(y)) = (&l, &r) {
                    let v = self.binop(op, x.clone(), y.clone())?;
                    return Ok(SE::Outer(v));
                }
                if self.dialect() != Dialect::Lite && matches!(op, BinOp::Eq | BinOp::Ne) {
                    return self.eq_sql(op == BinOp::Eq, l, r);
                }
                let (ls, mut lp, lt) = self.se_sql(l)?;
                let (rs, rp, rt) = self.se_sql(r)?;
                lp.extend(rp);
                let (ls, _) = self.pred_value(ls, lt);
                let (rs, _) = self.pred_value(rs, rt);
                let sop = match op {
                    BinOp::Eq => "IS",
                    BinOp::Ne => "IS NOT",
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                Ok(SE::Sql(format!("({} {} {})", ls, sop, rs), lp, Ty::Pred))
            }
            BinOp::In | BinOp::NotIn => {
                let l = self.sq(cx, a)?;
                let hint = match &l {
                    SE::Sql(_, _, Ty::Enum(e)) => Some(*e),
                    _ => None,
                };
                let r = match (b, hint) {
                    (Expr::List(_, _), Some(h)) if !self.refs_row(b, cx) => {
                        let env = cx.env.clone();
                        SE::Outer(self.eval_hint(b, &env, Some(h))?)
                    }
                    _ => self.sq(cx, b)?,
                };
                let not = if op == BinOp::NotIn { "NOT " } else { "" };
                match r {
                    SE::Rel(rel) => {
                        let (ls, lp, _) = self.se_sql(l)?;
                        let mut params = rel.params.clone();
                        params.extend(lp);
                        Ok(SE::Sql(
                            format!("{}EXISTS (SELECT 1 FROM {} WHERE {} AND {}.id = {})", not, rel.from, rel.cond, rel.alias, ls),
                            params,
                            Ty::Pred,
                        ))
                    }
                    SE::Outer(Value::List(items)) => {
                        let items = items.borrow().clone();
                        if items.is_empty() {
                            return Ok(SE::Outer(Value::Bool(op == BinOp::NotIn)));
                        }
                        let (ls, mut lp, _) = self.se_sql(l)?;
                        let marks: Vec<&str> = items.iter().map(|_| "?").collect();
                        for it in &items {
                            lp.push(self.sqlv(it));
                        }
                        Ok(SE::Sql(format!("({} {}IN ({}))", ls, not, marks.join(", ")), lp, Ty::Pred))
                    }
                    SE::Outer(Value::Range(lo, hi)) => {
                        let (ls, lp, _) = self.se_sql(l)?;
                        let mut parts = Vec::new();
                        let mut params = Vec::new();
                        if !lo.is_null() {
                            parts.push(format!("{} >= ?", ls));
                            params.extend(lp.clone());
                            params.push(self.sqlv(&lo));
                        }
                        if !hi.is_null() {
                            parts.push(format!("{} <= ?", ls));
                            params.extend(lp.clone());
                            params.push(self.sqlv(&hi));
                        }
                        if parts.is_empty() {
                            return Ok(SE::Outer(Value::Bool(op == BinOp::In)));
                        }
                        Ok(SE::Sql(format!("{}({})", not, parts.join(" AND ")), params, Ty::Pred))
                    }
                    SE::Outer(Value::Query(q)) => {
                        let (ls, mut lp, _) = self.se_sql(l)?;
                        let (qs, qp) = self.select_sql(&q, "t0.id", true, true);
                        lp.extend(qp);
                        let qs = self.in_subquery(qs, q.limit.is_some() || q.offset.is_some());
                        Ok(SE::Sql(format!("({} {}IN ({}))", ls, not, qs), lp, Ty::Pred))
                    }
                    SE::Sql(rs, rp, Ty::Text) => {
                        let (ls, mut lp, _) = self.se_sql(l)?;
                        lp.extend(rp);
                        let f = if self.dialect() == Dialect::Pg { "strpos" } else { "instr" };
                        Ok(SE::Sql(format!("{}({}({}, {}) > 0)", not, f, rs, ls), lp, Ty::Pred))
                    }
                    SE::Sql(rs, rp, _) => {
                        let (ls, mut lp, _) = self.se_sql(l)?;
                        lp.extend(rp);
                        Ok(SE::Sql(format!("({} {}IN {})", ls, not, rs), lp, Ty::Pred))
                    }
                    SE::Outer(other) => Err(self.bug(format!("'in' inside a query needs a list or relation, not a {}", other.type_name()))),
                }
            }
            BinOp::Coalesce => {
                let (ls, mut lp, lt) = self.sq(cx, a).and_then(|v| self.se_sql(v))?;
                let (rs, rp, _) = self.sq(cx, b).and_then(|v| self.se_sql(v))?;
                lp.extend(rp);
                Ok(SE::Sql(format!("COALESCE({}, {})", ls, rs), lp, lt))
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                let l = self.sq(cx, a)?;
                let r = self.sq(cx, b)?;
                let (ls, mut lp, lt) = self.se_sql(l)?;
                let (rs, rp, _) = self.se_sql(r)?;
                lp.extend(rp);
                let o = match op {
                    BinOp::Add if matches!(lt, Ty::Text) => "||",
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "* 1.0 /",
                    _ => "%",
                };
                Ok(SE::Sql(format!("({} {} {})", ls, o, rs), lp, lt))
            }
        }
    }

    /// Both sides of a comparison; a bare enum value name takes the other side's enum.
    fn sq_pair(&mut self, cx: &mut Cx, a: &'static Expr, b: &'static Expr) -> XR<(SE, SE)> {
        let enum_name = |me: &Self, e: &Expr, cx: &Cx| -> Option<String> {
            if let Expr::Name(n, _) = e {
                if !cx.binds.contains_key(n) && !me.prog.enums_with_value(n).is_empty() {
                    return Some(n.clone());
                }
            }
            None
        };
        if let Some(n) = enum_name(self, b, cx) {
            let l = self.sq(cx, a)?;
            if let SE::Sql(_, _, Ty::Enum(e)) = &l {
                if let Some(v) = self.enum_value(*e, &n) {
                    return Ok((l, SE::Outer(v)));
                }
            }
            let r = self.sq(cx, b)?;
            return Ok((l, r));
        }
        if let Some(n) = enum_name(self, a, cx) {
            let r = self.sq(cx, b)?;
            if let SE::Sql(_, _, Ty::Enum(e)) = &r {
                if let Some(v) = self.enum_value(*e, &n) {
                    return Ok((SE::Outer(v), r));
                }
            }
            let l = self.sq(cx, a)?;
            return Ok((l, r));
        }
        let l = self.sq(cx, a)?;
        let r = self.sq(cx, b)?;
        Ok((l, r))
    }

    fn cx(&self, q: &Query, env: &Env) -> Cx {
        Cx { model: q.model, alias: "t0".into(), depth: 0, env: env.clone(), binds: HashMap::new(), link: q.link.is_some(), guard: 0 }
    }

    /// A `where` condition; None when it is null (ignored).
    pub fn where_sql(&mut self, q: &Query, e: &'static Expr, env: &Env) -> XR<Option<Sql>> {
        let mut cx = self.cx(q, env);
        let se = self.sq(&mut cx, e)?;
        if let SE::Outer(Value::Null) = se {
            return Ok(None);
        }
        let (s, p) = self.truthy_sql(se)?;
        Ok(Some(Sql::new(s, p)))
    }

    pub fn order_sql(&mut self, q: &Query, a: &'static Arg, env: &Env) -> XR<Option<Sql>> {
        let mut cx = self.cx(q, env);
        let se = self.sq(&mut cx, &a.e)?;
        if let SE::Outer(Value::Null) = se {
            return Ok(None);
        }
        let (s, p, _) = self.se_sql(se)?;
        let desc = if a.desc { " DESC" } else { "" };
        if self.dialect() == Dialect::My {
            // MySQL has no NULLS FIRST: sort on "is null" first
            if let Some(first) = a.nulls_first {
                let mut params = p.clone();
                params.extend(p);
                return Ok(Some(Sql::new(format!("({s}) IS NULL{}, {s}{}", if first { " DESC" } else { "" }, desc, s = s), params)));
            }
        }
        let mut sql = s;
        sql.push_str(desc);
        match a.nulls_first {
            Some(true) => sql.push_str(" NULLS FIRST"),
            Some(false) => sql.push_str(" NULLS LAST"),
            None => {}
        }
        Ok(Some(Sql::new(sql, p)))
    }

    // ---------------------------------------------------------------- running queries

    pub fn select_sql(&self, q: &Query, select: &str, order: bool, limit: bool) -> (String, Vec<SqlVal>) {
        let m = self.model(q.model);
        let mut sql = format!("SELECT {} FROM \"{}\" t0", select, m.table);
        let mut params = Vec::new();
        let mut conds: Vec<String> = Vec::new();
        if let Some(l) = &q.link {
            sql.push_str(&format!(" JOIN \"{}\" l ON l.\"{}\" = t0.id", l.table, l.other_col));
            conds.push(format!("l.\"{}\" = ?", l.my_col));
            params.push(l.owner.clone());
        }
        for c in &q.conds {
            conds.push(format!("({})", c.sql));
            params.extend(c.params.iter().cloned());
        }
        if m.soft && !q.trashed {
            conds.push("t0.deleted_at IS NULL".into());
        }
        if !conds.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&conds.join(" AND "));
        }
        if order {
            let ord = if q.random {
                vec![Sql::new(if self.dialect() == Dialect::My { "RAND()" } else { "RANDOM()" }, vec![])]
            } else if !q.order.is_empty() {
                q.order.clone()
            } else if !q.default_order.is_empty() {
                q.default_order.clone()
            } else {
                vec![Sql::new("t0.id", vec![])]
            };
            // nulls come first going up, as in SQLite and MySQL
            let pg = self.dialect() == Dialect::Pg && !q.random;
            let parts: Vec<String> = ord
                .iter()
                .map(|o| {
                    if !pg || o.sql.ends_with(" NULLS FIRST") || o.sql.ends_with(" NULLS LAST") {
                        o.sql.clone()
                    } else if o.sql.ends_with(" DESC") {
                        format!("{} NULLS LAST", o.sql)
                    } else {
                        format!("{} NULLS FIRST", o.sql)
                    }
                })
                .collect();
            for o in &ord {
                params.extend(o.params.iter().cloned());
            }
            sql.push_str(" ORDER BY ");
            sql.push_str(&parts.join(", "));
        }
        if limit {
            if let Some(n) = q.limit {
                sql.push_str(&format!(" LIMIT {}", n));
                if let Some(o) = q.offset {
                    sql.push_str(&format!(" OFFSET {}", o));
                }
            } else if let Some(o) = q.offset {
                sql.push_str(&match self.dialect() {
                    Dialect::Lite => format!(" LIMIT -1 OFFSET {}", o),
                    Dialect::Pg => format!(" OFFSET {}", o),
                    Dialect::My => format!(" LIMIT 18446744073709551615 OFFSET {}", o),
                });
            }
        }
        (sql, params)
    }

    pub fn dberr(&self, e: DbErr) -> Flow {
        let msg = e.msg.clone();
        if let Some(col) = e.unique.clone() {
            let col = col.split(',').next().unwrap_or("").trim().to_string();
            let field = col.trim_end_matches("_id").to_string();
            let mut er = ErrVal::new("validation_failed", 422);
            let label = field.replace('_', " ");
            let m = if self.prog.app.locale == "ar" { format!("قيمة {} مستخدمة من قبل.", label) } else { format!("The {} has already been taken.", label) };
            er.errors.push((field, m));
            return Flow::Err(Rc::new(er));
        }
        self.bug(format!("database: {}", msg))
    }

    pub fn run_rows(&mut self, m: u32, sql: &str, params: &[SqlVal]) -> XR<Vec<Value>> {
        if self.sh.sql_log {
            eprintln!("sql: {} {:?}", sql, params);
        }
        let r = self.db.query(sql, params).map_err(|e| self.dberr(e))?;
        let names = r.cols;
        Ok(r.rows.into_iter().map(|vals| self.make_row(m, &names, vals)).collect())
    }

    pub fn from_sql(&self, k: &Kind, v: SqlVal) -> Value {
        if let SqlVal::Null = v {
            return Value::Null;
        }
        match k {
            Kind::Scalar(sc) => match (sc, v) {
                (Sc::Int, SqlVal::Integer(n)) => Value::Int(n),
                (Sc::Int, SqlVal::Real(n)) => Value::Int(n as i64),
                (Sc::Num, SqlVal::Integer(n)) => Value::Num(n as f64),
                (Sc::Num, SqlVal::Real(n)) => Value::Num(n),
                (Sc::Bool, SqlVal::Integer(n)) => Value::Bool(n != 0),
                (Sc::Dur, SqlVal::Integer(n)) => Value::Dur(n),
                (Sc::Time, SqlVal::Text(s)) => tu::parse_time(&s, 0).map(Value::Time).unwrap_or(Value::Null),
                (Sc::Date, SqlVal::Text(s)) => tu::parse_date(&s).map(Value::Date).unwrap_or(Value::Null),
                (Sc::Phone, SqlVal::Text(s)) => Value::Phone(Rc::from(s.as_str())),
                (Sc::Password, SqlVal::Text(s)) => Value::Password(Rc::from(s.as_str())),
                (Sc::Json, SqlVal::Text(s)) => serde_json::from_str(&s).map(|j| crate::out::from_json(&j)).unwrap_or(Value::Null),
                (Sc::Image | Sc::File, SqlVal::Text(s)) => match serde_json::from_str::<serde_json::Value>(&s) {
                    Ok(j) => file_from_json(&j, *sc == Sc::Image),
                    Err(_) => Value::Null,
                },
                (_, SqlVal::Text(s)) => text(&s),
                (_, SqlVal::Integer(n)) => Value::Int(n),
                (_, SqlVal::Real(n)) => Value::Num(n),
                _ => Value::Null,
            },
            Kind::Enum(n) => {
                let s = match v {
                    SqlVal::Text(s) => s,
                    SqlVal::Integer(i) => i.to_string(),
                    _ => return Value::Null,
                };
                match self.enum_idx(n).and_then(|e| self.enum_value(e, &s)) {
                    Some(x) => x,
                    None => text(&s),
                }
            }
            Kind::Record(_) | Kind::List(_) | Kind::Map => match v {
                SqlVal::Text(s) => {
                    let j: serde_json::Value = serde_json::from_str(&s).unwrap_or(serde_json::Value::Null);
                    let val = crate::out::from_json(&j);
                    if let Kind::Record(t) = k {
                        self.fill_record(t, &val);
                    }
                    if let Kind::List(inner) = k {
                        if let (Kind::Record(t), Value::List(l)) = (inner.as_ref(), &val) {
                            for x in l.borrow().iter() {
                                self.fill_record(t, x);
                            }
                        }
                        if let Kind::Enum(en) = inner.as_ref() {
                            if let (Some(e), Value::List(l)) = (self.enum_idx(en), &val) {
                                let items: Vec<Value> = l.borrow().iter().map(|x| self.enum_value(e, &self.show(x)).unwrap_or(x.clone())).collect();
                                return list(items);
                            }
                        }
                    }
                    val
                }
                _ => Value::Null,
            },
            _ => match v {
                SqlVal::Integer(n) => Value::Int(n),
                SqlVal::Real(n) => Value::Num(n),
                SqlVal::Text(s) => text(&s),
                _ => Value::Null,
            },
        }
    }

    /// A stored record gets every field of its type (missing ones are null) and its enum values back.
    pub fn fill_record(&self, t: &str, v: &Value) {
        let (fields, m) = match (self.prog.types.get(t), v) {
            (Some(f), Value::Map(m)) => (f, m),
            _ => return,
        };
        let mut mb = m.borrow_mut();
        for f in fields {
            let cur = mb.get(&f.name).cloned();
            match (cur, &f.kind) {
                (None, _) => {
                    mb.insert(f.name.clone(), Value::Null);
                }
                (Some(Value::Text(s)), Kind::Enum(en)) => {
                    if let Some(x) = self.enum_idx(en).and_then(|e| self.enum_value(e, &s)) {
                        mb.insert(f.name.clone(), x);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn make_row(&mut self, m: u32, names: &[String], vals: Vec<SqlVal>) -> Value {
        let md = self.model(m);
        let mut out = IndexMap::new();
        for (n, v) in names.iter().zip(vals) {
            let val = if n == "id" {
                match v {
                    SqlVal::Integer(i) => Value::Int(i),
                    SqlVal::Text(s) => text(&s),
                    _ => Value::Null,
                }
            } else if n == "created_at" || n == "updated_at" || n == "deleted_at" {
                match v {
                    SqlVal::Text(s) => tu::parse_time(&s, 0).map(Value::Time).unwrap_or(Value::Null),
                    _ => Value::Null,
                }
            } else if let Some(f) = md.field_by_column(n) {
                match &f.kind {
                    Kind::BelongsTo(_) | Kind::Extern(_) => match v {
                        SqlVal::Integer(i) => Value::Int(i),
                        SqlVal::Text(s) => text(&s),
                        _ => Value::Null,
                    },
                    k => self.from_sql(k, v),
                }
            } else {
                continue;
            };
            out.insert(n.clone(), val);
        }
        let key = (m, out.get("id").map(|x| self.show(x)).unwrap_or_default());
        if let Some(Value::Row(r)) = self.cache.get(&key) {
            return Value::Row(r.clone());
        }
        let row = Value::Row(Rc::new(std::cell::RefCell::new(RowData {
            model: m,
            orig: out.clone(),
            vals: out,
            exists: true,
            rels: HashMap::new(),
            changed: vec![],
            created: false,
        })));
        self.cache.insert(key, row.clone());
        row
    }

    pub fn query_rows(&mut self, q: &Query) -> XR<Vec<Value>> {
        let (sql, params) = self.select_sql(q, "t0.*", true, true);
        self.run_rows(q.model, &sql, &params)
    }

    pub fn scalar(&mut self, sql: &str, params: &[SqlVal]) -> XR<SqlVal> {
        if self.sh.sql_log {
            eprintln!("sql: {} {:?}", sql, params);
        }
        self.db.scalar(sql, params).map_err(|e| self.dberr(e))
    }

    /// Runs an INSERT into a table with whole-number ids and gives the new row's id.
    pub fn insert_sql(&mut self, sql: &str, params: &[SqlVal]) -> XR<i64> {
        if self.sh.sql_log {
            eprintln!("sql: {} {:?}", sql, params);
        }
        self.db.insert_id(sql, params).map_err(|e| self.dberr(e))
    }

    pub fn exec_sql(&mut self, sql: &str, params: &[SqlVal]) -> XR<usize> {
        if self.sh.sql_log {
            eprintln!("sql: {} {:?}", sql, params);
        }
        self.db.exec(sql, params).map(|n| n as usize).map_err(|e| self.dberr(e))
    }

    pub fn query_count(&mut self, q: &Query) -> XR<i64> {
        let (sql, params) = if q.limit.is_some() || q.offset.is_some() {
            let (s, p) = self.select_sql(q, "t0.id", true, true);
            (format!("SELECT COUNT(*) FROM ({}) AS xq", s), p)
        } else {
            self.select_sql(q, "COUNT(*)", false, false)
        };
        Ok(match self.scalar(&sql, &params)? {
            SqlVal::Integer(n) => n,
            _ => 0,
        })
    }

    pub fn query_exists(&mut self, q: &Query) -> XR<bool> {
        let (s, p) = self.select_sql(q, "1", false, true);
        let sql = format!("SELECT EXISTS ({})", s);
        Ok(matches!(self.scalar(&sql, &p)?, SqlVal::Integer(1)))
    }

    fn ids_subquery(&self, q: &Query) -> (String, Vec<SqlVal>) {
        let limited = q.limit.is_some() || q.offset.is_some();
        let (s, p) = self.select_sql(q, "t0.id", limited, limited);
        (self.in_subquery(s, true), p)
    }

    pub fn find_by_id(&mut self, m: u32, id: &Value, trashed: bool) -> XR<Value> {
        if id.is_null() {
            return Ok(Value::Null);
        }
        let key = (m, self.show(id));
        if let Some(v) = self.cache.get(&key) {
            return Ok(v.clone());
        }
        let mut q = Query::all(m);
        q.trashed = trashed;
        q.conds.push(Sql::new("t0.id = ?", vec![self.sqlv(id)]));
        q.limit = Some(1);
        Ok(self.query_rows(&q)?.into_iter().next().unwrap_or(Value::Null))
    }

    // ---------------------------------------------------------------- rows

    pub fn field_hint(&self, o: &Value, f: &str) -> Option<u32> {
        if let Value::Row(r) = o {
            let m = r.borrow().model;
            return self.model(m).field(f).and_then(|fd| self.kind_hint(&fd.kind));
        }
        None
    }

    pub fn convert(&mut self, f: &Field, v: Value) -> XR<Value> {
        if v.is_null() {
            return Ok(Value::Null);
        }
        Ok(match &f.kind {
            Kind::Scalar(sc) => match (sc, &v) {
                (Sc::Password, Value::Text(t)) => {
                    let h = bcrypt::hash(t.as_ref(), self.sh.bcrypt_cost).map_err(|e| self.bug(e.to_string()))?;
                    Value::Password(Rc::from(h.as_str()))
                }
                (Sc::Password, Value::Password(_)) => v,
                (Sc::Phone, Value::Text(t)) => match crate::phone::normalize(t, &self.prog.app.region, f.mobile) {
                    Some(p) => Value::Phone(Rc::from(p.as_str())),
                    None => return Err(self.bug(format!("'{}' is not a phone number", t))),
                },
                (Sc::Time, Value::Text(t)) => self.parse_local(t).map(Value::Time).ok_or_else(|| self.bug(format!("'{}' is not a time", t)))?,
                (Sc::Time, Value::Date(d)) => Value::Time(self.zone().date_start(*d)),
                (Sc::Date, Value::Text(t)) => tu::parse_date(t).map(Value::Date).ok_or_else(|| self.bug(format!("'{}' is not a date", t)))?,
                (Sc::Date, Value::Time(t)) => Value::Date(self.zone().local_date(*t)),
                (Sc::Int, Value::Num(n)) => Value::Int(n.round() as i64),
                (Sc::Int, Value::Text(t)) => t.trim().parse().map(Value::Int).map_err(|_| self.bug(format!("'{}' is not a whole number", t)))?,
                (Sc::Num, Value::Int(n)) => Value::Num(*n as f64),
                (Sc::Num, Value::Text(t)) => t.trim().parse().map(Value::Num).map_err(|_| self.bug(format!("'{}' is not a number", t)))?,
                (Sc::Bool, _) => Value::Bool(v.truthy()),
                (Sc::Text | Sc::Email | Sc::Url | Sc::Color, Value::Text(t)) => {
                    if t.is_empty() {
                        Value::Null
                    } else {
                        v
                    }
                }
                (Sc::Text | Sc::Email | Sc::Url | Sc::Color, _) => text(&self.show(&v)),
                _ => v,
            },
            Kind::Enum(n) => match &v {
                Value::Enum(..) => v,
                Value::Text(t) => match self.enum_idx(n).and_then(|e| self.enum_value(e, t)) {
                    Some(x) => x,
                    None => return Err(self.bug(format!("'{}' is not a value of {}", t, n))),
                },
                _ => return Err(self.bug(format!("{} needs a value of {}", f.name, n))),
            },
            _ => v,
        })
    }

    pub fn set_field(&mut self, row: &Value, name: &str, v: Value) -> XR<()> {
        let r = match row {
            Value::Row(r) => r.clone(),
            _ => return Err(self.bug("not a row")),
        };
        let m = r.borrow().model;
        let md = self.model(m);
        if let Some(f) = md.field(name) {
            match &f.kind {
                Kind::BelongsTo(_) | Kind::Extern(_) => {
                    let col = f.column();
                    let id = match &v {
                        Value::Row(x) => x.borrow().vals.get("id").cloned().unwrap_or(Value::Null),
                        Value::Null => Value::Null,
                        other => other.clone(),
                    };
                    let mut rb = r.borrow_mut();
                    rb.vals.insert(col, id);
                    if let Value::Row(_) = v {
                        rb.rels.insert(name.to_string(), v);
                    } else {
                        rb.rels.remove(name);
                    }
                    return Ok(());
                }
                Kind::HasMany(..) | Kind::Link(..) | Kind::ExternMany(_) => {
                    return Err(self.bug(format!("'{}' is a list of rows: change it with .add/.remove or create the rows", name)))
                }
                _ => {
                    let cv = self.convert(f, v)?;
                    r.borrow_mut().vals.insert(f.column(), cv);
                    return Ok(());
                }
            }
        }
        if md.fields.iter().any(|f| f.is_column() && f.column() == name) || name == "deleted_at" {
            r.borrow_mut().vals.insert(name.to_string(), v);
            return Ok(());
        }
        Err(self.bug(format!("{} has no field '{}'", md.name, name)))
    }

    /// Positional bare names and kwargs of create/update, with enum hints from the model's fields.
    pub fn write_args(&mut self, m: u32, call: Option<ArgList>, env: &Env) -> XR<Vec<(String, Value)>> {
        let md = self.model(m);
        let mut out = Vec::new();
        if let Some((args, kwargs)) = call {
            for a in args {
                match &a.e {
                    Expr::Name(n, _) => {
                        let v = self.lookup(env, n)?;
                        out.push((n.clone(), v));
                    }
                    Expr::Member(_, n, _, _) => {
                        let v = self.eval(&a.e, env)?;
                        out.push((n.clone(), v));
                    }
                    _ => return Err(self.bug("write fields as name: value (or a bare variable with the field's name)")),
                }
            }
            for (k, e) in kwargs {
                let hint = md.field(k).and_then(|f| self.kind_hint(&f.kind));
                let v = self.eval_hint(e, env, hint)?;
                out.push((k.clone(), v));
            }
        }
        Ok(out)
    }

    pub fn new_row(&mut self, m: u32, vals: Vec<(String, Value)>) -> XR<Value> {
        let md = self.model(m);
        let row = Value::Row(Rc::new(std::cell::RefCell::new(RowData {
            model: m,
            vals: IndexMap::new(),
            orig: IndexMap::new(),
            exists: false,
            rels: HashMap::new(),
            changed: vec![],
            created: false,
        })));
        let given: Vec<String> = vals.iter().map(|v| v.0.clone()).collect();
        for (k, v) in vals {
            self.set_field(&row, &k, v)?;
        }
        let env = new_env(None, Some(row.clone()), true);
        for f in md.fields.iter().filter(|f| f.is_column()) {
            if given.contains(&f.name) || given.contains(&f.column()) {
                continue;
            }
            let v = match &f.default {
                Some(d) => {
                    let h = self.kind_hint(&f.kind);
                    self.eval_hint(d, &env, h)?
                }
                None => Value::Null,
            };
            if v.is_null() && !f.nullable && f.default.is_none() {
                return Err(self.bug(format!("{} needs '{}'", md.name, f.name)));
            }
            self.set_field(&row, &f.name, v)?;
        }
        Ok(row)
    }

    pub fn create(&mut self, m: u32, vals: Vec<(String, Value)>) -> XR<Value> {
        let row = self.new_row(m, vals)?;
        self.save_row(&row)?;
        Ok(row)
    }

    pub fn save_row(&mut self, row: &Value) -> XR<bool> {
        let r = match row {
            Value::Row(r) => r.clone(),
            _ => return Err(self.bug("not a row")),
        };
        let m = r.borrow().model;
        let md = self.model(m);
        let now = tu::now_ms();
        let exists = r.borrow().exists;
        // files: bytes not stored yet are stored now, and uploads the row takes stay
        let file_cols: Vec<(String, bool)> = md
            .fields
            .iter()
            .filter_map(|f| match &f.kind {
                Kind::Scalar(Sc::Image) => Some((f.column(), true)),
                Kind::Scalar(Sc::File) => Some((f.column(), false)),
                _ => None,
            })
            .collect();
        for (col, public) in &file_cols {
            let cur = r.borrow().vals.get(col).cloned();
            if let Some(Value::File(f)) = cur {
                let held = self.hold_file(&f, *public)?;
                if !Rc::ptr_eq(&held, &f) {
                    r.borrow_mut().vals.insert(col.clone(), Value::File(held));
                }
            }
        }
        let changed: Vec<String> = {
            let rb = r.borrow();
            rb.vals
                .iter()
                .filter(|(k, v)| *k != "id" && *k != "created_at" && *k != "updated_at" && rb.orig.get(*k).map_or(true, |o| !self.equals(o, v)))
                .map(|(k, _)| k.clone())
                .collect()
        };
        if exists && changed.is_empty() {
            return Ok(false);
        }
        if !exists {
            if md.ulid {
                r.borrow_mut().vals.insert("id".into(), text(&ulid()));
            }
            {
                let mut rb = r.borrow_mut();
                rb.vals.insert("created_at".into(), Value::Time(now));
                rb.vals.insert("updated_at".into(), Value::Time(now));
            }
            let (cols, params): (Vec<String>, Vec<SqlVal>) = {
                let rb = r.borrow();
                rb.vals.iter().map(|(k, v)| (format!("\"{}\"", k), self.sqlv(v))).unzip()
            };
            let marks: Vec<&str> = cols.iter().map(|_| "?").collect();
            let sql = format!("INSERT INTO \"{}\" ({}) VALUES ({})", md.table, cols.join(", "), marks.join(", "));
            if md.ulid {
                self.exec_sql(&sql, &params)?;
            } else {
                let id = self.insert_sql(&sql, &params)?;
                r.borrow_mut().vals.insert("id".into(), Value::Int(id));
            }
            let key = (m, r.borrow().vals.get("id").map(|x| self.show(x)).unwrap_or_default());
            self.cache.insert(key, row.clone());
        } else {
            r.borrow_mut().vals.insert("updated_at".into(), Value::Time(now));
            let (sets, mut params): (Vec<String>, Vec<SqlVal>) = {
                let rb = r.borrow();
                let mut cols: Vec<String> = changed.clone();
                cols.push("updated_at".into());
                cols.iter().map(|k| (format!("\"{}\" = ?", k), self.sqlv(rb.vals.get(k).unwrap_or(&Value::Null)))).unzip()
            };
            params.push(self.sqlv(r.borrow().vals.get("id").unwrap_or(&Value::Null)));
            let sql = format!("UPDATE \"{}\" SET {} WHERE id = ?", md.table, sets.join(", "));
            self.exec_sql(&sql, &params)?;
            // a replaced or cleared file goes
            for (col, _) in &file_cols {
                if !changed.contains(col) {
                    continue;
                }
                let old = r.borrow().orig.get(col).cloned();
                if let Some(Value::File(f)) = old {
                    self.drop_file(&f.path);
                }
            }
        }
        {
            let mut rb = r.borrow_mut();
            rb.orig = rb.vals.clone();
            rb.changed = changed;
            rb.created = !exists;
            rb.exists = true;
        }
        let ev = if exists { "update" } else { "create" };
        self.run_hooks(row, ev, !exists)?;
        self.run_hooks(row, "save", !exists)?;
        Ok(true)
    }

    fn run_hooks(&mut self, row: &Value, ev: &str, created: bool) -> XR<()> {
        let m = match row {
            Value::Row(r) => r.borrow().model,
            _ => return Ok(()),
        };
        let md = self.model(m);
        for (e, body) in &md.hooks {
            if e == ev {
                let env = new_env(None, Some(row.clone()), true);
                set_var(&env, "created", Value::Bool(created));
                // errors inside the hook name the model's file
                let saved = (self.file, self.line);
                self.file = md.file;
                let res = self.exec_block(body, &env);
                self.file = saved.0;
                match res {
                    Ok(_) | Err(Flow::Ret(_)) => {
                        self.line = saved.1;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    pub fn delete_row(&mut self, row: &Value) -> XR<bool> {
        let r = match row {
            Value::Row(r) => r.clone(),
            _ => return Err(self.bug("not a row")),
        };
        if !r.borrow().exists {
            return Ok(false);
        }
        let m = r.borrow().model;
        let md = self.model(m);
        let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
        let idv = self.sqlv(&id);
        self.run_hooks(row, "delete", false)?;
        if md.soft {
            let now = tu::now_ms();
            self.exec_sql(&format!("UPDATE \"{}\" SET deleted_at = ? WHERE id = ?", md.table), &[SqlVal::Text(tu::store_time(now)), idv])?;
            r.borrow_mut().vals.insert("deleted_at".into(), Value::Time(now));
            return Ok(true);
        }
        // rows that point to this one
        for (mi, other) in self.prog.models.iter().enumerate() {
            if other.ext {
                continue;
            }
            for f in &other.fields {
                if !matches!(&f.kind, Kind::BelongsTo(t) if *t == md.name) {
                    continue;
                }
                let col = f.column();
                let action = f.on_delete.clone().unwrap_or_else(|| if f.nullable { "null".into() } else { "cascade".into() });
                match action.as_str() {
                    "null" => {
                        self.exec_sql(&format!("UPDATE \"{}\" SET \"{}\" = NULL WHERE \"{}\" = ?", other.table, col, col), &[idv.clone()])?;
                    }
                    "restrict" => {
                        let n = self.scalar(&format!("SELECT COUNT(*) FROM \"{}\" WHERE \"{}\" = ?", other.table, col), &[idv.clone()])?;
                        if !matches!(n, SqlVal::Integer(0)) {
                            let mut e = ErrVal::new("has_dependents", 409);
                            e.data = map_of(vec![("model", text(&other.name))]);
                            return Err(Flow::Err(Rc::new(e)));
                        }
                    }
                    _ => {
                        let mut q = Query::all(mi as u32);
                        q.trashed = true;
                        q.conds.push(Sql::new(format!("t0.\"{}\" = ?", col), vec![idv.clone()]));
                        let kids = self.query_rows(&q)?;
                        for k in kids {
                            self.delete_row(&k)?;
                        }
                    }
                }
            }
            for f in &other.fields {
                if let Kind::Link(t, li) = &f.kind {
                    if mi as u32 == m {
                        self.exec_sql(&format!("DELETE FROM \"{}\" WHERE \"{}\" = ?", li.table, li.my_col), &[idv.clone()])?;
                    } else if *t == md.name {
                        self.exec_sql(&format!("DELETE FROM \"{}\" WHERE \"{}\" = ?", li.table, li.other_col), &[idv.clone()])?;
                    }
                }
            }
        }
        if self.is_auth_model(m) {
            self.exec_sql("DELETE FROM x_tokens WHERE user_id = ?", &[idv.clone()])?;
        }
        self.exec_sql(&format!("DELETE FROM \"{}\" WHERE id = ?", md.table), &[idv])?;
        // its files go with it
        let files: Vec<String> = md
            .fields
            .iter()
            .filter(|f| matches!(f.kind, Kind::Scalar(Sc::Image | Sc::File)))
            .filter_map(|f| match r.borrow().vals.get(&f.column()) {
                Some(Value::File(fv)) => Some(fv.path.clone()),
                _ => None,
            })
            .collect();
        for p in files {
            self.drop_file(&p);
        }
        r.borrow_mut().exists = false;
        self.cache.remove(&(m, self.show(&id)));
        Ok(true)
    }

    // ---------------------------------------------------------------- members of rows

    pub fn row_member(&mut self, v: Value, name: &str, call: Option<ArgList>, env: &Env) -> XR<Value> {
        let r = match &v {
            Value::Row(r) => r.clone(),
            _ => unreachable!(),
        };
        let m = r.borrow().model;
        let md = self.model(m);
        match name {
            "save" => return self.save_row(&v).map(Value::Bool),
            "update" => {
                let vals = self.write_args(m, call, env)?;
                for (k, x) in vals {
                    self.set_field(&v, &k, x)?;
                }
                self.save_row(&v)?;
                return Ok(v);
            }
            "delete" => return self.delete_row(&v).map(Value::Bool),
            "refresh" => {
                let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
                let mut q = Query::all(m);
                q.trashed = true;
                q.conds.push(Sql::new("t0.id = ?", vec![self.sqlv(&id)]));
                let (sql, params) = self.select_sql(&q, "t0.*", false, false);
                self.cache.remove(&(m, self.show(&id)));
                let fresh = self.run_rows(m, &sql, &params)?;
                self.cache.insert((m, self.show(&id)), v.clone());
                if let Some(Value::Row(f)) = fresh.first() {
                    let vals = f.borrow().vals.clone();
                    let mut rb = r.borrow_mut();
                    rb.vals = vals.clone();
                    rb.orig = vals;
                    rb.rels.clear();
                }
                return Ok(v);
            }
            "inc" | "dec" => {
                let (args, _) = call.unwrap_or((&[], &[]));
                let f = match args.first().map(|a| &a.e) {
                    Some(Expr::Name(f, _)) => f.clone(),
                    _ => return Err(self.bug(format!("{} takes a field name", name))),
                };
                let n = match args.get(1) {
                    Some(a) => self.eval(&a.e, env)?,
                    None => Value::Int(1),
                };
                let col = md.field(&f).map(|x| x.column()).unwrap_or(f.clone());
                let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
                let greatest = if self.dialect() == Dialect::Lite { "MAX" } else { "GREATEST" };
                let expr = if name == "inc" { format!("COALESCE(\"{c}\", 0) + ?", c = col) } else { format!("{g}(COALESCE(\"{c}\", 0) - ?, 0)", g = greatest, c = col) };
                let params = [self.sqlv(&n), SqlVal::Text(tu::store_time(tu::now_ms())), self.sqlv(&id)];
                let nv = if self.dialect() == Dialect::My {
                    // MySQL has no RETURNING: change, then read
                    self.exec_sql(&format!("UPDATE \"{}\" SET \"{}\" = {}, updated_at = ? WHERE id = ?", md.table, col, expr), &params)?;
                    self.scalar(&format!("SELECT \"{}\" FROM \"{}\" WHERE id = ?", col, md.table), &[self.sqlv(&id)])?
                } else {
                    self.scalar(&format!("UPDATE \"{}\" SET \"{}\" = {}, updated_at = ? WHERE id = ? RETURNING \"{}\"", md.table, col, expr, col), &params)?
                };
                let fk = md.field(&f).map(|x| x.kind.clone()).unwrap_or(Kind::Scalar(Sc::Int));
                let val = self.from_sql(&fk, nv);
                let mut rb = r.borrow_mut();
                rb.vals.insert(col.clone(), val.clone());
                rb.orig.insert(col, val);
                return Ok(Value::Int(1));
            }
            "out" => {
                let (args, kwargs) = call.unwrap_or((&[], &[]));
                let shape = match args.first().map(|a| &a.e) {
                    Some(Expr::Name(s, _)) => s.clone(),
                    _ => String::new(),
                };
                let kw = self.eval_kwargs(kwargs, env, None)?;
                let j = self.out_row(&v, &shape, kw)?;
                return Ok(crate::out::from_json(&j));
            }
            "exists" => return Ok(Value::Bool(r.borrow().exists)),
            _ => {}
        }
        if let Some(f) = md.field(name) {
            match &f.kind {
                Kind::BelongsTo(t) => {
                    if let Some(x) = r.borrow().rels.get(name) {
                        return Ok(x.clone());
                    }
                    let id = r.borrow().vals.get(&f.column()).cloned().unwrap_or(Value::Null);
                    let tm = self.model_idx(t).unwrap();
                    let row = self.find_by_id(tm, &id, true)?;
                    if !row.is_null() {
                        r.borrow_mut().rels.insert(name.to_string(), row.clone());
                    }
                    return Ok(row);
                }
                Kind::HasMany(t, back) => {
                    let tm = self.model_idx(t).unwrap();
                    let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
                    let mut q = Query::all(tm);
                    q.conds.push(Sql::new(format!("t0.\"{}_id\" = ?", back), vec![self.sqlv(&id)]));
                    q.parent = Some((format!("{}_id", back), back.clone(), self.sqlv(&id)));
                    for o in &f.order {
                        let tmd = self.model(tm);
                        let col = tmd.field(&o.field).map(|x| x.column()).unwrap_or(o.field.clone());
                        q.default_order.push(Sql::new(format!("t0.\"{}\"{}", col, if o.desc { " DESC" } else { "" }), vec![]));
                    }
                    let q = self.apply_call_on_query(q, call, env)?;
                    return Ok(q);
                }
                Kind::Link(t, li) => {
                    let tm = self.model_idx(t).unwrap();
                    let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
                    let mut q = Query::all(tm);
                    q.link = Some(LinkCtx { table: li.table.clone(), my_col: li.my_col.clone(), other_col: li.other_col.clone(), owner: self.sqlv(&id) });
                    for o in &f.order {
                        q.default_order.push(Sql::new(format!("t0.\"{}\"{}", o.field, if o.desc { " DESC" } else { "" }), vec![]));
                    }
                    return self.apply_call_on_query(q, call, env);
                }
                Kind::Extern(t) | Kind::ExternMany(t) => {
                    return Err(self.bug(format!("{} is an extern model: '{}' can't be loaded here", t, name)));
                }
                _ => {
                    let val = r.borrow().vals.get(&f.column()).cloned().unwrap_or(Value::Null);
                    if let Some(c) = call {
                        if !c.0.is_empty() || !c.1.is_empty() {
                            return Err(self.bug(format!("'{}' is a field, not a function", name)));
                        }
                    }
                    return Ok(val);
                }
            }
        }
        if let Some(x) = r.borrow().vals.get(name) {
            return Ok(x.clone());
        }
        if ROW_COLS.contains(&name) {
            return Ok(Value::Null);
        }
        if let Some(e) = md.computed(name) {
            let env2 = new_env(None, Some(v.clone()), true);
            let saved = (self.file, self.line);
            self.file = md.file;
            let r = self.eval(e, &env2);
            self.file = saved.0;
            if r.is_ok() {
                self.line = saved.1;
            }
            return r;
        }
        if let Some(f) = md.fns.get(name) {
            let (args, kwargs) = call.unwrap_or((&[], &[]));
            let hints = self.param_hints(f);
            let a = self.eval_args(args, env, &hints)?;
            let kw = self.eval_kwargs(kwargs, env, Some(f))?;
            return self.call_fn(f, Some(v.clone()), a, kw, None);
        }
        if name == "is_admin" && self.is_auth_model(m) {
            if let Some(adm) = self.prog.auth.as_ref().and_then(|a| a.admin.as_ref()) {
                let env2 = new_env(None, Some(v.clone()), true);
                return Ok(Value::Bool(self.eval(adm, &env2)?.truthy()));
            }
            return Ok(Value::Bool(false));
        }
        Err(self.bug(format!("{} has no field '{}'", md.name, name)))
    }

    fn apply_call_on_query(&mut self, q: Query, call: Option<ArgList>, env: &Env) -> XR<Value> {
        match call {
            Some((args, kwargs)) if !args.is_empty() || !kwargs.is_empty() => {
                let _ = env;
                Err(self.bug("a relation is not a function: use .where(...)"))
            }
            _ => Ok(Value::Query(Rc::new(q))),
        }
    }

    // ---------------------------------------------------------------- model and query methods

    pub fn model_method(&mut self, m: u32, name: &str, call: Option<ArgList>, env: &Env) -> XR<Value> {
        let mname = &self.prog.models[m as usize].name;
        if self.prog.extern_models.contains(mname) {
            return Err(self.bug(format!(
                "{} is an extern model: its data lives outside this program, so '{}.{}' can't run here",
                mname, mname, name
            )));
        }
        match name {
            "create" => {
                let vals = self.write_args(m, call, env)?;
                self.create(m, vals)
            }
            "add" => {
                let vals = self.write_args(m, call, env)?;
                let row = self.new_row(m, vals)?;
                match self.save_row(&row) {
                    Ok(_) => Ok(Value::Bool(true)),
                    Err(Flow::Err(e)) if e.code == "validation_failed" => Ok(Value::Bool(false)),
                    Err(e) => Err(e),
                }
            }
            "new" => {
                let vals = self.write_args(m, call, env)?;
                self.new_row(m, vals)
            }
            "name" => Ok(text(&self.model(m).name)),
            _ => self.query_method(Query::all(m), name, call, env),
        }
    }

    fn page_params(&self) -> (i64, i64) {
        let get = |k: &str| -> Option<i64> {
            let r = self.req.as_ref()?;
            match r.input.get(k)? {
                serde_json::Value::Number(n) => n.as_i64(),
                serde_json::Value::String(s) => s.trim().parse().ok(),
                _ => None,
            }
        };
        let page = get("page").unwrap_or(1).max(1);
        let per = get("per_page").unwrap_or(20).clamp(1, 50);
        (page, per)
    }

    pub fn query_method(&mut self, q: Query, name: &str, call: Option<ArgList>, env: &Env) -> XR<Value> {
        let (args, kwargs): ArgList = call.unwrap_or((&[], &[]));
        let first = args.first().map(|a| &a.e);
        match name {
            "where" => {
                let mut q = q;
                for a in args {
                    if let Some(c) = self.where_sql(&q, &a.e, env)? {
                        q.conds.push(c);
                    }
                }
                for (k, e) in kwargs {
                    let v = self.eval(e, env)?;
                    let c = self.field_eq(&q, k, &v)?;
                    q.conds.push(c);
                }
                Ok(Value::Query(Rc::new(q)))
            }
            "filter" => {
                let mut q = q;
                for a in args {
                    match &a.e {
                        Expr::Name(n, _) if self.is_local(env, n) => {
                            let v = self.lookup(env, n)?;
                            if v.is_null() {
                                continue;
                            }
                            let c = self.field_eq(&q, n, &v)?;
                            q.conds.push(c);
                        }
                        e => {
                            if let Some(c) = self.where_sql(&q, e, env)? {
                                q.conds.push(c);
                            }
                        }
                    }
                }
                Ok(Value::Query(Rc::new(q)))
            }
            "order" => {
                let mut q = q;
                for a in args {
                    if let Some(o) = self.order_sql(&q, a, env)? {
                        q.order.push(o);
                    }
                }
                Ok(Value::Query(Rc::new(q)))
            }
            "order_as" => {
                let mut q = q;
                if args.len() != 2 {
                    return Err(self.bug("order_as takes a field and a list"));
                }
                let mut cx = self.cx(&q, env);
                let se = self.sq(&mut cx, &args[0].e)?;
                let (fs, fp, _) = self.se_sql(se)?;
                let lst = self.eval(&args[1].e, env)?;
                let items = self.iter_values(&lst)?;
                let mut sql = String::from("CASE");
                let mut params = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    sql.push_str(&format!(" WHEN {} = ? THEN {}", fs, i));
                    params.extend(fp.clone());
                    params.push(self.sqlv(it));
                }
                sql.push_str(&format!(" ELSE {} END", items.len()));
                q.order.push(Sql::new(sql, params));
                Ok(Value::Query(Rc::new(q)))
            }
            "find" => {
                if !kwargs.is_empty() {
                    let mut q = q;
                    for (k, e) in kwargs {
                        let v = self.eval(e, env)?;
                        if v.is_null() {
                            return Ok(Value::Null);
                        }
                        let c = self.field_eq(&q, k, &v)?;
                        q.conds.push(c);
                    }
                    q.limit = Some(1);
                    return Ok(self.query_rows(&q)?.into_iter().next().unwrap_or(Value::Null));
                }
                let id = match first {
                    Some(e) => self.eval(e, env)?,
                    None => return Err(self.bug("find takes an id")),
                };
                if id.is_null() {
                    return Ok(Value::Null);
                }
                let id = match &id {
                    Value::Row(r) => r.borrow().vals.get("id").cloned().unwrap_or(Value::Null),
                    Value::Text(t) if !self.model(q.model).ulid => t.trim().parse().map(Value::Int).unwrap_or(Value::Null),
                    _ => id,
                };
                let mut q = q;
                q.conds.push(Sql::new("t0.id = ?", vec![self.sqlv(&id)]));
                q.limit = Some(1);
                Ok(self.query_rows(&q)?.into_iter().next().unwrap_or(Value::Null))
            }
            "first" | "last" => {
                let mut q = q;
                if let Some(e) = first {
                    if let Some(c) = self.where_sql(&q, e, env)? {
                        q.conds.push(c);
                    }
                }
                if name == "last" {
                    let ord = if !q.order.is_empty() { q.order.clone() } else { vec![Sql::new("t0.id", vec![])] };
                    q.order = ord
                        .into_iter()
                        .map(|o| {
                            let s = if o.sql.ends_with(" DESC") { o.sql.trim_end_matches(" DESC").to_string() } else { format!("{} DESC", o.sql) };
                            Sql::new(s, o.params)
                        })
                        .collect();
                }
                q.limit = Some(1);
                Ok(self.query_rows(&q)?.into_iter().next().unwrap_or(Value::Null))
            }
            "count" | "exists" | "any" | "empty" | "none" => {
                let mut q = q;
                if let Some(e) = first {
                    if let Some(c) = self.where_sql(&q, e, env)? {
                        q.conds.push(c);
                    }
                }
                Ok(match name {
                    "count" => Value::Int(self.query_count(&q)?),
                    "exists" | "any" => Value::Bool(self.query_exists(&q)?),
                    _ => Value::Bool(!self.query_exists(&q)?),
                })
            }
            "sum" | "max" | "min" | "avg" => {
                let f = first.ok_or_else(|| self.bug(format!("{} takes a field", name)))?;
                let mut cx = self.cx(&q, env);
                let se = self.sq(&mut cx, f)?;
                let (fs, fp, ty) = self.se_sql(se)?;
                let agg = if name == "sum" { format!("COALESCE(SUM({}), 0)", fs) } else { format!("{}({})", name.to_uppercase(), fs) };
                let (s, p) = self.select_sql(&q, &agg, false, false);
                let mut params = fp;
                params.extend(p);
                let v = self.scalar(&s, &params)?;
                Ok(match (v, ty) {
                    (SqlVal::Integer(n), _) => Value::Int(n),
                    (SqlVal::Real(n), _) => {
                        if n.fract() == 0.0 && name == "sum" {
                            Value::Int(n as i64)
                        } else {
                            Value::Num(n)
                        }
                    }
                    (SqlVal::Text(t), Ty::Time) => tu::parse_time(&t, 0).map(Value::Time).unwrap_or(Value::Null),
                    (SqlVal::Text(t), _) => text(&t),
                    _ => Value::Null,
                })
            }
            "take" | "limit" => {
                let n = match first {
                    Some(e) => self.eval(e, env)?.as_i64().unwrap_or(0),
                    None => 1,
                };
                let mut q = q;
                q.limit = Some(n.max(0));
                Ok(Value::Query(Rc::new(q)))
            }
            "skip" => {
                let n = match first {
                    Some(e) => self.eval(e, env)?.as_i64().unwrap_or(0),
                    None => 0,
                };
                let mut q = q;
                q.offset = Some(n.max(0));
                Ok(Value::Query(Rc::new(q)))
            }
            "shuffle" => {
                let mut q = q;
                q.random = true;
                Ok(Value::Query(Rc::new(q)))
            }
            "with_deleted" => {
                let mut q = q;
                q.trashed = true;
                Ok(Value::Query(Rc::new(q)))
            }
            "page" => {
                let (page, per) = self.page_params();
                let total = self.query_count(&q)?;
                let mut q2 = q;
                q2.limit = Some(per);
                q2.offset = Some((page - 1) * per);
                let items = self.query_rows(&q2)?;
                let last = ((total + per - 1) / per).max(1);
                Ok(Value::Page(Rc::new(Page { items, current_page: page, last_page: last, per_page: per, total, next_cursor: None, cursor: false })))
            }
            "cursor" => {
                let per = match first {
                    Some(e) => self.eval(e, env)?.as_i64().unwrap_or(20),
                    None => 20,
                }
                .clamp(1, 100);
                let offset = self
                    .req
                    .as_ref()
                    .and_then(|r| r.input.get("cursor"))
                    .and_then(|c| c.as_str())
                    .and_then(decode_cursor)
                    .unwrap_or(0);
                let mut q2 = q;
                q2.limit = Some(per + 1);
                q2.offset = Some(offset);
                let mut items = self.query_rows(&q2)?;
                let more = items.len() as i64 > per;
                items.truncate(per as usize);
                let next = if more { Some(encode_cursor(offset + per)) } else { None };
                Ok(Value::Page(Rc::new(Page { items, current_page: 0, last_page: 0, per_page: per, total: -1, next_cursor: next, cursor: true })))
            }
            "group" => {
                let mut cols = Vec::new();
                for a in args {
                    let n = match &a.e {
                        Expr::Name(n, _) => n.clone(),
                        _ => return Err(self.bug("group takes field names")),
                    };
                    cols.push(n);
                }
                Ok(Value::Map(Rc::new(std::cell::RefCell::new({
                    let mut m = IndexMap::new();
                    m.insert("__group".to_string(), Value::Query(Rc::new(q)));
                    m.insert("__cols".to_string(), list(cols.iter().map(|c| text(c)).collect()));
                    m
                }))))
            }
            "update" => {
                let vals = self.write_args(q.model, call, env)?;
                self.query_update(&q, vals)
            }
            "delete" => {
                let rows = self.query_rows(&q)?;
                let mut n = 0;
                for r in rows {
                    if self.delete_row(&r)? {
                        n += 1;
                    }
                }
                Ok(Value::Int(n))
            }
            "inc" | "dec" => {
                let f = match first {
                    Some(Expr::Name(f, _)) => f.clone(),
                    _ => return Err(self.bug(format!("{} takes a field name", name))),
                };
                let n = match args.get(1) {
                    Some(a) => self.eval(&a.e, env)?,
                    None => Value::Int(1),
                };
                let md = self.model(q.model);
                let col = md.field(&f).map(|x| x.column()).unwrap_or(f);
                let (ids, mut ip) = self.ids_subquery(&q);
                let greatest = if self.dialect() == Dialect::Lite { "MAX" } else { "GREATEST" };
                let expr = if name == "inc" { format!("COALESCE(\"{c}\", 0) + ?", c = col) } else { format!("{g}(COALESCE(\"{c}\", 0) - ?, 0)", g = greatest, c = col) };
                let sql = format!("UPDATE \"{}\" SET \"{}\" = {}, updated_at = ? WHERE id IN ({})", md.table, col, expr, ids);
                let mut params = vec![self.sqlv(&n), SqlVal::Text(tu::store_time(tu::now_ms()))];
                params.append(&mut ip);
                let changed = self.exec_sql(&sql, &params)?;
                self.forget(q.model);
                Ok(Value::Int(changed as i64))
            }
            "create" => {
                let mut vals = self.write_args(q.model, call, env)?;
                if let Some((_, back, id)) = &q.parent {
                    if !vals.iter().any(|v| &v.0 == back) {
                        vals.push((back.clone(), sqlval_to_value(id)));
                    }
                }
                let row = self.create(q.model, vals)?;
                if let Some(l) = &q.link {
                    let rid = self.sqlv(&row.row_id().map(|x| sqlval_to_value(&x)).unwrap_or(Value::Null));
                    self.link_add(l, rid)?;
                }
                Ok(row)
            }
            "add" | "remove" | "has" | "toggle" => {
                let l = match &q.link {
                    Some(l) => l.clone(),
                    None => {
                        if name == "has" {
                            let x = match first {
                                Some(e) => self.eval(e, env)?,
                                None => Value::Null,
                            };
                            return Ok(Value::Bool(self.contains(&Value::Query(Rc::new(q)), &x)?));
                        }
                        return Err(self.bug(format!("'{}' works on many-to-many (link) relations", name)));
                    }
                };
                let x = match first {
                    Some(e) => self.eval(e, env)?,
                    None => return Err(self.bug(format!("{} takes a row", name))),
                };
                let id = match &x {
                    Value::Row(r) => self.sqlv(r.borrow().vals.get("id").unwrap_or(&Value::Null)),
                    Value::Null => return Ok(Value::Bool(false)),
                    other => self.sqlv(other),
                };
                let has = matches!(
                    self.scalar(&format!("SELECT EXISTS (SELECT 1 FROM \"{}\" WHERE \"{}\" = ? AND \"{}\" = ?)", l.table, l.my_col, l.other_col), &[l.owner.clone(), id.clone()])?,
                    SqlVal::Integer(1)
                );
                match name {
                    "has" => Ok(Value::Bool(has)),
                    "add" => {
                        if has {
                            return Ok(Value::Bool(false));
                        }
                        self.link_add(&l, id)?;
                        Ok(Value::Bool(true))
                    }
                    "remove" => {
                        if !has {
                            return Ok(Value::Bool(false));
                        }
                        self.exec_sql(&format!("DELETE FROM \"{}\" WHERE \"{}\" = ? AND \"{}\" = ?", l.table, l.my_col, l.other_col), &[l.owner.clone(), id])?;
                        Ok(Value::Bool(true))
                    }
                    _ => {
                        if has {
                            self.exec_sql(&format!("DELETE FROM \"{}\" WHERE \"{}\" = ? AND \"{}\" = ?", l.table, l.my_col, l.other_col), &[l.owner.clone(), id])?;
                            Ok(Value::Bool(false))
                        } else {
                            self.link_add(&l, id)?;
                            Ok(Value::Bool(true))
                        }
                    }
                }
            }
            "map" if matches!(first, Some(Expr::Name(n, _)) if self.row_has(q.model, n) && !self.model(q.model).fns.contains_key(n.as_str()) && self.model(q.model).computed(n).is_none()) => {
                let mut cx = self.cx(&q, env);
                let se = self.sq(&mut cx, first.unwrap())?;
                let (fs, fp, _) = self.se_sql(se)?;
                let (s, p) = self.select_sql(&q, &fs, true, true);
                let mut params = fp;
                params.extend(p);
                if self.sh.sql_log {
                    eprintln!("sql: {} {:?}", s, params);
                }
                let res = self.db.query(&s, &params).map_err(|e| self.dberr(e))?;
                let mut out = Vec::new();
                let kind = match first {
                    Some(Expr::Name(n, _)) => self.model(q.model).field(n).map(|f| f.kind.clone()),
                    _ => None,
                };
                for row in res.rows {
                    let v = row.into_iter().next().unwrap_or(SqlVal::Null);
                    out.push(match &kind {
                        Some(Kind::BelongsTo(_)) | None => sqlval_to_value(&v),
                        Some(k) => self.from_sql(k, v),
                    });
                }
                Ok(list(out))
            }
            "all" | "items" | "list" | "rows" => Ok(list(self.query_rows(&q)?)),
            "out" => {
                let rows = self.query_rows(&q)?;
                let l = list(rows);
                self.member(l, "out", call, env)
            }
            _ => {
                let rows = self.query_rows(&q)?;
                let l = list(rows);
                self.member(l, name, call, env)
            }
        }
    }

    /// `field == value` for a field or column of the query's model.
    pub fn field_eq(&mut self, q: &Query, name: &str, v: &Value) -> XR<Sql> {
        let md = self.model(q.model);
        let (col, val) = match md.field(name) {
            Some(f) => {
                let val = match (&f.kind, v) {
                    (Kind::Scalar(Sc::Phone), Value::Text(t)) => match crate::phone::normalize(t, &self.prog.app.region, false) {
                        Some(p) => Value::Phone(Rc::from(p.as_str())),
                        None => return Ok(Sql::new("(1=0)", vec![])),
                    },
                    (Kind::Enum(n), Value::Text(t)) => self.enum_idx(n).and_then(|e| self.enum_value(e, t)).unwrap_or(v.clone()),
                    _ => v.clone(),
                };
                (f.column(), val)
            }
            None => {
                if ROW_COLS.contains(&name) || md.fields.iter().any(|f| f.is_column() && f.column() == name) {
                    (name.to_string(), v.clone())
                } else {
                    return Err(self.bug(format!("{} has no field '{}'", md.name, name)));
                }
            }
        };
        if val.is_null() {
            return Ok(Sql::new(format!("t0.\"{}\" IS NULL", col), vec![]));
        }
        Ok(Sql::new(format!("t0.\"{}\" = ?", col), vec![self.sqlv(&val)]))
    }

    fn link_add(&mut self, l: &LinkCtx, id: SqlVal) -> XR<()> {
        let sql = self.insert_ignore(&format!("\"{}\" (\"{}\", \"{}\", created_at) VALUES (?, ?, ?)", l.table, l.my_col, l.other_col));
        self.exec_sql(&sql, &[l.owner.clone(), id, SqlVal::Text(tu::store_time(tu::now_ms()))])?;
        Ok(())
    }

    pub fn forget(&mut self, m: u32) {
        self.cache.retain(|k, _| k.0 != m);
    }

    fn query_update(&mut self, q: &Query, vals: Vec<(String, Value)>) -> XR<Value> {
        let md = self.model(q.model);
        let mut sets = Vec::new();
        let mut params = Vec::new();
        for (k, v) in vals {
            let f = match md.field(&k) {
                Some(f) => f,
                None => return Err(self.bug(format!("{} has no field '{}'", md.name, k))),
            };
            let v = match &f.kind {
                Kind::BelongsTo(_) | Kind::Extern(_) => match &v {
                    Value::Row(r) => r.borrow().vals.get("id").cloned().unwrap_or(Value::Null),
                    _ => v,
                },
                _ => self.convert(f, v)?,
            };
            sets.push(format!("\"{}\" = ?", f.column()));
            params.push(self.sqlv(&v));
        }
        sets.push("updated_at = ?".into());
        params.push(SqlVal::Text(tu::store_time(tu::now_ms())));
        let (ids, ip) = self.ids_subquery(q);
        params.extend(ip);
        let sql = format!("UPDATE \"{}\" SET {} WHERE id IN ({})", md.table, sets.join(", "), ids);
        let n = self.exec_sql(&sql, &params)?;
        self.forget(q.model);
        Ok(Value::Int(n as i64))
    }

    /// `.group(a, b).count` / `.sum(f)`: rows with the group fields and the aggregate.
    pub fn group_agg(&mut self, q: &Query, cols: &[String], agg: &str, f: Option<&'static Expr>, env: &Env) -> XR<Value> {
        let md = self.model(q.model);
        let mut sel = Vec::new();
        let mut kinds = Vec::new();
        for c in cols {
            let f = md.field(c);
            let col = f.map(|x| x.column()).unwrap_or(c.clone());
            sel.push(format!("t0.\"{}\"", col));
            kinds.push(f.map(|x| x.kind.clone()));
        }
        let mut agg_params = Vec::new();
        let agg_sql = match (agg, f) {
            ("count", _) => "COUNT(*)".to_string(),
            (_, Some(f)) => {
                let mut cx = self.cx(q, env);
                let se = self.sq(&mut cx, f)?;
                let (fs, fp, _) = self.se_sql(se)?;
                agg_params = fp;
                format!("{}({})", agg.to_uppercase(), fs)
            }
            _ => return Err(self.bug(format!("{} takes a field", agg))),
        };
        let (base, bp) = self.select_sql(q, &format!("{}, {}", sel.join(", "), agg_sql), false, false);
        let order: Vec<String> = sel.iter().map(|c| if self.dialect() == Dialect::Pg { format!("{} NULLS FIRST", c) } else { c.clone() }).collect();
        let sql = format!("{} GROUP BY {} ORDER BY {}", base, sel.join(", "), order.join(", "));
        let mut params = agg_params;
        params.extend(bp);
        if self.sh.sql_log {
            eprintln!("sql: {} {:?}", sql, params);
        }
        let res = self.db.query(&sql, &params).map_err(|e| self.dberr(e))?;
        let mut out = Vec::new();
        for r in res.rows {
            let mut m = IndexMap::new();
            for (i, c) in cols.iter().enumerate() {
                let v = r.get(i).cloned().unwrap_or(SqlVal::Null);
                let val = match &kinds[i] {
                    Some(Kind::BelongsTo(_)) | None => sqlval_to_value(&v),
                    Some(k) => self.from_sql(k, v),
                };
                m.insert(c.clone(), val);
            }
            let v = r.get(cols.len()).cloned().unwrap_or(SqlVal::Null);
            m.insert(agg.to_string(), sqlval_to_value(&v));
            out.push(map(m));
        }
        Ok(list(out))
    }
}

pub fn sqlval_to_value(v: &SqlVal) -> Value {
    match v {
        SqlVal::Null => Value::Null,
        SqlVal::Integer(n) => Value::Int(*n),
        SqlVal::Real(n) => Value::Num(*n),
        SqlVal::Text(s) => text(s),
        SqlVal::Blob(_) => Value::Null,
    }
}

fn encode_cursor(offset: i64) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!("o:{}", offset))
}

fn decode_cursor(c: &str) -> Option<i64> {
    use base64::Engine;
    let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(c.trim()).ok()?;
    let s = String::from_utf8(b).ok()?;
    s.strip_prefix("o:")?.parse().ok()
}

pub fn ulid() -> String {
    const ALPH: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let t = tu::now_ms() as u64;
    let mut s = String::with_capacity(26);
    for i in (0..10).rev() {
        s.push(ALPH[((t >> (i * 5)) & 31) as usize] as char);
    }
    let r1 = crate::interp::random_u64();
    let r2 = crate::interp::random_u64();
    for i in 0..16 {
        let bits = if i < 8 { (r1 >> (i * 5)) & 31 } else { (r2 >> ((i - 8) * 5)) & 31 };
        s.push(ALPH[bits as usize] as char);
    }
    s
}

pub fn _unused(_: &Ctx, _: &Flow) -> Flow {
    err("x", 1)
}
