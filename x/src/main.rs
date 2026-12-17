mod ast;
mod check;
mod corpus;
mod admin;
mod admin_api;
mod android;
mod db;
mod files;
mod add;
mod crypto;
mod deploy;
mod ios;
mod ir;
mod mysql;
mod pg;
mod sqldb;
mod helper;
mod show;
mod interp;
mod jobs;
mod lexer;
mod mcp;
mod new;
mod out;
mod parser;
mod phone;
mod program;
mod server;
mod timeutil;
mod tz;
mod value;
mod web;
mod xast;
#[cfg(windows)]
mod desktop;

use interp::{Ctx, Flow, Shared};
use program::Program;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAGIC: &[u8; 8] = b"XLANGAPP";
const SPEC: &str = include_str!("../../docs/SPEC.md");

fn find_sources(arg: &str) -> Result<(PathBuf, Vec<(String, String)>), String> {
    let p = Path::new(arg);
    let src = if p.join("src").is_dir() { p.join("src") } else { p.to_path_buf() };
    if !src.is_dir() {
        return Err(format!("{} is not a folder", arg));
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&src)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map_or(false, |x| x == "x"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no .x files in {}", src.display()));
    }
    let root = src.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    helper::set_root(std::path::absolute(&root).unwrap_or_else(|_| root.clone()));
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|_| format!("{}: the file is not UTF-8", f.display()))?;
        let rel = f.strip_prefix(&root).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        out.push((rel, text));
    }
    Ok((root, out))
}

fn has_x_files(dir: &str) -> bool {
    std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).any(|e| e.path().extension().map_or(false, |x| x == "x"))).unwrap_or(false)
}

/// A desktop app shows its errors in a message box: it has no console.
static GUI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn die(msg: impl std::fmt::Display) -> ! {
    #[cfg(windows)]
    if GUI.load(std::sync::atomic::Ordering::SeqCst) {
        desktop::message(&msg.to_string());
        std::process::exit(2);
    }
    eprintln!("{}", msg);
    std::process::exit(2);
}

/// Loads a program and checks its names and types: the program and every problem found.
fn load_all(sources: Vec<(String, String)>) -> (&'static Program, Vec<lexer::Diag>) {
    let mut diags = Vec::new();
    let prog: &'static Program = Box::leak(Box::new(program::load(sources, &mut diags)));
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check::check(prog))) {
        Ok(found) => {
            for d in found {
                match diags.iter_mut().find(|x| x.file == d.file && x.line == d.line && x.code == d.code && x.msg == d.msg) {
                    Some(x) => {
                        if x.hint.is_none() {
                            x.hint = d.hint;
                        }
                    }
                    None => diags.push(d),
                }
            }
        }
        Err(p) => {
            let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            diags.push(lexer::Diag { file: String::new(), line: 0, code: "E000", msg: format!("the name and type checks crashed: {}", msg), hint: None });
        }
    }
    (prog, diags)
}

/// Loads and checks a program; prints the problems, and exits when any is an error (warnings don't stop it).
fn load_checked(sources: Vec<(String, String)>) -> &'static Program {
    let (prog, mut diags) = load_all(sources);
    if !diags.is_empty() {
        print_diags(&mut diags);
        if diags.iter().any(|d| d.code.starts_with('E')) {
            std::process::exit(1);
        }
    }
    prog
}

fn diag_line(d: &lexer::Diag) -> String {
    match &d.hint {
        Some(h) => format!("{}:{}: {} {} ({})", d.file, d.line, d.code, d.msg, h),
        None => format!("{}:{}: {} {}", d.file, d.line, d.code, d.msg),
    }
}

fn print_diags(diags: &mut Vec<lexer::Diag>) {
    diags.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    for d in diags.iter() {
        println!("{}", diag_line(d));
    }
}

