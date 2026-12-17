// The admin panel's JSON API under `<admin path>/_api/`, which the page in web/admin.js calls.
// Every call but `boot` and `login` needs a signed-in, active admin.

use crate::admin::*;
use crate::ast::*;
use crate::interp::*;
use crate::server::{label, Request, Response, V};
use crate::timeutil as tu;
use crate::value::*;
use serde_json::{json, Map as JMap, Value as J};
use std::rc::Rc;

const COLOR_WORDS: [&str; 19] = [
    "gray", "grey", "primary", "success", "warning", "danger", "info", "indigo", "blue", "green", "red", "amber", "orange", "purple", "pink",
    "teal", "cyan", "black", "white",
];
const PAGE_MAX: i64 = 100;
const OPTIONS_MAX: i64 = 1000;

fn fail(code: &str, status: u16, msg: &str) -> Flow {
    let mut e = ErrVal::new(code, status);
    e.msg_text = Some(msg.to_string());
    Flow::Err(Rc::new(e))
}

fn invalid(errors: Vec<(String, String)>) -> Flow {
    let mut e = ErrVal::new("validation_failed", 422);
    e.errors = errors;
    Flow::Err(Rc::new(e))
}

fn humanize(name: &str) -> String {
    let s = name.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

/// `1234567.5` as `1,234,567.5`.
fn money(n: f64) -> String {
    let neg = n < 0.0;
    let r = (n.abs() * 100.0).round() / 100.0;
    let whole = r.trunc() as i64;
    let frac = ((r - r.trunc()) * 100.0).round() as i64;
    let digits = whole.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if frac > 0 {
        out.push_str(&format!(".{:02}", frac).trim_end_matches('0').to_string());
    }
    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

struct Login {
    field: String,
    phone: bool,
}

impl<'a> Ctx<'a> {
    pub fn admin_handle(&mut self, a: &'static AdminDef, rest: &str, req: &Request) -> Response {
        self.file = a.file;
        let r = self.admin_route(a, rest, req);
        match r {
            Ok(j) => Response { status: 200, body: j },
            Err(Flow::Err(e)) => {
                if e.status >= 500 {
                    eprintln!("{} {} -> {} {}", req.method, req.path, e.code, e.detail);
                }
                self.error_response(&e, false)
            }
            Err(_) => self.error_response(&ErrVal::new("server_error", 500), false),
        }
    }

    fn admin_route(&mut self, a: &'static AdminDef, rest: &str, req: &Request) -> XR<J> {
        let input = self.read_input(req)?;
        let given = input.keys().cloned().collect();
        self.req = Some(ReqInfo { input: input.clone(), given, ip: req.ip.clone(), base: req.base.clone() });
        let segs: Vec<String> = rest.trim_matches('/').split('/').filter(|s| !s.is_empty()).map(crate::server::url_decode).collect();
        let method = req.method.to_uppercase();
        if let Some(h) = &req.auth {
            if let Some((tid, user)) = self.resolve_token(h)? {
                self.me = user;
                self.token_id = Some(tid);
            }
        }
        let s = |i: usize| segs.get(i).map(|x| x.as_str()).unwrap_or("");
        match (method.as_str(), s(0)) {
            ("GET", "boot") => return self.admin_boot(a),
            ("POST", "login") => return self.admin_login(a, &input, &req.ip),
            _ => {}
        }
        if self.me.is_null() {
            return Err(fail("unauthenticated", 401, if self.ar() { "سجّل الدخول أولاً." } else { "Sign in first." }));
        }
        let me = self.me.clone();
        if !self.admin_ok(&me)? {
            return Err(fail("forbidden", 403, if self.ar() { "هذا الحساب لا يستطيع دخول لوحة التحكم." } else { "This account can't use the admin." }));
        }
        if method == "POST" && s(0) == "logout" {
            self.logout()?;
            return Ok(json!({"ok": true}));
        }
        if s(0) != "r" || segs.len() < 2 {
            return Err(fail("route_not_found", 404, "Not found."));
        }
        let ri = match a.resources.iter().position(|r| r.id == s(1)) {
            Some(i) => i,
            None => return Err(fail("route_not_found", 404, "Not found.")),
        };
        let res: &'static Resource = &a.resources[ri];
        let parent = self.admin_parent(a, res)?;
        match (method.as_str(), segs.len(), s(2)) {
            ("GET", 2, _) => self.admin_list(a, res, &parent),
            ("POST", 2, _) => self.admin_save(a, res, &parent, None, &input),
            ("GET", 3, "new") => self.admin_record(a, res, &parent, None),
            ("POST", 3, "state") => {
                let id = input.get("_id").cloned().unwrap_or(J::Null);
                let record = self.admin_find(res, &id)?;
                let st = self.admin_state(a, res, &parent, &record, &input)?;
                Ok(st.json)
            }
            ("POST", 3, "delete") => {
                let ids = input.get("ids").cloned().unwrap_or(J::Null);
                self.admin_delete_many(res, &ids)
            }
            ("POST", 3, "reorder") => {
                let ids = input.get("ids").cloned().unwrap_or(J::Null);
                self.admin_reorder(res, &ids)
            }
            ("POST", 4, "bulk") => {
                let ids = input.get("ids").cloned().unwrap_or(J::Null);
                self.admin_bulk(res, s(3), &ids)
            }
            ("GET", 4, "options") => {
                let q = input.get("q").and_then(|x| x.as_str()).unwrap_or("").to_string();
                self.admin_options(res, s(3), &q)
            }
            ("GET", 3, id) => {
                let record = self.admin_find(res, &J::String(id.to_string()))?;
                if record.is_null() {
                    return Err(fail("not_found", 404, "Not found."));
                }
                self.admin_record(a, res, &parent, Some(record))
            }
            ("PUT", 3, id) | ("POST", 3, id) => {
                let record = self.admin_find(res, &J::String(id.to_string()))?;
                if record.is_null() {
                    return Err(fail("not_found", 404, "Not found."));
                }
                self.admin_save(a, res, &parent, Some(record), &input)
            }
            ("DELETE", 3, id) => {
                let ids = json!([id]);
                self.admin_delete_many(res, &ids)
            }
            ("POST", 5, id) if s(3) == "toggle" => {
                let record = self.admin_find(res, &J::String(id.to_string()))?;
                if record.is_null() {
                    return Err(fail("not_found", 404, "Not found."));
                }
                let on = input.get("value").map_or(false, |v| v.as_bool().unwrap_or(false) || v.as_str() == Some("true"));
                self.admin_toggle(a, res, record, s(4), on)
            }
            _ => Err(fail("route_not_found", 404, "Not found.")),
        }
    }

    fn ar(&self) -> bool {
        self.prog.app.locale == "ar"
    }

    fn admin_ok(&mut self, user: &Value) -> XR<bool> {
        if let Some(active) = self.prog.auth.as_ref().and_then(|a| a.active.as_ref()) {
            let env = new_env(None, Some(user.clone()), true);
            if !self.eval(active, &env)?.truthy() {
                return Ok(false);
            }
        }
        let env = new_env(None, None, true);
        Ok(self.member(user.clone(), "is_admin", None, &env)?.truthy())
    }

    // ------------------------------------------------------------ signing in

    fn admin_login_field(&self, a: &AdminDef) -> Option<Login> {
        let auth = self.prog.auth.as_ref()?;
        let um = self.model_idx(&auth.user)?;
        let md = self.model(um);
        let name = a.login.clone().or_else(|| auth.login.first().cloned()).or_else(|| {
            md.fields.iter().find(|f| matches!(f.kind, Kind::Scalar(Sc::Email | Sc::Phone))).map(|f| f.name.clone())
        })?;
        let phone = matches!(md.field(&name).map(|f| &f.kind), Some(Kind::Scalar(Sc::Phone)));
        Some(Login { field: name, phone })
    }

    fn admin_boot(&mut self, a: &'static AdminDef) -> XR<J> {
        let brand = match &a.brand {
            Some(e) => {
                let env = new_env(None, None, true);
                let v = self.eval(e, &env).unwrap_or(Value::Null);
                self.show(&v)
            }
            None => String::new(),
        };
        let brand = if brand.is_empty() { self.prog.app.name.clone() } else { brand };
        let login = self.admin_login_field(a);
        let mut colors = JMap::new();
        for (n, hex) in &self.prog.color_values {
            colors.insert(n.clone(), J::String(hex.clone()));
        }
        let mut out = json!({
            "app": self.prog.app.name,
            "brand": brand,
            "color": a.color,
            "font": a.font,
            "collapsible": a.collapsible,
            "login": login.as_ref().map(|l| l.field.clone()),
            "login_phone": login.as_ref().map_or(false, |l| l.phone),
            "locale": self.prog.app.locale,
            "dir": if self.ar() { "rtl" } else { "ltr" },
            "colors": colors,
            "me": null,
            "schema": null,
        });
        let me = self.me.clone();
        if !me.is_null() && self.admin_ok(&me)? {
            let name = self.row_title(&me);
            out["me"] = json!({"id": self.plain_json(&me), "name": name});
            out["schema"] = self.admin_schema(a)?;
        }
        Ok(out)
    }

    fn admin_login(&mut self, a: &'static AdminDef, input: &JMap<String, J>, ip: &str) -> XR<J> {
        let ar = self.ar();
        let wrong = if ar { "بيانات الدخول غير صحيحة." } else { "These credentials do not match our records." };
        // ten tries in five minutes for each address
        {
            let now = tu::now_ms();
            let mut rates = self.sh.rates.lock().unwrap();
            let e = rates.entry(format!("admin-login|{}", ip)).or_insert((now + 300_000, 0));
            if e.0 < now {
                *e = (now + 300_000, 0);
            }
            e.1 += 1;
            if e.1 > 10 {
                return Err(fail("too_many_requests", 429, if ar { "محاولات كثيرة. حاول بعد دقائق." } else { "Too many tries. Try again in a few minutes." }));
            }
        }
        let login = match self.admin_login_field(a) {
            Some(l) => l,
            None => return Err(fail("server_error", 500, "The app has no auth block.")),
        };
        let um = self.model_idx(&self.prog.auth.as_ref().unwrap().user).unwrap();
        let given = input.get("login").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let password = input.get("password").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let key = if login.phone {
            match crate::phone::normalize(&given, &self.prog.app.region, false) {
                Some(p) => Value::Phone(Rc::from(p.as_str())),
                None => Value::Null,
            }
        } else {
            text(&given.to_lowercase())
        };
        let mut user = Value::Null;
        if !key.is_null() && !given.is_empty() {
            let q = Query::all(um);
            let c = self.field_eq(&q, &login.field, &key)?;
            let mut q = q;
            q.conds.push(c);
            q.limit = Some(1);
            user = self.query_rows(&q)?.into_iter().next().unwrap_or(Value::Null);
            if user.is_null() && !login.phone {
                // emails kept as typed
                let q = Query::all(um);
                let c = self.field_eq(&q, &login.field, &text(&given))?;
                let mut q = q;
                q.conds.push(c);
                q.limit = Some(1);
                user = self.query_rows(&q)?.into_iter().next().unwrap_or(Value::Null);
            }
        }
        let md = self.model(um);
        let pw_field = md.fields.iter().find(|f| matches!(f.kind, Kind::Scalar(Sc::Password))).map(|f| f.name.clone());
        let hash = match (&user, &pw_field) {
            (Value::Row(_), Some(f)) => match self.member(user.clone(), f, None, &new_env(None, None, true))? {
                Value::Password(h) => h.to_string(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        // a hash is checked even when there is no such user, so both take as long
        let dummy = "$2b$10$CwTycUXWue0Thq9StjUM0uJ8DPLKXt1FYrK0p1T0.2ZbW0f8X1lG2";
        let ok = bcrypt::verify(&password, if hash.is_empty() { dummy } else { &hash }).unwrap_or(false) && !hash.is_empty();
        if !ok {
            return Err(invalid(vec![("login".into(), wrong.into())]));
        }
        if !self.admin_ok(&user)? {
            return Err(invalid(vec![("login".into(), (if ar { "هذا الحساب لا يستطيع دخول لوحة التحكم." } else { "This account can't use the admin." }).into())]));
        }
        let t = self.login(user.clone(), Some("admin".into()))?;
        let token = match &t {
            Value::Map(m) => m.borrow().get("token").map(|v| self.show(v)).unwrap_or_default(),
            _ => String::new(),
        };
        self.me = user;
        let mut out = self.admin_boot(a)?;
        out["token"] = J::String(token);
        Ok(out)
    }

    // ------------------------------------------------------------ the schema

    fn admin_schema(&mut self, a: &'static AdminDef) -> XR<J> {
        let mut groups = Vec::new();
        for (label, ids) in &a.groups {
            let items: Vec<J> = ids.iter().map(|i| J::String(a.resources[*i].id.clone())).collect();
            groups.push(json!({"label": label, "items": items}));
        }
        let mut resources = JMap::new();
        for r in &a.resources {
            let j = self.resource_schema(a, r)?;
            resources.insert(r.id.clone(), j);
        }
        Ok(json!({"groups": groups, "resources": resources}))
    }

    fn title_field(&self, m: usize) -> Option<String> {
        for a in &self.prog.admin_defs {
            if let Some(r) = a.resources.iter().find(|r| r.model == m && r.title.is_some()) {
                return r.title.clone();
            }
        }
        let md = &self.prog.models[m];
        for n in ["name", "title", "label", "email", "phone", "number", "code"] {
            if md.field(n).map_or(false, |f| f.is_column() && !matches!(f.kind, Kind::Scalar(Sc::Password))) {
                return Some(n.to_string());
            }
        }
        None
    }

    /// The text that names a row: its title field, else `#id`.
    pub fn row_title(&mut self, row: &Value) -> String {
        let m = match row {
            Value::Row(r) => r.borrow().model as usize,
            _ => return self.show(row),
        };
        if let Some(f) = self.title_field(m) {
            if let Ok(v) = self.member(row.clone(), &f, None, &new_env(None, None, true)) {
                let t = self.cell_text(&v);
                if !t.is_empty() {
                    return t;
                }
            }
        }
        format!("#{}", row.row_id().map(|x| self.show(&crate::db::sqlval_to_value(&x))).unwrap_or_default())
    }

    fn cell_text(&mut self, v: &Value) -> String {
        match v {
            Value::Enum(e, i) => {
                let ev = &self.prog.enums[*e as usize].values[*i as usize];
                ev.label.clone().unwrap_or_else(|| humanize(&ev.name))
            }
            Value::Phone(p) => crate::phone::local(p, &self.prog.app.region),
            Value::Row(_) => self.row_title(v),
            Value::Bool(b) => {
                if self.ar() {
                    (if *b { "نعم" } else { "لا" }).into()
                } else {
                    (if *b { "Yes" } else { "No" }).into()
                }
            }
            Value::File(f) => f.name.clone(),
            Value::Password(_) => String::new(),
            Value::List(l) => {
                let items = l.borrow().clone();
                items.iter().map(|x| self.cell_text(x)).collect::<Vec<_>>().join(", ")
            }
            _ => self.show(v),
        }
    }

    fn enum_color(&self, v: &Value) -> Option<String> {
        if let Value::Enum(e, i) = v {
            let ed = &self.prog.enums[*e as usize];
            let pos = ed.cols.iter().position(|c| c.0 == "color")?;
            return ed.values[*i as usize].cols.get(pos).map(|c| c.0.clone());
        }
        None
    }

    fn field_label(&self, md: &Model, name: &str, given: &Option<String>) -> String {
        if let Some(l) = given {
            return l.clone();
        }
        match md.field(name) {
            Some(f) => f.label.clone().unwrap_or_else(|| humanize(name)),
            None => humanize(name),
        }
    }

    fn const_num(&mut self, e: &'static Option<Expr>) -> Option<f64> {
        let e = e.as_ref()?;
        let env = new_env(None, None, true);
        self.eval(e, &env).ok().and_then(|v| v.as_f64())
    }

    fn rows_options(&mut self, rows: Vec<Value>) -> Vec<J> {
        rows.iter().map(|r| json!({"v": self.plain_json(r), "l": self.row_title(r)})).collect()
    }

    fn model_options(&mut self, m: usize) -> XR<Vec<J>> {
        let mut q = Query::all(m as u32);
        if let Some(f) = self.title_field(m) {
            if let Some(Some(o)) = self.prog.models[m].field(&f).map(|x| if x.is_column() { Some(x.column()) } else { None }) {
                q.order.push(Sql::new(format!("t0.\"{}\"", o), vec![]));
            }
        }
        q.limit = Some(OPTIONS_MAX);
        let rows = self.query_rows(&q)?;
        Ok(self.rows_options(rows))
    }

    fn enum_options(&self, name: &str) -> Vec<J> {
        match self.enum_idx(name) {
            Some(e) => {
                let ed = &self.prog.enums[e as usize];
                let pos = ed.cols.iter().position(|c| c.0 == "color");
                ed.values
                    .iter()
                    .map(|v| json!({"v": v.name, "l": v.label.clone().unwrap_or_else(|| humanize(&v.name)), "c": pos.and_then(|p| v.cols.get(p).map(|c| c.0.clone()))}))
                    .collect()
            }
            None => vec![],
        }
    }

    /// The choices of each filter, read when a list opens.
    /// What a filter compares: a field's kind, or for a computed field like `doctor = slot.doctor`
    /// the kind at the end of its path.
    fn filter_kind(&self, md: &'static Model, name: &str) -> Option<&'static Kind> {
        if let Some(f) = md.field(name) {
            return Some(&f.kind);
        }
        let e = md.computed(name)?;
        self.path_kind(md, e, 0)
    }

    fn path_kind(&self, md: &'static Model, e: &'static Expr, depth: usize) -> Option<&'static Kind> {
        if depth > 8 {
            return None;
        }
        match e {
            Expr::Name(n, _) => match md.field(n) {
                Some(f) => Some(&f.kind),
                None => md.computed(n).and_then(|c| self.path_kind(md, c, depth + 1)),
            },
            Expr::Member(obj, n, _, _) => match self.path_kind(md, obj, depth + 1)? {
                Kind::BelongsTo(t) => {
                    let tm = self.model(self.model_idx(t)? as u32);
                    match tm.field(n) {
                        Some(f) => Some(&f.kind),
                        None => tm.computed(n).and_then(|c| self.path_kind(tm, c, depth + 1)),
                    }
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn filter_options(&mut self, r: &'static Resource) -> XR<J> {
        let md = self.model(r.model as u32);
        let mut out = JMap::new();
        for f in &r.filters {
            let kind = match self.filter_kind(md, f) {
                Some(k) => k,
                None => continue,
            };
            let options = match kind {
                Kind::BelongsTo(t) | Kind::Link(t, _) => match self.model_idx(t) {
                    Some(m) => self.model_options(m as usize)?,
                    None => continue,
                },
                Kind::Enum(e) => self.enum_options(e),
                Kind::Scalar(Sc::Bool) => vec![json!({"v": "1", "l": if self.ar() { "نعم" } else { "Yes" }}), json!({"v": "0", "l": if self.ar() { "لا" } else { "No" }})],
                _ => continue,
            };
            out.insert(f.clone(), J::Array(options));
        }
        Ok(J::Object(out))
    }

    fn resource_schema(&mut self, a: &'static AdminDef, r: &'static Resource) -> XR<J> {
        let md = self.model(r.model as u32);
        let columns: Vec<J> = r
            .columns
            .iter()
            .map(|c| {
                let label = match &c.label {
                    Some(l) => l.clone(),
                    None => match &c.field {
                        Some(f) => self.field_label(md, f, &None),
                        None => {
                            let base = c.text.split(['.', '(']).next().unwrap_or(&c.text);
                            let simple = base.chars().all(|ch| ch.is_alphanumeric() || ch == '_');
                            if simple && base != c.text && md.field(base).is_some() {
                                // `stage.name`, `books.count`: the field's own label
                                self.field_label(md, base, &None)
                            } else if c.text.contains('(') || c.text.ends_with(".count") || c.text.contains(' ') {
                                humanize(base)
                            } else {
                                let last = c.text.rsplit('.').next().unwrap_or(&c.text);
                                if c.text.contains('.') {
                                    humanize(base)
                                } else {
                                    humanize(last)
                                }
                            }
                        }
                    },
                };
                let mut o = json!({"key": c.key, "label": label, "sortable": c.sort_args.is_some(), "field": c.field});
                for f in &c.flags {
                    o[f.as_str()] = J::Bool(true);
                }
                if let Some(n) = c.limit {
                    o["limit"] = json!(n);
                }
                o
            })
            .collect();
        let mut filters = Vec::new();
        for f in &r.filters {
            let fk = match self.filter_kind(md, f) {
                Some(k) => k,
                None => continue,
            };
            let label = self.field_label(md, f, &None);
            let kind = match fk {
                Kind::BelongsTo(_) | Kind::Link(..) | Kind::Enum(_) => "select",
                Kind::Scalar(Sc::Bool) => "bool",
                _ => continue,
            };
            filters.push(json!({"name": f, "label": label, "type": kind}));
        }
        let form = match &r.form {
            Some(f) => {
                let live = live_fields(f);
                let mut sections = Vec::new();
                for s in &f.sections {
                    let mut fields = Vec::new();
                    for x in &s.fields {
                        fields.push(self.field_schema(md, r, x)?);
                    }
                    sections.push(json!({"title": s.title, "cols": s.cols.max(1), "cond": s.cond.is_some(), "fields": fields}));
                }
                json!({"sections": sections, "live": live})
            }
            None => J::Null,
        };
        let bulks: Vec<J> = r.bulks.iter().map(|b| json!({"name": b.name, "label": b.label, "icon": b.icon, "color": b.color, "confirm": b.confirm})).collect();
        let relations: Vec<J> = r.relations.iter().map(|i| J::String(a.resources[*i].id.clone())).collect();
        Ok(json!({
            "id": r.id,
            "singular": r.singular,
            "plural": r.plural,
            "icon": r.icon,
            "reorder": r.reorder,
            "columns": columns,
            "search": r.columns.iter().any(|c| c.has("search")),
            "filters": filters,
            "form": form,
            "delete": r.delete.as_ref().map(|d| json!({"warn": d.warn, "bulk": d.bulk})),
            "bulks": bulks,
            "relations": relations,
            "parent": r.parent.as_ref().map(|p| a.resources[p.0].id.clone()),
        }))
    }

    fn field_schema(&mut self, md: &'static Model, r: &'static Resource, x: &'static FormField) -> XR<J> {
        let f = md.field(&x.name);
        let label = self.field_label(md, &x.name, &x.label);
        let mut o = json!({
            "name": x.name,
            "label": label,
            "placeholder": x.placeholder,
            "rows": x.rows,
            "full": x.full,
            "reveal": x.reveal,
            "reset": x.reset,
            "dynamic": x.options.is_some() || matches!(x.help, Some(ref h) if !matches!(h, Expr::Str(..) | Expr::Lit(..))),
        });
        let f = match f {
            Some(f) => f,
            None => {
                o["type"] = J::String("text".into());
                return Ok(o);
            }
        };
        if let Some(Expr::Str(segs, _)) = &x.help {
            if segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
                o["help"] = J::String(segs.iter().map(|s| if let StrSeg::Lit(t) = s { t.clone() } else { String::new() }).collect());
            }
        }
        let required = matches!(x.required, Some(Cond::Always))
            || (f.is_column() && !f.nullable && f.default.is_none() && !matches!(f.kind, Kind::Scalar(Sc::Bool)) && x.required.is_none());
        o["required"] = J::Bool(required);
        let ty = match &f.kind {
            Kind::Scalar(sc) => match sc {
                Sc::Int => "int",
                Sc::Num => "num",
                Sc::Bool => "bool",
                Sc::Text => {
                    if x.rows.is_some() {
                        "textarea"
                    } else {
                        "text"
                    }
                }
                Sc::Date => "date",
                Sc::Time => "datetime",
                Sc::Json => "json",
                Sc::Email => "email",
                Sc::Phone => "phone",
                Sc::Url => "url",
                Sc::Color => "color",
                Sc::Password => "password",
                Sc::Image => "image",
                Sc::File => "file",
                Sc::Dur => "text",
            },
            Kind::Enum(e) => {
                o["options"] = J::Array(self.enum_options(e));
                "select"
            }
            Kind::BelongsTo(_) => {
                if r.parent.as_ref().map_or(false, |p| p.2 == x.name) {
                    "parent"
                } else {
                    "belongs"
                }
            }
            Kind::Link(..) => "links",
            Kind::List(_) | Kind::Record(_) | Kind::Map => "json",
            _ => "text",
        };
        o["type"] = J::String(ty.into());
        o["preload"] = J::Bool(x.preload || x.options.is_some());
        if let Some(lo) = self.const_num(&f.lo) {
            o["min"] = json!(lo);
        }
        if let Some(hi) = self.const_num(&f.hi) {
            o["max"] = json!(hi);
        }
        if matches!(f.kind, Kind::Scalar(Sc::Image | Sc::File)) {
            let image = matches!(f.kind, Kind::Scalar(Sc::Image));
            let size = match x.max {
                Some(n) => n,
                None => match &f.max_size {
                    Some(e) => {
                        let env = new_env(None, None, true);
                        self.eval(e, &env).ok().and_then(|v| v.as_f64()).map(|n| n as i64).unwrap_or(crate::files::DEFAULT_MAX)
                    }
                    None => crate::files::DEFAULT_MAX,
                },
            };
            o["max_size"] = json!(size);
            o["max_text"] = J::String(crate::files::show_size(size));
            let exts: Vec<String> = if f.exts.is_empty() {
                if image {
                    ["jpg", "png", "webp", "gif", "heic"].iter().map(|s| s.to_string()).collect()
                } else {
                    vec![]
                }
            } else {
                f.exts.clone()
            };
            o["accept"] = J::String(exts.iter().map(|e| format!(".{}", e)).collect::<Vec<_>>().join(","));
        }
        Ok(o)
    }

    // ------------------------------------------------------------ rows

    /// For a relation: the parent row (from `?parent=id`) and the child's field that points to it.
    fn admin_parent(&mut self, a: &'static AdminDef, r: &'static Resource) -> XR<Option<(Value, String)>> {
        let (pi, _, back) = match &r.parent {
            Some(p) => p,
            None => return Ok(None),
        };
        let pid = self.req.as_ref().and_then(|q| q.input.get("_parent").cloned()).unwrap_or(J::Null);
        let row = self.admin_find(&a.resources[*pi], &pid)?;
        if row.is_null() {
            return Err(fail("not_found", 404, "Not found."));
        }
        Ok(Some((row, back.clone())))
    }

    fn admin_find(&mut self, r: &'static Resource, id: &J) -> XR<Value> {
        let md = self.model(r.model as u32);
        let id = match id {
            J::Number(n) => n.as_i64().map(Value::Int).unwrap_or(Value::Null),
            J::String(s) if md.ulid => text(s.trim()),
            J::String(s) => s.trim().parse().map(Value::Int).unwrap_or(Value::Null),
            _ => Value::Null,
        };
        if id.is_null() {
            return Ok(Value::Null);
        }
        self.find_by_id(r.model as u32, &id, false)
    }

    fn parent_cond(&mut self, r: &'static Resource, parent: &Option<(Value, String)>) -> Option<Sql> {
        let (row, back) = parent.as_ref()?;
        let md = self.model(r.model as u32);
        let col = md.field(back).map(|f| f.column()).unwrap_or(format!("{}_id", back));
        Some(Sql::new(format!("t0.\"{}\" = ?", col), vec![row.row_id().unwrap_or(rusqlite::types::Value::Null)]))
    }

    fn admin_list(&mut self, _a: &'static AdminDef, r: &'static Resource, parent: &Option<(Value, String)>) -> XR<J> {
        let input = self.req.as_ref().map(|q| q.input.clone()).unwrap_or_default();
        let md = self.model(r.model as u32);
        let mut q = Query::all(r.model as u32);
        if let Some(c) = self.parent_cond(r, parent) {
            q.conds.push(c);
        }
        let env = new_env(None, None, true);
        // search
        let term = input.get("q").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !term.is_empty() {
            set_var(&env, "__q", text(&term));
            let mut parts: Vec<Sql> = Vec::new();
            for c in r.columns.iter().filter(|c| c.has("search")) {
                let phone = c.field.as_ref().and_then(|f| md.field(f)).map_or(false, |f| matches!(f.kind, Kind::Scalar(Sc::Phone)));
                if phone {
                    let digits: String = term.chars().filter(|ch| ch.is_ascii_digit()).collect();
                    let digits = digits.trim_start_matches('0').to_string();
                    if !digits.is_empty() {
                        parts.push(Sql::new(self.like_sql(&format!("t0.\"{}\"", c.field.as_ref().unwrap())), vec![rusqlite::types::Value::Text(format!("%{}%", digits))]));
                    }
                    continue;
                }
                if let Some(e) = &c.search {
                    if let Ok(Some(s)) = self.where_sql(&q, e, &env) {
                        parts.push(s);
                    }
                }
            }
            if parts.is_empty() {
                q.conds.push(Sql::new("(1=0)", vec![]));
            } else {
                let sql = parts.iter().map(|p| format!("({})", p.sql)).collect::<Vec<_>>().join(" OR ");
                let params = parts.into_iter().flat_map(|p| p.params).collect();
                q.conds.push(Sql::new(format!("({})", sql), params));
            }
        }
        // filters
        for (fi, f) in r.filters.iter().enumerate() {
            let raw = match input.get(&format!("f.{}", f)) {
                Some(J::String(s)) if !s.is_empty() => s.clone(),
                Some(J::Number(n)) => n.to_string(),
                _ => continue,
            };
            if md.field(f).is_none() {
                // a computed field: compare through the query compiler, `name == __f`
                let v = match self.filter_kind(md, f) {
                    Some(Kind::BelongsTo(t)) => {
                        let tm = self.model_idx(t).unwrap_or(0);
                        let id = if self.model(tm).ulid { text(&raw) } else { raw.parse().map(Value::Int).unwrap_or(Value::Int(-1)) };
                        self.find_by_id(tm, &id, false)?
                    }
                    Some(Kind::Enum(e)) => self.enum_idx(e).and_then(|ei| self.enum_value(ei, &raw)).unwrap_or(Value::Null),
                    Some(Kind::Scalar(Sc::Bool)) => Value::Bool(raw == "1" || raw == "true"),
                    _ => continue,
                };
                if v.is_null() {
                    // no such choice: nothing matches
                    q.conds.push(Sql::new("(1=0)", vec![]));
                    continue;
                }
                let fenv = new_env(None, None, true);
                set_var(&fenv, "__f", v);
                match self.where_sql(&q, &r.filter_conds[fi], &fenv) {
                    Ok(Some(c)) => q.conds.push(c),
                    Ok(None) => eprintln!("admin: filter '{}' of {} can't be turned into SQL", f, r.id),
                    Err(Flow::Err(e)) => eprintln!("admin: filter '{}' of {}: {} {}", f, r.id, e.code, e.detail),
                    Err(fl) => return Err(fl),
                }
                continue;
            }
            let fd = md.field(f).unwrap();
            match &fd.kind {
                Kind::Link(t, li) => {
                    let tm = self.model_idx(t).unwrap_or(0);
                    let id = if self.model(tm).ulid { rusqlite::types::Value::Text(raw.clone()) } else { rusqlite::types::Value::Integer(raw.parse().unwrap_or(-1)) };
                    q.conds.push(Sql::new(format!("EXISTS (SELECT 1 FROM \"{}\" l WHERE l.\"{}\" = t0.id AND l.\"{}\" = ?)", li.table, li.my_col, li.other_col), vec![id]));
                }
                Kind::BelongsTo(t) => {
                    let tm = self.model_idx(t).unwrap_or(0);
                    let id = if self.model(tm).ulid { text(&raw) } else { raw.parse().map(Value::Int).unwrap_or(Value::Int(-1)) };
                    let row = self.find_by_id(tm, &id, false)?;
                    let c = self.field_eq(&q, f, &row)?;
                    q.conds.push(c);
                }
                Kind::Enum(e) => {
                    let v = self.enum_idx(e).and_then(|ei| self.enum_value(ei, &raw)).unwrap_or(Value::Null);
                    let c = self.field_eq(&q, f, &v)?;
                    q.conds.push(c);
                }
                Kind::Scalar(Sc::Bool) => {
                    let c = self.field_eq(&q, f, &Value::Bool(raw == "1" || raw == "true"))?;
                    q.conds.push(c);
                }
                _ => {}
            }
        }
        let total = self.query_count(&q)?;
        // order
        let sort = input.get("sort").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let desc = input.get("dir").and_then(|v| v.as_str()) == Some("desc");
        let mut sorted = false;
        if let Some(c) = r.columns.iter().find(|c| c.key == sort) {
            if let Some((up, down)) = &c.sort_args {
                if let Ok(Some(s)) = self.order_sql(&q, if desc { down } else { up }, &env) {
                    q.order.push(s);
                    sorted = true;
                }
            }
        }
        if !sorted {
            if let Some(f) = &r.reorder {
                q.order.push(Sql::new(format!("t0.\"{}\"", f), vec![]));
            }
            for o in &r.order {
                if let Ok(Some(s)) = self.order_sql(&q, o, &env) {
                    q.order.push(s);
                }
            }
        }
        q.order.push(Sql::new(if r.reorder.is_some() && !sorted { "t0.id" } else { "t0.id DESC" }, vec![]));
        let per = input.get("per").and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or(v.as_i64())).unwrap_or(25i64).clamp(1, PAGE_MAX);
        let page = input.get("page").and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or(v.as_i64())).unwrap_or(1i64).max(1);
        if r.reorder.is_none() || sorted || !term.is_empty() {
            q.limit = Some(per);
            q.offset = Some((page - 1) * per);
        } else {
            q.limit = Some(500);
        }
        let rows = self.query_rows(&q)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(self.row_json(r, &row)?);
        }
        let mut j = json!({"rows": out, "total": total, "page": page, "per": per});
        if input.contains_key("meta") {
            j["filters"] = self.filter_options(r)?;
        }
        Ok(j)
    }

    fn row_json(&mut self, r: &'static Resource, row: &Value) -> XR<J> {
        let env = new_env(None, Some(row.clone()), true);
        set_var(&env, "record", row.clone());
        let mut cells = JMap::new();
        for c in &r.columns {
            let cell = match self.cell(c, row, &env) {
                Ok(x) => x,
                Err(Flow::Err(e)) => {
                    eprintln!("admin: column '{}' of {}: {} {}", c.text, r.id, e.code, e.detail);
                    json!({"text": "!"})
                }
                Err(e) => return Err(e),
            };
            cells.insert(c.key.clone(), cell);
        }
        let can_delete = match &r.delete {
            Some(d) => match &d.hidden {
                Some(e) => !self.soft_eval("delete hidden if", e, &env, Value::Bool(true))?.truthy(),
                None => true,
            },
            None => false,
        };
        Ok(json!({"id": self.plain_json(&row.row_id().map(|x| crate::db::sqlval_to_value(&x)).unwrap_or(Value::Null)), "title": self.row_title(row), "cells": cells, "delete": can_delete}))
    }

    /// The value a column shows. A path through a list of rows lists the values.
    fn column_value(&mut self, c: &'static Column, row: &Value, env: &Env) -> XR<Value> {
        let e = match &c.expr {
            Some(e) => e,
            None => return Ok(Value::Null),
        };
        let mut path = Vec::new();
        let mut cur = e;
        loop {
            match cur {
                Expr::Member(o, n, _, _) => {
                    path.push(n.as_str());
                    cur = o;
                }
                Expr::Name(n, _) => {
                    path.push(n.as_str());
                    break;
                }
                _ => return self.eval(e, env),
            }
        }
        path.reverse();
        let mut vals = vec![row.clone()];
        let mut many = false;
        for (i, name) in path.iter().enumerate() {
            let mut next = Vec::new();
            for v in vals {
                if v.is_null() {
                    continue;
                }
                let x = if i == 0 { self.lookup(env, name)? } else { self.member(v, name, None, env)? };
                match &x {
                    Value::Query(_) if i + 1 < path.len() && !matches!(path[i + 1], "count" | "first" | "last" | "exists" | "sum" | "avg" | "min" | "max") => {
                        many = true;
                        let mut q = match &x {
                            Value::Query(q) => (**q).clone(),
                            _ => unreachable!(),
                        };
                        if q.limit.is_none() {
                            q.limit = Some(c.limit.unwrap_or(20) as i64);
                        }
                        next.extend(self.query_rows(&q)?);
                    }
                    Value::List(l) if i + 1 < path.len() => {
                        many = true;
                        next.extend(l.borrow().iter().cloned());
                    }
                    _ => next.push(x),
                }
            }
            vals = next;
        }
        if many {
            return Ok(list(vals));
        }
        Ok(vals.into_iter().next().unwrap_or(Value::Null))
    }

    fn cell(&mut self, c: &'static Column, row: &Value, env: &Env) -> XR<J> {
        let v = self.column_value(c, row, env)?;
        let mut o = JMap::new();
        if let Some(ce) = &c.color {
            let cenv = new_env(Some(env), None, false);
            for w in COLOR_WORDS.iter().map(|s| s.to_string()).chain(self.prog.colors.iter().cloned()) {
                set_var(&cenv, &w, text(&w));
            }
            let cv = self.eval(ce, &cenv)?;
            let col = self.enum_color(&cv).unwrap_or_else(|| self.show(&cv));
            if !col.is_empty() {
                o.insert("color".into(), J::String(col));
            }
        } else if let Some(col) = self.enum_color(&v) {
            o.insert("color".into(), J::String(col));
        }
        match &v {
            Value::Null => {}
            Value::Bool(b) => {
                o.insert("bool".into(), J::Bool(*b));
                if c.has("toggle") {
                    if let Some(d) = &c.disabled {
                        let off = self.soft_eval("disabled if", d, env, Value::Bool(true))?.truthy();
                        if off {
                            o.insert("disabled".into(), J::Bool(true));
                        }
                    }
                }
            }
            Value::File(f) => {
                let url = self.file_url(f);
                if crate::files::is_image_ext(&crate::files::ext_of(&f.path)) {
                    o.insert("img".into(), J::String(url));
                } else {
                    o.insert("file".into(), J::String(url));
                    o.insert("text".into(), J::String(f.name.clone()));
                }
            }
            Value::List(l) => {
                let items = l.borrow().clone();
                let mut texts = Vec::new();
                let mut colors = Vec::new();
                for x in &items {
                    texts.push(J::String(self.cell_text(x)));
                    colors.push(self.enum_color(x).map(J::String).unwrap_or(J::Null));
                }
                o.insert("list".into(), J::Array(texts));
                if colors.iter().any(|c| !c.is_null()) {
                    o.insert("colors".into(), J::Array(colors));
                }
            }
            Value::Query(q) => {
                let mut q = (**q).clone();
                q.limit = Some(c.limit.unwrap_or(20) as i64);
                let rows = self.query_rows(&q)?;
                let texts: Vec<J> = rows.iter().map(|x| J::String(self.row_title(x))).collect();
                o.insert("list".into(), J::Array(texts));
            }
            Value::Time(t) => {
                let local = self.local(*t);
                let full = tu::format(local, "Y-m-d H:i");
                if c.has("since") {
                    let ago = tu::now_ms() - t;
                    o.insert("text".into(), J::String(self.since_text(ago)));
                    o.insert("title".into(), J::String(full));
                } else {
                    o.insert("text".into(), J::String(tu::format(local, c.date.as_deref().unwrap_or("Y-m-d H:i"))));
                    o.insert("title".into(), J::String(full));
                }
            }
            Value::Date(d) => {
                o.insert("text".into(), J::String(tu::format(*d * 86_400_000, c.date.as_deref().unwrap_or("Y-m-d"))));
            }
            Value::Int(_) | Value::Num(_) if c.has("money") => {
                o.insert("text".into(), J::String(money(v.as_f64().unwrap_or(0.0))));
            }
            _ => {
                let t = self.cell_text(&v);
                o.insert("text".into(), J::String(t));
            }
        }
        if v.is_null() || matches!(&v, Value::Text(t) if t.is_empty()) || matches!(&v, Value::List(l) if l.borrow().is_empty()) {
            if let Some(e) = &c.empty {
                o.insert("empty".into(), J::String(e.clone()));
            }
        }
        Ok(J::Object(o))
    }

    fn since_text(&self, ms: i64) -> String {
        let s = ms / 1000;
        let ar = self.ar();
        let (n, en, arw) = if s < 60 {
            return (if ar { "الآن" } else { "just now" }).into();
        } else if s < 3600 {
            (s / 60, "min", "د")
        } else if s < 86400 {
            (s / 3600, "h", "س")
        } else if s < 86400 * 30 {
            (s / 86400, "d", "ي")
        } else if s < 86400 * 365 {
            (s / (86400 * 30), "mo", "ش")
        } else {
            (s / (86400 * 365), "y", "سنة")
        };
        if ar {
            format!("منذ {} {}", n, arw)
        } else {
            format!("{}{} ago", n, en)
        }
    }

    // ------------------------------------------------------------ forms

    /// A field's value as the form shows it.
    fn form_value(&mut self, f: &Field, row: &Value) -> XR<(J, Option<J>)> {
        if let (Kind::Extern(_), Value::Row(r)) = (&f.kind, row) {
            // a row of an extern model can't be loaded here: its id
            let id = r.borrow().vals.get(&f.column()).cloned().unwrap_or(Value::Null);
            return Ok((self.plain_json(&id), None));
        }
        let env = new_env(None, None, true);
        let v = self.member(row.clone(), &f.name, None, &env)?;
        Ok(match (&f.kind, &v) {
            (_, Value::Null) => (J::Null, None),
            (Kind::Scalar(Sc::Password), _) => (J::String(String::new()), None),
            (Kind::Scalar(Sc::Phone), Value::Phone(p)) => (J::String(crate::phone::local(p, &self.prog.app.region)), None),
            (Kind::Scalar(Sc::Time), Value::Time(t)) => (J::String(tu::format(self.local(*t), "Y-m-d\\TH:i")), None),
            (Kind::Scalar(Sc::Date), Value::Date(d)) => (J::String(tu::date_text(*d)), None),
            (Kind::Scalar(Sc::Json) | Kind::List(_) | Kind::Record(_) | Kind::Map, _) => {
                (J::String(serde_json::to_string_pretty(&self.plain_json(&v)).unwrap_or_default()), None)
            }
            (Kind::Scalar(Sc::Dur), _) => (J::String(self.show(&v)), None),
            (_, Value::File(file)) => {
                let url = self.file_url(file);
                (json!({"url": url, "name": file.name, "size": file.size, "image": crate::files::is_image_ext(&crate::files::ext_of(&file.path))}), None)
            }
            (Kind::BelongsTo(_), Value::Row(_)) => {
                let t = self.row_title(&v);
                (self.plain_json(&v), Some(json!(t)))
            }
            (Kind::Link(..), Value::Query(q)) => {
                let mut q = (**q).clone();
                q.limit = Some(OPTIONS_MAX);
                let rows = self.query_rows(&q)?;
                let ids: Vec<J> = rows.iter().map(|r| self.plain_json(r)).collect();
                let labels: Vec<J> = rows.iter().map(|r| json!(self.row_title(r))).collect();
                (J::Array(ids), Some(J::Array(labels)))
            }
            (Kind::Enum(_), Value::Enum(..)) => (J::String(self.show(&v)), None),
            _ => (self.plain_json(&v), None),
        })
    }

    /// A form's values: the row's (editing), or the defaults (creating).
    fn admin_record(&mut self, a: &'static AdminDef, r: &'static Resource, parent: &Option<(Value, String)>, record: Option<Value>) -> XR<J> {
        let form = match &r.form {
            Some(f) => f,
            None => return Err(fail("route_not_found", 404, "This resource has no form.")),
        };
        let md = self.model(r.model as u32);
        let mut values = JMap::new();
        let mut labels = JMap::new();
        let env = new_env(None, None, true);
        set_var(&env, "creating", Value::Bool(record.is_none()));
        set_var(&env, "editing", Value::Bool(record.is_some()));
        set_var(&env, "record", record.clone().unwrap_or(Value::Null));
        if let Some((p, back)) = parent {
            set_var(&env, back, p.clone());
        }
        for s in &form.sections {
            for x in &s.fields {
                let f = match md.field(&x.name) {
                    Some(f) => f,
                    None => continue,
                };
                match &record {
                    Some(row) => {
                        let (v, l) = self.form_value(f, row)?;
                        values.insert(x.name.clone(), v);
                        if let Some(l) = l {
                            labels.insert(x.name.clone(), l);
                        }
                    }
                    None => {
                        let d = x.default.as_ref().or(f.default.as_ref());
                        let v = match d {
                            Some(e) => {
                                let h = self.kind_hint(&f.kind);
                                self.eval_hint(e, &env, h).unwrap_or(Value::Null)
                            }
                            None => Value::Null,
                        };
                        let j = match (&f.kind, &v) {
                            (_, Value::Null) => {
                                if matches!(f.kind, Kind::Scalar(Sc::Bool)) {
                                    J::Bool(false)
                                } else {
                                    J::Null
                                }
                            }
                            (Kind::Enum(_), _) => J::String(self.show(&v)),
                            (Kind::BelongsTo(_), Value::Row(_)) => {
                                labels.insert(x.name.clone(), json!(self.row_title(&v)));
                                self.plain_json(&v)
                            }
                            (Kind::Scalar(Sc::Time), Value::Time(t)) => J::String(tu::format(self.local(*t), "Y-m-d\\TH:i")),
                            _ => self.plain_json(&v),
                        };
                        values.insert(x.name.clone(), j);
                    }
                }
            }
        }
        if let Some((p, back)) = parent {
            values.insert(back.clone(), self.plain_json(p));
            labels.insert(back.clone(), json!(self.row_title(p)));
        }
        let mut input = values.clone();
        if let Some(row) = &record {
            input.insert("_id".into(), self.plain_json(row));
        }
        let mut st = self.admin_state(a, r, parent, &record.clone().unwrap_or(Value::Null), &input)?;
        for s in &form.sections {
            for x in &s.fields {
                if !x.preload || x.options.is_some() {
                    continue;
                }
                let target = match md.field(&x.name).map(|f| &f.kind) {
                    Some(Kind::BelongsTo(t)) | Some(Kind::Link(t, _)) => self.model_idx(t),
                    _ => None,
                };
                if let Some(m) = target {
                    let opts = self.model_options(m as usize)?;
                    if let Some(J::Object(fo)) = st.json.get_mut("fields").and_then(|f| f.get_mut(&x.name)) {
                        fo.insert("options".into(), J::Array(opts));
                    }
                }
            }
        }
        let title = match &record {
            Some(row) => Some(self.row_title(row)),
            None => None,
        };
        let can_delete = match (&record, &r.delete) {
            (Some(row), Some(d)) => match &d.hidden {
                Some(h) => {
                    let env = new_env(None, Some(row.clone()), true);
                    set_var(&env, "record", row.clone());
                    !self.soft_eval("delete hidden if", h, &env, Value::Bool(true))?.truthy()
                }
                None => true,
            },
            _ => false,
        };
        Ok(json!({"values": values, "labels": labels, "state": st.json, "title": title, "delete": can_delete}))
    }

    /// Form input read loosely, for conditions and options: what can't be read is null.
    fn loose_value(&mut self, f: &Field, raw: Option<&J>) -> XR<Value> {
        let raw = match raw {
            None | Some(J::Null) => return Ok(Value::Null),
            Some(r) => r,
        };
        let s = match raw {
            J::String(s) => s.trim().to_string(),
            J::Number(n) => n.to_string(),
            J::Bool(b) => b.to_string(),
            _ => String::new(),
        };
        Ok(match &f.kind {
            Kind::Scalar(Sc::Bool) => Value::Bool(matches!(raw, J::Bool(true)) || s == "true" || s == "1"),
            Kind::Scalar(Sc::Int) => s.parse().map(Value::Int).unwrap_or(Value::Null),
            Kind::Scalar(Sc::Num) => s.parse().map(Value::Num).unwrap_or(Value::Null),
            Kind::Scalar(Sc::Date) => tu::parse_date(&s).map(Value::Date).unwrap_or(Value::Null),
            Kind::Scalar(Sc::Time) => self.parse_local(&s).map(Value::Time).unwrap_or(Value::Null),
            Kind::Scalar(Sc::Phone) => crate::phone::normalize(&s, &self.prog.app.region, false).map(|p| Value::Phone(Rc::from(p.as_str()))).unwrap_or(Value::Null),
            Kind::Scalar(Sc::Image | Sc::File | Sc::Password) => Value::Null,
            Kind::Scalar(_) => {
                if s.is_empty() {
                    Value::Null
                } else {
                    text(&s)
                }
            }
            Kind::Enum(e) => self.enum_idx(e).and_then(|ei| self.enum_value(ei, &s)).unwrap_or(Value::Null),
            Kind::BelongsTo(t) => match self.model_idx(t) {
                Some(m) => {
                    let id = if self.model(m).ulid { text(&s) } else { s.parse().map(Value::Int).unwrap_or(Value::Null) };
                    if id.is_null() {
                        Value::Null
                    } else {
                        self.find_by_id(m, &id, false)?
                    }
                }
                None => Value::Null,
            },
            Kind::Link(t, _) => {
                let m = self.model_idx(t);
                let mut rows = Vec::new();
                if let (Some(m), J::Array(ids)) = (m, raw) {
                    for id in ids.iter().take(OPTIONS_MAX as usize) {
                        let idv = match id {
                            J::Number(n) => n.as_i64().map(Value::Int).unwrap_or(Value::Null),
                            J::String(s) if self.model(m).ulid => text(s),
                            J::String(s) => s.parse().map(Value::Int).unwrap_or(Value::Null),
                            _ => Value::Null,
                        };
                        if !idv.is_null() {
                            let row = self.find_by_id(m, &idv, false)?;
                            if !row.is_null() {
                                rows.push(row);
                            }
                        }
                    }
                }
                list(rows)
            }
            _ => crate::out::from_json(raw),
        })
    }

    fn form_env(&mut self, r: &'static Resource, parent: &Option<(Value, String)>, record: &Value, input: &JMap<String, J>) -> XR<Env> {
        let md = self.model(r.model as u32);
        let blank = Value::Row(Rc::new(std::cell::RefCell::new(RowData {
            model: r.model as u32,
            vals: indexmap::IndexMap::new(),
            orig: indexmap::IndexMap::new(),
            exists: false,
            rels: std::collections::HashMap::new(),
            changed: vec![],
            created: false,
        })));
        let env = new_env(None, Some(if record.is_null() { blank } else { record.clone() }), true);
        set_var(&env, "record", record.clone());
        set_var(&env, "creating", Value::Bool(record.is_null()));
        set_var(&env, "editing", Value::Bool(!record.is_null()));
        if let Some(form) = &r.form {
            for s in &form.sections {
                for x in &s.fields {
                    if let Some(f) = md.field(&x.name) {
                        let v = if matches!(f.kind, Kind::Scalar(Sc::Image | Sc::File | Sc::Password)) && !record.is_null() {
                            self.member(record.clone(), &x.name, None, &new_env(None, None, true))?
                        } else {
                            self.loose_value(f, input.get(&x.name))?
                        };
                        set_var(&env, &x.name, v);
                    }
                }
            }
        }
        if let Some((p, back)) = parent {
            set_var(&env, back, p.clone());
        }
        Ok(env)
    }

    /// An expression of the admin block that fails is logged and gives `default`, so one bad option or
    /// condition doesn't break the page.
    fn soft_eval(&mut self, what: &str, e: &'static Expr, env: &Env, default: Value) -> XR<Value> {
        match self.eval(e, env) {
            Ok(v) => Ok(v),
            Err(Flow::Err(x)) => {
                eprintln!("admin: {}: {} {}", what, x.code, x.detail);
                Ok(default)
            }
            Err(f) => Err(f),
        }
    }

    fn cond_on(&mut self, what: &str, c: &'static Option<Cond>, env: &Env) -> XR<bool> {
        Ok(match c {
            None => false,
            Some(Cond::Always) => true,
            Some(Cond::If(e)) => self.soft_eval(what, e, env, Value::Bool(false))?.truthy(),
        })
    }

    fn admin_state(&mut self, _a: &'static AdminDef, r: &'static Resource, parent: &Option<(Value, String)>, record: &Value, input: &JMap<String, J>) -> XR<FormState> {
        let form = match &r.form {
            Some(f) => f,
            None => return Ok(FormState { json: json!({}), shown: vec![] }),
        };
        let md = self.model(r.model as u32);
        let env = self.form_env(r, parent, record, input)?;
        let mut fields = JMap::new();
        let mut sections = Vec::new();
        let mut shown = Vec::new();
        for s in &form.sections {
            let visible = match &s.cond {
                Some(e) => self.soft_eval("a section's condition", e, &env, Value::Bool(true))?.truthy(),
                None => true,
            };
            sections.push(J::Bool(visible));
            for x in &s.fields {
                let mut o = JMap::new();
                let what = format!("{}.{}", r.id, x.name);
                let hidden = !visible || self.cond_on(&what, &x.hidden, &env)?;
                let disabled = self.cond_on(&what, &x.disabled, &env)?;
                let f = md.field(&x.name);
                // a password or a file left empty keeps the old one, so it is required only when creating
                let creating = record.is_null();
                let base_required = f.map_or(false, |f| {
                    f.is_column()
                        && !f.nullable
                        && f.default.is_none()
                        && !matches!(f.kind, Kind::Scalar(Sc::Bool))
                        && (creating || !matches!(f.kind, Kind::Scalar(Sc::Password | Sc::Image | Sc::File)))
                });
                let required = match &x.required {
                    Some(_) => self.cond_on(&what, &x.required, &env)?,
                    None => base_required,
                };
                o.insert("hidden".into(), J::Bool(hidden));
                o.insert("disabled".into(), J::Bool(disabled));
                o.insert("required".into(), J::Bool(required));
                if let Some(h) = &x.help {
                    let v = self.soft_eval(&what, h, &env, Value::Null)?;
                    o.insert("help".into(), J::String(self.show(&v)));
                }
                if let Some(oe) = &x.options {
                    let v = self.soft_eval(&what, oe, &env, Value::Null)?;
                    let opts = match self.options_of(&v) {
                        Ok(o) => o,
                        Err(Flow::Err(e)) => {
                            eprintln!("admin: {}: {} {}", what, e.code, e.detail);
                            vec![]
                        }
                        Err(f) => return Err(f),
                    };
                    o.insert("options".into(), J::Array(opts));
                }
                if !hidden && !disabled {
                    shown.push((x.name.clone(), required));
                }
                fields.insert(x.name.clone(), J::Object(o));
            }
        }
        Ok(FormState { json: json!({"fields": fields, "sections": sections}), shown })
    }

    fn options_of(&mut self, v: &Value) -> XR<Vec<J>> {
        Ok(match v {
            Value::Null => vec![],
            Value::Query(q) => {
                let mut q = (**q).clone();
                if q.limit.is_none() {
                    q.limit = Some(OPTIONS_MAX);
                }
                let rows = self.query_rows(&q)?;
                self.rows_options(rows)
            }
            Value::EnumType(e) => {
                let name = self.prog.enums[*e as usize].name.clone();
                self.enum_options(&name)
            }
            other => {
                let items = self.iter_values(other)?;
                let mut out = Vec::new();
                for it in items {
                    out.push(match &it {
                        Value::Row(_) => json!({"v": self.plain_json(&it), "l": self.row_title(&it)}),
                        Value::Enum(..) => json!({"v": self.show(&it), "l": self.cell_text(&it), "c": self.enum_color(&it)}),
                        _ => json!({"v": self.plain_json(&it), "l": self.show(&it)}),
                    });
                }
                out
            }
        })
    }

    // ------------------------------------------------------------ saving

    fn admin_save(&mut self, a: &'static AdminDef, r: &'static Resource, parent: &Option<(Value, String)>, record: Option<Value>, input: &JMap<String, J>) -> XR<J> {
        let form = match &r.form {
            Some(f) => f,
            None => return Err(fail("forbidden", 403, "This resource has no form.")),
        };
        let md = self.model(r.model as u32);
        let rec = record.clone().unwrap_or(Value::Null);
        let st = self.admin_state(a, r, parent, &rec, input)?;
        let env = self.form_env(r, parent, &rec, input)?;
        let mut v = V::new(self.ar());
        let mut vals: Vec<(String, Value)> = Vec::new();
        let mut links: Vec<(&'static LinkInfo, Vec<Value>)> = Vec::new();
        let editing = record.is_some();
        for s in &form.sections {
            for x in &s.fields {
                let (required, f) = match (st.shown.iter().find(|s| s.0 == x.name), md.field(&x.name)) {
                    (Some(s), Some(f)) => (s.1, f),
                    _ => continue,
                };
                if r.parent.as_ref().map_or(false, |p| p.2 == x.name) {
                    continue;
                }
                let lb = x.label.clone().unwrap_or_else(|| label(f));
                let present = input.contains_key(&x.name);
                let raw = input.get(&x.name).cloned();
                match &f.kind {
                    Kind::Scalar(Sc::Image | Sc::File) => {
                        if !present {
                            if !editing && required {
                                v.add(&x.name, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
                            }
                            continue;
                        }
                        if Ctx::is_missing(&raw) {
                            if required {
                                v.add(&x.name, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
                            } else {
                                vals.push((x.name.clone(), Value::Null));
                            }
                            continue;
                        }
                        self.upload_dir = x.dir.clone();
                        let before = v.errors.len();
                        let val = self.convert_param(f, &f.kind, &x.name, raw.as_ref().unwrap(), &env, &mut v);
                        self.upload_dir = None;
                        let val = val?;
                        if v.errors.len() > before {
                            continue;
                        }
                        if let (Some(max), Value::File(file)) = (x.max, &val) {
                            if file.size > max {
                                let sz = crate::files::show_size(max);
                                v.add(&x.name, format!("The {} must not be larger than {}.", lb, sz), format!("يجب ألا يزيد حجم {} عن {}.", lb, sz));
                                continue;
                            }
                        }
                        vals.push((x.name.clone(), val));
                    }
                    Kind::Scalar(Sc::Password) if Ctx::is_missing(&raw) => {
                        if !editing && required {
                            v.add(&x.name, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
                        }
                    }
                    Kind::Link(t, li) => {
                        let rows = match self.loose_value(f, raw.as_ref())? {
                            Value::List(l) => l.borrow().clone(),
                            _ => vec![],
                        };
                        let wanted = match &raw {
                            Some(J::Array(a)) => a.len(),
                            _ => 0,
                        };
                        if rows.len() < wanted {
                            v.add(&x.name, format!("The selected {} is invalid.", lb), format!("قيمة {} المختارة غير صالحة.", lb));
                            continue;
                        }
                        if required && rows.is_empty() {
                            v.add(&x.name, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
                            continue;
                        }
                        let _ = t;
                        links.push((li, rows));
                    }
                    _ => {
                        if Ctx::is_missing(&raw) {
                            if required {
                                v.add(&x.name, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
                            } else if matches!(f.kind, Kind::Scalar(Sc::Bool)) {
                                vals.push((x.name.clone(), Value::Bool(false)));
                            } else {
                                vals.push((x.name.clone(), Value::Null));
                            }
                            continue;
                        }
                        let raw = raw.unwrap();
                        let raw = match (&f.kind, &raw) {
                            (Kind::Scalar(Sc::Json) | Kind::List(_) | Kind::Record(_) | Kind::Map, J::String(s)) => match serde_json::from_str::<J>(s) {
                                Ok(j) => j,
                                Err(_) => {
                                    v.add(&x.name, format!("The {} field must be valid JSON.", lb), format!("يجب أن يكون {} JSON صالحاً.", lb));
                                    continue;
                                }
                            },
                            _ => raw,
                        };
                        let before = v.errors.len();
                        let val = self.convert_param(f, &f.kind, &x.name, &raw, &env, &mut v)?;
                        if v.errors.len() > before {
                            continue;
                        }
                        self.check_limits(f, &x.name, &val, &env, &mut v)?;
                        if f.unique && !val.is_null() {
                            let q = Query::all(r.model as u32);
                            let c = self.field_eq(&q, &f.name, &val)?;
                            let mut q = q;
                            q.conds.push(c);
                            if let Some(id) = rec.row_id() {
                                q.conds.push(Sql::new("t0.id != ?", vec![id]));
                            }
                            if self.query_exists(&q)? {
                                v.add(&x.name, format!("The {} has already been taken.", lb), format!("{} مستخدم من قبل.", lb));
                            }
                        }
                        vals.push((x.name.clone(), val));
                    }
                }
            }
        }
        if !editing {
            // fields the form leaves out keep their defaults; one that has none can't be saved
            for f in md.fields.iter().filter(|f| f.is_column()) {
                let given = vals.iter().any(|v| v.0 == f.name) || parent.as_ref().map_or(false, |p| p.1 == f.name);
                if !given && !f.nullable && f.default.is_none() && !v.errors.iter().any(|e| e.0 == f.name) {
                    let lb = label(f);
                    v.add(&f.name, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
                }
            }
        }
        if !v.errors.is_empty() {
            return Err(invalid(v.errors));
        }
        self.toasts = Some(Vec::new());
        let saved = self.admin_tx(|me| {
            let row = match &record {
                Some(row) => {
                    for (k, val) in vals {
                        me.set_field(row, &k, val)?;
                    }
                    me.save_row(row)?;
                    row.clone()
                }
                None => {
                    let mut vals = vals;
                    if let Some((p, back)) = parent {
                        vals.push((back.clone(), p.clone()));
                    }
                    let row = me.new_row(r.model as u32, vals)?;
                    me.save_row(&row)?;
                    row
                }
            };
            let rid = row.row_id().unwrap_or(rusqlite::types::Value::Null);
            for (li, rows) in &links {
                me.exec_sql(&format!("DELETE FROM \"{}\" WHERE \"{}\" = ?", li.table, li.my_col), &[rid.clone()])?;
                for other in rows {
                    let oid = other.row_id().unwrap_or(rusqlite::types::Value::Null);
                    let sql = me.insert_ignore(&format!("\"{}\" (\"{}\", \"{}\", created_at) VALUES (?, ?, ?)", li.table, li.my_col, li.other_col));
                    me.exec_sql(&sql, &[rid.clone(), oid, rusqlite::types::Value::Text(tu::store_time(tu::now_ms()))])?;
                }
            }
            if !r.on_save.is_empty() {
                let env = new_env(None, Some(row.clone()), true);
                set_var(&env, "record", row.clone());
                match me.exec_block(&r.on_save, &env) {
                    Ok(_) | Err(Flow::Ret(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(row)
        })?;
        let toasts = self.toasts.take().unwrap_or_default();
        let id = self.plain_json(&saved.row_id().map(|x| crate::db::sqlval_to_value(&x)).unwrap_or(Value::Null));
        let title = self.row_title(&saved);
        Ok(json!({"id": id, "title": title, "toasts": toasts}))
    }

    fn admin_tx<T>(&mut self, f: impl FnOnce(&mut Self) -> XR<T>) -> XR<T> {
        self.tx_depth += 1;
        if let Err(e) = self.db.begin() {
            self.tx_depth -= 1;
            return Err(self.bug(format!("database: {}", e)));
        }
        let mut r = f(self);
        let mut failed = r.is_err();
        if let Err(e) = self.db.finish(!failed) {
            if !failed {
                failed = true;
                r = Err(self.dberr(e));
            }
        }
        self.files_tx_end(self.tx_depth, !failed);
        self.tx_depth -= 1;
        if failed {
            self.cache.clear();
        }
        r
    }

    fn rows_of_ids(&mut self, r: &'static Resource, ids: &J) -> XR<Vec<Value>> {
        let mut out = Vec::new();
        if let J::Array(a) = ids {
            for id in a.iter().take(1000) {
                let row = self.admin_find(r, id)?;
                if !row.is_null() {
                    out.push(row);
                }
            }
        }
        Ok(out)
    }

    fn admin_delete_many(&mut self, r: &'static Resource, ids: &J) -> XR<J> {
        let d = match &r.delete {
            Some(d) => d,
            None => return Err(fail("forbidden", 403, "Deleting is not allowed here.")),
        };
        let rows = self.rows_of_ids(r, ids)?;
        if rows.len() > 1 && !d.bulk {
            return Err(fail("forbidden", 403, "Deleting many at once is not allowed here."));
        }
        let mut done = 0;
        let mut skipped = 0;
        self.admin_tx(|me| {
            for row in &rows {
                if let Some(h) = &d.hidden {
                    let env = new_env(None, Some(row.clone()), true);
                    set_var(&env, "record", row.clone());
                    if me.eval(h, &env)?.truthy() {
                        skipped += 1;
                        continue;
                    }
                }
                me.delete_row(row)?;
                done += 1;
            }
            Ok(())
        })?;
        Ok(json!({"deleted": done, "skipped": skipped}))
    }

    fn admin_bulk(&mut self, r: &'static Resource, name: &str, ids: &J) -> XR<J> {
        let b = match r.bulks.iter().find(|b| b.name == name) {
            Some(b) => b,
            None => return Err(fail("route_not_found", 404, "Not found.")),
        };
        let rows = self.rows_of_ids(r, ids)?;
        let ids: Vec<rusqlite::types::Value> = rows.iter().filter_map(|x| x.row_id()).collect();
        let mut q = Query::all(r.model as u32);
        if ids.is_empty() {
            q.conds.push(Sql::new("(1=0)", vec![]));
        } else {
            let marks = vec!["?"; ids.len()].join(", ");
            q.conds.push(Sql::new(format!("t0.id IN ({})", marks), ids));
        }
        self.toasts = Some(Vec::new());
        self.admin_tx(|me| {
            let env = new_env(None, None, true);
            set_var(&env, "records", Value::Query(Rc::new(q)));
            match me.exec_block(&b.body, &env) {
                Ok(_) | Err(Flow::Ret(_)) => Ok(()),
                Err(e) => Err(e),
            }
        })?;
        let toasts = self.toasts.take().unwrap_or_default();
        Ok(json!({"toasts": toasts}))
    }

    fn admin_toggle(&mut self, _a: &'static AdminDef, r: &'static Resource, row: Value, key: &str, on: bool) -> XR<J> {
        let c = match r.columns.iter().find(|c| c.key == key && c.has("toggle")) {
            Some(c) => c,
            None => return Err(fail("route_not_found", 404, "Not found.")),
        };
        let field = match &c.field {
            Some(f) => f.clone(),
            None => return Err(fail("route_not_found", 404, "Not found.")),
        };
        let env = new_env(None, Some(row.clone()), true);
        set_var(&env, "record", row.clone());
        if let Some(d) = &c.disabled {
            if self.eval(d, &env)?.truthy() {
                return Err(fail("forbidden", 403, if self.ar() { "لا يمكن تغيير هذا." } else { "This can't be changed." }));
            }
        }
        self.toasts = Some(Vec::new());
        self.admin_tx(|me| {
            me.set_field(&row, &field, Value::Bool(on))?;
            me.save_row(&row)?;
            if !c.on_change.is_empty() {
                match me.exec_block(&c.on_change, &env) {
                    Ok(_) | Err(Flow::Ret(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        })?;
        let toasts = self.toasts.take().unwrap_or_default();
        let j = self.row_json(r, &row)?;
        Ok(json!({"row": j, "toasts": toasts}))
    }

    fn admin_reorder(&mut self, r: &'static Resource, ids: &J) -> XR<J> {
        let f = match &r.reorder {
            Some(f) => f.clone(),
            None => return Err(fail("forbidden", 403, "This list can't be reordered.")),
        };
        let rows = self.rows_of_ids(r, ids)?;
        self.admin_tx(|me| {
            for (i, row) in rows.iter().enumerate() {
                me.set_field(row, &f, Value::Int(i as i64 + 1))?;
                me.save_row(row)?;
            }
            Ok(())
        })?;
        Ok(json!({"ok": true}))
    }

    fn admin_options(&mut self, r: &'static Resource, field: &str, term: &str) -> XR<J> {
        let md = self.model(r.model as u32);
        let t = match md.field(field).map(|f| &f.kind) {
            Some(Kind::BelongsTo(t)) | Some(Kind::Link(t, _)) => t.clone(),
            _ => return Err(fail("route_not_found", 404, "Not found.")),
        };
        let m = match self.model_idx(&t) {
            Some(m) => m,
            None => return Err(fail("route_not_found", 404, "Not found.")),
        };
        let mut q = Query::all(m);
        let tf = self.title_field(m as usize);
        if !term.is_empty() {
            match tf.as_ref().and_then(|f| self.model(m).field(f)).filter(|f| f.is_column()) {
                Some(f) => {
                    let col = f.column();
                    let digits: String = term.chars().filter(|c| c.is_ascii_digit()).collect();
                    let mut sql = self.like_sql(&format!("t0.\"{}\"", col));
                    let mut params = vec![rusqlite::types::Value::Text(format!("%{}%", term))];
                    if matches!(f.kind, Kind::Scalar(Sc::Phone)) && !digits.is_empty() {
                        sql = format!("({} OR {})", sql, self.like_sql(&format!("t0.\"{}\"", col)));
                        params.push(rusqlite::types::Value::Text(format!("%{}%", digits.trim_start_matches('0'))));
                    }
                    if let Ok(n) = term.parse::<i64>() {
                        sql = format!("({} OR t0.id = ?)", sql);
                        params.push(rusqlite::types::Value::Integer(n));
                    }
                    q.conds.push(Sql::new(sql, params));
                }
                None => {
                    if let Ok(n) = term.parse::<i64>() {
                        q.conds.push(Sql::new("t0.id = ?", vec![rusqlite::types::Value::Integer(n)]));
                    }
                }
            }
        }
        q.limit = Some(30);
        q.order.push(Sql::new("t0.id DESC", vec![]));
        let rows = self.query_rows(&q)?;
        Ok(json!({"options": self.rows_options(rows)}))
    }
}

pub struct FormState {
    pub json: J,
    /// The fields the user can fill now, and whether each is required.
    pub shown: Vec<(String, bool)>,
}

// ---------------------------------------------------------------- `x admin <login>`

impl<'a> Ctx<'a> {
    /// Sets the fields `cond` needs to hold (`role == admin`, `is_admin`, `a and b`, `role in [a, b]`).
    fn make_true(&mut self, row: &Value, cond: &'static Expr, what: &str) -> Result<(), String> {
        let md = match row {
            Value::Row(r) => self.model(r.borrow().model),
            _ => return Err("not a row".into()),
        };
        let env = new_env(None, None, true);
        let set_to = |me: &mut Self, f: &str, rhs: &'static Expr| -> Result<(), String> {
            let fd = md.field(f).ok_or_else(|| format!("{} has no field '{}'", md.name, f))?;
            let v = match (&fd.kind, rhs) {
                (Kind::Enum(e), Expr::Name(n, _)) => me.enum_idx(e).and_then(|ei| me.enum_value(ei, n)).ok_or_else(|| format!("'{}' is not a value of {}", n, e))?,
                _ => me.eval(rhs, &env).map_err(|_| format!("can't work out the value of '{}' for {}", f, what))?,
            };
            me.set_field(row, f, v).map_err(|_| format!("can't set '{}'", f))
        };
        match cond {
            Expr::Name(f, _) if md.field(f).map_or(false, |x| matches!(x.kind, Kind::Scalar(Sc::Bool))) => self.set_field(row, f, Value::Bool(true)).map_err(|_| format!("can't set '{}'", f)),
            Expr::Bin(BinOp::Eq, a, b, _) => match (&**a, &**b) {
                (Expr::Name(f, _), rhs) if md.field(f).is_some() => set_to(self, f, rhs),
                (lhs, Expr::Name(f, _)) if md.field(f).is_some() => set_to(self, f, lhs),
                _ => Err(format!("can't tell which field makes {}", what)),
            },
            Expr::Bin(BinOp::In, a, b, _) => match (&**a, &**b) {
                (Expr::Name(f, _), Expr::List(items, _)) if !items.is_empty() => set_to(self, f, &items[0]),
                _ => Err(format!("can't tell which field makes {}", what)),
            },
            Expr::Bin(BinOp::And, a, b, _) => {
                self.make_true(row, a, what)?;
                self.make_true(row, b, what)
            }
            Expr::Not(inner, _) => match &**inner {
                Expr::Name(f, _) if md.field(f).map_or(false, |x| matches!(x.kind, Kind::Scalar(Sc::Bool))) => self.set_field(row, f, Value::Bool(false)).map_err(|_| format!("can't set '{}'", f)),
                _ => Err(format!("can't tell which field makes {}", what)),
            },
            _ => Err(format!("can't tell which field makes {}", what)),
        }
    }

    /// Creates an admin who can sign in to the admin panel, or makes an existing user one. Returns what
    /// was done and, when no password was given, the new password.
    pub fn make_admin(&mut self, login: &str, password: Option<&str>, sets: &[(String, String)]) -> Result<(String, Option<String>), String> {
        let auth = self.prog.auth.as_ref().ok_or("the app has no auth block")?;
        let um = self.model_idx(&auth.user).ok_or("the auth user model is missing")?;
        let md = self.model(um);
        let email = login.contains('@');
        // the admin panel signs in with one field: an admin made with another couldn't sign in
        if let Some(a) = self.prog.admin_defs.first() {
            if let Some(l) = self.admin_login_field(a) {
                let kind = md.field(&l.field).map(|f| f.kind.clone());
                let want_email = matches!(kind, Some(Kind::Scalar(Sc::Email)));
                let want_phone = matches!(kind, Some(Kind::Scalar(Sc::Phone)));
                if (want_email && !email) || (want_phone && email) {
                    return Err(format!(
                        "the admin at {} signs in with {} ({}), so give {}",
                        a.base,
                        if want_email { "an email" } else { "a phone number" },
                        l.field,
                        if want_email { "an email: x admin you@example.com" } else { "a phone number: x admin 0770 123 4567" }
                    ));
                }
            }
        }
        let field = auth
            .login
            .iter()
            .chain(md.fields.iter().map(|f| &f.name))
            .find(|n| md.field(n).map_or(false, |f| matches!(f.kind, Kind::Scalar(Sc::Email)) == email && matches!(f.kind, Kind::Scalar(Sc::Email | Sc::Phone))))
            .cloned()
            .ok_or_else(|| format!("{} has no {} field to sign in with", md.name, if email { "email" } else { "phone" }))?;
        let key = if email {
            text(&login.trim().to_lowercase())
        } else {
            match crate::phone::normalize(login, &self.prog.app.region, false) {
                Some(p) => Value::Phone(Rc::from(p.as_str())),
                None => return Err(format!("'{}' is not a phone number (region {})", login, self.prog.app.region)),
            }
        };
        let q = Query::all(um);
        let c = self.field_eq(&q, &field, &key).map_err(|_| "database error".to_string())?;
        let mut q = q;
        q.conds.push(c);
        let found = self.query_rows(&q).map_err(|_| "database error".to_string())?.into_iter().next();
        let created = found.is_none();
        let row = match found {
            Some(r) => r,
            None => Value::Row(Rc::new(std::cell::RefCell::new(RowData {
                model: um,
                vals: indexmap::IndexMap::new(),
                orig: indexmap::IndexMap::new(),
                exists: false,
                rels: std::collections::HashMap::new(),
                changed: vec![],
                created: false,
            }))),
        };
        let err = |e: Flow| match e {
            Flow::Err(x) => {
                if x.errors.is_empty() {
                    format!("{} {}", x.code, x.detail)
                } else {
                    x.errors.iter().map(|(k, m)| format!("{}: {}", k, m)).collect::<Vec<_>>().join("; ")
                }
            }
            _ => "failed".into(),
        };
        if created {
            self.set_field(&row, &field, key.clone()).map_err(err)?;
        }
        for (k, v) in sets {
            let f = md.field(k).ok_or_else(|| format!("{} has no field '{}'", md.name, k))?;
            let val = self.loose_value(f, Some(&J::String(v.clone()))).map_err(err)?;
            if val.is_null() && !v.is_empty() {
                return Err(format!("'{}' is not a valid {}", v, k));
            }
            self.set_field(&row, k, val).map_err(err)?;
        }
        if let Some(a) = &auth.admin {
            self.make_true(&row, a, "an admin")?;
        }
        if let Some(a) = &auth.active {
            let env = new_env(None, Some(row.clone()), true);
            if !self.eval(a, &env).map(|v| v.truthy()).unwrap_or(false) {
                self.make_true(&row, a, "an active account")?;
            }
        }
        let pw_field = md.fields.iter().find(|f| matches!(f.kind, Kind::Scalar(Sc::Password))).map(|f| f.name.clone());
        let mut new_pw = None;
        if let Some(pf) = &pw_field {
            let pw = match password {
                Some(p) => p.to_string(),
                None if created => {
                    let p = crate::files::random_name(14);
                    new_pw = Some(p.clone());
                    p
                }
                None => String::new(),
            };
            if !pw.is_empty() {
                if pw.chars().count() < 8 {
                    return Err("the password needs at least 8 characters".into());
                }
                self.set_field(&row, pf, text(&pw)).map_err(err)?;
            }
        }
        if created {
            // other fields the user must have: a name-like text gets the login's first part, the rest must be given
            let mut missing = Vec::new();
            for f in md.fields.iter().filter(|f| f.is_column()) {
                let has = match &row {
                    Value::Row(r) => r.borrow().vals.get(&f.column()).map_or(false, |v| !v.is_null()),
                    _ => false,
                };
                if has || f.nullable || f.default.is_some() {
                    continue;
                }
                if matches!(f.kind, Kind::Scalar(Sc::Text)) && matches!(f.name.as_str(), "name" | "full_name" | "display_name" | "username" | "first_name") {
                    let base = login.split('@').next().unwrap_or("Admin");
                    let base = if base.is_empty() || !email { "Admin".to_string() } else { humanize(base) };
                    self.set_field(&row, &f.name, text(&base)).map_err(err)?;
                } else {
                    missing.push(f.name.clone());
                }
            }
            if !missing.is_empty() {
                return Err(format!("{} also needs {}: add --set {}=...", md.name, missing.join(", "), missing[0]));
            }
            let env = new_env(None, Some(row.clone()), true);
            for f in md.fields.iter().filter(|f| f.is_column()) {
                let has = match &row {
                    Value::Row(r) => r.borrow().vals.contains_key(&f.column()),
                    _ => true,
                };
                if has {
                    continue;
                }
                let v = match &f.default {
                    Some(d) => {
                        let hint = self.kind_hint(&f.kind);
                        self.eval_hint(d, &env, hint).map_err(err)?
                    }
                    None => Value::Null,
                };
                self.set_field(&row, &f.name, v).map_err(err)?;
            }
        }
        self.save_row(&row).map_err(err)?;
        let who = self.show(&key);
        Ok((if created { format!("Created the admin {}.", who) } else { format!("{} can now use the admin.", who) }, new_pw))
    }
}
