//! `x build android`: the app as an Android project in dist/android (Kotlin and Jetpack Compose), built into an
//! APK when this machine has the Android SDK, a JDK and Gradle. Every app uses the same runtime (src/android/*.kt);
//! the app itself is assets/app.json, the screens compiled by ir.rs.

use crate::ast::{Kind, Sc};
use crate::program::Program;
use serde_json::Value as J;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const VALUES_KT: &str = include_str!("android/Values.kt");
const INTERP_KT: &str = include_str!("android/Interp.kt");
const UI_KT: &str = include_str!("android/Ui.kt");
const MAIN_KT: &str = include_str!("android/MainActivity.kt");
/// The Material icons the app can use: Kotlin names, one a line; `>` marks the ones that turn around in
/// right-to-left languages.
const ICONS: &str = include_str!("android/icons.txt");

const AGP: &str = "9.2.1";
const KOTLIN: &str = "2.4.0";
const GRADLE: &str = "9.6.0";

pub struct Opts {
    pub api: String,
    pub id: Option<String>,
    pub release: bool,
    pub bundle: bool,
    pub version: Option<String>,
    pub code: Option<u32>,
    /// `x run android`: where the dev server is, so the app picks up new screens without a new build.
    pub dev: Option<String>,
}

pub struct Built {
    pub project: PathBuf,
    pub apk: Option<PathBuf>,
    pub id: String,
}

fn app_name(prog: &Program) -> String {
    if prog.app.name.is_empty() {
        "app".into()
    } else {
        prog.app.name.clone()
    }
}

/// `dev.x.<name>`: letters, digits and underscores; no part starts with a digit.
pub fn default_id(prog: &Program) -> String {
    let mut n: String = app_name(prog).to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if n.chars().next().map_or(true, |c| c.is_ascii_digit()) {
        n.insert(0, 'a');
    }
    format!("dev.x.{}", n)
}

pub(crate) fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 2
        && parts.iter().all(|p| {
            !p.is_empty() && p.chars().next().map_or(false, |c| c.is_ascii_alphabetic()) && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

pub(crate) fn title_of(prog: &Program) -> String {
    let n = app_name(prog);
    let mut t = String::new();
    for (i, w) in n.split(|c: char| c == '_' || c == '-').filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            t.push(' ');
        }
        let mut cs = w.chars();
        if let Some(f) = cs.next() {
            t.extend(f.to_uppercase());
            t.push_str(cs.as_str());
        }
    }
    t
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "\\'").replace('"', "\\\"")
}

fn kt_str(s: &str) -> String {
    serde_json::to_string(s).unwrap().replace('$', "\\$")
}

// ---------------------------------------------------------------- icons

fn pascal(name: &str) -> Option<String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return None;
    }
    let mut out = String::new();
    for part in name.split('_').filter(|p| !p.is_empty()) {
        let mut cs = part.chars();
        if let Some(f) = cs.next() {
            out.extend(f.to_uppercase());
            out.push_str(cs.as_str());
        }
    }
    if out.chars().next().map_or(false, |c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    Some(out)
}