/// `x check --hook`, Claude Code's PostToolUse hook: after an edit to a `.x` file, the app's problems go to
/// Claude (stderr and exit code 2); any other edit passes quietly.
fn check_hook() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let j: serde_json::Value = serde_json::from_str(&input).unwrap_or(serde_json::Value::Null);
    let file = j.pointer("/tool_input/file_path").and_then(|v| v.as_str()).unwrap_or("");
    if !file.ends_with(".x") {
        return;
    }
    let mut path = PathBuf::from(file);
    if path.is_relative() {
        if let Some(cwd) = j.get("cwd").and_then(|v| v.as_str()) {
            path = Path::new(cwd).join(path);
        }
    }
    let dir = match path.parent() {
        Some(d) => d.to_path_buf(),
        None => return,
    };
    let root = if dir.file_name().map_or(false, |n| n == "src") { dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir) } else { dir };
    let sources = match find_sources(&root.to_string_lossy()) {
        Ok((_, s)) => s,
        Err(_) => return,
    };
    let (_, mut diags) = load_all(sources);
    if diags.is_empty() {
        return;
    }
    diags.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    let mut msg = format!("x check: {} problem(s); fix them first\n", diags.len());
    for d in diags.iter().take(30) {
        msg.push_str(&diag_line(d));
        msg.push('\n');
    }
    if diags.len() > 30 {
        msg.push_str(&format!("and {} more: run x check\n", diags.len() - 30));
    }
    eprint!("{}", msg);
    std::process::exit(2);
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn positional(args: &[String], from: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = from;
    while i < args.len() {
        if matches!(args[i].as_str(), "--json" | "--hook" | "--dry-run" | "--rollback" | "--skip-tests" | "--release" | "--bundle") {
            i += 1;
            continue;
        }
        if args[i].starts_with("--") {
            i += 2;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    out
}

fn main() {
    if let Some((app, payload)) = embedded_app() {
        serve_embedded(app, payload);
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");
    let pos = positional(&args, 2);
    match cmd {
        "new" => {
            let (folder, given) = new::run(&args[2..]).unwrap_or_else(|e| die(format!("x new: {}", e)));
            let (_, sources) = find_sources(&folder.to_string_lossy()).unwrap_or_else(|e| die(e));
            let (_, mut diags) = load_all(sources);
            let place = given.as_deref().map(|g| g.to_string()).unwrap_or_else(|| "this folder".into());
            println!("created {}: src/app.x src/tests.x CLAUDE.md .claude/settings.json .mcp.json .gitignore", place);
            if !diags.is_empty() {
                // a new app must pass its own checks
                println!("the new app has problems, which is a bug in x:");
                print_diags(&mut diags);
                std::process::exit(1);
            }
            match given {
                Some(g) if g.contains(' ') => println!("next: cd \"{}\", then x test and x run", g),
                Some(g) => println!("next: cd {}, then x test and x run", g),
                None => println!("next: x test, then x run"),
            }
        }
        "mcp" => mcp::serve(VERSION),
        "check" if args.iter().any(|a| a == "--hook") => check_hook(),
        "check" => {
            let dir = pos.first().cloned().unwrap_or_else(|| ".".into());
            let (_, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let (prog, mut diags) = load_all(sources);
            if args.iter().any(|a| a == "--json") {
                diags.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
                let items: Vec<serde_json::Value> = diags
                    .iter()
                    .map(|d| serde_json::json!({"file": d.file, "line": d.line, "code": d.code, "message": d.msg, "hint": d.hint}))
                    .collect();
                println!("{}", serde_json::Value::Array(items));
                std::process::exit(if diags.is_empty() { 0 } else { 1 });
            }
            if diags.is_empty() {
                println!("ok: {} models, {} endpoints, {} fns, {} enums", prog.models.len(), prog.endpoints.len(), prog.fns.len(), prog.enums.len());
            } else {
                print_diags(&mut diags);
                std::process::exit(1);
            }
        }
        "admin" => {
            // x admin <email or phone> [folder] [--password p] [--set field=value ...]
            let login = pos.first().cloned().unwrap_or_else(|| die("usage: x admin <email or phone> [folder] [--password p] [--set field=value]"));
            let dir = pos.get(1).cloned().unwrap_or_else(|| ".".into());
            let (root, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources);
            let db_path = db_target(prog, &root);
            admin_cmd(prog, &db_path, &login, &args);
        }
        "run" => {
            // x run [api|web] [folder]
            let mut p = pos.clone();
            let mut mode = WebMode::Auto;
            let mut android = false;
            let mut ios = false;
            let mut windows = false;
            match p.first().map(|s| s.as_str()) {
                Some("android") if !Path::new("android").is_dir() => {
                    android = true;
                    p.remove(0);
                }
                Some("ios") if !Path::new("ios").is_dir() => {
                    ios = true;
                    p.remove(0);
                }
                Some("windows") | Some("desktop") if !Path::new(&p[0]).join("src").is_dir() => {
                    windows = true;
                    mode = WebMode::On;
                    p.remove(0);
                }
                Some("api") => {
                    mode = WebMode::Off;
                    p.remove(0);
                }
                Some("web") if !Path::new("web").join("src").is_dir() => {
                    mode = WebMode::On;
                    p.remove(0);
                }
                _ => {}
            }
            let dir = p.first().cloned().unwrap_or_else(|| ".".into());
            let (root, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources);
            if mode == WebMode::On && !web::has_screens(prog) {
                die("x run web: the app has no screens");
            }
            let db_path = db_target(prog, &root);
            let port = flag(&args, "--port").or_else(|| std::env::var("PORT").ok()).and_then(|p| p.parse().ok()).unwrap_or(8080);
            if android {
                // the app is built and started while the server comes up; it reaches the server through adb
                if !web::has_screens(prog) {
                    die("x run android: the app has no screens");
                }
                let (r, id) = (root.clone(), flag(&args, "--id"));
                std::thread::spawn(move || {
                    if let Err(e) = android::install_and_start(prog, &r, port, id) {
                        eprintln!("{}", e);
                    }
                });
            }
            if ios {
                // the project, written for this server: the app loads changed screens from it while x run runs
                if !web::has_screens(prog) {
                    die("x run ios: the app has no screens");
                }
                let host = ios::lan_ip().unwrap_or_else(|| "127.0.0.1".into());
                let url = format!("http://{}:{}", host, port);
                let o = ios::Opts { api: url.clone(), id: flag(&args, "--id"), team: flag(&args, "--team"), version: None, code: None, dev: Some(url.clone()) };
                match ios::build(prog, &root, &o) {
                    Ok(b) => {
                        println!("ios: wrote {} for this server, {}", b.project.display(), url);
                        if cfg!(target_os = "macos") {
                            std::thread::spawn(move || {
                                if let Err(e) = ios::run_simulator(&b) {
                                    eprintln!("{}", e);
                                }
                            });
                        } else {
                            ios::next_steps(&b);
                            println!("ios: the Mac must reach {} (this machine's firewall may have to allow port {}); screens you change show up in the app without a new build", url, port);
                        }
                    }
                    Err(e) => die(e),
                }
            }
            if windows {
                if !web::has_screens(prog) {
                    die("x run windows: the app has no screens");
                }
                #[cfg(windows)]
                {
                    // the server as for x run web, and the window on it; closing the window ends the run
                    let (port, _) = start(prog, &db_path, &root, "0.0.0.0", &[port], mode, Some(dir), false).unwrap_or_else(|e| die(e));
                    let id = flag(&args, "--id").unwrap_or_else(|| android::default_id(prog));
                    let w = desktop::Window {
                        url: format!("http://127.0.0.1:{}/", port),
                        title: android::title_of(prog),
                        class: format!("x-dev:{}", id),
                        data: desktop::data_dir("x").join(&id).join("WebView2"),
                        icon: std::fs::read(root.join("icon.png")).ok(),
                        dev: true,
                    };
                    println!("windows: the app's window is open; closing it ends x run");
                    match desktop::open(&w) {
                        Ok(()) => std::process::exit(0),
                        Err(e) => die(e),
                    }
                }
                #[cfg(not(windows))]
                die("x run windows: on Windows only, so far");
            }
            serve(prog, &db_path, &root, port, mode, Some(dir));
        }
        "test" => {
            let dir = pos.first().cloned().unwrap_or_else(|| ".".into());
            let filter = pos.get(1).cloned();
            let (_, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources);
            let failed = run_tests(prog, filter.as_deref());
            std::process::exit(if failed > 0 { 1 } else { 0 });
        }
        "build" => {
            // x build [api] [web] [folder] [--api URL]
            let mut p = pos.clone();
            let mut targets: Vec<String> = Vec::new();
            while p.first().map_or(false, |x| !Path::new(x).is_dir() && (TARGETS.contains(&x.as_str()) || p.len() > 1)) {
                targets.push(p.remove(0));
            }
            for t in &targets {
                if !["api", "web", "android", "ios", "windows", "desktop"].contains(&t.as_str()) {
                    die(format!("x build {}: only the api, web, android, ios and windows targets can be built so far", t));
                }
                if t == "desktop" && !cfg!(windows) {
                    die("x build desktop: only Windows apps can be built so far, on Windows");
                }
            }
            if targets.is_empty() {
                targets.push("api".into());
            }
            let dir = p.first().cloned().unwrap_or_else(|| ".".into());
            let (root, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources.clone());
            let os = flag(&args, "--os");
            for t in &targets {
                if t == "android" {
                    let o = android::Opts {
                        api: flag(&args, "--api").unwrap_or_default(),
                        id: flag(&args, "--id"),
                        release: args.iter().any(|a| a == "--release"),
                        bundle: args.iter().any(|a| a == "--bundle"),
                        version: flag(&args, "--version"),
                        code: flag(&args, "--code").and_then(|c| c.parse().ok()),
                        dev: None,
                    };
                    if o.api.is_empty() {
                        println!("android: no --api given; the app calls http://10.0.2.2:8080, which is this machine as the emulator sees it");
                    }
                    let o = android::Opts { api: if o.api.is_empty() { "http://10.0.2.2:8080".into() } else { o.api.clone() }, ..o };
                    match android::build(prog, &root, &o) {
                        Ok(b) => match b.apk {
                            Some(apk) => println!("built {} ({} KB; app id {})", apk.display(), std::fs::metadata(&apk).map(|m| m.len() / 1024).unwrap_or(0), b.id),
                            None => println!("wrote {}", b.project.display()),
                        },
                        Err(e) => die(e),
                    }
                    continue;
                }
                if t == "ios" {
                    let mut api = flag(&args, "--api").unwrap_or_default();
                    if api.is_empty() {
                        println!("ios: no --api given; the app calls http://localhost:8080, which is the Mac itself as the simulator sees it");
                        api = "http://localhost:8080".into();
                    }
                    let o = ios::Opts {
                        api,
                        id: flag(&args, "--id"),
                        team: flag(&args, "--team"),
                        version: flag(&args, "--version"),
                        code: flag(&args, "--code").and_then(|c| c.parse().ok()),
                        dev: None,
                    };
                    match ios::build(prog, &root, &o) {
                        Ok(b) => {
                            println!("wrote {} (bundle id {})", b.project.display(), b.id);
                            ios::next_steps(&b);
                        }
                        Err(e) => die(e),
                    }
                    continue;
                }
                if t == "windows" || t == "desktop" {
                    let api = flag(&args, "--api").unwrap_or_default();
                    match build_windows(prog, &root, &sources, &api, flag(&args, "--id")) {
                        Ok(p) => {
                            let kb = std::fs::metadata(&p).map(|m| m.len() / 1024).unwrap_or(0);
                            let what = if api.is_empty() { "its API and data inside" } else { "its screens calling the API" };
                            println!("built {} ({} KB; {})", p.display(), kb, what);
                        }
                        Err(e) => die(e),
                    }
                    continue;
                }
                let r = if t == "web" { build_web(prog, &root, &flag(&args, "--api").unwrap_or_default()) } else { build_api(prog, &root, &sources, os.as_deref()) };
                match r {
                    Ok(path) => println!("built {}", path.display()),
                    Err(e) => die(e),
                }
            }
        }
        "deploy" => {
            // x deploy [api] <ssh://user@host[:port][/folder]> [folder] [--port N] [--rollback] [--dry-run] [--skip-tests]
            let usage = "usage: x deploy <ssh://user@host[:port][/folder]> [app folder] [--port N] [--rollback] [--dry-run] [--skip-tests]";
            let mut target = None;
            let mut dir = ".".to_string();
            for p in &pos {
                if matches!(p.as_str(), "api" | "web" | "admin") && !Path::new(p).is_dir() {
                    continue;
                }
                if TARGETS.contains(&p.as_str()) && !Path::new(p).is_dir() {
                    die(format!("x deploy puts the app's server on a Linux machine: its API, web app and admin panel. Build {} apps with x build", p));
                }
                if target.is_none() && deploy::looks_like_target(p) {
                    target = Some(deploy::parse_target(p).unwrap_or_else(|e| die(format!("x deploy: {}", e))));
                } else {
                    dir = p.clone();
                }
            }
            let target = target.unwrap_or_else(|| die(usage));
            let (root, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources.clone());
            let port = flag(&args, "--port").map(|p| p.parse::<u16>().unwrap_or_else(|_| die("x deploy: --port takes a number")));
            let rollback = args.iter().any(|a| a == "--rollback");
            let dry = args.iter().any(|a| a == "--dry-run");
            let plan = deploy::Plan { app: deploy::safe_name(&db_name(prog)), dir: target.dir.clone(), port, rollback };
            let binary = if rollback {
                None
            } else {
                if !args.iter().any(|a| a == "--skip-tests") && !prog.tests.is_empty() {
                    let failed = run_tests(prog, None);
                    if failed > 0 {
                        die(format!("x deploy: {} tests failed: fix them first, or deploy with --skip-tests", failed));
                    }
                }
                let os = flag(&args, "--os").unwrap_or_else(|| "linux".into());
                let out = build_api(prog, &root, &sources, Some(&os)).unwrap_or_else(|e| die(e));
                println!("built {}", out.display());
                Some(out)
            };
            if let Err(e) = deploy::run(&target, &plan, binary.as_deref(), dry) {
                die(e);
            }
        }
        "docs" => {
            let topic = pos.first().cloned();
            print!("{}", docs(topic.as_deref()));
        }
        "add" => {
            // x add <target> [folder]
            let target = pos.first().cloned().unwrap_or_else(|| die(format!("usage: x add <target> [folder]; targets: {}", add::TARGETS.join(" "))));
            let dir = pos.get(1).cloned().unwrap_or_else(|| ".".into());
            if let Err(e) = add::run(&target, &dir) {
                die(format!("x add: {}", e));
            }
        }
        "show" => {
            // x show [name] [folder]: a folder argument is one that exists
            let mut dir = ".".to_string();
            let mut name: Option<String> = None;
            for p in &pos {
                if name.is_none() && !(Path::new(p).is_dir() && (Path::new(p).join("src").is_dir() || has_x_files(p))) {
                    name = Some(p.clone());
                } else {
                    dir = p.clone();
                }
            }
            let (_, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources);
            match name {
                None => print!("{}", show::overview(prog)),
                Some(n) => match show::show(prog, &n) {
                    Ok(s) => print!("{}", s),
                    Err(e) => die(e),
                },
            }
        }
        "corpus" => {
            // x corpus [folder...] [--out file.jsonl]: training data for a model that writes X (no AI is called)
            let dirs = if pos.is_empty() { vec![".".to_string()] } else { pos.clone() };
            let out_path = flag(&args, "--out").unwrap_or_else(|| "corpus.jsonl".into());
            let mut lines: Vec<String> = Vec::new();
            for dir in &dirs {
                let (_, sources) = find_sources(dir).unwrap_or_else(|e| die(e));
                let (prog, diags) = load_all(sources.clone());
                let errors = diags.iter().filter(|d| d.code.starts_with('E')).count();
                if errors > 0 {
                    println!("{}: left out, it has {} problem(s) (x check {} shows them)", dir, errors, dir);
                    continue;
                }
                let app = corpus::App { name: prog.app.name.clone(), sources: &sources, outline: outline(prog) };
                let recs = corpus::records(&app);
                println!("{}: {} records", dir, recs.len());
                lines.extend(recs);
            }
            let mut text = lines.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            std::fs::write(&out_path, text).unwrap_or_else(|e| die(format!("can't write {}: {}", out_path, e)));
            println!("wrote {} ({} records)", out_path, lines.len());
        }
        "outline" => {
            let dir = pos.first().cloned().unwrap_or_else(|| ".".into());
            let (_, sources) = find_sources(&dir).unwrap_or_else(|e| die(e));
            let prog = load_checked(sources);
            print!("{}", outline(prog));
        }
        "version" | "--version" | "-v" => println!("x {}", VERSION),
        _ => {
            println!(
                "x {} — the X language tool

usage:
  x new [name] [--targets api,web,...] [--auth email|phone|none] [--region IQ] [--db sqlite] [-n]
                            a new app, set up for an AI agent (-n: take the defaults)
  x check [folder] [--json] every problem, one line each
  x run [api|web] [folder]  serve the API, and the web app when the app targets web (or with web);
                            reloads when the sources change (PORT, X_DB, --port)
  x test [folder] [filter]  run the test blocks on fresh databases
  x build [api] [web] [android] [ios] [folder] [--api URL] [--os linux]
                            api: a standalone server binary in dist/ that also serves the web app
                            (--os linux: for Linux on x86-64, from any system);
                            web: the web app's files in dist/web (--api: where the API is);
                            android: an APK in dist/ and its project in dist/android
                            (--id com.example.app, --release or --bundle for the store, --version, --code);
                            ios: an Xcode project in dist/ios that a Mac builds (--id, --team, --version, --code)
  x run android [folder]    serve the API and run the app on the connected phone or emulator;
                            changed screens show up in the app without a new build
  x run ios [folder]        serve the API and write dist/ios for this server; on a Mac it also starts
                            the app in the simulator; changed screens show up without a new build
  x deploy <ssh://user@host[:port][/folder]> [folder] [--port N] [--rollback] [--dry-run]
                            build for Linux, run the tests, put the app on that server and keep it
                            running (systemd); a new version that doesn't answer is rolled back
  x add <target> [folder]   add a target (web, admin, android, ...) with what it needs to start
  x show [name] [folder]    the app at a glance, or one model, enum, fn, endpoint, screen or job
                            with its source, what X adds and where it is used
  x outline [folder]        names and signatures only
  x corpus [folder...] [--out file.jsonl]
                            training data for a model that writes X: each top-level block of each app
                            that passes x check, asked for by the app's outline and the block's first line
  x docs [topic]            the language guide, or one section
  x mcp                     check, test, outline, docs and build as MCP tools (stdio)
  x version",
                VERSION
            );
        }
    }
}

fn db_name(prog: &Program) -> String {
    if prog.app.name.is_empty() {
        "app".into()
    } else {
        prog.app.name.clone()
    }
}

// ---------------------------------------------------------------- docs and outline

fn docs(topic: Option<&str>) -> String {
    let t = match topic {
        None => return SPEC.to_string(),
        Some(t) => t.to_lowercase(),
    };
    let mut out = String::new();
    let mut on = false;
    for line in SPEC.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            on = h.to_lowercase().contains(&t);
        }
        if on {
            out.push_str(line);
            out.push('\n');
        }
    }
    if out.is_empty() {
        let heads: Vec<&str> = SPEC.lines().filter_map(|l| l.strip_prefix("## ")).collect();
        return format!("no section '{}'; sections: {}\n", t, heads.join(", "));
    }
    out
}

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

fn outline(prog: &Program) -> String {
    let mut s = String::new();
    for e in &prog.enums {
        let vals: Vec<&str> = e.values.iter().map(|v| v.name.as_str()).collect();
        s.push_str(&format!("enum {}: {}\n", e.name, vals.join(" ")));
    }
    for m in &prog.models {
        let fields: Vec<String> = m
            .fields
            .iter()
            .map(|f| {
                let q = if f.nullable { "?" } else { "" };
                format!("{} {}{}", f.name, type_text(&f.ty), q)
            })
            .collect();
        s.push_str(&format!("model {}{}: {}\n", m.name, if m.ext { " (extern)" } else { "" }, fields.join(", ")));
        let comp: Vec<&str> = m.computed.iter().map(|c| c.0.as_str()).collect();
        if !comp.is_empty() {
            s.push_str(&format!("  computed: {}\n", comp.join(", ")));
        }
        let mut fns: Vec<&ast::FnDef> = m.fns.values().collect();
        fns.sort_by_key(|f| f.line);
        for f in fns {
            s.push_str(&format!("  fn {}({}) {}\n", f.name, params_text(&f.params), type_text(&f.ret)).trim_end().to_string());
            s.push('\n');
        }
        let mut outs: Vec<&String> = m.outs.keys().collect();
        outs.sort();
        if !outs.is_empty() {
            let names: Vec<String> = outs.iter().map(|o| if o.is_empty() { "(default)".to_string() } else { o.to_string() }).collect();
            s.push_str(&format!("  out: {}\n", names.join(", ")));
        }
    }
    let mut fns: Vec<&ast::FnDef> = prog.fns.values().collect();
    fns.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    for f in fns {
        s.push_str(&format!("fn {}({}) {}", f.name, params_text(&f.params), type_text(&f.ret)).trim_end());
        s.push('\n');
    }
    for e in &prog.endpoints {
        let mut tags = Vec::new();
        if e.public {
            tags.push("public".to_string());
        }
        if e.admin {
            tags.push("admin".into());
        }
        if let Some(r) = &e.rate {
            tags.push(format!("rate {}", r));
        }
        s.push_str(&format!("{} {}({}){}\n", e.method, e.path(), params_text(&e.params), if tags.is_empty() { String::new() } else { format!(" {}", tags.join(" ")) }));
    }
    let mut jobs: Vec<&ast::Job> = prog.jobs.values().collect();
    jobs.sort_by_key(|j| (j.file, j.line));
    for j in jobs {
        s.push_str(&format!("job {}({})\n", j.name, params_text(&j.params)));
    }
    for t in &prog.tests {
        s.push_str(&format!("test \"{}\"\n", t.name));
    }
    s
}

// ---------------------------------------------------------------- tests

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_tests(prog: &'static Program, filter: Option<&str>) -> usize {
    let tests: Vec<&ast::Test> = prog.tests.iter().filter(|t| filter.map_or(true, |f| t.name.contains(f))).collect();
    if tests.is_empty() {
        println!("no tests{}", filter.map(|f| format!(" matching '{}'", f)).unwrap_or_default());
        return 0;
    }
    let (mut passed, mut failed) = (0, 0);
    let started = std::time::Instant::now();
    // uploads in tests go to a folder of their own, removed at the end
    let test_files = std::env::temp_dir().join(format!("x-test-files-{}", std::process::id()));
    let _cleanup = RemoveOnDrop(test_files.clone());
    // X_TEST_DB: run the tests against a PostgreSQL or MySQL database, which they empty
    let server_db: Option<sqldb::Db> = std::env::var("X_TEST_DB").ok().filter(|u| sqldb::is_url(u.trim())).map(|u| {
        let db = db::open(u.trim(), &prog.zone).unwrap_or_else(|e| die(format!("X_TEST_DB: {}", e)));
        db::drop_all(&db).unwrap_or_else(|e| die(format!("X_TEST_DB: {}", e)));
        if let Err(e) = db::migrate(&db, prog) {
            die(format!("database: {}", e));
        }
        println!("tests use {}", sqldb::show_target(u.trim()));
        db.track();
        db
    });
    for t in tests {
        let t0 = std::time::Instant::now();
        let lite: sqldb::Db;
        let db: &sqldb::Db = match &server_db {
            Some(d) => {
                d.reset();
                db::empty_all(d).unwrap_or_else(|e| die(format!("X_TEST_DB: {}", e)));
                d
            }
            None => {
                lite = sqldb::Db::lite(rusqlite::Connection::open_in_memory().unwrap_or_else(|e| die(e)));
                db::add_fns(&lite, &prog.zone).unwrap_or_else(|e| die(e));
                if let Err(e) = db::migrate(&lite, prog) {
                    die(format!("database: {}", e));
                }
                &lite
            }
        };
        let mut sh = Shared::new(prog, true);
        sh.files_root = test_files.clone();
        let mut ctx = Ctx::new(&sh, db);
        ctx.test_api = true;
        ctx.file = t.file;
        ctx.line = t.line;
        let env = value::new_env(None, None, true);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.exec_block(&t.body, &env)));
        let ms = t0.elapsed().as_millis();
        let file = prog.files.get(t.file).cloned().unwrap_or_default();
        match r {
            Ok(Ok(_)) | Ok(Err(Flow::Ret(_))) | Ok(Err(Flow::Break)) | Ok(Err(Flow::Continue)) => {
                passed += 1;
                println!("ok    {} ({} ms)", t.name, ms);
            }
            Ok(Err(Flow::Err(e))) => {
                failed += 1;
                println!("FAIL  {} ({} ms)", t.name, ms);
                let line = ctx.line;
                if e.code == "expect_failed" {
                    println!("      {}:{}: {}", file, line, e.detail.splitn(2, ": ").nth(1).unwrap_or(&e.detail));
                } else if !e.detail.is_empty() {
                    println!("      {} ({})", e.detail, e.code);
                } else {
                    let msg = ctx.error_message(&e);
                    println!("      {}:{}: uncaught {} ({}): {}", file, line, e.code, e.status, msg);
                }
            }
            Err(p) => {
                failed += 1;
                let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                println!("FAIL  {} ({} ms)\n      {}:{}: x crashed: {}", t.name, ms, file, ctx.line, msg);
            }
        }
    }
    println!("\n{} passed, {} failed ({} ms)", passed, failed, started.elapsed().as_millis());
    failed
}

