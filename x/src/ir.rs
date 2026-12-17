//! The app description the phone runtimes read (`app.json`): the screens, sheets and components the web
//! target compiles to JavaScript, kept as data instead. Expressions and statements stay trees; view lines are
//! parsed into elements with their modifiers. Names are looked up when the app runs, in the order the web
//! compiler uses (locals, the item's fields in a list method's argument, the blocks' params, states, derived
//! values and fns, then the globals); what this file works out ahead is what the runtime can't: which endpoint
//! an API call means, the locals of each fn, the inputs of the data a screen loads, and the props a component
//! or sheet is opened with.

use crate::ast::*;
use crate::check::{walk_e, walk_s, ELEMENTS, MOD_ARGS, MOD_FLAGS, UI_COLORS};
use crate::lexer::{Node, TK};
use crate::parser::{build_block, parse_stmt, parse_word, str_lit_text, P, R};
use crate::program::{Program, UiDef};
use crate::web::{calls_builtin, has_api, login_route, messages, path_key, routes, RTL};
use serde_json::{json, Map, Value as J};
use std::collections::{BTreeMap, HashMap};

pub struct Desc {
    pub json: String,
    pub warnings: Vec<String>,
}

struct G<'a> {
    prog: &'a Program,
    target: &'a str,
    lang: &'a str,
    warnings: Vec<String>,
    file: usize,
    eps: Vec<usize>,
    ep_map: HashMap<usize, usize>,
    uid: usize,
    /// The blocks the code being described sits in, outermost first.
    levels: Vec<&'a UiDef>,
    /// Names bound by view lines (`list xs as x`, `for x in xs`) and fn params.
    scopes: Vec<Vec<String>>,
    /// Inside a screen's data: an API call that needs sign-in gives null while signed out.
    auto: bool,
    tr: BTreeMap<String, String>,
}

/// The description of `prog`'s screens for an app target (`android`, `ios`): `api` is the server's address.
pub fn build(prog: &Program, target: &str, lang: &str, api: &str) -> Desc {
    let (msgs, tr) = messages(prog);
    let mut g = G {
        prog,
        target,
        lang,
        warnings: Vec::new(),
        file: 0,
        eps: Vec::new(),
        ep_map: HashMap::new(),
        uid: 0,
        levels: Vec::new(),
        scopes: Vec::new(),
        auto: false,
        tr,
    };
    let mut uis = Map::new();
    for u in &prog.uis {
        let v = g.ui(u);
        uis.insert(u.name.clone(), v);
    }
    let mut consts = Map::new();
    let mut names: Vec<&String> = prog.consts.keys().collect();
    names.sort();
    for n in names {
        consts.insert(n.clone(), g.e(&prog.consts[n]));
    }
    let mut fns = Map::new();
    let mut names: Vec<&String> = prog.fns.keys().collect();
    names.sort();
    for n in names {
        let f = &prog.fns[n];
        g.file = f.file;
        fns.insert(n.clone(), g.fn_def(f));
    }
    let enums = g.enums();
    let rs = routes(prog);
    let home = rs
        .values()
        .find(|r| r.as_str() == "/")
        .cloned()
        .or_else(|| prog.uis.iter().find(|u| u.kind == "screen").and_then(|u| rs.get(&u.name).cloned()))
        .unwrap_or_else(|| "/".into());
    let login = login_route(prog, &rs);
    let loc = if prog.app.locale.is_empty() { "en".to_string() } else { prog.app.locale.clone() };
    let tz = if prog.app.timezone.is_empty() { "UTC".to_string() } else { prog.app.timezone.clone() };
    let colors: Map<String, J> = prog.color_values.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let mut natives: Vec<&String> = prog.natives.keys().filter(|k| prog.natives[*k].iter().any(|n| n.lang == lang)).collect();
    natives.sort();
    let eps: Vec<J> = g
        .eps
        .iter()
        .map(|&i| {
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
            json!({"m": ep.method.to_uppercase(), "u": parts, "pub": ep.public, "plain": ep.plain, "out": calls_builtin(&ep.body, "logout")})
        })
        .collect();
    let out = json!({
        "name": prog.app.name,
        "locale": loc,
        "region": prog.app.region,
        "rtl": RTL.contains(&loc.as_str()),
        "timezone": tz,
        "tzmin": prog.zone.std_min(),
        "api": api,
        "colors": colors,
        "enums": enums,
        "fields": fields(prog),
        "eps": eps,
        "msgs": msgs,
        "tr": g.tr,
        "home": home,
        "login": login,
        "consts": consts,
        "fns": fns,
        "natives": natives,
        "uis": uis,
    });
    Desc { json: out.to_string(), warnings: g.warnings }
}

