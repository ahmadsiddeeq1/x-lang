//! `x build ios`: the app as an Xcode project in dist/ios (Swift and SwiftUI, iOS 17 and later). Every app uses the
//! same runtime (src/ios/*.swift); the app itself is app.json, the screens compiled by ir.rs. Xcode builds it, on a
//! Mac: dist/ios/run-simulator.sh builds it and starts it in the iPhone simulator.

use crate::android::{default_id, title_of};
use crate::ast::{Kind, Sc};
use crate::program::Program;
use serde_json::Value as J;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const VALUES_SWIFT: &str = include_str!("ios/Values.swift");
const INTERP_SWIFT: &str = include_str!("ios/Interp.swift");
const RT_SWIFT: &str = include_str!("ios/Rt.swift");
const UI_SWIFT: &str = include_str!("ios/Ui.swift");
const ICONS_SWIFT: &str = include_str!("ios/Icons.swift");
const APP_SWIFT: &str = include_str!("ios/App.swift");

/// The oldest iOS the apps run on: SwiftUI's sheets that fit their content, scroll views that refresh, and the
/// two-value onChange arrived with it.
const IOS_MIN: &str = "17.0";

pub struct Opts {
    pub api: String,
    pub id: Option<String>,
    /// The Apple team that signs builds for a phone (Xcode's Signing & Capabilities); the simulator needs none.
    pub team: Option<String>,
    pub version: Option<String>,
    pub code: Option<u32>,
    /// `x run ios`: where the dev server is, so the app picks up new screens without a new build.
    pub dev: Option<String>,
}

pub struct Built {
    pub project: PathBuf,
    pub id: String,
    /// The Xcode project, target and scheme name (`Clinic`).
    pub name: String,
}

/// An iOS bundle id: letters, digits, hyphens and dots (no underscores, unlike an Android app id).
pub fn default_ios_id(prog: &Program) -> String {
    default_id(prog).replace('_', "-")
}

fn valid_ios_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// The project's name: the app's title in letters and digits (`my_shop` is `MyShop`).
fn target_name(prog: &Program) -> String {
    let t: String = title_of(prog).chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    match t.chars().next() {
        None => "App".into(),
        Some(c) if c.is_ascii_digit() => format!("App{}", t),
        Some(_) => t,
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("can't create {}: {}", d.display(), e))?;
    }
    // unchanged files keep their times, so Xcode doesn't redo work
    if std::fs::read(path).map_or(false, |old| old == bytes) {
        return Ok(());
    }
    std::fs::write(path, bytes).map_err(|e| format!("can't write {}: {}", path.display(), e))
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A value in project.pbxproj: bare when it is a plain word, else quoted.
fn q(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/')) {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// The project's object ids: 24 hex digits from a name, so a project written again is the same file.
fn oid(label: &str) -> String {
    crate::crypto::sha256(format!("x-ios:{}", label).as_bytes()).iter().take(12).map(|b| format!("{:02X}", b)).collect()
}

// ---------------------------------------------------------------- native swift fns

fn swift_type(f: &crate::ast::Field) -> (&'static str, &'static str) {
    // (Swift type, how an argument becomes it); a fn's params have their type as written
    let named = match &f.ty {
        Some(crate::ast::TypeRef::Named(n, _)) => n.trim_end_matches('?').to_string(),
        _ => String::new(),
    };
    match (&f.kind, named.as_str()) {
        (Kind::Scalar(Sc::Text | Sc::Email | Sc::Phone | Sc::Url | Sc::Password | Sc::Color), _) | (_, "text" | "email" | "phone" | "url" | "password" | "color") => ("String", "text"),
        (Kind::Scalar(Sc::Int), _) | (_, "int") => ("Int", "int"),
        (Kind::Scalar(Sc::Num), _) | (_, "num") => ("Double", "num"),
        (Kind::Scalar(Sc::Bool), _) | (_, "bool") => ("Bool", "bool"),
        _ => ("Any?", "any"),
    }
}

fn swift_ret(t: &Option<crate::ast::TypeRef>) -> &'static str {
    match t {
        None => "Void",
        Some(crate::ast::TypeRef::Named(n, _)) => match n.trim_end_matches('?') {
            "text" | "email" | "phone" | "url" | "password" | "color" => "String?",
            "int" => "Int?",
            "num" => "Double?",
            "bool" => "Bool?",
            _ => "Any?",
        },
        Some(_) => "Any?",
    }
}

