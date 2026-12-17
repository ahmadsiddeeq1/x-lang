//! `x add <target> [folder]`: adds a target to an app, with what it needs to start: an admin rule
//! and an admin block for every model for `admin`, a first screen for the app targets. The result
//! must pass `x check` as well as the app did before, or nothing changes.

use crate::ast::{Expr, Field, Kind, Lit, Model, Sc};
use crate::program::Program;
use std::path::{Path, PathBuf};

pub const TARGETS: &[&str] = &["api", "web", "android", "ios", "windows", "macos", "linux", "admin"];
const UI: &[&str] = &["web", "android", "ios", "windows", "macos", "linux"];

enum Edit {
    /// Words at the end of a line.
    Append { file: String, line: usize, text: String },
    /// New lines after a line.
    After { file: String, line: usize, text: String },
    /// A new file.
    New { file: String, text: String },
}

/// `BookChunk` → `Book chunk`, `FAQItem` → `FAQ item`.
pub fn humanize(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for i in 0..c.len() {
        let ch = c[i];
        if ch == '_' {
            out.push(' ');
            continue;
        }
        let next_lower = i + 1 < c.len() && c[i + 1].is_lowercase();
        if i > 0 && ch.is_uppercase() && (c[i - 1].is_lowercase() || (c[i - 1].is_uppercase() && next_lower)) {
            out.push(' ');
            if next_lower {
                out.extend(ch.to_lowercase());
            } else {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn plural(s: &str) -> String {
    let l = s.to_lowercase();
    if l.ends_with('y') && !["ay", "ey", "iy", "oy", "uy"].iter().any(|e| l.ends_with(e)) {
        format!("{}ies", &s[..s.len() - 1])
    } else if ["s", "x", "z", "ch", "sh"].iter().any(|e| l.ends_with(e)) {
        format!("{}es", s)
    } else {
        format!("{}s", s)
    }
}

fn is_text(f: &Field) -> bool {
    matches!(f.kind, Kind::Scalar(Sc::Text))
}

/// The most characters a text field takes, when its limit is a number.
fn max_len(f: &Field) -> Option<i64> {
    match &f.hi {
        Some(Expr::Lit(Lit::Int(n), _)) => Some(*n),
        _ => None,
    }
}

fn title_field(m: &Model) -> Option<&Field> {
    m.fields.iter().find(|f| (f.name == "name" || f.name == "title") && is_text(f))
}

fn table_lines(prog: &Program, m: &Model, title: Option<&Field>) -> Vec<String> {
    let mut cols: Vec<String> = Vec::new();
    if let Some(img) = m.fields.iter().find(|f| matches!(f.kind, Kind::Scalar(Sc::Image))) {
        cols.push(format!("{} circular", img.name));
    }
    if let Some(t) = title {
        cols.push(format!("{} search sort", t.name));
    }
    let mut texts = 0;
    for f in &m.fields {
        if cols.len() >= 6 {
            break;
        }
        if title.map_or(false, |t| t.name == f.name) {
            continue;
        }
        let line = match &f.kind {
            Kind::Scalar(Sc::Email) | Kind::Scalar(Sc::Phone) => format!("{} search", f.name),
            Kind::Enum(_) => format!("{} badge", f.name),
            Kind::Scalar(Sc::Bool) => format!("{} toggle", f.name),
            Kind::BelongsTo(t) => match prog.model(t).and_then(title_field) {
                Some(tf) => format!("{}.{}", f.name, tf.name),
                None => continue,
            },
            Kind::Scalar(Sc::Int | Sc::Num | Sc::Date | Sc::Time) => f.name.clone(),
            Kind::Scalar(Sc::Text) if texts < 1 && max_len(f).map_or(false, |n| n <= 200) => {
                texts += 1;
                f.name.clone()
            }
            _ => continue,
        };
        cols.push(line);
    }
    if cols.len() < 6 {
        cols.push("created_at since".into());
    }
    cols
}

fn form_lines(prog: &Program, m: &Model) -> Vec<String> {
    m.fields
        .iter()
        .filter_map(|f| match &f.kind {
            Kind::Scalar(Sc::Json) | Kind::List(_) | Kind::Record(_) | Kind::Map | Kind::FnT | Kind::Extern(_) | Kind::ExternMany(_) | Kind::HasMany(..) | Kind::Unknown => None,
            // a list of choices only helps when they have names
            Kind::Link(t, _) => prog.model(t).and_then(title_field).map(|_| format!("{} multiple", f.name)),
            Kind::Scalar(Sc::Text) if max_len(f).map_or(true, |n| n > 300) => Some(format!("{} rows 4", f.name)),
            _ => Some(f.name.clone()),
        })
        .collect()
}

fn group_title(file: &str) -> String {
    let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if ["app", "main", "models", "model", "data", "schema", "db", "database"].contains(&stem.as_str()) {
        return "Data".into();
    }
    let words = stem.replace(['_', '-'], " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "Data".into(),
    }
}

/// An `admin` block with a resource for every model. `added` is a bool field `x add` is adding
/// to a model at the same time: (model, field).
pub fn admin_block(prog: &Program, added: Option<(&str, &str)>) -> (String, usize) {
    let mut groups: Vec<(String, Vec<&Model>)> = Vec::new();
    let mut models: Vec<&Model> = prog.models.iter().filter(|m| !m.ext && !m.fields.is_empty()).collect();
    models.sort_by_key(|m| (m.file, m.line));
    for m in &models {
        let g = group_title(prog.files.get(m.file).map(|s| s.as_str()).unwrap_or(""));
        match groups.iter_mut().find(|x| x.0 == g) {
            Some(x) => x.1.push(m),
            None => groups.push((g, vec![m])),
        }
    }
    let mut s = String::from("admin /admin\n");
    for (g, ms) in &groups {
        s.push_str(&format!("  group \"{}\"\n", g));
        for m in ms {
            let one = humanize(&m.name);
            let title = title_field(m);
            let fallback = if title.is_none() { m.fields.iter().find(|f| is_text(f) && max_len(f).map_or(false, |n| (20..=200).contains(&n))) } else { None };
            s.push_str(&format!("    {} \"{}\" \"{}\"", m.name, one, plural(&one)));
            if let Some(f) = fallback {
                s.push_str(&format!(" title {}", f.name));
            }
            s.push('\n');
            let extra = added.filter(|a| a.0 == m.name).map(|a| a.1);
            s.push_str("      table\n");
            let mut cols = table_lines(prog, m, title.or(fallback));
            if let Some(f) = extra {
                let at = cols.iter().position(|c| c.starts_with("created_at")).unwrap_or(cols.len());
                cols.insert(at, format!("{} toggle", f));
            }
            for c in cols {
                s.push_str(&format!("        {}\n", c));
            }
            let mut form = form_lines(prog, m);
            if let Some(f) = extra {
                form.push(f.to_string());
            }
            if !form.is_empty() {
                s.push_str("      form\n");
                for f in form {
                    s.push_str(&format!("        {}\n", f));
                }
            }
            let mut filters: Vec<&str> =
                m.fields.iter().filter(|f| matches!(f.kind, Kind::Enum(_) | Kind::Scalar(Sc::Bool) | Kind::BelongsTo(_))).take(4).map(|f| f.name.as_str()).collect();
            if let Some(f) = extra {
                if filters.len() < 4 {
                    filters.push(f);
                }
            }
            if !filters.is_empty() {
                s.push_str(&format!("      filters {}\n", filters.join(" ")));
            }
            s.push_str("      delete\n");
        }
    }
    (s, models.len())
}

fn screen_source(prog: &Program) -> String {
    format!(
        "screen Home route \"/\"\n  col pad 24 gap 12 safe\n    text \"{}\" bold 24\n    text \"This screen is in src/screens.x.\"\n",
        prog.app.name.replace('"', "")
    )
}

/// A file name in `dir` that isn't taken, like `admin.x` or `admin_2.x`.
fn free_name(root: &Path, dir: &str, stem: &str) -> String {
    for i in 1..100 {
        let name = if i == 1 { format!("{}.x", stem) } else { format!("{}_{}.x", stem, i) };
        let rel = if dir.is_empty() { name } else { format!("{}/{}", dir, name) };
        if !root.join(&rel).exists() {
            return rel;
        }
    }
    format!("{}/{}_new.x", dir, stem)
}

fn read_lines(path: &Path) -> Result<(Vec<String>, bool, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let crlf = text.contains("\r\n");
    let lines = text.lines().map(|l| l.to_string()).collect();
    Ok((lines, crlf, text))
}

/// Applies the edits and returns what each file held before (None: it is new).
fn apply(root: &Path, edits: &[Edit]) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    let mut before: Vec<(PathBuf, Option<String>)> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for e in edits {
        let f = match e {
            Edit::Append { file, .. } | Edit::After { file, .. } => file,
            Edit::New { .. } => continue,
        };
        if !files.contains(f) {
            files.push(f.clone());
        }
    }
    for f in &files {
        let path = root.join(f);
        let (mut lines, crlf, orig) = read_lines(&path)?;
        // from the bottom up, so line numbers stay right
        let mut mine: Vec<&Edit> = edits
            .iter()
            .filter(|e| matches!(e, Edit::Append { file, .. } | Edit::After { file, .. } if file == f))
            .collect();
        mine.sort_by_key(|e| match e {
            Edit::Append { line, .. } => (std::cmp::Reverse(*line), 1),
            Edit::After { line, .. } => (std::cmp::Reverse(*line), 0),
            Edit::New { .. } => (std::cmp::Reverse(0), 0),
        });
        for e in mine {
            match e {
                Edit::Append { line, text, .. } => {
                    if let Some(l) = lines.get_mut(line - 1) {
                        match l.find(" #") {
                            Some(p) => l.insert_str(p, text),
                            None => l.push_str(text),
                        }
                    }
                }
                Edit::After { line, text, .. } => {
                    let at = (*line).min(lines.len());
                    for (k, t) in text.lines().enumerate() {
                        lines.insert(at + k, t.to_string());
                    }
                }
                Edit::New { .. } => {}
            }
        }
        let nl = if crlf { "\r\n" } else { "\n" };
        let mut out = lines.join(nl);
        out.push_str(nl);
        std::fs::write(&path, out).map_err(|e| format!("{}: {}", path.display(), e))?;
        before.push((path, Some(orig)));
    }
    for e in edits {
        if let Edit::New { file, text } = e {
            let path = root.join(file);
            if let Some(p) = path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::write(&path, text).map_err(|e| format!("{}: {}", path.display(), e))?;
            before.push((path, None));
        }
    }
    Ok(before)
}

fn undo(before: &[(PathBuf, Option<String>)]) {
    for (p, t) in before {
        match t {
            Some(t) => {
                let _ = std::fs::write(p, t);
            }
            None => {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn next_steps(target: &str, prog: &Program, admin_file: Option<&str>) -> String {
    let port = std::env::var("PORT").ok().unwrap_or_else(|| "8080".into());
    match target {
        "admin" => {
            let login = prog.auth.as_ref().and_then(|a| a.login.iter().find(|l| *l == "email" || *l == "phone").cloned()).unwrap_or_else(|| "email".into());
            let mut s = format!(
                "Next:\n  {:<20}make someone an admin (a new user gets a printed password)\n  {:<20}then open http://localhost:{}/admin\n",
                format!("x admin <{}>", login),
                "x run",
                port
            );
            if let Some(f) = admin_file {
                s.push_str(&format!("The panel shows every model with sensible columns, a form, filters and delete. Shape it in {}: x docs admin.\n", f));
                if !prog.app.locale.starts_with("en") {
                    s.push_str(&format!("Its group and resource names are in English; translate them there (the app's locale is {}).\n", prog.app.locale));
                }
            }
            s
        }
        "web" => format!("Next:\n  {:<20}then open http://localhost:{}\n  {:<20}the web app's files in dist/web\n", "x run", port, "x build web"),
        "api" => format!("Next:\n  {:<20}serves the API\n", "x run"),
        t => format!(
            "x can't build the {} app yet: the target is recorded, and x check checks the screens for it.\n",
            match t {
                "android" => "Android",
                "ios" => "iOS",
                "windows" => "Windows",
                "macos" => "macOS",
                _ => "Linux",
            }
        ),
    }
}

/// Adds `target` to the app in `dir`; prints what changed and what to do next.
pub fn run(target: &str, dir: &str) -> Result<(), String> {
    if !TARGETS.contains(&target) {
        let hint = crate::program::near(target, TARGETS).map(|h| format!(" ({})", h)).unwrap_or_default();
        return Err(format!("unknown target '{}'{}; targets: {}", target, hint, TARGETS.join(" ")));
    }
    let (root, sources) = crate::find_sources(dir)?;
    let (prog, diags) = crate::load_all(sources);
    let errors: Vec<&crate::lexer::Diag> = diags.iter().filter(|d| d.code.starts_with('E')).collect();
    if !errors.is_empty() {
        let mut s = String::from("the app has problems; fix them first:\n");
        for d in errors.iter().take(10) {
            s.push_str(&format!("  {}:{}: {} {}\n", d.file, d.line, d.code, d.msg));
        }
        return Err(s.trim_end().to_string());
    }
    let app = prog.app_node.as_ref().ok_or("the app has no app block")?;
    let app_file = prog.files[app.file].clone();
    let src_dir = Path::new(&prog.files[0]).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
    let has_target = prog.app.targets.iter().any(|t| t == target);
    let mut edits: Vec<Edit> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    let mut admin_file: Option<String> = None;

    if !has_target {
        match app.kids.iter().find(|k| k.toks.first().map_or(false, |t| t.v == "targets")) {
            Some(k) => edits.push(Edit::Append { file: app_file.clone(), line: k.line as usize, text: format!(" {}", target) }),
            None => {
                let words = if target == "api" { "api".to_string() } else { format!("api {}", target) };
                edits.push(Edit::After { file: app_file.clone(), line: app.line as usize, text: format!("  targets {}", words) });
            }
        }
        done.push(format!("added {} to targets in {}", target, app_file));
    }

    if target == "admin" {
        let auth = prog.auth.as_ref().ok_or("the admin panel needs sign-in: add an auth block first (x docs auth)")?;
        let um = prog.model(&auth.user).ok_or_else(|| format!("the auth user model {} is missing", auth.user))?;
        let mut added: Option<(String, &str)> = None;
        if auth.admin.is_none() {
            let auth_node = prog.auth_node.as_ref().ok_or("the app has no auth block")?;
            let auth_file = prog.files[auth_node.file].clone();
            let role_admin = um.fields.iter().any(|f| f.name == "role" && matches!(&f.kind, Kind::Enum(e) if prog.enum_def(e).map_or(false, |d| d.has("admin"))));
            let rule = if role_admin {
                "role == admin"
            } else {
                if !um.fields.iter().any(|f| f.name == "is_admin" && matches!(f.kind, Kind::Scalar(Sc::Bool))) {
                    let mf = prog.files[um.file].clone();
                    edits.push(Edit::After { file: mf.clone(), line: um.line as usize, text: "  is_admin bool = false".into() });
                    done.push(format!("added is_admin bool = false to {} in {}", um.name, mf));
                    added = Some((um.name.clone(), "is_admin"));
                }
                "is_admin"
            };
            let text = &prog.sources[auth_node.file].1;
            let lines: Vec<&str> = text.lines().collect();
            let end = crate::show::block_end(&lines, auth_node.line as usize);
            edits.push(Edit::After { file: auth_file.clone(), line: end, text: format!("  admin {}", rule) });
            done.push(format!("added `admin {}` to the auth block in {}: who may sign in to the panel", rule, auth_file));
        }
        if prog.admins.is_empty() {
            let (block, n) = admin_block(prog, added.as_ref().map(|(m, f)| (m.as_str(), *f)));
            let file = free_name(&root, &src_dir, "admin");
            edits.push(Edit::New { file: file.clone(), text: block });
            done.push(format!("wrote {}: the panel at /admin, with {} resources", file, n));
            admin_file = Some(file);
        }
    }

    if UI.contains(&target) && !prog.uis.iter().any(|u| u.kind == "screen") {
        let file = free_name(&root, &src_dir, "screens");
        edits.push(Edit::New { file: file.clone(), text: screen_source(prog) });
        done.push(format!("wrote {}: a first screen", file));
    }

    if edits.is_empty() {
        println!("{} is already a target of {}", target, prog.app.name);
        return Ok(());
    }
    let key = |d: &crate::lexer::Diag| (d.file.clone(), d.code, d.msg.clone());
    let mut old: Vec<(String, &str, String)> = diags.iter().map(key).collect();
    let before = apply(&root, &edits)?;
    // the app must pass its checks as well as before
    let check = crate::find_sources(&root.to_string_lossy()).map(|(_, s)| crate::load_all(s).1);
    let new: Vec<crate::lexer::Diag> = match check {
        Ok(ds) => ds
            .into_iter()
            .filter(|d| {
                let k = key(d);
                match old.iter().position(|o| *o == k) {
                    Some(i) => {
                        old.remove(i);
                        false
                    }
                    None => true,
                }
            })
            .collect(),
        Err(e) => {
            undo(&before);
            return Err(e);
        }
    };
    if !new.is_empty() {
        undo(&before);
        let mut s = String::from("x add made code that doesn't pass x check, which is a bug in x; nothing changed:\n");
        for d in &new {
            s.push_str(&format!("  {}:{}: {} {}\n", d.file, d.line, d.code, d.msg));
        }
        return Err(s.trim_end().to_string());
    }
    for d in &done {
        println!("{}", d);
    }
    print!("{}", next_steps(target, prog, admin_file.as_deref()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{humanize, plural};

    #[test]
    fn names() {
        assert_eq!(humanize("BookChunk"), "Book chunk");
        assert_eq!(humanize("FAQItem"), "FAQ item");
        assert_eq!(humanize("User"), "User");
        assert_eq!(plural("Category"), "Categories");
        assert_eq!(plural("Day"), "Days");
        assert_eq!(plural("Branch"), "Branches");
        assert_eq!(plural("Book chunk"), "Book chunks");
    }
}