/// Which enum, time or date a field holds, by the field's name: replies are read with it.
fn fields(prog: &Program) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    fn tag(k: &Kind) -> Option<String> {
        match k {
            Kind::Enum(n) => Some(n.clone()),
            Kind::Scalar(Sc::Time) => Some("@t".into()),
            Kind::Scalar(Sc::Date) => Some("@d".into()),
            Kind::List(inner) => tag(inner),
            _ => None,
        }
    }
    let mut add = |name: &str, t: String| {
        let e = out.entry(name.to_string()).or_default();
        if !e.contains(&t) {
            e.push(t);
        }
    };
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
    out
}

impl<'a> G<'a> {
    fn warn(&mut self, line: u32, msg: impl Into<String>) {
        let w = match self.prog.files.get(self.file) {
            Some(f) => format!("{}:{}: {}", f, line, msg.into()),
            None => format!("line {}: {}", line, msg.into()),
        };
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    fn is_local(&self, n: &str) -> bool {
        self.scopes.iter().any(|s| s.iter().any(|x| x == n))
    }

    fn is_state(&self, n: &str) -> bool {
        self.levels.iter().any(|u| u.states.iter().any(|s| s.name == n))
    }

    // ------------------------------------------------------------ blocks

    fn ui(&mut self, u: &'a UiDef) -> J {
        self.file = u.file;
        self.levels.push(u);
        let saved = std::mem::take(&mut self.scopes);
        let mut comps = Map::new();
        for c in &u.comps {
            let v = self.ui(c);
            comps.insert(c.name.clone(), v);
        }
        self.file = u.file;
        let params: Vec<J> = u
            .params
            .iter()
            .map(|p| {
                let ty = match &p.ty {
                    Some(TypeRef::Named(n, _)) => n.clone(),
                    _ => String::new(),
                };
                json!([p.name, p.default.as_ref().map(|d| self.e(d)), ty])
            })
            .collect();
        let mut states = Vec::new();
        for st in &u.states {
            // a bare value of the state's enum is that value
            let init = match (&st.ty, &st.init) {
                (Some(TypeRef::Named(tn, _)), Expr::Name(n, _)) if self.prog.enum_def(tn).map_or(false, |ed| ed.has(n)) => {
                    json!(["enum", tn, n])
                }
                _ => self.e(&st.init),
            };
            let ty = match &st.ty {
                Some(TypeRef::Named(tn, _)) => json!(tn),
                _ => J::Null,
            };
            states.push(json!([st.name, init, ty]));
        }
        let mut derived = Vec::new();
        for (name, e, _) in &u.derived {
            if has_api(e) {
                self.auto = true;
                let v = self.e(e);
                self.auto = false;
                derived.push(json!([name, v, self.deps(e, name)]));
            } else {
                derived.push(json!([name, self.e(e), J::Null]));
            }
        }
        let mut fns = Map::new();
        for f in &u.fns {
            let v = self.fn_def(f);
            fns.insert(f.name.clone(), v);
        }
        let views: Vec<J> = u.views.iter().filter_map(|n| self.view(n)).collect();
        self.scopes = saved;
        self.levels.pop();
        let mut o = json!({"k": u.kind, "p": params, "s": states, "d": derived, "f": fns, "c": comps, "v": views});
        if let Some(r) = &u.route {
            o["route"] = json!(r);
        }
        if u.kind == "screen" && u.route.is_none() {
            o["route"] = json!(routes(self.prog).get(&u.name));
        }
        if let Some(h) = &u.height {
            o["height"] = json!(h);
        }
        o
    }

    /// The states, params and derived values an expression reads: when one changes, its data loads again. A
    /// paged call's `on_first(...)` runs only on the reply, so what it reads is not an input.
    fn deps(&self, e: &Expr, own: &str) -> J {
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
        'names: for n in names {
            if n == own || self.is_local(&n) {
                continue;
            }
            for u in self.levels.iter().rev() {
                if u.params.iter().any(|p| p.name == n) || u.states.iter().any(|s| s.name == n) || u.derived.iter().any(|d| d.0 == n) {
                    out.push(n);
                    continue 'names;
                }
                if u.fns.iter().any(|f| f.name == n) {
                    continue 'names;
                }
            }
        }
        json!(out)
    }

