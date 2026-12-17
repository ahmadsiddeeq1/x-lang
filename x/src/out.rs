// JSON output: values, `out` shapes of rows, and messages.

use crate::ast::*;
use crate::interp::{Ctx, XR};
use crate::timeutil as tu;
use crate::value::*;
use indexmap::IndexMap;
use serde_json::{Map as JMap, Value as J};
use std::collections::HashSet;

pub fn from_json(j: &J) -> Value {
    match j {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Num(n.as_f64().unwrap_or(0.0)),
        },
        J::String(s) => text(s),
        J::Array(a) => list(a.iter().map(from_json).collect()),
        J::Object(o) => {
            let mut m = IndexMap::new();
            for (k, v) in o {
                m.insert(k.clone(), from_json(v));
            }
            map(m)
        }
    }
}

/// The JSON key of an `out` path: `phone.local` → phone_local, `stage{id}` → stage, `rels.where(c)` → rels.
pub fn out_key(e: &Expr) -> Option<String> {
    match e {
        Expr::Name(n, _) => Some(n.clone()),
        Expr::Member(b, n, _, _) => match out_key(b) {
            Some(base) => Some(format!("{}_{}", base, n)),
            None => Some(n.clone()),
        },
        Expr::Pick(b, _, _) => out_key(b),
        Expr::Call(c, _, _, _) => match c.as_ref() {
            Expr::Member(b, _, _, _) => out_key(b),
            Expr::Name(n, _) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    }
}

const BUILTIN_EN: [(&str, &str); 16] = [
    ("validation_failed", "The given data was invalid."),
    ("unauthenticated", "Unauthenticated."),
    ("forbidden", "This action is unauthorized."),
    ("account_disabled", "This account is disabled."),
    ("not_found", "Not found."),
    ("route_not_found", "Route not found."),
    ("method_not_allowed", "Method not allowed."),
    ("file_too_large", "The file is too large."),
    ("too_many_requests", "Too many requests. Please try again later."),
    ("try_again", "Please try again."),
    ("invalid_signature", "Invalid signature."),
    ("maintenance", "The service is under maintenance."),
    ("server_error", "Server error."),
    ("ok", "OK"),
    ("has_dependents", "This record is still in use."),
    ("expect_failed", "Expectation failed."),
];

const BUILTIN_AR: [(&str, &str); 16] = [
    ("validation_failed", "البيانات المدخلة غير صحيحة."),
    ("unauthenticated", "يجب تسجيل الدخول."),
    ("forbidden", "غير مصرح لك بهذا الإجراء."),
    ("account_disabled", "هذا الحساب معطل."),
    ("not_found", "غير موجود."),
    ("route_not_found", "المسار غير موجود."),
    ("method_not_allowed", "الطريقة غير مسموحة."),
    ("file_too_large", "الملف كبير جداً."),
    ("too_many_requests", "طلبات كثيرة. حاول لاحقاً."),
    ("try_again", "حاول مرة أخرى."),
    ("invalid_signature", "توقيع غير صالح."),
    ("maintenance", "الخدمة قيد الصيانة."),
    ("server_error", "حدث خطأ في الخادم."),
    ("ok", "تم"),
    ("has_dependents", "هذا السجل مستخدم في مكان آخر."),
    ("expect_failed", "فشل التحقق."),
];

pub fn humanize(code: &str) -> String {
    let s = code.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

impl<'a> Ctx<'a> {
    pub fn message(&mut self, key: &str, args: &Value) -> String {
        let loc = self.prog.app.locale.clone();
        let prog = self.prog;
        let found = prog
            .messages
            .iter()
            .filter(|(l, _)| *l == loc)
            .chain(prog.messages.iter().filter(|(l, _)| *l != loc))
            .find_map(|(_, m)| m.get(key));
        if let Some(segs) = found {
            let env = new_env(None, None, true);
            if let Value::Map(m) = args {
                for (k, v) in m.borrow().iter() {
                    set_var(&env, k, v.clone());
                }
            }
            let mut s = String::new();
            for seg in segs {
                match seg {
                    StrSeg::Lit(t) => s.push_str(t),
                    StrSeg::Expr(e) => match self.eval(e, &env) {
                        Ok(v) => {
                            let shown = match &v {
                                Value::Enum(..) => self.member(v.clone(), "label", None, &env).map(|x| self.show(&x)).unwrap_or_default(),
                                _ => self.show(&v),
                            };
                            s.push_str(&shown)
                        }
                        Err(_) => {
                            s.push('{');
                            s.push('}');
                        }
                    },
                }
            }
            return s;
        }
        let table: &[(&str, &str)] = if loc == "ar" { &BUILTIN_AR } else { &BUILTIN_EN };
        if let Some((_, m)) = table.iter().find(|(k, _)| *k == key) {
            return m.to_string();
        }
        humanize(key)
    }

    pub fn error_message(&mut self, e: &ErrVal) -> String {
        if let Some(t) = &e.msg_text {
            return t.clone();
        }
        let key = e.msg.clone().unwrap_or_else(|| e.code.clone());
        let args = e.args.clone();
        self.message(&key, &args)
    }

    pub fn to_json(&mut self, v: &Value) -> XR<J> {
        Ok(match v {
            Value::Null => J::Null,
            Value::Bool(b) => J::Bool(*b),
            Value::Int(n) => J::from(*n),
            Value::Num(n) => serde_json::Number::from_f64(*n).map(J::Number).unwrap_or(J::Null),
            Value::Text(s) => J::String(s.to_string()),
            Value::Dur(d) => {
                if d % 1000 == 0 {
                    J::from(d / 1000)
                } else {
                    serde_json::Number::from_f64(*d as f64 / 1000.0).map(J::Number).unwrap_or(J::Null)
                }
            }
            Value::Time(t) => J::String(tu::iso_time(*t)),
            Value::Date(d) => J::String(tu::date_text(*d)),
            Value::List(_) | Value::Tuple(_) | Value::Query(_) | Value::Page(_) => {
                let items = self.iter_values(v)?;
                self.preload_shape(&items, "")?;
                let mut out = Vec::with_capacity(items.len());
                for x in &items {
                    out.push(self.to_json(x)?);
                }
                J::Array(out)
            }
            Value::Map(m) => {
                let entries: Vec<(String, Value)> = m.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let mut o = JMap::new();
                for (k, x) in entries {
                    if k.starts_with("__") {
                        continue;
                    }
                    o.insert(k, self.to_json(&x)?);
                }
                J::Object(o)
            }
            Value::Enum(..) => J::String(self.show(v)),
            Value::Row(_) => self.out_row(v, "", vec![])?,
            Value::Reply(r) => {
                let d = r.data.clone();
                self.to_json(&d)?
            }
            Value::Error(e) => {
                let msg = self.error_message(e);
                serde_json::json!({"code": e.code, "message": msg})
            }
            Value::Phone(p) => J::String(p.to_string()),
            Value::Password(_) => J::Null,
            Value::File(f) => J::String(self.file_url(f)),
            Value::Model(_) | Value::EnumType(_) => J::String(self.show(v)),
            Value::Range(a, b) => {
                let (a, b) = ((**a).clone(), (**b).clone());
                J::Array(vec![self.to_json(&a)?, self.to_json(&b)?])
            }
            Value::Fn(_) | Value::Builtin(_) | Value::Regex(..) => J::Null,
        })
    }

    /// A row through one of its model's `out` shapes ("" = the default).
    pub fn out_row(&mut self, row: &Value, shape: &str, kw: Vec<(String, Value)>) -> XR<J> {
        let m = match row {
            Value::Row(r) => r.borrow().model,
            _ => return self.to_json(row),
        };
        if self.depth > 60 {
            return Err(self.bug("out shapes include each other too deeply"));
        }
        let md = self.model(m);
        let def = match md.outs.get(shape) {
            Some(d) => d,
            None if shape.is_empty() => return self.auto_out(row),
            None => return Err(self.bug(format!("{} has no out shape '{}'", md.name, shape))),
        };
        let env = new_env(None, Some(row.clone()), true);
        for p in &def.params {
            let v = match kw.iter().find(|k| k.0 == p.name) {
                Some(k) => k.1.clone(),
                None => match &p.default {
                    Some(d) => self.eval(d, &env)?,
                    None => Value::Null,
                },
            };
            set_var(&env, &p.name, v);
        }
        self.depth += 1;
        let r = self.shape_items_in(row, &def.items, &env, shape);
        self.depth -= 1;
        Ok(J::Object(r?))
    }

    fn auto_out(&mut self, row: &Value) -> XR<J> {
        let r = match row {
            Value::Row(r) => r.clone(),
            _ => unreachable!(),
        };
        let m = r.borrow().model;
        let md = self.model(m);
        let mut o = JMap::new();
        let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
        o.insert("id".into(), self.to_json(&id)?);
        for f in md.fields.iter().filter(|f| f.is_column()) {
            if f.hidden || matches!(f.kind, Kind::Scalar(Sc::Password)) {
                continue;
            }
            let v = r.borrow().vals.get(&f.column()).cloned().unwrap_or(Value::Null);
            o.insert(f.column(), self.to_json(&v)?);
        }
        for c in ["created_at", "updated_at"] {
            let v = r.borrow().vals.get(c).cloned().unwrap_or(Value::Null);
            o.insert(c.into(), self.to_json(&v)?);
        }
        Ok(J::Object(o))
    }

    pub fn shape_items(&mut self, v: &Value, items: &'static [OutItem], env: &Env) -> XR<JMap<String, J>> {
        self.shape_items_in(v, items, env, "\u{0}")
    }

    fn shape_items_in(&mut self, v: &Value, items: &'static [OutItem], env: &Env, shape: &str) -> XR<JMap<String, J>> {
        let mut o = JMap::new();
        for it in items {
            match it {
                OutItem::Default => {
                    if shape.is_empty() {
                        return Err(self.bug("'...' in the default out shape would include itself"));
                    }
                    if let J::Object(d) = self.out_row(v, "", vec![])? {
                        for (k, x) in d {
                            o.insert(k, x);
                        }
                    }
                }
                OutItem::Key(k, e, omit) => {
                    let x = self.eval(e, env)?;
                    let j = self.to_json(&x)?;
                    if *omit && j.is_null() {
                        continue;
                    }
                    o.insert(k.clone(), j);
                }
                OutItem::Path(e) => {
                    let key = match out_key(e) {
                        Some(k) => k,
                        None => return Err(self.bug("an out item needs a key: write key: expr")),
                    };
                    let x = self.eval(e, env)?;
                    let j = self.to_json(&x)?;
                    o.insert(key, j);
                }
            }
        }
        Ok(o)
    }
}

// ---------------------------------------------------------------- loading relations for lists

/// `a.b.c` as a path of names, or None.
fn chain(e: &Expr) -> Option<Vec<String>> {
    match e {
        Expr::Name(n, _) => Some(vec![n.clone()]),
        Expr::Member(b, n, _, _) => {
            let mut c = chain(b)?;
            c.push(n.clone());
            Some(c)
        }
        Expr::Pick(b, _, _) => chain(b),
        Expr::Call(c, _, _, _) => match c.as_ref() {
            Expr::Member(b, n, _, _) => {
                let mut c = chain(b)?;
                c.push(n.clone());
                Some(c)
            }
            _ => None,
        },
        _ => None,
    }
}

/// The paths of names an expression reads from its row (`slot.doctor`, `stage`).
fn paths_in_expr(e: &Expr, out: &mut Vec<Vec<String>>) {
    if let Some(c) = chain(e) {
        out.push(c);
        return;
    }
    let mut go = |x: &Expr| paths_in_expr(x, out);
    match e {
        Expr::Str(segs, _) => {
            for s in segs {
                if let StrSeg::Expr(x) = s {
                    go(x);
                }
            }
        }
        Expr::Match(subj, arms, _) => {
            if let Some(x) = subj {
                go(x);
            }
            for a in arms {
                for p in &a.pats {
                    go(p);
                }
                for st in &a.body {
                    if let Stmt::Expr(x) = st {
                        go(x);
                    }
                }
            }
        }
        Expr::Tuple(xs, _) | Expr::List(xs, _) => xs.iter().for_each(go),
        Expr::Map(es, _) => es.iter().for_each(|(_, x)| go(x)),
        Expr::Call(c, args, kw, _) => {
            go(c);
            args.iter().for_each(|a| go(&a.e));
            kw.iter().for_each(|(_, x)| go(x));
        }
        Expr::Member(b, _, _, _) | Expr::Pick(b, _, _) => go(b),
        Expr::Index(a, b, _) | Expr::Bin(_, a, b, _) => {
            go(a);
            go(b);
        }
        Expr::Not(x, _) | Expr::Neg(x, _) | Expr::Spread(x, _) => go(x),
        Expr::Tern(a, b, c, _) => {
            go(a);
            go(b);
            go(c);
        }
        Expr::Iff(x, c, _) => {
            go(x);
            go(c);
        }
        _ => {}
    }
}

fn paths_in_items(items: &[OutItem], out: &mut Vec<Vec<String>>) -> bool {
    let mut default = false;
    for it in items {
        match it {
            OutItem::Default => default = true,
            OutItem::Key(_, e, _) | OutItem::Path(e) => paths_in_expr(e, out),
        }
    }
    default
}

impl<'a> Ctx<'a> {
    /// Before a list of rows goes out through a shape, loads the belongs-to rows the shape reads:
    /// one query per relation instead of one per row.
    pub fn preload_shape(&mut self, items: &[Value], shape: &str) -> XR<()> {
        let m = match self.list_model(items) {
            Some(m) => m,
            None => return Ok(()),
        };
        let md = self.model(m);
        let def = match md.outs.get(shape) {
            Some(d) => d,
            None => return Ok(()),
        };
        let mut paths = Vec::new();
        if paths_in_items(&def.items, &mut paths) && !shape.is_empty() {
            if let Some(d) = md.outs.get("") {
                paths_in_items(&d.items, &mut paths);
            }
        }
        self.preload_paths(items, paths)
    }

    /// The same for `list{a b.c}`.
    pub fn preload_items(&mut self, items: &[Value], out_items: &[OutItem]) -> XR<()> {
        let m = match self.list_model(items) {
            Some(m) => m,
            None => return Ok(()),
        };
        let mut paths = Vec::new();
        if paths_in_items(out_items, &mut paths) {
            if let Some(d) = self.model(m).outs.get("") {
                paths_in_items(&d.items, &mut paths);
            }
        }
        self.preload_paths(items, paths)
    }

    fn list_model(&self, items: &[Value]) -> Option<u32> {
        if items.len() < 2 {
            return None;
        }
        let m = match items.first() {
            Some(Value::Row(r)) => r.borrow().model,
            _ => return None,
        };
        if items.iter().all(|x| matches!(x, Value::Row(r) if r.borrow().model == m)) {
            Some(m)
        } else {
            None
        }
    }

    fn preload_paths(&mut self, items: &[Value], mut paths: Vec<Vec<String>>) -> XR<()> {
        paths.sort();
        paths.dedup();
        for p in paths {
            self.preload_path(items.to_vec(), &p, 0)?;
        }
        Ok(())
    }

    fn preload_path(&mut self, rows: Vec<Value>, path: &[String], depth: usize) -> XR<()> {
        if path.is_empty() || rows.is_empty() || depth > 4 {
            return Ok(());
        }
        let m = match rows.first() {
            Some(Value::Row(r)) => r.borrow().model,
            _ => return Ok(()),
        };
        let md = self.model(m);
        let name = &path[0];
        if let Some(ce) = md.computed(name) {
            let mut inner = Vec::new();
            paths_in_expr(ce, &mut inner);
            for mut p in inner {
                p.extend(path[1..].iter().cloned());
                self.preload_path(rows.clone(), &p, depth + 1)?;
            }
            return Ok(());
        }
        let f = match md.field(name) {
            Some(f) => f,
            None => return Ok(()),
        };
        let tm = match &f.kind {
            Kind::BelongsTo(t) => match self.model_idx(t) {
                Some(x) => x,
                None => return Ok(()),
            },
            _ => return Ok(()),
        };
        let col = f.column();
        let mut ids: Vec<Value> = Vec::new();
        let mut seen = HashSet::new();
        for r in &rows {
            if let Value::Row(rr) = r {
                let id = rr.borrow().vals.get(&col).cloned().unwrap_or(Value::Null);
                if id.is_null() {
                    continue;
                }
                let key = self.show(&id);
                if self.cache.contains_key(&(tm, key.clone())) || !seen.insert(key) {
                    continue;
                }
                ids.push(id);
            }
        }
        for chunk in ids.chunks(500) {
            let mut q = Query::all(tm);
            q.trashed = true;
            let marks: Vec<&str> = chunk.iter().map(|_| "?").collect();
            let params = chunk.iter().map(|x| self.sqlv(x)).collect();
            q.conds.push(Sql::new(format!("t0.id IN ({})", marks.join(", ")), params));
            self.query_rows(&q)?;
        }
        if path.len() > 1 {
            let mut next = Vec::new();
            let mut seen2 = HashSet::new();
            for r in &rows {
                if let Value::Row(rr) = r {
                    let id = rr.borrow().vals.get(&col).cloned().unwrap_or(Value::Null);
                    let key = self.show(&id);
                    if let Some(x) = self.cache.get(&(tm, key.clone())) {
                        if seen2.insert(key) {
                            next.push(x.clone());
                        }
                    }
                }
            }
            self.preload_path(next, &path[1..], depth + 1)?;
        }
        Ok(())
    }
}