/// Natives.swift: each `native swift fn` as a throwing Swift function, its code as written (`import` lines go to
/// the top). It runs on an action's thread: `onMain { }` runs UIKit code on the main thread, `waitFor { done in }`
/// waits for a callback.
fn natives_swift(prog: &Program) -> String {
    let mut imports = BTreeSet::new();
    let mut fns = String::new();
    let mut arms = String::new();
    let mut names: Vec<&String> = prog.natives.keys().collect();
    names.sort();
    for name in names {
        let Some(n) = prog.natives[name].iter().find(|n| n.lang == "swift") else { continue };
        let Some(f) = prog.xfns.get(name) else { continue };
        let mut params = Vec::new();
        let mut args = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let (t, conv) = swift_type(p);
            let nullable = (p.nullable || matches!(&p.ty, Some(crate::ast::TypeRef::Named(n, _)) if n.ends_with('?'))) && t != "Any?";
            params.push(format!("_ `{}`: {}{}", p.name, t, if nullable { "?" } else { "" }));
            let a = format!("at(a, {})", i);
            args.push(match (conv, nullable) {
                ("any", _) => a,
                ("text", false) => format!("show({})", a),
                ("int", false) => format!("ti(num({}))", a),
                ("num", false) => format!("num({})", a),
                ("bool", false) => format!("truthy({})", a),
                ("text", true) => format!("{}.map {{ show($0) }}", a),
                ("int", true) => format!("{}.map {{ ti(num($0)) }}", a),
                ("num", true) => format!("{}.map {{ num($0) }}", a),
                _ => format!("{}.map {{ truthy($0) }}", a),
            });
        }
        let mut body = String::new();
        for l in n.code.lines() {
            let t = l.trim();
            if t.starts_with("import ") && t[7..].trim().chars().all(|c| c.is_alphanumeric() || c == '.' || c == '_') {
                imports.insert(t.to_string());
            } else {
                body.push_str("    ");
                body.push_str(l);
                body.push('\n');
            }
        }
        let rt = swift_ret(&f.ret);
        fns.push_str(&format!("private func n_{}({}) throws -> {} {{\n{}}}\n\n", name, params.join(", "), rt, body));
        let call = format!("n_{}({})", name, args.join(", "));
        let lit = serde_json::to_string(name).unwrap();
        if rt == "Void" {
            arms.push_str(&format!("        case {}:\n            try {}\n            return nil\n", lit, call));
        } else {
            arms.push_str(&format!("        case {}:\n            return try fromS({})\n", lit, call));
        }
    }
    let mut out = String::from("// Written by `x build ios`: the app's `native swift` fns.\nimport Foundation\nimport SwiftUI\nimport UIKit\n");
    for i in &imports {
        if !matches!(i.as_str(), "import Foundation" | "import SwiftUI" | "import UIKit") {
            out.push_str(i);
            out.push('\n');
        }
    }
    out.push_str(&format!(
        r#"
enum Natives {{
    static func call(_ name: String, _ a: [Any?]) throws -> Any? {{
        switch name {{
{}        default:
            return nil
        }}
    }}
}}

/// What a native fn gives, as X values: numbers as doubles, dates as times, arrays and dictionaries as X lists
/// and maps.
func fromS(_ v: Any?) -> Any? {{
    guard let v = v else {{ return nil }}
    switch v {{
    case let i as Int: return Double(i)
    case let i as Int64: return Double(i)
    case let i as Int32: return Double(i)
    case let f as Float: return Double(f)
    case let f as CGFloat: return Double(f)
    case let d as Date: return XTime(Int(d.timeIntervalSince1970 * 1000))
    case let l as [Any?]: return XList(l.map {{ fromS($0) }})
    case let m as [String: Any?]:
        let o = XMap()
        for k in m.keys.sorted() {{ o.set(k, fromS(m[k] ?? nil)) }}
        return o
    default: return v
    }}
}}

{}"#,
        arms, fns
    ));
    out
}

// ---------------------------------------------------------------- the app icon

fn hex6(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    let h: String = match h.len() {
        6 => h.to_string(),
        3 => h.chars().flat_map(|c| [c, c]).collect(),
        _ => return None,
    };
    u32::from_str_radix(&h, 16).ok()
}

