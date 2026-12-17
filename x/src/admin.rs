// The admin panel: the `admin` block read into resources, and the JSON API its browser app calls
// (`<base>/_api/...`). The app itself is web/admin.js and web/admin.css, built into x.

use crate::ast::*;
use crate::lexer::{Node, StrPart, Tok, TK};
use crate::parser::{build_block, parse_word, P};
use crate::program::Program;

#[derive(Debug, Clone, Default)]
pub struct AdminDef {
    /// The panel's path, like `/admin`.
    pub base: String,
    pub brand: Option<Expr>,
    pub color: String,
    pub font: Option<String>,
    pub collapsible: bool,
    /// The sign-in field: `email` or `phone`.
    pub login: Option<String>,
    pub groups: Vec<(String, Vec<usize>)>,
    /// Every resource, relations included; groups and relations point into it.
    pub resources: Vec<Resource>,
    /// The source file of the `admin` block, for error messages.
    pub file: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Resource {
    /// `subjects`, or `subjects.chapters` for a relation.
    pub id: String,
    pub model: usize,
    pub singular: String,
    pub plural: String,
    pub icon: String,
    pub title: Option<String>,
    pub order: Vec<Arg>,
    pub reorder: Option<String>,
    pub form: Option<Form>,
    pub columns: Vec<Column>,
    pub filters: Vec<String>,
    /// `name == __f` for each filter, so a computed field can be filtered through the query compiler.
    pub filter_conds: Vec<Expr>,
    pub delete: Option<DeleteDef>,
    pub bulks: Vec<Bulk>,
    pub relations: Vec<usize>,
    /// For a relation: the parent resource, the parent's has-many field and the child's field back.
    pub parent: Option<(usize, String, String)>,
    pub on_save: Vec<Stmt>,
}

#[derive(Debug, Clone, Default)]
pub struct Form {
    pub cols: u32,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, Default)]
pub struct Section {
    pub title: Option<String>,
    pub cols: u32,
    pub cond: Option<Expr>,
    pub fields: Vec<FormField>,
}

/// `required`, `disabled` or `hidden`: always, or when a condition holds.
#[derive(Debug, Clone)]
pub enum Cond {
    Always,
    If(Expr),
}

#[derive(Debug, Clone, Default)]
pub struct FormField {
    pub name: String,
    pub label: Option<String>,
    pub preload: bool,
    pub reset: Vec<String>,
    pub multiple: bool,
    pub options: Option<Expr>,
    pub placeholder: Option<String>,
    pub help: Option<Expr>,
    pub rows: Option<u32>,
    pub cols: Option<u32>,
    pub full: bool,
    pub max: Option<i64>,
    pub dir: Option<String>,
    pub reveal: bool,
    pub live: bool,
    pub default: Option<Expr>,
    pub required: Option<Cond>,
    pub disabled: Option<Cond>,
    pub hidden: Option<Cond>,
}

#[derive(Debug, Clone, Default)]
pub struct Column {
    pub key: String,
    /// What the column shows: a path (`stage.name`) or the expression of `key: expr`.
    pub expr: Option<Expr>,
    /// The column's text as written, for its default label.
    pub text: String,
    pub label: Option<String>,
    pub flags: Vec<String>,
    pub color: Option<Expr>,
    pub date: Option<String>,
    pub empty: Option<String>,
    pub limit: Option<u32>,
    pub disabled: Option<Expr>,
    pub on_change: Vec<Stmt>,
    /// The model field the column reads, when it is one (for toggles and phone searches).
    pub field: Option<String>,
    /// `sort`: the column's value ascending and descending.
    pub sort_args: Option<(Arg, Arg)>,
    /// `search`: `<value>.contains(__q)`.
    pub search: Option<Expr>,
}