    /// A fn: params with their defaults, the names its body assigns that are its own, and the body (its last
    /// expression is the result).
    fn fn_def(&mut self, f: &FnDef) -> J {
        let names: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let params: Vec<J> = f.params.iter().map(|p| json!([p.name, p.default.as_ref().map(|d| self.e(d))])).collect();
        self.scopes.push(names);
        let (locals, body) = match &f.body {
            FnBody::Expr(e) => (Vec::new(), vec![json!(["e", self.e(e)])]),
            FnBody::Block(b) => (self.locals(b), self.stmts(b)),
            FnBody::None => (Vec::new(), Vec::new()),
        };
        self.scopes.pop();
        json!({"p": params, "l": locals, "b": body})
    }

    /// An action (a tap, an event, a menu item): a fn with no params.
    fn action(&mut self, body: &[Stmt]) -> J {
        let locals = self.locals(body);
        self.scopes.push(locals.clone());
        let b = self.stmts(body);
        self.scopes.pop();
        json!({"p": [], "l": locals, "b": b})
    }

    /// Names a body assigns that aren't locals already or states: they are the body's own.
    fn locals(&self, body: &[Stmt]) -> Vec<String> {
        let mut assigned: Vec<String> = Vec::new();
        for s in body {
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
        assigned.into_iter().filter(|n| !self.is_local(n) && !self.is_state(n) && !self.is_api_derived(n)).collect()
    }

    fn is_api_derived(&self, n: &str) -> bool {
        self.levels.iter().any(|u| u.derived.iter().any(|d| d.0 == n && has_api(&d.1)))
    }

    fn enums(&mut self) -> J {
        let prog = self.prog;
        let mut out = Map::new();
        for ed in &prog.enums {
            let mut vals = Vec::new();
            for v in &ed.values {
                let cols: Vec<J> = v
                    .cols
                    .iter()
                    .enumerate()
                    .map(|(i, (text, quoted))| {
                        let ty = ed.cols.get(i).map(|c| c.1.as_str()).unwrap_or("text");
                        if !quoted && matches!(ty, "num" | "int") {
                            if let Ok(n) = text.parse::<f64>() {
                                return json!(n);
                            }
                        }
                        if !quoted && ty == "bool" && (text == "true" || text == "false") {
                            return json!(text == "true");
                        }
                        json!(text)
                    })
                    .collect();
                vals.push(json!([v.name, v.label, cols]));
            }
            let mut fns = Map::new();
            let mut names: Vec<&String> = ed.fns.keys().collect();
            names.sort();
            for n in names {
                let f = &ed.fns[n];
                self.file = f.file;
                fns.insert(n.clone(), self.fn_def(f));
            }
            let cols: Vec<&String> = ed.cols.iter().map(|c| &c.0).collect();
            out.insert(ed.name.clone(), json!({"c": cols, "v": vals, "f": fns}));
        }
        J::Object(out)
    }

    // ------------------------------------------------------------ views

    fn view(&mut self, n: &Node) -> Option<J> {
        let t = n.toks.first()?;
        if t.is_name("on") {
            return None;
        }
        match self.view_node(n) {
            Ok(v) => Some(v),
            Err(e) => {
                self.warn(e.line, e.msg);
                None
            }
        }
    }

    fn view_node(&mut self, n: &Node) -> R<J> {
        let t = &n.toks[0];
        let mut p = P::new(&n.toks, n.line);
        let el = if t.k == TK::Name { t.v.as_str() } else { "" };
        let kind = match ELEMENTS.iter().find(|e| e.0 == el) {
            Some(e) => e.1,
            None => {
                if el.chars().next().map_or(false, |c| c.is_ascii_uppercase()) {
                    return self.component(n, &mut p);
                }
                return p.err(&format!("'{}' isn't an element", el));
            }
        };
        p.next()?;
        let mut o = Map::new();
        o.insert("e".into(), json!(el));
        match kind {
            "expr" => {
                let e = p.expr(2)?;
                let v = if matches!(el, "image" | "avatar") { self.e(&e) } else { self.ui_text(&e) };
                o.insert("x".into(), v);
            }
            "word" => {
                let v = if p.is_op("(") {
                    let e = p.primary()?;
                    self.e(&e)
                } else {
                    json!(["s", parse_word(&mut p)?])
                };
                o.insert("x".into(), v);
            }
            "list" => {
                let src = p.expr(2)?;
                if !p.is_name("as") {
                    return p.err("list takes 'source as name'");
                }
                p.next()?;
                let var = p.expect_name()?.v.clone();
                o.insert("src".into(), self.e(&src));
                o.insert("as".into(), json!(var));
                self.mods(&mut p, el, &mut o)?;
                self.scopes.push(vec![var]);
                let mut kids = Vec::new();
                for k in &n.kids {
                    if k.toks.first().map_or(false, |t| t.is_name("on")) {
                        self.on_child(k, &mut o);
                    } else if k.toks.first().map_or(false, |t| t.is_name("empty")) {
                        if let Some(v) = self.view(k) {
                            o.insert("empty".into(), v);
                        }
                    } else if let Some(v) = self.view(k) {
                        kids.push(v);
                    }
                }
                self.scopes.pop();
                o.insert("k".into(), json!(kids));
                return Ok(J::Object(o));
            }
            "for" => {
                let mut vars = vec![p.expect_name()?.v.clone()];
                if p.is_op(",") {
                    p.next()?;
                    vars.push(p.expect_name()?.v.clone());
                }
                if !p.is_name("in") {
                    return p.err("expected 'in'");
                }
                p.next()?;
                let src = p.expr(2)?;
                o.insert("src".into(), self.e(&src));
                o.insert("vars".into(), json!(vars));
                self.mods(&mut p, el, &mut o)?;
                self.scopes.push(vars);
                let kids: Vec<J> = n.kids.iter().filter_map(|k| self.view(k)).collect();
                self.scopes.pop();
                o.insert("k".into(), json!(kids));
                return Ok(J::Object(o));
            }
            "input" => {
                let nm = p.expect_name()?.v.clone();
                let st = self.levels.iter().rev().find_map(|u| u.states.iter().find(|s| s.name == nm));
                let kind = input_kind(st.and_then(|s| s.ty.as_ref()), &nm);
                o.insert("bind".into(), json!(nm));
                o.insert("kind".into(), json!(kind));
            }
            "seg" => {
                let nm = p.expect_name()?.v.clone();
                let st = self.levels.iter().rev().find_map(|u| u.states.iter().find(|s| s.name == nm));
                let enum_name = match st.and_then(|s| s.ty.as_ref()) {
                    Some(TypeRef::Named(tn, _)) if self.prog.enum_def(tn).is_some() && !tn.contains('.') => Some(tn.clone()),
                    _ => None,
                };
                let mut opts = Vec::new();
                while p.is_any_name() && p.peek_at(1).map_or(false, |x| x.k == TK::Str) {
                    let w = p.next()?.v.clone();
                    let label = str_lit_text(p.next()?);
                    let val = match &enum_name {
                        Some(e) => json!(["enum", e, w]),
                        None => json!(["s", w]),
                    };
                    opts.push(json!([val, self.tr_text(&label)]));
                }
                o.insert("bind".into(), json!(nm));
                o.insert("opts".into(), json!(opts));
            }
            "optnum" => {
                if p.peek().map_or(false, |x| x.k == TK::Num) {
                    let v: f64 = p.next()?.v.parse().unwrap_or(0.0);
                    o.insert("n".into(), json!(v));
                }
            }
            "empty" => {
                o.insert("icon".into(), json!(parse_word(&mut p)?));
                let mut texts = Vec::new();
                while p.peek().map_or(false, |x| x.k == TK::Str) || p.is_op("(") {
                    let e = p.primary()?;
                    texts.push(self.ui_text(&e));
                }
                let mut it = texts.into_iter();
                o.insert("title".into(), it.next().unwrap_or(json!(["s", ""])));
                if let Some(m) = it.next() {
                    o.insert("msg".into(), m);
                }
            }
            _ => {}
        }
        self.mods(&mut p, el, &mut o)?;
        let mut kids = Vec::new();
        for k in &n.kids {
            if k.toks.first().map_or(false, |t| t.is_name("on")) {
                self.on_child(k, &mut o);
            } else if let Some(v) = self.view(k) {
                kids.push(v);
            }
        }
        if !kids.is_empty() {
            o.insert("k".into(), json!(kids));
        }
        Ok(J::Object(o))
    }

    /// `Tile(c)`: a component, found among the nested ones first; its props are matched to its params here.
    fn component(&mut self, n: &Node, p: &mut P) -> R<J> {
        let name = n.toks[0].v.clone();
        let e = p.unary()?;
        let (args, kwargs) = match &e {
            Expr::Call(_, a, k, _) => (a.clone(), k.clone()),
            _ => return p.err(&format!("a component is used as {}(args)", name)),
        };
        let mut found: Option<&'a UiDef> = None;
        for u in self.levels.iter().rev() {
            if let Some(c) = u.comps.iter().find(|c| c.name == name) {
                found = Some(c);
                break;
            }
        }
        if found.is_none() {
            found = self.prog.uis.iter().find(|u| u.kind == "component" && u.name == name);
        }
        let mut o = Map::new();
        self.mods(p, "component", &mut o)?;
        match found {
            Some(ui) => {
                let props = self.props_for(&ui.params, &args, &kwargs);
                o.insert("e".into(), json!("#c"));
                o.insert("c".into(), json!(name));
                o.insert("a".into(), props);
                Ok(J::Object(o))
            }
            None => {
                self.warn(n.line, format!("component {} has no {} version", name, self.target));
                Ok(json!({"e": "space", "n": 0}))
            }
        }
    }

    /// Arguments matched to a block's params: positional ones in order, named ones by name, then defaults.
    fn props_for(&mut self, params: &[Field], args: &[Arg], kwargs: &[(String, Expr)]) -> J {
        let mut set: Vec<(String, J)> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if let Some(p) = params.get(i) {
                let v = self.e(&a.e);
                set.push((p.name.clone(), v));
            }
        }
        for (k, v) in kwargs {
            let x = self.e(v);
            set.retain(|s| &s.0 != k);
            set.push((k.clone(), x));
        }
        for p in params {
            if !set.iter().any(|s| s.0 == p.name) {
                if let Some(d) = &p.default {
                    let v = self.e(d);
                    set.push((p.name.clone(), v));
                }
            }
        }
        json!(set.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>())
    }

