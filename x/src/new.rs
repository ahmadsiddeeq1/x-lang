// x new: a new app folder, set up for an AI agent: CLAUDE.md, a hook that runs `x check` after each edit,
// and `x mcp`. A person in a terminal gets a few questions; an AI or a script passes flags and is never asked.

use serde_json::json;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

const TARGETS: &[&str] = &["api", "web", "android", "ios", "windows", "macos", "linux", "admin"];
const UI_TARGETS: &[&str] = &["web", "android", "ios", "windows", "macos", "linux"];
const AUTHS: &[&str] = &["email", "phone", "none"];
const DBS: &[&str] = &["sqlite", "postgres", "mysql"];

#[derive(Default, Debug, Clone)]
pub struct Choices {
    pub folder: Option<String>,
    pub targets: Option<Vec<String>>,
    pub auth: Option<String>,
    pub db: Option<String>,
    pub region: Option<String>,
    /// `-n`: don't ask; take the defaults for what isn't given.
    pub defaults: bool,
}

/// The choices once every one is made.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub targets: Vec<String>,
    pub auth: String,
    pub db: String,
    pub region: String,
}

fn list(v: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = vec!["api".into()];
    for t in v.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()) {
        let t = t.to_lowercase();
        let add: Vec<&str> = match t.as_str() {
            "desktop" => vec!["windows", "macos", "linux"],
            "mobile" => vec!["android", "ios"],
            x if TARGETS.contains(&x) => vec![TARGETS.iter().find(|y| **y == x).copied().unwrap()],
            _ => return Err(format!("unknown target '{}' (targets: {})", t, TARGETS.join(" "))),
        };
        for a in add {
            if !out.iter().any(|o| o == a) {
                out.push(a.to_string());
            }
        }
    }
    // in the order of the guide
    out.sort_by_key(|t| TARGETS.iter().position(|x| x == t));
    Ok(out)
}

fn one_of(what: &str, v: &str, options: &[&str]) -> Result<String, String> {
    let v = v.trim().to_lowercase();
    if options.contains(&v.as_str()) {
        Ok(v)
    } else {
        Err(format!("unknown {} '{}' ({})", what, v, options.join(" ")))
    }
}

fn region(v: &str) -> Result<String, String> {
    let v = v.trim().to_uppercase();
    if crate::phone::region_codes().contains(&v.as_str()) {
        Ok(v)
    } else {
        Err(format!("unknown region '{}' (regions: {})", v, crate::phone::region_codes().join(" ")))
    }
}

