# Builds x for Linux (x86-64, static) on Windows and puts it next to x.exe as x-linux-x64, where
# `x build --os linux` and `x deploy` look for it. Run it again after changing x.
# Needs the Rust target (rustup target add x86_64-unknown-linux-musl) and zig
# (https://ziglang.org/download/) on PATH, or $env:ZIG set to zig.exe.
$tools = $PSScriptRoot
$root = Split-Path -Parent $tools
if (-not $env:ZIG) {
    $zig = Get-Command zig -ErrorAction SilentlyContinue
    if (-not $zig) {
        Write-Error 'zig was not found: put it on PATH, or set $env:ZIG to zig.exe'
        exit 1
    }
    $env:ZIG = $zig.Source
}
# zig as the C compiler and linker, with Rust's target names translated (tools/zigcc.rs)
rustc -O "$tools\zigcc.rs" -o "$tools\zigcc.exe"
if ($LASTEXITCODE -ne 0) { exit 1 }
Remove-Item "$tools\zigcc.pdb" -ErrorAction SilentlyContinue
$env:CC_x86_64_unknown_linux_musl = "$tools\zigcc.exe"
$env:AR_x86_64_unknown_linux_musl = "$tools\zigar.cmd"
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = "$tools\zigcc.exe"
cargo build --release --target x86_64-unknown-linux-musl --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE -ne 0) { exit 1 }
New-Item -ItemType Directory -Force "$root\target\release" | Out-Null
Copy-Item "$root\target\x86_64-unknown-linux-musl\release\x" "$root\target\release\x-linux-x64" -Force -ErrorAction Stop
Write-Output "built $root\target\release\x-linux-x64"
