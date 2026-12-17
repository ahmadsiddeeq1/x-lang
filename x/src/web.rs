// The web target. Screens, sheets and components compile to one JavaScript file (app.js) that runs on the
// browser runtime in web/x.js and web/x.css. `x run` serves it beside the API and `x build web` writes it to
// dist/web. The view grammar here follows check_view and check_mods in check.rs.

use crate::ast::*;
use crate::check::{walk_e, walk_s, ELEMENTS, MOD_ARGS, MOD_FLAGS, UI_COLORS};
use crate::lexer::{Node, TK};
use crate::parser::{build_block, parse_stmt, parse_word, str_lit_text, P, R};
use crate::program::{snake, Program, UiDef, UiState};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const RUNTIME_JS: &str = include_str!("web/x.js");
pub const RUNTIME_CSS: &str = include_str!("web/x.css");

/// A compiled web app: its page and its own script. The runtime files are the same for every app.
pub struct Site {
    pub index: String,
    pub app_js: String,
    /// What the compiler could not turn into JavaScript (rare: the checks have passed).
    pub warnings: Vec<String>,
}

pub struct Opts {
    /// Where the API is: "" when one server serves both, or a URL such as https://api.example.com.
    pub api: String,
    /// Development: the page shows the problems `x run` finds and reloads when the sources change.
    pub dev: bool,
    /// Changes whenever the sources do.
    pub build: String,
}

/// The program has screens.
pub fn has_screens(prog: &Program) -> bool {
    prog.uis.iter().any(|u| u.kind == "screen")
}

/// The program targets the web and has screens to show there.
pub fn wants_web(prog: &Program) -> bool {
    prog.app.targets.iter().any(|t| t == "web") && has_screens(prog)
}

/// A JavaScript string literal.
fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// The JavaScript name of a local variable.
fn local(n: &str) -> String {
    format!("v_{}", n)
}

fn key(ui: &UiDef) -> usize {
    ui as *const UiDef as usize
}

fn lit_text(segs: &[StrSeg]) -> String {
    let mut s = String::new();
    for x in segs {
        if let StrSeg::Lit(t) = x {
            s.push_str(t);
        }
    }
    s
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::Null => "null".into(),
        Lit::Bool(b) => b.to_string(),
        Lit::Int(n) if *n < 0 => format!("({})", n),
        Lit::Int(n) => n.to_string(),
        Lit::Num(f) if !f.is_finite() => "null".into(),
        Lit::Num(f) if *f < 0.0 => format!("({})", f),
        Lit::Num(f) => format!("{}", f),
        Lit::Dur(ms) => format!("X.dur({})", ms),
        Lit::Size(n) => n.to_string(),
        Lit::Pct(p) => format!("{}", p),
        Lit::Regex(r) => {
            let end = r.rfind('/').unwrap_or(0);
            let (pat, flags) = if end >= 1 { (&r[1..end], &r[end + 1..]) } else { (r.as_str(), "") };
            format!("X.re({}, {})", js(pat), js(flags))
        }
        Lit::Color(c) => js(c),
    }
}

pub(crate) fn has_api(e: &Expr) -> bool {
    let mut found = false;
    walk_e(e, false, &mut |x| {
        if matches!(x, Expr::Api(_)) {
            found = true
        }
    }, &mut |_| {});
    found
}

pub(crate) fn calls_builtin(body: &[Stmt], name: &str) -> bool {
    let mut found = false;
    for s in body {
        walk_s(s, false, &mut |x| {
            if let Expr::Call(c, _, _, _) = x {
                if matches!(c.as_ref(), Expr::Name(n, _) if n == name) {
                    found = true;
                }
            }
        }, &mut |_| {});
    }
    found
}

/// `photo.url` in a pick is sent as photo_url.
pub(crate) fn path_key(e: &Expr) -> String {
    match e {
        Expr::Name(n, _) => n.clone(),
        Expr::Member(o, n, _, _) => format!("{}_{}", path_key(o), n),
        _ => "value".into(),
    }
}

/// Methods whose argument is worked out per item: `xs.filter(done)`, `xs.sum(price * qty)`.
pub(crate) const ITEM_ARGS: &[&str] = &[
    "count", "len", "length", "first", "map", "filter", "where", "find", "any", "all", "none", "sum", "min", "max", "avg", "sort",
    "order", "unique", "group", "to_map", "remove",
];
const BUILTIN_FNS: &[&str] = &["max", "min", "round", "floor", "ceil", "abs", "clamp", "compact", "time_ago", "log", "list"];
const SERVER_FNS: &[&str] = &["given", "changed", "login", "logout", "logout_others", "revoke_tokens"];
pub(crate) const RTL: &[&str] = &["ar", "fa", "he", "ur", "ku", "ckb", "ps", "yi", "dv", "sd", "ug"];

struct Scope {
    names: Vec<String>,
    /// The parameter holding the item, in a list method's argument: bare names read the item's fields first.
    it: Option<String>,
}

struct Lvl<'a> {
    ui: &'a UiDef,
    inst: String,
    idx: usize,
}

struct Cx<'a> {
    /// The screen or sheet, then the components nested in it, outermost first.
    levels: Vec<Lvl<'a>>,
    scopes: Vec<Scope>,
    /// Inside an async function: API calls and async fns are awaited.
    is_async: bool,
    /// A screen's own data: API calls skip endpoints that need sign-in while no one is signed in.
    auto: bool,
    /// Compiling an enum's fn: bare names read the value's columns.
    self_enum: Option<&'a EnumDef>,
    /// The instance actions run on.
    inst: String,
}

impl<'a> Cx<'a> {
    fn new() -> Cx<'a> {
        Cx { levels: Vec::new(), scopes: Vec::new(), is_async: false, auto: false, self_enum: None, inst: "null".into() }
    }
    fn is_local(&self, n: &str) -> bool {
        self.scopes.iter().any(|s| s.names.iter().any(|x| x == n))
    }
    fn push(&mut self, names: Vec<String>) {
        self.scopes.push(Scope { names, it: None });
    }
    fn pop(&mut self) {
        self.scopes.pop();
    }
    /// A UI level's derived value: its level and expression.
    fn derived(&self, n: &str) -> Option<(usize, &'a Expr)> {
        for l in self.levels.iter().rev() {
            if l.ui.states.iter().any(|s| s.name == n) || l.ui.params.iter().any(|p| p.name == n) {
                return None;
            }
            if let Some(d) = l.ui.derived.iter().find(|d| d.0 == n) {
                return Some((l.idx, &d.1));
            }
        }
        None
    }
    fn state(&self, n: &str) -> Option<(String, &'a UiState)> {
        for l in self.levels.iter().rev() {
            if let Some(s) = l.ui.states.iter().find(|s| s.name == n) {
                return Some((l.inst.clone(), s));
            }
            if l.ui.params.iter().any(|p| p.name == n) || l.ui.derived.iter().any(|d| d.0 == n) {
                return None;
            }
        }
        None
    }
}

enum Hit<'a> {
    Val(String),
    Fn(usize, &'a FnDef, bool),
}

struct Gen<'a> {
    prog: &'a Program,
    enum_values: HashSet<&'a str>,
    async_fns: HashSet<(usize, String)>,
    /// The app has messages: literal UI text goes through X.tr.
    tr: bool,
    consts: Vec<&'a str>,
    gfns: Vec<&'a str>,
    /// Endpoints the app calls: program index to table index.
    ep_map: HashMap<usize, usize>,
    eps: Vec<usize>,
    uid: usize,
    it_depth: usize,
    warnings: Vec<String>,
    /// The file and line being compiled, for warnings.
    file: usize,
    line: u32,
    /// `native js` fns whose code waits (`await`): calls to them are awaited.
    native_async: HashSet<String>,
}

/// The `native js` code of a fn, if it has one.
fn native_js<'p>(prog: &'p Program, name: &str) -> Option<&'p str> {
    prog.natives.get(name)?.iter().find(|n| n.lang == "js").map(|n| n.code.as_str())
}

fn waits(code: &str) -> bool {
    code.match_indices("await").any(|(i, _)| {
        let before = code[..i].chars().next_back().map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '$'));
        let after = code[i + 5..].chars().next().map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '$'));
        before && after
    })
}

pub fn build(prog: &Program, o: &Opts) -> Site {
    let mut g = Gen {
        prog,
        enum_values: prog.enums.iter().flat_map(|e| e.values.iter().map(|v| v.name.as_str())).collect(),
        async_fns: HashSet::new(),
        tr: false,
        consts: Vec::new(),
        gfns: Vec::new(),
        ep_map: HashMap::new(),
        eps: Vec::new(),
        uid: 0,
        it_depth: 0,
        warnings: Vec::new(),
        file: 0,
        line: 0,
        native_async: prog.natives.keys().filter(|k| native_js(prog, k).map_or(false, waits)).cloned().collect(),
    };
    g.find_async();
    let (msgs, tr) = messages(prog);
    g.tr = !tr.is_empty();
    let mut out = String::from("\"use strict\";\n(function () {\nconst E = X.e, C = X.c;\n");
    // native js fns, as written
    let mut natives: Vec<&String> = prog.natives.keys().collect();
    natives.sort();
    for name in natives {
        if let (Some(code), Some(f)) = (native_js(prog, name), prog.xfns.get(name)) {
            let params: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
            let indented: String = code.lines().map(|l| format!("  {}\n", l)).collect();
            out.push_str(&format!("{}function n_{}({}) {{\n{}}}\n", if g.native_async.contains(name) { "async " } else { "" }, name, params.join(", "), indented));
        }
    }
    for e in &prog.enums {
        if !e.name.contains('.') {
            out.push_str(&format!("const T_{} = X.enumType({});\n", e.name, js(&e.name)));
        }
    }
    for u in prog.uis.iter().filter(|u| u.kind == "component") {
        let mut cx = Cx::new();
        let f = g.factory(&mut cx, u);
        out.push_str(&format!("const c_{} = {};\n", u.name, f));
    }
    let routes = routes(prog);
    for u in prog.uis.iter().filter(|u| u.kind == "screen") {
        let mut cx = Cx::new();
        let f = g.factory(&mut cx, u);
        let route = routes.get(&u.name).cloned().unwrap_or_default();
        out.push_str(&format!("X.screen({}, {{route: {}, params: {}}}, {});\n", js(&u.name), js(&route), params_json(&u.params), f));
    }
    for u in prog.uis.iter().filter(|u| u.kind == "sheet") {
        let mut cx = Cx::new();
        let f = g.factory(&mut cx, u);
        let h = u.height.as_deref().map(js).unwrap_or_else(|| "null".into());
        out.push_str(&format!("X.sheet({}, {{height: {}, params: {}}}, {});\n", js(&u.name), h, params_json(&u.params), f));
    }
    let enums = g.enums_js();
    // constants and top-level fns that the screens use, and the ones those use
    let (mut done_c, mut done_f) = (HashSet::new(), HashSet::new());
    loop {
        if let Some(c) = g.consts.iter().copied().find(|c| !done_c.contains(*c)) {
            done_c.insert(c);
            let mut cx = Cx::new();
            let e = &prog.consts[c];
            let body = g.expr(&mut cx, e);
            out.push_str(&format!("function K_{}() {{ return {}; }}\n", c, body));
            continue;
        }
        if let Some(n) = g.gfns.iter().copied().find(|f| !done_f.contains(*f)) {
            done_f.insert(n);
            let f = &prog.fns[n];
            let s = g.gfn(f);
            out.push_str(&s);
            continue;
        }
        break;
    }
    let home = routes
        .iter()
        .find(|r| r.1 == "/")
        .map(|r| r.1.clone())
        .or_else(|| prog.uis.iter().find(|u| u.kind == "screen").and_then(|u| routes.get(&u.name).cloned()))
        .unwrap_or_else(|| "/".into());
    let login = login_route(prog, &routes);
    let desc = g.app_desc(o, enums, login, home, &msgs, &tr);
    out.push_str(&format!("X.start({});\n}})();\n", desc));
    Site { index: index_html(prog, &o.build), app_js: out, warnings: g.warnings }
}