pub fn parse(args: &[String]) -> Result<Choices, String> {
    let mut c = Choices::default();
    let mut admin = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let value = || args.get(i + 1).filter(|v| !v.starts_with('-')).cloned().ok_or_else(|| format!("{} needs a value", a));
        match a {
            "--targets" => c.targets = Some(list(&value()?)?),
            "--auth" => c.auth = Some(one_of("sign-in", &value()?, AUTHS)?),
            "--db" => c.db = Some(one_of("db", &value()?, DBS)?),
            "--region" => c.region = Some(region(&value()?)?),
            "--extras" => {
                for e in value()?.split(',').map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty()) {
                    match e.as_str() {
                        "admin" => admin = true,
                        "payments" | "push" => return Err(format!("--extras {} isn't available yet (available: admin)", e)),
                        _ => return Err(format!("unknown extra '{}' (extras: admin)", e)),
                    }
                }
            }
            "-n" => {
                c.defaults = true;
                i += 1;
                continue;
            }
            _ if a.starts_with('-') => return Err(format!("unknown option '{}' (options: --targets --auth --db --region --extras -n)", a)),
            _ => {
                if c.folder.is_some() {
                    return Err(format!("one app at a time: '{}' and '{}'", c.folder.as_deref().unwrap_or(""), a));
                }
                c.folder = Some(a.to_string());
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    if admin {
        let mut t = c.targets.take().unwrap_or_else(|| vec!["api".into()]);
        if !t.iter().any(|x| x == "admin") {
            t.push("admin".into());
        }
        c.targets = Some(t);
    }
    Ok(c)
}

/// Fills in what the flags left out: from the defaults with -n, else an error that lists the options.
pub fn decide(c: &Choices) -> Result<Plan, String> {
    let mut missing = Vec::new();
    if c.targets.is_none() && !c.defaults {
        missing.push(format!("--targets ({})", TARGETS.join(",")));
    }
    if c.auth.is_none() && !c.defaults {
        missing.push("--auth (email|phone|none)".to_string());
    }
    let auth = c.auth.clone().unwrap_or_else(|| "email".into());
    if auth == "phone" && c.region.is_none() {
        missing.push(format!("--region for phone numbers ({})", crate::phone::region_codes().join("|")));
    }
    if !missing.is_empty() {
        return Err(format!("say {}{}", missing.join(" and "), if c.defaults { "" } else { ", or -n for an api with email sign-in" }));
    }
    let plan = Plan {
        targets: c.targets.clone().unwrap_or_else(|| vec!["api".into()]),
        auth,
        db: c.db.clone().unwrap_or_else(|| "sqlite".into()),
        region: c.region.clone().unwrap_or_default(),
    };
    if plan.auth == "none" && plan.targets.iter().any(|t| t == "admin") {
        return Err("the admin panel needs sign-in: use --auth email or --auth phone".into());
    }
    Ok(plan)
}

/// Asks a person for what the flags left out.
pub fn ask(c: &mut Choices, input: &mut dyn BufRead, out: &mut dyn Write, here: &str) -> Result<(), String> {
    fn q(input: &mut dyn BufRead, out: &mut dyn Write, prompt: &str, default: &str) -> Result<String, String> {
        let _ = write!(out, "{} [{}]: ", prompt, default);
        let _ = out.flush();
        let mut line = String::new();
        let n = input.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("stopped".into());
        }
        let line = line.trim();
        Ok(if line.is_empty() { default.to_string() } else { line.to_string() })
    }
    fn until<T>(
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        prompt: &str,
        default: &str,
        check: impl Fn(&str) -> Result<T, String>,
    ) -> Result<T, String> {
        loop {
            let a = q(input, out, prompt, default)?;
            match check(&a) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    let _ = writeln!(out, "  {}", e);
                }
            }
        }
    }
    if c.folder.is_none() {
        let a = q(input, out, "Name (a new folder; empty for this folder)", here)?;
        if a != here {
            c.folder = Some(a);
        }
    }
    if c.targets.is_none() {
        c.targets = Some(until(input, out, &format!("Targets ({})", TARGETS.join(" ")), "api", list)?);
    }
    if c.auth.is_none() {
        c.auth = Some(until(input, out, "Sign-in (email phone none)", "email", |v| one_of("sign-in", v, AUTHS))?);
    }
    if c.auth.as_deref() == Some("phone") && c.region.is_none() {
        let codes = crate::phone::region_codes().join(" ");
        c.region = Some(until(input, out, &format!("Region for phone numbers ({})", codes), "IQ", region)?);
    }
    if c.db.is_none() {
        c.db = Some(until(input, out, "Database (sqlite postgres mysql)", "sqlite", |v| one_of("db", v, DBS))?);
    }
    Ok(())
}

/// The command that gives the same app without questions.
pub fn command(folder: Option<&str>, p: &Plan) -> String {
    let mut s = String::from("x new");
    if let Some(f) = folder {
        s.push(' ');
        if f.contains(' ') {
            s.push_str(&format!("\"{}\"", f));
        } else {
            s.push_str(f);
        }
    }
    s.push_str(&format!(" --targets {} --auth {}", p.targets.join(","), p.auth));
    if p.auth == "phone" {
        s.push_str(&format!(" --region {}", p.region));
    }
    s.push_str(&format!(" --db {}", p.db));
    s
}