// ---------------------------------------------------------------- serving

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

/// Whether `x run` serves the web app: never (`x run api`), when the app targets web, or whenever it has
/// screens (`x run web`).
#[derive(Clone, Copy, PartialEq)]
enum WebMode {
    Off,
    Auto,
    On,
}

const TARGETS: &[&str] = &["api", "web", "android", "ios", "windows", "macos", "linux", "admin", "desktop", "mobile"];

/// What the server serves now. `x run` swaps it when the sources change and still pass the checks.
struct Served {
    sh: &'static Shared,
    site: Option<Arc<web::Site>>,
    build: String,
    /// Problems in the latest sources, which the page shows over the last version that passed.
    problems: Vec<String>,
}

struct Live {
    cur: RwLock<Arc<Served>>,
    dev: bool,
    files_root: PathBuf,
    secret: String,
    /// A desktop app's server, `127.0.0.1:<port>`: it answers only its own window.
    local: Option<String>,
}

/// The shared state of one version of the app, with its file storage and signing key.
fn make_shared(prog: &'static Program, files_root: &Path, secret: &str) -> &'static Shared {
    let mut sh = Shared::new(prog, false);
    sh.files_root = files_root.to_path_buf();
    sh.secret = secret.to_string();
    Box::leak(Box::new(sh))
}

impl Live {
    fn get(&self) -> Arc<Served> {
        self.cur.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn set(&self, s: Served) {
        *self.cur.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(s);
    }
}

fn build_id() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("{:x}", ms)
}

fn make_site(prog: &Program, mode: WebMode, dev: bool, build: &str) -> Option<Arc<web::Site>> {
    let on = match mode {
        WebMode::Off => false,
        WebMode::Auto => web::wants_web(prog),
        WebMode::On => web::has_screens(prog),
    };
    if !on {
        return None;
    }
    let site = web::build(prog, &web::Opts { api: String::new(), dev, build: build.to_string() });
    for w in &site.warnings {
        println!("web: {}", w);
    }
    Some(Arc::new(site))
}

/// Where the app keeps its data: X_DB (a file or a database URL), else DATABASE_URL when the app
/// says db postgres or db mysql, else a SQLite file in `base`.
fn db_target(prog: &Program, base: &Path) -> String {
    if let Ok(t) = std::env::var("X_DB") {
        if !t.trim().is_empty() {
            return t.trim().to_string();
        }
    }
    let file = base.join(format!("{}.db", db_name(prog))).to_string_lossy().into_owned();
    let want = prog.app.db.as_str();
    if want == "postgres" || want == "mysql" {
        match std::env::var("DATABASE_URL") {
            Ok(u) if sqldb::is_url(u.trim()) => return u.trim().to_string(),
            _ => println!(
                "note: the app says db {w}; set DATABASE_URL to its address, like {w}://user:password@localhost/{n}. Until then the data is in SQLite ({f})",
                w = want,
                n = db_name(prog),
                f = file
            ),
        }
    }
    file
}

fn serve(prog: &'static Program, db_path: &str, base: &Path, port: u16, mode: WebMode, watch: Option<String>) {
    let (_, handles) = start(prog, db_path, base, "0.0.0.0", &[port], mode, watch, false).unwrap_or_else(|e| die(e));
    for h in handles {
        let _ = h.join();
    }
}

/// The first of these ports that is free, and the port it got (port 0 lets the system choose).
fn bind_first(host: &str, ports: &[u16]) -> Result<(Arc<tiny_http::Server>, u16), String> {
    let mut last = String::from("no port to listen on");
    for &p in ports {
        match tiny_http::Server::http((host, p)) {
            Ok(s) => {
                let got = s.server_addr().to_ip().map(|a| a.port()).unwrap_or(p);
                return Ok((Arc::new(s), got));
            }
            Err(e) => last = format!("can't listen on port {}: {}", p, e),
        }
    }
    Err(last)
}

/// Starts the app's server on the first free port of `ports` and returns that port and the threads. With
/// `local`, the server of a desktop app: it listens on 127.0.0.1 and answers only its own window.
#[allow(clippy::too_many_arguments)]
fn start(prog: &'static Program, db_path: &str, base: &Path, host: &str, ports: &[u16], mode: WebMode, watch: Option<String>, local: bool) -> Result<(u16, Vec<std::thread::JoinHandle<()>>), String> {
    let (server, port) = bind_first(host, ports)?;
    let secret = {
        let db = db::open(db_path, &prog.zone).unwrap_or_else(|e| die(e));
        match db::migrate(&db, prog) {
            Ok(notes) => {
                for n in notes {
                    println!("db: {}", n);
                }
            }
            Err(e) => die(format!("database: {}", e)),
        }
        db::app_secret(&db)
    };
    // uploaded files live beside the database unless X_STORAGE says otherwise
    let files_root = std::env::var("X_STORAGE").map(PathBuf::from).unwrap_or_else(|_| {
        if sqldb::is_url(db_path) {
            return base.join("storage");
        }
        let p = Path::new(db_path);
        p.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.join("storage")).unwrap_or_else(|| PathBuf::from("storage"))
    });
    let dev = watch.is_some();
    let build = build_id();
    let site = make_site(prog, mode, dev, &build);
    let has_site = site.is_some();
    let sh = make_shared(prog, &files_root, &secret);
    let live: &'static Live = Box::leak(Box::new(Live {
        cur: RwLock::new(Arc::new(Served { sh, site, build, problems: Vec::new() })),
        dev,
        files_root: files_root.clone(),
        secret,
        local: if local { Some(format!("127.0.0.1:{}", port)) } else { None },
    }));
    let workers = std::thread::available_parallelism().map(|n| n.get() * 2).unwrap_or(8).clamp(4, 32);
    println!("{} on http://localhost:{} ({} endpoints, db {}, {} workers)", db_name(prog), port, prog.endpoints.len(), sqldb::show_target(db_path), workers);
    if has_site {
        println!("web app on http://localhost:{}/", port);
    }
    // Windows keeps IPv6 apart, and clients that try ::1 first for "localhost" would wait two
    // seconds a connection: listen there too. Where [::] already takes IPv4 this bind fails.
    let server6 = if host == "0.0.0.0" { tiny_http::Server::http(("::", port)).ok().map(std::sync::Arc::new) } else { None };
    let mut handles = Vec::new();
    let pools = std::iter::repeat(server.clone()).take(workers).chain(server6.iter().flat_map(|s| std::iter::repeat(s.clone()).take(2)));
    for server in pools {
        let path = db_path.to_string();
        handles.push(std::thread::spawn(move || {
            let db = db::open(&path, &prog.zone).unwrap_or_else(|e| die(e));
            loop {
                let req = match server.recv() {
                    Ok(r) => r,
                    Err(_) => break,
                };
                handle_http(live, &db, req);
            }
        }));
    }
    {
        let path = db_path.to_string();
        std::thread::spawn(move || {
            let db = db::open(&path, &prog.zone).unwrap_or_else(|e| die(e));
            let mut tick = 0u64;
            loop {
                let sh = live.get().sh;
                let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| jobs::run_due(sh, &db, false))).unwrap_or(0);
                if tick % 10 == 0 {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| jobs::run_schedule(sh, &db)));
                }
                tick += 1;
                if ran == 0 {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        });
    }
    if let Some(dir) = watch {
        let path = db_path.to_string();
        std::thread::spawn(move || watch_sources(live, &dir, &path, mode));
        println!("watching the sources: changes that pass x check are served at once");
    }
    Ok((port, handles))
}