fn crc32(b: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &x in b {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// A zlib stream of stored blocks: the picture isn't compressed, so no compression code is needed.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = data.chunks(65535).collect();
    if blocks.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    for (i, c) in blocks.iter().enumerate() {
        out.push(if i + 1 == blocks.len() { 1 } else { 0 });
        let n = c.len() as u16;
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(!n).to_le_bytes());
        out.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// The app icon when there's no icon.png: the brand color with a white x, as on Android; 1024 pixels square, two
/// colors (a PNG of about 130 KB).
fn default_icon(brand: u32) -> Vec<u8> {
    const N: usize = 1024;
    let (c, half, r) = (512.0f64, 200.0f64, 64.0f64);
    let dist = |px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64| -> f64 {
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt()
    };
    let mut raw = Vec::with_capacity(N * (N / 8 + 1));
    for y in 0..N {
        raw.push(0u8);
        for xb in 0..N / 8 {
            let mut byte = 0u8;
            for bit in 0..8 {
                let (px, py) = ((xb * 8 + bit) as f64 + 0.5, y as f64 + 0.5);
                let d = dist(px, py, c - half, c - half, c + half, c + half).min(dist(px, py, c + half, c - half, c - half, c + half));
                if d <= r {
                    byte |= 0x80 >> bit;
                }
            }
            raw.push(byte);
        }
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(N as u32).to_be_bytes());
    ihdr.extend_from_slice(&(N as u32).to_be_bytes());
    // one bit a pixel, from a palette of two colors
    ihdr.extend_from_slice(&[1, 3, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"PLTE", &[(brand >> 16) as u8, (brand >> 8) as u8, brand as u8, 255, 255, 255]);
    png_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    png_chunk(&mut png, b"IEND", &[]);
    png
}

/// A PNG's width and height.
fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || &b[..8] != b"\x89PNG\r\n\x1a\n" || &b[12..16] != b"IHDR" {
        return None;
    }
    Some((u32::from_be_bytes(b[16..20].try_into().ok()?), u32::from_be_bytes(b[20..24].try_into().ok()?)))
}

// ---------------------------------------------------------------- the project

fn info_plist(prog: &Program, o: &Opts, locale: &str) -> String {
    let mut extra = String::new();
    if o.api.starts_with("http://") || o.dev.is_some() {
        // plain http: for an API without TLS, and for the dev server on this network (with any other NSAllows key
        // beside it, iOS would ignore this one)
        extra.push_str("\t<key>NSAppTransportSecurity</key>\n\t<dict>\n\t\t<key>NSAllowsArbitraryLoads</key>\n\t\t<true/>\n\t</dict>\n");
    }
    if o.dev.is_some() {
        extra.push_str("\t<key>NSLocalNetworkUsageDescription</key>\n\t<string>The app loads its newest screens from x run on your computer.</string>\n");
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>{loc}</string>
	<key>CFBundleDisplayName</key>
	<string>{title}</string>
	<key>CFBundleExecutable</key>
	<string>$(EXECUTABLE_NAME)</string>
	<key>CFBundleIdentifier</key>
	<string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleLocalizations</key>
	<array>
		<string>{loc}</string>
	</array>
	<key>CFBundleName</key>
	<string>$(PRODUCT_NAME)</string>
	<key>CFBundlePackageType</key>
	<string>$(PRODUCT_BUNDLE_PACKAGE_TYPE)</string>
	<key>CFBundleShortVersionString</key>
	<string>$(MARKETING_VERSION)</string>
	<key>CFBundleVersion</key>
	<string>$(CURRENT_PROJECT_VERSION)</string>
	<key>ITSAppUsesNonExemptEncryption</key>
	<false/>
	<key>LSRequiresIPhoneOS</key>
	<true/>
{extra}	<key>UIApplicationSceneManifest</key>
	<dict>
		<key>UIApplicationSupportsMultipleScenes</key>
		<false/>
	</dict>
	<key>UIApplicationSupportsIndirectInputEvents</key>
	<true/>
	<key>UILaunchScreen</key>
	<dict/>
	<key>UISupportedInterfaceOrientations</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
	<key>UISupportedInterfaceOrientations~ipad</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationPortraitUpsideDown</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
</dict>
</plist>
"#,
        loc = xml_text(locale),
        title = xml_text(&title_of(prog)),
    )
}

const SOURCES: &[&str] = &["App.swift", "Values.swift", "Interp.swift", "Rt.swift", "Ui.swift", "Icons.swift", "Natives.swift"];

/// project.pbxproj: one app target with the runtime's sources, app.json and the asset catalog.
fn pbxproj(name: &str, id: &str, locale: &str, o: &Opts) -> String {
    let app = format!("{}.app", name);
    let fr = |f: &str| oid(&format!("file:{}", f));
    let bf = |f: &str| oid(&format!("build:{}", f));
    let (fr_app, fr_json, fr_assets, fr_plist) = (fr(&app), fr("app.json"), fr("Assets.xcassets"), fr("Info.plist"));
    let (main_group, app_group, products) = (oid("group:main"), oid("group:App"), oid("group:Products"));
    let (target, project) = (oid("target"), oid("project"));
    let (src_phase, fw_phase, res_phase) = (oid("phase:sources"), oid("phase:frameworks"), oid("phase:resources"));
    let (proj_cfgs, tgt_cfgs) = (oid("configs:project"), oid("configs:target"));
    let (proj_debug, proj_release, tgt_debug, tgt_release) = (oid("config:project:Debug"), oid("config:project:Release"), oid("config:target:Debug"), oid("config:target:Release"));

    let mut s = String::from("// !$*UTF8*$!\n{\n\tarchiveVersion = 1;\n\tclasses = {\n\t};\n\tobjectVersion = 56;\n\tobjects = {\n\n");
    s.push_str("/* Begin PBXBuildFile section */\n");
    for f in SOURCES {
        s.push_str(&format!("\t\t{} /* {} in Sources */ = {{isa = PBXBuildFile; fileRef = {} /* {} */; }};\n", bf(f), f, fr(f), f));
    }
    for f in ["app.json", "Assets.xcassets"] {
        s.push_str(&format!("\t\t{} /* {} in Resources */ = {{isa = PBXBuildFile; fileRef = {} /* {} */; }};\n", bf(f), f, fr(f), f));
    }
    s.push_str("/* End PBXBuildFile section */\n\n/* Begin PBXFileReference section */\n");
    s.push_str(&format!(
        "\t\t{} /* {} */ = {{isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = {}; sourceTree = BUILT_PRODUCTS_DIR; }};\n",
        fr_app,
        app,
        q(&app)
    ));
    for f in SOURCES {
        s.push_str(&format!("\t\t{} /* {} */ = {{isa = PBXFileReference; lastKnownFileType = sourcecode.swift; path = {}; sourceTree = \"<group>\"; }};\n", fr(f), f, f));
    }
    s.push_str(&format!("\t\t{} /* app.json */ = {{isa = PBXFileReference; lastKnownFileType = text.json; path = app.json; sourceTree = \"<group>\"; }};\n", fr_json));
    s.push_str(&format!("\t\t{} /* Assets.xcassets */ = {{isa = PBXFileReference; lastKnownFileType = folder.assetcatalog; path = Assets.xcassets; sourceTree = \"<group>\"; }};\n", fr_assets));
    s.push_str(&format!("\t\t{} /* Info.plist */ = {{isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = Info.plist; sourceTree = \"<group>\"; }};\n", fr_plist));
    s.push_str("/* End PBXFileReference section */\n\n");
    s.push_str(&format!(
        "/* Begin PBXFrameworksBuildPhase section */\n\t\t{} /* Frameworks */ = {{\n\t\t\tisa = PBXFrameworksBuildPhase;\n\t\t\tbuildActionMask = 2147483647;\n\t\t\tfiles = (\n\t\t\t);\n\t\t\trunOnlyForDeploymentPostprocessing = 0;\n\t\t}};\n/* End PBXFrameworksBuildPhase section */\n\n",
        fw_phase
    ));
    s.push_str("/* Begin PBXGroup section */\n");
    s.push_str(&format!(
        "\t\t{} = {{\n\t\t\tisa = PBXGroup;\n\t\t\tchildren = (\n\t\t\t\t{} /* App */,\n\t\t\t\t{} /* Products */,\n\t\t\t);\n\t\t\tsourceTree = \"<group>\";\n\t\t}};\n",
        main_group, app_group, products
    ));
    let mut kids = String::new();
    for f in SOURCES {
        kids.push_str(&format!("\t\t\t\t{} /* {} */,\n", fr(f), f));
    }
    kids.push_str(&format!("\t\t\t\t{} /* app.json */,\n\t\t\t\t{} /* Assets.xcassets */,\n\t\t\t\t{} /* Info.plist */,\n", fr_json, fr_assets, fr_plist));
    s.push_str(&format!(
        "\t\t{} /* App */ = {{\n\t\t\tisa = PBXGroup;\n\t\t\tchildren = (\n{}\t\t\t);\n\t\t\tpath = App;\n\t\t\tsourceTree = \"<group>\";\n\t\t}};\n",
        app_group, kids
    ));
    s.push_str(&format!(
        "\t\t{} /* Products */ = {{\n\t\t\tisa = PBXGroup;\n\t\t\tchildren = (\n\t\t\t\t{} /* {} */,\n\t\t\t);\n\t\t\tname = Products;\n\t\t\tsourceTree = \"<group>\";\n\t\t}};\n",
        products, fr_app, app
    ));
    s.push_str("/* End PBXGroup section */\n\n");
    s.push_str(&format!(
        "/* Begin PBXNativeTarget section */\n\t\t{t} /* {n} */ = {{\n\t\t\tisa = PBXNativeTarget;\n\t\t\tbuildConfigurationList = {tc} /* Build configuration list for PBXNativeTarget \"{n}\" */;\n\t\t\tbuildPhases = (\n\t\t\t\t{sp} /* Sources */,\n\t\t\t\t{fp} /* Frameworks */,\n\t\t\t\t{rp} /* Resources */,\n\t\t\t);\n\t\t\tbuildRules = (\n\t\t\t);\n\t\t\tdependencies = (\n\t\t\t);\n\t\t\tname = {qn};\n\t\t\tproductName = {qn};\n\t\t\tproductReference = {fa} /* {app} */;\n\t\t\tproductType = \"com.apple.product-type.application\";\n\t\t}};\n/* End PBXNativeTarget section */\n\n",
        t = target,
        n = name,
        qn = q(name),
        tc = tgt_cfgs,
        sp = src_phase,
        fp = fw_phase,
        rp = res_phase,
        fa = fr_app,
        app = app
    ));
    s.push_str(&format!(
        "/* Begin PBXProject section */\n\t\t{p} /* Project object */ = {{\n\t\t\tisa = PBXProject;\n\t\t\tattributes = {{\n\t\t\t\tBuildIndependentTargetsInParallel = 1;\n\t\t\t\tLastSwiftUpdateCheck = 1500;\n\t\t\t\tLastUpgradeCheck = 1500;\n\t\t\t\tTargetAttributes = {{\n\t\t\t\t\t{t} = {{\n\t\t\t\t\t\tCreatedOnToolsVersion = 15.0;\n\t\t\t\t\t}};\n\t\t\t\t}};\n\t\t\t}};\n\t\t\tbuildConfigurationList = {pc} /* Build configuration list for PBXProject \"{n}\" */;\n\t\t\tcompatibilityVersion = \"Xcode 14.0\";\n\t\t\tdevelopmentRegion = {loc};\n\t\t\thasScannedForEncodings = 0;\n\t\t\tknownRegions = (\n\t\t\t\t{loc},\n\t\t\t\tBase,\n\t\t\t);\n\t\t\tmainGroup = {mg};\n\t\t\tproductRefGroup = {pg} /* Products */;\n\t\t\tprojectDirPath = \"\";\n\t\t\tprojectRoot = \"\";\n\t\t\ttargets = (\n\t\t\t\t{t} /* {n} */,\n\t\t\t);\n\t\t}};\n/* End PBXProject section */\n\n",
        p = project,
        t = target,
        pc = proj_cfgs,
        n = name,
        loc = q(locale),
        mg = main_group,
        pg = products
    ));
    s.push_str(&format!(
        "/* Begin PBXResourcesBuildPhase section */\n\t\t{} /* Resources */ = {{\n\t\t\tisa = PBXResourcesBuildPhase;\n\t\t\tbuildActionMask = 2147483647;\n\t\t\tfiles = (\n\t\t\t\t{} /* Assets.xcassets in Resources */,\n\t\t\t\t{} /* app.json in Resources */,\n\t\t\t);\n\t\t\trunOnlyForDeploymentPostprocessing = 0;\n\t\t}};\n/* End PBXResourcesBuildPhase section */\n\n",
        res_phase,
        bf("Assets.xcassets"),
        bf("app.json")
    ));
    let mut files = String::new();
    for f in SOURCES {
        files.push_str(&format!("\t\t\t\t{} /* {} in Sources */,\n", bf(f), f));
    }
    s.push_str(&format!(
        "/* Begin PBXSourcesBuildPhase section */\n\t\t{} /* Sources */ = {{\n\t\t\tisa = PBXSourcesBuildPhase;\n\t\t\tbuildActionMask = 2147483647;\n\t\t\tfiles = (\n{}\t\t\t);\n\t\t\trunOnlyForDeploymentPostprocessing = 0;\n\t\t}};\n/* End PBXSourcesBuildPhase section */\n\n",
        src_phase, files
    ));

    let config = |oid: &str, cfg: &str, settings: &[(&str, String)]| -> String {
        let mut b = String::new();
        for (k, v) in settings {
            b.push_str(&format!("\t\t\t\t{} = {};\n", k, v));
        }
        format!("\t\t{} /* {} */ = {{\n\t\t\tisa = XCBuildConfiguration;\n\t\t\tbuildSettings = {{\n{}\t\t\t}};\n\t\t\tname = {};\n\t\t}};\n", oid, cfg, b, cfg)
    };
    let list = |v: &[&str]| -> String {
        let mut b = String::from("(\n");
        for x in v {
            b.push_str(&format!("\t\t\t\t\t{},\n", q(x)));
        }
        b.push_str("\t\t\t\t)");
        b
    };
    let common: Vec<(&str, String)> = vec![
        ("ALWAYS_SEARCH_USER_PATHS", "NO".into()),
        ("CLANG_ENABLE_MODULES", "YES".into()),
        ("CLANG_ENABLE_OBJC_ARC", "YES".into()),
        ("COPY_PHASE_STRIP", "NO".into()),
        ("ENABLE_STRICT_OBJC_MSGSEND", "YES".into()),
        ("ENABLE_USER_SCRIPT_SANDBOXING", "YES".into()),
        ("GCC_C_LANGUAGE_STANDARD", "gnu17".into()),
        ("GCC_NO_COMMON_BLOCKS", "YES".into()),
        ("IPHONEOS_DEPLOYMENT_TARGET", IOS_MIN.into()),
        ("SDKROOT", "iphoneos".into()),
    ];
    let mut pd = common.clone();
    pd.extend([
        ("DEBUG_INFORMATION_FORMAT", "dwarf".to_string()),
        ("ENABLE_TESTABILITY", "YES".into()),
        ("GCC_DYNAMIC_NO_PIC", "NO".into()),
        ("GCC_OPTIMIZATION_LEVEL", "0".into()),
        ("GCC_PREPROCESSOR_DEFINITIONS", list(&["DEBUG=1", "$(inherited)"])),
        ("MTL_ENABLE_DEBUG_INFO", "INCLUDE_SOURCE".into()),
        ("ONLY_ACTIVE_ARCH", "YES".into()),
        ("SWIFT_ACTIVE_COMPILATION_CONDITIONS", q("DEBUG $(inherited)")),
        ("SWIFT_OPTIMIZATION_LEVEL", q("-Onone")),
    ]);
    let mut pr = common;
    pr.extend([
        ("DEBUG_INFORMATION_FORMAT", q("dwarf-with-dsym")),
        ("ENABLE_NS_ASSERTIONS", "NO".into()),
        ("MTL_ENABLE_DEBUG_INFO", "NO".into()),
        ("SWIFT_COMPILATION_MODE", "wholemodule".into()),
        ("SWIFT_OPTIMIZATION_LEVEL", q("-O")),
        ("VALIDATE_PRODUCT", "YES".into()),
    ]);
    let mut tgt: Vec<(&str, String)> = vec![
        ("ASSETCATALOG_COMPILER_APPICON_NAME", "AppIcon".into()),
        ("CODE_SIGN_STYLE", "Automatic".into()),
        ("CURRENT_PROJECT_VERSION", q(&o.code.unwrap_or(1).to_string())),
    ];
    if let Some(team) = &o.team {
        tgt.push(("DEVELOPMENT_TEAM", q(team)));
    }
    tgt.extend([
        ("ENABLE_PREVIEWS", "NO".to_string()),
        ("GENERATE_INFOPLIST_FILE", "NO".into()),
        ("INFOPLIST_FILE", "App/Info.plist".into()),
        ("LD_RUNPATH_SEARCH_PATHS", list(&["$(inherited)", "@executable_path/Frameworks"])),
        ("MARKETING_VERSION", q(o.version.as_deref().unwrap_or("1.0"))),
        ("PRODUCT_BUNDLE_IDENTIFIER", q(id)),
        ("PRODUCT_NAME", q("$(TARGET_NAME)")),
        ("SWIFT_EMIT_LOC_STRINGS", "NO".into()),
        ("SWIFT_VERSION", "5.0".into()),
        ("TARGETED_DEVICE_FAMILY", q("1,2")),
    ]);
    s.push_str("/* Begin XCBuildConfiguration section */\n");
    s.push_str(&config(&proj_debug, "Debug", &pd));
    s.push_str(&config(&proj_release, "Release", &pr));
    s.push_str(&config(&tgt_debug, "Debug", &tgt));
    s.push_str(&config(&tgt_release, "Release", &tgt));
    s.push_str("/* End XCBuildConfiguration section */\n\n");
    let cfg_list = |oid: &str, what: &str, d: &str, r: &str| -> String {
        format!(
            "\t\t{} /* Build configuration list for {} \"{}\" */ = {{\n\t\t\tisa = XCConfigurationList;\n\t\t\tbuildConfigurations = (\n\t\t\t\t{} /* Debug */,\n\t\t\t\t{} /* Release */,\n\t\t\t);\n\t\t\tdefaultConfigurationIsVisible = 0;\n\t\t\tdefaultConfigurationName = Release;\n\t\t}};\n",
            oid, what, name, d, r
        )
    };
    s.push_str("/* Begin XCConfigurationList section */\n");
    s.push_str(&cfg_list(&proj_cfgs, "PBXProject", &proj_debug, &proj_release));
    s.push_str(&cfg_list(&tgt_cfgs, "PBXNativeTarget", &tgt_debug, &tgt_release));
    s.push_str("/* End XCConfigurationList section */\n");
    s.push_str(&format!("\t}};\n\trootObject = {} /* Project object */;\n}}\n", project));
    s
}

/// The shared scheme, which `xcodebuild -scheme` needs (Xcode makes one only when the project is opened).
fn scheme(name: &str) -> String {
    let rf = |i: &str| {
        format!(
            "{i}<BuildableReference\n{i}   BuildableIdentifier = \"primary\"\n{i}   BlueprintIdentifier = \"{t}\"\n{i}   BuildableName = \"{n}.app\"\n{i}   BlueprintName = \"{n}\"\n{i}   ReferencedContainer = \"container:{n}.xcodeproj\">\n{i}</BuildableReference>\n",
            i = i,
            t = oid("target"),
            n = xml_text(name)
        )
    };
    let (r, inner) = (rf("            "), rf("         "));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Scheme
   LastUpgradeVersion = "1500"
   version = "1.7">
   <BuildAction
      parallelizeBuildables = "YES"
      buildImplicitDependencies = "YES">
      <BuildActionEntries>
         <BuildActionEntry
            buildForTesting = "YES"
            buildForRunning = "YES"
            buildForProfiling = "YES"
            buildForArchiving = "YES"
            buildForAnalyzing = "YES">
{r}         </BuildActionEntry>
      </BuildActionEntries>
   </BuildAction>
   <TestAction
      buildConfiguration = "Debug"
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      shouldUseLaunchSchemeArgsEnv = "YES"
      shouldAutocreateTestPlan = "YES">
   </TestAction>
   <LaunchAction
      buildConfiguration = "Debug"
      selectedDebuggerIdentifier = "Xcode.DebuggerFoundation.Debugger.LLDB"
      selectedLauncherIdentifier = "Xcode.DebuggerFoundation.Launcher.LLDB"
      launchStyle = "0"
      useCustomWorkingDirectory = "NO"
      ignoresPersistentStateOnLaunch = "NO"
      debugDocumentVersioning = "YES"
      debugServiceExtension = "internal"
      allowLocationSimulation = "YES">
      <BuildableProductRunnable
         runnableDebuggingMode = "0">
{inner}      </BuildableProductRunnable>
   </LaunchAction>
   <ProfileAction
      buildConfiguration = "Release"
      shouldUseLaunchSchemeArgsEnv = "YES"
      savedToolIdentifier = ""
      useCustomWorkingDirectory = "NO"
      debugDocumentVersioning = "YES">
      <BuildableProductRunnable
         runnableDebuggingMode = "0">
{inner}      </BuildableProductRunnable>
   </ProfileAction>
   <AnalyzeAction
      buildConfiguration = "Debug">
   </AnalyzeAction>
   <ArchiveAction
      buildConfiguration = "Release"
      revealArchiveInOrganizer = "YES">
   </ArchiveAction>
</Scheme>
"#
    )
}

/// run-simulator.sh: on a Mac with Xcode, builds the app for the iPhone simulator and starts it there (a booted
/// simulator, else the first iPhone simulator). Errors print as Xcode gives them.
fn run_script(name: &str, id: &str) -> String {
    format!(
        r#"#!/bin/sh
# Written by `x build ios`: builds the app for the iPhone simulator and starts it there (macOS, Xcode 15 or later).
set -e
cd "$(dirname "$0")"
DEV=$(xcrun simctl list devices booted | grep -E 'iPhone|iPad' | grep -m1 -oE '[0-9A-F]{{8}}-[0-9A-F]{{4}}-[0-9A-F]{{4}}-[0-9A-F]{{4}}-[0-9A-F]{{12}}' || true)
if [ -z "$DEV" ]; then
  DEV=$(xcrun simctl list devices available | grep -m1 'iPhone' | grep -oE '[0-9A-F]{{8}}-[0-9A-F]{{4}}-[0-9A-F]{{4}}-[0-9A-F]{{4}}-[0-9A-F]{{12}}' || true)
  if [ -z "$DEV" ]; then
    echo "No iPhone simulator: add one in Xcode (Window > Devices and Simulators), or install an iOS runtime (Xcode > Settings > Components)."
    exit 1
  fi
  xcrun simctl boot "$DEV"
fi
open -a Simulator
echo "Building {name} for the simulator..."
xcodebuild -quiet -project "{name}.xcodeproj" -scheme "{name}" -configuration Debug -destination "id=$DEV" -derivedDataPath build CODE_SIGNING_ALLOWED=NO build
xcrun simctl install "$DEV" "build/Build/Products/Debug-iphonesimulator/{name}.app"
xcrun simctl launch "$DEV" "{id}"
echo "Started {id} in the simulator."
"#
    )
}

fn write_project(prog: &Program, root: &Path, o: &Opts, id: &str) -> Result<Built, String> {
    let proj = root.join("dist").join("ios");
    let name = target_name(prog);
    let built = crate::ir::build(prog, "ios", "swift", o.api.trim_end_matches('/'));
    for w in &built.warnings {
        println!("ios: {}", w);
    }
    let mut desc: J = serde_json::from_str(&built.json).map_err(|e| format!("ios: bad app description: {}", e))?;
    if let (Some(d), Some(obj)) = (&o.dev, desc.as_object_mut()) {
        obj.insert("dev".into(), J::String(d.clone()));
    }
    let locale = desc.get("locale").and_then(|v| v.as_str()).unwrap_or("en").to_string();
    let brand = desc.pointer("/colors/brand").and_then(|v| v.as_str()).and_then(hex6).unwrap_or(0x6C3BFF);

    let app = proj.join("App");
    write(&app.join("App.swift"), APP_SWIFT.as_bytes())?;
    write(&app.join("Values.swift"), VALUES_SWIFT.as_bytes())?;
    write(&app.join("Interp.swift"), INTERP_SWIFT.as_bytes())?;
    write(&app.join("Rt.swift"), RT_SWIFT.as_bytes())?;
    write(&app.join("Ui.swift"), UI_SWIFT.as_bytes())?;
    write(&app.join("Icons.swift"), ICONS_SWIFT.as_bytes())?;
    write(&app.join("Natives.swift"), natives_swift(prog).as_bytes())?;
    write(&app.join("app.json"), serde_json::to_string(&desc).unwrap().as_bytes())?;
    write(&app.join("Info.plist"), info_plist(prog, o, &locale).as_bytes())?;

    // the asset catalog: the app icon (icon.png beside the sources when it is 1024 pixels square, else the
    // brand color with a white x)
    let assets = app.join("Assets.xcassets");
    write(&assets.join("Contents.json"), b"{\n  \"info\" : {\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }\n}\n")?;
    let icon_set = assets.join("AppIcon.appiconset");
    let mut icon = None;
    if let Ok(b) = std::fs::read(root.join("icon.png")) {
        match png_size(&b) {
            Some((1024, 1024)) => icon = Some(b),
            Some((w, h)) => println!("ios: icon.png is {}x{}; iOS wants 1024x1024, so the app gets the default icon", w, h),
            None => println!("ios: icon.png isn't a PNG, so the app gets the default icon"),
        }
    }
    write(&icon_set.join("icon.png"), &icon.unwrap_or_else(|| default_icon(brand)))?;
    write(
        &icon_set.join("Contents.json"),
        b"{\n  \"images\" : [\n    {\n      \"filename\" : \"icon.png\",\n      \"idiom\" : \"universal\",\n      \"platform\" : \"ios\",\n      \"size\" : \"1024x1024\"\n    }\n  ],\n  \"info\" : {\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }\n}\n",
    )?;

    let xp = proj.join(format!("{}.xcodeproj", name));
    write(&xp.join("project.pbxproj"), pbxproj(&name, id, &locale, o).as_bytes())?;
    write(&xp.join("xcshareddata").join("xcschemes").join(format!("{}.xcscheme", name)), scheme(&name).as_bytes())?;
    write(&proj.join("run-simulator.sh"), run_script(&name, id).as_bytes())?;
    write(&proj.join(".gitignore"), b"build/\nxcuserdata/\n*.xcuserstate\n")?;
    Ok(Built { project: proj, id: id.to_string(), name })
}

pub fn build(prog: &Program, root: &Path, o: &Opts) -> Result<Built, String> {
    if !crate::web::has_screens(prog) {
        return Err("x build ios: the app has no screens".into());
    }
    let id = o.id.clone().unwrap_or_else(|| default_ios_id(prog));
    if !valid_ios_id(&id) {
        return Err(format!("x build ios: '{}' isn't a bundle id; use letters, digits, hyphens and dots, like com.example.{}", id, default_ios_id(prog).rsplit('.').next().unwrap_or("app")));
    }
    if let Some(t) = &o.team {
        if t.len() != 10 || !t.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(format!("x build ios: '{}' isn't a team id (10 letters and digits, from developer.apple.com under Membership)", t));
        }
    }
    write_project(prog, root, o, &id)
}

