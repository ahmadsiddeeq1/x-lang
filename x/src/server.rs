// Requests: routing, auth, rate limits, params, the endpoint body and the JSON envelope.

use crate::ast::*;
use crate::interp::{builtin_status, Ctx, Flow, ReqInfo, Shared, XR};
use crate::timeutil as tu;
use crate::value::*;
use crate::sqldb::SqlVal;
use serde_json::{json, Map as JMap, Value as J};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::rc::Rc;

pub struct Response {
    pub status: u16,
    pub body: J,
}

pub struct Request<'r> {
    pub method: &'r str,
    pub path: &'r str,
    pub query: &'r str,
    pub body: &'r [u8],
    pub auth: Option<String>,
    pub ip: String,
    pub content_type: Option<String>,
    /// `http://host` as the client called the API (from Host and X-Forwarded-Proto); empty in tests.
    pub base: String,
}

pub(crate) fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_query(q: &str, into: &mut JMap<String, J>) {
    for part in q.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = match part.find('=') {
            Some(i) => (&part[..i], &part[i + 1..]),
            None => (part, ""),
        };
        let k = url_decode(k);
        let v = J::String(url_decode(v));
        if let Some(base) = k.strip_suffix("[]") {
            let e = into.entry(base.to_string()).or_insert_with(|| J::Array(vec![]));
            if let J::Array(a) = e {
                a.push(v);
            }
        } else {
            into.insert(k, v);
        }
    }
}

fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

fn random_token(n: usize) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut buf = vec![0u8; n];
    getrandom::getrandom(&mut buf).ok();
    buf.iter().map(|b| A[(*b as usize) % A.len()] as char).collect()
}

pub(crate) struct V<'b> {
    pub(crate) errors: Vec<(String, String)>,
    ar: bool,
    _p: std::marker::PhantomData<&'b ()>,
}

impl<'b> V<'b> {
    pub(crate) fn new(ar: bool) -> V<'b> {
        V { errors: vec![], ar, _p: std::marker::PhantomData }
    }
    pub(crate) fn add(&mut self, key: &str, en: String, ar: String) {
        if self.errors.iter().any(|e| e.0 == key) {
            return;
        }
        self.errors.push((key.to_string(), if self.ar { ar } else { en }));
    }
}

pub(crate) fn label(f: &Field) -> String {
    f.label.clone().unwrap_or_else(|| f.name.replace('_', " "))
}

impl<'a> Ctx<'a> {
    // ------------------------------------------------------------ auth

    pub fn login(&mut self, user: Value, device: Option<String>) -> XR<Value> {
        let uid = match &user {
            Value::Row(r) => r.borrow().vals.get("id").cloned().unwrap_or(Value::Null),
            _ => return Err(self.bug("login takes a user row")),
        };
        let secret = random_token(40);
        let now = tu::now_ms();
        let ttl = match self.prog.auth.as_ref().and_then(|a| a.token.as_ref()) {
            Some(e) => match self.eval(e, &new_env(None, None, true))? {
                Value::Dur(d) => Some(d),
                Value::Int(n) => Some(n * 86_400_000),
                _ => None,
            },
            None => None,
        };
        let expires = ttl.map(|d| now + d);
        let uidv = self.sqlv(&uid);
        let id = self.insert_sql(
            "INSERT INTO x_tokens (user_id, name, hash, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
            &[
                uidv,
                SqlVal::Text(device.unwrap_or_else(|| "api".into())),
                SqlVal::Text(sha256_hex(&secret)),
                expires.map(|e| SqlVal::Text(tu::store_time(e))).unwrap_or(SqlVal::Null),
                SqlVal::Text(tu::store_time(now)),
            ],
        )?;
        Ok(map_of(vec![
            ("token", text(&format!("{}|{}", id, secret))),
            ("token_type", text("Bearer")),
            ("expires_at", expires.map(Value::Time).unwrap_or(Value::Null)),
            ("user", user),
        ]))
    }

    pub fn logout(&mut self) -> XR<Value> {
        if let Some(t) = self.token_id {
            self.exec_sql("DELETE FROM x_tokens WHERE id = ?", &[SqlVal::Integer(t)])?;
        }
        Ok(Value::Null)
    }

    pub fn logout_others(&mut self) -> XR<Value> {
        let uid = self.me.row_id().unwrap_or(SqlVal::Null);
        let tid = self.token_id.unwrap_or(-1);
        self.exec_sql("DELETE FROM x_tokens WHERE user_id = ? AND id != ?", &[uid, SqlVal::Integer(tid)])?;
        Ok(Value::Null)
    }

    pub fn revoke_tokens(&mut self, users: Value) -> XR<Value> {
        let items = match &users {
            Value::Row(_) => vec![users.clone()],
            other => self.iter_values(other)?,
        };
        for u in items {
            if let Some(id) = u.row_id() {
                self.exec_sql("DELETE FROM x_tokens WHERE user_id = ?", &[id])?;
            }
        }
        Ok(Value::Null)
    }