/// A desktop app's own requests: to 127.0.0.1 or localhost at its port (not a name some site points
/// there), and from no page or its own page (not another site's, which could read the replies).
fn local_ok(req: &tiny_http::Request, own: &str) -> bool {
    let get = |name: &'static str| req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_string());
    let port = own.rsplit(':').next().unwrap_or("");
    let host = get("Host").unwrap_or_default();
    if host != own && host != format!("localhost:{}", port) {
        return false;
    }
    match get("Origin") {
        None => true,
        Some(o) => o == format!("http://{}", host),
    }
}

/// The `.x` files' names, sizes and change times: when they differ, the sources changed.
fn snapshot(dir: &str) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let p = Path::new(dir);
    let src = if p.join("src").is_dir() { p.join("src") } else { p.to_path_buf() };
    let mut out: Vec<(PathBuf, u64, std::time::SystemTime)> = std::fs::read_dir(&src)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map_or(false, |x| x == "x"))
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    Some((e.path(), m.len(), m.modified().ok()?))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// `x run`: reloads the app when its sources change. Sources with errors keep the last good version
/// running, and the web page shows the problems until they are fixed.
fn watch_sources(live: &'static Live, dir: &str, db_path: &str, mode: WebMode) {
    let mut last = snapshot(dir);
    loop {
        std::thread::sleep(Duration::from_millis(400));
        let now = snapshot(dir);
        if now == last {
            continue;
        }
        last = now;
        let cur = live.get();
        let fail = |problems: Vec<String>| {
            println!("x check: {} problem(s); still serving the last version that passed", problems.len());
            for p in &problems {
                println!("  {}", p);
            }
            live.set(Served { sh: cur.sh, site: cur.site.clone(), build: cur.build.clone(), problems });
        };
        let sources = match find_sources(dir) {
            Ok((_, s)) => s,
            Err(e) => {
                fail(vec![e]);
                continue;
            }
        };
        let (prog, mut diags) = load_all(sources);
        diags.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
        if diags.iter().any(|d| d.code.starts_with('E')) {
            fail(diags.iter().map(diag_line).collect());
            continue;
        }
        for d in &diags {
            println!("{}", diag_line(d));
        }
        let migrated = db::open(db_path, &prog.zone).and_then(|db| db::migrate(&db, prog));
        match migrated {
            Ok(notes) => {
                for n in notes {
                    println!("db: {}", n);
                }
            }
            Err(e) => {
                fail(vec![format!("database: {}", e)]);
                continue;
            }
        }
        let build = build_id();
        let site = make_site(prog, mode, true, &build);
        let sh = make_shared(prog, &live.files_root, &live.secret);
        live.set(Served { sh, site, build, problems: Vec::new() });
        println!("reloaded: {} endpoints, {} screens", prog.endpoints.len(), prog.uis.iter().filter(|u| u.kind == "screen").count());
    }
}