/// A name X accepts for the app: snake_case, starting with a letter.
pub fn app_name(folder: &Path) -> String {
    let raw = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut s = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            s.push(ch.to_ascii_lowercase());
        } else if !s.ends_with('_') {
            s.push('_');
        }
    }
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "app".into()
    } else if s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("app_{}", s)
    } else {
        s
    }
}

// ---------------------------------------------------------------- the files

pub fn app_source(app: &str, p: &Plan) -> String {
    let ui = p.targets.iter().any(|t| UI_TARGETS.contains(&t.as_str()));
    let admin = p.targets.iter().any(|t| t == "admin");
    let auth = p.auth != "none";
    let phone = p.auth == "phone";
    let field = if phone { "phone" } else { "email" };
    let mut s = format!("app {}\n  targets {}\n  db {}\n", app, p.targets.join(" "), p.db);
    if phone {
        s += &format!("  region {}\n", p.region);
    }
    if auth {
        s += "  rate auth 10/min\n";
    }
    s += "\n";
    if auth {
        s += &format!("auth\n  user User\n  login {} password\n  token 30d\n  active is_active\n", field);
        if admin {
            s += "  admin role == admin\n";
        }
        s += "\nmodel User\n  name text 2..80\n";
        s += if phone { "  phone phone mobile unique\n" } else { "  email email unique\n" };
        s += "  password password\n";
        if admin {
            s += "  role member|admin = member\n";
        }
        s += "  is_active bool = true\n  notes [Note]\n";
        s += if phone { "  out id name phone.local\n\n" } else { "  out id name email\n\n" };
        s += "model Note owner user\n  user User\n  text text 1..2000\n  out id text created_at\n\n";
    } else {
        s += "model Note\n  text text 1..2000\n  out id text created_at\n\n";
    }
    s += "api /api\n";
    if auth {
        let (reg, login, find) = if phone {
            ("phone phone mobile unique(User)", "phone text ..30", "User.find(phone: phone.as_phone)")
        } else {
            ("email email unique(User)", "email text ..255", "User.find(email: email)")
        };
        s += &format!("  post auth/register(name text 2..80, {}, password password 8.. confirmed, device_name text ..100) public rate auth\n", reg);
        s += &format!("    return login(User.create(name, {}, password), device_name) status 201\n", field);
        s += &format!("  post auth/login({}, password text ..255, device_name text ..100) public rate auth\n", login);
        s += &format!("    u = {}\n", find);
        s += "    check u?.password.matches(password) else fail invalid_credentials 401\n";
        s += "    check u.is_active else fail account_disabled 403\n";
        s += "    login(u, device_name)\n";
        s += "  post auth/logout\n    logout()\n";
        s += "  get me\n    me\n";
        s += "  get notes\n    me.notes.order(id desc).page\n";
        s += "  post notes(text text 1..2000)\n    return Note.create(user: me, text) status 201\n";
        s += "  delete notes/:note\n    note.delete\n    return null msg note_deleted\n";
    } else {
        s += "  get notes public\n    Note.order(id desc).page\n";
        s += "  post notes(text text 1..2000) public\n    return Note.create(text) status 201\n";
        s += "  delete notes/:note public\n    note.delete\n    return null msg note_deleted\n";
    }
    if admin {
        s += "\nadmin /admin\n  group \"Users\"\n    User \"User\" \"Users\"\n      table\n        name search sort\n";
        s += &format!("        {} search\n", field);
        s += "        role badge\n        is_active toggle\n      form\n        name\n";
        s += &format!("        {}\n", field);
        s += "        password\n        role\n        is_active\n      filters role is_active\n";
        s += "  group \"Notes\"\n    Note \"Note\" \"Notes\"\n      table\n        text wrap\n        user.name \"User\"\n        created_at since\n      delete\n";
    }
    if ui {
        s += "\nscreen Notes route \"/\"\n  state draft = \"\"\n  notes = paged get notes\n  fn add()\n";
        if auth {
            s += "    if need_login()\n      post notes(text: draft)\n      draft = \"\"\n      notes.refresh\n";
        } else {
            s += "    post notes(text: draft)\n    draft = \"\"\n    notes.refresh\n";
        }
        s += "  col safe\n    row pad 12 gap 8\n      input draft hint \"New note\" expand\n      button \"Add\" -> add()\n";
        if auth {
            s += "    button \"Sign in\" if not signed_in -> go \"/login\"\n";
        }
        s += "    list notes as n expand\n      empty note \"No notes yet\"\n      text n.text pad 12\n";
        if auth {
            let hint = if phone { "Phone number" } else { "Email" };
            s += &format!("\nscreen SignIn route \"/login\"\n  state {} = \"\"\n  state password password = \"\"\n", field);
            s += "  fn submit()\n    try\n";
            s += &format!("      post auth/login({}, password, device_name: \"app\")\n", field);
            s += "      back\n    catch e\n      error e\n";
            s += "  col pad 24 gap 12 safe\n    text \"Sign in\" bold 24\n";
            s += &format!("    input {} hint \"{}\"\n", field, hint);
            s += "    input password hint \"Password\"\n    button \"Sign in\" -> submit()\n    button \"Create an account\" -> go \"/register\"\n";
            s += &format!("\nscreen Register route \"/register\"\n  state name = \"\"\n  state {} = \"\"\n", field);
            s += "  state password password = \"\"\n  state password_confirmation password = \"\"\n  fn submit()\n    try\n";
            s += &format!("      post auth/register(name, {}, password, password_confirmation, device_name: \"app\")\n", field);
            s += "      back\n      back\n    catch e\n      error e\n";
            s += "  col pad 24 gap 12 safe\n    text \"Create an account\" bold 24\n    input name hint \"Name\"\n";
            s += &format!("    input {} hint \"{}\"\n", field, hint);
            s += "    input password hint \"Password\"\n    input password_confirmation hint \"Confirm password\"\n";
            s += "    button \"Create account\" -> submit()\n";
        }
    }
    s
}