fn strings(v: &J, out: &mut BTreeSet<String>) {
    match v {
        J::String(s) => {
            if s.len() <= 40 {
                out.insert(s.clone());
            }
        }
        J::Array(a) => a.iter().for_each(|x| strings(x, out)),
        J::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// Icons2.kt: the icons the app names (any text in it that is an icon's name), so the APK carries only those.
/// `flag_outlined`, `send_rounded`: names in Flutter's style draw the plain icon (the web does the same).
pub(crate) fn icon_base(name: &str) -> &str {
    for suf in ["_outlined", "_outline", "_rounded", "_sharp", "_filled"] {
        if let Some(b) = name.strip_suffix(suf) {
            if !b.is_empty() {
                return b;
            }
        }
    }
    name
}

/// Icon names are Material Symbols names (the web draws them with that font). Android's icons are the older
/// Material Icons set, which lacks the newer names: these draw the nearest older icon.
const ICON_ALIASES: &[(&str, &str)] = &[
    ("keep", "push_pin"), ("keep_off", "push_pin"), ("keep_public", "push_pin"), ("note_stack", "sticky_note_2"),
    ("note_stack_add", "note_add"), ("copy", "content_copy"), ("stethoscope", "medical_services"), ("stacks", "layers"),
    ("home_app_logo", "home"), ("family_home", "home"), ("person_edit", "manage_accounts"), ("person_check", "how_to_reg"),
    ("person_cancel", "person_remove"), ("partner_exchange", "handshake"), ("encrypted", "lock"), ("passkey", "key"),
    ("edit_square", "edit_note"), ("ink_pen", "edit"), ("stylus", "edit"), ("signature", "draw"), ("heart_plus", "favorite"),
    ("event_upcoming", "event"), ("progress_activity", "autorenew"), ("lab_profile", "science"), ("experiment", "science"),
    ("neurology", "psychology"), ("cardiology", "monitor_heart"), ("dentistry", "medical_services"), ("dermatology", "face"),
    ("pediatrics", "child_care"), ("clinical_notes", "description"), ("prescriptions", "receipt_long"), ("skillet", "restaurant"),
    ("grocery", "local_grocery_store"), ("nutrition", "restaurant"), ("orders", "receipt_long"), ("package_2", "inventory_2"),
    ("barcode", "qr_code"), ("contract", "description"), ("news", "newspaper"), ("book_2", "book"), ("book_5", "book"),
    ("draft", "insert_drive_file"), ("partly_cloudy_day", "wb_cloudy"), ("sunny", "wb_sunny"), ("rainy", "umbrella"),
    ("distance", "straighten"), ("mode_off_on", "power_settings_new"), ("sentiment_calm", "sentiment_satisfied"),
    ("sync_saved_locally", "sync"), ("feature_search", "manage_search"), ("video_replies", "video_library"),
];

fn icons_kt(desc: &J) -> String {
    let mut plain = BTreeSet::new();
    let mut mirrored = BTreeSet::new();
    for l in ICONS.lines() {
        if let Some(n) = l.strip_prefix('>') {
            mirrored.insert(n.trim());
        } else if !l.trim().is_empty() {
            plain.insert(l.trim());
        }
    }
    let mut used = BTreeSet::new();
    strings(desc, &mut used);
    for n in ["error", "image", "explore_off", "inbox", "search", "close"] {
        used.insert(n.to_string());
    }
    // each name the app uses, as the icon it draws: the name as written, without a Flutter-style suffix,
    // then the nearest older icon for a newer Symbols name (Icons2.get follows the same steps)
    let mut arms = BTreeSet::new();
    for name in &used {
        let base = icon_base(name);
        let mut tries = vec![name.as_str(), base];
        if let Some((_, b)) = ICON_ALIASES.iter().find(|(a, _)| *a == base) {
            tries.push(b);
        }
        for t in tries {
            let Some(k) = pascal(t) else { continue };
            let v = if mirrored.contains(k.as_str()) {
                format!("Icons.AutoMirrored.Outlined.{}", k)
            } else if plain.contains(k.as_str()) {
                format!("Icons.Outlined.{}", k)
            } else {
                continue;
            };
            arms.insert(format!("        {} -> {}\n", kt_str(t), v));
            break;
        }
    }
    let aliases: Vec<String> = ICON_ALIASES.iter().map(|(a, b)| format!("{} to {}", kt_str(a), kt_str(b))).collect();
    format!(
        "// Written by `x build android`: the icons this app names.\npackage x.app\n\nimport androidx.compose.material.icons.Icons\nimport androidx.compose.material.icons.automirrored.outlined.*\nimport androidx.compose.material.icons.outlined.*\nimport androidx.compose.ui.graphics.vector.ImageVector\n\nobject Icons2 {{\n    private val ALIAS = mapOf({})\n\n    fun get(name: String): ImageVector? {{\n        pick(name)?.let {{ return it }}\n        var b = name\n        for (s in listOf(\"_outlined\", \"_outline\", \"_rounded\", \"_sharp\", \"_filled\")) if (name.length > s.length && name.endsWith(s)) {{ b = name.dropLast(s.length); break }}\n        pick(b)?.let {{ return it }}\n        return ALIAS[b]?.let {{ pick(it) }}\n    }}\n\n    // in dev (`x run android`) an icon added since the build is found by name, as the debug build has them all\n    private fun pick(n: String): ImageVector? = known(n) ?: if (A.dev != null) Reflect.icon(n) else null\n\n    private fun known(n: String): ImageVector? = when (n) {{\n{}        else -> null\n    }}\n}}\n",
        aliases.join(", "),
        arms.into_iter().collect::<String>()
    )
}

// ---------------------------------------------------------------- native kotlin fns

fn kt_type(f: &crate::ast::Field) -> (&'static str, &'static str) {
    // (Kotlin type, how an argument becomes it); a fn's params have their type as written
    let named = match &f.ty {
        Some(crate::ast::TypeRef::Named(n, _)) => n.trim_end_matches('?').to_string(),
        _ => String::new(),
    };
    match (&f.kind, named.as_str()) {
        (Kind::Scalar(Sc::Text | Sc::Email | Sc::Phone | Sc::Url | Sc::Password | Sc::Color), _) | (_, "text" | "email" | "phone" | "url" | "password" | "color") => ("String", "text"),
        (Kind::Scalar(Sc::Int), _) | (_, "int") => ("Long", "long"),
        (Kind::Scalar(Sc::Num), _) | (_, "num") => ("Double", "num"),
        (Kind::Scalar(Sc::Bool), _) | (_, "bool") => ("Boolean", "bool"),
        _ => ("Any?", "any"),
    }
}

fn ret_type(t: &Option<crate::ast::TypeRef>) -> &'static str {
    match t {
        None => "Unit",
        Some(crate::ast::TypeRef::Named(n, _)) => match n.trim_end_matches('?') {
            "text" | "email" | "phone" | "url" | "password" | "color" => "String?",
            "int" => "Long?",
            "num" => "Double?",
            "bool" => "Boolean?",
            _ => "Any?",
        },
        Some(_) => "Any?",
    }
}

/// Natives.kt: each `native kotlin fn` as a suspend fun, its code as written (`import` lines go to the top);
/// `context` is the app and `activity` the screen.
fn natives_kt(prog: &Program) -> String {
    let mut imports = BTreeSet::new();
    let mut fns = String::new();
    let mut arms = String::new();
    let mut names: Vec<&String> = prog.natives.keys().collect();
    names.sort();
    for name in names {
        let Some(n) = prog.natives[name].iter().find(|n| n.lang == "kotlin") else { continue };
        let Some(f) = prog.xfns.get(name) else { continue };
        let mut params = Vec::new();
        let mut args = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let (t, conv) = kt_type(p);
            let nullable = (p.nullable || matches!(&p.ty, Some(crate::ast::TypeRef::Named(n, _)) if n.ends_with('?'))) && t != "Any?";
            params.push(format!("{}: {}{}", p.name, t, if nullable { "?" } else { "" }));
            let a = format!("a.getOrNull({})", i);
            args.push(match (conv, nullable) {
                ("any", _) => a,
                ("text", false) => format!("show({})", a),
                ("long", false) => format!("num({}).toLong()", a),
                ("num", false) => format!("num({})", a),
                ("bool", false) => format!("truthy({})", a),
                ("text", true) => format!("{}?.let {{ show(it) }}", a),
                ("long", true) => format!("{}?.let {{ num(it).toLong() }}", a),
                ("num", true) => format!("{}?.let {{ num(it) }}", a),
                _ => format!("{}?.let {{ truthy(it) }}", a),
            });
        }
        let mut body = String::new();
        for l in n.code.lines() {
            let t = l.trim();
            if t.starts_with("import ") && t[7..].trim().chars().all(|c| c.is_alphanumeric() || c == '.' || c == '_' || c == '*') {
                imports.insert(t.to_string());
            } else {
                body.push_str("    ");
                body.push_str(l);
                body.push('\n');
            }
        }
        let rt = ret_type(&f.ret);
        fns.push_str(&format!(
            "@Suppress(\"UNUSED_VARIABLE\", \"UNUSED_PARAMETER\")\nprivate suspend fun n_{}({}): {} {{\n    val context = Rt.ctx\n    val activity = Rt.activity\n{}}}\n\n",
            name,
            params.join(", "),
            rt,
            body
        ));
        arms.push_str(&format!("        {} -> fromK(n_{}({}))\n", kt_str(name), name, args.join(", ")));
    }
    let mut out = String::from("// Written by `x build android`: the app's `native kotlin` fns.\npackage x.app\n\n");
    for i in &imports {
        out.push_str(i);
        out.push('\n');
    }
    out.push_str(&format!(
        "\nobject Natives {{\n    suspend fun call(name: String, a: List<Any?>): Any? = when (name) {{\n{}        else -> null\n    }}\n}}\n\n/** What a native fn gives, as X values: numbers as doubles, lists and maps as X's. */\nfun fromK(v: Any?): Any? = when (v) {{\n    null, Unit -> null\n    is Number -> v.toDouble()\n    is List<*> -> v.map {{ fromK(it) }}.toMutableList()\n    is Map<*, *> -> LinkedHashMap<String, Any?>().also {{ m -> v.forEach {{ (k, x) -> m[k.toString()] = fromK(x) }} }}\n    else -> v\n}}\n\n{}",
        arms, fns
    ));
    out
}