/// The web app's files: the runtime, the app's script, the dev status, and the page for every other path a
/// browser opens (the app's own routes).
fn web_file(served: &Served, dev: bool, path: &str, accept: &str) -> Option<(&'static str, Vec<u8>)> {
    const JS: &str = "application/javascript; charset=utf-8";
    // X_RUNTIME_DIR: read the runtime from disk on every request, for work on the runtime itself
    let runtime = |name: &str, built_in: &str| -> Vec<u8> {
        match std::env::var("X_RUNTIME_DIR") {
            Ok(dir) if dev => std::fs::read(Path::new(&dir).join(name)).unwrap_or_else(|_| built_in.as_bytes().to_vec()),
            _ => built_in.as_bytes().to_vec(),
        }
    };
    match path {
        "/_x/x.js" => Some((JS, runtime("x.js", web::RUNTIME_JS))),
        "/_x/x.css" => Some(("text/css; charset=utf-8", runtime("x.css", web::RUNTIME_CSS))),
        "/_x/app.js" => served.site.as_ref().map(|s| (JS, s.app_js.clone().into_bytes())),
        // offline use, for built apps (in dev, the page removes the worker instead)
        "/x-sw.js" if !dev && served.site.is_some() => {
            let skip: Vec<String> = served.sh.prog.admin_defs.iter().map(|a| a.base.clone()).collect();
            Some((JS, web::service_worker(&served.build, &skip).into_bytes()))
        }
        "/_x/android.json" if dev => Some(("application/json; charset=utf-8", ir::build(served.sh.prog, "android", "kotlin", "").json.into_bytes())),
        "/_x/ios.json" if dev => Some(("application/json; charset=utf-8", ir::build(served.sh.prog, "ios", "swift", "").json.into_bytes())),
        "/_x/dev" if dev => {
            let j = serde_json::json!({"build": served.build, "problems": served.problems});
            Some(("application/json; charset=utf-8", j.to_string().into_bytes()))
        }
        _ => {
            let site = served.site.as_ref()?;
            if accept.contains("text/html") {
                Some(("text/html; charset=utf-8", site.index.clone().into_bytes()))
            } else {
                None
            }
        }
    }
}