/// What to do with the project: it builds on a Mac.
pub fn next_steps(b: &Built) {
    println!(
        "ios: an Xcode project (iOS {} and later). On a Mac with Xcode 15 or later, in {}:\n  sh run-simulator.sh          builds it and starts it in the iPhone simulator\n  open {}.xcodeproj    to run it from Xcode, on the simulator or a phone (set the team under Signing)",
        IOS_MIN,
        b.project.display(),
        b.name
    );
}

/// `x run ios` on a Mac: the simulator script, run once the project is written.
pub fn run_simulator(b: &Built) -> Result<(), String> {
    let st = std::process::Command::new("sh").arg(b.project.join("run-simulator.sh")).status().map_err(|e| format!("x run ios: can't run the simulator script: {}", e))?;
    if st.success() {
        Ok(())
    } else {
        Err("x run ios: the simulator build failed (its errors are above)".into())
    }
}

/// This machine's address on its network (the route out picks the interface; nothing is sent), for a phone or a
/// simulator on another Mac to reach `x run`.
pub fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    if ip.is_unspecified() || ip.is_loopback() {
        None
    } else {
        Some(ip.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_a_png() {
        let png = default_icon(0x6C3BFF);
        assert_eq!(png_size(&png), Some((1024, 1024)));
        // a stored zlib stream ends with the Adler-32 of the rows
        assert!(png.len() > 130_000 && png.len() < 140_000);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn ids() {
        assert!(valid_ios_id("dev.x.my-shop"));
        assert!(!valid_ios_id("dev.x.my_shop"));
        assert!(!valid_ios_id("shop"));
        assert_eq!(q("dev.x.clinic"), "dev.x.clinic");
        assert_eq!(q("$(TARGET_NAME)"), "\"$(TARGET_NAME)\"");
        assert_eq!(oid("target").len(), 24);
        assert_ne!(oid("target"), oid("project"));
    }
}