// ---------------------------------------------------------------- the project

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("can't create {}: {}", d.display(), e))?;
    }
    // unchanged files keep their times, so Gradle doesn't redo work
    if std::fs::read(path).map_or(false, |old| old == text.as_bytes()) {
        return Ok(());
    }
    std::fs::write(path, text).map_err(|e| format!("can't write {}: {}", path.display(), e))
}

fn hex6(s: &str) -> Option<String> {
    let h = s.trim().trim_start_matches('#');
    match h.len() {
        6 if h.chars().all(|c| c.is_ascii_hexdigit()) => Some(h.to_uppercase()),
        3 if h.chars().all(|c| c.is_ascii_hexdigit()) => Some(h.chars().flat_map(|c| [c, c]).collect::<String>().to_uppercase()),
        _ => None,
    }
}

fn write_project(prog: &Program, root: &Path, o: &Opts, desc_json: &str, id: &str, sdk: Option<&Path>) -> Result<PathBuf, String> {
    let proj = root.join("dist").join("android");
    let name = app_name(prog);
    let mut desc: J = serde_json::from_str(desc_json).map_err(|e| format!("android: bad app description: {}", e))?;
    if let (Some(d), Some(obj)) = (&o.dev, desc.as_object_mut()) {
        obj.insert("dev".into(), J::String(d.clone()));
    }
    let brand = desc.pointer("/colors/brand").and_then(|v| v.as_str()).and_then(hex6).unwrap_or_else(|| "6C3BFF".into());
    let cleartext = o.api.starts_with("http://") || o.dev.is_some();
    let version = o.version.clone().unwrap_or_else(|| "1.0".into());
    let code = o.code.unwrap_or(1);

    write(&proj.join("settings.gradle.kts"), &format!(
        "pluginManagement {{\n    repositories {{ google(); mavenCentral(); gradlePluginPortal() }}\n}}\ndependencyResolutionManagement {{\n    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)\n    repositories {{ google(); mavenCentral() }}\n}}\nrootProject.name = {}\ninclude(\":app\")\n",
        kt_str(&name)
    ))?;
    write(&proj.join("build.gradle.kts"), &format!(
        "plugins {{\n    id(\"com.android.application\") version \"{AGP}\" apply false\n    id(\"org.jetbrains.kotlin.android\") version \"{KOTLIN}\" apply false\n    id(\"org.jetbrains.kotlin.plugin.compose\") version \"{KOTLIN}\" apply false\n}}\n"
    ))?;
    write(&proj.join("gradle.properties"), "org.gradle.jvmargs=-Xmx2g -Dfile.encoding=UTF-8\nandroid.useAndroidX=true\nandroid.nonTransitiveRClass=true\nkotlin.code.style=official\n")?;
    write(&proj.join("gradle/wrapper/gradle-wrapper.properties"), &format!(
        "distributionBase=GRADLE_USER_HOME\ndistributionPath=wrapper/dists\ndistributionUrl=https\\://services.gradle.org/distributions/gradle-{GRADLE}-bin.zip\nzipStoreBase=GRADLE_USER_HOME\nzipStorePath=wrapper/dists\n"
    ))?;
    if let Some(sdk) = sdk {
        let p = sdk.to_string_lossy().replace('\\', "/");
        write(&proj.join("local.properties"), &format!("sdk.dir={}\n", p.replace(':', "\\:")))?;
    }
    write(&proj.join(".gitignore"), ".gradle/\nbuild/\napp/build/\nlocal.properties\n")?;

    // release builds are shrunk by R8; they are signed with the key in X_KEYSTORE (passwords in
    // X_KEYSTORE_PASSWORD, X_KEY_ALIAS, X_KEY_PASSWORD), or with the debug key for testing
    write(&proj.join("app/build.gradle.kts"), &format!(
        r#"plugins {{
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}}

android {{
    namespace = "x.app"
    compileSdk = 36
    defaultConfig {{
        applicationId = "{id}"
        minSdk = 26
        targetSdk = 36
        versionCode = {code}
        versionName = {version}
    }}
    signingConfigs {{
        create("x") {{
            val ks = System.getenv("X_KEYSTORE")
            if (ks != null) {{
                storeFile = file(ks)
                storePassword = System.getenv("X_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("X_KEY_ALIAS")
                keyPassword = System.getenv("X_KEY_PASSWORD") ?: System.getenv("X_KEYSTORE_PASSWORD")
            }}
        }}
    }}
    buildTypes {{
        release {{
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = if (System.getenv("X_KEYSTORE") != null) signingConfigs.getByName("x") else signingConfigs.getByName("debug")
        }}
    }}
    buildFeatures {{ compose = true }}
    packaging {{ resources {{ excludes += "/META-INF/{{AL2.0,LGPL2.1}}" }} }}
}}

dependencies {{
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.material3:material3:1.3.2")
    implementation("androidx.compose.foundation:foundation:1.9.0")
    implementation("androidx.compose.ui:ui:1.9.0")
    implementation("androidx.compose.material:material-icons-extended:1.7.8")
}}
"#,
        version = kt_str(&version)
    ))?;
    write(&proj.join("app/proguard-rules.pro"), "# The X runtime needs no rules of its own; add yours for native kotlin code that uses reflection.\n")?;
    write(&proj.join("app/src/main/AndroidManifest.xml"), &format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-permission android:name="android.permission.INTERNET" />
    <application
        android:label="@string/app_name"
        android:icon="@mipmap/ic_launcher"
        android:roundIcon="@mipmap/ic_launcher"
        android:theme="@style/Theme.X"
        android:supportsRtl="true"
        android:usesCleartextTraffic="{cleartext}">
        <activity
            android:name="x.app.MainActivity"
            android:exported="true"
            android:windowSoftInputMode="adjustResize"
            android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboardHidden|density|uiMode|locale|layoutDirection">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#
    ))?;
    let res = proj.join("app/src/main/res");
    write(&res.join("values/strings.xml"), &format!("<resources>\n    <string name=\"app_name\">{}</string>\n</resources>\n", xml_text(&title_of(prog))))?;
    write(&res.join("values/themes.xml"), "<resources>\n    <style name=\"Theme.X\" parent=\"android:Theme.Material.Light.NoActionBar\">\n        <item name=\"android:windowBackground\">@android:color/white</item>\n    </style>\n</resources>\n")?;
    write(&res.join("values-night/themes.xml"), "<resources>\n    <style name=\"Theme.X\" parent=\"android:Theme.Material.NoActionBar\">\n        <item name=\"android:windowBackground\">#FF16181D</item>\n    </style>\n</resources>\n")?;
    write(&res.join("values/ic_launcher_background.xml"), &format!("<resources>\n    <color name=\"ic_launcher_background\">#FF{}</color>\n</resources>\n", brand))?;
    // the launcher icon: icon.png beside the sources, or the brand color with a white x
    let png = root.join("icon.png");
    let adaptive = res.join("mipmap-anydpi-v26/ic_launcher.xml");
    if png.is_file() {
        let _ = std::fs::remove_file(&adaptive);
        let to = res.join("mipmap-xxxhdpi/ic_launcher.png");
        std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::copy(&png, &to).map_err(|e| format!("can't copy {}: {}", png.display(), e))?;
    } else {
        let _ = std::fs::remove_file(res.join("mipmap-xxxhdpi/ic_launcher.png"));
        write(&adaptive, "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    <background android:drawable=\"@color/ic_launcher_background\" />\n    <foreground android:drawable=\"@drawable/ic_launcher_foreground\" />\n</adaptive-icon>\n")?;
        write(&res.join("drawable/ic_launcher_foreground.xml"), "<vector xmlns:android=\"http://schemas.android.com/apk/res/android\" android:width=\"108dp\" android:height=\"108dp\" android:viewportWidth=\"108\" android:viewportHeight=\"108\">\n    <path android:strokeColor=\"#FFFFFFFF\" android:strokeWidth=\"9\" android:strokeLineCap=\"round\" android:pathData=\"M40,40 L68,68 M68,40 L40,68\" />\n</vector>\n")?;
    }
    let assets = proj.join("app/src/main/assets");
    write(&assets.join("app.json"), &serde_json::to_string(&desc).unwrap())?;
    let src = proj.join("app/src/main/java/x/app");
    write(&src.join("Values.kt"), VALUES_KT)?;
    write(&src.join("Interp.kt"), INTERP_KT)?;
    write(&src.join("Ui.kt"), UI_KT)?;
    write(&src.join("MainActivity.kt"), MAIN_KT)?;
    write(&src.join("Natives.kt"), &natives_kt(prog))?;
    write(&src.join("Icons2.kt"), &icons_kt(&desc))?;
    Ok(proj)
}

