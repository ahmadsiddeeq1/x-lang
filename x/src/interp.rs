// The tree-walking interpreter: expressions, statements, names, calls and built-in methods.

use crate::ast::*;
use crate::program::Program;
use crate::timeutil as tu;
use crate::value::*;
use indexmap::IndexMap;
use crate::sqldb::Db;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Condvar, Mutex};

pub enum Flow {
    Ret(Value),
    Break,
    Continue,
    Err(Rc<ErrVal>),
}

pub type XR<T> = Result<T, Flow>;

pub struct Shared {
    pub prog: &'static Program,
    pub locks: Mutex<HashMap<String, i64>>,
    pub lock_cv: Condvar,
    pub rates: Mutex<HashMap<String, (i64, i64)>>,
    pub test: bool,
    pub bcrypt_cost: u32,
    /// Where uploaded files are kept (`public/...` and `private/...` below it).
    pub files_root: std::path::PathBuf,
    /// Signs private file links.
    pub secret: String,
    /// `X_URL`: the API's public address, for absolute file links; empty = from the request's Host.
    pub base_url: String,
    pub sql_log: bool,
}

impl Shared {
    pub fn new(prog: &'static Program, test: bool) -> Shared {
        Shared {
            prog,
            locks: Mutex::new(HashMap::new()),
            lock_cv: Condvar::new(),
            rates: Mutex::new(HashMap::new()),
            test,
            bcrypt_cost: if test { 4 } else { 10 },
            files_root: std::path::PathBuf::from("storage"),
            secret: crate::files::random_name(40),
            base_url: std::env::var("X_URL").map(|u| u.trim().trim_end_matches('/').to_string()).unwrap_or_default(),
            sql_log: std::env::var("X_SQL_LOG").map_or(false, |v| v == "1"),
        }
    }
}

pub struct ReqInfo {
    pub input: serde_json::Map<String, serde_json::Value>,
    pub given: HashSet<String>,
    pub ip: String,
    /// `http://host` as the client called it, for absolute file links.
    pub base: String,
}

pub struct Ctx<'a> {
    pub prog: &'static Program,
    pub sh: &'a Shared,
    pub db: &'a Db,
    pub me: Value,
    pub token_id: Option<i64>,
    pub req: Option<ReqInfo>,
    pub cache: HashMap<(u32, String), Value>,
    pub depth: usize,
    pub tx_depth: u32,
    pub regexes: HashMap<String, Rc<regex::Regex>>,
    pub config_cache: HashMap<String, Value>,
    pub ret_hints: Vec<Option<u32>>,
    pub file: usize,
    pub line: u32,
    pub test_api: bool,
    /// This request's uploaded files, by index (`{"$upload": i}` in the input).
    pub uploads: Vec<crate::files::Upload>,
    /// Files stored during this request that no row holds yet; deleted when the request ends.
    pub fresh_files: Vec<String>,
    /// Files a row took during this request, with the transaction depth then (a rollback deletes them).
    pub kept_files: Vec<(String, u32)>,
    /// Files of changed or deleted rows, deleted when the outermost transaction ends (kept on a rollback).
    pub doomed_files: Vec<(String, u32)>,
    /// The folder below public/ or private/ for files stored now (an admin form's `dir`).
    pub upload_dir: Option<String>,
    /// In admin actions: the `toast` texts shown after the action.
    pub toasts: Option<Vec<String>>,
}

impl Drop for Ctx<'_> {
    fn drop(&mut self) {
        for p in self.fresh_files.drain(..) {
            crate::files::remove(&self.sh.files_root, &p);
        }
    }
}

pub fn err(code: &str, status: u16) -> Flow {
    Flow::Err(Rc::new(ErrVal::new(code, status)))
}

pub fn builtin_status(code: &str) -> Option<u16> {
    Some(match code {
        "validation_failed" => 422,
        "unauthenticated" => 401,
        "forbidden" | "account_disabled" | "invalid_signature" => 403,
        "not_found" | "route_not_found" => 404,
        "method_not_allowed" => 405,
        "file_too_large" => 413,
        "too_many_requests" => 429,
        "try_again" | "maintenance" => 503,
        "server_error" => 500,
        _ => return None,
    })
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{}", n);
        s
    }
}