    /// The modifiers after an element, and its `-> action`.
    fn mods(&mut self, p: &mut P, el: &str, o: &mut Map<String, J>) -> R<()> {
        while !p.eof() {
            let t = p.peek().unwrap();
            if t.is_op("->") {
                p.next()?;
                let line = t.line;
                let rest = p.rest();
                let st = parse_stmt(rest, line)?;
                let a = self.action(std::slice::from_ref(&st));
                o.insert("tap".into(), a);
                return Ok(());
            }
            if t.k == TK::Num {
                p.next()?;
                let v: f64 = t.v.parse().unwrap_or(0.0);
                if matches!(el, "avatar" | "image" | "spinner") {
                    o.insert("size".into(), json!([v]));
                } else {
                    o.insert("fs".into(), json!(v));
                }
                continue;
            }
            if t.k == TK::Pct {
                p.next()?;
                o.insert("w".into(), json!(t.v.trim_end_matches('%').parse::<f64>().unwrap_or(100.0)));
                continue;
            }
            if t.k != TK::Name {
                return p.err(&format!("unexpected '{}'", if t.k == TK::Str { "text" } else { t.v.as_str() }));
            }
            let w = t.v.as_str();
            if w == "if" {
                p.next()?;
                let e = p.expr(0)?;
                let c = self.e(&e);
                let v = match o.remove("if") {
                    Some(prev) => json!(["bin", "and", prev, c]),
                    None => c,
                };
                o.insert("if".into(), v);
                continue;
            }
            if MOD_FLAGS.contains(&w) {
                p.next()?;
                o.insert(w.to_string(), json!(true));
                continue;
            }
            if UI_COLORS.contains(&w) || self.prog.colors.contains(w) {
                p.next()?;
                o.insert("color".into(), json!(["s", w]));
                continue;
            }
            if MOD_ARGS.contains(&w) {
                p.next()?;
                let mut vals: Vec<J> = Vec::new();
                if p.is_op("(") && !p.peek().unwrap().sp {
                    p.next()?;
                    let (args, _) = p.args(")")?;
                    if w == "lines" && args.len() == 1 {
                        vals = self.lines(&args[0].e);
                    } else {
                        for a in &args {
                            let x = if w == "hint" { self.ui_text(&a.e) } else { self.e(&a.e) };
                            vals.push(x);
                        }
                    }
                } else if w == "lines" {
                    let e = p.expr(8)?;
                    vals = self.lines(&e);
                } else if w == "bg" {
                    vals.push(json!(["s", p.expect_name()?.v]));
                } else if w == "avatar" {
                    let e = p.expr(2)?;
                    vals.push(self.e(&e));
                } else {
                    let e = p.primary()?;
                    let x = if w == "hint" { self.ui_text(&e) } else { self.e(&e) };
                    vals.push(x);
                }
                let v = match w {
                    "pad" | "size" | "lines" => json!(vals),
                    _ => vals.into_iter().next().unwrap_or(J::Null),
                };
                o.insert(w.to_string(), v);
                continue;
            }
            // an unknown modifier: the checks report it
            p.next()?;
        }
        Ok(())
    }