/// `admin <login>`: creates an admin for the admin panel, or makes that user one.
fn admin_cmd(prog: &'static Program, db_path: &str, login: &str, args: &[String]) {
    let db = db::open(db_path, &prog.zone).unwrap_or_else(|e| die(e));
    if let Err(e) = db::migrate(&db, prog) {
        die(format!("database: {}", e));
    }
    let mut sets = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--set" {
            match args.get(i + 1).and_then(|kv| kv.split_once('=')) {
                Some((k, v)) => sets.push((k.trim().to_string(), v.to_string())),
                None => die("--set takes field=value"),
            }
            i += 1;
        }
        i += 1;
    }
    let password = flag(args, "--password");
    let sh = Shared::new(prog, false);
    let mut ctx = Ctx::new(&sh, &db);
    match ctx.make_admin(login, password.as_deref(), &sets) {
        Ok((msg, pw)) => {
            println!("{}", msg);
            if let Some(p) = pw {
                println!("password: {}", p);
                println!("Change it after you sign in.");
            }
            match prog.admin_defs.first() {
                Some(a) => {
                    let port = std::env::var("PORT").ok().and_then(|p| p.parse::<u16>().ok()).unwrap_or(8080);
                    println!("Sign in at http://localhost:{}{} once the app runs.", port, a.base)
                }
                None => println!("note: the app has no admin block yet"),
            }
        }
        Err(e) => die(format!("x admin: {}", e)),
    }
}

/// The admin block a path is in, and the rest of the path below it.
fn admin_at<'p>(prog: &'static Program, path: &'p str) -> Option<(&'static admin::AdminDef, &'p str)> {
    for a in &prog.admin_defs {
        if path == a.base {
            return Some((a, ""));
        }
        if let Some(rest) = path.strip_prefix(a.base.as_str()).and_then(|r| r.strip_prefix('/')) {
            return Some((a, rest));
        }
    }
    None
}

/// The admin page and its script and styles (read from X_RUNTIME_DIR in dev, for work on them).
fn admin_file(served: &Served, dev: bool, a: &admin::AdminDef, rest: &str) -> (&'static str, Vec<u8>) {
    let runtime = |name: &str, built_in: &str| -> Vec<u8> {
        match std::env::var("X_RUNTIME_DIR") {
            Ok(dir) if dev => std::fs::read(Path::new(&dir).join(name)).unwrap_or_else(|_| built_in.as_bytes().to_vec()),
            _ => built_in.as_bytes().to_vec(),
        }
    };
    match rest {
        "_x/admin.js" => ("application/javascript; charset=utf-8", runtime("admin.js", admin::ADMIN_JS)),
        "_x/admin.css" => ("text/css; charset=utf-8", runtime("admin.css", admin::ADMIN_CSS)),
        _ => ("text/html; charset=utf-8", admin::page(served.sh.prog, a).into_bytes()),
    }
}

fn handle_http(live: &'static Live, db: &sqldb::Db, mut req: tiny_http::Request) {
    let t0 = std::time::Instant::now();
    let served = live.get();
    let sh = served.sh;
    let method = req.method().as_str().to_uppercase();
    let url = req.url().to_string();
    let (path, query) = match url.find('?') {
        Some(i) => (url[..i].to_string(), url[i + 1..].to_string()),
        None => (url.clone(), String::new()),
    };
    // for x deploy and load balancers: the app runs and its database answers (not logged)
    if path == "/_x/health" && (method == "GET" || method == "HEAD") {
        let ok = db.scalar("SELECT 1", &[]).is_ok();
        let body = if ok || method == "HEAD" { if ok { r#"{"status":"ok"}"# } else { "" } } else { r#"{"status":"database_unavailable"}"# };
        let r = tiny_http::Response::from_data(if method == "HEAD" { Vec::new() } else { body.as_bytes().to_vec() })
            .with_status_code(if ok { 200 } else { 503 })
            .with_header(header("Content-Type", "application/json; charset=utf-8"))
            .with_header(header("Cache-Control", "no-store"));
        let _ = req.respond(r);
        return;
    }
    if let Some(own) = &live.local {
        if !local_ok(&req, own) {
            let _ = req.respond(tiny_http::Response::from_string("forbidden").with_status_code(403));
            return;
        }
    }
    // other sites' pages may call the API, except a desktop app's
    let cors = if live.local.is_some() {
        Vec::new()
    } else {
        vec![
            header("Access-Control-Allow-Origin", "*"),
            header("Access-Control-Allow-Headers", "Authorization, Content-Type, Accept, Accept-Language"),
            header("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE, OPTIONS"),
        ]
    };
    if method == "OPTIONS" {
        let mut r = tiny_http::Response::empty(204);
        for h in cors {
            r = r.with_header(h);
        }
        let _ = req.respond(r);
        return;
    }
    if (method == "GET" || method == "HEAD") && path.starts_with("/files/") {
        let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let r = match files::serve(&sh.files_root, &sh.secret, &path["/files/".len()..], &query, now_s) {
            Ok(f) => {
                let mut r = tiny_http::Response::from_data(if method == "HEAD" { Vec::new() } else { f.bytes }).with_header(header("Content-Type", &f.mime));
                for (k, v) in &f.headers {
                    r = r.with_header(header(k, v));
                }
                r.with_header(header("Access-Control-Allow-Origin", "*"))
            }
            Err(status) => tiny_http::Response::from_data(if status == 403 { b"link expired or invalid".to_vec() } else { b"not found".to_vec() })
                .with_status_code(status)
                .with_header(header("Content-Type", "text/plain; charset=utf-8")),
        };
        let _ = req.respond(r);
        return;
    }
    let admin = admin_at(sh.prog, &path);
    if let Some((a, rest)) = admin {
        if rest != "_api" && !rest.starts_with("_api/") && (method == "GET" || method == "HEAD") {
            let (ctype, bytes) = admin_file(&served, live.dev, a, rest);
            let r = tiny_http::Response::from_data(if method == "HEAD" { Vec::new() } else { bytes })
                .with_header(header("Content-Type", ctype))
                .with_header(header("Cache-Control", "no-cache"))
                .with_header(header("X-Frame-Options", "DENY"))
                .with_header(header("Referrer-Policy", "same-origin"))
                .with_header(header("X-Content-Type-Options", "nosniff"));
            let _ = req.respond(r);
            return;
        }
    }
    let admin_api = admin.and_then(|(a, rest)| rest.strip_prefix("_api").map(|r| (a, r.trim_start_matches('/'))));
    if method == "GET" {
        let accept = req.headers().iter().find(|h| h.field.to_string().eq_ignore_ascii_case("Accept")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
        if let Some((ctype, bytes)) = web_file(&served, live.dev, &path, &accept) {
            let r = tiny_http::Response::from_data(bytes).with_header(header("Content-Type", ctype)).with_header(header("Cache-Control", "no-cache"));
            let _ = req.respond(r);
            return;
        }
    }
    let limit = files::max_body();
    let declared = req.body_length().unwrap_or(0);
    let mut body = Vec::new();
    if declared <= limit {
        let _ = req.as_reader().take(limit as u64 + 1).read_to_end(&mut body);
    }
    if declared > limit || body.len() > limit {
        let msg = format!("The request is larger than {}.", files::show_size(limit as i64));
        let bytes = serde_json::to_vec(&serde_json::json!({"success": false, "code": "file_too_large", "message": msg})).unwrap_or_default();
        let mut r = tiny_http::Response::from_data(bytes).with_status_code(413).with_header(header("Content-Type", "application/json; charset=utf-8"));
        for h in cors {
            r = r.with_header(h);
        }
        let _ = req.respond(r);
        return;
    }
    let get = |name: &str| req.headers().iter().find(|h| h.field.to_string().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_string());
    let auth = get("Authorization");
    let content_type = get("Content-Type");
    let base = match get("Host") {
        Some(h) => format!("{}://{}", get("X-Forwarded-Proto").map(|p| p.split(',').next().unwrap_or("http").trim().to_string()).unwrap_or_else(|| "http".into()), h),
        None => String::new(),
    };
    let remote = req.remote_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let ip = if remote == "127.0.0.1" || remote == "::1" {
        get("X-Forwarded-For").and_then(|v| v.split(',').next().map(|s| s.trim().to_string())).or_else(|| get("X-Real-IP")).unwrap_or(remote)
    } else {
        remote
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut ctx = Ctx::new(sh, db);
        let request = server::Request { method: &method, path: &path, query: &query, body: &body, auth, ip, content_type, base };
        match admin_api {
            Some((a, rest)) => ctx.admin_handle(a, rest, &request),
            None => ctx.handle(&request),
        }
    }));
    let resp = match r {
        Ok(r) => r,
        Err(p) => {
            let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            eprintln!("{} {} crashed: {}", method, path, msg);
            server::Response { status: 500, body: serde_json::json!({"success": false, "code": "server_error", "message": "Server error."}) }
        }
    };
    let bytes = serde_json::to_vec(&resp.body).unwrap_or_default();
    let mut r = tiny_http::Response::from_data(bytes).with_status_code(resp.status).with_header(header("Content-Type", "application/json; charset=utf-8"));
    for h in cors {
        r = r.with_header(h);
    }
    let _ = req.respond(r);
    println!("{} {} {} {} ms", method, path, resp.status, t0.elapsed().as_millis());
}

// ---------------------------------------------------------------- built apps

fn host_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// The x program a built app starts from: this one, or for `--os linux` on another system the Linux build
/// of x (static, x86-64): `x-linux-x64` in X_RUNTIMES, next to x, or in its runtimes folder.
fn runtime_for(os: Option<&str>) -> Result<(Vec<u8>, Option<String>), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let want = os.map(|o| o.to_lowercase()).unwrap_or_else(|| host_os().to_string());
    let native = want == host_os() && (want != "linux" || cfg!(target_arch = "x86_64"));
    if native {
        let bin = std::fs::read(&exe).map_err(|e| format!("can't read {}: {}", exe.display(), e))?;
        return Ok((bin, None));
    }
    if want != "linux" {
        return Err(format!("x build --os {}: x builds for linux, and for this system ({}), so far", want, host_os()));
    }
    let dir = exe.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let mut places = Vec::new();
    if let Ok(d) = std::env::var("X_RUNTIMES") {
        places.push(PathBuf::from(d).join("x-linux-x64"));
    }
    places.push(dir.join("x-linux-x64"));
    places.push(dir.join("runtimes").join("x-linux-x64"));
    // X's own build folders
    places.push(dir.join("..").join("x86_64-unknown-linux-musl").join("release").join("x"));
    for p in places {
        if let Ok(b) = std::fs::read(&p) {
            if b.len() > 64 && &b[..4] == b"\x7fELF" && b[4] == 2 && u16::from_le_bytes([b[18], b[19]]) == 62 {
                let age = |f: &Path| std::fs::metadata(f).and_then(|m| m.modified()).ok();
                if let (Some(rt), Some(me)) = (age(&p), age(&exe)) {
                    if rt + std::time::Duration::from_secs(60) < me {
                        eprintln!("note: {} is older than x: if x changed since, build it again (x/tools/build-linux.ps1)", p.display());
                    }
                }
                return Ok((b, Some("linux".into())));
            }
        }
    }
    Err("x build --os linux needs the Linux build of x: put it next to x as x-linux-x64, or in the folder X_RUNTIMES names (x/tools/build-linux.ps1 builds it, with zig)".into())
}