// ---------------------------------------------------------------- the tools on this machine

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

pub fn find_sdk() -> Option<PathBuf> {
    for v in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(p) = std::env::var_os(v).map(PathBuf::from) {
            if p.join("platforms").is_dir() {
                return Some(p);
            }
        }
    }
    let mut c = Vec::new();
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        c.push(PathBuf::from(l).join("Android").join("Sdk"));
    }
    if let Some(h) = home() {
        c.push(h.join("Library/Android/sdk"));
        c.push(h.join("Android/Sdk"));
    }
    c.into_iter().find(|p| p.join("platforms").is_dir())
}

fn java_in(home: &Path) -> bool {
    home.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" }).is_file()
}

/// Android Studio's own JDK first (it is the one Gradle and the Android plugin are tested with), then JAVA_HOME.
pub fn find_jdk() -> Option<PathBuf> {
    let mut c = Vec::new();
    if let Some(p) = std::env::var_os("X_JAVA_HOME") {
        c.push(PathBuf::from(p));
    }
    for base in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
        if let Some(b) = std::env::var_os(base) {
            let b = PathBuf::from(b);
            c.push(b.join("Android").join("Android Studio").join("jbr"));
            c.push(b.join("Programs").join("Android Studio").join("jbr"));
        }
    }
    c.push(PathBuf::from("/Applications/Android Studio.app/Contents/jbr/Contents/Home"));
    if let Some(h) = home() {
        c.push(h.join("android-studio/jbr"));
        c.push(h.join("Applications/Android Studio.app/Contents/jbr/Contents/Home"));
    }
    c.push(PathBuf::from("/opt/android-studio/jbr"));
    c.push(PathBuf::from("/snap/android-studio/current/jbr"));
    if let Some(p) = std::env::var_os("JAVA_HOME") {
        let p = PathBuf::from(p);
        c.push(if p.ends_with("bin") { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p });
    }
    c.into_iter().find(|p| java_in(p))
}

