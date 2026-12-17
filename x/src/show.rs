//! `x show [name]`: a readable view of an app for people. With no name, an overview; with a name,
//! that definition as written, where it is, what X adds to it and what uses it.

use crate::ast::{self, EverySpec, Kind, Sc};
use crate::program::Program;

fn type_text(t: &Option<ast::TypeRef>) -> String {
    fn go(t: &ast::TypeRef) -> String {
        match t {
            ast::TypeRef::Named(n, _) => n.clone(),
            ast::TypeRef::List(x) => format!("[{}]", go(x)),
            ast::TypeRef::Map => "map".into(),
            ast::TypeRef::Fn => "fn".into(),
            ast::TypeRef::Inline(vs) => vs.join("|"),
        }
    }
    t.as_ref().map(go).unwrap_or_default()
}

fn params_text(ps: &[ast::Field]) -> String {
    ps.iter()
        .map(|p| {
            let t = type_text(&p.ty);
            let q = if p.nullable { "?" } else { "" };
            if t.is_empty() {
                p.name.clone()
            } else {
                format!("{} {}{}", p.name, t, q)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// One unit of source: a top-level block, or one endpoint of an `api` block.
struct Unit {
    file: usize,
    /// 1-based, inclusive.
    first: usize,
    last: usize,
    title: String,
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

fn blank(l: &str) -> bool {
    let t = l.trim();
    t.is_empty() || t.starts_with('#')
}

/// The lines of the block that starts at `line`: it and the lines indented under it.
pub(crate) fn block_end(lines: &[&str], line: usize) -> usize {
    let i0 = line - 1;
    if i0 >= lines.len() {
        return line;
    }
    let base = indent(lines[i0]);
    let mut last = i0;
    let mut in_str = lines[i0].matches("\"\"\"").count() % 2 == 1;
    for (i, l) in lines.iter().enumerate().skip(i0 + 1) {
        if in_str {
            last = i;
            if l.matches("\"\"\"").count() % 2 == 1 {
                in_str = false;
            }
            continue;
        }
        if blank(l) {
            continue;
        }
        if indent(l) <= base {
            break;
        }
        last = i;
        if l.matches("\"\"\"").count() % 2 == 1 {
            in_str = true;
        }
    }
    last + 1
}

fn units(prog: &Program) -> Vec<Unit> {
    let mut out = Vec::new();
    for (fi, (_, text)) in prog.sources.iter().enumerate() {
        let lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let l = lines[i];
            if blank(l) || indent(l) > 0 {
                i += 1;
                continue;
            }
            let end = block_end(&lines, i + 1);
            let words: Vec<&str> = l.split_whitespace().collect();
            if words.first() == Some(&"api") {
                // each endpoint is its own unit
                let base = words.get(1).copied().unwrap_or("");
                let mut j = i + 1;
                while j < end {
                    let e = lines[j];
                    if !blank(e) && indent(e) == 2 {
                        let eend = block_end(&lines, j + 1);
                        let ew: Vec<&str> = e.split_whitespace().collect();
                        let path = ew.get(1).map(|p| p.split('(').next().unwrap_or(p)).unwrap_or("");
                        out.push(Unit {
                            file: fi,
                            first: j + 1,
                            last: eend,
                            title: format!("{} {}/{}", ew.first().unwrap_or(&"").to_uppercase(), base.trim_end_matches('/'), path),
                        });
                        j = eend;
                    } else {
                        j += 1;
                    }
                }
            } else {
                let title = match words.first().copied() {
                    // the whole quoted name
                    Some("test") => l.trim_end().to_string(),
                    Some("extern") => words.iter().take(3).copied().collect::<Vec<_>>().join(" "),
                    _ => words.iter().take(2).copied().collect::<Vec<_>>().join(" "),
                };
                let title = if title.starts_with("test ") { title } else { title.split('(').next().unwrap_or("").to_string() };
                out.push(Unit { file: fi, first: i + 1, last: end, title });
            }
            i = end;
        }
    }
    out
}

fn has_word(text: &str, w: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(p) = text[from..].find(w) {
        let s = from + p;
        let e = s + w.len();
        let ok_before = s == 0 || !(b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_');
        let ok_after = e >= b.len() || !(b[e].is_ascii_alphanumeric() || b[e] == b'_');
        if ok_before && ok_after {
            return true;
        }
        from = s + 1;
    }
    false
}

fn source_lines(prog: &Program, file: usize, first: usize, last: usize) -> String {
    let text = &prog.sources[file].1;
    let lines: Vec<&str> = text.lines().collect();
    let base = lines.get(first - 1).map(|l| indent(l)).unwrap_or(0);
    let mut s = String::new();
    for l in lines.iter().take(last.min(lines.len())).skip(first - 1) {
        s.push_str("  ");
        let cut = indent(l).min(base);
        s.push_str(&l[cut..]);
        s.push('\n');
    }
    s
}

fn at(prog: &Program, file: usize, line: u32) -> String {
    format!("{}:{}", prog.files.get(file).map(|s| s.as_str()).unwrap_or("?"), line)
}

/// The units other than `skip` that mention `name`.
fn used_in(prog: &Program, all: &[Unit], name: &str, skip: Option<(usize, usize)>) -> Vec<String> {
    let mut out = Vec::new();
    for u in all {
        if let Some((f, l)) = skip {
            if u.file == f && u.first <= l && l <= u.last {
                continue;
            }
        }
        let text = &prog.sources[u.file].1;
        let body: String = text.lines().skip(u.first - 1).take(u.last + 1 - u.first).map(|l| l.split(" #").next().unwrap_or(l)).collect::<Vec<_>>().join("\n");
        if has_word(&body, name) {
            out.push(format!("{} ({})", u.title, at(prog, u.file, u.first as u32)));
        }
    }
    out
}

fn list_block(title: &str, items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut s = format!("{}:\n", title);
    for i in items {
        s.push_str(&format!("  {}\n", i));
    }
    s
}

fn every_text(e: &EverySpec) -> String {
    const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    match e {
        EverySpec::Interval(ms) => {
            let s = ms / 1000;
            if s % 86_400 == 0 {
                format!("every {}d", s / 86_400)
            } else if s % 3600 == 0 {
                format!("every {}h", s / 3600)
            } else if s % 60 == 0 {
                format!("every {}m", s / 60)
            } else {
                format!("every {}s", s)
            }
        }
        EverySpec::Daily(h, m) => format!("every day at {:02}:{:02}", h, m),
        EverySpec::Weekly(d, h, m) => format!("every {} at {:02}:{:02}", DAYS.get(*d as usize).unwrap_or(&"day"), h, m),
    }
}

fn pad(s: &str, n: usize) -> String {
    let w = s.chars().count();
    if w >= n {
        format!("{} ", s)
    } else {
        format!("{}{}", s, " ".repeat(n - w))
    }
}

fn zone_text(prog: &Program) -> String {
    let z = &prog.zone;
    let off = |m: i64| {
        let sign = if m < 0 { '-' } else { '+' };
        let m = m.abs();
        if m % 60 == 0 {
            format!("UTC{}{}", sign, m / 60)
        } else {
            format!("UTC{}{}:{:02}", sign, m / 60, m % 60)
        }
    };
    match z.fixed_min() {
        Some(m) => format!("{} ({})", prog.app.timezone, off(m)),
        None => format!("{} ({}, with daylight saving)", prog.app.timezone, off(z.std_min())),
    }
}

pub fn overview(prog: &Program) -> String {
    let mut s = String::new();
    let a = &prog.app;
    let db = match a.db.as_str() {
        "postgres" => "PostgreSQL",
        "mysql" => "MySQL",
        _ => "SQLite",
    };
    s.push_str(&format!("{} — {} · {} · {} · {}", a.name, a.targets.join(", "), db, zone_text(prog), a.locale));
    if !a.region.is_empty() {
        s.push_str(&format!(" · {}", a.region));
    }
    s.push('\n');
    match &prog.auth {
        Some(au) => {
            let mut line = format!("Sign-in: {} by {}", au.user, au.login.join(" and "));
            if prog.auth_node.is_some() {
                let text = prog.auth_node.as_ref().map(|n| (n.file, n.line)).map(|(f, l)| source_lines(prog, f, l as usize, l as usize + 12)).unwrap_or_default();
                for w in ["admin", "active"] {
                    if let Some(l) = text.lines().find(|l| l.trim_start().starts_with(&format!("{} ", w))) {
                        line.push_str(&format!("; {}: {}", if w == "admin" { "admins" } else { "active when" }, l.trim_start()[w.len()..].trim()));
                    }
                }
            }
            s.push_str(&line);
            s.push('\n');
        }
        None => s.push_str("Sign-in: none\n"),
    }
    let screens = prog.uis.iter().filter(|u| u.kind == "screen").count();
    s.push_str(&format!(
        "{} models, {} endpoints, {} fns, {} enums, {} screens, {} jobs, {} schedules, {} tests\n",
        prog.models.iter().filter(|m| !m.ext).count(),
        prog.endpoints.iter().filter(|e| !e.ext).count(),
        prog.fns.len(),
        prog.enums.len(),
        screens,
        prog.jobs.len(),
        prog.everys.len(),
        prog.tests.len()
    ));
    let models: Vec<String> = prog
        .models
        .iter()
        .map(|m| {
            let n = m.fields.iter().filter(|f| !matches!(f.kind, Kind::HasMany(..) | Kind::Link(..) | Kind::ExternMany(_))).count();
            let what = if m.ext { "extern".to_string() } else { format!("{} fields", n) };
            format!("{}{}{}", pad(&m.name, 18), pad(&what, 12), at(prog, m.file, m.line))
        })
        .collect();
    s.push('\n');
    s.push_str(&list_block("Models", &models));
    let pw = prog.endpoints.iter().filter(|e| !e.ext).map(|e| e.path().chars().count() + 2).max().unwrap_or(0).max(20);
    let eps: Vec<String> = prog
        .endpoints
        .iter()
        .filter(|e| !e.ext)
        .map(|e| {
            let who = if e.public {
                "public"
            } else if e.admin {
                "admin"
            } else {
                "signed in"
            };
            format!("{}{}{}{}", pad(&e.method.to_uppercase(), 7), pad(&e.path(), pw), pad(who, 11), at(prog, e.file, e.line))
        })
        .collect();
    s.push_str(&list_block("Endpoints", &eps));
    let mut fns: Vec<&ast::FnDef> = prog.fns.values().collect();
    fns.sort_by_key(|f| (f.file, f.line));
    let fl: Vec<String> = fns.iter().map(|f| format!("{}{}", pad(&format!("{}({}) {}", f.name, params_text(&f.params), type_text(&f.ret)).trim_end().to_string(), 46), at(prog, f.file, f.line))).collect();
    s.push_str(&list_block("Functions", &fl));
    let vals = |e: &ast::EnumDef| e.values.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(" ");
    let vw = prog.enums.iter().map(|e| vals(e).chars().count() + 2).max().unwrap_or(0).min(70);
    let el: Vec<String> = prog.enums.iter().map(|e| format!("{}{}{}", pad(&e.name, 18), pad(&vals(e), vw), at(prog, e.file, e.line))).collect();
    s.push_str(&list_block("Enums", &el));
    let ul: Vec<String> = prog
        .uis
        .iter()
        .map(|u| {
            let extra = match (&u.route, u.kind.as_str()) {
                (Some(r), _) => r.clone(),
                (None, k) => k.to_string(),
            };
            format!("{}{}{}", pad(&u.name, 18), pad(&extra, 20), at(prog, u.file, u.line))
        })
        .collect();
    s.push_str(&list_block("Screens and parts", &ul));
    let mut jl: Vec<String> = Vec::new();
    let mut jobs: Vec<&ast::Job> = prog.jobs.values().collect();
    jobs.sort_by_key(|j| (j.file, j.line));
    for j in jobs {
        jl.push(format!("{}{}", pad(&format!("job {}({})", j.name, params_text(&j.params)), 46), at(prog, j.file, j.line)));
    }
    for e in &prog.everys {
        jl.push(format!("{}{}", pad(&every_text(&e.spec), 46), at(prog, e.file, e.line)));
    }
    s.push_str(&list_block("Background work", &jl));
    let mut helpers: Vec<(String, Vec<String>)> = Vec::new();
    let mut names: Vec<(&String, &String)> = prog.extern_runs.iter().collect();
    names.sort();
    for (f, cmd) in names {
        match helpers.iter_mut().find(|h| &h.0 == cmd) {
            Some(h) => h.1.push(f.clone()),
            None => helpers.push((cmd.clone(), vec![f.clone()])),
        }
    }
    let hl: Vec<String> = helpers.iter().map(|(c, fs)| format!("{}: {}", c, fs.join(", "))).collect();
    s.push_str(&list_block("Helper programs", &hl));
    for a in &prog.admin_defs {
        let n = a.resources.iter().filter(|r| !r.id.contains('.')).count();
        s.push_str(&format!("Admin panel: {} with {} resources ({})\n", a.base, n, prog.files.get(a.file).map(|s| s.as_str()).unwrap_or("?")));
    }
    if !prog.tests.is_empty() {
        let mut files: Vec<&str> = prog.tests.iter().filter_map(|t| prog.files.get(t.file).map(|s| s.as_str())).collect();
        files.dedup();
        s.push_str(&format!("Tests: {} in {}\n", prog.tests.len(), files.join(", ")));
    }
    s.push_str("\nx show <name> shows one of them: a model, enum, fn, endpoint path, screen or job.\n");
    s
}

fn field_kind_text(f: &ast::Field) -> &'static str {
    match &f.kind {
        Kind::Scalar(Sc::Password) => "password",
        Kind::BelongsTo(_) => "belongs to",
        Kind::HasMany(..) => "has many",
        Kind::Link(..) => "linked many to many",
        _ => "",
    }
}

fn show_model(prog: &Program, all: &[Unit], m: &ast::Model) -> String {
    let mut s = format!("model {}{}  {}\n", m.name, if m.ext { " (extern)" } else { "" }, at(prog, m.file, m.line));
    let src = prog.sources[m.file].1.lines().collect::<Vec<_>>();
    let last = block_end(&src, m.line as usize);
    if m.ext {
        s.push_str("Its data lives outside this program.\n");
    } else {
        let mut facts = vec![format!("table {}", m.table)];
        if m.soft {
            facts.push("deleting keeps the row (soft)".into());
        }
        if let Some(o) = &m.owner {
            facts.push(format!("path params find only the signed-in {}'s rows", o));
        }
        s.push_str(&format!("{}\n", facts.join("; ")));
    }
    s.push('\n');
    s.push_str(&source_lines(prog, m.file, m.line as usize, last));
    if !m.ext {
        let mut auto = vec![if m.ulid { "id (ULID text)".to_string() } else { "id".to_string() }, "created_at".into(), "updated_at".into()];
        if m.soft {
            auto.push("deleted_at".into());
        }
        for f in &m.fields {
            if matches!(f.kind, Kind::BelongsTo(_) | Kind::Extern(_)) {
                auto.push(format!("{}_id", f.name));
            }
        }
        s.push_str(&format!("\nAdded by X: {}\n", auto.join(", ")));
    }
    let rels: Vec<String> = m.fields.iter().filter(|f| !field_kind_text(f).is_empty()).map(|f| format!("{} — {} {}", f.name, field_kind_text(f), type_text(&f.ty).trim_matches(|c| c == '[' || c == ']'))).collect();
    let mut pointing = Vec::new();
    for o in &prog.models {
        for f in &o.fields {
            if let Kind::BelongsTo(t) = &f.kind {
                if t == &m.name && o.name != m.name {
                    pointing.push(format!("{}.{} ({})", o.name, f.name, at(prog, f.file, f.line)));
                }
            }
        }
    }
    s.push('\n');
    s.push_str(&list_block("Relations", &rels));
    s.push_str(&list_block("Rows of other models that point here", &pointing));
    let mut outs: Vec<String> = m.outs.keys().map(|o| if o.is_empty() { "out (default)".to_string() } else { format!("out {}", o) }).collect();
    outs.sort();
    if !outs.is_empty() {
        s.push_str(&format!("Reply shapes: {}\n", outs.join(", ")));
    }
    let uses = used_in(prog, all, &m.name, Some((m.file, m.line as usize)));
    s.push_str(&list_block("Used in", &uses));
    s
}

fn show_unit(prog: &Program, all: &[Unit], kind: &str, name: &str, file: usize, line: u32, extra: &str) -> String {
    let src = prog.sources[file].1.lines().collect::<Vec<_>>();
    let last = block_end(&src, line as usize);
    let mut s = format!("{} {}  {}\n", kind, name, at(prog, file, line));
    if !extra.is_empty() {
        s.push_str(extra);
        s.push('\n');
    }
    s.push('\n');
    s.push_str(&source_lines(prog, file, line as usize, last));
    let word = name.rsplit('.').next().unwrap_or(name);
    let uses = used_in(prog, all, word, Some((file, line as usize)));
    if !uses.is_empty() {
        s.push('\n');
        s.push_str(&list_block("Used in", &uses));
    }
    s
}

fn endpoint_matches(e: &ast::Endpoint, q: &str) -> bool {
    let q = q.trim();
    let path = e.path();
    let (method, p) = match q.split_once(' ') {
        Some((m, p)) if ["get", "post", "put", "patch", "delete"].contains(&m.to_lowercase().as_str()) => (Some(m.to_lowercase()), p.trim()),
        _ => (None, q),
    };
    if method.as_deref().map_or(false, |m| m != e.method.to_lowercase()) {
        return false;
    }
    let p = p.trim_start_matches('/');
    let full = path.trim_start_matches('/');
    let segs = e.segs.join("/");
    full == p || segs == p || full.ends_with(&format!("/{}", p))
}

pub fn show(prog: &Program, name: &str) -> Result<String, String> {
    let all = units(prog);
    if let Some(m) = prog.models.iter().find(|m| m.name == name) {
        return Ok(show_model(prog, &all, m));
    }
    if let Some((mn, fname)) = name.split_once('.') {
        if let Some(m) = prog.models.iter().find(|m| m.name == mn) {
            if let Some(f) = m.fns.get(fname) {
                let sig = format!("{}({}) {}", f.name, params_text(&f.params), type_text(&f.ret));
                return Ok(show_unit(prog, &all, "fn", &format!("{}.{}", mn, fname), f.file, f.line, &format!("on {}: {}", mn, sig.trim_end())));
            }
            if let Some(f) = m.field(fname) {
                return Ok(show_unit(prog, &all, "field", name, f.file, f.line, &format!("on {}", mn)));
            }
            if m.computed(fname).is_some() {
                // computed fields keep no line: find it in the model's block
                let src: Vec<&str> = prog.sources[m.file].1.lines().collect();
                let end = block_end(&src, m.line as usize);
                for i in m.line as usize..end {
                    let t = src[i].trim_start();
                    if t.starts_with(&format!("{} =", fname)) || t.starts_with(&format!("{}=", fname)) {
                        return Ok(show_unit(prog, &all, "computed field", name, m.file, i as u32 + 1, &format!("on {}; worked out when read, and usable in queries", mn)));
                    }
                }
            }
        }
    }
    if let Some(e) = prog.enums.iter().find(|e| e.name == name) {
        let vals: Vec<String> = e.values.iter().map(|v| v.name.clone()).collect();
        return Ok(show_unit(prog, &all, "enum", name, e.file, e.line, &format!("values: {}", vals.join(", "))));
    }
    if let Some(f) = prog.fns.get(name) {
        let sig = format!("{}({}) {}", f.name, params_text(&f.params), type_text(&f.ret));
        return Ok(show_unit(prog, &all, "fn", name, f.file, f.line, sig.trim_end()));
    }
    if let Some(f) = prog.xfns.get(name) {
        let how = match prog.extern_runs.get(name) {
            Some(c) => format!("runs in the helper program `{}`", c),
            None => "defined outside this program".into(),
        };
        return Ok(show_unit(prog, &all, "extern fn", name, f.file, f.line, &how));
    }
    if let Some(j) = prog.jobs.get(name) {
        return Ok(show_unit(prog, &all, "job", name, j.file, j.line, &format!("tries {}", j.tries)));
    }
    if let Some(u) = prog.uis.iter().find(|u| u.name == name) {
        let extra = match &u.route {
            Some(r) => format!("route {}", r),
            None => String::new(),
        };
        return Ok(show_unit(prog, &all, &u.kind, name, u.file, u.line, &extra));
    }
    if prog.types.contains_key(name) {
        if let Some(u) = all.iter().find(|u| u.title == format!("type {}", name)) {
            return Ok(show_unit(prog, &all, "type", name, u.file, u.first as u32, ""));
        }
    }
    if let Some(t) = prog.tests.iter().find(|t| t.name == name) {
        return Ok(show_unit(prog, &all, "test", &format!("\"{}\"", name), t.file, t.line, ""));
    }
    let eps: Vec<&ast::Endpoint> = prog.endpoints.iter().filter(|e| !e.ext && endpoint_matches(e, name)).collect();
    if !eps.is_empty() {
        let mut s = String::new();
        for (i, e) in eps.iter().enumerate() {
            if i > 0 {
                s.push_str("\n────────\n\n");
            }
            let who = if e.public {
                "anyone can call it"
            } else if e.admin {
                "only admins"
            } else {
                "only signed-in users"
            };
            let mut extra = who.to_string();
            if let Some(r) = &e.rate {
                extra.push_str(&format!("; rate limit {}", r));
            }
            if !e.params.is_empty() {
                extra.push_str(&format!("\nparams: {}", params_text(&e.params)));
            }
            s.push_str(&show_unit(prog, &all, &e.method.to_uppercase(), &e.path(), e.file, e.line, &extra));
        }
        return Ok(s);
    }
    // not found: suggest close names
    let mut names: Vec<String> = Vec::new();
    names.extend(prog.models.iter().map(|m| m.name.clone()));
    names.extend(prog.enums.iter().map(|e| e.name.clone()));
    names.extend(prog.fns.keys().cloned());
    names.extend(prog.jobs.keys().cloned());
    names.extend(prog.uis.iter().map(|u| u.name.clone()));
    let lower = name.to_lowercase();
    let mut close: Vec<&String> = names.iter().filter(|n| n.to_lowercase().contains(&lower) || lower.contains(&n.to_lowercase())).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    if let Some(hint) = crate::program::near(name, &refs) {
        return Err(format!("nothing named '{}'; {}", name, hint));
    }
    close.sort();
    close.dedup();
    if close.is_empty() {
        Err(format!("nothing named '{}' (x show lists everything)", name))
    } else {
        Err(format!("nothing named '{}'; did you mean {}?", name, close.iter().take(5).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")))
    }
}
