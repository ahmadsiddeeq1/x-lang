// Collects the declarations of a program from its files and resolves field kinds.

use crate::ast::*;
use crate::lexer::{read_tree, Diag, Node, StrPart, Tok, TK};
use crate::parser::*;
use std::collections::{HashMap, HashSet};

pub const TOP: [&str; 19] = [
    "app", "auth", "config", "const", "enum", "type", "model", "extern", "fn", "api", "job", "every", "admin",
    "screen", "sheet", "component", "messages", "test", "native",
];

#[derive(Debug, Default)]
pub struct Program {
    /// The app's time zone, with its daylight saving rules.
    pub zone: crate::tz::Zone,
    pub files: Vec<String>,
    pub sources: Vec<(String, String)>,
    pub app: App,
    pub auth: Option<Auth>,
    pub config: Vec<(String, Expr)>,
    pub consts: HashMap<String, Expr>,
    pub enums: Vec<EnumDef>,
    pub types: HashMap<String, Vec<Field>>,
    pub models: Vec<Model>,
    pub fns: HashMap<String, FnDef>,
    pub extern_models: HashSet<String>,
    pub extern_types: HashSet<String>,
    pub extern_fns: HashSet<String>,
    pub jobs: HashMap<String, Job>,
    pub everys: Vec<Every>,
    pub endpoints: Vec<Endpoint>,
    pub messages: Vec<(String, HashMap<String, Vec<StrSeg>>)>,
    pub tests: Vec<Test>,
    pub ui_names: HashSet<String>,
    pub has_admin: bool,
    /// Screens, sheets and components, for the checks.
    pub uis: Vec<UiDef>,
    /// The `admin` blocks as written, for the checks.
    pub admins: Vec<Node>,
    /// The `admin` blocks read, for the admin panel.
    pub admin_defs: Vec<crate::admin::AdminDef>,
    /// `extern component Name(params)`.
    pub xcomps: HashMap<String, Vec<Field>>,
    /// `extern fn` and `native ... fn` declarations.
    pub xfns: HashMap<String, FnDef>,
    /// The code of `native <language> fn` blocks: fn name → one per language.
    pub natives: HashMap<String, Vec<Native>>,
    /// Extern fns that a helper program implements: fn name → the helper's command.
    pub extern_runs: HashMap<String, String>,
    /// Color names from `app colors`.
    pub colors: HashSet<String>,
    /// The colors of `app colors`, in order: name and `#hex` value.
    pub color_values: Vec<(String, String)>,
    pub app_node: Option<Node>,
    pub auth_node: Option<Node>,
    /// The file of each `config` entry.
    pub config_files: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct Native {
    /// js, kotlin, swift or c.
    pub lang: String,
    pub code: String,
    pub file: usize,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub struct UiState {
    pub name: String,
    pub ty: Option<TypeRef>,
    pub init: Expr,
    pub line: u32,
}

/// A screen, sheet or component: its state, derived values, fns, inner components and view lines.
#[derive(Debug, Clone)]
pub struct UiDef {
    pub kind: String,
    pub name: String,
    pub params: Vec<Field>,
    pub states: Vec<UiState>,
    pub derived: Vec<(String, Expr, u32)>,
    pub fns: Vec<FnDef>,
    pub comps: Vec<UiDef>,
    pub views: Vec<Node>,
    /// A screen's `route "/path"`.
    pub route: Option<String>,
    /// A sheet's `height 74%`.
    pub height: Option<String>,
    pub line: u32,
    pub file: usize,
}

impl Program {
    pub fn model(&self, n: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.name == n)
    }
    pub fn enum_def(&self, n: &str) -> Option<&EnumDef> {
        self.enums.iter().find(|e| e.name == n)
    }
    /// Enums that have a value with this name.
    pub fn enums_with_value(&self, v: &str) -> Vec<&EnumDef> {
        self.enums.iter().filter(|e| e.has(v)).collect()
    }
}

pub fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub fn pascal(name: &str) -> String {
    name.split('_')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut c = s.chars();
            match c.next() {
                Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

pub fn plural(word: &str) -> String {
    let w = word.to_string();
    if w.ends_with('y') && !w.ends_with("ay") && !w.ends_with("ey") && !w.ends_with("oy") && !w.ends_with("uy") {
        return format!("{}ies", &w[..w.len() - 1]);
    }
    if w.ends_with('s') || w.ends_with('x') || w.ends_with('z') || w.ends_with("ch") || w.ends_with("sh") {
        return format!("{}es", w);
    }
    format!("{}s", w)
}

pub fn table_name(model: &str) -> String {
    let s = snake(model);
    match s.rfind('_') {
        Some(i) => format!("{}_{}", &s[..i], plural(&s[i + 1..])),
        None => plural(&s),
    }
}

struct Collector<'a> {
    prog: Program,
    diags: &'a mut Vec<Diag>,
    endpoint_keys: HashSet<String>,
}

impl<'a> Collector<'a> {
    fn file(&self, f: usize) -> String {
        self.prog.files.get(f).cloned().unwrap_or_default()
    }
    fn err(&mut self, file: usize, line: u32, code: &'static str, msg: impl Into<String>, hint: Option<String>) {
        let f = self.file(file);
        if self.diags.iter().any(|d| d.file == f && d.line == line && d.code == code) {
            return;
        }
        self.diags.push(Diag { file: f, line, code, msg: msg.into(), hint });
    }
    fn perr(&mut self, file: usize, e: PErr) {
        self.err(file, e.line, "E104", e.msg, None);
    }
    fn block(&mut self, nodes: &[Node], file: usize) -> Vec<Stmt> {
        let mut errs = Vec::new();
        let b = build_block(nodes, &mut errs);
        for e in errs {
            self.perr(file, e);
        }
        b
    }

    fn top(&mut self, n: &Node) {
        let t0 = &n.toks[0];
        if t0.k != TK::Name || !TOP.contains(&t0.v.as_str()) {
            let hint = near(&t0.v, &TOP).or_else(|| Some(format!("top-level blocks: {}", TOP.join(" "))));
            self.err(n.file, n.line, "E102", format!("'{}' does not start a block", t0.v), hint);
            return;
        }
        let r = match t0.v.as_str() {
            "app" => self.app(n),
            "auth" => self.auth(n),
            "config" => self.config(n),
            "const" => self.const_(n),
            "enum" => self.enum_(n),
            "type" => self.type_(n),
            "model" => self.model(n, &n.toks[1..], false).map(|_| ()),
            "extern" => self.extern_(n),
            "fn" => {
                let mut p = P::new(&n.toks, n.line);
                p.next().ok();
                match self.fn_head(n, &mut p, false) {
                    Ok(f) => {
                        if self.prog.fns.contains_key(&f.name) {
                            self.err(n.file, n.line, "E202", format!("fn '{}' is declared twice", f.name), None);
                        }
                        self.prog.fns.insert(f.name.clone(), f);
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
            "api" => self.api(n, false),
            "job" => self.job(n),
            "every" => self.every(n),
            "admin" => {
                self.prog.has_admin = true;
                self.prog.admins.push(n.clone());
                Ok(())
            }
            "screen" | "sheet" | "component" => self.ui(n),
            "messages" => self.messages(n),
            "test" => self.test(n),
            "native" => self.native(n),
            _ => Ok(()),
        };
        if let Err(e) = r {
            self.perr(n.file, e);
        }
    }

    /// `native js fn name(params) -> type` with its code in a `"""` block below.
    fn native(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        let lang = p.expect_name()?.v.clone();
        if !p.is_name("fn") {
            return Ok(());
        }
        p.next()?;
        let f = self.fn_head(n, &mut p, true)?;
        let code = n
            .kids
            .iter()
            .find_map(|k| k.toks.first().filter(|t| t.k == TK::Str).map(|t| t.parts.iter().map(|x| if let StrPart::Lit(s) = x { s.as_str() } else { "" }).collect::<String>()))
            .unwrap_or_default();
        if let Some(prev) = self.prog.xfns.get(&f.name) {
            let names = |f: &FnDef| f.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
            if names(prev) != names(&f) {
                self.err(n.file, n.line, "E202", format!("native fn {} takes other params than its other versions: give every language the same", f.name), None);
            }
        }
        if self.prog.natives.get(&f.name).map_or(false, |v| v.iter().any(|x| x.lang == lang)) {
            self.err(n.file, n.line, "E202", format!("native {} fn {} is declared twice", lang, f.name), None);
        }
        self.prog.natives.entry(f.name.clone()).or_default().push(Native { lang, code, file: n.file, line: n.line });
        self.prog.extern_fns.insert(f.name.clone());
        self.prog.xfns.insert(f.name.clone(), f);
        Ok(())
    }

    fn app(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        self.prog.app.name = p.expect_name()?.v.clone();
        self.prog.app_node = Some(n.clone());
        self.prog.app.db = "sqlite".into();
        self.prog.app.locale = "en".into();
        self.prog.app.timezone = "UTC".into();
        for k in &n.kids {
            let w = k.toks[0].v.as_str();
            let rest: Vec<&Tok> = k.toks[1..].iter().collect();
            let words = || rest.iter().map(|t| t.v.clone()).collect::<Vec<_>>();
            match w {
                "targets" => self.prog.app.targets = words(),
                "db" => self.prog.app.db = rest.first().map(|t| t.v.clone()).unwrap_or_default(),
                "locale" => self.prog.app.locale = rest.first().map(|t| t.v.clone()).unwrap_or_default(),
                "region" => self.prog.app.region = rest.first().map(|t| t.v.clone()).unwrap_or_default(),
                "timezone" => {
                    let z = words().join("");
                    if crate::tz::Zone::find(&z).is_none() {
                        let names: Vec<&str> = crate::tz::Zone::names().collect();
                        let hint = near(&z, &names).or_else(|| Some("an IANA name like Asia/Baghdad, Europe/London or UTC".into()));
                        self.err(k.file, k.line, "E105", format!("unknown time zone '{}'", z), hint);
                    }
                    self.prog.app.timezone = z;
                }
                "colors" => {
                    for (i, t) in rest.iter().enumerate() {
                        if t.k == TK::Name {
                            self.prog.colors.insert(t.v.clone());
                            if let Some(c) = rest.get(i + 1).filter(|c| c.k == TK::Color) {
                                self.prog.color_values.push((t.v.clone(), c.v.clone()));
                            }
                        }
                    }
                }
                "name" | "currency" | "domain" => {}
                "rate" => match self.rate(k) {
                    Ok(r) => self.prog.app.rates.push(r),
                    Err(e) => self.perr(k.file, e),
                },
                _ => self.err(
                    k.file,
                    k.line,
                    "E105",
                    format!("unknown app setting '{}'", w),
                    near(w, &["targets", "db", "locale", "region", "timezone", "rate", "colors", "name", "currency", "domain"])
                        .or_else(|| Some("settings: targets db locale region timezone colors rate name currency domain".into())),
                ),
            }
        }
        Ok(())
    }

    fn rate(&mut self, k: &Node) -> R<RateDef> {
        let mut p = P::new(&k.toks, k.line);
        p.next()?;
        let name = p.expect_name()?.v.clone();
        let rest = &k.toks[p.i..];
        let mut limits = Vec::new();
        for part in split_top(rest) {
            let mut pp = P::new(part, k.line);
            let n = pp.next()?;
            if n.k != TK::Num {
                return perr(n.line, "a rate limit looks like 10/min");
            }
            pp.expect_op("/")?;
            let unit = pp.expect_name()?;
            let per_ms = match unit.v.as_str() {
                "sec" | "second" | "s" => 1000,
                "min" | "minute" | "m" => 60_000,
                "hour" | "h" => 3_600_000,
                "day" | "d" => 86_400_000,
                _ => return perr(unit.line, "the rate unit is second, min, hour or day"),
            };
            let key = if pp.eof() { None } else { Some(pp.expr(0)?) };
            if !pp.eof() {
                return pp.err("unexpected text after the rate key");
            }
            limits.push(RateLimit { count: n.v.parse().unwrap_or(60), per_ms, key });
        }
        Ok(RateDef { name, limits })
    }

    fn auth(&mut self, n: &Node) -> R<()> {
        self.prog.auth_node = Some(n.clone());
        let mut a = Auth { user: "User".into(), login: vec![], token: None, active: None, admin: None };
        for k in &n.kids {
            let mut p = P::new(&k.toks, k.line);
            let w = p.expect_name()?.v.clone();
            match w.as_str() {
                "user" => a.user = p.expect_name()?.v.clone(),
                "login" => a.login = k.toks[1..].iter().map(|t| t.v.clone()).collect(),
                "token" => a.token = Some(p.expr(0)?),
                "active" => a.active = Some(p.expr(0)?),
                "admin" => a.admin = Some(p.expr(0)?),
                _ => {
                    self.err(k.file, k.line, "E105", format!("unknown auth setting '{}'", w), Some("settings: user login token active admin".into()));
                    continue;
                }
            }
            if !p.eof() && w != "login" {
                self.perr(k.file, PErr { line: k.line, msg: "unexpected text after the setting".into() });
            }
        }
        self.prog.auth = Some(a);
        Ok(())
    }

    fn config(&mut self, n: &Node) -> R<()> {
        for k in &n.kids {
            let mut p = P::new(&k.toks, k.line);
            let r: R<()> = (|| {
                let name = p.expect_name()?.v.clone();
                p.expect_op("=")?;
                let e = p.expr(0)?;
                if !p.eof() {
                    return p.err("unexpected text after the value");
                }
                self.prog.config.push((name, e));
                self.prog.config_files.push(k.file);
                Ok(())
            })();
            if let Err(e) = r {
                self.perr(k.file, e);
            }
        }
        Ok(())
    }

    fn const_(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        let name = p.expect_name()?.v.clone();
        p.expect_op("=")?;
        let mut e = p.expr(0)?;
        if !n.kids.is_empty() {
            let mut errs = Vec::new();
            fill_expr_hole(&mut e, &n.kids, &mut errs);
            for x in errs {
                self.perr(n.file, x);
            }
        }
        self.prog.consts.insert(name, e);
        Ok(())
    }

    fn enum_(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        let name = p.expect_name()?.v.clone();
        let mut e = EnumDef { name: name.clone(), cols: vec![], values: vec![], fns: HashMap::new(), line: n.line, file: n.file };
        if p.is_op("(") {
            let j = find_close(p.t, p.i).ok_or(PErr { line: n.line, msg: "expected ')'".into() })?;
            for part in split_top(&p.t[p.i + 1..j]) {
                if !part.is_empty() && part[0].k == TK::Name {
                    let ty = if part.len() > 1 && part[1].k == TK::Name { part[1].v.clone() } else { "text".into() };
                    e.cols.push((part[0].v.clone(), ty));
                }
            }
            p.i = j + 1;
        }
        if self.prog.enum_def(&name).is_some() || self.prog.model(&name).is_some() {
            self.err(n.file, n.line, "E202", format!("'{}' is declared twice", name), None);
            return Ok(());
        }
        for k in &n.kids {
            let t = &k.toks;
            if t[0].is_name("fn") {
                let mut kp = P::new(t, k.line);
                kp.next()?;
                match self.fn_head(k, &mut kp, false) {
                    Ok(f) => {
                        e.fns.insert(f.name.clone(), f);
                    }
                    Err(x) => self.perr(k.file, x),
                }
                continue;
            }
            if t[0].k != TK::Name {
                self.err(k.file, k.line, "E104", "an enum line starts with a value name", None);
                continue;
            }
            let mut vals = &t[1..];
            let mut label = None;
            if !vals.is_empty() && vals[0].k == TK::Str {
                label = Some(str_lit_text(&vals[0]));
                vals = &vals[1..];
            }
            // a negative number is two tokens
            let mut cols: Vec<(String, bool)> = Vec::new();
            let mut i = 0;
            while i < vals.len() {
                let v = &vals[i];
                if v.is_op("-") && i + 1 < vals.len() && vals[i + 1].k == TK::Num {
                    cols.push((format!("-{}", vals[i + 1].v), false));
                    i += 2;
                    continue;
                }
                if v.k == TK::Str {
                    cols.push((str_lit_text(v), true));
                } else {
                    cols.push((v.v.clone(), false));
                }
                i += 1;
            }
            if cols.len() != e.cols.len() {
                let hint = if e.cols.is_empty() {
                    Some("remove the extra words".to_string())
                } else {
                    Some(format!("columns: {}", e.cols.iter().map(|c| c.0.clone()).collect::<Vec<_>>().join(", ")))
                };
                self.err(
                    k.file,
                    k.line,
                    "E209",
                    format!("'{}' has {} column values; {} has {} columns", t[0].v, cols.len(), name, e.cols.len()),
                    hint,
                );
            }
            if e.has(&t[0].v) {
                self.err(k.file, k.line, "E202", format!("value '{}' appears twice in {}", t[0].v, name), None);
            }
            e.values.push(EnumValue { name: t[0].v.clone(), label, cols });
        }
        self.prog.enums.push(e);
        Ok(())
    }

    fn type_(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        let name = p.expect_name()?.v.clone();
        if self.prog.types.contains_key(&name) {
            self.err(n.file, n.line, "E202", format!("type '{}' is declared twice", name), None);
            return Ok(());
        }
        let mut fields = Vec::new();
        for k in &n.kids {
            match parse_field(&k.toks, k.line, k.file, false) {
                Ok(Ok(f)) => fields.push(f),
                Ok(Err(_)) => self.err(k.file, k.line, "E104", "a type has no computed fields", None),
                Err(e) => self.perr(k.file, e),
            }
        }
        self.prog.types.insert(name, fields);
        Ok(())
    }

    fn model(&mut self, n: &Node, head: &[Tok], ext: bool) -> R<()> {
        let mut p = P::new(head, n.line);
        let name = p.expect_name()?.v.clone();
        let mut m = Model {
            name: name.clone(),
            table: table_name(&name),
            ulid: false,
            soft: false,
            owner: None,
            ext,
            fields: vec![],
            computed: vec![],
            fns: HashMap::new(),
            outs: HashMap::new(),
            indexes: vec![],
            hooks: vec![],
            prunes: vec![],
            client: vec![],
            index_lines: vec![],
            line: n.line,
            file: n.file,
        };
        while !p.eof() {
            let w = p.expect_name()?.v.clone();
            match w.as_str() {
                "owner" => m.owner = Some(p.expect_name()?.v.clone()),
                "ulid" => m.ulid = true,
                "soft" => m.soft = true,
                _ => self.err(
                    n.file,
                    n.line,
                    "E105",
                    format!("unknown model flag '{}'", w),
                    near(&w, &["ulid", "soft", "owner"]).or(Some("flags: ulid soft owner <field>".into())),
                ),
            }
        }
        if self.prog.model(&name).is_some() || self.prog.types.contains_key(&name) || self.prog.enum_def(&name).is_some() {
            self.err(n.file, n.line, "E202", format!("model '{}' is declared twice", name), None);
            return Ok(());
        }
        for k in &n.kids {
            if let Err(e) = self.member(&mut m, k) {
                self.perr(k.file, e);
            }
        }
        if ext {
            self.prog.extern_models.insert(name);
        }
        self.prog.models.push(m);
        Ok(())
    }

    fn member(&mut self, m: &mut Model, k: &Node) -> R<()> {
        let t0 = &k.toks[0];
        let w = if t0.k == TK::Name { t0.v.as_str() } else { "" };
        if w == "fn" {
            let mut kp = P::new(&k.toks, k.line);
            kp.next()?;
            let f = self.fn_head(k, &mut kp, false)?;
            if m.fns.contains_key(&f.name) || m.field(&f.name).is_some() {
                self.err(k.file, k.line, "E202", format!("'{}' is declared twice in {}", f.name, m.name), None);
            }
            m.fns.insert(f.name.clone(), f);
            return Ok(());
        }
        if (w == "index" || w == "unique") && k.toks.len() > 1 && k.toks[1].is_op("(") {
            let j = find_close(&k.toks, 1).ok_or(PErr { line: k.line, msg: "expected ')'".into() })?;
            let cols: Vec<String> = k.toks[2..j].iter().filter(|t| t.k == TK::Name).map(|t| t.v.clone()).collect();
            m.indexes.push((w == "unique", cols));
            m.index_lines.push(k.line);
            return Ok(());
        }
        if w == "out" {
            let mut kp = P::new(&k.toks, k.line);
            kp.next()?;
            let mut shape = String::new();
            let mut params = Vec::new();
            if kp.is_op("(") && !kp.peek().unwrap().sp {
                params = parse_params(&mut kp, k.file)?;
            } else if kp.is_any_name() && kp.is_op_at("...", 1) {
                shape = kp.next()?.v.clone();
                if kp.is_op("(") && !kp.peek().unwrap().sp {
                    params = parse_params(&mut kp, k.file)?;
                }
            } else if kp.is_any_name() && kp.is_op_at("(", 1) && !kp.peek_at(1).unwrap().sp && kp.peek_at(2).map_or(false, |t| t.k == TK::Name) && false {
            }
            let mut items = kp.out_items(None)?;
            for kid in &k.kids {
                let mut pp = P::new(&kid.toks, kid.line);
                match pp.out_items(None) {
                    Ok(mut more) => items.append(&mut more),
                    Err(e) => self.perr(kid.file, e),
                }
            }
            if m.outs.contains_key(&shape) {
                self.err(k.file, k.line, "E202", format!("out shape '{}' is declared twice", if shape.is_empty() { "default" } else { &shape }), None);
            }
            m.outs.insert(shape, OutDef { params, items });
            return Ok(());
        }
        if w == "prune" {
            let mut kp = P::new(&k.toks, k.line);
            kp.next()?;
            let e = kp.expr(0)?;
            m.prunes.push(e);
            return Ok(());
        }
        if w == "on" && k.toks.len() == 2 {
            let ev = k.toks[1].v.clone();
            if !matches!(ev.as_str(), "create" | "update" | "save" | "delete") {
                self.err(k.file, k.line, "E105", format!("unknown hook 'on {}'", ev), Some("hooks: on create | update | save | delete".into()));
            }
            let body = self.block(&k.kids, k.file);
            m.hooks.push((ev, body));
            return Ok(());
        }
        if w == "client" {
            match parse_field(&k.toks[1..], k.line, k.file, false)? {
                Ok(f) => m.client.push(f),
                Err(_) => return perr(k.line, "a client field needs a type"),
            }
            return Ok(());
        }
        match parse_field(&k.toks, k.line, k.file, false)? {
            Ok(f) => {
                if m.field(&f.name).is_some() || m.computed(&f.name).is_some() {
                    self.err(k.file, k.line, "E202", format!("'{}' is declared twice in {}", f.name, m.name), None);
                }
                m.fields.push(f);
            }
            Err((name, mut e)) => {
                if m.field(&name).is_some() || m.computed(&name).is_some() {
                    self.err(k.file, k.line, "E202", format!("'{}' is declared twice in {}", name, m.name), None);
                }
                if !k.kids.is_empty() {
                    let mut errs = Vec::new();
                    fill_expr_hole(&mut e, &k.kids, &mut errs);
                    for x in errs {
                        self.perr(k.file, x);
                    }
                }
                m.computed.push((name, e));
            }
        }
        Ok(())
    }

    fn fn_head(&mut self, n: &Node, p: &mut P, ext: bool) -> R<FnDef> {
        let name = p.expect_name()?.v.clone();
        let params = if p.is_op("(") && !p.peek().unwrap().sp { parse_params(p, n.file)? } else { vec![] };
        let mut ret = None;
        if !p.eof() && !p.is_op("=") {
            let ty = p.parse_type()?;
            let mut dummy = Field::new("", n.line, n.file);
            dummy.ty = Some(ty.clone());
            p.limits(&mut dummy)?;
            ret = Some(ty);
        }
        let body = if p.is_op("=") {
            p.next()?;
            let mut e = p.expr(0)?;
            if !p.eof() {
                return p.err("unexpected text after the value");
            }
            if !n.kids.is_empty() {
                let mut errs = Vec::new();
                if !fill_expr_hole(&mut e, &n.kids, &mut errs) {
                    errs.push(PErr { line: n.kids[0].line, msg: "unexpected indented block after '= value'".into() });
                }
                for x in errs {
                    self.perr(n.file, x);
                }
            }
            FnBody::Expr(e)
        } else if !p.eof() {
            return p.err("expected '=' or the end of the line");
        } else if !n.kids.is_empty() {
            FnBody::Block(self.block(&n.kids, n.file))
        } else {
            if !ext {
                self.err(n.file, n.line, "E104", format!("fn '{}' has no body", name), Some("add '= expr' or an indented block".into()));
            }
            FnBody::None
        };
        Ok(FnDef { name, params, ret, body, line: n.line, file: n.file })
    }

    fn extern_(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        // `extern "python3 helpers.py"` with `fn` lines: a helper program implements them
        if p.peek().map_or(false, |t| t.k == TK::Str) {
            let cmd = str_lit_text(p.next()?);
            if cmd.trim().is_empty() {
                self.err(n.file, n.line, "E105", "the helper command is empty", Some("extern \"python3 helpers.py\"".into()));
            }
            if n.kids.is_empty() {
                self.err(n.file, n.line, "E104", "list the helper's fns below it", Some("  fn clean(t text) text".into()));
            }
            for k in &n.kids {
                let mut kp = P::new(&k.toks, k.line);
                let r: R<()> = (|| {
                    if !kp.is_name("fn") {
                        return kp.err("a helper block holds only `fn name(params) Type` lines");
                    }
                    kp.next()?;
                    let f = self.fn_head(k, &mut kp, true)?;
                    self.prog.extern_fns.insert(f.name.clone());
                    self.prog.extern_runs.insert(f.name.clone(), cmd.clone());
                    self.prog.xfns.insert(f.name.clone(), f);
                    Ok(())
                })();
                if let Err(e) = r {
                    self.perr(k.file, e);
                }
            }
            return Ok(());
        }
        let kind = p.expect_name()?.v.clone();
        match kind.as_str() {
            "model" => self.model(n, &n.toks[2..], true),
            "type" => {
                let name = p.expect_name()?.v.clone();
                self.prog.extern_types.insert(name);
                Ok(())
            }
            "fn" => {
                let f = self.fn_head(n, &mut p, true)?;
                self.prog.extern_fns.insert(f.name.clone());
                self.prog.xfns.insert(f.name.clone(), f);
                Ok(())
            }
            "component" => {
                let name = p.expect_name()?.v.clone();
                let params = if p.is_op("(") { parse_params(&mut p, n.file)? } else { vec![] };
                self.prog.ui_names.insert(name.clone());
                self.prog.xcomps.insert(name, params);
                Ok(())
            }
            "api" => self.api(n, true),
            _ => {
                self.err(n.file, n.line, "E105", format!("extern takes model, type, fn, component or api, not '{}'", kind), None);
                Ok(())
            }
        }
    }

    fn api(&mut self, n: &Node, ext: bool) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        if ext {
            p.next()?;
        }
        let mut base = String::new();
        while !p.eof() && !p.is_name("plain") {
            base.push_str(&p.next()?.v);
        }
        let plain = p.is_name("plain");
        for k in &n.kids {
            match self.endpoint(k, &base, plain, ext) {
                Ok(ep) => {
                    let key = format!("{} {}", ep.method, ep.path());
                    if !ext && self.endpoint_keys.contains(&key) {
                        self.err(k.file, k.line, "E304", format!("{} is declared twice", key), None);
                    }
                    self.endpoint_keys.insert(key);
                    self.prog.endpoints.push(ep);
                }
                Err(e) => self.perr(k.file, e),
            }
        }
        Ok(())
    }

    fn endpoint(&mut self, k: &Node, base: &str, plain: bool, ext: bool) -> R<Endpoint> {
        let mut p = P::new(&k.toks, k.line);
        let m = p.expect_name()?;
        if !matches!(m.v.as_str(), "get" | "post" | "put" | "delete") {
            return perr(m.line, format!("an endpoint starts with get, post, put or delete, not '{}'", m.v));
        }
        let mut segs = Vec::new();
        let mut buf = String::new();
        let mut first = true;
        while !p.eof() {
            let t = p.peek().unwrap();
            if (!first && t.sp) || (t.is_op("(") && !t.sp) {
                break;
            }
            first = false;
            if t.is_op("/") {
                segs.push(std::mem::take(&mut buf));
            } else if t.k == TK::Name || t.k == TK::Num || t.is_op("-") || t.is_op(":") {
                buf.push_str(&t.v);
            } else {
                return p.err(&format!("unexpected '{}' in the path", t.v));
            }
            p.next()?;
        }
        segs.push(buf);
        let params = if p.is_op("(") && !p.peek().unwrap().sp { parse_params(&mut p, k.file)? } else { vec![] };
        let mut ep = Endpoint {
            method: m.v.clone(),
            base: base.to_string(),
            segs,
            params,
            public: false,
            admin: false,
            rate: None,
            rate_line: k.line,
            body: vec![],
            plain,
            ext,
            line: k.line,
            file: k.file,
        };
        while !p.eof() {
            let w = p.expect_name()?;
            match w.v.as_str() {
                "public" => ep.public = true,
                "admin" => ep.admin = true,
                "rate" => {
                    let r = p.expect_name()?;
                    ep.rate = Some(r.v.clone());
                    ep.rate_line = r.line;
                }
                _ => return perr(w.line, format!("unknown endpoint flag '{}'", w.v)),
            }
        }
        if !ext {
            if k.kids.is_empty() {
                return perr(k.line, "an endpoint needs an indented body");
            }
            ep.body = self.block(&k.kids, k.file);
        }
        Ok(ep)
    }

    fn job(&mut self, n: &Node) -> R<()> {
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        let name = p.expect_name()?.v.clone();
        let params = if p.is_op("(") { parse_params(&mut p, n.file)? } else { vec![] };
        let mut job = Job { name: name.clone(), params, tries: 1, backoff: vec![], timeout: None, body: vec![], on_fail: vec![], line: n.line, file: n.file };
        while !p.eof() {
            let w = p.expect_name()?.v.clone();
            match w.as_str() {
                "tries" => job.tries = p.next()?.v.parse().unwrap_or(1),
                "backoff" => {
                    job.backoff.push(p.expr(0)?);
                    while p.is_op(",") {
                        p.next()?;
                        job.backoff.push(p.expr(0)?);
                    }
                }
                "timeout" => job.timeout = Some(p.expr(0)?),
                _ => return perr(n.line, format!("unknown job option '{}'", w)),
            }
        }
        let (fail_nodes, body_nodes): (Vec<&Node>, Vec<&Node>) =
            n.kids.iter().partition(|k| k.toks.len() == 2 && k.toks[0].is_name("on") && k.toks[1].is_name("fail"));
        let body_nodes: Vec<Node> = body_nodes.into_iter().cloned().collect();
        job.body = self.block(&body_nodes, n.file);
        if let Some(f) = fail_nodes.first() {
            job.on_fail = self.block(&f.kids, n.file);
        }
        if self.prog.jobs.contains_key(&name) {
            self.err(n.file, n.line, "E202", format!("job '{}' is declared twice", name), None);
        }
        self.prog.jobs.insert(name, job);
        Ok(())
    }

    fn every(&mut self, n: &Node) -> R<()> {
        let t = &n.toks[1..];
        let spec = match t.first() {
            Some(x) if x.k == TK::Dur => EverySpec::Interval(parse_dur(&x.v)),
            Some(x) if x.is_name("minute") => EverySpec::Interval(60_000),
            Some(x) if x.is_name("hour") => EverySpec::Interval(3_600_000),
            Some(x) if x.is_name("day") || WEEKDAYS.contains(&x.v.as_str()) => {
                let (h, m) = if t.len() >= 4 && t[2].is_op(":") {
                    (t[1].v.parse().unwrap_or(0), t[3].v.parse().unwrap_or(0))
                } else {
                    (0, 0)
                };
                if x.v == "day" {
                    EverySpec::Daily(h, m)
                } else {
                    let wd = WEEKDAYS.iter().position(|d| *d == x.v).unwrap() as u32 + 1;
                    EverySpec::Weekly(wd, h, m)
                }
            }
            _ => return perr(n.line, "every takes a time such as 5m, hour, day 03:00 or monday 08:00"),
        };
        let body = self.block(&n.kids, n.file);
        self.prog.everys.push(Every { spec, body, line: n.line, file: n.file });
        Ok(())
    }

    fn ui(&mut self, n: &Node) -> R<()> {
        let kind = n.toks[0].v.clone();
        let mut p = P::new(&n.toks, n.line);
        p.next()?;
        let u = self.ui_def(n, &mut p, &kind)?;
        if self.prog.ui_names.contains(&u.name) {
            self.err(n.file, n.line, "E202", format!("'{}' is declared twice", u.name), None);
        }
        self.prog.ui_names.insert(u.name.clone());
        self.prog.uis.push(u);
        Ok(())
    }

    fn ui_def(&mut self, n: &Node, p: &mut P, kind: &str) -> R<UiDef> {
        let name = p.expect_name()?.v.clone();
        let params = if p.is_op("(") && !p.peek().unwrap().sp { parse_params(p, n.file)? } else { vec![] };
        let (mut route, mut height) = (None, None);
        while !p.eof() {
            let w = p.expect_name()?;
            match w.v.as_str() {
                "route" => {
                    if p.peek().map_or(true, |t| t.k != TK::Str) {
                        return p.err("route takes \"/path\"");
                    }
                    route = Some(str_lit_text(p.next()?));
                }
                "height" => {
                    if p.peek().map_or(true, |t| t.k != TK::Pct && t.k != TK::Num) {
                        return p.err("height takes a size such as 74%");
                    }
                    let t = p.next()?;
                    height = Some(if t.k == TK::Pct { t.v.clone() } else { format!("{}px", t.v) });
                }
                _ => return perr(w.line, format!("unknown {} option '{}'", kind, w.v)),
            }
        }
        let mut u = UiDef {
            kind: kind.to_string(),
            name,
            params,
            states: vec![],
            derived: vec![],
            fns: vec![],
            comps: vec![],
            views: vec![],
            route,
            height,
            line: n.line,
            file: n.file,
        };
        for k in &n.kids {
            let t0 = &k.toks[0];
            let r: R<()> = (|| {
                if t0.is_name("state") {
                    let mut kp = P::new(&k.toks, k.line);
                    kp.next()?;
                    let sname = kp.expect_name()?.v.clone();
                    let mut ty = None;
                    if !kp.is_op("=") {
                        let t = kp.parse_type()?;
                        let mut d = Field::new("", k.line, k.file);
                        d.ty = Some(t.clone());
                        kp.limits(&mut d)?;
                        ty = Some(t);
                    }
                    kp.expect_op("=")?;
                    let init = kp.expr(0)?;
                    if !kp.eof() {
                        return kp.err("unexpected text after the value");
                    }
                    u.states.push(UiState { name: sname, ty, init, line: k.line });
                } else if t0.is_name("fn") {
                    let mut kp = P::new(&k.toks, k.line);
                    kp.next()?;
                    let f = self.fn_head(k, &mut kp, false)?;
                    u.fns.push(f);
                } else if t0.is_name("component") {
                    let mut kp = P::new(&k.toks, k.line);
                    kp.next()?;
                    let c = self.ui_def(k, &mut kp, "component")?;
                    u.comps.push(c);
                } else if t0.k == TK::Name && k.toks.len() > 1 && k.toks[1].is_op("=") {
                    let mut kp = P::new(&k.toks[2..], k.line);
                    let mut e = kp.expr(0)?;
                    if !kp.eof() {
                        return kp.err("unexpected text after the value");
                    }
                    if !k.kids.is_empty() {
                        let mut errs = Vec::new();
                        if !fill_expr_hole(&mut e, &k.kids, &mut errs) {
                            errs.push(PErr { line: k.kids[0].line, msg: "unexpected indented block".into() });
                        }
                        for x in errs {
                            self.perr(k.file, x);
                        }
                    }
                    u.derived.push((t0.v.clone(), e, k.line));
                } else {
                    u.views.push(k.clone());
                }
                Ok(())
            })();
            if let Err(e) = r {
                self.perr(k.file, e);
            }
        }
        Ok(u)
    }

    fn messages(&mut self, n: &Node) -> R<()> {
        let locale = n.toks.get(1).map(|t| t.v.clone()).unwrap_or_else(|| "en".into());
        let mut map = HashMap::new();
        for k in &n.kids {
            if k.toks.len() != 2 || k.toks[0].k != TK::Name || k.toks[1].k != TK::Str {
                self.err(k.file, k.line, "E104", "a message line is: key \"text\"", None);
                continue;
            }
            match parse_str(&k.toks[1]) {
                Ok(segs) => {
                    map.insert(k.toks[0].v.clone(), segs);
                }
                Err(e) => self.perr(k.file, e),
            }
        }
        self.prog.messages.push((locale, map));
        Ok(())
    }

    fn test(&mut self, n: &Node) -> R<()> {
        let name = match n.toks.get(1) {
            Some(t) if t.k == TK::Str => str_lit_text(t),
            _ => return perr(n.line, "test takes a \"name\""),
        };
        let body = self.block(&n.kids, n.file);
        self.prog.tests.push(Test { name, body, line: n.line, file: n.file });
        Ok(())
    }
}

const WEEKDAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

pub fn near(word: &str, choices: &[&str]) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    for c in choices {
        let r = similarity(word, c);
        if r >= 0.75 && best.map_or(true, |b| r > b.0) {
            best = Some((r, c));
        }
    }
    best.map(|b| format!("did you mean '{}'?", b.1))
}

fn similarity(a: &str, b: &str) -> f64 {
    // a ratio like difflib's: 2 * matches / total, using the longest common subsequence
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..a.len() {
        for j in 0..b.len() {
            dp[i + 1][j + 1] = if a[i] == b[j] { dp[i][j] + 1 } else { dp[i][j + 1].max(dp[i + 1][j]) };
        }
    }
    2.0 * dp[a.len()][b.len()] as f64 / (a.len() + b.len()) as f64
}

// ---------------------------------------------------------------- kinds

const SCALARS: [(&str, Sc); 15] = [
    ("int", Sc::Int),
    ("num", Sc::Num),
    ("bool", Sc::Bool),
    ("text", Sc::Text),
    ("date", Sc::Date),
    ("time", Sc::Time),
    ("json", Sc::Json),
    ("email", Sc::Email),
    ("phone", Sc::Phone),
    ("url", Sc::Url),
    ("color", Sc::Color),
    ("password", Sc::Password),
    ("image", Sc::Image),
    ("file", Sc::File),
    ("dur", Sc::Dur),
];

fn kind_of(prog: &Program, t: &TypeRef, owner: &str, fname: &str, inline_name: &str, unknown: &mut Vec<(String, u32)>) -> Kind {
    match t {
        TypeRef::Named(n, line) => {
            if let Some((_, sc)) = SCALARS.iter().find(|s| s.0 == n) {
                return Kind::Scalar(sc.clone());
            }
            if prog.enum_def(n).is_some() {
                return Kind::Enum(n.clone());
            }
            if prog.extern_models.contains(n) {
                return Kind::Extern(n.clone());
            }
            if prog.model(n).is_some() {
                return Kind::BelongsTo(n.clone());
            }
            if prog.types.contains_key(n) || prog.extern_types.contains(n) {
                return Kind::Record(n.clone());
            }
            unknown.push((n.clone(), *line));
            Kind::Unknown
        }
        TypeRef::List(inner) => {
            if let TypeRef::Named(n, _) = inner.as_ref() {
                if prog.extern_models.contains(n) {
                    return Kind::ExternMany(n.clone());
                }
                if prog.model(n).is_some() {
                    return Kind::HasMany(n.clone(), String::new());
                }
            }
            Kind::List(Box::new(kind_of(prog, inner, owner, fname, inline_name, unknown)))
        }
        TypeRef::Map => Kind::Map,
        TypeRef::Fn => Kind::FnT,
        TypeRef::Inline(_) => Kind::Enum(inline_name.to_string()),
    }
}

fn inline_enum(name: &str, vals: &[String], line: u32, file: usize) -> EnumDef {
    EnumDef {
        name: name.to_string(),
        cols: vec![],
        values: vals.iter().map(|v| EnumValue { name: v.clone(), label: None, cols: vec![] }).collect(),
        fns: HashMap::new(),
        line,
        file,
    }
}

type Errs = Vec<(usize, u32, String)>;

fn kinds_for(prog: &Program, fields: &[Field], owner: &str, ne: &mut Vec<EnumDef>, errs: &mut Errs) -> Vec<Kind> {
    let mut out = Vec::new();
    for f in fields {
        let ty = match &f.ty {
            Some(t) => t.clone(),
            None => {
                out.push(Kind::Unknown);
                continue;
            }
        };
        let inline_name = format!("{}.{}", owner, f.name);
        let inl = match &ty {
            TypeRef::Inline(v) => Some(v.clone()),
            TypeRef::List(inner) => match inner.as_ref() {
                TypeRef::Inline(v) => Some(v.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(vals) = inl {
            if !ne.iter().any(|e| e.name == inline_name) {
                ne.push(inline_enum(&inline_name, &vals, f.line, f.file));
            }
        }
        let mut unknown = Vec::new();
        out.push(kind_of(prog, &ty, owner, &f.name, &inline_name, &mut unknown));
        for (n, line) in unknown {
            errs.push((f.file, line, format!("unknown type '{}'", n)));
        }
    }
    out
}

fn set_kinds(fields: &mut [Field], kinds: Vec<Kind>) {
    for (f, k) in fields.iter_mut().zip(kinds) {
        f.kind = k;
    }
}

pub fn resolve(prog: &mut Program, diags: &mut Vec<Diag>) {
    let mut errs: Errs = Vec::new();
    let mut ne: Vec<EnumDef> = Vec::new();
    // models: fields, fn params, out params
    let mk: Vec<Vec<Kind>> = prog.models.iter().map(|m| kinds_for(prog, &m.fields, &m.name, &mut ne, &mut errs)).collect();
    let mfk: Vec<Vec<(String, Vec<Kind>)>> = prog
        .models
        .iter()
        .map(|m| m.fns.iter().map(|(n, f)| (n.clone(), kinds_for(prog, &f.params, &format!("{}.{}", m.name, n), &mut ne, &mut errs))).collect())
        .collect();
    let mok: Vec<Vec<(String, Vec<Kind>)>> = prog
        .models
        .iter()
        .map(|m| m.outs.iter().map(|(n, o)| (n.clone(), kinds_for(prog, &o.params, &m.name, &mut ne, &mut errs))).collect())
        .collect();
    for (i, m) in prog.models.iter_mut().enumerate() {
        set_kinds(&mut m.fields, mk[i].clone());
        for (n, k) in &mfk[i] {
            if let Some(f) = m.fns.get_mut(n) {
                set_kinds(&mut f.params, k.clone());
            }
        }
        for (n, k) in &mok[i] {
            if let Some(o) = m.outs.get_mut(n) {
                set_kinds(&mut o.params, k.clone());
            }
        }
    }
    // types
    let tk: Vec<(String, Vec<Kind>)> = prog.types.iter().map(|(n, fs)| (n.clone(), kinds_for(prog, fs, n, &mut ne, &mut errs))).collect();
    for (n, k) in tk {
        if let Some(fs) = prog.types.get_mut(&n) {
            set_kinds(fs, k);
        }
    }
    // fns, enum fns, jobs, endpoints
    let fk: Vec<(String, Vec<Kind>)> = prog.fns.iter().map(|(n, f)| (n.clone(), kinds_for(prog, &f.params, n, &mut ne, &mut errs))).collect();
    for (n, k) in fk {
        if let Some(f) = prog.fns.get_mut(&n) {
            set_kinds(&mut f.params, k);
        }
    }
    let ek: Vec<Vec<(String, Vec<Kind>)>> = prog
        .enums
        .iter()
        .map(|e| e.fns.iter().map(|(n, f)| (n.clone(), kinds_for(prog, &f.params, &format!("{}.{}", e.name, n), &mut ne, &mut errs))).collect())
        .collect();
    for (i, e) in prog.enums.iter_mut().enumerate() {
        for (n, k) in &ek[i] {
            if let Some(f) = e.fns.get_mut(n) {
                set_kinds(&mut f.params, k.clone());
            }
        }
    }
    let jk: Vec<(String, Vec<Kind>)> = prog.jobs.iter().map(|(n, j)| (n.clone(), kinds_for(prog, &j.params, n, &mut ne, &mut errs))).collect();
    for (n, k) in jk {
        if let Some(j) = prog.jobs.get_mut(&n) {
            set_kinds(&mut j.params, k);
        }
    }
    let epk: Vec<Vec<Kind>> = prog
        .endpoints
        .iter()
        .map(|e| kinds_for(prog, &e.params, &format!("{} {}", e.method, e.path()), &mut ne, &mut errs))
        .collect();
    for (e, k) in prog.endpoints.iter_mut().zip(epk) {
        set_kinds(&mut e.params, k);
    }
    // A fn's inline return union (`graded|grading|limit_reached`) is an enum named after the fn, so its words
    // mean the same values inside the fn and where its result is compared.
    for f in prog.fns.values().chain(prog.models.iter().flat_map(|m| m.fns.values())) {
        if let Some(TypeRef::Inline(vals)) = &f.ret {
            if !ne.iter().any(|e| e.name == f.name) && !prog.enums.iter().any(|e| e.name == f.name) {
                ne.push(inline_enum(&f.name, vals, f.line, f.file));
            }
        }
    }
    prog.enums.append(&mut ne);
    // has-many back references and link tables
    let snapshot: Vec<(String, Vec<(String, Kind)>)> =
        prog.models.iter().map(|m| (m.name.clone(), m.fields.iter().map(|f| (f.name.clone(), f.kind.clone())).collect())).collect();
    for m in prog.models.iter_mut() {
        let mname = m.name.clone();
        for f in m.fields.iter_mut() {
            if let Kind::HasMany(target, _) = f.kind.clone() {
                if f.link {
                    let a = snake(&mname);
                    let b = snake(&target);
                    let (table, my_col, other_col) = if a == b {
                        (format!("{}_{}", a, f.name), format!("{}_id", a), format!("{}_id", snake(&f.name)))
                    } else if a < b {
                        (format!("{}_{}", a, b), format!("{}_id", a), format!("{}_id", b))
                    } else {
                        (format!("{}_{}", b, a), format!("{}_id", a), format!("{}_id", b))
                    };
                    f.kind = Kind::Link(target.clone(), LinkInfo { table, my_col, other_col });
                    continue;
                }
                let tfields = snapshot.iter().find(|s| s.0 == target).map(|s| s.1.clone()).unwrap_or_default();
                let backs: Vec<&(String, Kind)> =
                    tfields.iter().filter(|(_, k)| matches!(k, Kind::BelongsTo(t) if *t == mname)).collect();
                let back = if backs.len() == 1 {
                    Some(backs[0].0.clone())
                } else {
                    backs.iter().find(|b| b.0 == snake(&mname)).map(|b| b.0.clone()).or_else(|| backs.first().map(|b| b.0.clone()))
                };
                match back {
                    Some(b) => f.kind = Kind::HasMany(target.clone(), b),
                    None => errs.push((
                        f.file,
                        f.line,
                        format!(
                            "{} has no field pointing back to {} (add '{} {}' to {}, or write 'link' for many-to-many)",
                            target,
                            mname,
                            snake(&mname),
                            mname,
                            target
                        ),
                    )),
                }
            }
        }
    }
    for (file, line, msg) in errs {
        let code = if msg.contains("pointing back") { "E204" } else { "E201" };
        let f = prog.files.get(file).cloned().unwrap_or_default();
        diags.push(Diag { file: f, line, code, msg, hint: None });
    }
    for m in &prog.models {
        if let Some(o) = &m.owner {
            if !m.fields.iter().any(|f| &f.name == o && matches!(f.kind, Kind::BelongsTo(_))) {
                diags.push(Diag {
                    file: prog.files.get(m.file).cloned().unwrap_or_default(),
                    line: m.line,
                    code: "E203",
                    msg: format!("owner '{}' is not a belongs-to field of {}", o, m.name),
                    hint: None,
                });
            }
        }
    }
}

/// Reads every .x file of one program (a list of (name, text)).
pub fn load(sources: Vec<(String, String)>, diags: &mut Vec<Diag>) -> Program {
    let mut trees = Vec::new();
    for (i, (name, text)) in sources.iter().enumerate() {
        trees.push(read_tree(text, i, name, diags));
    }
    from_parts(sources, &trees, diags)
}

/// A built app's program, from the syntax trees it carries (xast.rs): no sources, so nothing to lex.
pub fn from_trees(files: Vec<String>, trees: &[Vec<crate::lexer::Node>], diags: &mut Vec<Diag>) -> Program {
    from_parts(files.into_iter().map(|f| (f, String::new())).collect(), trees, diags)
}

fn from_parts(sources: Vec<(String, String)>, trees: &[Vec<crate::lexer::Node>], diags: &mut Vec<Diag>) -> Program {
    let mut prog = Program { files: sources.iter().map(|s| s.0.clone()).collect(), ..Default::default() };
    prog.sources = sources;
    let mut c = Collector { prog, diags, endpoint_keys: HashSet::new() };
    for tree in trees {
        for n in tree {
            c.top(n);
        }
    }
    let mut prog = c.prog;
    resolve(&mut prog, diags);
    prog.admin_defs = crate::admin::read(&prog);
    prog.zone = crate::tz::Zone::find(&prog.app.timezone).unwrap_or_else(crate::tz::Zone::utc);
    prog
}