fn version_key(s: &str) -> Vec<u32> {
    s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect()
}

/// GRADLE_HOME, a gradle on the PATH, or the newest one Gradle wrappers or Android Studio downloaded.
pub fn find_gradle() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "gradle.bat" } else { "gradle" };
    if let Some(g) = std::env::var_os("GRADLE_HOME") {
        let p = PathBuf::from(g).join("bin").join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let p = d.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let dists = home()?.join(".gradle").join("wrapper").join("dists");
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for d in std::fs::read_dir(&dists).ok()?.flatten() {
        let n = d.file_name().to_string_lossy().to_string();
        let Some(ver) = n.strip_prefix("gradle-").map(|v| v.trim_end_matches("-bin").trim_end_matches("-all").to_string()) else { continue };
        let key = version_key(&ver);
        if key.first().map_or(true, |m| *m < 9) {
            continue;
        }
        for h in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let p = h.path().join(format!("gradle-{}", ver)).join("bin").join(exe);
            if p.is_file() && best.as_ref().map_or(true, |(k, _)| key > *k) {
                best = Some((key.clone(), p));
            }
        }
    }
    best.map(|b| b.1)
}

pub fn find_adb() -> Option<PathBuf> {
    let p = find_sdk()?.join("platform-tools").join(if cfg!(windows) { "adb.exe" } else { "adb" });
    p.is_file().then_some(p)
}