    /// `lines 2..4` or `lines 3`: the first and the most lines of a text box.
    fn lines(&mut self, e: &Expr) -> Vec<J> {
        match e {
            Expr::Range(a, b, _) => vec![
                a.as_ref().map(|x| self.e(x)).unwrap_or(json!(1)),
                b.as_ref().map(|x| self.e(x)).unwrap_or(json!(12)),
            ],
            _ => {
                let n = self.e(e);
                vec![n.clone(), n]
            }
        }
    }

    /// An `on event -> action` line among an element's children.
    fn on_child(&mut self, k: &Node, o: &mut Map<String, J>) {
        let st = match parse_stmt(&k.toks, k.line) {
            Ok(s) => s,
            Err(e) => {
                self.warn(e.line, e.msg);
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
                Some(w @ ("tap" | "long_press" | "change")) => w.to_string(),
                Some(other) => {
                    self.warn(k.line, format!("'on {}' has no {} version", other, self.target));
                    return;
                }
                None => return,
            };
            let a = self.action(&body);
            o.insert(ev, a);
        }
    }

    /// Text shown in the UI: a literal that a messages entry translates is the translation.
    fn ui_text(&mut self, e: &Expr) -> J {
        if let Expr::Str(segs, _) = e {
            if segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                return json!(["s", self.tr_text(&lit_text(segs))]);
            }
        }
        self.e(e)
    }

    fn tr_text(&self, t: &str) -> String {
        self.tr.get(t).cloned().unwrap_or_else(|| t.to_string())
    }

    // ------------------------------------------------------------ statements

    fn stmts(&mut self, ss: &[Stmt]) -> Vec<J> {
        ss.iter().filter_map(|s| self.s(s)).collect()
    }

    fn s(&mut self, s: &Stmt) -> Option<J> {
        Some(match s {
            Stmt::Expr(e) => json!(["e", self.e(e)]),
            Stmt::Assign(ts, op, v, _) => {
                let targets: Vec<J> = ts.iter().map(|t| self.e(t)).collect();
                let op = match op {
                    AssignOp::Set => "=",
                    AssignOp::Add => "+",
                    AssignOp::Sub => "-",
                };
                json!(["=", targets, op, self.e(v)])
            }
            Stmt::If(chain, els, _) => {
                let arms: Vec<J> = chain.iter().map(|(c, b)| json!([self.e(c), self.stmts(b)])).collect();
                let e = els.as_ref().map(|b| json!(self.stmts(b)));
                json!(["if", arms, e])
            }
            Stmt::For(names, it, body, _) => {
                let src = self.e(it);
                self.scopes.push(names.clone());
                let b = self.stmts(body);
                self.scopes.pop();
                json!(["for", names, src, b])
            }
            Stmt::Return(es, _, _) => match es.len() {
                0 => json!(["ret", null]),
                1 => json!(["ret", self.e(&es[0])]),
                _ => json!(["ret", ["list", es.iter().map(|e| self.e(e)).collect::<Vec<_>>()]]),
            },
            Stmt::Check(c, other, _) => {
                let c = self.e(c);
                let o = self.s(other);
                json!(["if", [[["not", c], o.into_iter().collect::<Vec<_>>()]], null])
            }
            Stmt::Fail(code, e, cl, _) => {
                if let Some(e) = e {
                    return Some(json!(["throw", self.e(e)]));
                }
                let args = cl.with.as_ref().map(|w| self.e(w));
                let msg = match &cl.msg {
                    Some(Msg::Key(k)) => Some(json!(["msg", k, args.clone()])),
                    Some(Msg::Expr(m)) => Some(self.e(m)),
                    None => None,
                };
                let data = cl.data.as_ref().map(|d| self.e(d));
                json!(["fail", code.as_deref().unwrap_or("error"), cl.status, data, msg, args])
            }
            Stmt::Invalid(f, c, _) => json!(["invalid", f, c]),
            Stmt::Try(body, catches, _) => {
                let b = self.stmts(body);
                let (var, cb) = match catches.first() {
                    Some(cat) => {
                        if let Some(v) = &cat.var {
                            self.scopes.push(vec![v.clone()]);
                        }
                        let cb = self.stmts(&cat.body);
                        if cat.var.is_some() {
                            self.scopes.pop();
                        }
                        (cat.var.clone(), cb)
                    }
                    None => (None, Vec::new()),
                };
                json!(["try", b, var, cb])
            }
            Stmt::Lock(_, _, _, body, _) | Stmt::Transaction(body, _) => json!(["blk", self.stmts(body)]),
            Stmt::Queue(_, line) => {
                self.warn(*line, "queue runs only in the API");
                json!(["fail", "server_error", 500, null, ["s", "queue runs only in the API"], null])
            }
            Stmt::Report(e, _) => json!(["log", self.e(e)]),
            Stmt::Expect(..) => return None,
            Stmt::Continue(_) => json!(["cont"]),
            Stmt::Break(_) => json!(["brk"]),
            Stmt::Ui(u, _) => return self.ui_stmt(u),
        })
    }

    fn ui_stmt(&mut self, u: &UiStmt) -> Option<J> {
        let first = |g: &mut Self| u.exprs.first().map(|e| g.e(e)).unwrap_or(J::Null);
        Some(match u.kind.as_str() {
            "go" => {
                let path = first(self);
                let with = u.exprs.get(1).map(|w| self.e(w));
                json!(["go", path, with])
            }
            "back" => json!(["back"]),
            "toast" => json!(["toast", first(self)]),
            "error" => json!(["error", first(self)]),
            "copy" => json!(["copy", first(self)]),
            "haptic" => json!(["haptic", u.word.as_deref().unwrap_or("light")]),
            "open" => {
                let e = u.exprs.first()?;
                let (name, args, kwargs): (String, Vec<Arg>, Vec<(String, Expr)>) = match e {
                    Expr::Call(c, a, k, _) => match c.as_ref() {
                        Expr::Name(n, _) => (n.clone(), a.clone(), k.clone()),
                        _ => return None,
                    },
                    Expr::Name(n, _) => (n.clone(), Vec::new(), Vec::new()),
                    _ => return None,
                };
                let prog = self.prog;
                let props = match prog.uis.iter().find(|x| x.name == name && (x.kind == "sheet" || x.kind == "screen")) {
                    Some(ui) => self.props_for(&ui.params, &args, &kwargs),
                    None => json!([]),
                };
                json!(["open", name, props])
            }
            "menu" => {
                let mut items = Vec::new();
                for s in &u.body {
                    let it = match s {
                        Stmt::Ui(it, _) if it.kind == "item" => it,
                        _ => continue,
                    };
                    let (icon, label, cond) = match &it.word {
                        Some(w) => (json!(["s", w]), it.exprs.first(), it.exprs.get(1)),
                        None => (it.exprs.first().map(|e| self.e(e)).unwrap_or(J::Null), it.exprs.get(1), it.exprs.get(2)),
                    };
                    let label = label.map(|l| self.ui_text(l)).unwrap_or(json!(["s", ""]));
                    let show = cond.map(|c| self.e(c));
                    let act = match &it.act {
                        Some(a) => self.action(std::slice::from_ref(a.as_ref())),
                        None => self.action(&[]),
                    };
                    items.push(json!([show, icon, label, it.error, act]));
                }
                json!(["menu", items])
            }
            "debounce" => {
                self.uid += 1;
                let b = self.action(&u.body);
                json!(["debounce", format!("d{}", self.uid), u.ms, b])
            }
            _ => return None,
        })
    }

    // ------------------------------------------------------------ expressions

    fn e(&mut self, e: &Expr) -> J {
        match e {
            Expr::Name(n, _) => json!(["n", n]),
            Expr::Lit(l, _) => lit(l),
            Expr::Str(segs, _) => {
                if segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                    return json!(["s", lit_text(segs)]);
                }
                let parts: Vec<J> = segs
                    .iter()
                    .map(|s| match s {
                        StrSeg::Lit(t) => json!(t),
                        StrSeg::Expr(x) => self.e(x),
                    })
                    .collect();
                json!(["str", parts])
            }
            Expr::Lambda(ps, body, _) => {
                self.scopes.push(ps.clone());
                let b = self.e(body);
                self.scopes.pop();
                json!(["fn", ps, b])
            }
            Expr::Api(call) => self.api_call(call),
            Expr::Match(subj, arms, _) => {
                let s = subj.as_ref().map(|x| self.e(x));
                let arms: Vec<J> = arms.iter().map(|a| json!([a.pats.iter().map(|p| self.e(p)).collect::<Vec<_>>(), self.stmts(&a.body)])).collect();
                json!(["match", s, arms])
            }
            Expr::Transaction(body, _) => json!(["do", self.stmts(body)]),
            Expr::Tuple(xs, _) | Expr::List(xs, _) => json!(["list", xs.iter().map(|x| self.e(x)).collect::<Vec<_>>()]),
            Expr::Map(entries, _) => {
                let items: Vec<J> = entries.iter().map(|(k, v)| json!([k, self.e(v)])).collect();
                json!(["map", items])
            }
            Expr::Member(o, name, _, _) => json!([".", self.e(o), name]),
            Expr::Call(callee, args, kwargs, _) => {
                let c = self.e(callee);
                let a: Vec<J> = args.iter().map(|a| if a.desc { json!(["desc", self.e(&a.e)]) } else { self.e(&a.e) }).collect();
                let k: Vec<J> = kwargs.iter().map(|(k, v)| json!([k, self.e(v)])).collect();
                json!(["call", c, a, k])
            }
            Expr::Index(o, i, _) => json!(["idx", self.e(o), self.e(i)]),
            Expr::Pick(o, items, _) => {
                let src = self.e(o);
                let mut parts = Vec::new();
                for it in items {
                    match it {
                        OutItem::Path(Expr::Name(n, _)) => parts.push(json!([n, [".", ["n", "it"], n]])),
                        OutItem::Path(e) => parts.push(json!([path_key(e), self.e(e)])),
                        OutItem::Key(k, e, _) => parts.push(json!([k, self.e(e)])),
                        OutItem::Default => {}
                    }
                }
                json!(["pick", src, parts])
            }
            Expr::Bin(op, a, b, _) => json!(["bin", op.text(), self.e(a), self.e(b)]),
            Expr::Not(x, _) => json!(["not", self.e(x)]),
            Expr::Neg(x, _) => json!(["neg", self.e(x)]),
            Expr::Spread(x, _) => json!(["...", self.e(x)]),
            Expr::Range(a, b, _) => json!(["range", a.as_ref().map(|x| self.e(x)), b.as_ref().map(|x| self.e(x))]),
            Expr::Tern(c, a, b, _) => json!(["?", self.e(c), self.e(a), self.e(b)]),
            Expr::Iff(x, c, _) => json!(["iff", self.e(x), self.e(c)]),
            Expr::AssignE(t, v, _) => json!(["=e", self.e(t), self.e(v)]),
        }
    }

    /// `get doctors/{id}(args)`: the endpoint it names, matched now; the call keeps the values of the path's
    /// `:params` and the arguments by name.
    fn api_call(&mut self, call: &ApiCall) -> J {
        let segs: Vec<&ApiSeg> = call.segs.iter().filter(|s| !matches!(s, ApiSeg::Lit(t) if t.is_empty())).collect();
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
        let shown: Vec<String> = segs
            .iter()
            .map(|s| match s {
                ApiSeg::Lit(t) => t.clone(),
                ApiSeg::Expr(_) => "{…}".into(),
            })
            .collect();
        let i = match best {
            Some(b) => b.0,
            None => {
                let what = format!("{} {}", call.method, shown.join("/"));
                self.warn(call.line, format!("{}: no endpoint matches", what));
                return json!(["noapi", what]);
            }
        };
        let ep = &prog.endpoints[i];
        let mut vals = Vec::new();
        for (s, es) in segs.iter().zip(ep.segs.iter()) {
            if es.starts_with(':') {
                vals.push(match s {
                    ApiSeg::Expr(e) => self.e(e),
                    ApiSeg::Lit(t) => json!(["s", t]),
                });
            }
        }
        let mut data: Vec<(String, J)> = Vec::new();
        for (j, a) in call.args.iter().enumerate() {
            let k = match &a.e {
                Expr::Name(n, _) => Some(n.clone()),
                _ => ep.params.get(j).map(|p| p.name.clone()),
            };
            if let Some(k) = k {
                let v = self.e(&a.e);
                data.retain(|d| d.0 != k);
                data.push((k, v));
            }
        }
        for (k, v) in &call.kwargs {
            let x = self.e(v);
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
        let first = if call.paged { call.opts.first().map(|f| self.e(f)) } else { None };
        let data: Vec<J> = data.into_iter().map(|(k, v)| json!([k, v])).collect();
        json!(["api", t, vals, data, call.paged, first, self.auto])
    }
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

fn lit(l: &Lit) -> J {
    match l {
        Lit::Null => J::Null,
        Lit::Bool(b) => json!(b),
        Lit::Int(n) => json!(*n as f64),
        Lit::Num(f) if !f.is_finite() => J::Null,
        Lit::Num(f) => json!(f),
        Lit::Dur(ms) => json!(["dur", ms]),
        Lit::Size(n) => json!(*n as f64),
        Lit::Pct(p) => json!(p),
        Lit::Regex(r) => {
            let end = r.rfind('/').unwrap_or(0);
            let (pat, flags) = if end >= 1 { (&r[1..end], &r[end + 1..]) } else { (r.as_str(), "") };
            json!(["re", pat, flags])
        }
        Lit::Color(c) => json!(["s", c]),
    }
}

/// The kind of text box for a state: from its type, or else from its name.
fn input_kind(ty: Option<&TypeRef>, name: &str) -> &'static str {
    if let Some(TypeRef::Named(t, _)) = ty {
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
