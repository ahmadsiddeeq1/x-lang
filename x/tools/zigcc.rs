// A C compiler and linker for building x for Linux on another system: runs `zig cc` for the
// target in ZIG_TARGET (default x86_64-linux-musl), dropping the target flag the Rust build tools
// pass in Rust's spelling, which zig doesn't read, and Rust's own C start files, which zig adds
// itself. ZIG is the zig executable (default: zig on PATH).
// Build: rustc -O tools/zigcc.rs -o tools/zigcc.exe   (see tools/build-linux.ps1)
use std::process::{exit, Command};

const START_FILES: [&str; 10] = [
    "crt1.o", "rcrt1.o", "Scrt1.o", "crti.o", "crtn.o", "crtbegin.o", "crtbeginS.o", "crtbeginT.o", "crtend.o", "crtendS.o",
];

fn main() {
    let zig = std::env::var("ZIG").unwrap_or_else(|_| "zig".into());
    let target = std::env::var("ZIG_TARGET").unwrap_or_else(|_| "x86_64-linux-musl".into());
    let mut args = Vec::new();
    let mut skip = false;
    for a in std::env::args().skip(1) {
        if skip {
            skip = false;
            continue;
        }
        if a.starts_with("--target=") {
            continue;
        }
        if a == "-target" || a == "--target" {
            skip = true;
            continue;
        }
        if a.contains("self-contained") && START_FILES.iter().any(|f| a.ends_with(f)) {
            continue;
        }
        args.push(a);
    }
    let status = Command::new(&zig).arg("cc").arg("-target").arg(&target).args(&args).status();
    match status {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("zigcc: can't run {}: {}", zig, e);
            exit(1)
        }
    }
}