impl Column {
    pub fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeleteDef {
    pub warn: Option<String>,
    pub bulk: bool,
    pub hidden: Option<Expr>,
}

#[derive(Debug, Clone, Default)]
pub struct Bulk {
    pub name: String,
    pub label: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub confirm: Option<String>,
    pub body: Vec<Stmt>,
}

pub const ADMIN_JS: &str = include_str!("web/admin.js");
pub const ADMIN_CSS: &str = include_str!("web/admin.css");

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The admin's page: the script fills it in from `<path>/_api/boot`.
pub fn page(prog: &Program, a: &AdminDef) -> String {
    let ar = prog.app.locale == "ar";
    let font = match &a.font {
        Some(f) => format!(
            "<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family={}:wght@400;500;600;700&display=swap\">\n<style>:root{{--font:'{}',system-ui,sans-serif}}</style>\n",
            esc(&f.replace(' ', "+")),
            esc(f)
        ),
        None => String::new(),
    };
    format!(
        "<!doctype html>\n<html lang=\"{lang}\" dir=\"{dir}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"robots\" content=\"noindex\">\n<title>{title}</title>\n<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Material+Symbols+Rounded:opsz,wght,FILL,GRAD@20..48,400,0..1,0&display=block\">\n{font}<link rel=\"stylesheet\" href=\"{base}/_x/admin.css\">\n</head>\n<body>\n<div id=\"app\"></div>\n<script>window.XADMIN = {{ api: \"{base}/_api\", base: \"{base}\" }};</script>\n<script src=\"{base}/_x/admin.js\"></script>\n</body>\n</html>\n",
        lang = if prog.app.locale.is_empty() { "en" } else { &prog.app.locale },
        dir = if ar { "rtl" } else { "ltr" },
        title = esc(&prog.app.name),
        font = font,
        base = esc(&a.base),
    )
}

// ---------------------------------------------------------------- reading the admin block

fn str_of(t: &Tok) -> String {
    if t.parts.is_empty() {
        return t.v.clone();
    }
    t.parts
        .iter()
        .map(|p| match p {
            StrPart::Lit(s) => s.clone(),
            StrPart::Expr(e, _) => format!("{{{}}}", e),
        })
        .collect()
}

fn take_str(p: &mut P) -> Option<String> {
    if p.peek().map_or(false, |t| t.k == TK::Str) {
        p.next().ok().map(str_of)
    } else {
        None
    }
}

fn snake_plural(name: &str) -> String {
    crate::program::table_name(name)
}

/// Reads every `admin` block. Problems were reported by the checks; what can't be read is left out.
pub fn read(prog: &Program) -> Vec<AdminDef> {
    let mut out = Vec::new();
    for n in &prog.admins {
        if let Some(a) = read_admin(prog, n) {
            out.push(a);
        }
    }
    out
}

fn read_admin(prog: &Program, n: &Node) -> Option<AdminDef> {
    let mut a = AdminDef { base: "/admin".into(), color: "indigo".into(), file: n.file, ..Default::default() };
    let mut p = P::new(&n.toks, n.line);
    p.next().ok()?;
    if p.is_op("/") {
        let mut path = String::new();
        path.push_str(&p.next().ok()?.v);
        while !p.eof() && !p.peek()?.sp {
            path.push_str(&p.next().ok()?.v);
        }
        a.base = path.trim_end_matches('/').to_string();
        if a.base.is_empty() {
            a.base = "/admin".into();
        }
    }
    while !p.eof() {
        let w = p.expect_name().ok()?;
        match w.v.as_str() {
            "brand" => a.brand = p.expr(2).ok(),
            "color" => a.color = p.expect_name().ok()?.v.clone(),
            "font" => a.font = Some(p.expect_name().ok()?.v.clone()),
            "login" => a.login = Some(p.expect_name().ok()?.v.clone()),
            "collapsible" => a.collapsible = true,
            _ => {}
        }
    }
    for g in &n.kids {
        if !g.toks[0].is_name("group") {
            continue;
        }
        let label = g.toks.get(1).filter(|t| t.k == TK::Str).map(str_of).unwrap_or_default();
        let mut ids = Vec::new();
        for r in &g.kids {
            if let Some(i) = read_resource(prog, &mut a, r, None) {
                ids.push(i);
            }
        }
        a.groups.push((label, ids));
    }
    Some(a)
}

fn read_resource(prog: &Program, a: &mut AdminDef, r: &Node, parent: Option<(usize, String, usize)>) -> Option<usize> {
    let mut p = P::new(&r.toks, r.line);
    let (model, id, parent_info) = match &parent {
        Some((pi, field, child)) => {
            p.next().ok()?;
            p.next().ok()?;
            let pm = &prog.models[a.resources[*pi].model];
            let back = match &pm.field(field)?.kind {
                Kind::HasMany(_, back) => back.clone(),
                _ => return None,
            };
            (*child, format!("{}.{}", a.resources[*pi].id, field), Some((*pi, field.clone(), back)))
        }
        None => {
            let mt = p.expect_name().ok()?;
            let m = prog.models.iter().position(|m| m.name == mt.v && !m.ext)?;
            (m, snake_plural(&prog.models[m].name), None)
        }
    };
    let md = &prog.models[model];
    let mut res = Resource {
        id,
        model,
        singular: take_str(&mut p).unwrap_or_else(|| md.name.clone()),
        plural: String::new(),
        icon: String::new(),
        parent: parent_info,
        ..Default::default()
    };
    res.plural = take_str(&mut p).unwrap_or_else(|| res.singular.clone());
    while !p.eof() {
        let w = match p.expect_name() {
            Ok(w) => w.v.clone(),
            Err(_) => break,
        };
        match w.as_str() {
            "icon" => res.icon = parse_word(&mut p).unwrap_or_default(),
            "title" => res.title = p.expect_name().ok().map(|t| t.v.clone()),
            "order" => {
                let f = p.expect_name().ok()?.v.clone();
                let mut desc = false;
                if p.is_name("desc") {
                    p.next().ok();
                    desc = true;
                } else if p.is_name("asc") {
                    p.next().ok();
                }
                res.order.push(Arg { e: Expr::Name(f, r.line), desc, nulls_first: None });
            }
            "reorder" => res.reorder = p.expect_name().ok().map(|t| t.v.clone()),
            _ => {}
        }
    }
    let me = a.resources.len();
    a.resources.push(res);
    let mut relations = Vec::new();
    for part in &r.kids {
        let w = part.toks[0].v.clone();
        match w.as_str() {
            "form" => {
                let f = read_form(part);
                a.resources[me].form = Some(f);
            }
            "table" => {
                let mut cols = Vec::new();
                for line in &part.kids {
                    if let Some(c) = read_column(md, line, cols.len()) {
                        cols.push(c);
                    }
                }
                a.resources[me].columns = cols;
            }
            "filters" => {
                let names: Vec<String> = part.toks[1..].iter().filter(|t| t.k == TK::Name).map(|t| t.v.clone()).collect();
                a.resources[me].filter_conds = names
                    .iter()
                    .map(|n| {
                        Expr::Bin(
                            crate::ast::BinOp::Eq,
                            Box::new(Expr::Name(n.clone(), part.line)),
                            Box::new(Expr::Name("__f".into(), part.line)),
                            part.line,
                        )
                    })
                    .collect();
                a.resources[me].filters = names;
            }
            "delete" => {
                let mut d = DeleteDef::default();
                let mut q = P::new(&part.toks, part.line);
                q.next().ok();
                while !q.eof() {
                    let w = match q.expect_name() {
                        Ok(w) => w.v.clone(),
                        Err(_) => break,
                    };
                    match w.as_str() {
                        "warn" => d.warn = take_str(&mut q),
                        "bulk" => d.bulk = true,
                        "hidden" => {
                            if q.is_name("if") {
                                q.next().ok();
                                d.hidden = q.expr(0).ok();
                            }
                        }
                        _ => {}
                    }
                }
                a.resources[me].delete = Some(d);
            }
            "bulk" => {
                let mut q = P::new(&part.toks, part.line);
                q.next().ok();
                let name = match q.expect_name() {
                    Ok(t) => t.v.clone(),
                    Err(_) => continue,
                };
                let mut b = Bulk { name, label: take_str(&mut q).unwrap_or_default(), ..Default::default() };
                while !q.eof() {
                    let w = match q.expect_name() {
                        Ok(w) => w.v.clone(),
                        Err(_) => break,
                    };
                    match w.as_str() {
                        "icon" => b.icon = parse_word(&mut q).ok(),
                        "confirm" => b.confirm = take_str(&mut q),
                        c => b.color = Some(c.to_string()),
                    }
                }
                let mut errs = Vec::new();
                b.body = build_block(&part.kids, &mut errs);
                a.resources[me].bulks.push(b);
            }
            "relation" => relations.push(part),
            "on" => {
                if part.toks.get(1).map_or(false, |t| t.v == "save") {
                    let mut errs = Vec::new();
                    a.resources[me].on_save = build_block(&part.kids, &mut errs);
                }
            }
            _ => {}
        }
    }
    for part in relations {
        let field = part.toks.get(1).map(|t| t.v.clone()).unwrap_or_default();
        let child = match md.field(&field).map(|f| &f.kind) {
            Some(Kind::HasMany(t, _)) => prog.models.iter().position(|m| &m.name == t),
            _ => None,
        };
        if let Some(c) = child {
            if let Some(i) = read_resource(prog, a, part, Some((me, field, c))) {
                a.resources[me].relations.push(i);
            }
        }
    }
    Some(me)
}

fn read_form(part: &Node) -> Form {
    let mut f = Form { cols: 1, sections: Vec::new() };
    let mut p = P::new(&part.toks, part.line);
    p.next().ok();
    while !p.eof() {
        match p.expect_name() {
            Ok(w) if w.v == "cols" => f.cols = p.next().ok().and_then(|t| t.v.parse().ok()).unwrap_or(1),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let mut loose = Section { title: None, cols: f.cols, cond: None, fields: Vec::new() };
    for line in &part.kids {
        if line.toks[0].is_name("section") {
            if !loose.fields.is_empty() {
                f.sections.push(std::mem::replace(&mut loose, Section { title: None, cols: f.cols, cond: None, fields: Vec::new() }));
            }
            let mut s = Section { title: None, cols: 1, cond: None, fields: Vec::new() };
            let mut q = P::new(&line.toks, line.line);
            q.next().ok();
            s.title = take_str(&mut q);
            while !q.eof() {
                match q.expect_name() {
                    Ok(w) if w.v == "cols" => s.cols = q.next().ok().and_then(|t| t.v.parse().ok()).unwrap_or(1),
                    Ok(w) if w.v == "if" => s.cond = q.expr(0).ok(),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            for fl in &line.kids {
                if let Some(x) = read_form_field(fl) {
                    s.fields.push(x);
                }
            }
            f.sections.push(s);
        } else if let Some(x) = read_form_field(line) {
            loose.fields.push(x);
        }
    }
    if !loose.fields.is_empty() {
        f.sections.push(loose);
    }
    f
}

fn read_cond(p: &mut P) -> Cond {
    if p.is_name("if") {
        p.next().ok();
        if let Ok(e) = p.expr(0) {
            return Cond::If(e);
        }
    }
    Cond::Always
}

fn read_form_field(line: &Node) -> Option<FormField> {
    let mut p = P::new(&line.toks, line.line);
    let name = p.expect_name().ok()?.v.clone();
    let mut f = FormField { name, ..Default::default() };
    while !p.eof() {
        if let Some(s) = take_str(&mut p) {
            f.label = Some(s);
            continue;
        }
        let w = match p.expect_name() {
            Ok(w) => w.v.clone(),
            Err(_) => break,
        };
        match w.as_str() {
            "required" => f.required = Some(read_cond(&mut p)),
            "disabled" => f.disabled = Some(read_cond(&mut p)),
            "hidden" => f.hidden = Some(read_cond(&mut p)),
            "reset" => {
                if let Ok(t) = p.expect_name() {
                    f.reset.push(t.v.clone());
                }
            }
            "options" => f.options = p.expr(0).ok(),
            "help" => f.help = p.expr(0).ok(),
            "default" => f.default = p.expr(0).ok(),
            "placeholder" => f.placeholder = take_str(&mut p),
            "rows" => f.rows = p.next().ok().and_then(|t| t.v.parse().ok()),
            "cols" => f.cols = p.next().ok().and_then(|t| t.v.parse().ok()),
            "max" => f.max = p.next().ok().map(|t| crate::parser::parse_size(&t.v)),
            "dir" => f.dir = parse_word(&mut p).ok(),
            "preload" => f.preload = true,
            "multiple" => f.multiple = true,
            "full" => f.full = true,
            "reveal" => f.reveal = true,
            "live" => f.live = true,
            _ => {}
        }
    }
    Some(f)
}

fn expr_text(toks: &[Tok]) -> String {
    let mut s = String::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && t.sp {
            s.push(' ');
        }
        if t.k == TK::Str {
            s.push('"');
            s.push_str(&str_of(t));
            s.push('"');
        } else {
            s.push_str(&t.v);
        }
    }
    s
}

fn read_column(md: &Model, line: &Node, i: usize) -> Option<Column> {
    let mut p = P::new(&line.toks, line.line);
    let mut c = Column { key: format!("c{}", i), ..Default::default() };
    let start = p.i;
    if p.is_any_name() && p.is_op_at(":", 1) {
        let k = p.next().ok()?.v.clone();
        p.next().ok()?;
        c.expr = p.expr(0).ok();
        c.text = k;
    } else {
        c.expr = p.unary().ok();
        c.text = expr_text(&line.toks[start..p.i]);
        if let Some(Expr::Name(n, _)) = &c.expr {
            if md.field(n).is_some() || matches!(n.as_str(), "id" | "created_at" | "updated_at") {
                c.field = Some(n.clone());
            }
        }
    }
    while !p.eof() {
        if let Some(s) = take_str(&mut p) {
            c.label = Some(s);
            continue;
        }
        let w = match p.expect_name() {
            Ok(w) => w.v.clone(),
            Err(_) => break,
        };
        match w.as_str() {
            "disabled" => {
                if p.is_name("if") {
                    p.next().ok();
                    c.disabled = p.expr(0).ok();
                }
            }
            "color" => c.color = p.primary().ok(),
            "date" => c.date = take_str(&mut p),
            "empty" => c.empty = take_str(&mut p),
            "limit" => c.limit = p.next().ok().and_then(|t| t.v.parse().ok()),
            f => c.flags.push(f.to_string()),
        }
    }
    if let Some(e) = &c.expr {
        let l = e.line();
        if c.has("sort") {
            c.sort_args = Some((Arg { e: e.clone(), desc: false, nulls_first: None }, Arg { e: e.clone(), desc: true, nulls_first: None }));
        }
        if c.has("search") {
            let q = Arg { e: Expr::Name("__q".into(), l), desc: false, nulls_first: None };
            c.search = Some(Expr::Call(Box::new(Expr::Member(Box::new(e.clone()), "contains".into(), false, l)), vec![q], vec![], l));
        }
    }
    for k in &line.kids {
        if k.toks[0].is_name("on") {
            let mut errs = Vec::new();
            c.on_change = build_block(&k.kids, &mut errs);
        }
    }
    Some(c)
}

/// Names a form reads in its conditions, options, help and defaults: changing them updates the form.
pub fn live_fields(f: &Form) -> Vec<String> {
    let names: Vec<String> = f.sections.iter().flat_map(|s| s.fields.iter().map(|x| x.name.clone())).collect();
    let mut used = std::collections::HashSet::new();
    let mut walk = |e: &Expr| collect_names(e, &mut used);
    for s in &f.sections {
        if let Some(e) = &s.cond {
            walk(e);
        }
        for x in &s.fields {
            for e in [&x.options, &x.help, &x.default].into_iter().flatten() {
                walk(e);
            }
            for c in [&x.required, &x.disabled, &x.hidden].into_iter().flatten() {
                if let Cond::If(e) = c {
                    walk(e);
                }
            }
        }
    }
    let mut out: Vec<String> = names.iter().filter(|n| used.contains(n.as_str())).cloned().collect();
    for s in &f.sections {
        for x in &s.fields {
            if (x.live || !x.reset.is_empty()) && !out.contains(&x.name) {
                out.push(x.name.clone());
            }
        }
    }
    out
}

fn collect_names(e: &Expr, out: &mut std::collections::HashSet<String>) {
    match e {
        Expr::Name(n, _) => {
            out.insert(n.clone());
        }
        Expr::Str(segs, _) => {
            for s in segs {
                if let StrSeg::Expr(x) = s {
                    collect_names(x, out);
                }
            }
        }
        Expr::Lambda(_, b, _) | Expr::Not(b, _) | Expr::Neg(b, _) | Expr::Spread(b, _) => collect_names(b, out),
        Expr::Member(o, _, _, _) => collect_names(o, out),
        Expr::Call(f, args, kw, _) => {
            collect_names(f, out);
            for a in args {
                collect_names(&a.e, out);
            }
            for (_, x) in kw {
                collect_names(x, out);
            }
        }
        Expr::Index(a, b, _) | Expr::Bin(_, a, b, _) | Expr::Iff(a, b, _) | Expr::AssignE(a, b, _) => {
            collect_names(a, out);
            collect_names(b, out);
        }
        Expr::Tern(a, b, c, _) => {
            collect_names(a, out);
            collect_names(b, out);
            collect_names(c, out);
        }
        Expr::List(xs, _) | Expr::Tuple(xs, _) => {
            for x in xs {
                collect_names(x, out);
            }
        }
        Expr::Map(kv, _) => {
            for (_, x) in kv {
                collect_names(x, out);
            }
        }
        Expr::Range(a, b, _) => {
            if let Some(a) = a {
                collect_names(a, out);
            }
            if let Some(b) = b {
                collect_names(b, out);
            }
        }
        Expr::Pick(o, _, _) => collect_names(o, out),
        _ => {}
    }
}
