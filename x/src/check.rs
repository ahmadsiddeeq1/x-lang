// x check: names and types. A port of the prototype's checks (proto/xcheck.py) onto the Rust program model.
// It reports a misspelled field, value, name, param, endpoint, element or modifier at its line with a hint,
// and stays quiet where a type is open (extern models, JSON, unknown values) rather than guess.

use crate::ast::*;
use crate::lexer::{Diag, Node, TK};
use crate::parser::*;
use crate::program::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug)]
enum Owner {
    Top,
    Model(&'static str),
    Enum(&'static str),
    Ui,
}

#[derive(Clone, Copy, Debug)]
struct FnRef {
    f: &'static FnDef,
    owner: Owner,
}

impl PartialEq for FnRef {
    fn eq(&self, o: &FnRef) -> bool {
        std::ptr::eq(self.f, o.f)
    }
}

/// A checker type. `Unk` is open: nothing is reported about it.
#[derive(Clone, Debug, PartialEq)]
enum T {
    Unk,
    S(&'static str),
    Map,
    Err,
    Range,
    FnT,
    Method,
    Model(String),
    /// A model row as the apps see it: its out keys and client fields.
    Client(String),
    Query(String),
    XModel(String),
    XQuery(String),
    XModelType(String),
    ModelType(String),
    EnumType(String),
    TypeType(String),
    List(Box<T>),
    Enum(String),
    Inline(Vec<String>),
    Type(String),
    Rec(Vec<String>),
    Fn(FnRef),
    XFn(String),
    Builtin(String),
    Comp(String),
    Job(String),
    Config,
    AppV,
    Editor,
    /// `picker()`: a file the person picks in the app.
    Picker,
    Paged(Box<T>),
    Page(Box<T>),
    Group(Box<T>, Box<T>),
    Grouped(String, Vec<String>),
    Tuple(Vec<T>),
    /// What a test gets back from an API call.
    Reply(Box<T>),
    /// An error code: a bare name compared with it is that code.
    Code,
}

const T_TEXT: T = T::S("text");
const T_INT: T = T::S("int");
const T_NUM: T = T::S("num");
const T_BOOL: T = T::S("bool");
const T_TIME: T = T::S("time");
const T_DATE: T = T::S("date");
const T_DUR: T = T::S("dur");

impl T {
    fn unk(&self) -> bool {
        matches!(self, T::Unk)
    }
    fn list(t: T) -> T {
        T::List(Box::new(t))
    }
}

const GLOBALS: &[&str] =
    &["me", "now", "today", "app", "config", "signed_in", "record", "records", "creating", "editing", "created", "link"];
const BUILTINS: &[&str] = &[
    "max", "min", "round", "floor", "ceil", "abs", "clamp", "given", "login", "logout", "logout_others", "revoke_tokens", "Error",
    "t", "compact", "time_ago", "need_login", "editor", "changed", "log", "list", "upload", "picker",
];
const AUTO: &[&str] = &["id", "created_at", "updated_at"];
const ROW_METHODS: &[&str] = &["save", "update", "refresh", "delete", "inc", "dec", "out", "exists"];
const QUERY_METHODS: &[&str] = &[
    "where", "filter", "order", "find", "first", "last", "count", "exists", "any", "none", "all", "sum", "take", "shuffle",
    "order_as", "map", "cursor", "page", "group", "update", "delete", "inc", "dec", "add", "remove", "has", "empty", "create",
    "out", "to_map", "max", "min", "avg", "skip", "limit", "with_deleted", "toggle",
];
const LIST_METHODS: &[&str] = &[
    "map", "filter", "where", "find", "any", "all", "none", "count", "len", "length", "sum", "first", "last", "sort", "unique",
    "take", "skip", "shuffle", "group", "to_map", "join", "add", "push", "empty", "max", "min", "avg", "remove",
    "contains", "has", "reverse", "flat", "index", "out", "items", "data",
];
const ROW_ARG_METHODS: &[&str] =
    &["where", "filter", "order", "count", "any", "none", "all", "sum", "map", "group", "sort", "to_map", "remove", "unique", "max", "min", "avg"];
const FIELD_ARG_EXTRA: &[&str] = &["find", "update", "inc", "dec", "order_as", "create", "add", "first", "last"];
const EDITOR: &[&str] = &["text", "before_cursor", "replace_before_cursor", "clear", "focus", "unfocus"];
const PAGED: &[&str] = &["items", "refresh", "insert_first", "remove", "meta", "loading"];
const PICKER: &[&str] = &["pick", "picked", "name", "size", "type", "url", "clear"];
const PAGE: &[&str] = &["data", "meta", "next_cursor"];
const REPLY: &[&str] = &["status", "success", "code", "message", "data", "errors", "meta"];
pub(crate) const COLOR_WORDS: &[&str] = &[
    "gray", "grey", "primary", "success", "warning", "danger", "info", "indigo", "blue", "green", "red", "amber", "orange",
    "purple", "pink", "teal", "cyan", "black", "white",
];
pub(crate) const UI_COLORS: &[&str] = &["muted", "brand", "error", "surface", "surface_high"];
const SCALAR_NAMES: &[&str] =
    &["int", "num", "bool", "text", "date", "time", "json", "email", "phone", "url", "color", "password", "image", "file", "dur"];
const TARGETS: &[&str] = &["api", "web", "android", "ios", "windows", "macos", "linux", "admin", "desktop", "mobile"];
pub(crate) const ELEMENTS: &[(&str, &str)] = &[
    ("col", "none"),
    ("row", "none"),
    ("stack", "none"),
    ("divider", "none"),
    ("list", "list"),
    ("text", "expr"),
    ("icon", "word"),
    ("image", "expr"),
    ("avatar", "expr"),
    ("button", "expr"),
    ("icon_button", "word"),
    ("input", "input"),
    ("segmented", "seg"),
    ("chip", "expr"),
    ("tag", "expr"),
    ("space", "optnum"),
    ("spinner", "optnum"),
    ("for", "for"),
    ("empty", "empty"),
];
pub(crate) const MOD_FLAGS: &[&str] = &["expand", "center", "end", "scroll", "safe", "bold", "italic", "ellipsis"];
pub(crate) const MOD_ARGS: &[&str] = &["pad", "gap", "bg", "size", "color", "hint", "lines", "max", "readonly", "avatar"];
const ADMIN_OPTS: &[&str] = &["brand", "color", "font", "collapsible", "login"];
const RES_OPTS: &[&str] = &["icon", "title", "order", "reorder"];
const RES_PARTS: &[&str] = &["form", "table", "filters", "delete", "bulk", "relation", "on"];
const FORM_FLAGS: &[&str] = &["preload", "multiple", "full", "reveal", "live", "tel", "required", "disabled", "hidden"];
const FORM_ARGS: &[&str] = &["reset", "options", "placeholder", "help", "rows", "cols", "max", "dir", "default"];
const TABLE_FLAGS: &[&str] =
    &["search", "sort", "badge", "toggle", "icon", "circular", "wrap", "since", "optional", "hidden", "disabled", "money", "bold"];
const TABLE_ARGS: &[&str] = &["color", "date", "empty", "limit"];

fn builtin_t(n: &str) -> T {
    match n {
        "max" | "min" | "round" | "abs" | "clamp" => T_NUM,
        "floor" | "ceil" => T_INT,
        "given" | "need_login" | "changed" => T_BOOL,
        "login" => T::Map,
        "Error" => T::Err,
        "t" | "compact" | "time_ago" => T_TEXT,
        "editor" => T::Editor,
        "picker" => T::Picker,
        "list" => T::list(T::Unk),
        "upload" => T::S("file"),
        _ => T::Unk,
    }
}

fn near_in<I, S>(word: &str, choices: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut v: Vec<String> = choices.into_iter().map(|c| c.as_ref().to_string()).filter(|c| c != word).collect();
    v.sort();
    v.dedup();
    let r: Vec<&str> = v.iter().map(|s| s.as_str()).collect();
    near(word, &r)
}

fn lit_t(l: &Lit) -> T {
    match l {
        Lit::Int(_) | Lit::Num(_) | Lit::Pct(_) => T_NUM,
        Lit::Dur(_) => T_DUR,
        Lit::Size(_) => T_INT,
        Lit::Regex(_) => T::S("regex"),
        Lit::Color(_) => T::S("color"),
        Lit::Bool(_) => T_BOOL,
        Lit::Null => T::Unk,
    }
}

fn lit_guess(e: &Expr) -> T {
    match e {
        Expr::Lit(l, _) => lit_t(l),
        Expr::Str(..) => T_TEXT,
        Expr::List(..) => T::list(T::Unk),
        _ => T::Unk,
    }
}

/// The JSON key an `out` path item gets.
fn out_key(e: &Expr) -> Option<String> {
    match e {
        Expr::Name(n, _) => Some(n.clone()),
        Expr::Member(o, n, _, _) => Some(match out_key(o) {
            Some(b) => format!("{}_{}", b, n),
            None => n.clone(),
        }),
        Expr::Pick(o, _, _) => out_key(o),
        Expr::Call(f, _, _, _) => match f.as_ref() {
            Expr::Member(o, _, _, _) => out_key(o),
            _ => None,
        },
        _ => None,
    }
}

fn unwrap_list(t: &T) -> T {
    match t {
        T::List(x) | T::Page(x) | T::Paged(x) => (**x).clone(),
        T::Query(n) => T::Model(n.clone()),
        _ => T::Unk,
    }
}

fn row_of(t: &T) -> T {
    match t {
        T::Model(_) | T::Client(_) | T::Type(_) | T::Enum(_) | T::Rec(_) => t.clone(),
        T::Query(n) | T::ModelType(n) => T::Model(n.clone()),
        T::List(x) | T::Page(x) | T::Paged(x) => {
            if x.unk() {
                T::Unk
            } else {
                row_of(x)
            }
        }
        _ => T::Unk,
    }
}

fn to_client(t: &T) -> T {
    match t {
        T::Model(n) => T::Client(n.clone()),
        T::Query(n) => T::list(T::Client(n.clone())),
        T::Page(x) => T::Page(Box::new(to_client(x))),
        T::List(x) => T::list(to_client(x)),
        _ => T::Unk,
    }
}

/// A server-side type as the apps get it in JSON.
fn client_of(t: &T) -> T {
    match t {
        T::Model(n) => T::Client(n.clone()),
        T::Query(n) => T::list(T::Client(n.clone())),
        T::List(x) => T::list(client_of(x)),
        T::Page(x) => T::Page(Box::new(client_of(x))),
        T::S(_) | T::Enum(_) | T::Inline(_) | T::Type(_) | T::Rec(_) | T::Client(_) => t.clone(),
        _ => T::Unk,
    }
}

/// Two types a variable got: the same, or open.
fn join(a: &T, b: &T) -> T {
    if a == b {
        return a.clone();
    }
    match (a, b) {
        (T::Reply(x), T::Reply(y)) => T::Reply(Box::new(join(x, y))),
        (T::List(x), T::List(y)) => T::list(join(x, y)),
        _ => T::Unk,
    }
}

fn type_name(t: &T) -> String {
    match t {
        T::Inline(v) => v.join("|"),
        T::Enum(n) | T::Model(n) | T::Client(n) | T::Type(n) => n.clone(),
        _ => "the type".into(),
    }
}

fn is_code_member(e: &Expr) -> bool {
    matches!(e, Expr::Member(_, n, _, _) if n == "code")
}

// ---------------------------------------------------------------- walking the tree

pub(crate) fn walk_s(s: &Stmt, skip_set: bool, fe: &mut dyn FnMut(&Expr), fs: &mut dyn FnMut(&Stmt)) {
    fs(s);
    match s {
        Stmt::Expr(e) | Stmt::Queue(e, _) | Stmt::Report(e, _) | Stmt::Expect(e, _) => walk_e(e, skip_set, fe, fs),
        Stmt::Assign(ts, op, v, _) => {
            for t in ts {
                if !(skip_set && *op == AssignOp::Set && matches!(t, Expr::Name(..))) {
                    walk_e(t, skip_set, fe, fs);
                }
            }
            walk_e(v, skip_set, fe, fs);
        }
        Stmt::If(chain, els, _) => {
            for (c, b) in chain {
                walk_e(c, skip_set, fe, fs);
                for x in b {
                    walk_s(x, skip_set, fe, fs);
                }
            }
            if let Some(b) = els {
                for x in b {
                    walk_s(x, skip_set, fe, fs);
                }
            }
        }
        Stmt::For(_, it, b, _) => {
            walk_e(it, skip_set, fe, fs);
            for x in b {
                walk_s(x, skip_set, fe, fs);
            }
        }
        Stmt::Return(es, cl, _) => {
            for e in es {
                walk_e(e, skip_set, fe, fs);
            }
            walk_cl(cl, skip_set, fe, fs);
        }
        Stmt::Check(c, s2, _) => {
            walk_e(c, skip_set, fe, fs);
            walk_s(s2, skip_set, fe, fs);
        }
        Stmt::Fail(_, e, cl, _) => {
            if let Some(e) = e {
                walk_e(e, skip_set, fe, fs);
            }
            walk_cl(cl, skip_set, fe, fs);
        }
        Stmt::Try(b, cs, _) => {
            for x in b {
                walk_s(x, skip_set, fe, fs);
            }
            for c in cs {
                for x in &c.body {
                    walk_s(x, skip_set, fe, fs);
                }
            }
        }
        Stmt::Lock(k, t, w, b, _) => {
            walk_e(k, skip_set, fe, fs);
            for e in [t, w].into_iter().flatten() {
                walk_e(e, skip_set, fe, fs);
            }
            for x in b {
                walk_s(x, skip_set, fe, fs);
            }
        }
        Stmt::Transaction(b, _) => {
            for x in b {
                walk_s(x, skip_set, fe, fs);
            }
        }
        Stmt::Ui(u, _) => {
            for e in &u.exprs {
                walk_e(e, skip_set, fe, fs);
            }
            if let Some(a) = &u.act {
                walk_s(a, skip_set, fe, fs);
            }
            for x in &u.body {
                walk_s(x, skip_set, fe, fs);
            }
        }
        Stmt::Invalid(..) | Stmt::Continue(_) | Stmt::Break(_) => {}
    }
}

fn walk_cl(cl: &Clauses, skip_set: bool, fe: &mut dyn FnMut(&Expr), fs: &mut dyn FnMut(&Stmt)) {
    if let Some(Msg::Expr(e)) = &cl.msg {
        walk_e(e, skip_set, fe, fs);
    }
    for e in [&cl.meta, &cl.with, &cl.data].into_iter().flatten() {
        walk_e(e, skip_set, fe, fs);
    }
}

pub(crate) fn walk_e(e: &Expr, skip_set: bool, fe: &mut dyn FnMut(&Expr), fs: &mut dyn FnMut(&Stmt)) {
    fe(e);
    match e {
        Expr::Name(..) | Expr::Lit(..) => {}
        Expr::Str(segs, _) => {
            for s in segs {
                if let StrSeg::Expr(x) = s {
                    walk_e(x, skip_set, fe, fs);
                }
            }
        }
        Expr::Lambda(_, b, _) => walk_e(b, skip_set, fe, fs),
        Expr::Api(c) => {
            for s in &c.segs {
                if let ApiSeg::Expr(x) = s {
                    walk_e(x, skip_set, fe, fs);
                }
            }
            for a in &c.args {
                walk_e(&a.e, skip_set, fe, fs);
            }
            for (_, v) in &c.kwargs {
                walk_e(v, skip_set, fe, fs);
            }
            for o in &c.opts {
                walk_e(o, skip_set, fe, fs);
            }
        }
        Expr::Match(s, arms, _) => {
            if let Some(s) = s {
                walk_e(s, skip_set, fe, fs);
            }
            for a in arms {
                for p in &a.pats {
                    walk_e(p, skip_set, fe, fs);
                }
                for x in &a.body {
                    walk_s(x, skip_set, fe, fs);
                }
            }
        }
        Expr::Transaction(b, _) => {
            for x in b {
                walk_s(x, skip_set, fe, fs);
            }
        }
        Expr::Tuple(xs, _) | Expr::List(xs, _) => {
            for x in xs {
                walk_e(x, skip_set, fe, fs);
            }
        }
        Expr::Map(es, _) => {
            for (_, v) in es {
                walk_e(v, skip_set, fe, fs);
            }
        }
        Expr::Member(o, _, _, _) | Expr::Not(o, _) | Expr::Neg(o, _) | Expr::Spread(o, _) => walk_e(o, skip_set, fe, fs),
        Expr::Call(f, args, kwargs, _) => {
            walk_e(f, skip_set, fe, fs);
            for a in args {
                walk_e(&a.e, skip_set, fe, fs);
            }
            for (_, v) in kwargs {
                walk_e(v, skip_set, fe, fs);
            }
        }
        Expr::Index(a, b, _) | Expr::Bin(_, a, b, _) | Expr::Iff(a, b, _) | Expr::AssignE(a, b, _) => {
            walk_e(a, skip_set, fe, fs);
            walk_e(b, skip_set, fe, fs);
        }
        Expr::Pick(o, items, _) => {
            walk_e(o, skip_set, fe, fs);
            for it in items {
                match it {
                    OutItem::Key(_, x, _) | OutItem::Path(x) => walk_e(x, skip_set, fe, fs),
                    OutItem::Default => {}
                }
            }
        }
        Expr::Range(a, b, _) => {
            for x in [a, b].into_iter().flatten() {
                walk_e(x, skip_set, fe, fs);
            }
        }
        Expr::Tern(c, a, b, _) => {
            walk_e(c, skip_set, fe, fs);
            walk_e(a, skip_set, fe, fs);
            walk_e(b, skip_set, fe, fs);
        }
    }
}

fn uses_member(body: &[Stmt], names: &[&str]) -> bool {
    let mut found = false;
    for s in body {
        walk_s(
            s,
            false,
            &mut |e| {
                if let Expr::Member(_, n, _, _) = e {
                    if names.contains(&n.as_str()) {
                        found = true;
                    }
                }
            },
            &mut |_| {},
        );
    }
    found
}

// ---------------------------------------------------------------- the checker

struct Scope {
    parent: Option<usize>,
    /// The row whose fields are bare names here; `Some(Unk)` is an open row (names are not checked).
    row: Option<T>,
    self_t: Option<T>,
    it: Option<T>,
    vars: Vec<(String, T)>,
    ui: Option<usize>,
    /// The admin resource's model (`record`, `records`).
    model: Option<&'static str>,
    /// An admin table line: a path through a has-many lists its values.
    table: bool,
    /// A test block: API calls return the whole reply.
    test: bool,
}

struct UiLink {
    def: &'static UiDef,
    parent: Option<usize>,
}

#[derive(Default)]
struct BodyCtx {
    ret: Option<T>,
    returns: Vec<T>,
}

struct Ck {
    prog: &'static Program,
    models: HashMap<&'static str, &'static Model>,
    enums: HashMap<&'static str, &'static EnumDef>,
    enum_values: HashSet<&'static str>,
    diags: Vec<Diag>,
    seen: HashSet<(usize, u32, &'static str, String)>,
    quiet: u32,
    file: usize,
    depth: u32,
    scopes: Vec<Scope>,
    links: Vec<UiLink>,
    computed: HashMap<(&'static str, &'static str), Option<T>>,
    inferred: HashMap<usize, Option<T>>,
    ui_vals: HashMap<(usize, &'static str), Option<T>>,
    keys: HashMap<&'static str, HashSet<String>>,
    results: Vec<T>,
    implicit: Vec<HashSet<String>>,
}

/// Checks names and types in a loaded program.
pub fn check(prog: &'static Program) -> Vec<Diag> {
    let mut ck = Ck {
        prog,
        models: prog.models.iter().map(|m| (m.name.as_str(), m)).collect(),
        enums: prog.enums.iter().filter(|e| !e.name.contains('.')).map(|e| (e.name.as_str(), e)).collect(),
        enum_values: prog
            .enums
            .iter()
            .filter(|e| !e.name.contains('.'))
            .flat_map(|e| e.values.iter().map(|v| v.name.as_str()))
            .collect(),
        diags: Vec::new(),
        seen: HashSet::new(),
        quiet: 0,
        file: 0,
        depth: 0,
        scopes: Vec::new(),
        links: Vec::new(),
        computed: HashMap::new(),
        inferred: HashMap::new(),
        ui_vals: HashMap::new(),
        keys: HashMap::new(),
        results: vec![T::Unk; prog.endpoints.len()],
        implicit: vec![HashSet::new(); prog.endpoints.len()],
    };
    ck.run();
    ck.diags
}

impl Ck {
    fn run(&mut self) {
        let prog = self.prog;
        self.check_app();
        self.check_auth();
        self.check_config();
        for e in &prog.enums {
            if e.name.contains('.') {
                continue;
            }
            let mut fns: Vec<&FnDef> = e.fns.values().collect();
            fns.sort_by_key(|f| (f.file, f.line));
            for f in fns {
                self.check_fn(FnRef { f, owner: Owner::Enum(&e.name) }, None);
            }
        }
        let mut types: Vec<(&String, &Vec<Field>)> = prog.types.iter().collect();
        types.sort_by(|a, b| a.0.cmp(b.0));
        for (_, fields) in types {
            for f in fields {
                self.file = f.file;
                self.rtype(f.ty.as_ref(), Some(f.file), false);
            }
        }
        for m in &prog.models {
            if !m.ext {
                self.check_model(m);
            }
        }
        let mut fns: Vec<&FnDef> = prog.fns.values().collect();
        fns.sort_by_key(|f| (f.file, f.line));
        for f in fns {
            self.check_fn(FnRef { f, owner: Owner::Top }, None);
        }
        self.check_api();
        self.check_jobs();
        for a in &prog.admins {
            self.check_admin(a);
        }
        for u in &prog.uis {
            self.check_ui(u, None, None);
        }
        for t in &prog.tests {
            self.file = t.file;
            let sc = self.scope(None);
            self.scopes[sc].test = true;
            let mut ctx = BodyCtx::default();
            self.check_body(&t.body, sc, &mut ctx);
        }
    }

    // ------------------------------------------------------------ reports

    fn add(&mut self, file: usize, line: u32, code: &'static str, msg: String, hint: Option<String>) {
        if !self.seen.insert((file, line, code, msg.clone())) {
            return;
        }
        let f = self.prog.files.get(file).cloned().unwrap_or_default();
        self.diags.push(Diag { file: f, line, code, msg, hint });
    }

    fn report(&mut self, line: u32, code: &'static str, msg: String, hint: Option<String>) {
        if self.quiet == 0 {
            let f = self.file;
            self.add(f, line, code, msg, hint);
        }
    }

    fn perr(&mut self, file: usize, e: PErr) {
        self.add(file, e.line, "E104", e.msg, None);
    }

    fn block(&mut self, kids: &[Node], file: usize) -> Vec<Stmt> {
        let mut errs = Vec::new();
        let b = build_block(kids, &mut errs);
        for e in errs {
            self.perr(file, e);
        }
        b
    }

    // ------------------------------------------------------------ scopes

    fn scope(&mut self, parent: Option<usize>) -> usize {
        let (ui, model, table, test) = match parent {
            Some(p) => {
                let s = &self.scopes[p];
                (s.ui, s.model, s.table, s.test)
            }
            None => (None, None, false, false),
        };
        self.scopes.push(Scope { parent, row: None, self_t: None, it: None, vars: Vec::new(), ui, model, table, test });
        self.scopes.len() - 1
    }

    fn row_scope(&mut self, parent: usize, row: T) -> usize {
        let s = self.scope(Some(parent));
        self.scopes[s].it = Some(row.clone());
        self.scopes[s].row = Some(row);
        s
    }

    fn define(&mut self, sc: usize, name: &str, t: T) {
        let vars = &mut self.scopes[sc].vars;
        match vars.iter_mut().find(|v| v.0 == name) {
            Some(v) => v.1 = t,
            None => vars.push((name.to_string(), t)),
        }
    }

    /// Gives a variable a type: the first known type it gets, or open when it gets two.
    fn set(&mut self, sc: usize, name: &str, t: T) {
        let mut cur = Some(sc);
        while let Some(id) = cur {
            if let Some(v) = self.scopes[id].vars.iter_mut().find(|v| v.0 == name) {
                if v.1.unk() {
                    v.1 = t;
                } else if !t.unk() {
                    v.1 = join(&v.1, &t);
                }
                return;
            }
            cur = self.scopes[id].parent;
        }
        self.define(sc, name, t);
    }

    fn var(&self, sc: usize, name: &str) -> Option<T> {
        let mut cur = Some(sc);
        while let Some(id) = cur {
            if let Some(v) = self.scopes[id].vars.iter().find(|v| v.0 == name) {
                return Some(v.1.clone());
            }
            cur = self.scopes[id].parent;
        }
        None
    }

    fn has_var(&self, sc: usize, name: &str) -> bool {
        self.var(sc, name).is_some()
    }

    fn all_names(&mut self, sc: usize) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut cur = Some(sc);
        while let Some(id) = cur {
            for v in &self.scopes[id].vars {
                out.insert(v.0.clone());
            }
            if let Some(row) = self.scopes[id].row.clone() {
                out.extend(self.row_names(&row));
            }
            cur = self.scopes[id].parent;
        }
        out
    }

    // ------------------------------------------------------------ types

    /// A declared type as a checker type; with `at`, reports unknown type names.
    fn rtype(&mut self, t: Option<&TypeRef>, at: Option<usize>, ui: bool) -> T {
        let t = match t {
            None => return T::Unk,
            Some(t) => t,
        };
        match t {
            TypeRef::List(inner) => T::list(self.rtype(Some(inner), at, ui)),
            TypeRef::Map => T::Map,
            TypeRef::Fn => T::FnT,
            TypeRef::Inline(v) => T::Inline(v.clone()),
            TypeRef::Named(n, line) => {
                if let Some(m) = self.models.get(n.as_str()) {
                    return if m.ext {
                        T::XModel(n.clone())
                    } else if ui {
                        T::Client(n.clone())
                    } else {
                        T::Model(n.clone())
                    };
                }
                if self.enums.contains_key(n.as_str()) {
                    return T::Enum(n.clone());
                }
                if self.prog.types.contains_key(n) {
                    return T::Type(n.clone());
                }
                if let Some(s) = SCALAR_NAMES.iter().find(|s| **s == n.as_str()) {
                    return T::S(s);
                }
                if self.prog.extern_types.contains(n) {
                    return T::Unk;
                }
                if let Some(file) = at {
                    let prog = self.prog;
                    let choices = self
                        .models
                        .keys()
                        .map(|s| s.to_string())
                        .chain(self.enums.keys().map(|s| s.to_string()))
                        .chain(prog.types.keys().cloned())
                        .chain(SCALAR_NAMES.iter().map(|s| s.to_string()))
                        .chain(prog.extern_types.iter().cloned())
                        .collect::<Vec<_>>();
                    let hint = near_in(n, choices);
                    self.add(file, *line, "E201", format!("unknown type '{}'", n), hint);
                }
                T::Unk
            }
        }
    }

    fn enum_vals(&self, t: &T) -> Option<Vec<String>> {
        match t {
            T::Enum(n) => self.enums.get(n.as_str()).map(|e| e.values.iter().map(|v| v.name.clone()).collect()),
            T::Inline(v) => Some(v.clone()),
            _ => None,
        }
    }

    fn has_vals(&self, t: &T) -> bool {
        self.enum_vals(t).is_some()
    }

    fn auth_user(&self) -> Option<&'static str> {
        let a = self.prog.auth.as_ref()?;
        self.models.get(a.user.as_str()).map(|m| m.name.as_str())
    }

    fn is_rel(&self, f: &Field) -> bool {
        matches!(&f.ty, Some(TypeRef::Named(n, _)) if self.models.contains_key(n.as_str()))
    }

    fn field_t(&mut self, f: &Field, ui: bool) -> T {
        if f.ty.is_none() {
            return T::Unk;
        }
        let t = self.rtype(f.ty.as_ref(), None, ui);
        match t {
            T::List(x) => match *x {
                T::Model(n) if !ui => T::Query(n),
                T::XModel(n) => {
                    if ui {
                        T::list(T::Unk)
                    } else {
                        T::XQuery(n)
                    }
                }
                other => T::list(other),
            },
            t => t,
        }
    }

    fn param_t(&mut self, p: &Field, ui: bool) -> T {
        match &p.ty {
            None => p.default.as_ref().map(lit_guess).unwrap_or(T::Unk),
            Some(t) => self.rtype(Some(t), None, ui),
        }
    }

    fn has_out_key(&mut self, m: &'static Model, name: &str) -> bool {
        self.out_keys(m);
        self.keys[m.name.as_str()].contains(name)
    }

    fn out_keys(&mut self, m: &'static Model) -> Vec<String> {
        if !self.keys.contains_key(m.name.as_str()) {
            let mut keys = HashSet::new();
            for o in m.outs.values() {
                for it in &o.items {
                    match it {
                        OutItem::Key(k, _, _) => {
                            keys.insert(k.clone());
                        }
                        OutItem::Path(e) => {
                            if let Some(k) = out_key(e) {
                                keys.insert(k);
                            }
                        }
                        OutItem::Default => {}
                    }
                }
            }
            if !m.outs.contains_key("") {
                // a row without a default shape goes out with its columns
                keys.insert("id".to_string());
                for f in m.fields.iter().filter(|f| f.is_column() && !f.hidden && !matches!(f.kind, Kind::Scalar(Sc::Password))) {
                    keys.insert(f.column());
                }
                keys.insert("created_at".to_string());
                keys.insert("updated_at".to_string());
            }
            self.keys.insert(m.name.as_str(), keys);
        }
        self.keys[m.name.as_str()].iter().cloned().collect()
    }

    fn row_names(&mut self, row: &T) -> HashSet<String> {
        let mut out = HashSet::new();
        match row {
            T::Model(n) => {
                if let Some(m) = self.models.get(n.as_str()).copied() {
                    for f in &m.fields {
                        out.insert(f.name.clone());
                        if self.is_rel(f) {
                            out.insert(format!("{}_id", f.name));
                        }
                    }
                    out.extend(m.computed.iter().map(|c| c.0.clone()));
                    out.extend(m.fns.keys().cloned());
                    out.extend(AUTO.iter().map(|s| s.to_string()));
                    if m.soft {
                        out.insert("deleted_at".into());
                    }
                }
            }
            T::Client(n) => {
                if let Some(m) = self.models.get(n.as_str()).copied() {
                    out.extend(self.out_keys(m));
                    out.extend(m.client.iter().map(|f| f.name.clone()));
                }
            }
            T::Type(n) => {
                if let Some(fs) = self.prog.types.get(n) {
                    out.extend(fs.iter().map(|f| f.name.clone()));
                }
            }
            T::Enum(n) => {
                if let Some(e) = self.enums.get(n.as_str()) {
                    out.insert("label".into());
                    out.insert("value".into());
                    out.extend(e.cols.iter().map(|c| c.0.clone()));
                    out.extend(e.fns.keys().cloned());
                }
            }
            T::Rec(keys) => out.extend(keys.iter().cloned()),
            _ => {}
        }
        out
    }

    /// The type of a member of a row, or None if the row has no such member.
    fn row_member(&mut self, row: &T, name: &str) -> Option<T> {
        match row {
            T::Model(n) => {
                let m = match self.models.get(n.as_str()).copied() {
                    Some(m) => m,
                    None => return Some(T::Unk),
                };
                if let Some(f) = m.field(name) {
                    return Some(self.field_t(f, false));
                }
                if m.computed(name).is_some() {
                    return Some(self.computed_t(m, name));
                }
                if let Some(f) = m.fns.get(name) {
                    let r = FnRef { f, owner: Owner::Model(&m.name) };
                    return Some(if f.params.is_empty() { self.fn_ret(r) } else { T::Method });
                }
                if AUTO.contains(&name) || (name == "deleted_at" && m.soft) {
                    return Some(if name == "id" {
                        if m.ulid {
                            T_TEXT
                        } else {
                            T_INT
                        }
                    } else {
                        T_TIME
                    });
                }
                if let Some(base) = name.strip_suffix("_id") {
                    if let Some(f) = m.field(base) {
                        if self.is_rel(f) {
                            return Some(T_INT);
                        }
                    }
                }
                if name == "is_admin" && self.auth_user() == Some(m.name.as_str()) && self.prog.auth.as_ref().map_or(false, |a| a.admin.is_some()) {
                    return Some(T_BOOL);
                }
                None
            }
            T::Client(n) => {
                let m = match self.models.get(n.as_str()).copied() {
                    Some(m) => m,
                    None => return Some(T::Unk),
                };
                if let Some(f) = m.client.iter().find(|f| f.name == name) {
                    return Some(self.field_t(f, true));
                }
                if self.has_out_key(m, name) {
                    return Some(self.client_key_t(m, name));
                }
                None
            }
            T::Type(n) => match self.prog.types.get(n) {
                Some(fs) => match fs.iter().find(|f| f.name == name) {
                    Some(f) => Some(self.rtype(f.ty.as_ref(), None, false)),
                    None => None,
                },
                None => Some(T::Unk),
            },
            T::Enum(n) => {
                let e = match self.enums.get(n.as_str()).copied() {
                    Some(e) => e,
                    None => return Some(T::Unk),
                };
                if name == "label" || name == "value" {
                    return Some(T_TEXT);
                }
                if let Some(c) = e.cols.iter().find(|c| c.0 == name) {
                    return Some(if c.1 == "num" || c.1 == "int" { T_NUM } else { T_TEXT });
                }
                if let Some(f) = e.fns.get(name) {
                    let r = FnRef { f, owner: Owner::Enum(&e.name) };
                    return Some(if f.params.is_empty() { self.fn_ret(r) } else { T::Method });
                }
                None
            }
            T::Rec(keys) => {
                if keys.iter().any(|k| k == name) {
                    Some(T::Unk)
                } else {
                    None
                }
            }
            _ => Some(T::Unk),
        }
    }

    /// The type of an out key in the apps: a picked relation (`items{product qty}`) is rows of the picked keys.
    fn client_key_t(&mut self, m: &'static Model, name: &str) -> T {
        let mut shapes: Vec<(&String, &OutDef)> = m.outs.iter().collect();
        shapes.sort_by(|a, b| a.0.cmp(b.0));
        for (_, o) in shapes {
            for it in &o.items {
                let e = match it {
                    OutItem::Key(k, e, _) if k == name => e,
                    OutItem::Path(e) if out_key(e).as_deref() == Some(name) => e,
                    _ => continue,
                };
                let sc = self.scope(None);
                let rs = self.row_scope(sc, T::Model(m.name.clone()));
                if let Expr::Pick(base, sub, _) = e {
                    let bt = self.ty_q(base, rs, None);
                    if sub.iter().any(|x| matches!(x, OutItem::Default)) {
                        return to_client(&bt);
                    }
                    let keys: Vec<String> = sub
                        .iter()
                        .filter_map(|x| match x {
                            OutItem::Key(k, _, _) => Some(k.clone()),
                            OutItem::Path(p) => out_key(p),
                            OutItem::Default => None,
                        })
                        .collect();
                    return match bt {
                        T::Query(_) | T::List(_) => T::list(T::Rec(keys)),
                        T::Model(_) => T::Rec(keys),
                        _ => T::Unk,
                    };
                }
                if let (OutItem::Path(Expr::Name(..)), Some(f)) = (it, m.field(name)) {
                    return self.field_t(f, true);
                }
                let t = self.ty_q(e, rs, None);
                return client_of(&t);
            }
        }
        match m.field(name) {
            Some(f) => self.field_t(f, true),
            None => T::Unk,
        }
    }

    fn computed_t(&mut self, m: &'static Model, name: &str) -> T {
        let (cname, e) = match m.computed.iter().find(|c| c.0 == name) {
            Some(c) => (c.0.as_str(), &c.1),
            None => return T::Unk,
        };
        let key = (m.name.as_str(), cname);
        match self.computed.get(&key) {
            Some(Some(t)) => return t.clone(),
            Some(None) => return T::Unk,
            None => {}
        }
        self.computed.insert(key, None);
        let sc = self.scope(None);
        self.scopes[sc].row = Some(T::Model(m.name.clone()));
        self.scopes[sc].self_t = Some(T::Model(m.name.clone()));
        let t = self.ty_q(e, sc, None);
        self.computed.insert(key, Some(t.clone()));
        t
    }

    fn fn_ret(&mut self, r: FnRef) -> T {
        if let Some(ret) = &r.f.ret {
            return self.rtype(Some(ret), None, matches!(r.owner, Owner::Ui));
        }
        let key = r.f as *const FnDef as usize;
        match self.inferred.get(&key) {
            Some(Some(t)) => return t.clone(),
            Some(None) => return T::Unk,
            None => {}
        }
        let e = match &r.f.body {
            FnBody::Expr(e) => e,
            _ => return T::Unk,
        };
        self.inferred.insert(key, None);
        let sc = self.fn_scope(r, None);
        let t = self.ty_q(e, sc, None);
        self.inferred.insert(key, Some(t.clone()));
        t
    }

    fn fn_scope(&mut self, r: FnRef, parent: Option<usize>) -> usize {
        let sc = self.scope(parent);
        match r.owner {
            Owner::Model(m) => {
                self.scopes[sc].row = Some(T::Model(m.to_string()));
                self.scopes[sc].self_t = Some(T::Model(m.to_string()));
            }
            Owner::Enum(e) => {
                self.scopes[sc].row = Some(T::Enum(e.to_string()));
                self.scopes[sc].self_t = Some(T::Enum(e.to_string()));
            }
            _ => {}
        }
        let ui = matches!(r.owner, Owner::Ui);
        for p in &r.f.params {
            let t = self.param_t(p, ui);
            self.define(sc, &p.name, t);
        }
        sc
    }

    // ------------------------------------------------------------ UI names

    fn ui_name(&mut self, link: usize, name: &str) -> Option<T> {
        let mut cur = Some(link);
        while let Some(id) = cur {
            let def = self.links[id].def;
            if let Some(p) = def.params.iter().find(|p| p.name == name) {
                return Some(self.param_t(p, true));
            }
            if let Some(st) = def.states.iter().find(|s| s.name == name) {
                if let Some(t) = &st.ty {
                    return Some(self.rtype(Some(t), None, true));
                }
                return Some(self.ui_value(id, st.name.as_str(), &st.init));
            }
            if let Some(d) = def.derived.iter().find(|d| d.0 == name) {
                return Some(self.ui_value(id, d.0.as_str(), &d.1));
            }
            if let Some(f) = def.fns.iter().find(|f| f.name == name) {
                return Some(T::Fn(FnRef { f, owner: Owner::Ui }));
            }
            if def.comps.iter().any(|c| c.name == name) {
                return Some(T::Comp(name.to_string()));
            }
            cur = self.links[id].parent;
        }
        if name == "signed_in" {
            return Some(T_BOOL);
        }
        None
    }

    fn ui_value(&mut self, link: usize, name: &'static str, e: &'static Expr) -> T {
        let key = (self.links[link].def as *const UiDef as usize, name);
        match self.ui_vals.get(&key) {
            Some(Some(t)) => return t.clone(),
            Some(None) => return T::Unk,
            None => {}
        }
        self.ui_vals.insert(key, None);
        let sc = self.scope(None);
        self.scopes[sc].ui = Some(link);
        let t = self.ty_q(e, sc, None);
        self.ui_vals.insert(key, Some(t.clone()));
        t
    }

    fn is_ui_name(&mut self, sc: usize, name: &str) -> bool {
        match self.scopes[sc].ui {
            Some(u) => self.ui_name(u, name).is_some(),
            None => false,
        }
    }

    fn ui_all_names(&self, sc: usize) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut cur = self.scopes[sc].ui;
        while let Some(id) = cur {
            let def = self.links[id].def;
            out.extend(def.states.iter().map(|s| s.name.clone()));
            out.extend(def.derived.iter().map(|d| d.0.clone()));
            out.extend(def.fns.iter().map(|f| f.name.clone()));
            out.extend(def.params.iter().map(|p| p.name.clone()));
            cur = self.links[id].parent;
        }
        out
    }

    fn comp_in_scope(&self, sc: usize, name: &str) -> bool {
        let mut cur = self.scopes[sc].ui;
        while let Some(id) = cur {
            if self.links[id].def.comps.iter().any(|c| c.name == name) {
                return true;
            }
            cur = self.links[id].parent;
        }
        false
    }

    // ------------------------------------------------------------ expressions

    fn ty_q(&mut self, e: &Expr, sc: usize, expect: Option<&T>) -> T {
        self.quiet += 1;
        let t = self.ty(e, sc, expect);
        self.quiet -= 1;
        t
    }

    fn ty(&mut self, e: &Expr, sc: usize, expect: Option<&T>) -> T {
        match e {
            Expr::Name(n, ln) => self.resolve_name(n, *ln, sc, expect),
            Expr::Lit(l, _) => lit_t(l),
            Expr::Str(segs, _) => {
                for s in segs {
                    if let StrSeg::Expr(x) = s {
                        self.ty(x, sc, None);
                    }
                }
                T_TEXT
            }
            Expr::List(items, _) => {
                let inner = match expect {
                    Some(T::List(x)) => Some((**x).clone()),
                    _ => None,
                };
                let mut el = T::Unk;
                for it in items {
                    let t = self.ty(it, sc, inner.as_ref());
                    if el.unk() {
                        el = t;
                    }
                }
                T::list(el)
            }
            Expr::Map(entries, _) => {
                for (_, v) in entries {
                    self.ty(v, sc, None);
                }
                T::Map
            }
            Expr::Tuple(items, _) => {
                let mut ts = Vec::new();
                for x in items {
                    ts.push(self.ty(x, sc, None));
                }
                T::Tuple(ts)
            }
            Expr::Spread(x, _) => self.ty(x, sc, None),
            Expr::Member(obj, name, _, ln) => {
                let t = self.ty(obj, sc, None);
                self.member_t(&t, name, *ln, sc)
            }
            Expr::Call(f, args, kwargs, ln) => self.call_t(f, args, kwargs, *ln, sc),
            Expr::Index(obj, idx, _) => {
                let t = self.ty(obj, sc, None);
                self.ty(idx, sc, None);
                match t {
                    T::List(x) => *x,
                    _ => T::Unk,
                }
            }
            Expr::Pick(obj, items, _) => {
                let t = self.ty(obj, sc, None);
                let rs = self.row_scope(sc, row_of(&t));
                self.check_out_items(items, rs, None, None, 0);
                T::Map
            }
            Expr::Bin(op, a, b, _) => self.bin_t(*op, a, b, sc, expect),
            Expr::Not(x, _) => {
                self.ty(x, sc, None);
                T_BOOL
            }
            Expr::Neg(x, _) => self.ty(x, sc, None),
            Expr::Tern(c, a, b, _) => {
                self.ty(c, sc, None);
                let ta = self.ty(a, sc, expect);
                let tb = self.ty(b, sc, expect);
                if ta.unk() {
                    tb
                } else {
                    ta
                }
            }
            Expr::Iff(v, c, _) => {
                self.ty(c, sc, None);
                self.ty(v, sc, expect)
            }
            Expr::Range(lo, hi, _) => {
                for x in [lo, hi].into_iter().flatten() {
                    self.ty(x, sc, None);
                }
                T::Range
            }
            Expr::Lambda(params, body, _) => {
                let ls = self.scope(Some(sc));
                let el = expect.cloned().unwrap_or(T::Unk);
                match (&el, params.len()) {
                    (T::Group(k, v), 2) => {
                        self.define(ls, &params[0], (**k).clone());
                        self.define(ls, &params[1], (**v).clone());
                    }
                    _ => {
                        for (i, p) in params.iter().enumerate() {
                            self.define(ls, p, if i == 0 { el.clone() } else { T::Unk });
                        }
                    }
                }
                if let Expr::AssignE(t, v, _) = body.as_ref() {
                    self.check_assign(std::slice::from_ref(t.as_ref()), AssignOp::Set, v, ls);
                    return T::Unk;
                }
                self.ty(body, ls, None)
            }
            Expr::Api(call) => self.api_t(call, sc),
            Expr::Match(subj, arms, ln) => {
                let mut ctx = BodyCtx::default();
                self.check_match(subj.as_deref(), arms, *ln, sc, &mut ctx)
            }
            Expr::Transaction(body, _) => {
                let mut ctx = BodyCtx::default();
                self.check_body(body, sc, &mut ctx)
            }
            Expr::AssignE(t, v, _) => {
                self.check_assign(std::slice::from_ref(t.as_ref()), AssignOp::Set, v, sc);
                T::Unk
            }
        }
    }

    fn bin_t(&mut self, op: BinOp, a: &Expr, b: &Expr, sc: usize, expect: Option<&T>) -> T {
        match op {
            BinOp::Eq | BinOp::Ne => {
                // `r.code == out_of_stock`: a bare name compared with an error code is that code
                for (x, y) in [(a, b), (b, a)] {
                    if is_code_member(x) {
                        if let Expr::Name(n, ln) = y {
                            self.ty(x, sc, None);
                            self.resolve_name(n, *ln, sc, Some(&T::Code));
                            return T_BOOL;
                        }
                    }
                }
                let before = self.diags.len();
                let ta = self.ty(a, sc, None);
                if ta.unk() && self.diags.len() > before && matches!(b, Expr::Name(..)) {
                    // `sort == top` with `sort` unknown: `top` is a value of it, not a second mistake
                    return T_BOOL;
                }
                let ex = if self.has_vals(&ta) { Some(ta) } else { None };
                self.ty(b, sc, ex.as_ref());
                T_BOOL
            }
            BinOp::In | BinOp::NotIn => {
                let ta = self.ty(a, sc, None);
                let ex = if self.has_vals(&ta) { Some(T::list(ta)) } else { None };
                self.ty(b, sc, ex.as_ref());
                T_BOOL
            }
            BinOp::And | BinOp::Or => {
                self.ty(a, sc, None);
                self.ty(b, sc, None);
                T_BOOL
            }
            BinOp::Coalesce => {
                let ta = self.ty(a, sc, expect);
                let tb = self.ty(b, sc, expect);
                if ta.unk() {
                    tb
                } else {
                    ta
                }
            }
            _ => {
                let ta = self.ty(a, sc, None);
                let tb = self.ty(b, sc, None);
                match op {
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => T_BOOL,
                    BinOp::Add if matches!(ta, T::List(_)) => ta,
                    BinOp::Add if ta == T_TEXT || tb == T_TEXT => T_TEXT,
                    _ if ta == T_TIME || ta == T_DATE => {
                        if tb == T_DUR {
                            ta
                        } else {
                            T_DUR
                        }
                    }
                    _ => T_NUM,
                }
            }
        }
    }

    fn resolve_name(&mut self, name: &str, ln: u32, sc: usize, expect: Option<&T>) -> T {
        let ev = expect.and_then(|e| self.enum_vals(e));
        if let Some(v) = &ev {
            if v.iter().any(|x| x == name) {
                return match expect {
                    Some(t @ T::Enum(_)) | Some(t @ T::Inline(_)) => t.clone(),
                    _ => T::Unk,
                };
            }
        }
        let mut cur = Some(sc);
        let mut suppress = false;
        while let Some(id) = cur {
            if let Some(row) = self.scopes[id].row.clone() {
                if row.unk() {
                    suppress = true;
                } else if let Some(t) = self.row_member(&row, name) {
                    return t;
                }
            }
            if let Some(v) = self.scopes[id].vars.iter().find(|v| v.0 == name) {
                return v.1.clone();
            }
            if name == "self" {
                if let Some(t) = self.scopes[id].self_t.clone() {
                    return t;
                }
            }
            if name == "it" {
                if let Some(t) = self.scopes[id].it.clone() {
                    return t;
                }
            }
            cur = self.scopes[id].parent;
        }
        if let Some(u) = self.scopes[sc].ui {
            if let Some(t) = self.ui_name(u, name) {
                return t;
            }
        }
        match name {
            "me" => return self.auth_user().map(|u| T::Model(u.to_string())).unwrap_or(T::Unk),
            "config" => return T::Config,
            "app" => return T::AppV,
            "records" => return self.scopes[sc].model.map(|m| T::Query(m.to_string())).unwrap_or(T::Unk),
            "record" => return self.scopes[sc].model.map(|m| T::Model(m.to_string())).unwrap_or(T::Unk),
            _ => {}
        }
        if GLOBALS.contains(&name) {
            return T::Unk;
        }
        let prog = self.prog;
        if let Some(f) = prog.fns.get(name) {
            let r = FnRef { f, owner: Owner::Top };
            return if f.params.is_empty() { self.fn_ret(r) } else { T::Fn(r) };
        }
        if prog.xfns.contains_key(name) || prog.extern_fns.contains(name) {
            return T::XFn(name.to_string());
        }
        if prog.consts.contains_key(name) {
            return T::Unk;
        }
        if let Some(m) = self.models.get(name) {
            return if m.ext { T::XModelType(name.to_string()) } else { T::ModelType(name.to_string()) };
        }
        if self.enums.contains_key(name) {
            return T::EnumType(name.to_string());
        }
        if prog.types.contains_key(name) || prog.extern_types.contains(name) {
            return T::TypeType(name.to_string());
        }
        if prog.jobs.contains_key(name) {
            return T::Job(name.to_string());
        }
        if BUILTINS.contains(&name) {
            return T::Builtin(name.to_string());
        }
        if prog.xcomps.contains_key(name) || prog.ui_names.contains(name) {
            return T::Comp(name.to_string());
        }
        if let Some(v) = ev {
            if !suppress {
                let hint = near_in(name, &v).or_else(|| {
                    let mut s = v.clone();
                    s.sort();
                    Some(format!("values: {}", s.join(" ")))
                });
                let tn = type_name(expect.unwrap());
                self.report(ln, "E205", format!("'{}' is not a value of {}", name, tn), hint);
            }
            return T::Unk;
        }
        if matches!(expect, Some(T::Code)) {
            return T_TEXT;
        }
        if self.enum_values.contains(name) || COLOR_WORDS.contains(&name) || prog.colors.contains(name) || UI_COLORS.contains(&name) {
            return T::Unk;
        }
        if !suppress && self.quiet == 0 {
            let mut cands = self.all_names(sc);
            cands.extend(prog.fns.keys().cloned());
            cands.extend(GLOBALS.iter().map(|s| s.to_string()));
            cands.extend(self.models.keys().map(|s| s.to_string()));
            cands.extend(self.enums.keys().map(|s| s.to_string()));
            cands.extend(BUILTINS.iter().map(|s| s.to_string()));
            cands.extend(self.ui_all_names(sc));
            let hint = near_in(name, &cands).or_else(|| {
                let others = self
                    .enum_values
                    .iter()
                    .map(|s| s.to_string())
                    .chain(COLOR_WORDS.iter().chain(UI_COLORS.iter()).map(|s| s.to_string()))
                    .chain(prog.colors.iter().cloned())
                    .collect::<Vec<_>>();
                near_in(name, others)
            });
            self.report(ln, "E206", format!("unknown name '{}'", name), hint);
        }
        T::Unk
    }

    fn member_t(&mut self, t: &T, name: &str, ln: u32, sc: usize) -> T {
        let prog = self.prog;
        match t {
            T::Model(n) => {
                let m = self.models.get(n.as_str()).copied();
                if let Some(mt) = self.row_member(t, name) {
                    return mt;
                }
                if ROW_METHODS.contains(&name) {
                    return T::Unk;
                }
                if let Some(m) = m {
                    let mut cands = self.row_names(t);
                    cands.extend(ROW_METHODS.iter().map(|s| s.to_string()));
                    let hint = near_in(name, &cands);
                    self.report(ln, "E203", format!("{} has no field '{}'", m.name, name), hint);
                }
                T::Unk
            }
            T::Client(n) => {
                let m = self.models.get(n.as_str()).copied();
                if let Some(mt) = self.row_member(t, name) {
                    return mt;
                }
                if self.scopes[sc].test {
                    // a test reply's data may be an error's data
                    return T::Unk;
                }
                if let Some(m) = m {
                    let cands = self.row_names(t);
                    let hint = near_in(name, &cands).or_else(|| Some("apps see the model's out keys and client fields".into()));
                    self.report(ln, "E203", format!("{} rows in the apps have no '{}'", m.name, name), hint);
                }
                T::Unk
            }
            T::Type(n) => match self.row_member(t, name) {
                Some(mt) => mt,
                None => {
                    let cands = self.row_names(t);
                    self.report(ln, "E203", format!("type {} has no field '{}'", n, name), near_in(name, &cands));
                    T::Unk
                }
            },
            T::Enum(n) => match self.row_member(t, name) {
                Some(mt) => mt,
                None => {
                    let cands = self.row_names(t);
                    self.report(ln, "E203", format!("{} values have no '{}'", n, name), near_in(name, &cands));
                    T::Unk
                }
            },
            T::Query(n) => {
                if self.scopes[sc].table && !QUERY_METHODS.contains(&name) {
                    if let Some(mt) = self.row_member(&T::Model(n.clone()), name) {
                        return T::list(mt);
                    }
                }
                self.query_member(n, name, ln)
            }
            T::Grouped(_, keys) => {
                if name == "count" {
                    let mut k = keys.clone();
                    k.push(name.to_string());
                    return T::list(T::Rec(k));
                }
                self.report(ln, "E203", format!("a grouped query has no '{}'", name), Some("use .count, .sum(f), .max(f) or .min(f)".into()));
                T::Unk
            }
            T::Rec(keys) => {
                if keys.iter().any(|k| k == name) || self.scopes[sc].test {
                    return T::Unk;
                }
                let hint = near_in(name, keys).or_else(|| Some(format!("keys: {}", keys.join(", "))));
                self.report(ln, "E203", format!("the row has no '{}'", name), hint);
                T::Unk
            }
            T::ModelType(n) => {
                if name == "all" {
                    return T::Query(n.clone());
                }
                self.query_member(n, name, ln)
            }
            T::EnumType(n) => match name {
                "all" | "values" => T::list(T::Enum(n.clone())),
                "parse" => T::Method,
                _ => {
                    self.report(ln, "E203", format!("enum {} has no '{}'", n, name), Some("use .all or .parse(text)".into()));
                    T::Unk
                }
            },
            T::List(el) => match name {
                "count" | "len" | "length" => T_INT,
                "first" | "last" => (**el).clone(),
                "empty" => T_BOOL,
                "shuffle" | "unique" | "reverse" => t.clone(),
                _ if LIST_METHODS.contains(&name) => T::Unk,
                _ => {
                    self.report(ln, "E203", format!("a list has no '{}'", name), near_in(name, LIST_METHODS));
                    T::Unk
                }
            },
            T::Config => {
                if !prog.config.is_empty() && !prog.config.iter().any(|c| c.0 == name) {
                    let hint = near_in(name, prog.config.iter().map(|c| c.0.as_str()));
                    self.report(ln, "E207", format!("config has no key '{}'", name), hint);
                }
                T::Unk
            }
            T::AppV => {
                if !matches!(name, "name" | "timezone" | "locale" | "region" | "url") {
                    self.report(ln, "E203", format!("app has no '{}'", name), Some("app.name, app.timezone".into()));
                }
                T_TEXT
            }
            T::Editor => {
                if !EDITOR.contains(&name) {
                    self.report(ln, "E203", format!("an editor has no '{}'", name), near_in(name, EDITOR));
                }
                if name == "text" || name == "before_cursor" {
                    T_TEXT
                } else {
                    T::Unk
                }
            }
            T::Picker => {
                if !PICKER.contains(&name) {
                    self.report(ln, "E203", format!("a picker has no '{}'", name), near_in(name, PICKER));
                }
                match name {
                    "picked" | "pick" => T_BOOL,
                    "name" | "type" | "url" => T_TEXT,
                    "size" => T_INT,
                    _ => T::Unk,
                }
            }
            T::Paged(el) => {
                if !PAGED.contains(&name) {
                    self.report(ln, "E203", format!("a paged source has no '{}'", name), near_in(name, PAGED));
                    return T::Unk;
                }
                if name == "items" {
                    T::list((**el).clone())
                } else {
                    T::Unk
                }
            }
            T::Page(el) => {
                if !PAGE.contains(&name) {
                    self.report(ln, "E203", format!("a page reply has no '{}'", name), near_in(name, PAGE));
                    return T::Unk;
                }
                if name == "data" {
                    T::list((**el).clone())
                } else {
                    T::Unk
                }
            }
            T::Reply(inner) => match name {
                "status" => T_INT,
                "success" => T_BOOL,
                "code" => T::Code,
                "message" => T_TEXT,
                "data" => match inner.as_ref() {
                    T::Page(x) => T::list((**x).clone()),
                    x => x.clone(),
                },
                "errors" => T::Map,
                "meta" => T::Unk,
                _ => {
                    let hint = near_in(name, REPLY).or_else(|| Some(REPLY.join(", ")));
                    self.report(ln, "E203", format!("a test reply has no '{}'", name), hint);
                    T::Unk
                }
            },
            T::S(s) => match *s {
                "text" | "email" | "url" | "phone" | "color" => match name {
                    "len" | "length" => T_INT,
                    "matches" | "contains" | "starts" | "ends" | "empty" => T::Method,
                    "as_phone" => T::S("phone"),
                    _ => T_TEXT,
                },
                "image" | "file" => {
                    if !matches!(name, "url" | "mime" | "size" | "name" | "path") {
                        self.report(ln, "E203", format!("a {} has no '{}'", s, name), Some("url, mime, size, name".into()));
                    }
                    if name == "size" {
                        T_INT
                    } else {
                        T_TEXT
                    }
                }
                "time" | "date" => {
                    if name == "start" || name == "end" {
                        T_TIME
                    } else {
                        T::Unk
                    }
                }
                "dur" => T_NUM,
                "int" | "num" => {
                    if matches!(name, "minute" | "minutes" | "second" | "seconds" | "hour" | "hours" | "day" | "days" | "week" | "weeks" | "ms") {
                        T_DUR
                    } else {
                        T::Unk
                    }
                }
                _ => T::Unk,
            },
            _ => T::Unk,
        }
    }

    fn query_member(&mut self, n: &str, name: &str, ln: u32) -> T {
        match name {
            "first" | "last" | "find" | "create" => T::Model(n.to_string()),
            "count" | "sum" | "max" | "min" | "avg" => T_NUM,
            "exists" | "any" | "none" | "all" | "empty" | "add" | "remove" | "has" | "toggle" => T_BOOL,
            "page" | "cursor" => T::Page(Box::new(T::Model(n.to_string()))),
            "map" | "group" | "to_map" | "out" => T::list(T::Unk),
            "update" | "delete" | "inc" | "dec" => T_INT,
            _ if QUERY_METHODS.contains(&name) => T::Query(n.to_string()),
            _ if LIST_METHODS.contains(&name) => T::Unk,
            _ => {
                if let Some(m) = self.models.get(n).copied() {
                    let mut hint = near_in(name, QUERY_METHODS);
                    if m.field(name).is_some() || m.computed(name).is_some() {
                        hint = Some(format!("use .map({}) to read one column", name));
                    }
                    self.report(ln, "E203", format!("a query of {} has no method '{}'", m.name, name), hint);
                }
                T::Unk
            }
        }
    }

    fn args_t(&mut self, args: &[Arg], kwargs: &[(String, Expr)], sc: usize) {
        for a in args {
            self.ty(&a.e, sc, None);
        }
        for (_, v) in kwargs {
            self.ty(v, sc, None);
        }
    }

    /// `Model.create(a: 1, b)`: the keys (and bare names) must be fields.
    fn fields_named(&mut self, m: Option<&'static Model>, kwargs: &[(String, Expr)], args: &[Arg], sc: usize, what: &str) {
        let m = match m {
            Some(m) if !m.ext => m,
            _ => {
                self.args_t(args, kwargs, sc);
                return;
            }
        };
        let mut names: Vec<String> = Vec::new();
        for f in &m.fields {
            names.push(f.name.clone());
            if self.is_rel(f) {
                names.push(format!("{}_id", f.name));
            }
        }
        for (k, v) in kwargs {
            if !names.contains(k) {
                self.report(v.line(), "E203", format!("{} has no field '{}'", m.name, k), near_in(k, &names));
                self.ty(v, sc, None);
            } else {
                let ex = m.field(k).map(|f| self.field_t(f, false));
                self.ty(v, sc, ex.as_ref());
            }
        }
        for a in args {
            if let Expr::Name(n, l) = &a.e {
                if !names.contains(n) {
                    self.report(*l, "E203", format!("{} has no field '{}' ({} uses the name as the field)", m.name, n, what), near_in(n, &names));
                }
            }
            self.ty(&a.e, sc, None);
        }
    }

    fn field_arg(&mut self, m: Option<&'static Model>, args: &[Arg], sc: usize) {
        if let (Some(a), Some(m)) = (args.first(), m) {
            if let Expr::Name(n, l) = &a.e {
                if !m.ext && m.field(n).is_none() {
                    let hint = near_in(n, m.fields.iter().map(|f| f.name.as_str()));
                    self.report(*l, "E203", format!("{} has no field '{}'", m.name, n), hint);
                }
            }
        }
        for a in args.iter().skip(1) {
            self.ty(&a.e, sc, None);
        }
    }

    fn out_call(&mut self, m: Option<&'static Model>, args: &[Arg], kwargs: &[(String, Expr)], sc: usize) {
        let m = match m {
            Some(m) if !m.ext => m,
            _ => return,
        };
        for a in args {
            if let Expr::Name(n, l) = &a.e {
                if !m.outs.contains_key(n) {
                    let mut shapes: Vec<String> = m.outs.keys().filter(|s| !s.is_empty()).cloned().collect();
                    shapes.sort();
                    let hint = near_in(n, &shapes).or_else(|| {
                        let mut all: Vec<String> = m.outs.keys().map(|s| if s.is_empty() { "default".to_string() } else { s.clone() }).collect();
                        all.sort();
                        Some(format!("shapes: {}", all.join(", ")))
                    });
                    self.report(*l, "E210", format!("{} has no out shape '{}'", m.name, n), hint);
                }
            } else {
                self.ty(&a.e, sc, None);
            }
        }
        let allowed: HashSet<&str> = m.outs.values().flat_map(|o| o.params.iter().map(|p| p.name.as_str())).collect();
        for (k, v) in kwargs {
            if !allowed.contains(k.as_str()) {
                self.report(v.line(), "E208", format!("{}'s out shapes have no param '{}'", m.name, k), near_in(k, allowed.iter()));
            }
            self.ty(v, sc, None);
        }
    }

    fn call_t(&mut self, f: &Expr, args: &[Arg], kwargs: &[(String, Expr)], ln: u32, sc: usize) -> T {
        let prog = self.prog;
        match f {
            Expr::Member(obj, name, _, _) => {
                let ot = self.ty(obj, sc, None);
                self.method_call(&ot, name, args, kwargs, sc, ln)
            }
            Expr::Name(n, nl) => {
                let mut local = self.var(sc, n);
                if local.is_none() {
                    if let Some(u) = self.scopes[sc].ui {
                        local = self.ui_name(u, n);
                    }
                }
                match local {
                    Some(T::Fn(r)) => return self.call_fn(r, args, kwargs, sc, ln),
                    Some(T::Comp(c)) => return self.comp_call(&c, args, kwargs, sc, ln),
                    Some(_) => {
                        self.args_t(args, kwargs, sc);
                        return T::Unk;
                    }
                    None => {}
                }
                // model and enum fns called bare inside a row scope (visible_to(me))
                let mut cur = Some(sc);
                while let Some(id) = cur {
                    match self.scopes[id].row.clone() {
                        Some(T::Model(m)) => {
                            if let Some(md) = self.models.get(m.as_str()).copied() {
                                if let Some(fd) = md.fns.get(n.as_str()) {
                                    return self.call_fn(FnRef { f: fd, owner: Owner::Model(&md.name) }, args, kwargs, sc, ln);
                                }
                            }
                        }
                        Some(T::Enum(e)) => {
                            if let Some(ed) = self.enums.get(e.as_str()).copied() {
                                if let Some(fd) = ed.fns.get(n.as_str()) {
                                    return self.call_fn(FnRef { f: fd, owner: Owner::Enum(&ed.name) }, args, kwargs, sc, ln);
                                }
                            }
                        }
                        _ => {}
                    }
                    cur = self.scopes[id].parent;
                }
                if let Some(fd) = prog.fns.get(n.as_str()) {
                    return self.call_fn(FnRef { f: fd, owner: Owner::Top }, args, kwargs, sc, ln);
                }
                if prog.xfns.contains_key(n) || prog.extern_fns.contains(n) {
                    self.args_t(args, kwargs, sc);
                    return match prog.xfns.get(n).and_then(|f| f.ret.as_ref()) {
                        Some(r) => self.rtype(Some(r), None, false),
                        None => T::Unk,
                    };
                }
                if BUILTINS.contains(&n.as_str()) {
                    match n.as_str() {
                        "Error" => {
                            for (i, a) in args.iter().enumerate() {
                                if !(i == 0 && matches!(a.e, Expr::Name(..))) {
                                    self.ty(&a.e, sc, None);
                                }
                            }
                            for (k, v) in kwargs {
                                if !(k == "msg" && matches!(v, Expr::Name(..))) {
                                    self.ty(v, sc, None);
                                }
                            }
                            return T::Err;
                        }
                        "t" => {
                            for a in args.iter().skip(1) {
                                self.ty(&a.e, sc, None);
                            }
                            return T_TEXT;
                        }
                        "given" | "changed" => return T_BOOL,
                        "upload" => {
                            if !self.scopes[sc].test {
                                self.report(ln, "E206", "upload(...) makes a test file: it works only in tests".to_string(), None);
                            }
                            for (k, _) in kwargs {
                                if k != "size" {
                                    self.report(ln, "E208", format!("upload has no option '{}'", k), Some("size".into()));
                                }
                            }
                            self.args_t(args, kwargs, sc);
                            return T::S("file");
                        }
                        _ => {
                            self.args_t(args, kwargs, sc);
                            return builtin_t(n);
                        }
                    }
                }
                if prog.ui_names.contains(n) || prog.xcomps.contains_key(n) {
                    return self.comp_call(n, args, kwargs, sc, ln);
                }
                if let Some(j) = prog.jobs.get(n.as_str()) {
                    self.check_args(&j.name, &j.params, false, args, kwargs, sc, ln);
                    return T::Unk;
                }
                self.resolve_name(n, *nl, sc, None);
                self.args_t(args, kwargs, sc);
                T::Unk
            }
            _ => {
                self.ty(f, sc, None);
                for a in args {
                    self.ty(&a.e, sc, None);
                }
                T::Unk
            }
        }
    }

    fn call_fn(&mut self, r: FnRef, args: &[Arg], kwargs: &[(String, Expr)], sc: usize, ln: u32) -> T {
        let ui = matches!(r.owner, Owner::Ui);
        self.check_args(&r.f.name, &r.f.params, ui, args, kwargs, sc, ln);
        self.fn_ret(r)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_args(&mut self, name: &str, params: &[Field], ui: bool, args: &[Arg], kwargs: &[(String, Expr)], sc: usize, ln: u32) {
        if args.len() > params.len() {
            let hint = if params.is_empty() {
                None
            } else {
                Some(format!("params: {}", params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")))
            };
            self.report(ln, "E208", format!("{} takes {} argument(s), got {}", name, params.len(), args.len()), hint);
        }
        for (i, a) in args.iter().enumerate() {
            let pt = params.get(i).map(|p| self.param_t(p, ui));
            self.ty(&a.e, sc, pt.as_ref());
        }
        for (k, v) in kwargs {
            match params.iter().find(|p| &p.name == k) {
                None => {
                    let hint = near_in(k, params.iter().map(|p| p.name.as_str()));
                    self.report(v.line(), "E208", format!("{} has no param '{}'", name, k), hint);
                    self.ty(v, sc, None);
                }
                Some(p) => {
                    let pt = self.param_t(p, ui);
                    self.ty(v, sc, Some(&pt));
                }
            }
        }
    }

    fn comp_call(&mut self, n: &str, args: &[Arg], kwargs: &[(String, Expr)], sc: usize, ln: u32) -> T {
        let prog = self.prog;
        let mut params: Option<&'static [Field]> = None;
        let mut cur = self.scopes[sc].ui;
        while let Some(id) = cur {
            if let Some(c) = self.links[id].def.comps.iter().find(|c| c.name == n) {
                params = Some(&c.params);
                break;
            }
            cur = self.links[id].parent;
        }
        if params.is_none() {
            params = prog.uis.iter().find(|u| u.name == n).map(|u| u.params.as_slice()).or_else(|| prog.xcomps.get(n).map(|p| p.as_slice()));
        }
        let params = params.unwrap_or(&[]);
        for (i, a) in args.iter().enumerate() {
            let pt = params.get(i).map(|p| self.param_t(p, true));
            self.ty(&a.e, sc, pt.as_ref());
        }
        if args.len() > params.len() {
            self.report(ln, "E208", format!("{} takes {} argument(s), got {}", n, params.len(), args.len()), None);
        }
        for (k, v) in kwargs {
            if !params.iter().any(|p| &p.name == k) {
                let hint = near_in(k, params.iter().map(|p| p.name.as_str()));
                self.report(v.line(), "E208", format!("{} has no param '{}'", n, k), hint);
            }
            self.ty(v, sc, None);
        }
        T::Unk
    }

    /// A function argument: a lambda gets the element type, a bare expression gets the item's fields.
    fn lambda_or_row(&mut self, a: &Expr, sc: usize, el: &T) -> T {
        if let Expr::Lambda(..) = a {
            return self.ty(a, sc, Some(el));
        }
        if let T::S(_) = el {
            let s = self.scope(Some(sc));
            self.scopes[s].it = Some(el.clone());
            return self.ty(a, s, None);
        }
        let row = if el.unk() { T::Unk } else { row_of(el) };
        let rs = self.row_scope(sc, row);
        self.ty(a, rs, None)
    }

    fn method_call(&mut self, obj: &T, name: &str, args: &[Arg], kwargs: &[(String, Expr)], sc: usize, ln: u32) -> T {
        match obj {
            T::Unk | T::XModel(_) | T::XModelType(_) | T::XQuery(_) => {
                // an open type: bare names in the args may be its fields
                let rs = if ROW_ARG_METHODS.contains(&name) || FIELD_ARG_EXTRA.contains(&name) { self.row_scope(sc, T::Unk) } else { sc };
                for a in args {
                    self.ty(&a.e, rs, None);
                }
                for (_, v) in kwargs {
                    self.ty(v, sc, None);
                }
                match obj {
                    T::XQuery(n) | T::XModelType(n) if matches!(name, "first" | "last" | "find" | "create") => T::XModel(n.clone()),
                    T::XQuery(n) | T::XModelType(n) if matches!(name, "where" | "order" | "filter" | "take" | "shuffle") => T::XQuery(n.clone()),
                    _ => T::Unk,
                }
            }
            T::Grouped(m, keys) => {
                let row = if self.models.contains_key(m.as_str()) { T::Model(m.clone()) } else { T::Unk };
                let rs = self.row_scope(sc, row);
                for a in args {
                    self.ty(&a.e, rs, None);
                }
                if matches!(name, "count" | "sum" | "max" | "min" | "avg") {
                    let mut k = keys.clone();
                    k.push(name.to_string());
                    return T::list(T::Rec(k));
                }
                self.report(ln, "E203", format!("a grouped query has no '{}'", name), Some("use .count, .sum(f), .max(f) or .min(f)".into()));
                T::Unk
            }
            T::ModelType(n) | T::Query(n) => {
                let is_type = matches!(obj, T::ModelType(_));
                let m = self.models.get(n.as_str()).copied();
                let el = T::Model(n.clone());
                let q = T::Query(n.clone());
                let row = if m.map_or(false, |m| !m.ext) { el.clone() } else { T::Unk };
                if (name == "create" || name == "add") && is_type {
                    self.fields_named(m, kwargs, args, sc, name);
                    return if name == "create" { el } else { T_BOOL };
                }
                if matches!(name, "add" | "remove" | "has" | "toggle") && !is_type {
                    self.args_t(args, kwargs, sc);
                    return T_BOOL;
                }
                match name {
                    "find" => {
                        for a in args {
                            self.ty(&a.e, sc, None);
                        }
                        self.fields_named(m, kwargs, &[], sc, "find");
                        el
                    }
                    "update" => {
                        self.fields_named(m, kwargs, args, sc, "update");
                        T_INT
                    }
                    "inc" | "dec" => {
                        self.field_arg(m, args, sc);
                        T_INT
                    }
                    "filter" => {
                        // filter(a, b): params compared with the fields of the same name, when given
                        let rs = self.row_scope(sc, row);
                        for a in args {
                            if let Expr::Name(an, al) = &a.e {
                                if self.has_var(sc, an) {
                                    if let Some(md) = m {
                                        if !md.ext && self.row_member(&el, an).is_none() {
                                            let cands = self.row_names(&el);
                                            self.report(
                                                *al,
                                                "E203",
                                                format!("{} has no field '{}' (filter compares a field with the param of the same name)", md.name, an),
                                                near_in(an, &cands),
                                            );
                                        }
                                    }
                                    self.ty(&a.e, sc, None);
                                    continue;
                                }
                            }
                            self.ty(&a.e, rs, None);
                        }
                        q
                    }
                    "group" => {
                        let rs = self.row_scope(sc, row);
                        let mut keys = Vec::new();
                        for a in args {
                            self.ty(&a.e, rs, None);
                            if let Some(k) = out_key(&a.e) {
                                keys.push(k);
                            }
                        }
                        T::Grouped(n.clone(), keys)
                    }
                    "where" | "order" | "count" | "any" | "none" | "all" | "sum" | "max" | "min" | "avg" => {
                        let rs = self.row_scope(sc, row);
                        for a in args {
                            self.ty(&a.e, rs, None);
                        }
                        match name {
                            "count" | "sum" | "max" | "min" | "avg" => T_NUM,
                            "any" | "none" | "all" => T_BOOL,
                            _ => q,
                        }
                    }
                    "map" => {
                        let rs = self.row_scope(sc, row);
                        for a in args {
                            if let Expr::Lambda(..) = a.e {
                                self.ty(&a.e, sc, Some(&el));
                            } else {
                                self.ty(&a.e, rs, None);
                            }
                        }
                        T::list(T::Unk)
                    }
                    "order_as" => {
                        let rs = self.row_scope(sc, row);
                        if let Some(a0) = args.first() {
                            self.ty(&a0.e, rs, None);
                        }
                        for a in args.iter().skip(1) {
                            self.ty(&a.e, sc, None);
                        }
                        q
                    }
                    "take" | "cursor" | "page" | "skip" | "limit" => {
                        for a in args {
                            self.ty(&a.e, sc, None);
                        }
                        if name == "cursor" || name == "page" {
                            T::Page(Box::new(el))
                        } else {
                            q
                        }
                    }
                    "out" => {
                        self.out_call(m, args, kwargs, sc);
                        T::list(T::Unk)
                    }
                    _ => {
                        let r = self.query_member(n, name, ln);
                        for a in args {
                            self.ty(&a.e, sc, None);
                        }
                        r
                    }
                }
            }
            T::Model(n) => {
                let m = self.models.get(n.as_str()).copied();
                match name {
                    "update" => {
                        self.fields_named(m, kwargs, args, sc, "update");
                        return obj.clone();
                    }
                    "inc" | "dec" => {
                        self.field_arg(m, args, sc);
                        return obj.clone();
                    }
                    "out" => {
                        self.out_call(m, args, kwargs, sc);
                        return T::Map;
                    }
                    "save" | "refresh" | "delete" => return obj.clone(),
                    _ => {}
                }
                if let Some(md) = m {
                    if let Some(f) = md.fns.get(name) {
                        return self.call_fn(FnRef { f, owner: Owner::Model(&md.name) }, args, kwargs, sc, ln);
                    }
                }
                let mt = self.member_t(obj, name, ln, sc);
                if let T::Query(_) = mt {
                    return mt;
                }
                self.args_t(args, kwargs, sc);
                T::Unk
            }
            T::List(el) => {
                if !LIST_METHODS.contains(&name) {
                    self.report(ln, "E203", format!("a list has no '{}'", name), near_in(name, LIST_METHODS));
                }
                if ROW_ARG_METHODS.contains(&name) || name == "find" || name == "where" {
                    for a in args {
                        self.lambda_or_row(&a.e, sc, el);
                    }
                } else {
                    for a in args {
                        self.ty(&a.e, sc, None);
                    }
                }
                for (_, v) in kwargs {
                    self.ty(v, sc, None);
                }
                match name {
                    "filter" | "where" | "sort" | "take" | "skip" | "shuffle" | "unique" | "reverse" => obj.clone(),
                    "group" => T::list(T::Group(Box::new(T::Unk), Box::new(obj.clone()))),
                    "find" | "first" | "last" => (**el).clone(),
                    "count" | "sum" | "len" | "length" | "avg" => T_NUM,
                    "any" | "all" | "none" | "empty" | "contains" | "has" => T_BOOL,
                    "join" => T_TEXT,
                    "map" => T::list(T::Unk),
                    _ => T::Unk,
                }
            }
            T::EnumType(n) => {
                for a in args {
                    self.ty(&a.e, sc, None);
                }
                if name == "parse" {
                    return T::Enum(n.clone());
                }
                self.member_t(obj, name, ln, sc)
            }
            T::Enum(n) => {
                if let Some(e) = self.enums.get(n.as_str()).copied() {
                    if let Some(f) = e.fns.get(name) {
                        return self.call_fn(FnRef { f, owner: Owner::Enum(&e.name) }, args, kwargs, sc, ln);
                    }
                }
                self.member_t(obj, name, ln, sc);
                self.args_t(args, kwargs, sc);
                T::Unk
            }
            T::Paged(el) => {
                if !PAGED.contains(&name) {
                    self.report(ln, "E203", format!("a paged source has no '{}'", name), near_in(name, PAGED));
                }
                for a in args {
                    if name == "remove" {
                        self.lambda_or_row(&a.e, sc, el);
                    } else {
                        self.ty(&a.e, sc, None);
                    }
                }
                T::Unk
            }
            T::Picker => {
                let t = self.member_t(obj, name, ln, sc);
                for a in args {
                    self.ty(&a.e, sc, None);
                }
                if name == "pick" {
                    t
                } else {
                    T::Unk
                }
            }
            T::Editor | T::Config | T::AppV | T::Page(_) => {
                self.member_t(obj, name, ln, sc);
                for a in args {
                    self.ty(&a.e, sc, None);
                }
                T::Unk
            }
            _ => {
                let mt = self.member_t(obj, name, ln, sc);
                self.args_t(args, kwargs, sc);
                if mt == T::Method {
                    return if matches!(name, "matches" | "contains" | "starts" | "ends") { T_BOOL } else { T::Unk };
                }
                if let T::S(s) = obj {
                    if matches!(*s, "text" | "phone" | "email" | "url") {
                        return match name {
                            "match" | "split" | "lines" | "words" => T::list(T_TEXT),
                            "matches" | "contains" | "starts" | "ends" => T_BOOL,
                            _ => T_TEXT,
                        };
                    }
                    if *s == "file" {
                        return T::list(T::Unk);
                    }
                }
                T::Unk
            }
        }
    }

    // ------------------------------------------------------------ app calls to the API

    fn api_t(&mut self, c: &ApiCall, sc: usize) -> T {
        for s in &c.segs {
            if let ApiSeg::Expr(e) = s {
                self.ty(e, sc, None);
            }
        }
        let prog = self.prog;
        let mut found = None;
        let mut same: Vec<usize> = Vec::new();
        for (i, ep) in prog.endpoints.iter().enumerate() {
            if ep.segs.len() != c.segs.len() {
                continue;
            }
            let ok = ep.segs.iter().zip(&c.segs).all(|(a, b)| a.starts_with(':') || matches!(b, ApiSeg::Lit(x) if x == a));
            if ok {
                same.push(i);
                if ep.method == c.method {
                    found = Some(i);
                }
            }
        }
        let shown = c
            .segs
            .iter()
            .map(|s| match s {
                ApiSeg::Lit(x) => x.clone(),
                ApiSeg::Expr(_) => "{…}".to_string(),
            })
            .collect::<Vec<_>>()
            .join("/");
        let method = c.method.to_uppercase();
        let i = match found {
            Some(i) => i,
            None => {
                if !same.is_empty() {
                    let mut ms: Vec<String> = same.iter().map(|&i| prog.endpoints[i].method.to_uppercase()).collect();
                    ms.sort();
                    ms.dedup();
                    self.report(c.line, "E301", format!("no {} endpoint at {}", method, shown), Some(format!("it has {}", ms.join(", "))));
                } else {
                    let pattern =
                        c.segs.iter().map(|s| if let ApiSeg::Lit(x) = s { x.clone() } else { ":x".into() }).collect::<Vec<_>>().join("/");
                    let paths = prog.endpoints.iter().map(|e| e.segs.join("/")).collect::<Vec<_>>();
                    self.report(c.line, "E301", format!("no endpoint matches {} {}", method, shown), near_in(&pattern, paths));
                }
                self.args_t(&c.args, &c.kwargs, sc);
                return T::Unk;
            }
        };
        let ep = &prog.endpoints[i];
        let pnames: Option<Vec<&str>> = if !ep.ext || !ep.params.is_empty() { Some(ep.params.iter().map(|p| p.name.as_str()).collect()) } else { None };
        let implicit = self.implicit[i].clone();
        let path = ep.segs.join("/");
        let known = |n: &str| pnames.as_ref().map_or(true, |p| p.contains(&n)) || implicit.contains(n);
        let cands = || pnames.clone().unwrap_or_default().into_iter().map(|s| s.to_string()).chain(implicit.iter().cloned()).collect::<Vec<_>>();
        for a in &c.args {
            self.ty(&a.e, sc, None);
            if let Expr::Name(n, l) = &a.e {
                if !known(n) {
                    self.report(*l, "E302", format!("{} {} has no param '{}'", method, path, n), near_in(n, cands()));
                }
            }
        }
        for (k, v) in &c.kwargs {
            self.ty(v, sc, None);
            if !known(k) {
                self.report(v.line(), "E302", format!("{} {} has no param '{}'", method, path, k), near_in(k, cands()));
            }
        }
        let res = to_client(&self.results[i]);
        if c.paged {
            let el = match &res {
                T::Page(x) | T::List(x) => (**x).clone(),
                _ => T::Unk,
            };
            let ps = self.scope(Some(sc));
            let pt = T::Page(Box::new(el.clone()));
            for o in &c.opts {
                self.ty(o, ps, Some(&pt));
            }
            return T::Paged(Box::new(el));
        }
        if self.scopes[sc].test {
            return T::Reply(Box::new(res));
        }
        res
    }

    // ------------------------------------------------------------ statements

    fn collect_assigned(&mut self, stmts: &[Stmt], sc: usize) {
        for s in stmts {
            match s {
                Stmt::Assign(targets, _, val, _) => {
                    for t in targets {
                        if let Expr::Name(n, _) = t {
                            if !self.has_var(sc, n) && !self.is_ui_name(sc, n) {
                                self.define(sc, n, T::Unk);
                            }
                        }
                    }
                    self.collect_in_expr(val, sc);
                }
                Stmt::Expr(e) => self.collect_in_expr(e, sc),
                Stmt::For(names, _, body, _) => {
                    for n in names {
                        if !self.has_var(sc, n) {
                            self.define(sc, n, T::Unk);
                        }
                    }
                    self.collect_assigned(body, sc);
                }
                Stmt::Try(body, catches, _) => {
                    self.collect_assigned(body, sc);
                    for c in catches {
                        if let Some(v) = &c.var {
                            self.define(sc, v, T::Err);
                        }
                        self.collect_assigned(&c.body, sc);
                    }
                }
                Stmt::If(chain, els, _) => {
                    for (_, b) in chain {
                        self.collect_assigned(b, sc);
                    }
                    if let Some(b) = els {
                        self.collect_assigned(b, sc);
                    }
                }
                Stmt::Lock(_, _, _, b, _) | Stmt::Transaction(b, _) => self.collect_assigned(b, sc),
                Stmt::Check(_, s2, _) => self.collect_assigned(std::slice::from_ref(s2.as_ref()), sc),
                Stmt::Ui(u, _) => {
                    if let Some(a) = &u.act {
                        self.collect_assigned(std::slice::from_ref(a.as_ref()), sc);
                    }
                    self.collect_assigned(&u.body, sc);
                }
                _ => {}
            }
        }
    }

    fn collect_in_expr(&mut self, e: &Expr, sc: usize) {
        match e {
            Expr::Transaction(b, _) => self.collect_assigned(b, sc),
            Expr::Match(_, arms, _) => {
                for a in arms {
                    self.collect_assigned(&a.body, sc);
                }
            }
            _ => {}
        }
    }

    fn check_body(&mut self, body: &[Stmt], sc: usize, ctx: &mut BodyCtx) -> T {
        let top = self.depth == 0;
        self.depth += 1;
        let pre = self.all_names(sc);
        self.collect_assigned(body, sc);
        let mut last = T::Unk;
        for s in body {
            last = self.check_stmt(s, sc, ctx);
        }
        self.depth -= 1;
        if top {
            self.warn_unused(body, sc, &pre);
        }
        last
    }

    /// W601: a local that is assigned and never read is usually a misspelled name.
    fn warn_unused(&mut self, body: &[Stmt], sc: usize, pre: &HashSet<String>) {
        let mut assigned: Vec<(String, u32)> = Vec::new();
        let mut reads: HashSet<String> = HashSet::new();
        for s in body {
            walk_s(
                s,
                true,
                &mut |e| {
                    if let Expr::Name(n, _) = e {
                        reads.insert(n.clone());
                    }
                },
                &mut |s| {
                    if let Stmt::Assign(ts, AssignOp::Set, _, l) = s {
                        for t in ts {
                            if let Expr::Name(n, _) = t {
                                if !assigned.iter().any(|a| &a.0 == n) {
                                    assigned.push((n.clone(), *l));
                                }
                            }
                        }
                    }
                },
            );
        }
        for (name, line) in assigned {
            if reads.contains(&name) || pre.contains(&name) || name.starts_with('_') || name == "me" {
                continue;
            }
            if self.is_ui_name(sc, &name) {
                continue;
            }
            let mut cands = self.all_names(sc);
            cands.extend(self.ui_all_names(sc));
            cands.remove(&name);
            let hint = near_in(&name, &cands);
            self.report(line, "W601", format!("'{}' is assigned but never read", name), hint);
        }
    }

    fn check_stmt(&mut self, s: &Stmt, sc: usize, ctx: &mut BodyCtx) -> T {
        let prog = self.prog;
        match s {
            Stmt::Expr(e) => match e {
                Expr::Match(subj, arms, ln) => self.check_match(subj.as_deref(), arms, *ln, sc, ctx),
                Expr::Transaction(b, _) => self.check_body(b, sc, ctx),
                _ => self.ty(e, sc, None),
            },
            Stmt::Assign(targets, op, val, _) => {
                match val {
                    Expr::Transaction(b, _) => {
                        let t = self.check_body(b, sc, ctx);
                        self.set_targets(targets, t.clone(), sc);
                        return t;
                    }
                    Expr::Match(subj, arms, ln) => {
                        let t = self.check_match(subj.as_deref(), arms, *ln, sc, ctx);
                        self.set_targets(targets, t.clone(), sc);
                        return t;
                    }
                    _ => {}
                }
                self.check_assign(targets, *op, val, sc);
                T::Unk
            }
            Stmt::If(chain, els, _) => {
                for (c, b) in chain {
                    self.ty(c, sc, None);
                    self.check_body(b, sc, ctx);
                }
                if let Some(b) = els {
                    self.check_body(b, sc, ctx);
                }
                T::Unk
            }
            Stmt::For(names, it, body, _) => {
                let t = self.ty(it, sc, None);
                let el = unwrap_list(&t);
                match (&el, names.len()) {
                    (T::Group(k, v), n) if n > 1 => {
                        self.set(sc, &names[0], (**k).clone());
                        self.set(sc, &names[1], (**v).clone());
                    }
                    _ => {
                        self.set(sc, &names[0], el.clone());
                        if names.len() > 1 {
                            self.set(sc, &names[1], T_INT);
                        }
                    }
                }
                self.check_body(body, sc, ctx);
                T::Unk
            }
            Stmt::Return(exprs, cl, _) => {
                let expect = ctx.ret.clone();
                let mut ts = Vec::new();
                for x in exprs {
                    ts.push(self.ty(x, sc, expect.as_ref()));
                }
                self.check_clauses(cl, sc);
                if !ts.is_empty() {
                    ctx.returns.push(if ts.len() == 1 { ts.pop().unwrap() } else { T::Tuple(ts) });
                }
                T::Unk
            }
            Stmt::Check(c, s2, _) => {
                self.ty(c, sc, None);
                self.check_stmt(s2, sc, ctx);
                T::Unk
            }
            Stmt::Fail(_, e, cl, _) => {
                if let Some(e) = e {
                    self.ty(e, sc, None);
                }
                self.check_clauses(cl, sc);
                T::Unk
            }
            Stmt::Try(body, catches, _) => {
                self.check_body(body, sc, ctx);
                for c in catches {
                    if let Some(v) = &c.var {
                        self.define(sc, v, T::Err);
                    }
                    self.check_body(&c.body, sc, ctx);
                }
                T::Unk
            }
            Stmt::Lock(k, ttl, wait, body, _) => {
                self.ty(k, sc, None);
                for e in [ttl, wait].into_iter().flatten() {
                    self.ty(e, sc, None);
                }
                self.check_body(body, sc, ctx);
                T::Unk
            }
            Stmt::Transaction(b, _) => self.check_body(b, sc, ctx),
            Stmt::Queue(e, l) => {
                if let Expr::Call(f, args, kwargs, cl) = e {
                    if let Expr::Name(n, _) = f.as_ref() {
                        match prog.jobs.get(n.as_str()) {
                            None => {
                                let hint = near_in(n, prog.jobs.keys());
                                self.report(*cl, "E502", format!("'{}' is not a job", n), hint);
                                for a in args {
                                    self.ty(&a.e, sc, None);
                                }
                            }
                            Some(j) => self.check_args(&j.name, &j.params, false, args, kwargs, sc, *cl),
                        }
                        return T::Unk;
                    }
                }
                self.report(*l, "E104", "queue takes a job call: queue name(args)".into(), None);
                T::Unk
            }
            Stmt::Report(e, _) | Stmt::Expect(e, _) => {
                self.ty(e, sc, None);
                T::Unk
            }
            Stmt::Ui(u, _) => {
                for e in &u.exprs {
                    self.ty(e, sc, None);
                }
                if let Some(a) = &u.act {
                    self.check_stmt(a, sc, ctx);
                }
                if !u.body.is_empty() {
                    self.check_body(&u.body, sc, ctx);
                }
                T::Unk
            }
            Stmt::Invalid(..) | Stmt::Continue(_) | Stmt::Break(_) => T::Unk,
        }
    }

    fn check_assign(&mut self, targets: &[Expr], op: AssignOp, val: &Expr, sc: usize) {
        let mut tt = None;
        if targets.len() == 1 {
            if let Expr::Member(..) = &targets[0] {
                tt = Some(self.ty(&targets[0], sc, None));
            }
        }
        let ex = tt.filter(|t| self.has_vals(t));
        let v = self.ty(val, sc, ex.as_ref());
        if op == AssignOp::Set {
            self.set_targets(targets, v, sc);
        } else {
            for t in targets {
                self.ty(t, sc, None);
            }
        }
    }

    fn set_targets(&mut self, targets: &[Expr], v: T, sc: usize) {
        if targets.len() == 1 {
            match &targets[0] {
                Expr::Name(n, _) => self.set(sc, n, v),
                t => {
                    self.ty(t, sc, None);
                }
            }
            return;
        }
        let vs = match v {
            T::Tuple(x) => x,
            _ => Vec::new(),
        };
        for (i, t) in targets.iter().enumerate() {
            if let Expr::Name(n, _) = t {
                self.set(sc, n, vs.get(i).cloned().unwrap_or(T::Unk));
            }
        }
    }

    fn check_clauses(&mut self, cl: &Clauses, sc: usize) {
        if let Some(Msg::Expr(e)) = &cl.msg {
            self.ty(e, sc, None);
        }
        for e in [&cl.meta, &cl.with, &cl.data].into_iter().flatten() {
            self.ty(e, sc, None);
        }
    }

    fn check_match(&mut self, subj: Option<&Expr>, arms: &[Arm], line: u32, sc: usize, ctx: &mut BodyCtx) -> T {
        let st = subj.map(|s| self.ty(s, sc, None));
        if arms.is_empty() {
            self.report(line, "E104", "match needs its arms on indented lines below".into(), None);
        }
        let ex = st.filter(|t| self.has_vals(t));
        let mut out = T::Unk;
        for a in arms {
            for p in &a.pats {
                self.ty(p, sc, ex.as_ref());
            }
            if a.body.len() == 1 {
                if let Stmt::Expr(e) = &a.body[0] {
                    let t = match e {
                        Expr::Match(s2, arms2, l2) => self.check_match(s2.as_deref(), arms2, *l2, sc, ctx),
                        _ => {
                            let r = ctx.ret.clone();
                            self.ty(e, sc, r.as_ref())
                        }
                    };
                    if out.unk() {
                        out = t;
                    }
                    continue;
                }
            }
            self.check_body(&a.body, sc, ctx);
        }
        out
    }

    // ------------------------------------------------------------ declarations

    fn check_model(&mut self, m: &'static Model) {
        self.file = m.file;
        for f in &m.fields {
            self.file = f.file;
            let t = self.rtype(f.ty.as_ref(), Some(f.file), false);
            let target = match &f.ty {
                Some(TypeRef::List(inner)) => match inner.as_ref() {
                    TypeRef::Named(n, _) => self.models.get(n.as_str()).copied(),
                    _ => None,
                },
                _ => None,
            };
            match target {
                Some(tm) => {
                    for o in &f.order {
                        if !tm.ext && self.row_member(&T::Model(tm.name.clone()), &o.field).is_none() {
                            let cands = self.row_names(&T::Model(tm.name.clone()));
                            self.add(f.file, f.line, "E203", format!("{} has no field '{}'", tm.name, o.field), near_in(&o.field, &cands));
                        }
                    }
                }
                None => {
                    if !f.order.is_empty() {
                        self.add(f.file, f.line, "E104", "order only applies to has-many fields ([Model])".into(), None);
                    }
                }
            }
            if let Some(d) = &f.default {
                let s = self.scope(None);
                let ex = if self.has_vals(&t) { Some(t.clone()) } else { None };
                self.ty(d, s, ex.as_ref());
            }
            for x in [&f.lo, &f.hi].into_iter().flatten() {
                let s = self.scope(None);
                self.ty(x, s, None);
            }
        }
        self.file = m.file;
        let base = self.scope(None);
        self.scopes[base].row = Some(T::Model(m.name.clone()));
        self.scopes[base].self_t = Some(T::Model(m.name.clone()));
        for (i, (_, names)) in m.indexes.iter().enumerate() {
            let line = m.index_lines.get(i).copied().unwrap_or(m.line);
            for n in names {
                if self.row_member(&T::Model(m.name.clone()), n).is_none() {
                    let cands = self.row_names(&T::Model(m.name.clone()));
                    self.add(m.file, line, "E203", format!("{} has no field '{}'", m.name, n), near_in(n, &cands));
                }
            }
        }
        for (_, e) in &m.computed {
            self.ty(e, base, None);
        }
        for f in &m.client {
            self.rtype(f.ty.as_ref(), Some(f.file), true);
        }
        let mut fns: Vec<&FnDef> = m.fns.values().collect();
        fns.sort_by_key(|f| f.line);
        for f in fns {
            self.check_fn(FnRef { f, owner: Owner::Model(&m.name) }, None);
        }
        self.file = m.file;
        for p in &m.prunes {
            self.ty(p, base, None);
        }
        for (_, body) in &m.hooks {
            let s = self.scope(Some(base));
            self.define(s, "created", T_BOOL);
            let mut ctx = BodyCtx::default();
            self.check_body(body, s, &mut ctx);
        }
        let mut shapes: Vec<(&String, &OutDef)> = m.outs.iter().collect();
        shapes.sort_by(|a, b| a.0.cmp(b.0));
        for (shape, o) in shapes {
            let s = self.scope(Some(base));
            for p in &o.params {
                let t = self.param_t(p, false);
                self.define(s, &p.name, t);
            }
            self.check_out_items(&o.items, s, Some(m), Some(shape.as_str()), m.line);
        }
    }

    fn check_out_items(&mut self, items: &[OutItem], sc: usize, m: Option<&'static Model>, shape: Option<&str>, line: u32) {
        for it in items {
            match it {
                OutItem::Default => {
                    if let Some(m) = m {
                        if shape == Some("") {
                            self.report(line, "E104", "'...' (the default shape) can't be used in the default shape".into(), None);
                        } else if !m.outs.contains_key("") {
                            self.report(line, "E210", format!("{} has no default out shape for '...'", m.name), None);
                        }
                    }
                }
                OutItem::Key(_, e, _) => {
                    self.ty(e, sc, None);
                }
                OutItem::Path(e) => {
                    if !matches!(e, Expr::Name(..) | Expr::Member(..) | Expr::Pick(..) | Expr::Call(..)) {
                        self.report(e.line(), "E104", "an out item is a field path or 'key: expr'".into(), None);
                    }
                    self.ty(e, sc, None);
                }
            }
        }
    }

    fn check_fn(&mut self, r: FnRef, parent: Option<usize>) {
        self.file = r.f.file;
        let ui = matches!(r.owner, Owner::Ui);
        let sc = self.fn_scope(r, parent);
        for p in &r.f.params {
            if let Some(t) = &p.ty {
                self.rtype(Some(t), Some(r.f.file), ui);
            }
            if let Some(d) = &p.default {
                let s = self.scope(None);
                self.ty(d, s, None);
            }
        }
        let ret = r.f.ret.as_ref().map(|t| self.rtype(Some(t), Some(r.f.file), ui));
        let mut ctx = BodyCtx { ret: ret.clone(), returns: Vec::new() };
        match &r.f.body {
            FnBody::Expr(Expr::Match(s, arms, l)) => {
                self.check_match(s.as_deref(), arms, *l, sc, &mut ctx);
            }
            FnBody::Expr(e) => {
                let ex = ret.filter(|t| self.has_vals(t) || matches!(t, T::List(_)));
                self.ty(e, sc, ex.as_ref());
            }
            FnBody::Block(b) => {
                self.check_body(b, sc, &mut ctx);
            }
            FnBody::None => {}
        }
    }

    fn check_api(&mut self) {
        let prog = self.prog;
        let rates: HashSet<&str> = prog.app.rates.iter().map(|r| r.name.as_str()).collect();
        for ep in &prog.endpoints {
            if let Some(r) = &ep.rate {
                if prog.app_node.is_some() && !rates.contains(r.as_str()) {
                    let hint = near_in(r, rates.iter()).or_else(|| Some("declare it in app: rate name N/min".into()));
                    self.add(ep.file, ep.rate_line, "E305", format!("unknown rate '{}'", r), hint);
                }
            }
        }
        for (i, ep) in prog.endpoints.iter().enumerate() {
            if ep.ext {
                continue;
            }
            self.file = ep.file;
            let sc = self.scope(None);
            for s in &ep.segs {
                if let Some(name) = s.strip_prefix(':') {
                    if ep.params.iter().any(|p| p.name == name) {
                        continue;
                    }
                    let t = match prog.models.iter().find(|m| snake(&m.name) == name) {
                        Some(m) if m.ext => T::XModel(m.name.clone()),
                        Some(m) => T::Model(m.name.clone()),
                        None => T_TEXT,
                    };
                    self.define(sc, name, t);
                }
            }
            for p in &ep.params {
                let t = match &p.ty {
                    Some(ty) => self.rtype(Some(ty), Some(ep.file), false),
                    None => p.default.as_ref().map(lit_guess).unwrap_or(T::Unk),
                };
                self.define(sc, &p.name, t.clone());
                for (rule, arg) in &p.rules {
                    if rule == "unique" && !self.models.contains_key(arg.as_str()) {
                        let hint = near_in(arg, self.models.keys().map(|s| s.to_string()).collect::<Vec<_>>());
                        self.add(ep.file, p.line, "E201", format!("unknown model '{}'", arg), hint);
                    }
                    if rule == "different" && !ep.params.iter().any(|x| &x.name == arg) {
                        let hint = near_in(arg, ep.params.iter().map(|x| x.name.as_str()));
                        self.add(ep.file, p.line, "E206", format!("no param '{}' to compare with", arg), hint);
                    }
                }
                if let Some(w) = &p.where_ {
                    let base = self.scope(None);
                    let row = if matches!(t, T::Model(_)) { t.clone() } else { T::Unk };
                    let rs = self.row_scope(base, row);
                    self.ty(w, rs, None);
                }
                if let Some(d) = &p.default {
                    let s = self.scope(None);
                    let ex = if self.has_vals(&t) { Some(t.clone()) } else { None };
                    self.ty(d, s, ex.as_ref());
                }
                for x in [&p.lo, &p.hi].into_iter().flatten() {
                    self.ty(x, sc, None);
                }
            }
            let mut implicit = HashSet::new();
            if uses_member(&ep.body, &["page"]) {
                implicit.insert("page".to_string());
                implicit.insert("per_page".to_string());
            }
            if uses_member(&ep.body, &["cursor"]) {
                implicit.insert("cursor".to_string());
            }
            for p in &ep.params {
                if p.confirmed {
                    implicit.insert(format!("{}_confirmation", p.name));
                }
            }
            self.implicit[i] = implicit;
            let mut ctx = BodyCtx::default();
            let last = self.check_body(&ep.body, sc, &mut ctx);
            let rets: Vec<T> = ctx.returns.into_iter().filter(|t| !t.unk()).collect();
            self.results[i] = rets.into_iter().next().unwrap_or(last);
        }
    }

    fn check_jobs(&mut self) {
        let prog = self.prog;
        let mut jobs: Vec<&Job> = prog.jobs.values().collect();
        jobs.sort_by_key(|j| (j.file, j.line));
        for j in jobs {
            self.file = j.file;
            let sc = self.scope(None);
            for p in &j.params {
                let t = self.param_t(p, false);
                self.define(sc, &p.name, t);
                self.rtype(p.ty.as_ref(), Some(j.file), false);
            }
            let mut ctx = BodyCtx::default();
            self.check_body(&j.body, sc, &mut ctx);
            if !j.on_fail.is_empty() {
                let fs = self.scope(Some(sc));
                self.define(fs, "error", T::Err);
                self.check_body(&j.on_fail, fs, &mut ctx);
            }
        }
        for e in &prog.everys {
            self.file = e.file;
            let sc = self.scope(None);
            let mut ctx = BodyCtx::default();
            self.check_body(&e.body, sc, &mut ctx);
        }
    }

    fn check_app(&mut self) {
        let a = match &self.prog.app_node {
            Some(a) => a,
            None => return,
        };
        self.file = a.file;
        for k in &a.kids {
            match k.toks[0].v.as_str() {
                "targets" => {
                    for t in &k.toks[1..] {
                        if t.k == TK::Name && !TARGETS.contains(&t.v.as_str()) {
                            self.add(k.file, t.line, "E105", format!("unknown target '{}'", t.v), near_in(&t.v, TARGETS));
                        }
                    }
                }
                "db" => {
                    if let Some(t) = k.toks.get(1) {
                        if !matches!(t.v.as_str(), "sqlite" | "postgres" | "mysql") {
                            self.add(k.file, k.line, "E105", format!("unknown db '{}'", t.v), Some("db: sqlite | postgres | mysql".into()));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn check_auth(&mut self) {
        let a = match &self.prog.auth_node {
            Some(a) => a,
            None => return,
        };
        self.file = a.file;
        let user = self.auth_user();
        for k in &a.kids {
            let w = k.toks[0].v.as_str();
            match w {
                "user" => {
                    let ok = k.toks.get(1).map_or(false, |t| self.models.contains_key(t.v.as_str()));
                    if !ok {
                        let got = k.toks.get(1).map(|t| t.v.clone()).unwrap_or_default();
                        let hint = near_in(&got, self.models.keys().map(|s| s.to_string()).collect::<Vec<_>>());
                        self.add(k.file, k.line, "E201", "auth user must be a model".into(), hint);
                    }
                }
                "login" | "active" => {
                    let um = match user.and_then(|u| self.models.get(u).copied()) {
                        Some(m) => m,
                        None => continue,
                    };
                    if w == "active" && k.toks.len() > 2 {
                        let mut p = P::new(&k.toks[1..], k.line);
                        if let Ok(e) = p.expr(0) {
                            let base = self.scope(None);
                            let rs = self.row_scope(base, T::Model(um.name.clone()));
                            self.ty(&e, rs, None);
                        }
                        continue;
                    }
                    for t in &k.toks[1..] {
                        if t.k == TK::Name && um.field(&t.v).is_none() {
                            let hint = near_in(&t.v, um.fields.iter().map(|f| f.name.as_str()));
                            self.add(k.file, t.line, "E203", format!("{} has no field '{}'", um.name, t.v), hint);
                        }
                    }
                }
                "admin" | "token" => {
                    let mut p = P::new(&k.toks[1..], k.line);
                    if let Ok(e) = p.expr(0) {
                        let base = self.scope(None);
                        let s = match (w, user) {
                            ("admin", Some(u)) => self.row_scope(base, T::Model(u.to_string())),
                            ("admin", None) => continue,
                            _ => base,
                        };
                        self.ty(&e, s, None);
                    }
                }
                _ => {}
            }
        }
    }

    fn check_config(&mut self) {
        let prog = self.prog;
        for (i, (_, e)) in prog.config.iter().enumerate() {
            self.file = prog.config_files.get(i).copied().unwrap_or(0);
            let s = self.scope(None);
            self.ty(e, s, None);
        }
    }

    // ------------------------------------------------------------ admin

    fn admin_scope(&mut self, m: &'static Model) -> usize {
        let sc = self.scope(None);
        self.scopes[sc].model = Some(m.name.as_str());
        self.define(sc, "creating", T_BOOL);
        self.define(sc, "editing", T_BOOL);
        sc
    }

    fn form_scope(&mut self, m: &'static Model) -> usize {
        let a = self.admin_scope(m);
        let s = self.scope(Some(a));
        self.scopes[s].row = Some(T::Model(m.name.clone()));
        s
    }

    fn fields_and_computed(m: &Model) -> Vec<String> {
        m.fields.iter().map(|f| f.name.clone()).chain(m.computed.iter().map(|c| c.0.clone())).collect()
    }

    fn check_admin(&mut self, n: &'static Node) {
        self.file = n.file;
        let r: R<()> = (|| {
            let mut p = P::new(&n.toks, n.line);
            p.next()?;
            if p.is_op("/") {
                p.next()?;
                while !p.eof() && !p.peek().unwrap().sp {
                    p.next()?;
                }
            }
            while !p.eof() {
                let w = p.expect_name()?;
                match w.v.as_str() {
                    "brand" => {
                        let e = p.expr(2)?;
                        let s = self.scope(None);
                        self.ty(&e, s, None);
                    }
                    "color" | "font" | "login" => {
                        p.expect_name()?;
                    }
                    "collapsible" => {}
                    _ => self.add(n.file, w.line, "E403", format!("unknown admin option '{}'", w.v), near_in(&w.v, ADMIN_OPTS)),
                }
            }
            Ok(())
        })();
        if let Err(e) = r {
            self.perr(n.file, e);
        }
        for g in &n.kids {
            if !g.toks[0].is_name("group") {
                self.add(g.file, g.line, "E403", "admin lines are 'group \"Name\"' blocks".into(), None);
                continue;
            }
            for r in &g.kids {
                self.check_resource(r, None);
            }
        }
    }

    fn check_resource(&mut self, r: &'static Node, rel: Option<&'static Model>) {
        self.file = r.file;
        let mut model: Option<&'static Model> = None;
        let res: R<()> = (|| {
            let mut p = P::new(&r.toks, r.line);
            let m = match rel {
                Some(m) => {
                    p.next()?;
                    p.next()?;
                    m
                }
                None => {
                    let mt = p.expect_name()?;
                    match self.models.get(mt.v.as_str()).copied() {
                        Some(m) if !m.ext => m,
                        _ => {
                            let hint = near_in(&mt.v, self.models.keys().map(|s| s.to_string()).collect::<Vec<_>>());
                            self.add(r.file, r.line, "E401", format!("unknown model '{}'", mt.v), hint);
                            return Ok(());
                        }
                    }
                }
            };
            model = Some(m);
            let mut strs = 0;
            while p.peek().map_or(false, |t| t.k == TK::Str) {
                p.next()?;
                strs += 1;
            }
            if strs != 2 {
                self.add(r.file, r.line, "E104", "a resource line is: Model \"singular\" \"plural\" [options]".into(), None);
            }
            while !p.eof() {
                let w = p.expect_name()?;
                if !RES_OPTS.contains(&w.v.as_str()) {
                    self.add(r.file, w.line, "E403", format!("unknown resource option '{}'", w.v), near_in(&w.v, RES_OPTS));
                    continue;
                }
                if w.v == "icon" {
                    parse_word(&mut p)?;
                } else {
                    let f = p.expect_name()?;
                    if m.field(&f.v).is_none() && !AUTO.contains(&f.v.as_str()) && m.computed(&f.v).is_none() {
                        let hint = near_in(&f.v, Ck::fields_and_computed(m));
                        self.add(r.file, f.line, "E402", format!("{} has no field '{}'", m.name, f.v), hint);
                    }
                    if w.v == "order" && (p.is_name("desc") || p.is_name("asc")) {
                        p.next()?;
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            self.perr(r.file, e);
            return;
        }
        let m = match model {
            Some(m) => m,
            None => return,
        };
        for part in &r.kids {
            self.file = part.file;
            let w = part.toks[0].v.as_str();
            match w {
                "form" => self.check_form(part, m),
                "table" => {
                    for line in &part.kids {
                        self.check_table_line(line, m);
                    }
                }
                "filters" => {
                    for t in &part.toks[1..] {
                        if t.k == TK::Name && m.field(&t.v).is_none() && m.computed(&t.v).is_none() {
                            let hint = near_in(&t.v, Ck::fields_and_computed(m));
                            self.add(part.file, t.line, "E402", format!("{} has no field '{}' to filter by", m.name, t.v), hint);
                        }
                    }
                }
                "delete" => self.check_opts_line(part, m, &["bulk"], &["warn"], &["hidden"]),
                "bulk" => {
                    let res: R<()> = (|| {
                        let mut p = P::new(&part.toks, part.line);
                        p.next()?;
                        p.expect_name()?;
                        if p.peek().map_or(true, |t| t.k != TK::Str) {
                            return p.err("bulk takes a name and a \"Label\"");
                        }
                        p.next()?;
                        while !p.eof() {
                            let w2 = p.expect_name()?;
                            if w2.v == "icon" {
                                parse_word(&mut p)?;
                            } else if w2.v == "confirm" {
                                if p.peek().map_or(true, |t| t.k != TK::Str) {
                                    return p.err("confirm takes \"text\"");
                                }
                                p.next()?;
                            } else if !COLOR_WORDS.contains(&w2.v.as_str()) {
                                self.add(part.file, w2.line, "E403", format!("unknown bulk option '{}'", w2.v), None);
                            }
                        }
                        Ok(())
                    })();
                    if let Err(e) = res {
                        self.perr(part.file, e);
                    }
                    let sc = self.admin_scope(m);
                    let body = self.block(&part.kids, part.file);
                    let mut ctx = BodyCtx::default();
                    self.check_body(&body, sc, &mut ctx);
                }
                "relation" => {
                    let name = part.toks.get(1).map(|t| t.v.as_str()).unwrap_or("");
                    let target = m.field(name).and_then(|f| match &f.ty {
                        Some(TypeRef::List(inner)) => match inner.as_ref() {
                            TypeRef::Named(t, _) => self.models.get(t.as_str()).copied(),
                            _ => None,
                        },
                        _ => None,
                    });
                    match target {
                        Some(t) => self.check_resource(part, Some(t)),
                        None => {
                            let many: Vec<&str> =
                                m.fields.iter().filter(|f| matches!(f.ty, Some(TypeRef::List(_)))).map(|f| f.name.as_str()).collect();
                            self.add(part.file, part.line, "E404", format!("{} has no has-many relation '{}'", m.name, name), near_in(name, many));
                        }
                    }
                }
                "on" => {
                    let sc = self.admin_scope(m);
                    let body = self.block(&part.kids, part.file);
                    let mut ctx = BodyCtx::default();
                    self.check_body(&body, sc, &mut ctx);
                }
                _ => {
                    self.add(part.file, part.line, "E403", format!("unknown resource part '{}'", w), near_in(w, RES_PARTS));
                }
            }
        }
    }

    fn check_form(&mut self, part: &'static Node, m: &'static Model) {
        let res: R<()> = (|| {
            let mut p = P::new(&part.toks, part.line);
            p.next()?;
            while !p.eof() {
                let w = p.expect_name()?;
                if w.v != "cols" {
                    self.add(part.file, w.line, "E403", format!("unknown form option '{}'", w.v), Some("form cols N".into()));
                } else {
                    p.next()?;
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            self.perr(part.file, e);
        }
        for line in &part.kids {
            if line.toks[0].is_name("section") {
                let res: R<()> = (|| {
                    let mut sp = P::new(&line.toks, line.line);
                    sp.next()?;
                    if sp.peek().map_or(true, |t| t.k != TK::Str) {
                        return sp.err("section takes a \"Title\"");
                    }
                    sp.next()?;
                    while !sp.eof() {
                        let w = sp.expect_name()?;
                        if w.v == "cols" {
                            sp.next()?;
                        } else if w.v == "if" {
                            let e = sp.expr(0)?;
                            let s = self.form_scope(m);
                            self.ty(&e, s, None);
                        } else {
                            self.add(line.file, w.line, "E403", format!("unknown section option '{}'", w.v), Some("cols N, if cond".into()));
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = res {
                    self.perr(line.file, e);
                }
                for fl in &line.kids {
                    self.check_form_line(fl, m);
                }
            } else {
                self.check_form_line(line, m);
            }
        }
    }

    fn check_form_line(&mut self, line: &'static Node, m: &'static Model) {
        self.file = line.file;
        let res: R<()> = (|| {
            let mut p = P::new(&line.toks, line.line);
            let f = p.expect_name()?;
            if m.field(&f.v).is_none() {
                let hint = near_in(&f.v, m.fields.iter().map(|x| x.name.as_str()));
                self.add(line.file, f.line, "E402", format!("{} has no field '{}'", m.name, f.v), hint);
            }
            let sc = self.form_scope(m);
            while !p.eof() {
                if p.peek().map_or(false, |t| t.k == TK::Str) {
                    p.next()?;
                    continue;
                }
                let w = p.expect_name()?;
                match w.v.as_str() {
                    "required" | "disabled" | "hidden" => {
                        if p.is_name("if") {
                            p.next()?;
                            let e = p.expr(0)?;
                            self.ty(&e, sc, None);
                        }
                    }
                    "reset" => {
                        let r = p.expect_name()?;
                        if m.field(&r.v).is_none() {
                            let hint = near_in(&r.v, m.fields.iter().map(|x| x.name.as_str()));
                            self.add(line.file, r.line, "E402", format!("{} has no field '{}'", m.name, r.v), hint);
                        }
                    }
                    "options" | "help" | "default" => {
                        let e = p.expr(0)?;
                        self.ty(&e, sc, None);
                    }
                    "placeholder" => {
                        if p.peek().map_or(true, |t| t.k != TK::Str) {
                            return p.err("placeholder takes \"text\"");
                        }
                        p.next()?;
                    }
                    "rows" | "cols" | "max" => {
                        p.next()?;
                    }
                    "dir" => {
                        parse_word(&mut p)?;
                    }
                    x if FORM_FLAGS.contains(&x) => {}
                    x => {
                        let hint = near_in(x, FORM_FLAGS.iter().chain(FORM_ARGS.iter()));
                        self.add(line.file, w.line, "E403", format!("unknown form option '{}'", x), hint);
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            self.perr(line.file, e);
        }
    }

    fn check_table_line(&mut self, line: &'static Node, m: &'static Model) {
        self.file = line.file;
        let fs = self.form_scope(m);
        let sc = self.scope(Some(fs));
        self.scopes[sc].table = true;
        let res: R<()> = (|| {
            let mut p = P::new(&line.toks, line.line);
            if p.is_any_name() && p.is_op_at(":", 1) {
                p.next()?;
                p.next()?;
                let e = p.expr(0)?;
                self.ty(&e, sc, None);
            } else {
                let e = p.unary()?;
                self.ty(&e, sc, None);
            }
            while !p.eof() {
                if p.peek().map_or(false, |t| t.k == TK::Str) {
                    p.next()?;
                    continue;
                }
                let w = p.expect_name()?;
                match w.v.as_str() {
                    "disabled" => {
                        if p.is_name("if") {
                            p.next()?;
                            let e = p.expr(0)?;
                            self.ty(&e, sc, None);
                        }
                    }
                    "color" => {
                        if !p.is_op("(") {
                            return p.err("color takes (expr)");
                        }
                        let e = p.primary()?;
                        self.ty(&e, sc, None);
                    }
                    "date" | "empty" => {
                        if p.peek().map_or(true, |t| t.k != TK::Str) {
                            return p.err(&format!("{} takes \"text\"", w.v));
                        }
                        p.next()?;
                    }
                    "limit" => {
                        p.next()?;
                    }
                    x if TABLE_FLAGS.contains(&x) => {}
                    x => {
                        let hint = near_in(x, TABLE_FLAGS.iter().chain(TABLE_ARGS.iter()));
                        self.add(line.file, w.line, "E403", format!("unknown table option '{}'", x), hint);
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            self.perr(line.file, e);
            return;
        }
        for k in &line.kids {
            if k.toks[0].is_name("on") {
                let s = self.admin_scope(m);
                let body = self.block(&k.kids, k.file);
                let mut ctx = BodyCtx::default();
                self.check_body(&body, s, &mut ctx);
            }
        }
    }

    fn check_opts_line(&mut self, line: &'static Node, m: &'static Model, flags: &[&str], args: &[&str], conds: &[&str]) {
        let sc = self.form_scope(m);
        let res: R<()> = (|| {
            let mut p = P::new(&line.toks, line.line);
            p.next()?;
            while !p.eof() {
                let w = p.expect_name()?;
                let v = w.v.as_str();
                if flags.contains(&v) {
                    continue;
                }
                if args.contains(&v) {
                    if p.peek().map_or(true, |t| t.k != TK::Str) {
                        return p.err(&format!("{} takes \"text\"", v));
                    }
                    p.next()?;
                } else if conds.contains(&v) {
                    if !p.is_name("if") {
                        return p.err(&format!("expected '{} if cond'", v));
                    }
                    p.next()?;
                    let e = p.expr(0)?;
                    self.ty(&e, sc, None);
                } else {
                    let hint = near_in(v, flags.iter().chain(args.iter()).chain(conds.iter()));
                    self.add(line.file, w.line, "E403", format!("unknown option '{}'", v), hint);
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            self.perr(line.file, e);
        }
    }

    // ------------------------------------------------------------ apps

    fn check_ui(&mut self, ui: &'static UiDef, parent_link: Option<usize>, parent_sc: Option<usize>) {
        let link = self.links.len();
        self.links.push(UiLink { def: ui, parent: parent_link });
        self.file = ui.file;
        let sc = self.scope(parent_sc);
        self.scopes[sc].ui = Some(link);
        for p in &ui.params {
            if let Some(t) = &p.ty {
                self.rtype(Some(t), Some(ui.file), true);
            }
        }
        for st in &ui.states {
            let ex = st.ty.as_ref().map(|t| self.rtype(Some(t), Some(ui.file), true));
            let ex = ex.filter(|t| self.has_vals(t));
            self.ty(&st.init, sc, ex.as_ref());
        }
        for (_, e, _) in &ui.derived {
            self.ty(e, sc, None);
        }
        for f in &ui.fns {
            self.file = f.file;
            let fs = self.scope(Some(sc));
            for p in &f.params {
                if let Some(t) = &p.ty {
                    self.rtype(Some(t), Some(f.file), true);
                }
                let pt = self.param_t(p, true);
                self.define(fs, &p.name, pt);
            }
            let mut ctx = BodyCtx::default();
            match &f.body {
                FnBody::Block(b) => {
                    self.check_body(b, fs, &mut ctx);
                }
                FnBody::Expr(e) => {
                    self.ty(e, fs, None);
                }
                FnBody::None => {}
            }
        }
        for c in &ui.comps {
            self.check_ui(c, Some(link), Some(sc));
        }
        self.file = ui.file;
        for v in &ui.views {
            self.check_view(v, sc);
        }
    }

    fn check_view(&mut self, n: &'static Node, sc: usize) {
        self.file = n.file;
        let prog = self.prog;
        let t = &n.toks[0];
        if t.is_name("on") {
            match parse_stmt(&n.toks, n.line) {
                Ok(st) => {
                    let mut ctx = BodyCtx::default();
                    self.check_stmt(&st, sc, &mut ctx);
                    if !n.kids.is_empty() {
                        let body = self.block(&n.kids, n.file);
                        self.check_body(&body, sc, &mut ctx);
                    }
                }
                Err(e) => self.perr(n.file, e),
            }
            return;
        }
        let mut child = sc;
        let res: R<bool> = (|| {
            let mut p = P::new(&n.toks, n.line);
            if let Some((_, kind)) = ELEMENTS.iter().find(|e| t.k == TK::Name && e.0 == t.v) {
                p.next()?;
                match *kind {
                    "expr" => {
                        let e = p.expr(2)?;
                        self.ty(&e, sc, None);
                    }
                    "word" => {
                        if p.is_op("(") {
                            let e = p.primary()?;
                            self.ty(&e, sc, None);
                        } else {
                            parse_word(&mut p)?;
                        }
                    }
                    "list" => {
                        let e = p.expr(2)?;
                        let src = self.ty(&e, sc, None);
                        if !p.is_name("as") {
                            return p.err("list takes 'source as name'");
                        }
                        p.next()?;
                        let v = p.expect_name()?.v.clone();
                        let cs = self.scope(Some(sc));
                        let el = if matches!(src, T::Paged(_) | T::List(_) | T::Page(_)) { unwrap_list(&src) } else { T::Unk };
                        self.define(cs, &v, el);
                        child = cs;
                    }
                    "for" => {
                        let v = p.expect_name()?.v.clone();
                        let mut v2 = None;
                        if p.is_op(",") {
                            p.next()?;
                            v2 = Some(p.expect_name()?.v.clone());
                        }
                        if !p.is_name("in") {
                            return p.err("expected 'in'");
                        }
                        p.next()?;
                        let e = p.expr(2)?;
                        let src = self.ty(&e, sc, None);
                        let cs = self.scope(Some(sc));
                        self.define(cs, &v, unwrap_list(&src));
                        if let Some(v2) = v2 {
                            self.define(cs, &v2, T_INT);
                        }
                        child = cs;
                    }
                    "input" => {
                        let nm = p.expect_name()?;
                        self.resolve_name(&nm.v, nm.line, sc, None);
                    }
                    "seg" => {
                        let nm = p.expect_name()?;
                        let st = self.resolve_name(&nm.v, nm.line, sc, None);
                        let vals = self.enum_vals(&st);
                        while p.is_any_name() && p.peek_at(1).map_or(false, |x| x.k == TK::Str) {
                            let w = p.next()?;
                            p.next()?;
                            if let Some(vs) = &vals {
                                if !vs.contains(&w.v) {
                                    let hint = near_in(&w.v, vs);
                                    self.report(w.line, "E205", format!("'{}' is not a value of {}", w.v, type_name(&st)), hint);
                                }
                            }
                        }
                    }
                    "optnum" => {
                        if p.peek().map_or(false, |x| x.k == TK::Num) {
                            p.next()?;
                        }
                    }
                    "empty" => {
                        parse_word(&mut p)?;
                        let mut cnt = 0;
                        while p.peek().map_or(false, |x| x.k == TK::Str) || p.is_op("(") {
                            let e = p.primary()?;
                            self.ty(&e, sc, None);
                            cnt += 1;
                        }
                        if cnt == 0 {
                            return p.err("empty takes an icon and a \"title\"");
                        }
                    }
                    _ => {}
                }
            } else if t.k == TK::Name && t.v.chars().next().map_or(false, |c| c.is_ascii_uppercase()) {
                let e = p.unary()?;
                let args = match &e {
                    Expr::Call(_, args, _, _) => args,
                    _ => return p.err(&format!("a component is used as {}(args)", t.v)),
                };
                if !(prog.ui_names.contains(&t.v) || prog.xcomps.contains_key(&t.v) || self.comp_in_scope(sc, &t.v)) {
                    let names = prog.ui_names.iter().cloned().chain(prog.xcomps.keys().cloned()).collect::<Vec<_>>();
                    self.report(t.line, "E310", format!("unknown component '{}'", t.v), near_in(&t.v, names));
                    for a in args {
                        self.ty(&a.e, sc, None);
                    }
                } else {
                    self.ty(&e, sc, None);
                }
            } else {
                let names: Vec<&str> = ELEMENTS.iter().map(|e| e.0).collect();
                let shown = if t.k == TK::Str { "text".to_string() } else { t.v.clone() };
                let hint = near_in(&shown, &names).or_else(|| Some(format!("elements: {}", names.join(" "))));
                self.report(t.line, "E310", format!("unknown element '{}'", shown), hint);
                return Ok(false);
            }
            self.check_mods(&mut p, n, sc)?;
            Ok(true)
        })();
        match res {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                self.perr(n.file, e);
                return;
            }
        }
        for k in &n.kids {
            self.check_view(k, child);
        }
    }

    fn check_mods(&mut self, p: &mut P, n: &'static Node, sc: usize) -> R<()> {
        let prog = self.prog;
        while !p.eof() {
            let t = p.peek().unwrap();
            if t.is_op("->") {
                p.next()?;
                let rest = p.rest();
                let st = parse_stmt(rest, n.line)?;
                let mut ctx = BodyCtx::default();
                self.check_stmt(&st, sc, &mut ctx);
                return Ok(());
            }
            if t.k == TK::Num || t.k == TK::Pct {
                p.next()?;
                continue;
            }
            if t.k == TK::Name {
                let w = t.v.as_str();
                if w == "if" {
                    p.next()?;
                    let e = p.expr(0)?;
                    self.ty(&e, sc, None);
                    continue;
                }
                if MOD_FLAGS.contains(&w) || UI_COLORS.contains(&w) || prog.colors.contains(w) {
                    p.next()?;
                    continue;
                }
                if MOD_ARGS.contains(&w) {
                    p.next()?;
                    if p.is_op("(") && !p.peek().unwrap().sp {
                        p.next()?;
                        let (args, _) = p.args(")")?;
                        for a in &args {
                            self.ty(&a.e, sc, None);
                        }
                    } else if w == "lines" {
                        p.expr(8)?;
                    } else if w == "bg" {
                        p.expect_name()?;
                    } else if w == "avatar" {
                        let e = p.expr(2)?;
                        self.ty(&e, sc, None);
                    } else {
                        let e = p.primary()?;
                        self.ty(&e, sc, None);
                    }
                    continue;
                }
                let cands = MOD_FLAGS.iter().chain(MOD_ARGS.iter()).chain(UI_COLORS.iter()).map(|s| s.to_string()).chain(prog.colors.iter().cloned());
                let hint = near_in(w, cands.collect::<Vec<_>>());
                self.report(t.line, "E311", format!("unknown modifier '{}'", w), hint);
                p.next()?;
                continue;
            }
            return p.err(&format!("unexpected '{}'", if t.k == TK::Str { "text" } else { t.v.as_str() }));
        }
        Ok(())
    }
}