impl<'a> Ctx<'a> {
    pub fn new(sh: &'a Shared, db: &'a Db) -> Ctx<'a> {
        Ctx {
            prog: sh.prog,
            sh,
            db,
            me: Value::Null,
            token_id: None,
            req: None,
            cache: HashMap::new(),
            depth: 0,
            tx_depth: 0,
            regexes: HashMap::new(),
            config_cache: HashMap::new(),
            ret_hints: Vec::new(),
            file: 0,
            line: 0,
            test_api: false,
            uploads: Vec::new(),
            fresh_files: Vec::new(),
            kept_files: Vec::new(),
            doomed_files: Vec::new(),
            upload_dir: None,
            toasts: None,
        }
    }

    // ------------------------------------------------------------ errors

    pub fn bug(&self, msg: impl Into<String>) -> Flow {
        let mut e = ErrVal::new("server_error", 500);
        let file = self.prog.files.get(self.file).cloned().unwrap_or_default();
        e.detail = format!("{}:{}: {}", file, self.line, msg.into());
        e.retryable = false;
        Flow::Err(Rc::new(e))
    }

    /// The app's time zone.
    pub fn zone(&self) -> &'static crate::tz::Zone {
        &self.prog.zone
    }

    /// A UTC time as the app's wall-clock time.
    pub fn local(&self, t: i64) -> i64 {
        self.prog.zone.to_local(t)
    }

    /// Reads a time; one without a zone is a wall-clock time in the app's zone.
    pub fn parse_local(&self, s: &str) -> Option<i64> {
        tu::parse_time_in(s, &self.prog.zone)
    }

    pub fn now(&self) -> Value {
        Value::Time(tu::now_ms())
    }

    pub fn today(&self) -> Value {
        Value::Date(self.prog.zone.local_date(tu::now_ms()))
    }

    // ------------------------------------------------------------ text form

    pub fn show(&self, v: &Value) -> String {
        match v {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Num(n) => fmt_num(*n),
            Value::Text(s) => s.to_string(),
            Value::Dur(d) => {
                if d % 86_400_000 == 0 {
                    format!("{}d", d / 86_400_000)
                } else if d % 3_600_000 == 0 {
                    format!("{}h", d / 3_600_000)
                } else if d % 60_000 == 0 {
                    format!("{}m", d / 60_000)
                } else if d % 1000 == 0 {
                    format!("{}s", d / 1000)
                } else {
                    format!("{}ms", d)
                }
            }
            Value::Time(t) => tu::format(self.local(*t), "Y-m-d H:i"),
            Value::Date(d) => tu::date_text(*d),
            Value::List(l) => l.borrow().iter().map(|x| self.show(x)).collect::<Vec<_>>().join(", "),
            Value::Tuple(t) => t.iter().map(|x| self.show(x)).collect::<Vec<_>>().join(", "),
            Value::Map(_) => self.plain_json(v).to_string(),
            Value::Enum(e, i) => self.prog.enums[*e as usize].values[*i as usize].name.clone(),
            Value::Row(r) => {
                let r = r.borrow();
                format!("{}#{}", self.prog.models[r.model as usize].name, r.vals.get("id").map(|x| self.show(x)).unwrap_or_default())
            }
            Value::Phone(p) => p.to_string(),
            Value::Password(_) => "********".into(),
            Value::Error(e) => e.code.clone(),
            Value::Model(m) => self.prog.models[*m as usize].name.clone(),
            Value::EnumType(e) => self.prog.enums[*e as usize].name.clone(),
            Value::Range(a, b) => format!("{}..{}", self.show(a), self.show(b)),
            Value::File(f) => f.path.clone(),
            other => format!("<{}>", other.type_name()),
        }
    }

    /// JSON of a value without `out` shapes (used for maps in text and for job arguments).
    pub fn plain_json(&self, v: &Value) -> serde_json::Value {
        use serde_json::Value as J;
        match v {
            Value::Null => J::Null,
            Value::Bool(b) => J::Bool(*b),
            Value::Int(n) => J::from(*n),
            Value::Num(n) => serde_json::Number::from_f64(*n).map(J::Number).unwrap_or(J::Null),
            Value::Text(s) => J::String(s.to_string()),
            Value::Time(t) => J::String(tu::iso_time(*t)),
            Value::Date(d) => J::String(tu::date_text(*d)),
            Value::Dur(d) => J::from(*d / 1000),
            Value::List(l) => J::Array(l.borrow().iter().map(|x| self.plain_json(x)).collect()),
            Value::Tuple(t) => J::Array(t.iter().map(|x| self.plain_json(x)).collect()),
            Value::Map(m) => {
                let mut o = serde_json::Map::new();
                for (k, x) in m.borrow().iter() {
                    o.insert(k.clone(), self.plain_json(x));
                }
                J::Object(o)
            }
            Value::Enum(..) => J::String(self.show(v)),
            Value::Row(r) => r.borrow().vals.get("id").map(|x| self.plain_json(x)).unwrap_or(J::Null),
            Value::Phone(p) => J::String(p.to_string()),
            Value::Password(_) => J::Null,
            Value::File(f) => match &f.data {
                Some(d) => J::String(crate::files::data_url(&f.name, &f.mime, d)),
                None => serde_json::json!({"path": f.path, "name": f.name, "mime": f.mime, "size": f.size}),
            },
            _ => J::String(self.show(v)),
        }
    }

    // ------------------------------------------------------------ equality and order

    pub fn equals(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Null, Value::Null) => true,
            (Value::Null, _) | (_, Value::Null) => false,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Text(x), Value::Text(y)) => x == y,
            (Value::Enum(e1, i1), Value::Enum(e2, i2)) => {
                (e1 == e2 && i1 == i2)
                    || self.prog.enums[*e1 as usize].values[*i1 as usize].name == self.prog.enums[*e2 as usize].values[*i2 as usize].name
            }
            (Value::Enum(..), Value::Text(t)) | (Value::Text(t), Value::Enum(..)) => {
                let e = if let Value::Enum(..) = a { a } else { b };
                self.show(e) == **t
            }
            (Value::Row(x), Value::Row(y)) => {
                let (x, y) = (x.borrow(), y.borrow());
                x.model == y.model && x.vals.get("id").map(|v| self.show(v)) == y.vals.get("id").map(|v| self.show(v)) && x.exists
            }
            (Value::Row(r), Value::Int(n)) | (Value::Int(n), Value::Row(r)) => matches!(r.borrow().vals.get("id"), Some(Value::Int(i)) if i == n),
            (Value::Time(x), Value::Time(y)) => x == y,
            (Value::Date(x), Value::Date(y)) => x == y,
            (Value::Dur(x), Value::Dur(y)) => x == y,
            (Value::Phone(x), Value::Phone(y)) => x == y,
            (Value::File(x), Value::File(y)) => x.data.is_none() && y.data.is_none() && x.path == y.path,
            (Value::Phone(x), Value::Text(y)) | (Value::Text(y), Value::Phone(x)) => {
                **x == **y || crate::phone::normalize(y, &self.prog.app.region, false).map_or(false, |p| *p == **x)
            }
            (Value::List(x), Value::List(y)) => {
                let (x, y) = (x.borrow(), y.borrow());
                x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| self.equals(p, q))
            }
            (Value::Tuple(x), Value::Tuple(y)) => x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| self.equals(p, q)),
            (Value::Map(x), Value::Map(y)) => {
                let (x, y) = (x.borrow(), y.borrow());
                x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).map_or(false, |w| self.equals(v, w)))
            }
            (Value::Model(x), Value::Model(y)) => x == y,
            (Value::EnumType(x), Value::EnumType(y)) => x == y,
            _ => match (a.as_f64(), b.as_f64()) {
                (Some(x), Some(y)) if !matches!(a, Value::Bool(_)) && !matches!(b, Value::Bool(_)) => x == y,
                _ => false,
            },
        }
    }

    pub fn compare(&self, a: &Value, b: &Value) -> Option<Ordering> {
        match (a, b) {
            (Value::Text(x), Value::Text(y)) => Some(x.cmp(y)),
            (Value::Time(x), Value::Time(y)) => Some(x.cmp(y)),
            (Value::Date(x), Value::Date(y)) => Some(x.cmp(y)),
            (Value::Dur(x), Value::Dur(y)) => Some(x.cmp(y)),
            (Value::Enum(e1, i1), Value::Enum(e2, i2)) if e1 == e2 => Some(i1.cmp(i2)),
            (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
            _ => match (a.as_f64(), b.as_f64()) {
                (Some(x), Some(y)) => x.partial_cmp(&y),
                _ => None,
            },
        }
    }

    /// Sort order: nulls last.
    pub fn sort_cmp(&self, a: &Value, b: &Value) -> Ordering {
        match (a.is_null(), b.is_null()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => self.compare(a, b).unwrap_or(Ordering::Equal),
        }
    }

    // ------------------------------------------------------------ names

    pub fn enum_idx(&self, name: &str) -> Option<u32> {
        self.prog.enums.iter().position(|e| e.name == name).map(|i| i as u32)
    }

    pub fn model_idx(&self, name: &str) -> Option<u32> {
        self.prog.models.iter().position(|m| m.name == name).map(|i| i as u32)
    }

    pub fn enum_value(&self, e: u32, name: &str) -> Option<Value> {
        self.prog.enums[e as usize].values.iter().position(|v| v.name == name).map(|i| Value::Enum(e, i as u32))
    }

    /// An enum value by its bare name when only the name is known.
    pub fn any_enum_value(&self, name: &str, hint: Option<u32>) -> Option<Value> {
        if let Some(h) = hint {
            if let Some(v) = self.enum_value(h, name) {
                return Some(v);
            }
        }
        for (i, e) in self.prog.enums.iter().enumerate() {
            if e.has(name) {
                return self.enum_value(i as u32, name);
            }
        }
        None
    }

    pub fn kind_hint(&self, k: &Kind) -> Option<u32> {
        match k {
            Kind::Enum(n) => self.enum_idx(n),
            Kind::List(inner) => self.kind_hint(inner),
            _ => None,
        }
    }

    pub fn type_hint(&self, t: &Option<TypeRef>, owner: &str) -> Option<u32> {
        match t {
            Some(TypeRef::Named(n, _)) => self.enum_idx(n),
            Some(TypeRef::Inline(_)) => self.enum_idx(owner),
            _ => None,
        }
    }

    pub fn is_local(&self, env: &Env, name: &str) -> bool {
        let mut cur = Some(env.clone());
        while let Some(s) = cur {
            if s.vars.borrow().contains_key(name) {
                return true;
            }
            cur = s.parent.clone();
        }
        false
    }

    fn this_of(&self, env: &Env) -> Option<Value> {
        let mut cur = Some(env.clone());
        while let Some(s) = cur {
            if let Some(t) = &s.this {
                return Some(t.clone());
            }
            cur = s.parent.clone();
        }
        None
    }

    pub fn lookup(&mut self, env: &Env, name: &str) -> XR<Value> {
        let mut cur = Some(env.clone());
        while let Some(s) = cur {
            if let Some(v) = s.vars.borrow().get(name) {
                return Ok(v.clone());
            }
            if let Some(t) = &s.this {
                if let Some(v) = self.this_member(t.clone(), name)? {
                    return Ok(v);
                }
            }
            cur = s.parent.clone();
        }
        self.global(env, name)
    }

    /// A bare name read from the current row, map or enum value (None if it has no such member).
    pub fn this_member(&mut self, t: Value, name: &str) -> XR<Option<Value>> {
        match &t {
            Value::Row(r) => {
                let m = r.borrow().model;
                if self.row_has(m, name) {
                    return Ok(Some(self.member(t, name, None, &new_env(None, None, true))?));
                }
                Ok(None)
            }
            Value::Map(m) => Ok(m.borrow().get(name).cloned()),
            Value::Enum(e, _) => {
                let ed = &self.prog.enums[*e as usize];
                if name == "label" || name == "value" || ed.cols.iter().any(|c| c.0 == name) || ed.fns.get(name).map_or(false, |f| f.params.is_empty()) {
                    return Ok(Some(self.member(t, name, None, &new_env(None, None, true))?));
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    pub fn global(&mut self, env: &Env, name: &str) -> XR<Value> {
        match name {
            "me" => return Ok(self.me.clone()),
            "now" => return Ok(self.now()),
            "today" => return Ok(self.today()),
            "app" => return Ok(Value::Builtin("app")),
            "config" => return Ok(Value::Builtin("config")),
            "self" => return Ok(self.this_of(env).unwrap_or(Value::Null)),
            "ip" => return Ok(self.req.as_ref().map(|r| text(&r.ip)).unwrap_or(Value::Null)),
            "user" => {
                return Ok(if self.me.is_null() { self.req.as_ref().map(|r| text(&r.ip)).unwrap_or(Value::Null) } else { self.me.clone() })
            }
            "created" => return Ok(Value::Bool(false)),
            _ => {}
        }
        if let Some(e) = self.prog.consts.get(name) {
            let env2 = new_env(None, None, true);
            return self.eval(e, &env2);
        }
        if let Some(f) = self.prog.fns.get(name) {
            if f.params.iter().all(|p| p.default.is_some()) {
                return self.call_fn(f, None, vec![], vec![], None);
            }
        }
        if let Some(m) = self.model_idx(name) {
            return Ok(Value::Model(m));
        }
        if let Some(e) = self.enum_idx(name) {
            if !name.contains('.') {
                return Ok(Value::EnumType(e));
            }
        }
        if let Some(v) = self.any_enum_value(name, self.ret_hints.last().copied().flatten()) {
            return Ok(v);
        }
        if self.prog.extern_fns.contains(name) || self.prog.extern_models.contains(name) {
            return Err(self.bug(format!("'{}' is extern: it is defined outside this program and can't run here", name)));
        }
        Err(self.bug(format!("unknown name '{}'", name)))
    }

    fn assign_name(&mut self, env: &Env, name: &str, v: Value) {
        if name == "me" {
            self.me = v;
            return;
        }
        let mut cur = Some(env.clone());
        let mut frame: Option<Env> = None;
        while let Some(s) = cur {
            if s.vars.borrow().contains_key(name) {
                s.vars.borrow_mut().insert(name.to_string(), v);
                return;
            }
            if frame.is_none() && s.frame {
                frame = Some(s.clone());
            }
            if s.frame {
                break;
            }
            cur = s.parent.clone();
        }
        let target = frame.unwrap_or_else(|| env.clone());
        target.vars.borrow_mut().insert(name.to_string(), v);
    }

    fn assign(&mut self, env: &Env, target: &'static Expr, v: Value) -> XR<()> {
        match target {
            Expr::Name(n, _) => {
                self.assign_name(env, n, v);
                Ok(())
            }
            Expr::Member(obj, f, _, _) => {
                let o = self.eval(obj, env)?;
                match o {
                    Value::Row(_) => self.set_field(&o, f, v),
                    Value::Map(m) => {
                        m.borrow_mut().insert(f.clone(), v);
                        Ok(())
                    }
                    _ => Err(self.bug(format!("can't set '{}' on a {}", f, o.type_name()))),
                }
            }
            Expr::Index(obj, idx, _) => {
                let o = self.eval(obj, env)?;
                let i = self.eval(idx, env)?;
                match o {
                    Value::Map(m) => {
                        m.borrow_mut().insert(self.show(&i), v);
                        Ok(())
                    }
                    Value::List(l) => {
                        let n = i.as_i64().unwrap_or(-1);
                        let len = l.borrow().len() as i64;
                        let n = if n < 0 { len + n } else { n };
                        if n < 0 || n >= len {
                            return Err(self.bug("list index out of range"));
                        }
                        l.borrow_mut()[n as usize] = v;
                        Ok(())
                    }
                    _ => Err(self.bug(format!("can't index a {}", o.type_name()))),
                }
            }
            _ => Err(self.bug("can't assign to this")),
        }
    }

    // ------------------------------------------------------------ expressions

    pub fn lit(&mut self, l: &Lit) -> XR<Value> {
        Ok(match l {
            Lit::Null => Value::Null,
            Lit::Bool(b) => Value::Bool(*b),
            Lit::Int(n) => Value::Int(*n),
            Lit::Num(n) => Value::Num(*n),
            Lit::Dur(d) => Value::Dur(*d),
            Lit::Size(s) => Value::Int(*s),
            Lit::Pct(p) => Value::Num(*p / 100.0),
            Lit::Color(c) => text(c),
            Lit::Regex(r) => {
                let re = self.regex(r)?;
                Value::Regex(re, true)
            }
        })
    }

    pub fn regex(&mut self, lit: &str) -> XR<Rc<regex::Regex>> {
        if let Some(r) = self.regexes.get(lit) {
            return Ok(r.clone());
        }
        let end = lit.rfind('/').unwrap_or(lit.len());
        let pat = &lit[1..end];
        let flags = &lit[end + 1..];
        let mut b = regex::RegexBuilder::new(pat);
        for f in flags.chars() {
            match f {
                'i' => {
                    b.case_insensitive(true);
                }
                'm' => {
                    b.multi_line(true);
                }
                's' => {
                    b.dot_matches_new_line(true);
                }
                'x' => {
                    b.ignore_whitespace(true);
                }
                _ => {}
            }
        }
        match b.build() {
            Ok(r) => {
                let r = Rc::new(r);
                self.regexes.insert(lit.to_string(), r.clone());
                Ok(r)
            }
            Err(e) => {
                let msg = e.to_string();
                let why = if msg.contains("look-around") { "look-around ((?=, (?!, (?<=) is not supported yet" } else { "invalid pattern" };
                Err(self.bug(format!("regex {}: {}", lit, why)))
            }
        }
    }

    pub fn eval_hint(&mut self, e: &'static Expr, env: &Env, hint: Option<u32>) -> XR<Value> {
        if let Some(h) = hint {
            match e {
                Expr::Name(n, l) => {
                    self.line = *l;
                    if !self.is_local(env, n) {
                        if let Some(v) = self.enum_value(h, n) {
                            return Ok(v);
                        }
                    }
                }
                Expr::List(items, _) => {
                    let mut out = Vec::new();
                    for it in items {
                        out.push(self.eval_hint(it, env, hint)?);
                    }
                    return Ok(list(out));
                }
                Expr::Tern(c, a, b, _) => {
                    return if self.eval(c, env)?.truthy() { self.eval_hint(a, env, hint) } else { self.eval_hint(b, env, hint) };
                }
                Expr::Iff(x, c, _) => {
                    return if self.eval(c, env)?.truthy() { self.eval_hint(x, env, hint) } else { Ok(Value::Null) };
                }
                Expr::Bin(BinOp::Coalesce, a, b, _) => {
                    let v = self.eval_hint(a, env, hint)?;
                    return if v.is_null() { self.eval_hint(b, env, hint) } else { Ok(v) };
                }
                Expr::Match(..) => {
                    self.ret_hints.push(Some(h));
                    let r = self.eval(e, env);
                    self.ret_hints.pop();
                    return r;
                }
                _ => {}
            }
        }
        self.eval(e, env)
    }

    pub fn eval(&mut self, e: &'static Expr, env: &Env) -> XR<Value> {
        match e {
            Expr::Name(n, l) => {
                self.line = *l;
                self.lookup(env, n)
            }
            Expr::Lit(l, _) => self.lit(l),
            Expr::Str(segs, _) => {
                let mut s = String::new();
                for seg in segs {
                    match seg {
                        StrSeg::Lit(t) => s.push_str(t),
                        StrSeg::Expr(x) => {
                            let v = self.eval(x, env)?;
                            s.push_str(&self.show(&v));
                        }
                    }
                }
                Ok(text(&s))
            }
            Expr::Lambda(params, body, _) => Ok(Value::Fn(Rc::new(Closure { params: params.as_slice(), body, env: env.clone() }))),
            Expr::Api(call) => self.api_call(call, env),
            Expr::Match(subj, arms, l) => {
                self.line = *l;
                self.eval_match(subj.as_deref(), arms, env)
            }
            Expr::Transaction(body, l) => {
                self.line = *l;
                self.transaction(body, env)
            }
            Expr::Tuple(items, _) => {
                let mut out = Vec::new();
                for it in items {
                    out.push(self.eval(it, env)?);
                }
                Ok(Value::Tuple(Rc::new(out)))
            }
            Expr::List(items, _) => {
                let mut out = Vec::new();
                for it in items {
                    if let Expr::Spread(inner, _) = it {
                        let v = self.eval(inner, env)?;
                        out.extend(self.iter_values(&v)?);
                    } else {
                        out.push(self.eval(it, env)?);
                    }
                }
                Ok(list(out))
            }
            Expr::Map(entries, _) => {
                let mut m = IndexMap::new();
                for (k, v) in entries {
                    match k {
                        None => {
                            let x = self.eval(v, env)?;
                            match x {
                                Value::Map(o) => {
                                    for (k2, v2) in o.borrow().iter() {
                                        m.insert(k2.clone(), v2.clone());
                                    }
                                }
                                Value::Null => {}
                                Value::Row(_) => {
                                    if let serde_json::Value::Object(o) = self.to_json(&x)? {
                                        for (k2, v2) in o {
                                            m.insert(k2, crate::out::from_json(&v2));
                                        }
                                    }
                                }
                                other => return Err(self.bug(format!("can't spread a {} into a map", other.type_name()))),
                            }
                        }
                        Some(k) => {
                            let x = self.eval(v, env)?;
                            m.insert(k.clone(), x);
                        }
                    }
                }
                Ok(map(m))
            }
            Expr::Member(obj, name, safe, l) => {
                let v = self.eval(obj, env)?;
                self.line = *l;
                if v.is_null() && *safe {
                    return Ok(Value::Null);
                }
                self.member(v, name, None, env)
            }
            Expr::Call(callee, args, kwargs, l) => {
                self.line = *l;
                self.call_expr(callee, args, kwargs, env)
            }
            Expr::Index(obj, idx, l) => {
                let o = self.eval(obj, env)?;
                let i = self.eval(idx, env)?;
                self.line = *l;
                self.index(o, i)
            }
            Expr::Pick(base, items, l) => {
                let v = self.eval(base, env)?;
                self.line = *l;
                self.pick(v, items)
            }
            Expr::Bin(op, a, b, l) => {
                self.line = *l;
                self.eval_bin(*op, a, b, env)
            }
            Expr::Not(x, _) => Ok(Value::Bool(!self.eval(x, env)?.truthy())),
            Expr::Neg(x, _) => match self.eval(x, env)? {
                Value::Int(n) => Ok(Value::Int(-n)),
                Value::Num(n) => Ok(Value::Num(-n)),
                Value::Dur(d) => Ok(Value::Dur(-d)),
                Value::Null => Ok(Value::Null),
                o => Err(self.bug(format!("can't negate a {}", o.type_name()))),
            },
            Expr::Spread(..) => Err(self.bug("'...' works only inside a list, a map or out")),
            Expr::Range(a, b, _) => {
                let lo = match a {
                    Some(x) => self.eval(x, env)?,
                    None => Value::Null,
                };
                let hi = match b {
                    Some(x) => self.eval(x, env)?,
                    None => Value::Null,
                };
                Ok(Value::Range(Box::new(lo), Box::new(hi)))
            }
            Expr::Tern(c, a, b, _) => {
                if self.eval(c, env)?.truthy() {
                    self.eval(a, env)
                } else {
                    self.eval(b, env)
                }
            }
            Expr::Iff(x, c, _) => {
                if self.eval(c, env)?.truthy() {
                    self.eval(x, env)
                } else {
                    Ok(Value::Null)
                }
            }
            Expr::AssignE(..) => Err(self.bug("assignment inside an expression works only in the apps")),
        }
    }

    fn eval_bin(&mut self, op: BinOp, a: &'static Expr, b: &'static Expr, env: &Env) -> XR<Value> {
        match op {
            BinOp::And => {
                let l = self.eval(a, env)?;
                if !l.truthy() {
                    return Ok(Value::Bool(false));
                }
                Ok(Value::Bool(self.eval(b, env)?.truthy()))
            }
            BinOp::Or => {
                let l = self.eval(a, env)?;
                if l.truthy() {
                    return Ok(Value::Bool(true));
                }
                Ok(Value::Bool(self.eval(b, env)?.truthy()))
            }
            BinOp::Coalesce => {
                let l = self.eval(a, env)?;
                if !l.is_null() {
                    return Ok(l);
                }
                self.eval(b, env)
            }
            BinOp::Eq | BinOp::Ne | BinOp::In | BinOp::NotIn | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let (l, r) = self.eval_pair(a, b, env)?;
                self.binop(op, l, r)
            }
            _ => {
                let l = self.eval(a, env)?;
                let r = self.eval(b, env)?;
                self.binop(op, l, r)
            }
        }
    }

    /// Evaluates both sides of a comparison; a bare name on one side may be a value of the other side's enum.
    /// A bare name that means nothing in scope: compared with a text (like `r.code == out_of_stock`) it is that text.
    fn code_name(&self, env: &Env, e: &Expr) -> Option<Value> {
        let n = match e {
            Expr::Name(n, _) => n.as_str(),
            _ => return None,
        };
        if self.is_local(env, n)
            || matches!(n, "me" | "now" | "today" | "app" | "config" | "self" | "ip" | "user" | "created" | "null" | "true" | "false")
            || self.prog.consts.contains_key(n)
            || self.prog.fns.contains_key(n)
            || self.model_idx(n).is_some()
            || self.enum_idx(n).is_some()
            || !self.prog.enums_with_value(n).is_empty()
            || self.prog.extern_fns.contains(n)
            || self.prog.extern_models.contains(n)
        {
            return None;
        }
        let mut cur = Some(env.clone());
        while let Some(s) = cur {
            if let Some(Value::Row(r)) = &s.this {
                if self.row_has(r.borrow().model, n) {
                    return None;
                }
            }
            if let Some(Value::Map(m)) = &s.this {
                if m.borrow().contains_key(n) {
                    return None;
                }
            }
            cur = s.parent.clone();
        }
        Some(text(n))
    }

    fn eval_pair(&mut self, a: &'static Expr, b: &'static Expr, env: &Env) -> XR<(Value, Value)> {
        if let Some(r) = self.code_name(env, b) {
            // The left side runs once, even when the name then has to be read some other way.
            let l = self.eval(a, env)?;
            if matches!(l, Value::Text(_) | Value::Null) {
                return Ok((l, r));
            }
            let hint = self.value_enum(&l);
            let r = self.eval_hint(b, env, hint)?;
            return Ok((l, r));
        }
        let a_bare = matches!(a, Expr::Name(n, _) if !self.is_local(env, n) && !self.prog.enums_with_value(n).is_empty());
        if a_bare {
            let r = self.eval(b, env)?;
            let hint = self.value_enum(&r);
            let l = self.eval_hint(a, env, hint)?;
            return Ok((l, r));
        }
        let l = self.eval(a, env)?;
        let hint = self.value_enum(&l);
        let r = self.eval_hint(b, env, hint)?;
        Ok((l, r))
    }

    pub fn value_enum(&self, v: &Value) -> Option<u32> {
        match v {
            Value::Enum(e, _) => Some(*e),
            Value::List(l) => l.borrow().first().and_then(|x| self.value_enum(x)),
            _ => None,
        }
    }

    pub fn binop(&mut self, op: BinOp, l: Value, r: Value) -> XR<Value> {
        use Value::*;
        Ok(match op {
            BinOp::Eq => Bool(self.equals(&l, &r)),
            BinOp::Ne => Bool(!self.equals(&l, &r)),
            BinOp::Lt => Bool(self.compare(&l, &r) == Some(Ordering::Less)),
            BinOp::Le => Bool(matches!(self.compare(&l, &r), Some(Ordering::Less | Ordering::Equal))),
            BinOp::Gt => Bool(self.compare(&l, &r) == Some(Ordering::Greater)),
            BinOp::Ge => Bool(matches!(self.compare(&l, &r), Some(Ordering::Greater | Ordering::Equal))),
            BinOp::In => Bool(self.contains(&r, &l)?),
            BinOp::NotIn => Bool(!self.contains(&r, &l)?),
            BinOp::Add => match (&l, &r) {
                (Int(a), Int(b)) => Int(a.wrapping_add(*b)),
                (Text(a), _) => text(&format!("{}{}", a, self.show(&r))),
                (_, Text(b)) if !l.is_null() => text(&format!("{}{}", self.show(&l), b)),
                (Time(t), Dur(d)) | (Dur(d), Time(t)) => Time(t + d),
                (Date(t), Dur(d)) | (Dur(d), Date(t)) => Date(t + d.div_euclid(86_400_000)),
                (Dur(a), Dur(b)) => Dur(a + b),
                (List(a), List(b)) => {
                    let mut v = a.borrow().clone();
                    v.extend(b.borrow().iter().cloned());
                    list(v)
                }
                (Map(a), Map(b)) => {
                    let mut m = a.borrow().clone();
                    for (k, v) in b.borrow().iter() {
                        m.insert(k.clone(), v.clone());
                    }
                    map(m)
                }
                (Null, _) | (_, Null) => Null,
                _ => self.num_op(&l, &r, |a, b| a + b, "+")?,
            },
            BinOp::Sub => match (&l, &r) {
                (Int(a), Int(b)) => Int(a.wrapping_sub(*b)),
                (Time(a), Time(b)) => Dur(a - b),
                (Time(t), Dur(d)) => Time(t - d),
                (Date(a), Date(b)) => Dur((a - b) * 86_400_000),
                (Date(t), Dur(d)) => Date(t - d.div_euclid(86_400_000)),
                (Dur(a), Dur(b)) => Dur(a - b),
                (Null, _) | (_, Null) => Null,
                _ => self.num_op(&l, &r, |a, b| a - b, "-")?,
            },
            BinOp::Mul => match (&l, &r) {
                (Int(a), Int(b)) => Int(a.wrapping_mul(*b)),
                (Dur(d), x) | (x, Dur(d)) if x.as_f64().is_some() => Dur((*d as f64 * x.as_f64().unwrap()) as i64),
                (Null, _) | (_, Null) => Null,
                _ => self.num_op(&l, &r, |a, b| a * b, "*")?,
            },
            BinOp::Div => match (&l, &r) {
                (Dur(a), Dur(b)) if *b != 0 => Num(*a as f64 / *b as f64),
                (Dur(d), x) if x.as_f64().map_or(false, |v| v != 0.0) => Dur((*d as f64 / x.as_f64().unwrap()) as i64),
                (Null, _) | (_, Null) => Null,
                _ => {
                    if r.as_f64() == Some(0.0) {
                        return Err(self.bug("division by zero"));
                    }
                    self.num_op(&l, &r, |a, b| a / b, "/")?
                }
            },
            BinOp::Mod => match (&l, &r) {
                (Int(a), Int(b)) if *b != 0 => Int(a.rem_euclid(*b)),
                (Null, _) | (_, Null) => Null,
                _ => {
                    if r.as_f64() == Some(0.0) {
                        return Err(self.bug("division by zero"));
                    }
                    self.num_op(&l, &r, |a, b| a.rem_euclid(b), "%")?
                }
            },
            BinOp::And => Bool(l.truthy() && r.truthy()),
            BinOp::Or => Bool(l.truthy() || r.truthy()),
            BinOp::Coalesce => {
                if l.is_null() {
                    r
                } else {
                    l
                }
            }
        })
    }

    fn num_op(&self, l: &Value, r: &Value, f: impl Fn(f64, f64) -> f64, op: &str) -> XR<Value> {
        match (l.as_f64(), r.as_f64()) {
            (Some(a), Some(b)) if !matches!(l, Value::Bool(_)) && !matches!(r, Value::Bool(_)) => Ok(Value::Num(f(a, b))),
            _ => Err(self.bug(format!("can't do {} {} {}", l.type_name(), op, r.type_name()))),
        }
    }

    pub fn contains(&mut self, coll: &Value, x: &Value) -> XR<bool> {
        Ok(match coll {
            Value::List(l) => l.borrow().iter().any(|v| self.equals(v, x)),
            Value::Tuple(t) => t.iter().any(|v| self.equals(v, x)),
            Value::Text(s) => match x {
                Value::Null => false,
                _ => s.contains(&self.show(x)),
            },
            Value::Map(m) => m.borrow().contains_key(&self.show(x)),
            Value::Range(lo, hi) => {
                (lo.is_null() || matches!(self.compare(x, lo), Some(Ordering::Greater | Ordering::Equal)))
                    && (hi.is_null() || matches!(self.compare(x, hi), Some(Ordering::Less | Ordering::Equal)))
            }
            Value::Query(q) => {
                if x.is_null() {
                    return Ok(false);
                }
                let mut q2 = (**q).clone();
                let id = sql_of_simple(x);
                q2.conds.push(Sql::new("t0.id = ?", vec![id]));
                self.query_exists(&q2)?
            }
            Value::Page(p) => p.items.iter().any(|v| self.equals(v, x)),
            Value::Null => false,
            other => return Err(self.bug(format!("'in' needs a list, text, map or range, not a {}", other.type_name()))),
        })
    }

    fn index(&mut self, o: Value, i: Value) -> XR<Value> {
        match &o {
            Value::List(l) => {
                let l = l.borrow();
                let n = match i.as_i64() {
                    Some(n) => n,
                    None => return Err(self.bug("a list index is a number")),
                };
                let n = if n < 0 { l.len() as i64 + n } else { n };
                Ok(l.get(n as usize).cloned().unwrap_or(Value::Null))
            }
            Value::Tuple(t) => Ok(t.get(i.as_i64().unwrap_or(-1) as usize).cloned().unwrap_or(Value::Null)),
            Value::Map(m) => Ok(m.borrow().get(&self.show(&i)).cloned().unwrap_or(Value::Null)),
            Value::Text(s) => {
                let n = i.as_i64().unwrap_or(0);
                let chars: Vec<char> = s.chars().collect();
                let n = if n < 0 { chars.len() as i64 + n } else { n };
                Ok(chars.get(n as usize).map(|c| text(&c.to_string())).unwrap_or(Value::Null))
            }
            Value::Page(p) => Ok(p.items.get(i.as_i64().unwrap_or(-1) as usize).cloned().unwrap_or(Value::Null)),
            Value::Null => Ok(Value::Null),
            Value::Row(_) => self.member(o.clone(), &self.show(&i), None, &new_env(None, None, true)),
            _ => Err(self.bug(format!("can't index a {}", o.type_name()))),
        }
    }

    /// `x{a b}`: a map of some of x's members; a list of maps for a list.
    pub fn pick(&mut self, v: Value, items: &'static [OutItem]) -> XR<Value> {
        match &v {
            Value::Null => Ok(Value::Null),
            Value::List(_) | Value::Query(_) | Value::Page(_) => {
                let vals = self.iter_values(&v)?;
                self.preload_items(&vals, items)?;
                let mut out = Vec::new();
                for x in vals {
                    out.push(self.pick(x, items)?);
                }
                Ok(list(out))
            }
            _ => {
                let j = self.shape_items(&v, items, &new_env(None, Some(v.clone()), true))?;
                Ok(crate::out::from_json(&serde_json::Value::Object(j)))
            }
        }
    }

    // ------------------------------------------------------------ match

    fn eval_match(&mut self, subj: Option<&'static Expr>, arms: &'static [Arm], env: &Env) -> XR<Value> {
        if arms.is_empty() {
            return Err(self.bug("match needs its arms on indented lines below"));
        }
        let s = match subj {
            Some(e) => Some(self.eval(e, env)?),
            None => None,
        };
        let hint = s.as_ref().and_then(|v| self.value_enum(v));
        for arm in arms {
            let hit = if arm.pats.is_empty() {
                true
            } else {
                let mut any = false;
                for p in &arm.pats {
                    match &s {
                        Some(sv) => {
                            let pv = self.eval_hint(p, env, hint)?;
                            let ok = match &pv {
                                Value::Range(..) | Value::List(_) => self.contains(&pv, sv)?,
                                _ => self.equals(sv, &pv),
                            };
                            if ok {
                                any = true;
                                break;
                            }
                        }
                        None => {
                            if self.eval(p, env)?.truthy() {
                                any = true;
                                break;
                            }
                        }
                    }
                }
                any
            };
            if hit {
                let hint = self.ret_hints.last().copied().flatten();
                if arm.body.len() == 1 {
                    if let Stmt::Expr(e) = &arm.body[0] {
                        return self.eval_hint(e, env, hint);
                    }
                }
                return self.exec_block(&arm.body, env);
            }
        }
        Ok(Value::Null)
    }

    // ------------------------------------------------------------ statements

    pub fn exec_block(&mut self, b: &'static [Stmt], env: &Env) -> XR<Value> {
        let mut last = Value::Null;
        for s in b {
            last = self.exec(s, env)?;
        }
        Ok(last)
    }

    fn exec(&mut self, s: &'static Stmt, env: &Env) -> XR<Value> {
        self.line = s.line();
        match s {
            Stmt::Expr(e) => {
                let hint = self.ret_hints.last().copied().flatten();
                self.eval_hint(e, env, hint)
            }
            Stmt::Assign(targets, op, val, _) => {
                let hint = if targets.len() == 1 {
                    match &targets[0] {
                        Expr::Member(obj, f, _, _) => {
                            let o = self.eval(obj, env)?;
                            self.field_hint(&o, f)
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let mut v = self.eval_hint(val, env, hint)?;
                if targets.len() > 1 {
                    let items = match &v {
                        Value::Tuple(t) => t.as_ref().clone(),
                        Value::List(l) => l.borrow().clone(),
                        _ => return Err(self.bug("unpacking needs a value made by 'return a, b'")),
                    };
                    for (i, t) in targets.iter().enumerate() {
                        self.assign(env, t, items.get(i).cloned().unwrap_or(Value::Null))?;
                    }
                    return Ok(Value::Null);
                }
                if *op != AssignOp::Set {
                    let cur = self.eval(&targets[0], env)?;
                    v = self.binop(if *op == AssignOp::Add { BinOp::Add } else { BinOp::Sub }, cur, v)?;
                    if let (AssignOp::Add, Value::Null) = (op, &v) {
                        v = self.eval(val, env)?;
                    }
                }
                self.assign(env, &targets[0], v)?;
                Ok(Value::Null)
            }
            Stmt::If(chain, els, _) => {
                for (c, body) in chain {
                    if self.eval(c, env)?.truthy() {
                        return self.exec_block(body, env);
                    }
                }
                match els {
                    Some(b) => self.exec_block(b, env),
                    None => Ok(Value::Null),
                }
            }
            Stmt::For(names, it, body, _) => {
                let coll = self.eval(it, env)?;
                let items = self.iter_values(&coll)?;
                for (i, item) in items.into_iter().enumerate() {
                    if names.len() == 2 {
                        if let Value::Tuple(t) = &item {
                            if t.len() == 2 {
                                self.assign_name(env, &names[0], t[0].clone());
                                self.assign_name(env, &names[1], t[1].clone());
                            }
                        } else {
                            self.assign_name(env, &names[0], item.clone());
                            self.assign_name(env, &names[1], Value::Int(i as i64));
                        }
                    } else {
                        self.assign_name(env, &names[0], item);
                    }
                    match self.exec_block(body, env) {
                        Ok(_) => {}
                        Err(Flow::Break) => break,
                        Err(Flow::Continue) => continue,
                        Err(e) => return Err(e),
                    }
                }
                Ok(Value::Null)
            }
            Stmt::Return(exprs, cl, _) => {
                let hint = self.ret_hints.last().copied().flatten();
                let v = match exprs.len() {
                    0 => Value::Null,
                    1 => self.eval_hint(&exprs[0], env, hint)?,
                    _ => {
                        let mut out = Vec::new();
                        for e in exprs {
                            out.push(self.eval(e, env)?);
                        }
                        Value::Tuple(Rc::new(out))
                    }
                };
                if cl.status.is_none() && cl.msg.is_none() && cl.meta.is_none() {
                    return Err(Flow::Ret(v));
                }
                let args = match &cl.with {
                    Some(w) => self.eval(w, env)?,
                    None => Value::Null,
                };
                let msg = match &cl.msg {
                    None => None,
                    Some(Msg::Key(k)) => Some(self.message(k, &args)),
                    Some(Msg::Expr(e)) => {
                        let m = self.eval(e, env)?;
                        Some(self.show(&m))
                    }
                };
                let meta = match &cl.meta {
                    Some(m) => self.eval(m, env)?,
                    None => Value::Null,
                };
                Err(Flow::Ret(Value::Reply(Rc::new(Reply { data: v, status: cl.status.map(|s| s as u16), msg, meta }))))
            }
            Stmt::Check(c, other, _) => {
                if self.eval(c, env)?.truthy() {
                    return Ok(Value::Null);
                }
                self.exec(other, env)
            }
            Stmt::Fail(code, val, cl, _) => {
                if let Some(code) = code {
                    if self.is_local(env, code) {
                        let v = self.lookup(env, code)?;
                        return Err(self.raise(v));
                    }
                    let status = cl.status.map(|s| s as u16).or_else(|| builtin_status(code)).unwrap_or(400);
                    let mut e = ErrVal::new(code, status);
                    if let Some(d) = &cl.data {
                        e.data = self.eval(d, env)?;
                    }
                    if let Some(w) = &cl.with {
                        e.args = self.eval(w, env)?;
                    }
                    match &cl.msg {
                        Some(Msg::Key(k)) => e.msg = Some(k.clone()),
                        Some(Msg::Expr(x)) => {
                            let m = self.eval(x, env)?;
                            e.msg_text = Some(self.show(&m));
                        }
                        None => {}
                    }
                    return Err(Flow::Err(Rc::new(e)));
                }
                let v = self.eval(val.as_ref().unwrap(), env)?;
                Err(self.raise(v))
            }
            Stmt::Invalid(field, code, _) => {
                let mut e = ErrVal::new("validation_failed", 422);
                let msg = self.message(code, &Value::Null);
                e.errors.push((field.clone(), msg));
                Err(Flow::Err(Rc::new(e)))
            }
            Stmt::Try(body, catches, _) => match self.exec_block(body, env) {
                Err(Flow::Err(e)) => {
                    for c in catches {
                        let ok = match &c.ty {
                            None => true,
                            Some(t) if t == "Error" => true,
                            Some(t) => *t == e.kind,
                        };
                        if ok {
                            if let Some(v) = &c.var {
                                self.assign_name(env, v, Value::Error(e.clone()));
                            }
                            return self.exec_block(&c.body, env);
                        }
                    }
                    Err(Flow::Err(e))
                }
                other => other,
            },
            Stmt::Lock(key, ttl, wait, body, _) => {
                let k = self.eval(key, env)?;
                let k = self.show(&k);
                let ttl = match ttl {
                    Some(t) => match self.eval(t, env)? {
                        Value::Dur(d) => d,
                        _ => 60_000,
                    },
                    None => 60_000,
                };
                let wait = match wait {
                    Some(t) => match self.eval(t, env)? {
                        Value::Dur(d) => d,
                        _ => 10_000,
                    },
                    None => 10_000,
                };
                self.lock(&k, ttl, wait)?;
                let r = self.exec_block(body, env);
                self.unlock(&k);
                r
            }
            Stmt::Queue(e, _) => {
                self.queue(e, env)?;
                Ok(Value::Null)
            }
            Stmt::Report(e, _) => {
                let v = self.eval(e, env)?;
                let file = self.prog.files.get(self.file).cloned().unwrap_or_default();
                match &v {
                    Value::Error(er) => eprintln!("report {}:{}: {} {}", file, self.line, er.code, er.detail),
                    _ => eprintln!("report {}:{}: {}", file, self.line, self.show(&v)),
                }
                Ok(Value::Null)
            }
            Stmt::Expect(e, _) => {
                let v = self.eval(e, env)?;
                if !v.truthy() {
                    let mut er = ErrVal::new("expect_failed", 500);
                    er.kind = "ExpectFailed".into();
                    er.retryable = false;
                    let why = self.explain_expect(e, env);
                    er.detail = format!("line {}: expect failed{}", self.line, why);
                    return Err(Flow::Err(Rc::new(er)));
                }
                Ok(Value::Null)
            }
            Stmt::Continue(_) => Err(Flow::Continue),
            Stmt::Break(_) => Err(Flow::Break),
            Stmt::Transaction(body, _) => self.transaction(body, env),
            Stmt::Ui(u, _) if u.kind == "toast" && self.toasts.is_some() => {
                let msg = match u.exprs.first() {
                    Some(e) => {
                        let v = self.eval(e, env)?;
                        self.show(&v)
                    }
                    None => String::new(),
                };
                if let Some(t) = self.toasts.as_mut() {
                    t.push(msg);
                }
                Ok(Value::Null)
            }
            Stmt::Ui(u, _) => Err(self.bug(format!("'{}' works only in the apps", u.kind))),
        }
    }

    fn explain_expect(&mut self, e: &'static Expr, env: &Env) -> String {
        if let Expr::Bin(op, a, b, _) = e {
            if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                if let Ok((l, r)) = self.eval_pair(a, b, env) {
                    let lj = self.plain_json(&l);
                    let rj = self.plain_json(&r);
                    return format!(": {} {} {}", lj, op.text(), rj);
                }
            }
        }
        String::new()
    }

    pub fn raise(&self, v: Value) -> Flow {
        match v {
            Value::Error(e) => Flow::Err(e),
            Value::Text(t) => {
                let status = builtin_status(&t).unwrap_or(400);
                Flow::Err(Rc::new(ErrVal::new(&t, status)))
            }
            other => self.bug(format!("fail needs an error, not a {}", other.type_name())),
        }
    }

    fn transaction(&mut self, body: &'static [Stmt], env: &Env) -> XR<Value> {
        self.tx_depth += 1;
        if let Err(e) = self.db.begin() {
            self.tx_depth -= 1;
            return Err(self.bug(format!("database: {}", e)));
        }
        let mut r = self.exec_block(body, env);
        let mut failed = matches!(&r, Err(Flow::Err(_)));
        if let Err(e) = self.db.finish(!failed) {
            if !failed {
                failed = true;
                r = Err(self.dberr(e));
            }
        }
        self.files_tx_end(self.tx_depth, !failed);
        self.tx_depth -= 1;
        if let Err(Flow::Err(_)) = &r {
            self.cache.clear();
        }
        r
    }

    fn lock(&mut self, key: &str, ttl: i64, wait: i64) -> XR<()> {
        let deadline = tu::now_ms() + wait;
        let mut locks = self.sh.locks.lock().unwrap();
        loop {
            let now = tu::now_ms();
            match locks.get(key) {
                Some(exp) if *exp > now => {
                    if now >= deadline {
                        return Err(err("try_again", 503));
                    }
                    let left = (deadline - now).min(*exp - now).max(1) as u64;
                    let (g, _) = self.sh.lock_cv.wait_timeout(locks, std::time::Duration::from_millis(left)).unwrap();
                    locks = g;
                }
                _ => {
                    locks.insert(key.to_string(), now + ttl);
                    return Ok(());
                }
            }
        }
    }

    fn unlock(&mut self, key: &str) {
        let mut locks = self.sh.locks.lock().unwrap();
        locks.remove(key);
        self.sh.lock_cv.notify_all();
    }

    // ------------------------------------------------------------ calls

    pub fn eval_args(&mut self, args: &'static [Arg], env: &Env, hints: &[Option<u32>]) -> XR<Vec<Value>> {
        let mut out = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if let Expr::Spread(inner, _) = &a.e {
                let v = self.eval(inner, env)?;
                out.extend(self.iter_values(&v)?);
                continue;
            }
            let h = hints.get(i).copied().flatten();
            out.push(self.eval_hint(&a.e, env, h)?);
        }
        Ok(out)
    }

    pub fn param_hints(&self, f: &FnDef) -> Vec<Option<u32>> {
        f.params.iter().map(|p| self.kind_hint(&p.kind).or_else(|| self.type_hint(&p.ty, ""))).collect()
    }

    fn call_expr(&mut self, callee: &'static Expr, args: &'static [Arg], kwargs: &'static [(String, Expr)], env: &Env) -> XR<Value> {
        match callee {
            Expr::Member(obj, name, safe, _) => {
                let v = self.eval(obj, env)?;
                if v.is_null() && *safe {
                    return Ok(Value::Null);
                }
                self.member(v, name, Some((args, kwargs)), env)
            }
            Expr::Name(n, _) => {
                // a local function value
                if self.is_local(env, n) {
                    let v = self.lookup(env, n)?;
                    if let Value::Fn(c) = v {
                        let vals = self.eval_args(args, env, &[])?;
                        return self.call_closure(&c, vals);
                    }
                    if let Value::Model(_) | Value::EnumType(_) = v {
                    } else {
                        return Err(self.bug(format!("'{}' is a {}, not a function", n, v.type_name())));
                    }
                }
                // a method of the current row or enum value
                if let Some(t) = self.this_of(env) {
                    let f = match &t {
                        Value::Row(r) => self.prog.models[r.borrow().model as usize].fns.get(n.as_str()),
                        Value::Enum(e, _) => self.prog.enums[*e as usize].fns.get(n.as_str()),
                        _ => None,
                    };
                    if let Some(f) = f {
                        let hints = self.param_hints(f);
                        let vals = self.eval_args(args, env, &hints)?;
                        let kw = self.eval_kwargs(kwargs, env, Some(f))?;
                        return self.call_fn(f, Some(t), vals, kw, None);
                    }
                }
                if let Some(f) = self.prog.fns.get(n.as_str()) {
                    let hints = self.param_hints(f);
                    let vals = self.eval_args(args, env, &hints)?;
                    let kw = self.eval_kwargs(kwargs, env, Some(f))?;
                    return self.call_fn(f, None, vals, kw, None);
                }
                if let (Some(cmd), Some(f)) = (self.prog.extern_runs.get(n.as_str()), self.prog.xfns.get(n.as_str())) {
                    return self.call_helper(cmd, f, args, kwargs, env);
                }
                if self.prog.extern_fns.contains(n.as_str()) {
                    return Err(self.bug(format!("'{}' is an extern fn: it is defined outside this program and can't run here", n)));
                }
                self.builtin_call(n, args, kwargs, env)
            }
            other => {
                let v = self.eval(other, env)?;
                match v {
                    Value::Fn(c) => {
                        let vals = self.eval_args(args, env, &[])?;
                        self.call_closure(&c, vals)
                    }
                    o => Err(self.bug(format!("a {} can't be called", o.type_name()))),
                }
            }
        }
    }

    /// An extern fn that a helper program implements: the args go out as the API would send them
    /// (rows in their `out` shape) and the reply comes back as the fn's return type.
    fn call_helper(&mut self, cmd: &'static str, f: &'static FnDef, args: &'static [Arg], kwargs: &'static [(String, Expr)], env: &Env) -> XR<Value> {
        let hints = self.param_hints(f);
        let mut vals = self.eval_args(args, env, &hints)?;
        let kw = self.eval_kwargs(kwargs, env, Some(f))?;
        let mut out = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let v = if i < vals.len() {
                std::mem::replace(&mut vals[i], Value::Null)
            } else if let Some((_, v)) = kw.iter().find(|(k, _)| *k == p.name) {
                v.clone()
            } else if let Some(d) = &p.default {
                self.eval(d, env)?
            } else {
                Value::Null
            };
            out.push(self.to_json(&v)?);
        }
        let started = std::time::Instant::now();
        match crate::helper::call(cmd, &f.name, out) {
            Ok(j) => {
                if std::env::var("X_HELPER_LOG").is_ok() {
                    eprintln!("helper: {} ({} ms)", f.name, started.elapsed().as_millis());
                }
                self.from_helper(&j, f.ret.as_ref(), &f.name)
            }
            Err(crate::helper::Fail::Broken(m)) => Err(self.bug(m)),
            Err(crate::helper::Fail::Timeout) => {
                let mut e = ErrVal::new("helper_timeout", 504);
                e.detail = format!("{} took longer than {} s", f.name, crate::helper::timeout().as_secs());
                e.retryable = true;
                Err(Flow::Err(Rc::new(e)))
            }
            Err(crate::helper::Fail::App { code, message, status }) => {
                let mut e = ErrVal::new(&code, status);
                if !message.is_empty() {
                    e.msg_text = Some(message);
                }
                Err(Flow::Err(Rc::new(e)))
            }
        }
    }

    /// A helper's reply as a value of the declared type.
    fn from_helper(&mut self, j: &serde_json::Value, ty: Option<&TypeRef>, fname: &str) -> XR<Value> {
        use serde_json::Value as J;
        if j.is_null() {
            return Ok(Value::Null);
        }
        let ty = match ty {
            Some(t) => t,
            None => return Ok(Value::Null),
        };
        match ty {
            TypeRef::List(inner) => match j {
                J::Array(a) => {
                    let mut items = Vec::new();
                    for x in a {
                        items.push(self.from_helper(x, Some(inner), fname)?);
                    }
                    Ok(Value::List(Rc::new(std::cell::RefCell::new(items))))
                }
                _ => Err(self.bug(format!("{} should return a list, and the helper sent {}", fname, j))),
            },
            TypeRef::Named(n, _) => {
                let bad = |me: &Self, what: &str| me.bug(format!("{} should return {}, and the helper sent {}", fname, what, j));
                match n.as_str() {
                    "text" | "email" | "url" | "color" => match j {
                        J::String(s) => Ok(text(s)),
                        J::Number(x) => Ok(text(&x.to_string())),
                        _ => Err(bad(self, "text")),
                    },
                    "int" => j.as_i64().or_else(|| j.as_f64().map(|x| x.round() as i64)).map(Value::Int).ok_or_else(|| bad(self, "a whole number")),
                    "num" | "money" => j.as_f64().map(Value::Num).ok_or_else(|| bad(self, "a number")),
                    "bool" => j.as_bool().map(Value::Bool).ok_or_else(|| bad(self, "true or false")),
                    "time" => j.as_str().and_then(|s| self.parse_local(s)).map(Value::Time).ok_or_else(|| bad(self, "a time")),
                    "date" => j.as_str().and_then(tu::parse_date).map(Value::Date).ok_or_else(|| bad(self, "a date")),
                    "phone" => j
                        .as_str()
                        .and_then(|s| crate::phone::normalize(s, &self.prog.app.region, false))
                        .map(|p| Value::Phone(Rc::from(p.as_str())))
                        .ok_or_else(|| bad(self, "a phone number")),
                    _ => {
                        if let Some(m) = self.model_idx(n) {
                            // a row by its id, or an object with one
                            let id = match j {
                                J::Object(o) => o.get("id").cloned().unwrap_or(J::Null),
                                other => other.clone(),
                            };
                            let idv = crate::out::from_json(&id);
                            if idv.is_null() {
                                return Err(bad(self, &format!("a {} or its id", n)));
                            }
                            return self.find_by_id(m, &idv, false);
                        }
                        if let Some(e) = self.enum_idx(n) {
                            if let Some(s) = j.as_str() {
                                if let Some(v) = self.enum_value(e, s) {
                                    return Ok(v);
                                }
                            }
                            return Err(bad(self, &format!("one of {}'s values", n)));
                        }
                        Ok(crate::out::from_json(j))
                    }
                }
            }
            _ => Ok(crate::out::from_json(j)),
        }
    }

    pub fn eval_kwargs(&mut self, kwargs: &'static [(String, Expr)], env: &Env, f: Option<&FnDef>) -> XR<Vec<(String, Value)>> {
        let mut out = Vec::new();
        for (k, e) in kwargs {
            let hint = f.and_then(|f| f.params.iter().find(|p| &p.name == k)).and_then(|p| self.kind_hint(&p.kind));
            out.push((k.clone(), self.eval_hint(e, env, hint)?));
        }
        Ok(out)
    }

    pub fn call_fn(&mut self, f: &'static FnDef, this: Option<Value>, args: Vec<Value>, kwargs: Vec<(String, Value)>, extra: Option<Vec<(String, Value)>>) -> XR<Value> {
        if self.depth > 200 {
            return Err(self.bug(format!("'{}' calls itself too deeply", f.name)));
        }
        let env = new_env(None, this, true);
        if args.len() > f.params.len() {
            return Err(self.bug(format!("'{}' takes {} arguments, not {}", f.name, f.params.len(), args.len())));
        }
        let mut args = args.into_iter();
        for p in &f.params {
            let v = match args.next() {
                Some(v) => v,
                None => match kwargs.iter().find(|k| k.0 == p.name) {
                    Some(k) => k.1.clone(),
                    None => match &p.default {
                        Some(d) => {
                            let h = self.kind_hint(&p.kind);
                            self.eval_hint(d, &env, h)?
                        }
                        None if p.nullable => Value::Null,
                        None => return Err(self.bug(format!("'{}' needs the argument '{}'", f.name, p.name))),
                    },
                },
            };
            set_var(&env, &p.name, v);
        }
        if let Some(extra) = extra {
            for (k, v) in extra {
                set_var(&env, &k, v);
            }
        }
        let saved = (self.file, self.line);
        self.file = f.file;
        self.depth += 1;
        let hint = self.type_hint(&f.ret, &f.name);
        self.ret_hints.push(hint);
        let r = match &f.body {
            FnBody::Expr(e) => self.eval_hint(e, &env, hint),
            FnBody::Block(b) => self.exec_block(b, &env),
            FnBody::None => Err(self.bug(format!("'{}' has no body", f.name))),
        };
        self.ret_hints.pop();
        self.depth -= 1;
        let r = match r {
            Err(Flow::Ret(v)) => Ok(v),
            Err(Flow::Break) | Err(Flow::Continue) => Ok(Value::Null),
            other => other,
        };
        if r.is_ok() {
            self.file = saved.0;
            self.line = saved.1;
        }
        r
    }

    pub fn call_closure(&mut self, c: &Closure, args: Vec<Value>) -> XR<Value> {
        let env = new_env(Some(&c.env), None, true);
        let mut args = args;
        if c.params.len() >= 2 && args.len() == 1 {
            if let Value::Tuple(t) = &args[0] {
                args = t.as_ref().clone();
            }
        }
        for (i, p) in c.params.iter().enumerate() {
            set_var(&env, p, args.get(i).cloned().unwrap_or(Value::Null));
        }
        match self.eval(c.body, &env) {
            Err(Flow::Ret(v)) => Ok(v),
            other => other,
        }
    }

    /// Calls a function argument: a lambda, a local function value, or a bare expression over the item.
    pub fn apply(&mut self, f: &'static Expr, env: &Env, item: &Value, idx: usize) -> XR<Value> {
        match f {
            Expr::Lambda(params, body, _) => {
                let e2 = new_env(Some(env), None, true);
                if params.len() >= 2 {
                    if let Value::Tuple(t) = item {
                        for (i, p) in params.iter().enumerate() {
                            set_var(&e2, p, t.get(i).cloned().unwrap_or(Value::Null));
                        }
                    } else {
                        set_var(&e2, &params[0], item.clone());
                        set_var(&e2, &params[1], Value::Int(idx as i64));
                    }
                } else if let Some(p) = params.first() {
                    set_var(&e2, p, item.clone());
                }
                match self.eval(body, &e2) {
                    Err(Flow::Ret(v)) => Ok(v),
                    other => other,
                }
            }
            Expr::Name(n, _) if self.is_local(env, n) => {
                let v = self.lookup(env, n)?;
                if let Value::Fn(c) = v {
                    return self.call_closure(&c, vec![item.clone()]);
                }
                self.apply_bare(f, env, item)
            }
            _ => self.apply_bare(f, env, item),
        }
    }

    fn apply_bare(&mut self, f: &'static Expr, env: &Env, item: &Value) -> XR<Value> {
        let this = match item {
            Value::Row(_) | Value::Map(_) | Value::Enum(..) => Some(item.clone()),
            _ => None,
        };
        let e2 = new_env(Some(env), this, true);
        set_var(&e2, "it", item.clone());
        let hint = self.value_enum(item);
        self.eval_hint(f, &e2, hint)
    }

    // ------------------------------------------------------------ built-in functions

    fn builtin_call(&mut self, n: &str, args: &'static [Arg], kwargs: &'static [(String, Expr)], env: &Env) -> XR<Value> {
        match n {
            "Error" => {
                // Error(code, status, data, msg: "", args: {})
                let mut e = ErrVal::new("error", 400);
                if let Some(a) = args.first() {
                    e.code = match &a.e {
                        Expr::Name(c, _) if !self.is_local(env, c) => c.clone(),
                        other => {
                            let v = self.eval(other, env)?;
                            self.show(&v)
                        }
                    };
                    e.status = builtin_status(&e.code).unwrap_or(400);
                }
                if let Some(a) = args.get(1) {
                    e.status = self.eval(&a.e, env)?.as_i64().unwrap_or(400) as u16;
                }
                if let Some(a) = args.get(2) {
                    e.data = self.eval(&a.e, env)?;
                }
                for (k, x) in kwargs {
                    let v = self.eval(x, env)?;
                    match k.as_str() {
                        "msg" => e.msg_text = Some(self.show(&v)),
                        "args" => e.args = v,
                        "data" => e.data = v,
                        "status" => e.status = v.as_i64().unwrap_or(400) as u16,
                        "retryable" => e.retryable = v.truthy(),
                        _ => {}
                    }
                }
                return Ok(Value::Error(Rc::new(e)));
            }
            "given" => {
                let name = match args.first().map(|a| &a.e) {
                    Some(Expr::Name(x, _)) => x.clone(),
                    _ => return Err(self.bug("given takes a param name")),
                };
                return Ok(Value::Bool(self.req.as_ref().map_or(false, |r| r.given.contains(&name))));
            }
            "changed" => {
                let this = self.this_of(env);
                let row = match this {
                    Some(Value::Row(r)) => r,
                    _ => return Err(self.bug("changed(...) works in model hooks")),
                };
                let r = row.borrow();
                let m = &self.prog.models[r.model as usize];
                for a in args {
                    if let Expr::Name(f, _) = &a.e {
                        let col = m.field(f).map(|x| x.column()).unwrap_or_else(|| f.clone());
                        if r.changed.contains(&col) {
                            return Ok(Value::Bool(true));
                        }
                    }
                }
                return Ok(Value::Bool(false));
            }
            _ => {}
        }
        let vals = self.eval_args(args, env, &[])?;
        let kw = self.eval_kwargs(kwargs, env, None)?;
        let num = |v: &Value| v.as_f64();
        match n {
            "max" | "min" => {
                let items = if vals.len() == 1 { self.iter_values(&vals[0])? } else { vals };
                let mut best: Option<Value> = None;
                for v in items {
                    if v.is_null() {
                        continue;
                    }
                    best = Some(match best {
                        None => v,
                        Some(b) => {
                            let o = self.compare(&v, &b).unwrap_or(Ordering::Equal);
                            if (n == "max" && o == Ordering::Greater) || (n == "min" && o == Ordering::Less) {
                                v
                            } else {
                                b
                            }
                        }
                    });
                }
                Ok(best.unwrap_or(Value::Null))
            }
            "round" => {
                let x = vals.first().and_then(num);
                let d = vals.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
                Ok(match x {
                    None => Value::Null,
                    Some(x) => {
                        let p = 10f64.powi(d as i32);
                        let r = (x * p).round() / p;
                        if d == 0 {
                            Value::Int(r as i64)
                        } else {
                            Value::Num(r)
                        }
                    }
                })
            }
            "floor" => Ok(vals.first().and_then(num).map(|x| Value::Int(x.floor() as i64)).unwrap_or(Value::Null)),
            "ceil" => Ok(vals.first().and_then(num).map(|x| Value::Int(x.ceil() as i64)).unwrap_or(Value::Null)),
            "abs" => Ok(match vals.first() {
                Some(Value::Int(n)) => Value::Int(n.abs()),
                Some(Value::Num(n)) => Value::Num(n.abs()),
                Some(Value::Dur(n)) => Value::Dur(n.abs()),
                _ => Value::Null,
            }),
            "clamp" => {
                if vals.len() != 3 {
                    return Err(self.bug("clamp takes (x, lo, hi)"));
                }
                let (x, lo, hi) = (&vals[0], &vals[1], &vals[2]);
                if self.compare(x, lo) == Some(Ordering::Less) {
                    return Ok(lo.clone());
                }
                if self.compare(x, hi) == Some(Ordering::Greater) {
                    return Ok(hi.clone());
                }
                Ok(x.clone())
            }
            "t" => {
                let key = vals.first().map(|v| self.show(v)).unwrap_or_default();
                let a = vals.get(1).cloned().unwrap_or(Value::Null);
                Ok(text(&self.message(&key, &a)))
            }
            "login" => self.login(vals.first().cloned().unwrap_or(Value::Null), vals.get(1).map(|v| self.show(v))),
            "logout" => self.logout(),
            "logout_others" => self.logout_others(),
            "revoke_tokens" => self.revoke_tokens(vals.first().cloned().unwrap_or(Value::Null)),
            "log" => {
                let parts: Vec<String> = vals.iter().map(|v| self.show(v)).collect();
                eprintln!("log: {}", parts.join(" "));
                Ok(Value::Null)
            }
            "compact" => {
                let x = vals.first().and_then(num).unwrap_or(0.0);
                Ok(text(&compact(x)))
            }
            "upload" => {
                if !self.sh.test {
                    return Err(self.bug("upload(...) makes a test file: it works only in tests"));
                }
                let name = crate::files::clean_name(&vals.first().map(|v| self.show(v)).unwrap_or_else(|| "file.txt".into()));
                let size = kw.iter().find(|(k, _)| k == "size").and_then(|(_, v)| v.as_f64()).map(|n| n as i64);
                let bytes = crate::files::sample(&name, size);
                let (_, mime) = crate::files::kind_of(&name, &bytes);
                Ok(Value::File(Rc::new(FileVal { path: String::new(), name, mime, size: bytes.len() as i64, public: false, data: Some(Rc::new(bytes)) })))
            }
            "time_ago" => match vals.first() {
                Some(Value::Time(t)) => Ok(text(&time_ago(tu::now_ms() - t))),
                _ => Ok(Value::Null),
            },
            "list" => Ok(list(vals)),
            _ => {
                if self.prog.jobs.contains_key(n) {
                    return Err(self.bug(format!("'{}' is a job: run it with 'queue {}(...)'", n, n)));
                }
                let _ = kw;
                Err(self.bug(format!("unknown function '{}'", n)))
            }
        }
    }

    // ------------------------------------------------------------ members

    pub fn arg_count(call: &Option<ArgList>) -> usize {
        call.map_or(0, |c| c.0.len() + c.1.len())
    }

    /// `v.name` or `v.name(args)`.
    pub fn member(&mut self, v: Value, name: &str, call: Option<ArgList>, env: &Env) -> XR<Value> {
        match &v {
            Value::Null => Ok(Value::Null),
            Value::Row(_) => self.row_member(v, name, call, env),
            Value::Query(q) => {
                let q = (**q).clone();
                self.query_method(q, name, call, env)
            }
            Value::Model(m) => self.model_method(*m, name, call, env),
            Value::List(_) | Value::Tuple(_) => self.list_method(v, name, call, env),
            Value::Page(p) => match name {
                "items" | "data" => Ok(list(p.items.clone())),
                "total" => Ok(Value::Int(p.total)),
                "next_cursor" => Ok(p.next_cursor.as_ref().map(|c| text(c)).unwrap_or(Value::Null)),
                "meta" => Ok(map_of(vec![(
                    "pagination",
                    map_of(vec![
                        ("current_page", Value::Int(p.current_page)),
                        ("last_page", Value::Int(p.last_page)),
                        ("per_page", Value::Int(p.per_page)),
                        ("total", Value::Int(p.total)),
                    ]),
                )])),
                _ => {
                    let l = list(p.items.clone());
                    self.list_method(l, name, call, env)
                }
            },
            Value::Map(m) => {
                let group = m.borrow().get("__group").cloned();
                if let Some(Value::Query(q)) = group {
                    let cols: Vec<String> = match m.borrow().get("__cols") {
                        Some(Value::List(l)) => l.borrow().iter().map(|c| self.show(c)).collect(),
                        _ => vec![],
                    };
                    return match name {
                        "count" => self.group_agg(&q, &cols, "count", None, env),
                        "sum" | "max" | "min" | "avg" => {
                            let f = call.and_then(|c| c.0.first()).map(|a| &a.e);
                            self.group_agg(&q, &cols, name, f, env)
                        }
                        _ => Err(self.bug(format!("after .group(...) on a query use .count or .sum(f), not .{}", name))),
                    };
                }
                if call.is_none() {
                    if let Some(x) = m.borrow().get(name) {
                        return Ok(x.clone());
                    }
                }
                match name {
                    "keys" => Ok(list(m.borrow().keys().map(|k| text(k)).collect())),
                    "values" => Ok(list(m.borrow().values().cloned().collect())),
                    "empty" => Ok(Value::Bool(m.borrow().is_empty())),
                    "count" | "len" => Ok(Value::Int(m.borrow().len() as i64)),
                    "has" => {
                        let a = self.eval_args(call.map_or(&[], |c| c.0), env, &[])?;
                        let k = a.first().map(|x| self.show(x)).unwrap_or_default();
                        Ok(Value::Bool(m.borrow().contains_key(&k)))
                    }
                    "out" => Ok(v.clone()),
                    _ => {
                        if call.is_some() {
                            if let Some(Value::Fn(c)) = m.borrow().get(name).cloned() {
                                let a = self.eval_args(call.unwrap().0, env, &[])?;
                                return self.call_closure(&c, a);
                            }
                        }
                        Ok(Value::Null)
                    }
                }
            }
            Value::Text(s) => self.text_method(s.clone(), name, call, env),
            Value::Int(_) | Value::Num(_) => {
                let x = v.as_f64().unwrap();
                Ok(match name {
                    "ms" => Value::Dur(x as i64),
                    "second" | "seconds" => Value::Dur((x * 1000.0) as i64),
                    "minute" | "minutes" => Value::Dur((x * 60_000.0) as i64),
                    "hour" | "hours" => Value::Dur((x * 3_600_000.0) as i64),
                    "day" | "days" => Value::Dur((x * 86_400_000.0) as i64),
                    "week" | "weeks" => Value::Dur((x * 7.0 * 86_400_000.0) as i64),
                    "abs" => {
                        if let Value::Int(n) = v {
                            Value::Int(n.abs())
                        } else {
                            Value::Num(x.abs())
                        }
                    }
                    "round" => Value::Int(x.round() as i64),
                    "floor" => Value::Int(x.floor() as i64),
                    "ceil" => Value::Int(x.ceil() as i64),
                    "text" => text(&self.show(&v)),
                    _ => return Err(self.bug(format!("a number has no member '{}'", name))),
                })
            }
            Value::Dur(d) => {
                let d = *d as f64;
                let n = |x: f64| if x.fract() == 0.0 { Value::Int(x as i64) } else { Value::Num(x) };
                Ok(match name {
                    "ms" => n(d),
                    "seconds" => n(d / 1000.0),
                    "minutes" => n(d / 60_000.0),
                    "hours" => n(d / 3_600_000.0),
                    "days" => n(d / 86_400_000.0),
                    _ => return Err(self.bug(format!("a duration has no member '{}'", name))),
                })
            }
            Value::Time(t) => {
                let local = self.local(*t);
                let (y, mo, d, h, mi, s, _) = tu::split_ms(local);
                Ok(match name {
                    "date" => Value::Date(local.div_euclid(86_400_000)),
                    "year" => Value::Int(y),
                    "month" => Value::Int(mo),
                    "day" => Value::Int(d),
                    "hour" => Value::Int(h),
                    "minute" => Value::Int(mi),
                    "second" => Value::Int(s),
                    "weekday" => Value::Int(tu::weekday(local.div_euclid(86_400_000))),
                    "timestamp" => Value::Int(t / 1000),
                    "format" => {
                        let a = self.eval_args(call.map_or(&[], |c| c.0), env, &[])?;
                        let p = a.first().map(|x| self.show(x)).unwrap_or_else(|| "Y-m-d H:i".into());
                        text(&tu::format(local, &p))
                    }
                    _ => return Err(self.bug(format!("a time has no member '{}'", name))),
                })
            }
            Value::Date(d) => {
                let (y, mo, dd) = tu::civil_from_days(*d);
                Ok(match name {
                    "start" => Value::Time(self.prog.zone.date_start(*d)),
                    "end" => Value::Time(self.prog.zone.date_start(*d + 1) - 1),
                    "year" => Value::Int(y),
                    "month" => Value::Int(mo),
                    "day" => Value::Int(dd),
                    "weekday" => Value::Int(tu::weekday(*d)),
                    "date" => v.clone(),
                    "format" => {
                        let a = self.eval_args(call.map_or(&[], |c| c.0), env, &[])?;
                        let p = a.first().map(|x| self.show(x)).unwrap_or_else(|| "Y-m-d".into());
                        text(&tu::format(*d * 86_400_000, &p))
                    }
                    _ => return Err(self.bug(format!("a date has no member '{}'", name))),
                })
            }
            Value::Enum(e, i) => {
                let ed = &self.prog.enums[*e as usize];
                let val = &ed.values[*i as usize];
                if name == "label" {
                    return Ok(text(val.label.as_deref().unwrap_or(&val.name)));
                }
                if name == "value" || name == "name" || name == "text" {
                    return Ok(text(&val.name));
                }
                if let Some(ci) = ed.cols.iter().position(|c| c.0 == name) {
                    let (raw, quoted) = val.cols.get(ci).cloned().unwrap_or((String::new(), false));
                    let ty = ed.cols[ci].1.as_str();
                    return Ok(match ty {
                        "int" => raw.parse::<i64>().map(Value::Int).unwrap_or(Value::Null),
                        "num" => raw.parse::<f64>().map(Value::Num).unwrap_or(Value::Null),
                        "bool" => Value::Bool(raw == "true"),
                        _ => {
                            let _ = quoted;
                            text(&raw)
                        }
                    });
                }
                if let Some(f) = ed.fns.get(name) {
                    let hints = self.param_hints(f);
                    let a = self.eval_args(call.map_or(&[], |c| c.0), env, &hints)?;
                    let kw = self.eval_kwargs(call.map_or(&[], |c| c.1), env, Some(f))?;
                    return self.call_fn(f, Some(v.clone()), a, kw, None);
                }
                Err(self.bug(format!("{} has no member '{}'", ed.name, name)))
            }
            Value::EnumType(e) => {
                let ed = &self.prog.enums[*e as usize];
                match name {
                    "all" | "values" => Ok(list((0..ed.values.len()).map(|i| Value::Enum(*e, i as u32)).collect())),
                    "parse" => {
                        let a = self.eval_args(call.map_or(&[], |c| c.0), env, &[])?;
                        let s = a.first().map(|x| self.show(x)).unwrap_or_default();
                        Ok(self.enum_value(*e, s.trim()).unwrap_or(Value::Null))
                    }
                    _ => match self.enum_value(*e, name) {
                        Some(v) => Ok(v),
                        None => Err(self.bug(format!("{} has no value '{}'", ed.name, name))),
                    },
                }
            }
            Value::Phone(p) => Ok(match name {
                "local" => text(&crate::phone::local(p, &self.prog.app.region)),
                "e164" | "text" | "value" => text(p),
                "digits" => text(&p.trim_start_matches('+')),
                _ => return Err(self.bug(format!("a phone has no member '{}'", name))),
            }),
            Value::Password(h) => match name {
                "matches" => {
                    let a = self.eval_args(call.map_or(&[], |c| c.0), env, &[])?;
                    let plain = match a.first() {
                        Some(Value::Text(t)) => t.to_string(),
                        _ => return Ok(Value::Bool(false)),
                    };
                    Ok(Value::Bool(bcrypt::verify(&plain, h).unwrap_or(false)))
                }
                _ => Err(self.bug(format!("a password has no member '{}'", name))),
            },
            Value::Error(e) => Ok(match name {
                "code" => text(&e.code),
                "status" => Value::Int(e.status as i64),
                "data" => e.data.clone(),
                "message" => text(&self.error_message(e)),
                "retryable" => Value::Bool(e.retryable),
                "args" => e.args.clone(),
                _ => return Err(self.bug(format!("an error has no member '{}'", name))),
            }),
            Value::Reply(r) => Ok(match name {
                "data" => r.data.clone(),
                "status" => r.status.map(|s| Value::Int(s as i64)).unwrap_or(Value::Null),
                "meta" => r.meta.clone(),
                "message" => r.msg.as_ref().map(|m| text(m)).unwrap_or(Value::Null),
                _ => {
                    let d = r.data.clone();
                    return self.member(d, name, call, env);
                }
            }),
            Value::File(f) => Ok(match name {
                "url" => text(&self.file_url(&f)),
                "name" => text(&f.name),
                "mime" => text(&f.mime),
                "size" => Value::Int(f.size),
                "path" => text(&f.path),
                _ => return Err(self.bug(format!("a file has no member '{}'", name))),
            }),
            Value::Range(lo, hi) => Ok(match name {
                "min" | "start" => (**lo).clone(),
                "max" | "end" => (**hi).clone(),
                _ => return Err(self.bug(format!("a range has no member '{}'", name))),
            }),
            Value::Builtin(b) => match *b {
                "app" => Ok(match name {
                    "name" => text(&self.prog.app.name),
                    "timezone" => text(&self.prog.app.timezone),
                    "locale" => text(&self.prog.app.locale),
                    "region" => text(&self.prog.app.region),
                    _ => return Err(self.bug(format!("app has no member '{}'", name))),
                }),
                "config" => self.config_value(name),
                _ => Err(self.bug(format!("{} has no member '{}'", b, name))),
            },
            Value::Bool(b) => match name {
                "text" => Ok(text(&b.to_string())),
                _ => Err(self.bug(format!("a bool has no member '{}'", name))),
            },
            Value::Regex(..) | Value::Fn(_) => Err(self.bug(format!("a {} has no member '{}'", v.type_name(), name))),
        }
    }

    pub fn config_value(&mut self, name: &str) -> XR<Value> {
        if let Some(v) = self.config_cache.get(name) {
            return Ok(v.clone());
        }
        let e = match self.prog.config.iter().find(|c| c.0 == name) {
            Some(c) => &c.1,
            None => return Err(self.bug(format!("config has no key '{}'", name))),
        };
        let env = new_env(None, None, true);
        let mut v = self.eval(e, &env)?;
        if let Ok(s) = std::env::var(name.to_uppercase()) {
            v = match &v {
                Value::Int(_) => s.trim().parse().map(Value::Int).unwrap_or(v),
                Value::Num(_) => s.trim().parse().map(Value::Num).unwrap_or(v),
                Value::Bool(_) => Value::Bool(matches!(s.trim(), "true" | "1" | "yes")),
                Value::Dur(_) => Value::Dur(crate::parser::parse_dur(s.trim())),
                Value::Map(_) | Value::List(_) => serde_json::from_str(&s).map(|j| crate::out::from_json(&j)).unwrap_or(v),
                _ => text(&s),
            };
        }
        self.config_cache.insert(name.to_string(), v.clone());
        Ok(v)
    }

    fn text_method(&mut self, s: Rc<str>, name: &str, call: Option<ArgList>, env: &Env) -> XR<Value> {
        let a = match call {
            Some(c) => self.eval_args(c.0, env, &[])?,
            None => vec![],
        };
        let arg_text = |i: usize, me: &Self| a.get(i).map(|x| me.show(x)).unwrap_or_default();
        Ok(match name {
            "trim" => text(s.trim()),
            "lower" => text(&s.to_lowercase()),
            "upper" => text(&s.to_uppercase()),
            "len" | "length" | "count" => Value::Int(s.chars().count() as i64),
            "empty" => Value::Bool(s.trim().is_empty()),
            "contains" => Value::Bool(s.contains(&arg_text(0, self))),
            "starts" => Value::Bool(s.starts_with(&arg_text(0, self))),
            "ends" => Value::Bool(s.ends_with(&arg_text(0, self))),
            "cut" => {
                let n = a.first().and_then(|x| x.as_i64()).unwrap_or(80).max(0) as usize;
                if s.chars().count() <= n {
                    Value::Text(s.clone())
                } else {
                    let cut: String = s.chars().take(n.saturating_sub(1)).collect();
                    text(&format!("{}…", cut.trim_end()))
                }
            }
            "split" => {
                let sep = arg_text(0, self);
                if let Some(Value::Regex(re, _)) = a.first() {
                    list(re.split(&s).map(text).collect())
                } else if sep.is_empty() {
                    list(s.split_whitespace().map(text).collect())
                } else {
                    list(s.split(sep.as_str()).map(text).collect())
                }
            }
            "lines" => list(s.lines().map(text).collect()),
            "words" => list(s.split_whitespace().map(text).collect()),
            "digits" => {
                let d: String = s
                    .chars()
                    .filter_map(|c| match c {
                        '0'..='9' => Some(c),
                        '\u{0660}'..='\u{0669}' => char::from_digit(c as u32 - 0x0660, 10),
                        '\u{06F0}'..='\u{06F9}' => char::from_digit(c as u32 - 0x06F0, 10),
                        _ => None,
                    })
                    .collect();
                text(&d)
            }
            "as_int" => s.trim().parse::<i64>().map(Value::Int).unwrap_or(Value::Null),
            "as_num" => s.trim().parse::<f64>().map(Value::Num).unwrap_or(Value::Null),
            "as_phone" => crate::phone::normalize(&s, &self.prog.app.region, false).map(|p| Value::Phone(Rc::from(p.as_str()))).unwrap_or(Value::Null),
            "as_date" => tu::parse_date(&s).map(Value::Date).unwrap_or(Value::Null),
            "as_time" => self.parse_local(&s).map(Value::Time).unwrap_or(Value::Null),
            "as_json" => serde_json::from_str::<serde_json::Value>(&s).map(|j| crate::out::from_json(&j)).unwrap_or(Value::Null),
            "matches" => match a.first() {
                Some(Value::Regex(re, _)) => Value::Bool(re.is_match(&s)),
                Some(other) => Value::Bool(s.contains(&self.show(other))),
                None => Value::Bool(false),
            },
            "match" => match a.first() {
                Some(Value::Regex(re, _)) => match re.captures(&s) {
                    None => Value::Null,
                    Some(c) => {
                        if c.len() <= 1 {
                            list(vec![text(c.get(0).map_or("", |m| m.as_str()))])
                        } else {
                            list((1..c.len()).map(|i| c.get(i).map(|m| text(m.as_str())).unwrap_or(Value::Null)).collect())
                        }
                    }
                },
                _ => return Err(self.bug("match takes a /regex/")),
            },
            "replace" => {
                let to = arg_text(1, self);
                match a.first() {
                    Some(Value::Regex(re, _)) => text(&re.replace_all(&s, to.as_str())),
                    Some(other) => text(&s.replace(&self.show(other), &to)),
                    None => Value::Text(s.clone()),
                }
            }
            "text" => Value::Text(s.clone()),
            "reverse" => text(&s.chars().rev().collect::<String>()),
            "repeat" => text(&s.repeat(a.first().and_then(|x| x.as_i64()).unwrap_or(1).max(0) as usize)),
            "pad" => {
                let n = a.first().and_then(|x| x.as_i64()).unwrap_or(0) as usize;
                let c = a.get(1).map(|x| self.show(x)).unwrap_or_else(|| " ".into());
                let mut out = s.to_string();
                while out.chars().count() < n {
                    out.insert_str(0, &c);
                }
                text(&out)
            }
            _ => return Err(self.bug(format!("text has no member '{}'", name))),
        })
    }

    pub fn iter_values(&mut self, v: &Value) -> XR<Vec<Value>> {
        Ok(match v {
            Value::List(l) => l.borrow().clone(),
            Value::Tuple(t) => t.as_ref().clone(),
            Value::Page(p) => p.items.clone(),
            Value::Query(q) => self.query_rows(q)?,
            Value::Map(m) => m.borrow().iter().map(|(k, v)| Value::Tuple(Rc::new(vec![text(k), v.clone()]))).collect(),
            Value::Range(lo, hi) => match (lo.as_i64(), hi.as_i64()) {
                (Some(a), Some(b)) => (a..=b).map(Value::Int).collect(),
                _ => return Err(self.bug("only a range of whole numbers can be listed")),
            },
            Value::Null => vec![],
            Value::Text(s) => s.chars().map(|c| text(&c.to_string())).collect(),
            other => return Err(self.bug(format!("a {} can't be listed", other.type_name()))),
        })
    }

    fn list_method(&mut self, v: Value, name: &str, call: Option<ArgList>, env: &Env) -> XR<Value> {
        let items = self.iter_values(&v)?;
        let args: &'static [Arg] = call.map_or(&[], |c| c.0);
        let f = args.first().map(|a| &a.e);
        Ok(match name {
            "count" | "len" | "length" => match f {
                None => Value::Int(items.len() as i64),
                Some(f) => {
                    let mut n = 0;
                    for (i, x) in items.iter().enumerate() {
                        if self.apply(f, env, x, i)?.truthy() {
                            n += 1;
                        }
                    }
                    Value::Int(n)
                }
            },
            "empty" => Value::Bool(items.is_empty()),
            "first" => match f {
                None => items.first().cloned().unwrap_or(Value::Null),
                Some(f) => {
                    for (i, x) in items.iter().enumerate() {
                        if self.apply(f, env, x, i)?.truthy() {
                            return Ok(x.clone());
                        }
                    }
                    Value::Null
                }
            },
            "last" => items.last().cloned().unwrap_or(Value::Null),
            "map" => {
                let f = f.ok_or_else(|| self.bug("map takes a function"))?;
                let mut out = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    out.push(self.apply(f, env, x, i)?);
                }
                list(out)
            }
            "filter" | "where" => {
                let f = f.ok_or_else(|| self.bug("filter takes a condition"))?;
                let mut out = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    if self.apply(f, env, x, i)?.truthy() {
                        out.push(x.clone());
                    }
                }
                list(out)
            }
            "find" => {
                let f = f.ok_or_else(|| self.bug("find takes a condition"))?;
                for (i, x) in items.iter().enumerate() {
                    if self.apply(f, env, x, i)?.truthy() {
                        return Ok(x.clone());
                    }
                }
                Value::Null
            }
            "any" | "all" | "none" => {
                let mut hits = 0;
                for (i, x) in items.iter().enumerate() {
                    let ok = match f {
                        Some(f) => self.apply(f, env, x, i)?.truthy(),
                        None => x.truthy(),
                    };
                    if ok {
                        hits += 1;
                    }
                }
                Value::Bool(match name {
                    "any" => hits > 0,
                    "all" => hits == items.len(),
                    _ => hits == 0,
                })
            }
            "sum" => {
                let mut total = Value::Int(0);
                for (i, x) in items.iter().enumerate() {
                    let y = match f {
                        Some(f) => self.apply(f, env, x, i)?,
                        None => x.clone(),
                    };
                    if !y.is_null() {
                        total = self.binop(BinOp::Add, total, y)?;
                    }
                }
                total
            }
            "min" | "max" | "avg" => {
                let mut vals = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    let y = match f {
                        Some(f) => self.apply(f, env, x, i)?,
                        None => x.clone(),
                    };
                    if !y.is_null() {
                        vals.push(y);
                    }
                }
                if name == "avg" {
                    if vals.is_empty() {
                        return Ok(Value::Null);
                    }
                    let s: f64 = vals.iter().filter_map(|x| x.as_f64()).sum();
                    return Ok(Value::Num(s / vals.len() as f64));
                }
                let mut best: Option<Value> = None;
                for y in vals {
                    best = Some(match best {
                        None => y,
                        Some(b) => {
                            let o = self.compare(&y, &b).unwrap_or(Ordering::Equal);
                            if (name == "max" && o == Ordering::Greater) || (name == "min" && o == Ordering::Less) {
                                y
                            } else {
                                b
                            }
                        }
                    });
                }
                best.unwrap_or(Value::Null)
            }
            "sort" => {
                let mut keyed = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    let k = match f {
                        Some(f) => self.apply(f, env, x, i)?,
                        None => x.clone(),
                    };
                    keyed.push((k, x.clone()));
                }
                let desc = args.first().map_or(false, |a| a.desc);
                keyed.sort_by(|a, b| {
                    let o = self.sort_cmp(&a.0, &b.0);
                    if desc && !a.0.is_null() && !b.0.is_null() {
                        o.reverse()
                    } else {
                        o
                    }
                });
                list(keyed.into_iter().map(|k| k.1).collect())
            }
            "reverse" => list(items.into_iter().rev().collect()),
            "unique" => {
                let mut out: Vec<Value> = Vec::new();
                let mut keys: Vec<Value> = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    let k = match f {
                        Some(f) => self.apply(f, env, x, i)?,
                        None => x.clone(),
                    };
                    if !keys.iter().any(|y| self.equals(y, &k)) {
                        keys.push(k);
                        out.push(x.clone());
                    }
                }
                list(out)
            }
            "take" | "skip" => {
                let a = self.eval_args(args, env, &[])?;
                let n = a.first().and_then(|x| x.as_i64()).unwrap_or(0).max(0) as usize;
                if name == "take" {
                    list(items.into_iter().take(n).collect())
                } else {
                    list(items.into_iter().skip(n).collect())
                }
            }
            "shuffle" => {
                let mut items = items;
                shuffle(&mut items);
                list(items)
            }
            "group" => {
                let f = f.ok_or_else(|| self.bug("group takes a key"))?;
                let mut groups: Vec<(Value, Vec<Value>)> = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    let k = self.apply(f, env, x, i)?;
                    match groups.iter_mut().find(|g| self.equals(&g.0, &k)) {
                        Some(g) => g.1.push(x.clone()),
                        None => groups.push((k, vec![x.clone()])),
                    }
                }
                list(groups.into_iter().map(|(k, xs)| Value::Tuple(Rc::new(vec![k, list(xs)]))).collect())
            }
            "to_map" => {
                let kf = f.ok_or_else(|| self.bug("to_map takes a key and a value"))?;
                let vf = args.get(1).map(|a| &a.e);
                let mut m = IndexMap::new();
                for (i, x) in items.iter().enumerate() {
                    let k = self.apply(kf, env, x, i)?;
                    let val = match vf {
                        Some(vf) => self.apply(vf, env, x, i)?,
                        None => x.clone(),
                    };
                    m.insert(self.show(&k), val);
                }
                map(m)
            }
            "join" => {
                let a = self.eval_args(args, env, &[])?;
                let sep = a.first().map(|x| self.show(x)).unwrap_or_else(|| ", ".into());
                text(&items.iter().map(|x| self.show(x)).collect::<Vec<_>>().join(&sep))
            }
            "add" | "push" => {
                let a = self.eval_args(args, env, &[])?;
                if let Value::List(l) = &v {
                    l.borrow_mut().extend(a);
                    return Ok(v.clone());
                }
                let mut items = items;
                items.extend(a);
                list(items)
            }
            "contains" | "has" => {
                let a = self.eval_args(args, env, &[])?;
                let x = a.first().cloned().unwrap_or(Value::Null);
                Value::Bool(items.iter().any(|y| self.equals(y, &x)))
            }
            "flat" => {
                let mut out = Vec::new();
                for x in items {
                    match &x {
                        Value::List(_) | Value::Tuple(_) => out.extend(self.iter_values(&x)?),
                        _ => out.push(x),
                    }
                }
                list(out)
            }
            "index" => {
                let a = self.eval_args(args, env, &[])?;
                let x = a.first().cloned().unwrap_or(Value::Null);
                items.iter().position(|y| self.equals(y, &x)).map(|i| Value::Int(i as i64)).unwrap_or(Value::Null)
            }
            "out" => {
                let shape = match call.and_then(|c| c.0.first()).map(|a| &a.e) {
                    Some(Expr::Name(s, _)) => s.clone(),
                    _ => String::new(),
                };
                self.preload_shape(&items, &shape)?;
                let mut out = Vec::new();
                for x in items {
                    out.push(match &x {
                        Value::Row(_) => self.member(x.clone(), "out", call, env)?,
                        _ => x,
                    });
                }
                list(out)
            }
            "items" | "data" => list(items),
            _ => return Err(self.bug(format!("a list has no member '{}'", name))),
        })
    }
}

pub fn compact(x: f64) -> String {
    let a = x.abs();
    let (v, s) = if a >= 1e9 {
        (x / 1e9, "B")
    } else if a >= 1e6 {
        (x / 1e6, "M")
    } else if a >= 1e3 {
        (x / 1e3, "K")
    } else {
        return fmt_num(x);
    };
    let r = (v * 10.0).floor() / 10.0;
    format!("{}{}", fmt_num(r), s)
}

pub fn time_ago(ms: i64) -> String {
    let s = ms / 1000;
    if s < 60 {
        "now".into()
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86400 {
        format!("{}h", s / 3600)
    } else if s < 86400 * 7 {
        format!("{}d", s / 86400)
    } else if s < 86400 * 365 {
        format!("{}w", s / (86400 * 7))
    } else {
        format!("{}y", s / (86400 * 365))
    }
}

pub fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).ok();
    u64::from_le_bytes(b)
}

pub fn shuffle(items: &mut [Value]) {
    for i in (1..items.len()).rev() {
        let j = (random_u64() % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
}