// ---------------------------------------------------------------- building

pub fn build(prog: &Program, root: &Path, o: &Opts) -> Result<Built, String> {
    if !crate::web::has_screens(prog) {
        return Err("x build android: the app has no screens".into());
    }
    let id = o.id.clone().unwrap_or_else(|| default_id(prog));
    if !valid_id(&id) {
        return Err(format!("x build android: '{}' isn't an app id; use one like com.example.{}", id, app_name(prog)));
    }
    let desc = crate::ir::build(prog, "android", "kotlin", o.api.trim_end_matches('/'));
    for w in &desc.warnings {
        println!("android: {}", w);
    }
    let sdk = find_sdk();
    let project = write_project(prog, root, o, &desc.json, &id, sdk.as_deref())?;
    let (Some(_), Some(gradle)) = (&sdk, find_gradle()) else {
        let missing = if sdk.is_none() { "the Android SDK" } else { "Gradle" };
        println!(
            "android: {} isn't on this machine, so the project is written but not built.\n  Open {} in Android Studio and press Run, or install {} and build again.",
            missing,
            project.display(),
            missing
        );
        return Ok(Built { project, apk: None, id });
    };
    let task = match (o.release, o.bundle) {
        (_, true) => "bundleRelease",
        (true, false) => "assembleRelease",
        _ => "assembleDebug",
    };
    println!("android: building with Gradle ({}); the first build downloads what it needs and takes a few minutes", task);
    let mut cmd = Command::new(&gradle);
    cmd.arg("-p").arg(&project).arg("--console=plain").arg("-q").arg(task);
    match find_jdk() {
        Some(j) => {
            cmd.env("JAVA_HOME", j);
        }
        None => println!("android: no JDK found (Android Studio's, or JAVA_HOME); Gradle will look for java on the PATH"),
    }
    let out = cmd.output().map_err(|e| format!("can't run {}: {}", gradle.display(), e))?;
    if !out.status.success() {
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let tail = lines[lines.len().saturating_sub(40)..].join("\n");
        return Err(format!("x build android: Gradle failed:\n{}", tail));
    }
    let outputs = project.join("app").join("build").join("outputs");
    let (from, to) = match (o.release, o.bundle) {
        (_, true) => (outputs.join("bundle/release/app-release.aab"), format!("{}.aab", app_name(prog))),
        (true, false) => (outputs.join("apk/release/app-release.apk"), format!("{}.apk", app_name(prog))),
        _ => (outputs.join("apk/debug/app-debug.apk"), format!("{}-debug.apk", app_name(prog))),
    };
    let dest = root.join("dist").join(to);
    std::fs::copy(&from, &dest).map_err(|e| format!("can't copy {}: {}", from.display(), e))?;
    if (o.release || o.bundle) && std::env::var_os("X_KEYSTORE").is_none() {
        println!("android: signed with the debug key, for testing; set X_KEYSTORE (and X_KEYSTORE_PASSWORD, X_KEY_ALIAS, X_KEY_PASSWORD) to sign it for the store");
    }
    Ok(Built { project, apk: Some(dest), id })
}