/// The service worker at /x-sw.js: it keeps the app's page and scripts for offline use (the runtime keeps
/// the API replies it has read). A new build replaces the old copies. Pages under `skip` (the admin panel)
/// are left to the network.
pub fn service_worker(build: &str, skip: &[String]) -> String {
    let skip: Vec<String> = skip.iter().map(|s| js(s)).collect();
    format!(
        r#""use strict";
const V = {build}, SHELL = "x-shell-" + V, SKIP = [{skip}];
const ASSETS = ["/_x/x.js?v=" + V, "/_x/x.css?v=" + V, "/_x/app.js?v=" + V];
self.addEventListener("install", (e) => {{
  e.waitUntil((async () => {{
    const c = await caches.open(SHELL);
    const page = await fetch("/", {{ headers: {{ Accept: "text/html" }}, cache: "no-store" }});
    if (page.ok) await c.put("/", page);
    await c.addAll(ASSETS);
    await self.skipWaiting();
  }})());
}});
self.addEventListener("activate", (e) => {{
  e.waitUntil((async () => {{
    for (const k of await caches.keys()) if (k.startsWith("x-shell-") && k !== SHELL) await caches.delete(k);
    await self.clients.claim();
  }})());
}});
self.addEventListener("fetch", (e) => {{
  const r = e.request;
  if (r.method !== "GET") return;
  const u = new URL(r.url);
  if (u.origin !== location.origin) return;
  if (r.mode === "navigate") {{
    if (SKIP.some((p) => u.pathname === p || u.pathname.startsWith(p + "/"))) return;
    e.respondWith((async () => {{
      try {{
        return await fetch(r);
      }} catch (err) {{
        const c = await caches.open(SHELL);
        return (await c.match("/")) || Response.error();
      }}
    }})());
    return;
  }}
  if (u.pathname.startsWith("/_x/") && u.searchParams.has("v")) {{
    e.respondWith((async () => {{
      const c = await caches.open(SHELL);
      const hit = await c.match(r);
      if (hit) return hit;
      const res = await fetch(r);
      if (res.ok && u.searchParams.get("v") === V) c.put(r, res.clone());
      return res;
    }})());
  }}
}});
"#,
        build = js(build),
        skip = skip.join(", ")
    )
}

/// Each screen's route: its own, or one made from its name and params.
/// The screen that signs people in: `need_login()` goes there.
pub(crate) fn login_route(prog: &Program, routes: &BTreeMap<String, String>) -> Option<String> {
    for (name, r) in routes {
        let low = r.to_lowercase();
        if ["login", "signin", "sign-in", "sign_in"].iter().any(|w| low.contains(w)) {
            return Some(r.clone());
        }
        let _ = name;
    }
    let logs_in: Vec<&Endpoint> = prog.endpoints.iter().filter(|e| calls_builtin(&e.body, "login")).collect();
    for u in prog.uis.iter().filter(|u| u.kind == "screen") {
        let mut hit = false;
        for f in &u.fns {
            let mut visit = |x: &Expr| {
                if let Expr::Api(c) = x {
                    let path: Vec<String> = c
                        .segs
                        .iter()
                        .filter_map(|s| match s {
                            ApiSeg::Lit(t) => Some(t.clone()),
                            ApiSeg::Expr(_) => None,
                        })
                        .collect();
                    if logs_in.iter().any(|e| e.method.eq_ignore_ascii_case(&c.method) && e.segs == path) {
                        hit = true;
                    }
                }
            };
            if let FnBody::Block(b) = &f.body {
                for s in b {
                    walk_s(s, false, &mut visit, &mut |_| {});
                }
            }
        }
        if hit {
            return routes.get(&u.name).cloned();
        }
    }
    None
}

pub(crate) fn routes(prog: &Program) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for u in prog.uis.iter().filter(|u| u.kind == "screen") {
        let r = match &u.route {
            Some(r) => r.clone(),
            None => {
                let mut r = format!("/{}", snake(&u.name).replace('_', "-"));
                for p in &u.params {
                    r.push_str(&format!("/:{}", p.name));
                }
                r
            }
        };
        out.insert(u.name.clone(), r);
    }
    out
}

fn params_json(ps: &[Field]) -> String {
    let items: Vec<String> = ps
        .iter()
        .map(|p| {
            let t = match &p.ty {
                Some(TypeRef::Named(n, _)) => n.clone(),
                _ => String::new(),
            };
            format!("[{}, {}]", js(&p.name), js(&t))
        })
        .collect();
    format!("[{}]", items.join(", "))
}

fn index_html(prog: &Program, build: &str) -> String {
    let loc = if prog.app.locale.is_empty() { "en" } else { prog.app.locale.as_str() };
    let dir = if RTL.contains(&loc) { "rtl" } else { "ltr" };
    let mut title: String = prog.app.name.clone();
    if let Some(c) = title.get(0..1) {
        title = format!("{}{}", c.to_uppercase(), &title[1..]);
    }
    if title.is_empty() {
        title = "App".into();
    }
    let brand = prog.color_values.iter().find(|c| c.0 == "brand").map(|c| c.1.clone()).unwrap_or_else(|| "#6C3BFF".into());
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    // the tab icon: the app's first letter on its brand color
    let letter: String = title.chars().next().map(|c| c.to_string()).unwrap_or_default();
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 64 64'><rect width='64' height='64' rx='14' fill='{}'/><text x='32' y='44' font-family='system-ui,sans-serif' font-size='36' font-weight='700' fill='white' text-anchor='middle'>{}</text></svg>",
        esc(&brand),
        esc(&letter)
    );
    let icon = svg.replace('%', "%25").replace('#', "%23").replace('<', "%3C").replace('>', "%3E").replace('"', "%22");
    format!(
        "<!DOCTYPE html>
<html lang=\"{}\" dir=\"{}\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">
<meta name=\"theme-color\" content=\"{}\">
<title>{}</title>
<link rel=\"icon\" href=\"data:image/svg+xml,{}\">
<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Material+Symbols+Rounded:opsz,wght,FILL,GRAD@20..48,400,0..1,0&display=block\">
<link rel=\"stylesheet\" href=\"/_x/x.css?v={}\">
</head>
<body>
<div id=\"x-app\"></div>
<noscript>This app needs JavaScript.</noscript>
<script src=\"/_x/x.js?v={}\"></script>
<script src=\"/_x/app.js?v={}\"></script>
</body>
</html>
",
        esc(loc),
        dir,
        esc(&brand),
        esc(&title),
        icon,
        esc(build),
        esc(build),
        esc(build)
    )
}

impl<'a> Gen<'a> {
    /// `src/screens.x:12`, where a warning points.
    fn at(&self, line: u32) -> String {
        match self.prog.files.get(self.file) {
            Some(f) => format!("{}:{}", f, line),
            None => format!("line {}", line),
        }
    }

    fn warn(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        if !self.warnings.contains(&m) {
            self.warnings.push(m);
        }
    }

    fn next_uid(&mut self) -> usize {
        self.uid += 1;
        self.uid
    }

    fn use_const(&mut self, n: &'a str) {
        if !self.consts.contains(&n) {
            self.consts.push(n);
        }
    }

    fn use_gfn(&mut self, n: &'a str) {
        if !self.gfns.contains(&n) {
            self.gfns.push(n);
        }
    }

