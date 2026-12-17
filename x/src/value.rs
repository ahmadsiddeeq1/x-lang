// Runtime values.

use crate::ast::{Arg, Expr};
use indexmap::IndexMap;
use rusqlite::types::Value as SqlVal;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Text(Rc<str>),
    Dur(i64),
    Time(i64),
    Date(i64),
    List(Rc<RefCell<Vec<Value>>>),
    Tuple(Rc<Vec<Value>>),
    Map(Rc<RefCell<IndexMap<String, Value>>>),
    Enum(u32, u32),
    Row(Rc<RefCell<RowData>>),
    Query(Rc<Query>),
    Fn(Rc<Closure>),
    Error(Rc<ErrVal>),
    Reply(Rc<Reply>),
    Page(Rc<Page>),
    Phone(Rc<str>),
    Password(Rc<str>),
    Regex(Rc<regex::Regex>, bool),
    Model(u32),
    EnumType(u32),
    Range(Box<Value>, Box<Value>),
    File(Rc<FileVal>),
    Builtin(&'static str),
}

pub struct RowData {
    pub model: u32,
    pub vals: IndexMap<String, Value>,
    pub orig: IndexMap<String, Value>,
    pub exists: bool,
    pub rels: HashMap<String, Value>,
    pub changed: Vec<String>,
    pub created: bool,
}

#[derive(Clone, Debug)]
pub struct Sql {
    pub sql: String,
    pub params: Vec<SqlVal>,
}

impl Sql {
    pub fn new(sql: impl Into<String>, params: Vec<SqlVal>) -> Sql {
        Sql { sql: sql.into(), params }
    }
}

#[derive(Clone, Debug)]
pub struct LinkCtx {
    pub table: String,
    pub my_col: String,
    pub other_col: String,
    pub owner: SqlVal,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub model: u32,
    pub conds: Vec<Sql>,
    pub order: Vec<Sql>,
    pub default_order: Vec<Sql>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub random: bool,
    pub link: Option<LinkCtx>,
    pub parent: Option<(String, String, SqlVal)>,
    pub trashed: bool,
}

impl Query {
    pub fn all(model: u32) -> Query {
        Query {
            model,
            conds: vec![],
            order: vec![],
            default_order: vec![],
            limit: None,
            offset: None,
            random: false,
            link: None,
            parent: None,
            trashed: false,
        }
    }
}

pub struct Closure {
    pub params: &'static [String],
    pub body: &'static Expr,
    pub env: Env,
}

#[derive(Clone)]
pub struct ErrVal {
    pub code: String,
    pub status: u16,
    pub data: Value,
    pub msg: Option<String>,
    pub msg_text: Option<String>,
    pub args: Value,
    pub errors: Vec<(String, String)>,
    pub kind: String,
    pub retryable: bool,
    pub detail: String,
}

impl ErrVal {
    pub fn new(code: &str, status: u16) -> ErrVal {
        ErrVal {
            code: code.to_string(),
            status,
            data: Value::Null,
            msg: None,
            msg_text: None,
            args: Value::Null,
            errors: vec![],
            kind: "Error".into(),
            retryable: true,
            detail: String::new(),
        }
    }
}

pub struct Reply {
    pub data: Value,
    pub status: Option<u16>,
    pub msg: Option<String>,
    pub meta: Value,
}

pub struct Page {
    pub items: Vec<Value>,
    pub current_page: i64,
    pub last_page: i64,
    pub per_page: i64,
    pub total: i64,
    pub next_cursor: Option<String>,
    pub cursor: bool,
}

pub struct FileVal {
    pub path: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub public: bool,
    /// The bytes of a file not stored yet (a test's `upload(...)`); stored when a row takes it.
    pub data: Option<Rc<Vec<u8>>>,
}

pub struct Scope {
    pub vars: RefCell<HashMap<String, Value>>,
    pub this: Option<Value>,
    pub parent: Option<Env>,
    pub frame: bool,
}

pub type Env = Rc<Scope>;

pub fn new_env(parent: Option<&Env>, this: Option<Value>, frame: bool) -> Env {
    Rc::new(Scope { vars: RefCell::new(HashMap::new()), this, parent: parent.cloned(), frame })
}

pub fn set_var(env: &Env, name: &str, v: Value) {
    env.vars.borrow_mut().insert(name.to_string(), v);
}

pub fn text(s: &str) -> Value {
    Value::Text(Rc::from(s))
}

pub fn list(v: Vec<Value>) -> Value {
    Value::List(Rc::new(RefCell::new(v)))
}

pub fn map(m: IndexMap<String, Value>) -> Value {
    Value::Map(Rc::new(RefCell::new(m)))
}

pub fn map_of(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = IndexMap::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    map(m)
}

impl Value {
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Num(n) => *n != 0.0,
            Value::Text(s) => !s.is_empty(),
            Value::List(l) => !l.borrow().is_empty(),
            Value::Tuple(t) => !t.is_empty(),
            Value::Map(m) => !m.borrow().is_empty(),
            Value::Dur(d) => *d != 0,
            Value::Page(p) => !p.items.is_empty(),
            _ => true,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Num(_) => "num",
            Value::Text(_) => "text",
            Value::Dur(_) => "duration",
            Value::Time(_) => "time",
            Value::Date(_) => "date",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Map(_) => "map",
            Value::Enum(..) => "enum value",
            Value::Row(_) => "row",
            Value::Query(_) => "query",
            Value::Fn(_) => "function",
            Value::Error(_) => "error",
            Value::Reply(_) => "reply",
            Value::Page(_) => "page",
            Value::Phone(_) => "phone",
            Value::Password(_) => "password",
            Value::Regex(..) => "regex",
            Value::Model(_) => "model",
            Value::EnumType(_) => "enum",
            Value::Range(..) => "range",
            Value::File(_) => "file",
            Value::Builtin(_) => "builtin",
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Num(n) => Some(*n),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::Dur(d) => Some(*d as f64),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Num(n) => Some(*n as i64),
            Value::Bool(b) => Some(*b as i64),
            Value::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn row_id(&self) -> Option<SqlVal> {
        if let Value::Row(r) = self {
            return r.borrow().vals.get("id").map(sql_of_simple);
        }
        None
    }
}

/// SQL value of a plain value (no program needed).
pub fn sql_of_simple(v: &Value) -> SqlVal {
    match v {
        Value::Null => SqlVal::Null,
        Value::Bool(b) => SqlVal::Integer(*b as i64),
        Value::Int(n) => SqlVal::Integer(*n),
        Value::Num(n) => SqlVal::Real(*n),
        Value::Text(s) => SqlVal::Text(s.to_string()),
        Value::Phone(s) | Value::Password(s) => SqlVal::Text(s.to_string()),
        Value::Dur(d) => SqlVal::Integer(*d),
        Value::Time(t) => SqlVal::Text(crate::timeutil::store_time(*t)),
        Value::Date(d) => SqlVal::Text(crate::timeutil::date_text(*d)),
        Value::Row(r) => r.borrow().vals.get("id").map(sql_of_simple).unwrap_or(SqlVal::Null),
        _ => SqlVal::Null,
    }
}

pub type ArgList = (&'static [Arg], &'static [(String, Expr)]);