fn build_api(prog: &Program, root: &Path, sources: &[(String, String)], os: Option<&str>) -> Result<PathBuf, String> {
    let (mut bin, cross) = runtime_for(os)?;
    // a built app has the sources appended: drop them before appending these
    if let Some(len) = footer_len(&bin) {
        bin.truncate(bin.len() - 16 - len as usize);
    }
    let payload = app_payload(&bin, sources, serde_json::json!({}));
    if cross.is_some() && !payload.starts_with(xast::MAGIC) {
        eprintln!("note: this Linux build of x is older than x itself, so the app goes in as its sources: build it again (x/tools/build-linux.ps1) to have it carry syntax trees");
    }
    let dist = root.join("dist");
    std::fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let name = match &cross {
        Some(os) => format!("{}-api-{}", db_name(prog), os),
        None => format!("{}-api{}", db_name(prog), if cfg!(windows) { ".exe" } else { "" }),
    };
    let out = dist.join(name);
    let mut f = std::fs::File::create(&out).map_err(|e| format!("can't write {}: {}", out.display(), e))?;
    f.write_all(&bin).map_err(|e| e.to_string())?;
    f.write_all(&payload).map_err(|e| e.to_string())?;
    f.write_all(MAGIC).map_err(|e| e.to_string())?;
    f.write_all(&(payload.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755));
    }
    Ok(out)
}

/// `x build web`: the page, the runtime and the app's script, ready for any static host (send unknown paths to
/// index.html; 404.html is a copy for hosts that serve that instead).
fn build_web(prog: &Program, root: &Path, api: &str) -> Result<PathBuf, String> {
    if !web::has_screens(prog) {
        return Err("x build web: the app has no screens".into());
    }
    let build = build_id();
    let site = web::build(prog, &web::Opts { api: api.trim_end_matches('/').to_string(), dev: false, build: build.clone() });
    let skip: Vec<String> = prog.admin_defs.iter().map(|a| a.base.clone()).collect();
    let sw = web::service_worker(&build, &skip);
    for w in &site.warnings {
        println!("web: {}", w);
    }
    let out = root.join("dist").join("web");
    std::fs::create_dir_all(out.join("_x")).map_err(|e| format!("can't create {}: {}", out.display(), e))?;
    let files: [(&str, &[u8]); 6] = [
        ("index.html", site.index.as_bytes()),
        ("404.html", site.index.as_bytes()),
        ("x-sw.js", sw.as_bytes()),
        ("_x/x.js", web::RUNTIME_JS.as_bytes()),
        ("_x/x.css", web::RUNTIME_CSS.as_bytes()),
        ("_x/app.js", site.app_js.as_bytes()),
    ];
    for (name, bytes) in files {
        let f = out.join(name);
        std::fs::write(&f, bytes).map_err(|e| format!("can't write {}: {}", f.display(), e))?;
    }
    Ok(out)
}

fn footer_len(bin: &[u8]) -> Option<u64> {
    if bin.len() < 16 {
        return None;
    }
    let tail = &bin[bin.len() - 16..];
    if &tail[..8] != MAGIC {
        return None;
    }
    let mut n = [0u8; 8];
    n.copy_from_slice(&tail[8..]);
    let len = u64::from_le_bytes(n);
    if len as usize + 16 > bin.len() {
        return None;
    }
    Some(len)
}

/// What a built app carries: its syntax trees (xast.rs), or the sources themselves when the runtime it was
/// built on is older than tree payloads.
enum Embedded {
    Sources(Vec<(String, String)>),
    Trees(Vec<String>, Vec<Vec<lexer::Node>>),
}

/// The payload appended to a built app: its syntax trees with `settings` (a desktop app's window), when the
/// runtime can read them (its binary holds the trees' marker), else the sources and settings as JSON.
fn app_payload(runtime: &[u8], sources: &[(String, String)], settings: serde_json::Value) -> Vec<u8> {
    if runtime.windows(xast::MAGIC.len()).any(|w| w == xast::MAGIC) {
        let mut diags = Vec::new();
        let trees: Vec<Vec<lexer::Node>> = sources.iter().enumerate().map(|(i, (name, text))| lexer::read_tree(text, i, name, &mut diags)).collect();
        let files: Vec<String> = sources.iter().map(|s| s.0.clone()).collect();
        return xast::encode(&settings, &files, &trees);
    }
    let mut j = settings;
    if let Some(o) = j.as_object_mut() {
        o.insert("files".into(), serde_json::json!(sources));
    }
    serde_json::to_vec(&j).unwrap_or_default()
}

/// A built app's program: from its trees (the checks passed when it was built, so they don't run again), or
/// from its sources.
fn load_embedded(app: Embedded) -> &'static Program {
    match app {
        Embedded::Sources(sources) => load_checked(sources),
        Embedded::Trees(files, trees) => {
            let mut diags = Vec::new();
            let prog = program::from_trees(files, &trees, &mut diags);
            if diags.iter().any(|d| d.code.starts_with('E')) {
                print_diags(&mut diags);
                std::process::exit(1);
            }
            Box::leak(Box::new(prog))
        }
    }
}

/// A built app's program and the rest of what was appended to it (a desktop app's settings).
fn embedded_app() -> Option<(Embedded, serde_json::Value)> {
    let exe = std::env::current_exe().ok()?;
    let mut f = std::fs::File::open(&exe).ok()?;
    let size = f.metadata().ok()?.len();
    if size < 16 {
        return None;
    }
    f.seek(SeekFrom::End(-16)).ok()?;
    let mut tail = [0u8; 16];
    f.read_exact(&mut tail).ok()?;
    if &tail[..8] != MAGIC {
        return None;
    }
    let mut n = [0u8; 8];
    n.copy_from_slice(&tail[8..]);
    let len = u64::from_le_bytes(n);
    if len + 16 > size {
        return None;
    }
    f.seek(SeekFrom::End(-16 - len as i64)).ok()?;
    let mut payload = vec![0u8; len as usize];
    f.read_exact(&mut payload).ok()?;
    if payload.starts_with(xast::MAGIC) {
        let t = xast::decode(&payload).unwrap_or_else(|| die("this app's program is damaged: build it again"));
        return Some((Embedded::Trees(t.files, t.trees), t.settings));
    }
    let j: serde_json::Value = serde_json::from_slice(&payload).ok()?;
    let files = j.get("files")?.as_array()?;
    let mut out = Vec::new();
    for x in files {
        let a = x.as_array()?;
        out.push((a.first()?.as_str()?.to_string(), a.get(1)?.as_str()?.to_string()));
    }
    Some((Embedded::Sources(out), j))
}