// ---------------------------------------------------------------- x run android

fn adb(adb: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(adb).args(args).output().map_err(|e| format!("can't run adb: {}", e))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.trim().to_string())
    }
}

/// The phone or emulator adb sees, if there is exactly one.
pub fn device(adb_path: &Path) -> Result<String, String> {
    let list = adb(adb_path, &["devices"])?;
    let ds: Vec<&str> = list.lines().skip(1).filter_map(|l| l.strip_suffix("\tdevice")).collect();
    match ds.len() {
        0 => Err("no phone or emulator is connected: start an emulator in Android Studio (Device Manager), or plug in a phone with USB debugging on".into()),
        1 => Ok(ds[0].to_string()),
        _ => Ok(ds[0].to_string()),
    }
}

/// Builds the debug app, installs it on the connected phone or emulator and starts it. The phone reaches the dev
/// server on this machine through `adb reverse`, at http://127.0.0.1:<port>.
pub fn install_and_start(prog: &Program, root: &Path, port: u16, id: Option<String>) -> Result<(), String> {
    let adb_path = find_adb().ok_or("x run android: adb isn't on this machine (it comes with the Android SDK)")?;
    let dev = device(&adb_path)?;
    let local = format!("http://127.0.0.1:{}", port);
    adb(&adb_path, &["-s", &dev, "reverse", &format!("tcp:{}", port), &format!("tcp:{}", port)])
        .map_err(|e| format!("x run android: adb reverse failed: {}", e))?;
    let o = Opts { api: local.clone(), id, release: false, bundle: false, version: None, code: None, dev: Some(local) };
    let b = build(prog, root, &o)?;
    let apk = b.apk.ok_or("x run android: the app wasn't built")?;
    println!("android: installing on {}", dev);
    adb(&adb_path, &["-s", &dev, "install", "-r", &apk.to_string_lossy()]).map_err(|e| format!("x run android: install failed: {}", e))?;
    adb(&adb_path, &["-s", &dev, "shell", "am", "start", "-n", &format!("{}/x.app.MainActivity", b.id)]).map_err(|e| format!("x run android: can't start the app: {}", e))?;
    println!("android: started {} on {}; screens you change show up in the app without a new build", b.id, dev);
    Ok(())
}