pub fn tests_source(p: &Plan) -> String {
    if p.auth == "none" {
        return "test \"notes can be added, listed and deleted\"
  r = post notes(text: \"Buy bread\")
  expect r.status == 201
  r = get notes
  expect r.data.count == 1
  expect r.data[0].text == \"Buy bread\"
  r = delete notes/{r.data[0].id}
  expect r.success
  expect Note.count == 0
"
        .to_string();
    }
    let phone = p.auth == "phone";
    let field = if phone { "phone" } else { "email" };
    let (a, b) = if phone {
        (crate::phone::sample(&p.region, 0).unwrap_or_default(), crate::phone::sample(&p.region, 1).unwrap_or_default())
    } else {
        ("sara@example.com".to_string(), "omar@example.com".to_string())
    };
    format!(
        "fn sara() = User.create(name: \"Sara Ali\", {f}: \"{a}\", password: \"secret123\")

test \"register, then sign in\"
  r = post auth/register(name: \"Sara Ali\", {f}: \"{a}\", password: \"secret123\", password_confirmation: \"secret123\", device_name: \"test\")
  expect r.status == 201
  expect r.data.token != null
  r = post auth/login({f}: \"{a}\", password: \"secret123\", device_name: \"test\")
  expect r.data.user.name == \"Sara Ali\"
  r = post auth/login({f}: \"{a}\", password: \"wrong\", device_name: \"test\")
  expect r.code == invalid_credentials

test \"registration checks every field\"
  r = post auth/register(name: \"S\", {f}: \"x\", password: \"short\", password_confirmation: \"other\", device_name: \"test\")
  expect r.status == 422
  expect r.errors.name != null
  expect r.errors.{f} != null
  expect r.errors.password != null

test \"notes belong to their user\"
  me = sara()
  r = post notes(text: \"Buy bread\")
  expect r.status == 201
  r = get notes
  expect r.data.count == 1
  n = Note.first
  me = User.create(name: \"Omar\", {f}: \"{b}\", password: \"secret123\")
  r = delete notes/{{n.id}}
  expect r.status == 404
  expect Note.count == 1
",
        f = field,
        a = a,
        b = b
    )
}

pub fn claude_md(app: &str) -> String {
    format!(
        "# {}

This app is X. Read `x docs` first (`x docs api` prints one topic).

- Run `x check` after every edit and fix what it reports first. A hook also runs it after each edit to a `.x` file.
- `x test` runs the tests, `x run` serves the API (and the web app, when the app targets web) on port 8080 and reloads after each edit, and `x outline` lists names and signatures.
- The source is `src/*.x`, read as one program.
",
        app
    )
}

/// How the hook and `.mcp.json` start x: `x` when the x on PATH is this one, else this executable's path.
pub fn x_command() -> String {
    let exe = std::env::current_exe().ok();
    let name = if cfg!(windows) { "x.exe" } else { "x" };
    if let (Some(exe), Some(path)) = (&exe, std::env::var_os("PATH")) {
        let me = std::fs::canonicalize(exe).ok();
        for dir in std::env::split_paths(&path) {
            let cand = dir.join(name);
            if cand.is_file() && me.is_some() && std::fs::canonicalize(&cand).ok() == me {
                return "x".into();
            }
        }
    }
    exe.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "x".into())
}

pub fn settings_json(x: &str) -> String {
    let v = json!({
        "hooks": {
            "PostToolUse": [{
                "matcher": "Write|Edit|MultiEdit",
                "hooks": [{"type": "command", "command": x, "args": ["check", "--hook"]}]
            }]
        }
    });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

pub fn mcp_json(x: &str) -> String {
    let v = json!({"mcpServers": {"x": {"command": x, "args": ["mcp"]}}});
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

const GITIGNORE: &[&str] = &["*.db", "*.db-shm", "*.db-wal", "dist/"];

/// Runs `x new`; returns the app folder it wrote, and its name as given (None: the current folder).
pub fn run(args: &[String]) -> Result<(PathBuf, Option<String>), String> {
    let mut c = parse(args)?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let here = cwd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| ".".into());
    let asked = !c.defaults && std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if asked {
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        let mut out = std::io::stdout();
        ask(&mut c, &mut input, &mut out, &here)?;
    }
    let plan = decide(&c)?;
    let folder = match &c.folder {
        Some(f) => cwd.join(f),
        None => cwd.clone(),
    };
    let app = app_name(&folder);
    // never overwrite: x new only sets up a new app
    let src = folder.join("src");
    let mut taken = Vec::new();
    if src.is_dir() {
        let has_x = std::fs::read_dir(&src).map_err(|e| e.to_string())?.flatten().any(|e| e.path().extension().map_or(false, |x| x == "x"));
        if has_x {
            taken.push("src/*.x".to_string());
        }
    }
    for f in ["CLAUDE.md", ".mcp.json", ".claude/settings.json"] {
        if folder.join(f).exists() {
            taken.push(f.to_string());
        }
    }
    if !taken.is_empty() {
        return Err(format!("{} already has {}; x new only sets up a new app", folder.display(), taken.join(", ")));
    }
    let x = x_command();
    let write = |rel: &str, text: &str| -> Result<(), String> {
        let path = folder.join(rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {}", dir.display(), e))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("can't write {}: {}", path.display(), e))
    };
    write("src/app.x", &app_source(&app, &plan))?;
    write("src/tests.x", &tests_source(&plan))?;
    write("CLAUDE.md", &claude_md(&app))?;
    write(".claude/settings.json", &settings_json(&x))?;
    write(".mcp.json", &mcp_json(&x))?;
    let gi = folder.join(".gitignore");
    let old = std::fs::read_to_string(&gi).unwrap_or_default();
    let add: Vec<&str> = GITIGNORE.iter().copied().filter(|l| !old.lines().any(|o| o.trim() == *l)).collect();
    if !add.is_empty() {
        let mut text = old.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&add.join("\n"));
        text.push('\n');
        write(".gitignore", &text)?;
    }
    if asked {
        println!("same as: {}", command(c.folder.as_deref(), &plan));
    }
    Ok((folder, c.folder.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn flags() {
        let c = parse(&s(&["shop", "--targets", "web,mobile", "--auth", "email", "-n"])).unwrap();
        assert_eq!(c.folder.as_deref(), Some("shop"));
        assert_eq!(c.targets.clone().unwrap(), s(&["api", "web", "android", "ios"]));
        let p = decide(&c).unwrap();
        assert_eq!(p.db, "sqlite");
        let c = parse(&s(&["--extras", "admin", "--auth", "phone", "--region", "iq"])).unwrap();
        assert_eq!(c.targets.clone().unwrap(), s(&["api", "admin"]));
        assert_eq!(c.region.as_deref(), Some("IQ"));
        assert!(parse(&s(&["--extras", "payments"])).unwrap_err().contains("isn't available yet"));
        assert!(parse(&s(&["--targets", "webb"])).unwrap_err().contains("unknown target 'webb'"));
        assert!(parse(&s(&["--auth"])).unwrap_err().contains("needs a value"));
    }

    #[test]
    fn missing_choices_are_one_line() {
        let e = decide(&parse(&s(&["shop"])).unwrap()).unwrap_err();
        assert!(e.contains("--targets") && e.contains("--auth") && !e.contains('\n'), "{}", e);
        let e = decide(&parse(&s(&["--auth", "phone", "-n"])).unwrap()).unwrap_err();
        assert!(e.contains("--region"), "{}", e);
        let e = decide(&parse(&s(&["--auth", "none", "--targets", "api,admin"])).unwrap()).unwrap_err();
        assert!(e.contains("admin panel needs sign-in"), "{}", e);
        let p = decide(&parse(&s(&["-n"])).unwrap()).unwrap();
        assert_eq!(p, Plan { targets: s(&["api"]), auth: "email".into(), db: "sqlite".into(), region: String::new() });
    }

    #[test]
    fn wizard() {
        let mut c = parse(&s(&["--db", "mysql"])).unwrap();
        let mut input: &[u8] = b"shop\nweb, admin\nphon\nphone\nzz\nsa\n";
        let mut out = Vec::new();
        ask(&mut c, &mut input, &mut out, "here").unwrap();
        let p = decide(&c).unwrap();
        assert_eq!(c.folder.as_deref(), Some("shop"));
        assert_eq!(p, Plan { targets: s(&["api", "web", "admin"]), auth: "phone".into(), db: "mysql".into(), region: "SA".into() });
        let shown = String::from_utf8(out).unwrap();
        assert!(shown.contains("unknown sign-in 'phon'") && shown.contains("unknown region 'ZZ'"), "{}", shown);
        assert_eq!(command(c.folder.as_deref(), &p), "x new shop --targets api,web,admin --auth phone --region SA --db mysql");
        // empty answers take the defaults; an empty name is this folder
        let mut c = Choices::default();
        let mut input: &[u8] = b"\n\n\n\n";
        ask(&mut c, &mut input, &mut Vec::new(), "here").unwrap();
        assert_eq!(c.folder, None);
        assert_eq!(decide(&c).unwrap(), Plan { targets: s(&["api"]), auth: "email".into(), db: "sqlite".into(), region: String::new() });
    }

    #[test]
    fn names() {
        assert_eq!(app_name(Path::new("C:/apps/My Shop")), "my_shop");
        assert_eq!(app_name(Path::new("2048-game")), "app_2048_game");
        assert_eq!(app_name(Path::new("--")), "app");
    }
}