/// A desktop app built by `x build windows`: its server on 127.0.0.1 (the app's API with its data in
/// %LOCALAPPDATA%, or only the screens when they call a server elsewhere) and its window.
#[cfg(windows)]
fn run_desktop(app: Embedded, d: &serde_json::Value, args: &[String]) {
    let text = |k: &str| d.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let (id, title, api) = (text("id"), text("title"), text("api"));
    desktop::set_title(&title);
    if args.len() > 1 {
        // from a terminal: `app --version`, `app admin <login>`
        desktop::attach_console();
    } else {
        GUI.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    if args.get(1).map_or(false, |a| a == "--version" || a == "version") {
        println!("built with x {}", VERSION);
        return;
    }
    let prog = load_embedded(app);
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    helper::set_root(exe_dir);
    let data = desktop::data_dir(&id);
    std::fs::create_dir_all(&data).unwrap_or_else(|e| die(format!("can't create {}: {}", data.display(), e)));
    let db_path = db_target(prog, &data);
    if args.get(1).map_or(false, |a| a == "admin") {
        let login = args.get(2).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| die("usage: <app> admin <email or phone> [--password p] [--set field=value]"));
        admin_cmd(prog, &db_path, &login, args);
        return;
    }
    let class = format!("x:{}", id);
    if desktop::focus_running(&class) {
        return;
    }
    let first = desktop::port_for(&id);
    let ports: Vec<u16> = (first..first + 10).chain(Some(0)).collect();
    let port = if api.is_empty() {
        start(prog, &db_path, &data, "127.0.0.1", &ports, WebMode::On, None, true).map(|(p, _)| p)
    } else {
        start_static(prog, &api, &ports)
    }
    .unwrap_or_else(|e| die(e));
    let icon = d.get("icon").and_then(|v| v.as_str()).and_then(|b| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b).ok());
    let w = desktop::Window { url: format!("http://127.0.0.1:{}/", port), title, class, data: data.join("WebView2"), icon, dev: false };
    if let Err(e) = desktop::open(&w) {
        die(e);
    }
    std::process::exit(0);
}

/// The screens of an app built with `--api`, served on 127.0.0.1 for its window; they call that server.
#[cfg(windows)]
fn start_static(prog: &'static Program, api: &str, ports: &[u16]) -> Result<u16, String> {
    let build = build_id();
    let site: &'static web::Site = Box::leak(Box::new(web::build(prog, &web::Opts { api: api.trim_end_matches('/').to_string(), dev: false, build: build.clone() })));
    let skip: Vec<String> = prog.admin_defs.iter().map(|a| a.base.clone()).collect();
    let sw: &'static str = Box::leak(web::service_worker(&build, &skip).into_boxed_str());
    let (server, port) = bind_first("127.0.0.1", ports)?;
    let own = format!("127.0.0.1:{}", port);
    for _ in 0..4 {
        let (server, own) = (server.clone(), own.clone());
        std::thread::spawn(move || {
            while let Ok(req) = server.recv() {
                if !local_ok(&req, &own) {
                    let _ = req.respond(tiny_http::Response::from_string("forbidden").with_status_code(403));
                    continue;
                }
                const JS: &str = "application/javascript; charset=utf-8";
                let path = req.url().split('?').next().unwrap_or("/").to_string();
                let (ctype, body): (&str, &[u8]) = match path.as_str() {
                    "/_x/x.js" => (JS, web::RUNTIME_JS.as_bytes()),
                    "/_x/x.css" => ("text/css; charset=utf-8", web::RUNTIME_CSS.as_bytes()),
                    "/_x/app.js" => (JS, site.app_js.as_bytes()),
                    "/x-sw.js" => (JS, sw.as_bytes()),
                    _ => ("text/html; charset=utf-8", site.index.as_bytes()),
                };
                let r = tiny_http::Response::from_data(body.to_vec()).with_header(header("Content-Type", ctype)).with_header(header("Cache-Control", "no-cache"));
                let _ = req.respond(r);
            }
        });
    }
    Ok(port)
}

/// Marks a Windows program as a window program: Windows opens no console for it.
fn set_gui_subsystem(bin: &mut [u8]) -> Result<(), String> {
    let bad = || "x build windows: this x isn't a Windows program".to_string();
    if bin.len() < 0x40 || &bin[..2] != b"MZ" {
        return Err(bad());
    }
    let pe = u32::from_le_bytes([bin[0x3c], bin[0x3d], bin[0x3e], bin[0x3f]]) as usize;
    // the signature, the 20-byte file header, then the optional header, whose Subsystem is at 68
    let at = pe + 4 + 20 + 68;
    if bin.len() < at + 2 || &bin[pe..pe + 4] != b"PE\0\0" {
        return Err(bad());
    }
    bin[at..at + 2].copy_from_slice(&2u16.to_le_bytes()); // IMAGE_SUBSYSTEM_WINDOWS_GUI
    Ok(())
}

/// `x build windows`: one program with the app inside that opens it in a window. Without `--api` the app's
/// API runs inside it too, with the data in %LOCALAPPDATA%\<id>.
fn build_windows(prog: &Program, root: &Path, sources: &[(String, String)], api: &str, id: Option<String>) -> Result<PathBuf, String> {
    if !cfg!(windows) {
        return Err("x build windows: run it on Windows (the app is a copy of x.exe with the app inside)".into());
    }
    if !web::has_screens(prog) {
        return Err("x build windows: the app has no screens".into());
    }
    let id = id.unwrap_or_else(|| android::default_id(prog));
    if !android::valid_id(&id) {
        return Err(format!("x build windows: --id {} should look like com.example.notes", id));
    }
    let (mut bin, _) = runtime_for(None)?;
    if let Some(len) = footer_len(&bin) {
        bin.truncate(bin.len() - 16 - len as usize);
    }
    set_gui_subsystem(&mut bin)?;
    let png = std::fs::read(root.join("icon.png")).ok();
    let api = api.trim_end_matches('/');
    let icon = png.as_ref().map(|b| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b));
    let payload = app_payload(&bin, sources, serde_json::json!({
        "desktop": {"id": id, "title": android::title_of(prog), "api": api, "icon": icon},
    }));
    let dist = root.join("dist");
    std::fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let out = dist.join(format!("{}.exe", db_name(prog)));
    std::fs::write(&out, &bin).map_err(|e| format!("can't write {}: {}", out.display(), e))?;
    #[cfg(windows)]
    if let Some(p) = &png {
        if let Err(e) = desktop::set_exe_icon(&out, p) {
            println!("windows: {}", e);
        }
    }
    let mut f = std::fs::OpenOptions::new().append(true).open(&out).map_err(|e| e.to_string())?;
    f.write_all(&payload).map_err(|e| e.to_string())?;
    f.write_all(MAGIC).map_err(|e| e.to_string())?;
    f.write_all(&(payload.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    Ok(out)
}

fn serve_embedded(app: Embedded, payload: serde_json::Value) {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    if let Some(d) = payload.get("desktop") {
        return run_desktop(app, d, &args);
    }
    let _ = &payload;
    if args.get(1).map_or(false, |a| a == "--version" || a == "version") {
        println!("built with x {}", VERSION);
        return;
    }
    let prog = load_embedded(app);
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    helper::set_root(exe_dir.clone());
    let db_path = db_target(prog, &exe_dir);
    if args.get(1).map_or(false, |a| a == "admin") {
        let login = args.get(2).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| die("usage: <app> admin <email or phone> [--password p] [--set field=value]"));
        admin_cmd(prog, &db_path, &login, &args);
        return;
    }
    let port = flag(&args, "--port").or_else(|| std::env::var("PORT").ok()).and_then(|p| p.parse().ok()).unwrap_or(8080);
    serve(prog, &db_path, &exe_dir, port, WebMode::Auto, None);
}