    /// Marks the fns that call the API, or call fns that do: those are async and awaited.
    fn find_async(&mut self) {
        fn collect<'b>(ui: &'b UiDef, chain: &mut Vec<&'b UiDef>, out: &mut Vec<Vec<&'b UiDef>>) {
            chain.push(ui);
            out.push(chain.clone());
            for c in &ui.comps {
                collect(c, chain, out);
            }
            chain.pop();
        }
        let mut chains = Vec::new();
        for u in &self.prog.uis {
            collect(u, &mut Vec::new(), &mut chains);
        }
        loop {
            let mut changed = false;
            for chain in &chains {
                let ui = *chain.last().unwrap();
                for f in &ui.fns {
                    let k = (key(ui), f.name.clone());
                    if self.async_fns.contains(&k) {
                        continue;
                    }
                    let mut names: Vec<String> = Vec::new();
                    let mut api = false;
                    {
                        let mut fe = |e: &Expr| match e {
                            Expr::Api(_) => api = true,
                            Expr::Call(f, _, _, _) if matches!(&**f, Expr::Member(_, m, _, _) if m == "pick") => api = true,
                            Expr::Name(n, _) => names.push(n.clone()),
                            _ => {}
                        };
                        match &f.body {
                            FnBody::Expr(e) => walk_e(e, false, &mut fe, &mut |_| {}),
                            FnBody::Block(b) => {
                                for s in b {
                                    walk_s(s, false, &mut fe, &mut |_| {});
                                }
                            }
                            FnBody::None => {}
                        }
                    }
                    let mut hit = api || names.iter().any(|n| self.native_async.contains(n));
                    if !hit {
                        'names: for n in &names {
                            for u in chain.iter().rev() {
                                if u.fns.iter().any(|g| &g.name == n) {
                                    if self.async_fns.contains(&(key(u), n.clone())) {
                                        hit = true;
                                        break 'names;
                                    }
                                    continue 'names;
                                }
                                if u.params.iter().any(|p| &p.name == n) || u.states.iter().any(|s| &s.name == n) || u.derived.iter().any(|d| &d.0 == n) {
                                    continue 'names;
                                }
                            }
                        }
                    }
                    if hit {
                        self.async_fns.insert(k);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    // ------------------------------------------------------------ screens, sheets and components

    /// `function ($0) { ...; return function () { return view; }; }`: the state, data, fns and view of one block.
    fn factory(&mut self, cx: &mut Cx<'a>, ui: &'a UiDef) -> String {
        self.file = ui.file;
        let idx = cx.levels.len();
        let inst = format!("${}", idx);
        cx.levels.push(Lvl { ui, inst: inst.clone(), idx });
        let saved_inst = std::mem::replace(&mut cx.inst, inst.clone());
        let saved_scopes = std::mem::take(&mut cx.scopes);
        let mut o = format!("function ({}) {{\n", inst);
        for c in &ui.comps {
            let f = self.factory(cx, c);
            o.push_str(&format!("const c{}_{} = {};\n", idx + 1, c.name, f));
        }
        for (name, e, _) in &ui.derived {
            let d = self.derived(cx, idx, &inst, name, e);
            o.push_str(&d);
        }
        for f in &ui.fns {
            let s = self.ui_fn(cx, idx, ui, f);
            o.push_str(&s);
        }
        for st in &ui.states {
            let init = self.state_init(cx, st);
            o.push_str(&format!("{}.s.{} = {};\n", inst, st.name, init));
        }
        let views: Vec<String> = ui.views.iter().filter_map(|n| self.view(cx, n)).collect();
        let root = if views.len() == 1 { views[0].clone() } else { format!("E(\"col\", {{}}, [{}])", views.join(",\n")) };
        o.push_str(&format!("return function () {{\nreturn {};\n}};\n}}", root));
        cx.scopes = saved_scopes;
        cx.inst = saved_inst;
        cx.levels.pop();
        o
    }

    /// A state's first value; a bare value of the state's enum becomes that value.
    fn state_init(&mut self, cx: &mut Cx<'a>, st: &UiState) -> String {
        if let (Some(TypeRef::Named(tn, _)), Expr::Name(n, _)) = (&st.ty, &st.init) {
            if let Some(ed) = self.prog.enum_def(tn) {
                if ed.has(n) {
                    return format!("X.get(T_{}, {})", tn, js(n));
                }
            }
        }
        self.expr(cx, &st.init)
    }

    fn derived(&mut self, cx: &mut Cx<'a>, idx: usize, inst: &str, name: &str, e: &Expr) -> String {
        let saved = (cx.is_async, cx.auto);
        let out = if !has_api(e) {
            cx.is_async = false;
            cx.auto = false;
            format!("const d{}_{} = () => {};\n", idx, name, self.expr(cx, e))
        } else if let Expr::Api(call) = e {
            if call.paged {
                cx.is_async = true;
                cx.auto = true;
                let deps = self.deps(cx, e, name);
                let fetch = self.api_call(cx, call, Some("pg$"));
                cx.is_async = false;
                cx.auto = false;
                let first = match call.opts.first() {
                    Some(f) => format!(", (r$) => X.callv({}, [r$])", self.expr(cx, f)),
                    None => String::new(),
                };
                format!("const d{}_{} = {}.paged(() => [{}], async (pg$) => {}{});\n", idx, name, inst, deps, fetch, first)
            } else {
                self.load(cx, idx, inst, name, e)
            }
        } else {
            self.load(cx, idx, inst, name, e)
        };
        cx.is_async = saved.0;
        cx.auto = saved.1;
        out
    }

    fn load(&mut self, cx: &mut Cx<'a>, idx: usize, inst: &str, name: &str, e: &Expr) -> String {
        cx.is_async = true;
        cx.auto = true;
        let deps = self.deps(cx, e, name);
        let body = self.expr(cx, e);
        format!("const d{}_{} = {}.load(() => [{}], async () => {});\n", idx, name, inst, deps, body)
    }

    /// The states, params and derived values an expression reads: when one changes, its data loads again. A
    /// paged call's `on_first(...)` only runs on the reply, so what it reads or sets is not an input.
    fn deps(&mut self, cx: &mut Cx<'a>, e: &Expr, own: &str) -> String {
        let mut names: Vec<String> = Vec::new();
        let parts: Vec<&Expr> = match e {
            Expr::Api(call) if call.paged => call
                .segs
                .iter()
                .filter_map(|s| if let ApiSeg::Expr(x) = s { Some(x) } else { None })
                .chain(call.args.iter().map(|a| &a.e))
                .chain(call.kwargs.iter().map(|(_, x)| x))
                .collect(),
            _ => vec![e],
        };
        for part in parts {
            walk_e(part, false, &mut |x| {
                if let Expr::Name(n, _) = x {
                    if !names.contains(n) {
                        names.push(n.clone());
                    }
                }
            }, &mut |_| {});
        }
        let mut out = Vec::new();
        for n in names {
            if n == own {
                continue;
            }
            if let Some(v) = self.level_value(cx, &n) {
                out.push(v);
            }
        }
        out.join(", ")
    }

    fn level_value(&self, cx: &Cx<'a>, n: &str) -> Option<String> {
        if cx.is_local(n) {
            return None;
        }
        for l in cx.levels.iter().rev() {
            if l.ui.params.iter().any(|p| p.name == n) {
                return Some(format!("{}.p.{}", l.inst, n));
            }
            if l.ui.states.iter().any(|s| s.name == n) {
                return Some(format!("{}.s.{}", l.inst, n));
            }
            if l.ui.derived.iter().any(|d| d.0 == n) {
                return Some(format!("d{}_{}()", l.idx, n));
            }
            if l.ui.fns.iter().any(|f| f.name == n) {
                return None;
            }
        }
        None
    }

    fn ui_fn(&mut self, cx: &mut Cx<'a>, idx: usize, ui: &'a UiDef, f: &'a FnDef) -> String {
        let is_async = self.async_fns.contains(&(key(ui), f.name.clone()));
        let saved = (cx.is_async, cx.auto);
        cx.is_async = is_async;
        cx.auto = false;
        let (params, body) = self.fn_parts(cx, f);
        cx.is_async = saved.0;
        cx.auto = saved.1;
        format!("{}function f{}_{}({}) {{\n{}}}\n", if is_async { "async " } else { "" }, idx, f.name, params, body)
    }

    /// A fn's parameter list and body: defaults first, then the body, whose last expression is the result.
    fn fn_parts(&mut self, cx: &mut Cx<'a>, f: &FnDef) -> (String, String) {
        let names: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let mut pre = String::new();
        cx.push(names.clone());
        for p in &f.params {
            if let Some(d) = &p.default {
                let v = self.expr(cx, d);
                pre.push_str(&format!("if ({} === undefined) {} = {};\n", local(&p.name), local(&p.name), v));
            }
        }
        cx.pop();
        let body = match &f.body {
            FnBody::Expr(e) => {
                cx.push(names.clone());
                let b = format!("return {};\n", self.expr(cx, e));
                cx.pop();
                b
            }
            FnBody::Block(b) => self.body(cx, b, true, &names),
            FnBody::None => String::new(),
        };
        (names.iter().map(|n| local(n)).collect::<Vec<_>>().join(", "), pre + &body)
    }

    fn gfn(&mut self, f: &FnDef) -> String {
        self.file = f.file;
        let mut cx = Cx::new();
        let (params, body) = self.fn_parts(&mut cx, f);
        format!("function g_{}({}) {{\n{}}}\n", f.name, params, body)
    }

    // ------------------------------------------------------------ views

    fn view(&mut self, cx: &mut Cx<'a>, n: &Node) -> Option<String> {
        let t = n.toks.first()?;
        if t.is_name("on") {
            return None;
        }
        match self.view_node(cx, n) {
            Ok(s) => Some(s),
            Err(e) => {
                self.warn(format!("{}: {}", self.at(e.line), e.msg));
                Some("null".into())
            }
        }
    }

    fn view_node(&mut self, cx: &mut Cx<'a>, n: &Node) -> R<String> {
        let t = &n.toks[0];
        let mut p = P::new(&n.toks, n.line);
        let el = if t.k == TK::Name { t.v.as_str() } else { "" };
        let mut props: Vec<(String, String)> = Vec::new();
        let mut kids: Vec<String> = Vec::new();
        let mut cond: Option<String> = None;
        let kind = match ELEMENTS.iter().find(|e| e.0 == el) {
            Some(e) => e.1,
            None => {
                if el.chars().next().map_or(false, |c| c.is_ascii_uppercase()) {
                    return self.component(cx, n, &mut p);
                }
                return Ok("null".into());
            }
        };
        p.next()?;
        match kind {
            "expr" => {
                let e = p.expr(2)?;
                match el {
                    "image" => props.push(("src".into(), self.expr(cx, &e))),
                    "avatar" => props.push(("user".into(), self.expr(cx, &e))),
                    _ => kids.push(self.ui_text(cx, &e)),
                }
            }
            "word" => {
                let name = if p.is_op("(") {
                    let e = p.primary()?;
                    self.expr(cx, &e)
                } else {
                    js(&parse_word(&mut p)?)
                };
                props.push(("name".into(), name));
            }
            "list" => {
                let src = p.expr(2)?;
                if !p.is_name("as") {
                    return p.err("list takes 'source as name'");
                }
                p.next()?;
                let var = p.expect_name()?.v.clone();
                props.push(("src".into(), self.expr(cx, &src)));
                self.mods(cx, &mut p, el, &mut props, &mut cond)?;
                cx.push(vec![var.clone()]);
                let mut empty = None;
                let mut item = Vec::new();
                for k in &n.kids {
                    if k.toks.first().map_or(false, |t| t.is_name("on")) {
                        self.on_child(cx, k, &mut props);
                    } else if k.toks.first().map_or(false, |t| t.is_name("empty")) {
                        empty = self.view(cx, k);
                    } else if let Some(s) = self.view(cx, k) {
                        item.push(s);
                    }
                }
                cx.pop();
                props.push(("item".into(), format!("({}, i$) => [{}]", local(&var), item.join(",\n"))));
                if let Some(e) = empty {
                    props.push(("empty".into(), e));
                }
                return Ok(when(cond, elem(el, &props, &[])));
            }
            "for" => {
                let v1 = p.expect_name()?.v.clone();
                let mut v2 = None;
                if p.is_op(",") {
                    p.next()?;
                    v2 = Some(p.expect_name()?.v.clone());
                }
                if !p.is_name("in") {
                    return p.err("expected 'in'");
                }
                p.next()?;
                let src = p.expr(2)?;
                let src = self.expr(cx, &src);
                let mut ignored = Vec::new();
                self.mods(cx, &mut p, el, &mut ignored, &mut cond)?;
                let mut names = vec![v1.clone()];
                names.extend(v2.clone());
                cx.push(names);
                let mut body = Vec::new();
                for k in &n.kids {
                    if let Some(s) = self.view(cx, k) {
                        body.push(s);
                    }
                }
                cx.pop();
                let second = v2.as_deref().map(local).unwrap_or_else(|| "i$".into());
                return Ok(when(cond, format!("X.each({}, ({}, {}) => [{}])", src, local(&v1), second, body.join(",\n"))));
            }
            "input" => {
                let nm = p.expect_name()?.v.clone();
                let st = cx.state(&nm);
                let kind = input_kind(st.as_ref().map(|s| s.1), &nm);
                let inst = st.map(|s| s.0).unwrap_or_else(|| cx.inst.clone());
                props.push(("bind".into(), format!("[{}, {}]", inst, js(&nm))));
                props.push(("kind".into(), js(kind)));
            }
            "seg" => {
                let nm = p.expect_name()?.v.clone();
                let st = cx.state(&nm);
                let enum_name = match st.as_ref().and_then(|s| s.1.ty.as_ref()) {
                    Some(TypeRef::Named(tn, _)) if self.prog.enum_def(tn).is_some() && !tn.contains('.') => Some(tn.clone()),
                    _ => None,
                };
                let inst = st.map(|s| s.0).unwrap_or_else(|| cx.inst.clone());
                let mut opts = Vec::new();
                while p.is_any_name() && p.peek_at(1).map_or(false, |x| x.k == TK::Str) {
                    let w = p.next()?.v.clone();
                    let label = str_lit_text(p.next()?);
                    let val = match &enum_name {
                        Some(e) => format!("X.get(T_{}, {})", e, js(&w)),
                        None => js(&w),
                    };
                    opts.push(format!("[{}, {}]", val, self.tr_text(&label)));
                }
                props.push(("bind".into(), format!("[{}, {}]", inst, js(&nm))));
                props.push(("opts".into(), format!("[{}]", opts.join(", "))));
            }
            "optnum" => {
                if p.peek().map_or(false, |x| x.k == TK::Num) {
                    let v = p.next()?.v.clone();
                    props.push(("n".into(), v));
                }
            }
            "empty" => {
                let icon = parse_word(&mut p)?;
                props.push(("icon".into(), js(&icon)));
                let mut texts = Vec::new();
                while p.peek().map_or(false, |x| x.k == TK::Str) || p.is_op("(") {
                    let e = p.primary()?;
                    texts.push(self.ui_text(cx, &e));
                }
                let mut it = texts.into_iter();
                props.push(("title".into(), it.next().unwrap_or_else(|| "\"\"".into())));
                if let Some(m) = it.next() {
                    props.push(("msg".into(), m));
                }
            }
            _ => {}
        }
        self.mods(cx, &mut p, el, &mut props, &mut cond)?;
        for k in &n.kids {
            if k.toks.first().map_or(false, |t| t.is_name("on")) {
                self.on_child(cx, k, &mut props);
            } else if let Some(s) = self.view(cx, k) {
                kids.push(s);
            }
        }
        Ok(when(cond, elem(el, &props, &kids)))
    }

    /// `Tile(c)`: a component, found among the nested ones first.
    fn component(&mut self, cx: &mut Cx<'a>, n: &Node, p: &mut P) -> R<String> {
        let name = n.toks[0].v.clone();
        let e = p.unary()?;
        let (args, kwargs) = match &e {
            Expr::Call(_, a, k, _) => (a.clone(), k.clone()),
            _ => return p.err(&format!("a component is used as {}(args)", name)),
        };
        let mut found: Option<(String, &'a UiDef)> = None;
        for l in cx.levels.iter().rev() {
            if let Some(c) = l.ui.comps.iter().find(|c| c.name == name) {
                found = Some((format!("c{}_{}", l.idx + 1, name), c));
                break;
            }
        }
        if found.is_none() {
            if let Some(c) = self.prog.uis.iter().find(|u| u.kind == "component" && u.name == name) {
                found = Some((format!("c_{}", name), c));
            }
        }
        let mut cond = None;
        let mut ignored = Vec::new();
        self.mods(cx, p, "component", &mut ignored, &mut cond)?;
        match found {
            Some((f, ui)) => {
                let props = self.props_for(cx, &ui.params, &args, &kwargs);
                Ok(when(cond, format!("C({}, {}, {})", f, js(&name), props)))
            }
            None => {
                self.warn(format!("{}: component {} has no web version", self.at(n.line), name));
                Ok("null".into())
            }
        }
    }

    /// Arguments matched to a block's params: positional ones in order, named ones by name, then defaults.
    fn props_for(&mut self, cx: &mut Cx<'a>, params: &[Field], args: &[Arg], kwargs: &[(String, Expr)]) -> String {
        let mut set: Vec<(String, String)> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if let Some(p) = params.get(i) {
                let v = self.expr(cx, &a.e);
                set.push((p.name.clone(), v));
            }
        }
        for (k, v) in kwargs {
            let x = self.expr(cx, v);
            set.retain(|s| &s.0 != k);
            set.push((k.clone(), x));
        }
        for p in params {
            if !set.iter().any(|s| s.0 == p.name) {
                if let Some(d) = &p.default {
                    let v = self.expr(cx, d);
                    set.push((p.name.clone(), v));
                }
            }
        }
        format!("{{{}}}", set.iter().map(|(k, v)| format!("{}: {}", js(k), v)).collect::<Vec<_>>().join(", "))
    }

    /// The modifiers after an element, and its `-> action`.
    fn mods(&mut self, cx: &mut Cx<'a>, p: &mut P, el: &str, props: &mut Vec<(String, String)>, cond: &mut Option<String>) -> R<()> {
        while !p.eof() {
            let t = p.peek().unwrap();
            if t.is_op("->") {
                p.next()?;
                let line = t.line;
                let rest = p.rest();
                let st = parse_stmt(rest, line)?;
                let a = self.action(cx, std::slice::from_ref(&st));
                props.push(("tap".into(), a));
                return Ok(());
            }
            if t.k == TK::Num {
                p.next()?;
                if matches!(el, "avatar" | "image" | "spinner") {
                    props.push(("size".into(), format!("[{}]", t.v)));
                } else {
                    props.push(("fs".into(), t.v.clone()));
                }
                continue;
            }
            if t.k == TK::Pct {
                p.next()?;
                props.push(("w".into(), js(&t.v)));
                continue;
            }
            if t.k != TK::Name {
                return p.err(&format!("unexpected '{}'", if t.k == TK::Str { "text" } else { t.v.as_str() }));
            }
            let w = t.v.as_str();
            if w == "if" {
                p.next()?;
                let e = p.expr(0)?;
                let c = self.cond(cx, &e);
                *cond = Some(match cond.take() {
                    Some(prev) => format!("({} && {})", prev, c),
                    None => c,
                });
                continue;
            }
            if MOD_FLAGS.contains(&w) {
                p.next()?;
                props.push((w.to_string(), "true".into()));
                continue;
            }
            if UI_COLORS.contains(&w) || self.prog.colors.contains(w) {
                p.next()?;
                props.push(("color".into(), js(w)));
                continue;
            }
            if MOD_ARGS.contains(&w) {
                p.next()?;
                let mut vals: Vec<String> = Vec::new();
                if p.is_op("(") && !p.peek().unwrap().sp {
                    p.next()?;
                    let (args, _) = p.args(")")?;
                    if w == "lines" && args.len() == 1 {
                        vals.push(self.lines(cx, &args[0].e));
                    } else {
                        for a in &args {
                            let x = if w == "hint" { self.ui_text(cx, &a.e) } else { self.expr(cx, &a.e) };
                            vals.push(x);
                        }
                    }
                } else if w == "lines" {
                    let e = p.expr(8)?;
                    vals.push(self.lines(cx, &e));
                } else if w == "bg" {
                    vals.push(js(&p.expect_name()?.v));
                } else if w == "avatar" {
                    let e = p.expr(2)?;
                    vals.push(self.expr(cx, &e));
                } else {
                    let e = p.primary()?;
                    let x = if w == "hint" { self.ui_text(cx, &e) } else { self.expr(cx, &e) };
                    vals.push(x);
                }
                let v = match w {
                    "pad" | "size" => format!("[{}]", vals.join(", ")),
                    _ => vals.into_iter().next().unwrap_or_else(|| "null".into()),
                };
                props.retain(|x| x.0 != w);
                props.push((w.to_string(), v));
                continue;
            }
            // an unknown modifier: the checks report it
            p.next()?;
        }
        Ok(())
    }

    /// `lines 2..4` or `lines 3`: the first and the most lines of a text box.
    fn lines(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        match e {
            Expr::Range(a, b, _) => {
                let lo = a.as_ref().map(|x| self.expr(cx, x)).unwrap_or_else(|| "1".into());
                let hi = b.as_ref().map(|x| self.expr(cx, x)).unwrap_or_else(|| "12".into());
                format!("[{}, {}]", lo, hi)
            }
            _ => {
                let n = self.expr(cx, e);
                format!("[{}, {}]", n, n)
            }
        }
    }

    /// An `on event -> action` line among an element's children.
    fn on_child(&mut self, cx: &mut Cx<'a>, k: &Node, props: &mut Vec<(String, String)>) {
        let st = match parse_stmt(&k.toks, k.line) {
            Ok(s) => s,
            Err(e) => {
                self.warn(format!("{}: {}", self.at(e.line), e.msg));
                return;
            }
        };
        if let Stmt::Ui(u, _) = &st {
            if u.kind != "on" {
                return;
            }
            let mut body: Vec<Stmt> = Vec::new();
            if let Some(a) = &u.act {
                body.push((**a).clone());
            }
            if !k.kids.is_empty() {
                let mut errs = Vec::new();
                body.extend(build_block(&k.kids, &mut errs));
            }
            let ev = match u.word.as_deref() {
                Some("tap") => "tap",
                Some("long_press") => "long_press",
                Some("change") => "change",
                Some(other) => {
                    self.warn(format!("{}: 'on {}' has no web version", self.at(k.line), other));
                    return;
                }
                None => return,
            };
            let a = self.action(cx, &body);
            props.retain(|x| x.0 != ev);
            props.push((ev.to_string(), a));
        }
    }

    /// An action: runs on a tap or an event, shows errors it doesn't catch, and refreshes the view after.
    fn action(&mut self, cx: &mut Cx<'a>, body: &[Stmt]) -> String {
        let b = self.async_body(cx, body);
        format!("() => X.run({}, async () => {{\n{}}})", cx.inst, b)
    }

    fn async_body(&mut self, cx: &mut Cx<'a>, body: &[Stmt]) -> String {
        let saved = (cx.is_async, cx.auto);
        cx.is_async = true;
        cx.auto = false;
        let b = self.body(cx, body, false, &[]);
        cx.is_async = saved.0;
        cx.auto = saved.1;
        b
    }

    /// Text shown in the UI: literal text is translated through the messages.
    fn ui_text(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        if let Expr::Str(segs, _) = e {
            if segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                return self.tr_text(&lit_text(segs));
            }
            return self.expr(cx, e);
        }
        format!("X.show({})", self.expr(cx, e))
    }

    fn tr_text(&self, t: &str) -> String {
        if self.tr {
            format!("X.tr({})", js(t))
        } else {
            js(t)
        }
    }

    // ------------------------------------------------------------ statements

    /// A function body: its own locals, then the statements; with `ret_last` the last expression is the result.
    fn body(&mut self, cx: &mut Cx<'a>, ss: &[Stmt], ret_last: bool, params: &[String]) -> String {
        cx.push(params.to_vec());
        let mut assigned: Vec<String> = Vec::new();
        for s in ss {
            walk_s(s, false, &mut |_| {}, &mut |x| {
                if let Stmt::Assign(ts, _, _, _) = x {
                    for t in ts {
                        if let Expr::Name(n, _) = t {
                            if !assigned.contains(n) {
                                assigned.push(n.clone());
                            }
                        }
                    }
                }
            });
        }
        let locals: Vec<String> = assigned.into_iter().filter(|n| !cx.is_local(n) && cx.state(n).is_none()).collect();
        if let Some(s) = cx.scopes.last_mut() {
            s.names.extend(locals.iter().cloned());
        }
        let mut out = String::new();
        if !locals.is_empty() {
            out.push_str(&format!("let {};\n", locals.iter().map(|n| local(n)).collect::<Vec<_>>().join(", ")));
        }
        out.push_str(&self.stmts(cx, ss, ret_last));
        cx.pop();
        out
    }

    fn stmts(&mut self, cx: &mut Cx<'a>, ss: &[Stmt], ret_last: bool) -> String {
        let mut out = String::new();
        for (i, s) in ss.iter().enumerate() {
            let last = ret_last && i + 1 == ss.len();
            out.push_str(&self.stmt(cx, s, last));
        }
        out
    }

    fn stmt(&mut self, cx: &mut Cx<'a>, s: &Stmt, last: bool) -> String {
        match s {
            Stmt::Expr(e) => {
                let x = self.expr(cx, e);
                if last {
                    format!("return {};\n", x)
                } else {
                    format!("{};\n", x)
                }
            }
            Stmt::Assign(ts, op, v, _) => self.assign(cx, ts, *op, v),
            Stmt::If(chain, els, _) => {
                let mut out = String::new();
                for (i, (c, b)) in chain.iter().enumerate() {
                    let c = self.cond(cx, c);
                    let b = self.stmts(cx, b, last);
                    out.push_str(&format!("{}if ({}) {{\n{}}}", if i == 0 { "" } else { " else " }, c, b));
                }
                if let Some(b) = els {
                    let b = self.stmts(cx, b, last);
                    out.push_str(&format!(" else {{\n{}}}", b));
                }
                out.push('\n');
                out
            }
            Stmt::For(names, it, body, _) => {
                let src = self.expr(cx, it);
                cx.push(names.clone());
                let b = self.stmts(cx, body, false);
                cx.pop();
                let vars: Vec<String> = names.iter().take(2).map(|n| local(n)).collect();
                format!("for (const [{}] of X.iter({})) {{\n{}}}\n", vars.join(", "), src, b)
            }
            Stmt::Return(es, _, _) => match es.len() {
                0 => "return;\n".into(),
                1 => format!("return {};\n", self.expr(cx, &es[0])),
                _ => {
                    let items: Vec<String> = es.iter().map(|e| self.expr(cx, e)).collect();
                    format!("return [{}];\n", items.join(", "))
                }
            },
            Stmt::Check(c, other, _) => {
                let c = self.cond(cx, c);
                let o = self.stmt(cx, other, false);
                format!("if (!{}) {{\n{}}}\n", c, o)
            }
            Stmt::Fail(code, e, cl, _) => {
                if let Some(e) = e {
                    return format!("throw X.errv({});\n", self.expr(cx, e));
                }
                let code = js(code.as_deref().unwrap_or("error"));
                let status = cl.status.map(|s| s.to_string()).unwrap_or_else(|| "null".into());
                let data = match &cl.data {
                    Some(d) => self.expr(cx, d),
                    None => "null".into(),
                };
                let args = match &cl.with {
                    Some(w) => self.expr(cx, w),
                    None => "null".into(),
                };
                let msg = match &cl.msg {
                    Some(Msg::Key(k)) => format!("X.msg({}, {})", js(k), args),
                    Some(Msg::Expr(m)) => self.expr(cx, m),
                    None => "null".into(),
                };
                format!("throw X.fail({}, {}, {}, {}, {});\n", code, status, data, msg, args)
            }
            Stmt::Invalid(f, c, _) => format!("throw X.invalid({}, {});\n", js(f), js(c)),
            Stmt::Try(body, catches, _) => {
                let b = self.stmts(cx, body, last);
                let c = match catches.first() {
                    Some(cat) => match &cat.var {
                        Some(v) => {
                            cx.push(vec![v.clone()]);
                            let inner = self.stmts(cx, &cat.body, last);
                            cx.pop();
                            format!("const {} = X.errv(e$);\n{}", local(v), inner)
                        }
                        None => self.stmts(cx, &cat.body, last),
                    },
                    None => String::new(),
                };
                format!("try {{\n{}}} catch (e$) {{\n{}}}\n", b, c)
            }
            Stmt::Lock(_, _, _, body, _) | Stmt::Transaction(body, _) => self.stmts(cx, body, last),
            Stmt::Queue(..) => {
                self.warn("queue runs only in the API");
                "throw X.fail(\"server_error\", 500, null, \"queue runs only in the API\");\n".into()
            }
            Stmt::Report(e, _) => format!("console.error(X.show({}));\n", self.expr(cx, e)),
            Stmt::Expect(..) => String::new(),
            Stmt::Continue(_) => "continue;\n".into(),
            Stmt::Break(_) => "break;\n".into(),
            Stmt::Ui(u, _) => self.ui_stmt(cx, u),
        }
    }

    fn assign(&mut self, cx: &mut Cx<'a>, ts: &[Expr], op: AssignOp, v: &Expr) -> String {
        let val = self.expr(cx, v);
        if ts.len() > 1 {
            // `a, b = f()` unpacks the values a fn returns
            let mut out = format!("{{\nconst t$ = X.list({});\n", val);
            for (i, t) in ts.iter().enumerate() {
                out.push_str(&self.set_target(cx, t, &format!("X.idx(t$, {})", i)));
            }
            out.push_str("}\n");
            return out;
        }
        let t = match ts.first() {
            Some(t) => t,
            None => return String::new(),
        };
        if op == AssignOp::Set {
            return self.set_target(cx, t, &val);
        }
        let f = if op == AssignOp::Add { "X.add" } else { "X.sub" };
        match t {
            Expr::Member(o, k, _, _) => {
                let o = self.expr(cx, o);
                format!("{{\nconst o$ = {};\nX.set(o$, {}, {}(X.get(o$, {}), {}));\n}}\n", o, js(k), f, js(k), val)
            }
            _ => {
                let cur = self.expr(cx, t);
                self.set_target(cx, t, &format!("{}({}, {})", f, cur, val))
            }
        }
    }

    /// Setting a bare name: a local, a state, or the data a screen loaded (shown until it loads again).
    fn set_name(&mut self, cx: &mut Cx<'a>, n: &str, val: &str) -> String {
        if cx.is_local(n) {
            return format!("({} = {})", local(n), val);
        }
        if let Some((idx, e)) = cx.derived(n) {
            if has_api(e) {
                return format!("d{}_{}.set({})", idx, n, val);
            }
            self.warn(format!("{}: {} is worked out from other values and can't be set", self.at(self.line), n));
            return val.to_string();
        }
        let inst = cx.state(n).map(|s| s.0).unwrap_or_else(|| cx.inst.clone());
        format!("X.ss({}, {}, {})", inst, js(n), val)
    }

    fn set_target(&mut self, cx: &mut Cx<'a>, t: &Expr, val: &str) -> String {
        match t {
            Expr::Name(n, _) => format!("{};\n", self.set_name(cx, n, val)),
            Expr::Member(o, k, _, _) => {
                let o = self.expr(cx, o);
                format!("X.set({}, {}, {});\n", o, js(k), val)
            }
            Expr::Index(o, i, _) => {
                let o = self.expr(cx, o);
                let i = self.expr(cx, i);
                format!("X.seti({}, {}, {});\n", o, i, val)
            }
            _ => format!("{};\n", val),
        }
    }

    fn ui_stmt(&mut self, cx: &mut Cx<'a>, u: &UiStmt) -> String {
        let inst = cx.inst.clone();
        let first = |g: &mut Self, cx: &mut Cx<'a>| match u.exprs.first() {
            Some(e) => g.expr(cx, e),
            None => "null".into(),
        };
        match u.kind.as_str() {
            "go" => {
                let path = first(self, cx);
                match u.exprs.get(1) {
                    Some(w) => {
                        let w = self.expr(cx, w);
                        format!("X.go({}, {}, {});\n", inst, path, w)
                    }
                    None => format!("X.go({}, {});\n", inst, path),
                }
            }
            "back" => "X.back();\n".into(),
            "toast" => format!("X.toast({});\n", first(self, cx)),
            "error" => format!("X.error({}, {});\n", inst, first(self, cx)),
            "copy" => format!("X.copy({});\n", first(self, cx)),
            "haptic" => format!("X.haptic({});\n", js(u.word.as_deref().unwrap_or("light"))),
            "open" => match u.exprs.first() {
                Some(e) => self.open(cx, e),
                None => String::new(),
            },
            "menu" => self.menu(cx, &u.body),
            "debounce" => {
                let id = self.next_uid();
                let b = self.async_body(cx, &u.body);
                format!("X.debounce({}, {}, {}, async () => {{\n{}}});\n", inst, js(&format!("d{}", id)), u.ms, b)
            }
            _ => String::new(),
        }
    }

    /// `open Sheet(args)`.
    fn open(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        let (name, args, kwargs): (String, Vec<Arg>, Vec<(String, Expr)>) = match e {
            Expr::Call(c, a, k, _) => match c.as_ref() {
                Expr::Name(n, _) => (n.clone(), a.clone(), k.clone()),
                _ => return String::new(),
            },
            Expr::Name(n, _) => (n.clone(), Vec::new(), Vec::new()),
            _ => return String::new(),
        };
        let prog = self.prog;
        let props = match prog.uis.iter().find(|u| u.name == name && (u.kind == "sheet" || u.kind == "screen")) {
            Some(ui) => self.props_for(cx, &ui.params, &args, &kwargs),
            None => "{}".into(),
        };
        format!("X.open({}, {}, {});\n", cx.inst, js(&name), props)
    }

    /// A `menu` block of `item icon "Label" [error] [if cond] -> action` lines.
    fn menu(&mut self, cx: &mut Cx<'a>, body: &[Stmt]) -> String {
        let mut items = Vec::new();
        for s in body {
            let u = match s {
                Stmt::Ui(u, _) if u.kind == "item" => u,
                _ => continue,
            };
            let (icon, label, cond) = match &u.word {
                Some(w) => (js(w), u.exprs.first(), u.exprs.get(1)),
                None => {
                    let i = match u.exprs.first() {
                        Some(e) => self.expr(cx, e),
                        None => "null".into(),
                    };
                    (i, u.exprs.get(1), u.exprs.get(2))
                }
            };
            let label = match label {
                Some(l) => self.ui_text(cx, l),
                None => "\"\"".into(),
            };
            let show = match cond {
                Some(c) => self.cond(cx, c),
                None => "true".into(),
            };
            let act = match &u.act {
                Some(a) => self.async_body(cx, std::slice::from_ref(a.as_ref())),
                None => String::new(),
            };
            items.push(format!("{{show: {}, icon: {}, label: {}, error: {}, act: async () => {{\n{}}}}}", show, icon, label, u.error, act));
        }
        format!("X.menu({}, [{}]);\n", cx.inst, items.join(",\n"))
    }

    // ------------------------------------------------------------ expressions

    fn expr(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        match e {
            Expr::Name(n, _) => self.name(cx, n),
            Expr::Lit(l, _) => lit(l),
            Expr::Str(segs, _) => {
                if segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                    return js(&lit_text(segs));
                }
                let mut parts = Vec::new();
                if !matches!(segs.first(), Some(StrSeg::Lit(_))) {
                    parts.push("\"\"".to_string());
                }
                for s in segs {
                    match s {
                        StrSeg::Lit(t) => parts.push(js(t)),
                        StrSeg::Expr(x) => parts.push(format!("X.show({})", self.expr(cx, x))),
                    }
                }
                format!("({})", parts.join(" + "))
            }
            Expr::Lambda(ps, body, _) => {
                let needs_async = has_api(body);
                let saved = cx.is_async;
                cx.is_async = needs_async;
                cx.push(ps.clone());
                let b = self.expr(cx, body);
                cx.pop();
                cx.is_async = saved;
                format!("({}({}) => {})", if needs_async { "async " } else { "" }, ps.iter().map(|p| local(p)).collect::<Vec<_>>().join(", "), b)
            }
            Expr::Api(call) => self.api_call(cx, call, None),
            Expr::Match(subj, arms, _) => self.match_expr(cx, subj.as_deref(), arms),
            Expr::Transaction(body, _) => self.iife(cx, |g, cx| g.body(cx, body, true, &[])),
            Expr::Tuple(xs, _) | Expr::List(xs, _) => {
                let items: Vec<String> = xs
                    .iter()
                    .map(|x| match x {
                        Expr::Spread(inner, _) => format!("...X.list({})", self.expr(cx, inner)),
                        _ => self.expr(cx, x),
                    })
                    .collect();
                format!("[{}]", items.join(", "))
            }
            Expr::Map(entries, _) => {
                let parts: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| match k {
                        Some(k) => format!("{}: {}", js(k), self.expr(cx, v)),
                        None => format!("...X.obj({})", self.expr(cx, v)),
                    })
                    .collect();
                format!("({{{}}})", parts.join(", "))
            }
            Expr::Member(o, name, _, _) => {
                let o = self.expr(cx, o);
                format!("X.get({}, {})", o, js(name))
            }
            Expr::Call(callee, args, kwargs, _) => self.call(cx, callee, args, kwargs),
            Expr::Index(o, i, _) => {
                let o = self.expr(cx, o);
                let i = self.expr(cx, i);
                format!("X.idx({}, {})", o, i)
            }
            Expr::Pick(o, items, _) => self.pick(cx, o, items),
            Expr::Bin(op, a, b, _) => self.bin(cx, *op, a, b),
            Expr::Not(x, _) => format!("(!{})", self.cond(cx, x)),
            Expr::Neg(x, _) => format!("X.neg({})", self.expr(cx, x)),
            Expr::Spread(x, _) => format!("X.list({})", self.expr(cx, x)),
            Expr::Range(a, b, _) => {
                let a = a.as_ref().map(|x| self.expr(cx, x)).unwrap_or_else(|| "null".into());
                let b = b.as_ref().map(|x| self.expr(cx, x)).unwrap_or_else(|| "null".into());
                format!("X.range({}, {})", a, b)
            }
            Expr::Tern(c, a, b, _) => {
                let c = self.cond(cx, c);
                let a = self.expr(cx, a);
                let b = self.expr(cx, b);
                format!("({} ? {} : {})", c, a, b)
            }
            Expr::Iff(x, c, _) => {
                let c = self.cond(cx, c);
                let x = self.expr(cx, x);
                format!("({} ? {} : null)", c, x)
            }
            Expr::AssignE(t, v, _) => {
                let val = self.expr(cx, v);
                match t.as_ref() {
                    Expr::Name(n, _) => self.set_name(cx, n, &val),
                    Expr::Member(o, k, _, _) => {
                        let o = self.expr(cx, o);
                        format!("X.set({}, {}, {})", o, js(k), val)
                    }
                    Expr::Index(o, i, _) => {
                        let o = self.expr(cx, o);
                        let i = self.expr(cx, i);
                        format!("X.seti({}, {}, {})", o, i, val)
                    }
                    _ => val,
                }
            }
        }
    }

    /// A value used as a condition: comparisons are booleans already.
    fn cond(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        match e {
            Expr::Bin(op, _, _, _)
                if matches!(
                    op,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::In | BinOp::NotIn | BinOp::And | BinOp::Or
                ) =>
            {
                self.expr(cx, e)
            }
            Expr::Not(..) => self.expr(cx, e),
            Expr::Lit(Lit::Bool(b), _) => b.to_string(),
            _ => format!("X.t({})", self.expr(cx, e)),
        }
    }

    fn bin(&mut self, cx: &mut Cx<'a>, op: BinOp, a: &Expr, b: &Expr) -> String {
        match op {
            BinOp::And | BinOp::Or => {
                let x = self.cond(cx, a);
                let y = self.cond(cx, b);
                format!("({} {} {})", x, if op == BinOp::And { "&&" } else { "||" }, y)
            }
            BinOp::Coalesce => {
                let x = self.expr(cx, a);
                let y = self.expr(cx, b);
                format!("({} ?? {})", x, y)
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::In | BinOp::NotIn => {
                let x = self.cmp_side(cx, a);
                let y = self.cmp_side(cx, b);
                match op {
                    BinOp::Eq => format!("X.eq({}, {})", x, y),
                    BinOp::Ne => format!("X.ne({}, {})", x, y),
                    BinOp::Lt => format!("X.lt({}, {})", x, y),
                    BinOp::Le => format!("X.le({}, {})", x, y),
                    BinOp::Gt => format!("X.gt({}, {})", x, y),
                    BinOp::Ge => format!("X.ge({}, {})", x, y),
                    BinOp::In => format!("X.in_({}, {})", x, y),
                    _ => format!("(!X.in_({}, {}))", x, y),
                }
            }
            _ => {
                let f = match op {
                    BinOp::Add => "X.add",
                    BinOp::Sub => "X.sub",
                    BinOp::Mul => "X.mul",
                    BinOp::Div => "X.div",
                    _ => "X.mod",
                };
                let x = self.expr(cx, a);
                let y = self.expr(cx, b);
                format!("{}({}, {})", f, x, y)
            }
        }
    }

    /// One side of a comparison: a bare enum value name is that value (`status == booked`).
    fn cmp_side(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        if let Expr::Name(n, _) = e {
            if self.enum_values.contains(n.as_str()) && !cx.is_local(n) && self.level_value(cx, n).is_none() {
                return js(n);
            }
        }
        self.expr(cx, e)
    }

    /// A bare name: a local, then (inside a list method's argument) the item's field, then the screen's
    /// params, states, derived values and fns, then the globals. A name that is none of these is text: an
    /// enum value, a color or an error code.
    fn name(&mut self, cx: &mut Cx<'a>, n: &str) -> String {
        if n == "it" {
            if let Some(s) = cx.scopes.iter().rev().find(|s| s.it.is_some() || s.names.iter().any(|x| x == "it")) {
                return s.it.clone().unwrap_or_else(|| local("it"));
            }
        }
        let mut its: Vec<String> = Vec::new();
        let mut base: Option<String> = None;
        for s in cx.scopes.iter().rev() {
            if s.names.iter().any(|x| x == n) {
                base = Some(local(n));
                break;
            }
            if let Some(i) = &s.it {
                its.push(i.clone());
            }
        }
        if base.is_none() {
            base = self.outer(cx, n);
        }
        if base.is_none() {
            base = self.enum_value(n);
        }
        let mut unresolved = base.is_none();
        let mut out = base.unwrap_or_else(|| js(n));
        for i in its.iter().rev() {
            out = if unresolved { format!("X.f({}, {})", i, js(n)) } else { format!("X.fo({}, {}, () => {})", i, js(n), out) };
            unresolved = false;
        }
        out
    }

    /// A bare name that only one named enum has as a value is that value; other unknown names are text.
    fn enum_value(&self, n: &str) -> Option<String> {
        if !self.enum_values.contains(n) {
            return None;
        }
        let mut owners = self.prog.enums.iter().filter(|e| e.values.iter().any(|v| v.name == n));
        let e = owners.next()?;
        if e.name.contains('.') || owners.any(|o| !o.name.contains('.')) {
            return None;
        }
        Some(format!("X.get(T_{}, {})", e.name, js(n)))
    }

    fn find_in_levels(&self, cx: &Cx<'a>, n: &str) -> Option<Hit<'a>> {
        for l in cx.levels.iter().rev() {
            let ui = l.ui;
            if ui.params.iter().any(|p| p.name == n) {
                return Some(Hit::Val(format!("{}.p.{}", l.inst, n)));
            }
            if ui.states.iter().any(|s| s.name == n) {
                return Some(Hit::Val(format!("{}.s.{}", l.inst, n)));
            }
            if ui.derived.iter().any(|d| d.0 == n) {
                return Some(Hit::Val(format!("d{}_{}()", l.idx, n)));
            }
            if let Some(f) = ui.fns.iter().find(|f| f.name == n) {
                return Some(Hit::Fn(l.idx, f, self.async_fns.contains(&(key(ui), n.to_string()))));
            }
        }
        None
    }

    fn outer(&mut self, cx: &Cx<'a>, n: &str) -> Option<String> {
        match self.find_in_levels(cx, n) {
            Some(Hit::Val(v)) => return Some(v),
            Some(Hit::Fn(idx, f, is_async)) => {
                let name = format!("f{}_{}", idx, n);
                // a fn with no arguments to give is called when it is used bare
                if f.params.iter().all(|p| p.default.is_some()) {
                    let call = format!("{}()", name);
                    return Some(if is_async && cx.is_async { format!("(await {})", call) } else { call });
                }
                return Some(name);
            }
            None => {}
        }
        if let Some(ed) = cx.self_enum {
            if n == "self" {
                return Some("self".into());
            }
            if n == "label" || n == "value" || ed.cols.iter().any(|c| c.0 == n) || ed.fns.get(n).map_or(false, |f| f.params.is_empty()) {
                return Some(format!("X.get(self, {})", js(n)));
            }
        }
        match n {
            "me" => return Some("X.me()".into()),
            "now" => return Some("X.now()".into()),
            "today" => return Some("X.today()".into()),
            "app" => return Some("X.appInfo()".into()),
            "signed_in" => return Some("X.signedIn()".into()),
            "config" => return Some("X.cfg".into()),
            _ => {}
        }
        let prog = self.prog;
        if let Some((k, _)) = prog.consts.get_key_value(n) {
            self.use_const(k.as_str());
            return Some(format!("K_{}()", n));
        }
        if let Some((k, f)) = prog.fns.get_key_value(n) {
            self.use_gfn(k.as_str());
            return Some(if f.params.iter().all(|p| p.default.is_some()) { format!("g_{}()", n) } else { format!("g_{}", n) });
        }
        if !n.contains('.') && prog.enum_def(n).is_some() {
            return Some(format!("T_{}", n));
        }
        if prog.model(n).is_some() || prog.extern_models.contains(n) {
            return Some(format!("X.nomodel({})", js(n)));
        }
        None
    }

    fn call(&mut self, cx: &mut Cx<'a>, callee: &Expr, args: &[Arg], kwargs: &[(String, Expr)]) -> String {
        match callee {
            Expr::Name(n, line) => {
                self.line = *line;
                self.call_name(cx, n, args, kwargs)
            }
            Expr::Member(o, m, _, _) => self.method(cx, o, m, args, kwargs),
            _ => {
                let f = self.expr(cx, callee);
                let a = self.pos_args(cx, args);
                format!("X.callv({}, [{}])", f, a)
            }
        }
    }

    fn pos_args(&mut self, cx: &mut Cx<'a>, args: &[Arg]) -> String {
        args.iter().map(|a| self.expr(cx, &a.e)).collect::<Vec<_>>().join(", ")
    }

    /// Arguments for a fn's params: positional ones in order, named ones in their place.
    fn fn_args(&mut self, cx: &mut Cx<'a>, params: &[Field], args: &[Arg], kwargs: &[(String, Expr)]) -> String {
        let mut slots: Vec<Option<String>> = Vec::new();
        for a in args {
            let v = self.expr(cx, &a.e);
            slots.push(Some(v));
        }
        for (k, v) in kwargs {
            if let Some(j) = params.iter().position(|p| &p.name == k) {
                let x = self.expr(cx, v);
                if slots.len() <= j {
                    slots.resize(j + 1, None);
                }
                slots[j] = Some(x);
            }
        }
        slots.into_iter().map(|s| s.unwrap_or_else(|| "undefined".into())).collect::<Vec<_>>().join(", ")
    }

    fn call_name(&mut self, cx: &mut Cx<'a>, n: &str, args: &[Arg], kwargs: &[(String, Expr)]) -> String {
        if cx.is_local(n) {
            let f = self.name(cx, n);
            let a = self.pos_args(cx, args);
            return format!("X.callv({}, [{}])", f, a);
        }
        match self.find_in_levels(cx, n) {
            Some(Hit::Val(v)) => {
                let a = self.pos_args(cx, args);
                return format!("X.callv({}, [{}])", v, a);
            }
            Some(Hit::Fn(idx, f, is_async)) => {
                let a = self.fn_args(cx, &f.params, args, kwargs);
                let call = format!("f{}_{}({})", idx, n, a);
                return if is_async && cx.is_async { format!("(await {})", call) } else { call };
            }
            None => {}
        }
        match n {
            "need_login" => return format!("X.needLogin({})", cx.inst),
            "editor" => return "X.b.editor()".into(),
            "picker" => {
                let a = self.pos_args(cx, args);
                return format!("X.b.picker({})", a);
            }
            "t" => {
                let a = self.pos_args(cx, args);
                return format!("X.msg({})", a);
            }
            "Error" => {
                let mut v: Vec<String> = args.iter().take(3).map(|a| self.expr(cx, &a.e)).collect();
                v.resize(3, "null".into());
                let (mut msg, mut margs) = ("null".to_string(), "null".to_string());
                for (k, x) in kwargs {
                    let x = self.expr(cx, x);
                    match k.as_str() {
                        "msg" => msg = x,
                        "args" => margs = x,
                        "status" => v[1] = x,
                        "data" => v[2] = x,
                        _ => {}
                    }
                }
                return format!("X.fail({}, {}, {}, {}, {})", v[0], v[1], v[2], msg, margs);
            }
            _ => {}
        }
        if BUILTIN_FNS.contains(&n) {
            let a = self.pos_args(cx, args);
            return format!("X.b.{}({})", n, a);
        }
        if SERVER_FNS.contains(&n) {
            self.warn(format!("{}: {}() runs only in the API", self.at(self.line), n));
            return "null".into();
        }
        let prog = self.prog;
        if let (Some(_), Some(f)) = (native_js(prog, n), prog.xfns.get(n)) {
            let a = self.fn_args(cx, &f.params, args, kwargs);
            let call = format!("n_{}({})", n, a);
            if self.native_async.contains(n) {
                if cx.is_async {
                    return format!("(await {})", call);
                }
                self.warn(format!("{}: {}() waits, so it can't give a value here: call it in an action", self.at(self.line), n));
            }
            return call;
        }
        if let Some((k, f)) = prog.fns.get_key_value(n) {
            self.use_gfn(k.as_str());
            let a = self.fn_args(cx, &f.params, args, kwargs);
            return format!("g_{}({})", n, a);
        }
        match self.outer(cx, n) {
            Some(v) => {
                let a = self.pos_args(cx, args);
                format!("X.callv({}, [{}])", v, a)
            }
            None => {
                self.warn(format!("{}: {}() has no web version", self.at(self.line), n));
                "null".into()
            }
        }
    }

    fn method(&mut self, cx: &mut Cx<'a>, o: &Expr, m: &str, args: &[Arg], kwargs: &[(String, Expr)]) -> String {
        let obj = self.expr(cx, o);
        let per_item = ITEM_ARGS.contains(&m);
        let mut a = Vec::new();
        for arg in args {
            let mut s = if per_item { self.item_fn(cx, &arg.e) } else { self.expr(cx, &arg.e) };
            if arg.desc {
                s = format!("X.desc({})", s);
            }
            a.push(s);
        }
        if !kwargs.is_empty() {
            let parts: Vec<String> = kwargs.iter().map(|(k, v)| format!("{}: {}", js(k), self.expr(cx, v))).collect();
            a.push(format!("({{{}}})", parts.join(", ")));
        }
        let call = format!("X.call({}, {}, [{}])", obj, js(m), a.join(", "));
        // a picker's pick() waits for the person to choose a file
        if m == "pick" && cx.is_async {
            format!("(await {})", call)
        } else {
            call
        }
    }

    /// The argument of a list method, worked out for each item: a lambda as it is; otherwise an expression in
    /// which bare names read the item's fields (`it` is the item).
    fn item_fn(&mut self, cx: &mut Cx<'a>, e: &Expr) -> String {
        match e {
            Expr::Lambda(..) => self.expr(cx, e),
            Expr::Name(n, _) if cx.is_local(n) => format!("X.fa({}, {})", local(n), js(n)),
            _ => {
                let p = format!("it{}", self.it_depth);
                self.it_depth += 1;
                cx.scopes.push(Scope { names: Vec::new(), it: Some(p.clone()) });
                let saved = cx.is_async;
                cx.is_async = false;
                let body = self.expr(cx, e);
                cx.is_async = saved;
                cx.scopes.pop();
                self.it_depth -= 1;
                format!("(({}) => {})", p, body)
            }
        }
    }

    /// `x{a b}`: a map of x's fields (null when x is null).
    fn pick(&mut self, cx: &mut Cx<'a>, o: &Expr, items: &[OutItem]) -> String {
        let src = self.expr(cx, o);
        let p = format!("it{}", self.it_depth);
        self.it_depth += 1;
        cx.scopes.push(Scope { names: Vec::new(), it: Some(p.clone()) });
        let mut parts = Vec::new();
        for it in items {
            match it {
                OutItem::Path(Expr::Name(n, _)) => parts.push(format!("{}: X.get({}, {})", js(n), p, js(n))),
                OutItem::Path(e) => {
                    let k = path_key(e);
                    let v = self.expr(cx, e);
                    parts.push(format!("{}: {}", js(&k), v));
                }
                OutItem::Key(k, e, _) => {
                    let v = self.expr(cx, e);
                    parts.push(format!("{}: {}", js(k), v));
                }
                OutItem::Default => {}
            }
        }
        cx.scopes.pop();
        self.it_depth -= 1;
        format!("(({}) => {} == null ? null : ({{{}}}))({})", p, p, parts.join(", "), src)
    }

    fn iife(&mut self, cx: &mut Cx<'a>, f: impl FnOnce(&mut Self, &mut Cx<'a>) -> String) -> String {
        let body = f(self, cx);
        if cx.is_async {
            format!("(await (async () => {{\n{}}})())", body)
        } else {
            format!("(() => {{\n{}}})()", body)
        }
    }

    fn match_expr(&mut self, cx: &mut Cx<'a>, subj: Option<&Expr>, arms: &[Arm]) -> String {
        let s = subj.map(|x| self.expr(cx, x));
        self.iife(cx, |g, cx| {
            let mut out = String::new();
            if let Some(s) = &s {
                out.push_str(&format!("const m$ = {};\n", s));
            }
            for arm in arms {
                let test = if arm.pats.is_empty() {
                    None
                } else {
                    let tests: Vec<String> = arm
                        .pats
                        .iter()
                        .map(|p| if s.is_some() { format!("X.eq(m$, {})", g.cmp_side(cx, p)) } else { g.cond(cx, p) })
                        .collect();
                    Some(tests.join(" || "))
                };
                let body = g.body(cx, &arm.body, true, &[]);
                match test {
                    Some(t) => out.push_str(&format!("if ({}) {{\n{}}}\n", t, body)),
                    None => out.push_str(&format!("{{\n{}}}\n", body)),
                }
            }
            out.push_str("return null;\n");
            out
        })
    }

    /// `get doctors/{id}(args)`: a call to the endpoint it names, matched now.
    fn api_call(&mut self, cx: &mut Cx<'a>, call: &ApiCall, extra: Option<&str>) -> String {
        let segs: Vec<&ApiSeg> = call.segs.iter().filter(|s| !matches!(s, ApiSeg::Lit(t) if t.is_empty())).collect();
        let shown: Vec<String> = segs
            .iter()
            .map(|s| match s {
                ApiSeg::Lit(t) => t.clone(),
                ApiSeg::Expr(_) => "{…}".into(),
            })
            .collect();
        let prog = self.prog;
        let mut best: Option<(usize, usize)> = None;
        for (i, ep) in prog.endpoints.iter().enumerate() {
            if !ep.method.eq_ignore_ascii_case(&call.method) || ep.segs.len() != segs.len() {
                continue;
            }
            let mut score = 0;
            let mut ok = true;
            for (s, es) in segs.iter().zip(ep.segs.iter()) {
                match s {
                    ApiSeg::Lit(t) if es == t => score += 1,
                    _ if es.starts_with(':') => {}
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && best.map_or(true, |b| score > b.1) {
                best = Some((i, score));
            }
        }
        let i = match best {
            Some(b) => b.0,
            None => {
                self.warn(format!("{} {}: no endpoint matches", call.method, shown.join("/")));
                return format!("X.noapi({})", js(&format!("{} {}", call.method, shown.join("/"))));
            }
        };
        let ep = &prog.endpoints[i];
        let mut vals = Vec::new();
        for (s, es) in segs.iter().zip(ep.segs.iter()) {
            if es.starts_with(':') {
                vals.push(match s {
                    ApiSeg::Expr(e) => self.expr(cx, e),
                    ApiSeg::Lit(t) => js(t),
                });
            }
        }
        let mut data: Vec<(String, String)> = Vec::new();
        for (j, a) in call.args.iter().enumerate() {
            let k = match &a.e {
                Expr::Name(n, _) => Some(n.clone()),
                _ => ep.params.get(j).map(|p| p.name.clone()),
            };
            if let Some(k) = k {
                let v = self.expr(cx, &a.e);
                data.retain(|d| d.0 != k);
                data.push((k, v));
            }
        }
        for (k, v) in &call.kwargs {
            let x = self.expr(cx, v);
            data.retain(|d| &d.0 != k);
            data.push((k.clone(), x));
        }
        let t = match self.ep_map.get(&i) {
            Some(t) => *t,
            None => {
                let t = self.eps.len();
                self.eps.push(i);
                self.ep_map.insert(i, t);
                t
            }
        };
        let extra = match extra {
            Some(x) => format!(", {}", x),
            None if cx.auto => ", {$auto: true}".into(),
            None => String::new(),
        };
        let body = data.iter().map(|(k, v)| format!("{}: {}", js(k), v)).collect::<Vec<_>>().join(", ");
        let js_call = format!("X.api({}, {}, [{}], {{{}}}{})", cx.inst, t, vals.join(", "), body, extra);
        if cx.is_async {
            format!("(await {})", js_call)
        } else {
            js_call
        }
    }

    // ------------------------------------------------------------ the app's description

    /// Enums with their labels, columns and fns.
    fn enums_js(&mut self) -> String {
        let prog = self.prog;
        let mut items = Vec::new();
        for ed in &prog.enums {
            let cols: Vec<String> = ed.cols.iter().map(|c| js(&c.0)).collect();
            let mut vals = Vec::new();
            for v in &ed.values {
                let cv: Vec<String> = v
                    .cols
                    .iter()
                    .enumerate()
                    .map(|(i, (text, quoted))| {
                        let ty = ed.cols.get(i).map(|c| c.1.as_str()).unwrap_or("text");
                        if !quoted && matches!(ty, "num" | "int") && text.parse::<f64>().is_ok() {
                            text.clone()
                        } else if !quoted && ty == "bool" && (text == "true" || text == "false") {
                            text.clone()
                        } else {
                            js(text)
                        }
                    })
                    .collect();
                let label = v.label.as_deref().map(js).unwrap_or_else(|| "null".into());
                vals.push(format!("[{}, {}, [{}]]", js(&v.name), label, cv.join(", ")));
            }
            let mut fns: Vec<(&String, &FnDef)> = ed.fns.iter().collect();
            fns.sort_by(|a, b| a.0.cmp(b.0));
            let mut fs = Vec::new();
            for (name, f) in fns {
                let mut cx = Cx::new();
                cx.self_enum = Some(ed);
                let (params, body) = self.fn_parts(&mut cx, f);
                let params = if params.is_empty() { String::new() } else { format!(", {}", params) };
                fs.push(format!("{}: function (self{}) {{\n{}}}", js(name), params, body));
            }
            items.push(format!("{}: {{c: [{}], v: [{}], f: {{{}}}}}", js(&ed.name), cols.join(", "), vals.join(", "), fs.join(",\n")));
        }
        format!("{{{}}}", items.join(",\n"))
    }


    fn app_desc(
        &mut self,
        o: &Opts,
        enums: String,
        login: Option<String>,
        home: String,
        msgs: &BTreeMap<String, String>,
        tr: &BTreeMap<String, String>,
    ) -> String {
        let prog = self.prog;
        let loc = if prog.app.locale.is_empty() { "en".to_string() } else { prog.app.locale.clone() };
        let dir = if RTL.contains(&loc.as_str()) { "rtl" } else { "ltr" };
        let tz_name = if prog.app.timezone.is_empty() { "UTC".to_string() } else { prog.app.timezone.clone() };
        let tz = prog.zone.std_min();
        let colors: Vec<String> = prog.color_values.iter().map(|(k, v)| format!("{}: {}", js(k), js(v))).collect();
        // which enum, time or date a field holds, by the field's name: replies are read with it
        let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut add = |name: &str, tag: String| {
            let e = fields.entry(name.to_string()).or_default();
            if !e.contains(&tag) {
                e.push(tag);
            }
        };
        fn tag(k: &Kind) -> Option<String> {
            match k {
                Kind::Enum(n) => Some(n.clone()),
                Kind::Scalar(Sc::Time) => Some("@t".into()),
                Kind::Scalar(Sc::Date) => Some("@d".into()),
                Kind::List(inner) => tag(inner),
                _ => None,
            }
        }
        for m in &prog.models {
            for f in m.fields.iter().chain(m.client.iter()) {
                if let Some(t) = tag(&f.kind) {
                    add(&f.name, t);
                }
            }
        }
        let mut types: Vec<(&String, &Vec<Field>)> = prog.types.iter().collect();
        types.sort_by(|a, b| a.0.cmp(b.0));
        for (_, fs) in types {
            for f in fs {
                if let Some(t) = tag(&f.kind) {
                    add(&f.name, t);
                }
            }
        }
        add("created_at", "@t".into());
        add("updated_at", "@t".into());
        let fields_js: Vec<String> =
            fields.iter().map(|(k, v)| format!("{}: [{}]", js(k), v.iter().map(|x| js(x)).collect::<Vec<_>>().join(", "))).collect();
        // the endpoints the app calls
        let mut eps = Vec::new();
        for &i in &self.eps {
            let ep = &prog.endpoints[i];
            let mut parts = Vec::new();
            let mut cur = ep.base.trim_end_matches('/').to_string();
            for s in &ep.segs {
                cur.push('/');
                if s.starts_with(':') {
                    parts.push(std::mem::take(&mut cur));
                } else {
                    cur.push_str(s);
                }
            }
            parts.push(cur);
            let parts: Vec<String> = parts.iter().map(|p| js(p)).collect();
            eps.push(format!(
                "{{m: {}, u: [{}], pub: {}, plain: {}, out: {}}}",
                js(&ep.method.to_uppercase()),
                parts.join(", "),
                ep.public,
                ep.plain,
                calls_builtin(&ep.body, "logout")
            ));
        }
        let map_js = |m: &BTreeMap<String, String>| format!("{{{}}}", m.iter().map(|(k, v)| format!("{}: {}", js(k), js(v))).collect::<Vec<_>>().join(", "));
        format!(
            "{{\nname: {}, locale: {}, region: {}, dir: {}, tz: {}, timezone: {},\ncolors: {{{}}},\nenums: {},\nfields: {{{}}},\neps: [{}],\nmsgs: {},\ntr: {},\nlogin: {}, home: {}, api: {}, dev: {}, build: {}\n}}",
            js(&prog.app.name),
            js(&loc),
            js(&prog.app.region),
            js(dir),
            tz,
            js(&tz_name),
            colors.join(", "),
            enums,
            fields_js.join(", "),
            eps.join(",\n"),
            map_js(msgs),
            map_js(tr),
            login.as_deref().map(js).unwrap_or_else(|| "null".into()),
            js(&home),
            js(&o.api),
            o.dev,
            js(&o.build)
        )
    }
}

/// The messages in the app's locale (others fill the gaps), and the UI text that an entry translates: text
/// equal to an entry of another locale shows as the same entry of the app's locale.
pub(crate) fn messages(prog: &Program) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let loc = if prog.app.locale.is_empty() { "en".to_string() } else { prog.app.locale.clone() };
    let template = |segs: &[StrSeg]| {
        let mut s = String::new();
        for x in segs {
            match x {
                StrSeg::Lit(t) => s.push_str(t),
                StrSeg::Expr(Expr::Name(n, _)) => s.push_str(&format!("{{{}}}", n)),
                StrSeg::Expr(_) => s.push_str("{}"),
            }
        }
        s
    };
    let mut msgs: BTreeMap<String, String> = BTreeMap::new();
    for (_, m) in prog.messages.iter().filter(|(l, _)| *l != loc) {
        for (k, segs) in m {
            msgs.entry(k.clone()).or_insert_with(|| template(segs));
        }
    }
    let mine: Vec<&HashMap<String, Vec<StrSeg>>> = prog.messages.iter().filter(|(l, _)| *l == loc).map(|(_, m)| m).collect();
    for m in &mine {
        for (k, segs) in m.iter() {
            msgs.insert(k.clone(), template(segs));
        }
    }
    let mut tr: BTreeMap<String, String> = BTreeMap::new();
    for (l, m) in &prog.messages {
        if *l == loc {
            continue;
        }
        for (k, segs) in m {
            if !segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                continue;
            }
            if let Some(t) = mine.iter().find_map(|mm| mm.get(k)) {
                if t.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                    tr.insert(lit_text(segs), lit_text(t));
                }
            }
        }
    }
    (msgs, tr)
}

/// `E("row", {pad: [12], tap: ...}, [kids])`.
fn elem(el: &str, props: &[(String, String)], kids: &[String]) -> String {
    let p: Vec<String> = props.iter().map(|(k, v)| format!("{}: {}", k, v)).collect();
    format!("E({}, {{{}}}, [{}])", js(el), p.join(", "), kids.join(",\n"))
}

fn when(cond: Option<String>, js: String) -> String {
    match cond {
        Some(c) => format!("({} ? {} : null)", c, js),
        None => js,
    }
}

/// The kind of text box for a state: from its type, or else from its name.
fn input_kind(st: Option<&UiState>, name: &str) -> &'static str {
    if let Some(TypeRef::Named(t, _)) = st.and_then(|s| s.ty.as_ref()) {
        match t.as_str() {
            "password" => return "password",
            "email" => return "email",
            "phone" => return "tel",
            "int" | "num" => return "number",
            "url" => return "url",
            _ => {}
        }
    }
    let n = name.to_lowercase();
    if n.contains("password") {
        "password"
    } else if n.contains("email") {
        "email"
    } else if n.contains("phone") || n == "mobile" {
        "tel"
    } else {
        "text"
    }
}