    pub(crate) fn resolve_token(&mut self, header: &str) -> XR<Option<(i64, Value)>> {
        let tok = header.trim();
        let tok = tok.strip_prefix("Bearer ").or_else(|| tok.strip_prefix("bearer ")).unwrap_or(tok).trim();
        let (id, secret) = match tok.find('|') {
            Some(i) => (&tok[..i], &tok[i + 1..]),
            None => return Ok(None),
        };
        let id: i64 = match id.parse() {
            Ok(i) => i,
            Err(_) => return Ok(None),
        };
        let row: Option<(SqlVal, String, Option<String>)> = self
            .db
            .query("SELECT user_id, hash, expires_at FROM x_tokens WHERE id = ?", &[SqlVal::Integer(id)])
            .ok()
            .and_then(|r| r.rows.into_iter().next())
            .map(|mut r| {
                let exp = match r.pop() {
                    Some(SqlVal::Text(e)) => Some(e),
                    _ => None,
                };
                let hash = match r.pop() {
                    Some(SqlVal::Text(h)) => h,
                    _ => String::new(),
                };
                (r.pop().unwrap_or(SqlVal::Null), hash, exp)
            });
        let (uid, hash, exp) = match row {
            Some(x) => x,
            None => return Ok(None),
        };
        let want = sha256_hex(secret);
        let same = hash.len() == want.len() && hash.bytes().zip(want.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
        if !same {
            return Ok(None);
        }
        if let Some(e) = exp {
            if tu::parse_time(&e, 0).map_or(false, |t| t < tu::now_ms()) {
                return Ok(None);
            }
        }
        let um = match self.prog.auth.as_ref().and_then(|a| self.model_idx(&a.user)) {
            Some(m) => m,
            None => return Ok(None),
        };
        let user = self.find_by_id(um, &crate::db::sqlval_to_value(&uid), false)?;
        if user.is_null() {
            return Ok(None);
        }
        self.db.exec("UPDATE x_tokens SET last_used_at = ? WHERE id = ?", &[SqlVal::Text(tu::store_time(tu::now_ms())), SqlVal::Integer(id)]).ok();
        Ok(Some((id, user)))
    }

    // ------------------------------------------------------------ routing

    fn route(&self, method: &str, path: &str) -> Result<(&'static Endpoint, Vec<(String, String)>), &'static str> {
        let segs: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        let mut best: Option<(usize, &'static Endpoint, Vec<(String, String)>)> = None;
        let mut path_hit = false;
        for ep in self.prog.endpoints.iter().filter(|e| !e.ext) {
            let full = ep.path();
            let pat: Vec<&str> = full.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
            if pat.len() != segs.len() {
                continue;
            }
            let mut params = Vec::new();
            let mut lits = 0;
            let mut ok = true;
            for (p, s) in pat.iter().zip(segs.iter()) {
                if let Some(name) = p.strip_prefix(':') {
                    params.push((name.to_string(), url_decode(s)));
                } else if p == s {
                    lits += 1;
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            path_hit = true;
            if ep.method != method.to_lowercase() {
                continue;
            }
            if best.as_ref().map_or(true, |b| lits > b.0) {
                best = Some((lits, ep, params));
            }
        }
        match best {
            Some((_, ep, params)) => Ok((ep, params)),
            None if path_hit => Err("method_not_allowed"),
            None => Err("route_not_found"),
        }
    }

    // ------------------------------------------------------------ the request

    pub fn handle(&mut self, req: &Request) -> Response {
        let method = req.method.to_uppercase();
        let (ep, path_params) = match self.route(&method, req.path) {
            Ok(x) => x,
            Err(code) => {
                let plain = false;
                let e = ErrVal::new(code, builtin_status(code).unwrap_or(404));
                return self.error_response(&e, plain);
            }
        };
        self.file = ep.file;
        self.line = ep.line;
        let r = self.run_endpoint(ep, path_params, req);
        match r {
            Ok(resp) => resp,
            Err(Flow::Err(e)) => {
                if e.status >= 500 {
                    eprintln!("{} {} -> {} {}", method, req.path, e.code, e.detail);
                }
                self.error_response(&e, ep.plain)
            }
            Err(_) => self.error_response(&ErrVal::new("server_error", 500), ep.plain),
        }
    }

    pub fn error_response(&mut self, e: &ErrVal, plain: bool) -> Response {
        let msg = self.error_message(e);
        let mut o = JMap::new();
        if !plain {
            o.insert("success".into(), J::Bool(false));
        }
        o.insert("code".into(), J::String(e.code.clone()));
        o.insert("message".into(), J::String(msg));
        if !e.errors.is_empty() {
            let mut errs = JMap::new();
            for (k, m) in &e.errors {
                errs.insert(k.clone(), json!([m]));
            }
            o.insert("errors".into(), J::Object(errs));
        }
        if !e.data.is_null() {
            let d = e.data.clone();
            if let Ok(j) = self.to_json(&d) {
                o.insert("data".into(), j);
            }
        }
        if e.status >= 500 && !e.detail.is_empty() && self.sh.test {
            o.insert("debug".into(), J::String(e.detail.clone()));
        }
        Response { status: e.status, body: J::Object(o) }
    }

    fn run_endpoint(&mut self, ep: &'static Endpoint, path_params: Vec<(String, String)>, req: &Request) -> XR<Response> {
        let input = self.read_input(req)?;
        let given: HashSet<String> = input.keys().cloned().collect();
        self.req = Some(ReqInfo { input: input.clone(), given, ip: req.ip.clone(), base: req.base.clone() });
        self.run_endpoint_with(ep, path_params, req, input)
    }

    /// The query, then a JSON, form or multipart body (files go to `uploads`, the input holding `{"$upload": i}`).
    pub fn read_input(&mut self, req: &Request) -> XR<JMap<String, J>> {
        let mut input = JMap::new();
        parse_query(req.query, &mut input);
        let multipart = req.content_type.as_deref().map_or(false, |c| c.to_ascii_lowercase().starts_with("multipart/form-data"));
        if multipart {
            let ct = req.content_type.clone().unwrap_or_default();
            match crate::files::parse_multipart(&ct, req.body) {
                Some((fields, files)) => {
                    let add = |input: &mut JMap<String, J>, k: String, v: J| {
                        if let Some(base) = k.strip_suffix("[]") {
                            let e = input.entry(base.to_string()).or_insert_with(|| J::Array(vec![]));
                            if let J::Array(a) = e {
                                a.push(v);
                            }
                        } else {
                            input.insert(k, v);
                        }
                    };
                    for (k, v) in fields {
                        add(&mut input, k, J::String(v));
                    }
                    for (k, u) in files {
                        let i = self.uploads.len();
                        self.uploads.push(u);
                        add(&mut input, k, json!({"$upload": i}));
                    }
                }
                None => {
                    let mut e = ErrVal::new("validation_failed", 422);
                    e.msg_text = Some("The request body is not valid multipart form data.".into());
                    return Err(Flow::Err(Rc::new(e)));
                }
            }
        } else if !req.body.is_empty() {
            let body = String::from_utf8_lossy(req.body);
            let t = body.trim_start();
            if t.starts_with('{') {
                match serde_json::from_str::<J>(t) {
                    Ok(J::Object(o)) => {
                        for (k, v) in o {
                            input.insert(k, v);
                        }
                    }
                    _ => {
                        let mut e = ErrVal::new("validation_failed", 422);
                        e.msg_text = Some("The request body is not valid JSON.".into());
                        return Err(Flow::Err(Rc::new(e)));
                    }
                }
            } else if t.contains('=') {
                parse_query(t, &mut input);
            }
        }
        Ok(input)
    }

    fn run_endpoint_with(&mut self, ep: &'static Endpoint, path_params: Vec<(String, String)>, req: &Request, input: JMap<String, J>) -> XR<Response> {
        // auth
        if self.me.is_null() {
            if let Some(h) = &req.auth {
                if let Some((tid, user)) = self.resolve_token(h)? {
                    self.me = user;
                    self.token_id = Some(tid);
                }
            }
        }
        if self.me.is_null() && !ep.public {
            return Err(Flow::Err(Rc::new(ErrVal::new("unauthenticated", 401))));
        }
        if !self.me.is_null() {
            if let Some(active) = self.prog.auth.as_ref().and_then(|a| a.active.as_ref()) {
                let env = new_env(None, Some(self.me.clone()), true);
                if !self.eval(active, &env)?.truthy() {
                    return Err(Flow::Err(Rc::new(ErrVal::new("account_disabled", 403))));
                }
            }
        }
        if ep.admin {
            let me = self.me.clone();
            let adm = if me.is_null() { false } else { self.member(me, "is_admin", None, &new_env(None, None, true))?.truthy() };
            if !adm {
                return Err(Flow::Err(Rc::new(ErrVal::new("forbidden", 403))));
            }
        }
        let env = new_env(None, None, true);
        // rate limits
        let raw_env = new_env(None, None, true);
        for (k, v) in &input {
            set_var(&raw_env, k, crate::out::from_json(v));
        }
        self.check_rates(ep, &raw_env)?;
        // path params
        for (name, raw) in path_params {
            let declared = ep.params.iter().find(|p| p.name == name);
            let model = match declared.map(|p| &p.kind) {
                Some(Kind::BelongsTo(t)) => self.model_idx(t),
                _ => self.model_idx(&crate::program::pascal(&name)),
            };
            let v = match model {
                Some(m) => {
                    let md = self.model(m);
                    let id = if md.ulid { text(&raw) } else {
                        match raw.parse::<i64>() {
                            Ok(i) => Value::Int(i),
                            Err(_) => return Err(Flow::Err(Rc::new(ErrVal::new("not_found", 404)))),
                        }
                    };
                    let row = self.find_by_id(m, &id, false)?;
                    if row.is_null() {
                        return Err(Flow::Err(Rc::new(ErrVal::new("not_found", 404))));
                    }
                    if let Some(owner) = &md.owner {
                        let col = md.field(owner).map(|f| f.column()).unwrap_or(format!("{}_id", owner));
                        let oid = match &row {
                            Value::Row(r) => r.borrow().vals.get(&col).cloned().unwrap_or(Value::Null),
                            _ => Value::Null,
                        };
                        let mid = self.me.row_id().map(|x| crate::db::sqlval_to_value(&x)).unwrap_or(Value::Null);
                        if mid.is_null() || !self.equals(&oid, &mid) {
                            return Err(Flow::Err(Rc::new(ErrVal::new("not_found", 404))));
                        }
                    }
                    row
                }
                None => text(&raw),
            };
            set_var(&env, &name, v);
        }
        // params
        self.read_params(ep, &input, &env)?;
        // body
        let r = self.exec_block(&ep.body, &env);
        let v = match r {
            Ok(v) => v,
            Err(Flow::Ret(v)) => v,
            Err(Flow::Break) | Err(Flow::Continue) => Value::Null,
            Err(e) => return Err(e),
        };
        self.success(v, ep.plain)
    }

    fn success(&mut self, v: Value, plain: bool) -> XR<Response> {
        let (data, status, msg, meta) = match &v {
            Value::Reply(r) => (r.data.clone(), r.status.unwrap_or(200), r.msg.clone(), r.meta.clone()),
            _ => (v.clone(), 200, None, Value::Null),
        };
        let mut meta_j = match &meta {
            Value::Null => JMap::new(),
            m => match self.to_json(m)? {
                J::Object(o) => o,
                other => {
                    let mut o = JMap::new();
                    o.insert("value".into(), other);
                    o
                }
            },
        };
        let mut next_cursor = None;
        if let Value::Page(p) = &data {
            if p.cursor {
                next_cursor = Some(p.next_cursor.clone().map(J::String).unwrap_or(J::Null));
            } else {
                meta_j.insert(
                    "pagination".into(),
                    json!({"current_page": p.current_page, "last_page": p.last_page, "per_page": p.per_page, "total": p.total}),
                );
            }
        }
        let data_j = self.to_json(&data)?;
        let mut o = JMap::new();
        if plain {
            if let Value::Page(_) = &data {
                o.insert("data".into(), data_j);
                if let Some(c) = next_cursor {
                    o.insert("next_cursor".into(), c);
                }
                if !meta_j.is_empty() {
                    o.insert("meta".into(), J::Object(meta_j));
                }
                return Ok(Response { status, body: J::Object(o) });
            }
            return Ok(Response { status, body: data_j });
        }
        let message = match msg {
            Some(m) => m,
            None => self.message("ok", &Value::Null),
        };
        o.insert("success".into(), J::Bool(true));
        o.insert("message".into(), J::String(message));
        o.insert("data".into(), data_j);
        if let Some(c) = next_cursor {
            o.insert("next_cursor".into(), c);
        }
        if !meta_j.is_empty() {
            o.insert("meta".into(), J::Object(meta_j));
        }
        Ok(Response { status, body: J::Object(o) })
    }

    // ------------------------------------------------------------ rate limits

    fn check_rates(&mut self, ep: &'static Endpoint, env: &Env) -> XR<()> {
        let mut names: Vec<&str> = Vec::new();
        if self.prog.app.rates.iter().any(|r| r.name == "api") {
            names.push("api");
        }
        if let Some(r) = &ep.rate {
            names.push(r.as_str());
        }
        let now = tu::now_ms();
        for name in names {
            let def = match self.prog.app.rates.iter().find(|r| r.name == name) {
                Some(d) => d,
                None => continue,
            };
            for (i, l) in def.limits.iter().enumerate() {
                let key = match &l.key {
                    Some(e) => {
                        let v = self.eval(e, env)?;
                        self.show(&v)
                    }
                    None => match self.me.row_id() {
                        Some(id) => format!("u{:?}", id),
                        None => self.req.as_ref().map(|r| r.ip.clone()).unwrap_or_default(),
                    },
                };
                let full = format!("{}:{}:{}:{}", name, i, ep.path(), key);
                let full = if name == "api" { format!("api:{}:{}", i, key) } else { full };
                let window = now / l.per_ms;
                let mut rates = self.sh.rates.lock().unwrap();
                let e = rates.entry(full).or_insert((window, 0));
                if e.0 != window {
                    *e = (window, 0);
                }
                if e.1 >= l.count {
                    let retry = ((window + 1) * l.per_ms - now + 999) / 1000;
                    let mut er = ErrVal::new("too_many_requests", 429);
                    er.data = map_of(vec![("retry_after", Value::Int(retry))]);
                    return Err(Flow::Err(Rc::new(er)));
                }
                e.1 += 1;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ params

    fn read_params(&mut self, ep: &'static Endpoint, input: &JMap<String, J>, env: &Env) -> XR<()> {
        let mut v = V { errors: vec![], ar: self.prog.app.locale == "ar", _p: std::marker::PhantomData };
        let path_names: Vec<String> = ep.segs.iter().filter_map(|s| s.strip_prefix(':').map(|x| x.to_string())).collect();
        for p in &ep.params {
            if path_names.contains(&p.name) {
                continue;
            }
            let (key, raw) = match &p.kind {
                Kind::BelongsTo(_) => {
                    let k = format!("{}_id", p.name);
                    match input.get(&k) {
                        Some(r) => (k, Some(r.clone())),
                        None => (p.name.clone(), input.get(&p.name).cloned()),
                    }
                }
                _ => (p.name.clone(), input.get(&p.name).cloned()),
            };
            let val = self.read_value(p, &key, raw, input, env, &mut v)?;
            set_var(env, &p.name, val);
        }
        if !v.errors.is_empty() {
            let mut e = ErrVal::new("validation_failed", 422);
            e.errors = v.errors;
            return Err(Flow::Err(Rc::new(e)));
        }
        Ok(())
    }

    pub(crate) fn is_missing(raw: &Option<J>) -> bool {
        match raw {
            None | Some(J::Null) => true,
            Some(J::String(s)) => s.trim().is_empty(),
            _ => false,
        }
    }

    fn read_value(&mut self, p: &'static Field, key: &str, raw: Option<J>, input: &JMap<String, J>, env: &Env, v: &mut V) -> XR<Value> {
        let lb = label(p);
        if Self::is_missing(&raw) {
            if let Some(d) = &p.default {
                let h = self.kind_hint(&p.kind).or_else(|| self.type_hint(&p.ty, ""));
                return self.eval_hint(d, env, h);
            }
            if !p.nullable && p.ty.is_some() {
                v.add(key, format!("The {} field is required.", lb), format!("حقل {} مطلوب.", lb));
            }
            return Ok(Value::Null);
        }
        let raw = raw.unwrap();
        let before = v.errors.len();
        let val = self.convert_param(p, &p.kind, key, &raw, env, v)?;
        if v.errors.len() > before {
            return Ok(Value::Null);
        }
        self.check_limits(p, key, &val, env, v)?;
        // rules
        for (rule, arg) in &p.rules {
            match rule.as_str() {
                "unique" => {
                    if let Some(m) = self.model_idx(arg) {
                        let q = Query::all(m);
                        let c = self.field_eq(&q, &p.name, &val)?;
                        let mut q = q;
                        q.conds.push(c);
                        if self.query_exists(&q)? {
                            v.add(key, format!("The {} has already been taken.", lb), format!("{} مستخدم من قبل.", lb));
                        }
                    }
                }
                "different" => {
                    let other = input.get(arg).cloned().unwrap_or(J::Null);
                    if other == raw {
                        v.add(key, format!("The {} field and {} must be different.", lb, arg.replace('_', " ")), format!("يجب أن يختلف {} عن {}.", lb, arg.replace('_', " ")));
                    }
                }
                "distinct" => self.check_distinct(p, key, &val, Some(arg), v)?,
                _ => {}
            }
        }
        if p.confirmed {
            let c = input.get(&format!("{}_confirmation", p.name)).cloned().unwrap_or(J::Null);
            if c != raw {
                v.add(key, format!("The {} field confirmation does not match.", lb), format!("تأكيد {} غير متطابق.", lb));
            }
        }
        if p.current {
            let me = self.me.clone();
            let pw = if me.is_null() { Value::Null } else { self.member(me, "password", None, env)? };
            let ok = match (&pw, &val) {
                (Value::Password(h), Value::Text(t)) => bcrypt::verify(t.as_ref(), h).unwrap_or(false),
                _ => false,
            };
            if !ok {
                v.add(key, "The password is incorrect.".into(), "كلمة المرور غير صحيحة.".into());
            }
        }
        if p.distinct {
            self.check_distinct(p, key, &val, None, v)?;
        }
        Ok(val)
    }

    fn check_distinct(&mut self, p: &Field, key: &str, val: &Value, field: Option<&str>, v: &mut V) -> XR<()> {
        let items = self.iter_values(val)?;
        let mut seen: Vec<Value> = Vec::new();
        for it in items {
            let k = match field {
                Some(f) => self.member(it, f, None, &new_env(None, None, true))?,
                None => it,
            };
            if seen.iter().any(|s| self.equals(s, &k)) {
                let lb = label(p);
                v.add(key, format!("The {} field has a duplicate value.", lb), format!("يحتوي {} على قيمة مكررة.", lb));
                return Ok(());
            }
            seen.push(k);
        }
        Ok(())
    }

    pub(crate) fn check_limits(&mut self, p: &'static Field, key: &str, val: &Value, env: &Env, v: &mut V) -> XR<()> {
        let lb = label(p);
        let is_pw = matches!(p.kind, Kind::Scalar(Sc::Password));
        let lo = match &p.lo {
            Some(e) => self.eval(e, env)?,
            None => Value::Null,
        };
        let hi = match &p.hi {
            Some(e) => self.eval(e, env)?,
            None => Value::Null,
        };
        let size = |x: &Value| x.as_f64();
        match (&p.kind, val) {
            (Kind::Scalar(Sc::Int | Sc::Num), _) => {
                let n = val.as_f64().unwrap_or(0.0);
                if let Some(l) = size(&lo) {
                    if n < l {
                        v.add(key, format!("The {} field must be at least {}.", lb, self.show(&lo)), format!("يجب أن تكون قيمة {} {} على الأقل.", lb, self.show(&lo)));
                    }
                }
                if let Some(h) = size(&hi) {
                    if n > h {
                        v.add(key, format!("The {} field must not be greater than {}.", lb, self.show(&hi)), format!("يجب ألا تزيد قيمة {} عن {}.", lb, self.show(&hi)));
                    }
                }
            }
            (Kind::List(_) | Kind::HasMany(..), _) => {
                let n = self.iter_values(val)?.len() as f64;
                if let Some(l) = size(&lo) {
                    if n < l {
                        v.add(key, format!("The {} field must have at least {} items.", lb, self.show(&lo)), format!("يجب أن يحتوي {} على {} عناصر على الأقل.", lb, self.show(&lo)));
                    }
                }
                if let Some(h) = size(&hi) {
                    if n > h {
                        v.add(key, format!("The {} field must not have more than {} items.", lb, self.show(&hi)), format!("يجب ألا يحتوي {} على أكثر من {} عناصر.", lb, self.show(&hi)));
                    }
                }
            }
            (_, Value::Text(t)) => {
                let n = t.chars().count() as f64;
                let l = size(&lo).or(if is_pw { Some(8.0) } else { None });
                if let Some(l) = l {
                    if n < l {
                        v.add(key, format!("The {} field must be at least {} characters.", lb, l), format!("يجب أن يكون طول {} {} أحرف على الأقل.", lb, l));
                    }
                }
                if let Some(h) = size(&hi) {
                    if n > h {
                        v.add(key, format!("The {} field must not be greater than {} characters.", lb, self.show(&hi)), format!("يجب ألا يزيد طول {} عن {} حرفاً.", lb, self.show(&hi)));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn convert_param(&mut self, p: &'static Field, kind: &Kind, key: &str, raw: &J, env: &Env, v: &mut V) -> XR<Value> {
        let lb = label(p);
        let text_of = |j: &J| -> Option<String> {
            match j {
                J::String(s) => Some(s.trim().to_string()),
                J::Number(n) => Some(n.to_string()),
                J::Bool(b) => Some(b.to_string()),
                _ => None,
            }
        };
        macro_rules! bad {
            ($en:expr, $ar:expr) => {{
                v.add(key, $en, $ar);
                return Ok(Value::Null);
            }};
        }
        match kind {
            Kind::Scalar(sc) if matches!(sc, Sc::Image | Sc::File) => self.convert_upload(p, *sc == Sc::Image, key, raw, env, v),
            Kind::Scalar(sc) => {
                let t = match text_of(raw) {
                    Some(t) => t,
                    None => {
                        if *sc == Sc::Json {
                            return Ok(crate::out::from_json(raw));
                        }
                        bad!(format!("The {} field is invalid.", lb), format!("قيمة {} غير صالحة.", lb))
                    }
                };
                match sc {
                    Sc::Int => match raw {
                        J::Number(n) if n.as_i64().is_some() => Ok(Value::Int(n.as_i64().unwrap())),
                        _ => match t.parse::<i64>() {
                            Ok(n) => Ok(Value::Int(n)),
                            Err(_) => bad!(format!("The {} field must be an integer.", lb), format!("يجب أن يكون {} عدداً صحيحاً.", lb)),
                        },
                    },
                    Sc::Num => match t.parse::<f64>() {
                        Ok(n) => Ok(Value::Num(n)),
                        Err(_) => bad!(format!("The {} field must be a number.", lb), format!("يجب أن يكون {} رقماً.", lb)),
                    },
                    Sc::Bool => match t.to_lowercase().as_str() {
                        "true" | "1" | "yes" | "on" => Ok(Value::Bool(true)),
                        "false" | "0" | "no" | "off" => Ok(Value::Bool(false)),
                        _ => bad!(format!("The {} field must be true or false.", lb), format!("يجب أن تكون قيمة {} صح أو خطأ.", lb)),
                    },
                    Sc::Email => {
                        let ok = t.contains('@') && !t.contains(' ') && t.rsplit('@').next().map_or(false, |d| d.contains('.') && !d.ends_with('.'));
                        if !ok {
                            bad!(format!("The {} field must be a valid email address.", lb), format!("يجب أن يكون {} بريداً إلكترونياً صالحاً.", lb))
                        }
                        Ok(text(&t))
                    }
                    Sc::Url => {
                        if !(t.starts_with("http://") || t.starts_with("https://")) {
                            bad!(format!("The {} field must be a valid URL.", lb), format!("يجب أن يكون {} رابطاً صالحاً.", lb))
                        }
                        Ok(text(&t))
                    }
                    Sc::Phone => match crate::phone::normalize(&t, &self.prog.app.region, p.mobile) {
                        Some(ph) => Ok(Value::Phone(Rc::from(ph.as_str()))),
                        None => {
                            if p.mobile {
                                bad!(format!("The {} field must be a valid mobile number.", lb), format!("يجب أن يكون {} رقم هاتف محمول صالحاً.", lb))
                            }
                            bad!(format!("The {} field must be a valid phone number.", lb), format!("رقم الهاتف في {} غير صالح.", lb))
                        }
                    },
                    Sc::Date => match tu::parse_date(&t) {
                        Some(d) => Ok(Value::Date(d)),
                        None => bad!(format!("The {} field must be a valid date.", lb), format!("يجب أن يكون {} تاريخاً صالحاً.", lb)),
                    },
                    Sc::Time => match self.parse_local(&t) {
                        Some(x) => Ok(Value::Time(x)),
                        None => bad!(format!("The {} field must be a valid time.", lb), format!("يجب أن يكون {} وقتاً صالحاً.", lb)),
                    },
                    Sc::Color => {
                        let ok = t.starts_with('#') && (t.len() == 4 || t.len() == 7 || t.len() == 9) && t[1..].chars().all(|c| c.is_ascii_hexdigit());
                        if !ok {
                            bad!(format!("The {} field must be a color like #6C3BFF.", lb), format!("يجب أن يكون {} لوناً مثل #6C3BFF.", lb))
                        }
                        Ok(text(&t))
                    }
                    Sc::Image | Sc::File => Ok(Value::Null),
                    Sc::Json => Ok(crate::out::from_json(raw)),
                    Sc::Dur => Ok(Value::Dur(crate::parser::parse_dur(&t))),
                    Sc::Text | Sc::Password => Ok(text(&t)),
                }
            }
            Kind::Enum(n) => {
                let t = text_of(raw).unwrap_or_default();
                match self.enum_idx(n).and_then(|e| self.enum_value(e, &t)) {
                    Some(x) => Ok(x),
                    None => bad!(format!("The selected {} is invalid.", lb), format!("قيمة {} المختارة غير صالحة.", lb)),
                }
            }
            Kind::BelongsTo(t) => {
                let m = self.model_idx(t).unwrap();
                let id = match raw {
                    J::Number(n) => n.as_i64().map(Value::Int).unwrap_or(Value::Null),
                    J::String(s) => {
                        if self.model(m).ulid {
                            text(s.trim())
                        } else {
                            s.trim().parse().map(Value::Int).unwrap_or(Value::Null)
                        }
                    }
                    J::Object(o) => o.get("id").map(crate::out::from_json).unwrap_or(Value::Null),
                    _ => Value::Null,
                };
                let row = self.find_by_id(m, &id, false)?;
                let ok = if row.is_null() {
                    false
                } else if let Some(w) = &p.where_ {
                    let env2 = new_env(Some(env), Some(row.clone()), true);
                    self.eval(w, &env2)?.truthy()
                } else {
                    true
                };
                if !ok {
                    bad!(format!("The selected {} is invalid.", lb), format!("قيمة {} المختارة غير صالحة.", lb))
                }
                Ok(row)
            }
            Kind::List(inner) => {
                let arr = match raw {
                    J::Array(a) => a.clone(),
                    _ => bad!(format!("The {} field must be a list.", lb), format!("يجب أن يكون {} قائمة.", lb)),
                };
                let mut out = Vec::new();
                for (i, item) in arr.iter().enumerate() {
                    let k = format!("{}.{}", key, i);
                    let x = self.convert_param(p, inner, &k, item, env, v)?;
                    out.push(x);
                }
                Ok(list(out))
            }
            Kind::Record(t) => {
                let obj = match raw {
                    J::Object(o) => o.clone(),
                    _ => bad!(format!("The {} field must be an object.", lb), format!("يجب أن يكون {} كائناً.", lb)),
                };
                let fields: &'static Vec<Field> = match self.prog.types.get(t) {
                    Some(f) => f,
                    None => return Ok(crate::out::from_json(raw)),
                };
                let mut m = indexmap::IndexMap::new();
                for f in fields {
                    let (k, r) = match &f.kind {
                        Kind::BelongsTo(_) => {
                            let k = format!("{}_id", f.name);
                            match obj.get(&k) {
                                Some(x) => (k, Some(x.clone())),
                                None => (f.name.clone(), obj.get(&f.name).cloned()),
                            }
                        }
                        _ => (f.name.clone(), obj.get(&f.name).cloned()),
                    };
                    let full = format!("{}.{}", key, k);
                    let x = self.read_value(f, &full, r, &obj, env, v)?;
                    m.insert(f.name.clone(), x);
                }
                Ok(map(m))
            }
            Kind::Map => Ok(crate::out::from_json(raw)),
            _ => Ok(crate::out::from_json(raw)),
        }
    }

    // ------------------------------------------------------------ calls from tests

    /// An upload param: a multipart file or a `data:` URL, checked against its size limit and types, then
    /// stored (public for `image`, private for `file`).
    fn convert_upload(&mut self, p: &'static Field, image: bool, key: &str, raw: &J, env: &Env, v: &mut V) -> XR<Value> {
        let lb = label(p);
        macro_rules! bad {
            ($en:expr, $ar:expr) => {{
                v.add(key, $en, $ar);
                return Ok(Value::Null);
            }};
        }
        let up = match raw {
            J::Object(o) => o.get("$upload").and_then(|i| i.as_u64()).and_then(|i| self.uploads.get(i as usize)).map(|u| (u.name.clone(), u.bytes.clone())),
            J::String(s) if s.starts_with("data:") => crate::files::parse_data_url(s).map(|u| (u.name, u.bytes)),
            _ => None,
        };
        let (name, bytes) = match up {
            Some(x) => x,
            None => bad!(format!("The {} field must be a file.", lb), format!("يجب أن يكون {} ملفاً.", lb)),
        };
        let max = match &p.max_size {
            Some(e) => self.eval(e, env)?.as_f64().map(|n| n as i64).unwrap_or(crate::files::DEFAULT_MAX),
            None => crate::files::DEFAULT_MAX,
        };
        if bytes.len() as i64 > max {
            let m = crate::files::show_size(max);
            bad!(format!("The {} field must not be larger than {}.", lb, m), format!("يجب ألا يزيد حجم {} عن {}.", lb, m))
        }
        let (ext, _) = crate::files::kind_of(&name, &bytes);
        let allowed: Vec<String> = p.exts.iter().map(|e| if e == "jpeg" { "jpg".to_string() } else { e.clone() }).collect();
        if allowed.is_empty() {
            if image && !matches!(ext.as_str(), "jpg" | "png" | "webp" | "gif" | "heic") {
                bad!(format!("The {} field must be an image (jpg, png, webp, gif or heic).", lb), format!("يجب أن يكون {} صورة (jpg أو png أو webp أو gif أو heic).", lb))
            }
        } else if !allowed.contains(&ext) {
            let list = allowed.join(", ");
            bad!(format!("The {} field must be a file of type: {}.", lb, list), format!("يجب أن يكون {} ملفاً من نوع: {}.", lb, list))
        }
        let f = self.store_file(&name, &bytes, image)?;
        Ok(Value::File(Rc::new(f)))
    }

    pub fn api_call(&mut self, call: &'static ApiCall, env: &Env) -> XR<Value> {
        if !self.test_api {
            return Err(self.bug("API calls like 'get path(...)' work only in tests and the apps"));
        }
        let mut segs = Vec::new();
        for s in &call.segs {
            match s {
                ApiSeg::Lit(t) => segs.push(t.clone()),
                ApiSeg::Expr(e) => {
                    let v = self.eval(e, env)?;
                    let shown = match &v {
                        Value::Row(r) => r.borrow().vals.get("id").map(|x| self.show(x)).unwrap_or_default(),
                        _ => self.show(&v),
                    };
                    segs.push(shown);
                }
            }
        }
        let mut input = JMap::new();
        for (k, e) in &call.kwargs {
            let v = self.eval(e, env)?;
            let j = match &v {
                Value::Row(r) => {
                    let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
                    self.plain_json(&id)
                }
                _ => self.plain_json(&v),
            };
            input.insert(k.clone(), j);
        }
        for a in &call.args {
            if let Expr::Name(n, _) = &a.e {
                let v = self.eval(&a.e, env)?;
                input.insert(n.clone(), self.plain_json(&v));
            }
        }
        let path = format!("/{}", segs.join("/"));
        let method = call.method.to_uppercase();
        let is_get = method == "GET";
        let mut query = String::new();
        let body = if is_get {
            let parts: Vec<String> = input
                .iter()
                .map(|(k, v)| {
                    let s = match v {
                        J::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    format!("{}={}", k, url_encode(&s))
                })
                .collect();
            query = parts.join("&");
            Vec::new()
        } else {
            J::Object(input).to_string().into_bytes()
        };
        // find the endpoint by its path without the base
        let full = self
            .prog
            .endpoints
            .iter()
            .filter(|e| !e.ext && e.method == call.method)
            .map(|e| e.base.trim_end_matches('/').to_string())
            .find(|b| {
                let try_path = format!("{}{}", b, path);
                self.route(&method, &try_path).is_ok()
            })
            .map(|b| format!("{}{}", b, path))
            .unwrap_or(path);
        let me = self.me.clone();
        let resp = {
            let mut c = Ctx::new(self.sh, self.db);
            c.me = me;
            c.test_api = true;
            let req = Request {
                method: &method,
                path: &full,
                query: &query,
                body: &body,
                auth: None,
                ip: "127.0.0.1".into(),
                content_type: Some("application/json".into()),
                base: String::new(),
            };
            c.handle(&req)
        };
        // in tests, jobs the request queued run before the test goes on
        crate::jobs::run_due(self.sh, self.db, true);
        self.cache.clear();
        let mut m = indexmap::IndexMap::new();
        m.insert("status".to_string(), Value::Int(resp.status as i64));
        if let J::Object(o) = &resp.body {
            for (k, v) in o {
                m.insert(k.clone(), crate::out::from_json(v));
            }
            if !o.contains_key("success") {
                m.insert("success".into(), Value::Bool(resp.status < 400));
            }
            if let Some(J::Object(errs)) = o.get("errors") {
                let mut e2 = indexmap::IndexMap::new();
                for (k, v) in errs {
                    e2.insert(k.clone(), crate::out::from_json(v));
                }
                m.insert("errors".into(), map(e2));
            }
        } else {
            m.insert("data".into(), crate::out::from_json(&resp.body));
        }
        if !m.contains_key("code") {
            m.insert("code".into(), Value::Null);
        }
        Ok(map(m))
    }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn shared_for(prog: &'static crate::program::Program, test: bool) -> Shared {
    Shared::new(prog, test)
}
