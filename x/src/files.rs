// Uploaded files: reading them from requests, telling what they are, storing them, signing their links and
// serving them back.

use base64::Engine;
use sha2::{Digest, Sha256};
use std::path::Path;

pub struct Upload {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The largest request body read; a bigger one is refused with 413 file_too_large.
pub fn max_body() -> usize {
    std::env::var("X_MAX_BODY").ok().map(|v| crate::parser::parse_size(v.trim())).filter(|n| *n > 0).map(|n| n as usize).unwrap_or(50 * 1024 * 1024)
}

/// The default size limit of an upload param that names none.
pub const DEFAULT_MAX: i64 = 10 * 1024 * 1024;

// ---------------------------------------------------------------- reading requests

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let last = hay.len() - needle.len();
    let mut i = from;
    while i <= last {
        if hay[i] == first && &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// A header parameter like `boundary=...` or `name="..."`, quoted or not.
fn param(header: &str, key: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let mut at = 0;
    while let Some(i) = lower[at..].find(key) {
        let start = at + i;
        let before_ok = start == 0 || matches!(lower.as_bytes()[start - 1], b';' | b' ' | b'\t');
        let after = start + key.len();
        if before_ok && lower[after..].starts_with('=') {
            let rest = &header[after + 1..];
            if let Some(q) = rest.strip_prefix('"') {
                let mut out = String::new();
                let mut esc = false;
                for c in q.chars() {
                    if esc {
                        out.push(c);
                        esc = false;
                    } else if c == '\\' {
                        esc = true;
                    } else if c == '"' {
                        return Some(out);
                    } else {
                        out.push(c);
                    }
                }
                return Some(out);
            }
            let end = rest.find(';').unwrap_or(rest.len());
            return Some(rest[..end].trim().to_string());
        }
        at = after;
    }
    None
}

/// A `multipart/form-data` body: its text fields and its files, each with the field name.
pub fn parse_multipart(content_type: &str, body: &[u8]) -> Option<(Vec<(String, String)>, Vec<(String, Upload)>)> {
    let boundary = param(content_type, "boundary")?;
    if boundary.is_empty() {
        return None;
    }
    let delim = format!("--{}", boundary).into_bytes();
    let mut fields = Vec::new();
    let mut files = Vec::new();
    let mut pos = find(body, &delim, 0)? + delim.len();
    loop {
        if body[pos..].starts_with(b"--") {
            break;
        }
        // skip the line break after the boundary
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        } else if body[pos..].starts_with(b"\n") {
            pos += 1;
        }
        let head_end = find(body, b"\r\n\r\n", pos).map(|i| (i, 4)).or_else(|| find(body, b"\n\n", pos).map(|i| (i, 2)))?;
        let head = String::from_utf8_lossy(&body[pos..head_end.0]).into_owned();
        let data_start = head_end.0 + head_end.1;
        let mut end_delim = b"\r\n".to_vec();
        end_delim.extend_from_slice(&delim);
        let data_end = find(body, &end_delim, data_start).or_else(|| {
            let mut d = b"\n".to_vec();
            d.extend_from_slice(&delim);
            find(body, &d, data_start)
        })?;
        let data = &body[data_start..data_end];
        let mut name = None;
        let mut filename = None;
        for line in head.lines() {
            let (k, v) = match line.find(':') {
                Some(i) => (line[..i].trim().to_ascii_lowercase(), line[i + 1..].trim().to_string()),
                None => continue,
            };
            if k == "content-disposition" {
                name = param(&v, "name");
                filename = param(&v, "filename*")
                    .and_then(|f| f.splitn(3, '\'').nth(2).map(percent_decode))
                    .or_else(|| param(&v, "filename"));
            }
        }
        if let Some(n) = name {
            match filename {
                Some(f) => files.push((n, Upload { name: clean_name(&f), bytes: data.to_vec() })),
                None => fields.push((n, String::from_utf8_lossy(data).into_owned())),
            }
        }
        pos = data_end + end_delim.len();
        if pos >= body.len() {
            break;
        }
        if body[pos..].starts_with(b"--") {
            break;
        }
        // a part delimited with a bare \n: step back over the shorter delimiter
        if body.get(data_end) == Some(&b'\n') {
            pos = data_end + 1 + delim.len();
        }
    }
    Some((fields, files))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A `data:` URL as an upload: `data:image/png;name=photo.png;base64,iVBOR...`.
pub fn parse_data_url(s: &str) -> Option<Upload> {
    let rest = s.strip_prefix("data:")?;
    let comma = rest.find(',')?;
    let (meta, data) = (&rest[..comma], &rest[comma + 1..]);
    let parts: Vec<&str> = meta.split(';').collect();
    let b64 = parts.iter().any(|p| p.eq_ignore_ascii_case("base64"));
    let bytes = if b64 {
        let clean: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD.decode(clean.as_bytes()).ok()?
    } else {
        percent_decode(data).into_bytes()
    };
    let mime = parts.first().copied().unwrap_or("");
    let name = parts.iter().find_map(|p| p.strip_prefix("name=")).map(percent_decode).unwrap_or_else(|| {
        let ext = ext_for_mime(mime);
        format!("upload.{}", if ext.is_empty() { "bin" } else { ext })
    });
    Some(Upload { name: clean_name(&name), bytes })
}

/// A file as a `data:` URL (how tests send their uploads).
pub fn data_url(name: &str, mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{};name={};base64,{}",
        if mime.is_empty() { "application/octet-stream" } else { mime },
        crate::server::url_encode(name),
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

// ---------------------------------------------------------------- what a file is

/// What the bytes are, by their first bytes: (extension, mime).
pub fn sniff(b: &[u8]) -> Option<(&'static str, &'static str)> {
    let starts = |p: &[u8]| b.len() >= p.len() && &b[..p.len()] == p;
    if starts(&[0xFF, 0xD8, 0xFF]) {
        return Some(("jpg", "image/jpeg"));
    }
    if starts(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("png", "image/png"));
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some(("gif", "image/gif"));
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" {
        if &b[8..12] == b"WEBP" {
            return Some(("webp", "image/webp"));
        }
        if &b[8..12] == b"WAVE" {
            return Some(("wav", "audio/wav"));
        }
    }
    if starts(b"%PDF-") {
        return Some(("pdf", "application/pdf"));
    }
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        return Some(match &b[8..12] {
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1" => ("heic", "image/heic"),
            b"qt  " => ("mov", "video/quicktime"),
            b"M4A " => ("m4a", "audio/mp4"),
            _ => ("mp4", "video/mp4"),
        });
    }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(("webm", "video/webm"));
    }
    if starts(b"ID3") || (b.len() >= 2 && b[0] == 0xFF && (b[1] & 0xE0) == 0xE0) {
        return Some(("mp3", "audio/mpeg"));
    }
    if starts(b"PK\x03\x04") {
        return Some(("zip", "application/zip"));
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_ascii_lowercase();
    let t = head.trim_start_matches('\u{feff}').trim_start();
    if (t.starts_with("<svg") || t.starts_with("<?xml")) && t.contains("<svg") {
        return Some(("svg", "image/svg+xml"));
    }
    None
}

pub fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "txt" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "json" => "application/json",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn ext_for_mime(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/heic" => "heic",
        "image/svg+xml" => "svg",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "application/json" => "json",
        _ => "",
    }
}

pub fn is_image_ext(ext: &str) -> bool {
    matches!(ext, "jpg" | "png" | "webp" | "gif" | "heic" | "svg")
}

/// The extension of a file name, lower case, `jpeg` read as `jpg`.
pub fn ext_of(name: &str) -> String {
    let e = match name.rfind('.') {
        Some(i) if i + 1 < name.len() => name[i + 1..].to_ascii_lowercase(),
        _ => String::new(),
    };
    if e == "jpeg" {
        "jpg".into()
    } else {
        e
    }
}

/// What an upload is: (extension, mime). The first bytes win over the name; text formats, which have no
/// telling bytes, go by the name.
pub fn kind_of(name: &str, bytes: &[u8]) -> (String, String) {
    let by_name = ext_of(name);
    match sniff(bytes) {
        Some(("zip", _)) if matches!(by_name.as_str(), "docx" | "xlsx") => (by_name.clone(), mime_for_ext(&by_name).into()),
        Some((e, m)) => (e.into(), m.into()),
        None => {
            let texty = matches!(by_name.as_str(), "txt" | "csv" | "json" | "doc" | "xls");
            if texty {
                (by_name.clone(), mime_for_ext(&by_name).into())
            } else {
                ("bin".into(), "application/octet-stream".into())
            }
        }
    }
}

/// A file name as shown to people: no folders, no control characters, at most 200 characters.
pub fn clean_name(n: &str) -> String {
    let base = n.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(n);
    let s: String = base.chars().filter(|c| !c.is_control()).collect();
    let s = s.trim().trim_start_matches('.').to_string();
    let s: String = s.chars().take(200).collect();
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}

/// "2 MB", "512 KB", "300 B".
pub fn show_size(n: i64) -> String {
    const MB: i64 = 1024 * 1024;
    if n >= MB && n % MB == 0 {
        format!("{} MB", n / MB)
    } else if n >= MB {
        format!("{:.1} MB", n as f64 / MB as f64)
    } else if n >= 1024 {
        format!("{} KB", n / 1024)
    } else {
        format!("{} B", n)
    }
}

// ---------------------------------------------------------------- storage

pub fn random_name(n: usize) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut buf = vec![0u8; n];
    getrandom::getrandom(&mut buf).ok();
    buf.iter().map(|b| A[(*b as usize) % A.len()] as char).collect()
}

/// Writes the bytes to `root/{public|private}/YYYY/MM/<random>.<ext>` and returns that path below root.
pub fn store(root: &Path, public: bool, dir: Option<&str>, ext: &str, bytes: &[u8], year: i64, month: i64) -> Result<String, String> {
    let sub: String = dir.unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(60).collect();
    let sub = if sub.is_empty() { String::new() } else { format!("{}/", sub) };
    let rel = format!("{}/{}{:04}/{:02}/{}.{}", if public { "public" } else { "private" }, sub, year, month, random_name(24), ext);
    let full = root.join(&rel);
    if let Some(dir) = full.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {}", dir.display(), e))?;
    }
    std::fs::write(&full, bytes).map_err(|e| format!("can't write {}: {}", full.display(), e))?;
    Ok(rel)
}

/// A stored file's path below the storage folder, if it is one X wrote (no `..`, no other folders).
pub fn safe_rel(rel: &str) -> bool {
    (rel.starts_with("public/") || rel.starts_with("private/"))
        && !rel.contains("..")
        && rel.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.'))
}

pub fn remove(root: &Path, rel: &str) {
    if safe_rel(rel) {
        let _ = std::fs::remove_file(root.join(rel));
    }
}

// ---------------------------------------------------------------- signed links

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let h = Sha256::digest(key);
        k[..32].copy_from_slice(&h);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
    inner.update(msg);
    let ih = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
    outer.update(ih);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

pub fn sign(secret: &str, rel: &str, exp: i64) -> String {
    hex(&hmac_sha256(secret.as_bytes(), format!("{}|{}", rel, exp).as_bytes())[..16])
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// When a private file's link stops working: the end of the next hour, so a link stays the same for an
/// hour (browsers can cache it) and works for one to two hours.
pub fn link_expiry(now_s: i64) -> i64 {
    (now_s / 3600 + 2) * 3600
}

// ---------------------------------------------------------------- serving

pub struct Served {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub headers: Vec<(String, String)>,
}

/// `GET /files/<rel>`: public files to anyone; private ones with a valid `exp` and `sig`. Err is the status.
pub fn serve(root: &Path, secret: &str, rel: &str, query: &str, now_s: i64) -> Result<Served, u16> {
    if !safe_rel(rel) {
        return Err(404);
    }
    if rel.starts_with("private/") {
        let mut exp = 0i64;
        let mut sig = String::new();
        for part in query.split('&') {
            if let Some(v) = part.strip_prefix("exp=") {
                exp = v.parse().unwrap_or(0);
            } else if let Some(v) = part.strip_prefix("sig=") {
                sig = v.to_string();
            }
        }
        if exp < now_s || !same(&sign(secret, rel, exp), &sig) {
            return Err(403);
        }
    }
    let bytes = std::fs::read(root.join(rel)).map_err(|_| 404u16)?;
    let ext = ext_of(rel);
    let mut headers = vec![
        ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
        ("Content-Security-Policy".to_string(), "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; sandbox".to_string()),
    ];
    if rel.starts_with("public/") {
        headers.push(("Cache-Control".into(), "public, max-age=31536000, immutable".into()));
    } else {
        headers.push(("Cache-Control".into(), "private, max-age=3600".into()));
    }
    Ok(Served { bytes, mime: mime_for_ext(&ext).to_string(), headers })
}

// ---------------------------------------------------------------- test files

const PNG_1PX: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const GIF_1PX: &str = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
const WEBP_1PX: &str = "UklGRhoAAABXRUJQVlA4TA0AAAAvAAAAEAcQERGIiP4HAA==";
const JPG_1PX: &str = "/9j/4AAQSkZJRgABAQEASABIAAD/2wBDAP//////////////////////////////////////////////////////////////////////////////////////wgALCAABAAEBAREA/8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQABPxA=";
const PDF_MIN: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/MediaBox[0 0 72 72]/Parent 2 0 R>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";

/// The bytes of a small test file of the named type, padded to `size` bytes when that is larger.
pub fn sample(name: &str, size: Option<i64>) -> Vec<u8> {
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).unwrap_or_default();
    let mut bytes = match ext_of(name).as_str() {
        "png" => b64(PNG_1PX),
        "gif" => b64(GIF_1PX),
        "webp" => b64(WEBP_1PX),
        "jpg" => b64(JPG_1PX),
        "pdf" => PDF_MIN.as_bytes().to_vec(),
        "csv" => b"name,count\ntea,3\n".to_vec(),
        "json" => b"{\"ok\": true}\n".to_vec(),
        _ => b"a test file\n".to_vec(),
    };
    if let Some(n) = size {
        if n as usize > bytes.len() {
            bytes.resize(n as usize, if matches!(ext_of(name).as_str(), "txt" | "csv") { b' ' } else { 0 });
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_fields_and_files() {
        let body = b"--XyZ\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nTea \xd8\xb4\xd8\xa7\xd9\x8a\r\n--XyZ\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"C:\\\\fakepath\\\\tea.png\"\r\nContent-Type: image/png\r\n\r\n\x89PNG\r\n\x1a\n--rest\r\n--XyZ--\r\n";
        let (fields, files) = parse_multipart("multipart/form-data; boundary=XyZ", body).unwrap();
        assert_eq!(fields, vec![("name".to_string(), "Tea شاي".to_string())]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "photo");
        assert_eq!(files[0].1.name, "tea.png");
        assert_eq!(files[0].1.bytes, b"\x89PNG\r\n\x1a\n--rest");
        assert_eq!(kind_of("x.jpg", &files[0].1.bytes).0, "png");
    }

    #[test]
    fn data_urls_and_signatures() {
        let u = parse_data_url(&data_url("a b.pdf", "application/pdf", b"%PDF-1.4 x")).unwrap();
        assert_eq!(u.name, "a b.pdf");
        assert_eq!(kind_of(&u.name, &u.bytes).0, "pdf");
        let exp = link_expiry(1_000_000);
        let s = sign("k", "private/2026/12/abc.pdf", exp);
        assert!(serve(Path::new("."), "k", "private/2026/12/abc.pdf", &format!("exp={}&sig={}", exp, s), 1_000_000).err() == Some(404));
        assert!(serve(Path::new("."), "k", "private/2026/12/abc.pdf", &format!("exp={}&sig={}x", exp, s), 1_000_000).err() == Some(403));
        assert!(serve(Path::new("."), "k", "public/../x", "", 0).err() == Some(404));
        // RFC 4231 test case 2
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }

    #[test]
    fn samples_are_what_they_say() {
        for (n, e) in [("a.png", "png"), ("a.jpg", "jpg"), ("a.gif", "gif"), ("a.webp", "webp"), ("a.pdf", "pdf"), ("a.csv", "csv")] {
            assert_eq!(kind_of(n, &sample(n, None)).0, e, "{}", n);
        }
        assert_eq!(sample("big.png", Some(3 * 1024 * 1024)).len(), 3 * 1024 * 1024);
    }
}

// ---------------------------------------------------------------- files during a request

use crate::interp::{Ctx, XR};
use crate::value::FileVal;
use std::rc::Rc;

impl<'a> Ctx<'a> {
    /// Where the API is reached from outside: `X_URL`, else the request's own `http://host`.
    pub fn base_url(&self) -> String {
        if !self.sh.base_url.is_empty() {
            return self.sh.base_url.clone();
        }
        self.req.as_ref().map(|r| r.base.clone()).unwrap_or_default()
    }

    /// A file's link: a public file by its path; a private one signed, working for one to two hours.
    pub fn file_url(&self, f: &FileVal) -> String {
        if f.path.is_empty() {
            return String::new();
        }
        let base = self.base_url();
        if f.path.starts_with("public/") {
            format!("{}/files/{}", base, f.path)
        } else {
            let exp = link_expiry(crate::timeutil::now_ms() / 1000);
            format!("{}/files/{}?exp={}&sig={}", base, f.path, exp, sign(&self.sh.secret, &f.path, exp))
        }
    }

    /// Stores a file's bytes; it belongs to this request until a row takes it.
    pub fn store_file(&mut self, name: &str, bytes: &[u8], public: bool) -> XR<FileVal> {
        let (ext, mime) = kind_of(name, bytes);
        let (y, m, _) = crate::timeutil::civil_from_days(crate::timeutil::now_ms().div_euclid(86_400_000));
        let dir = self.upload_dir.clone();
        let rel = match store(&self.sh.files_root, public, dir.as_deref(), &ext, bytes, y, m) {
            Ok(r) => r,
            Err(e) => return Err(self.bug(e)),
        };
        self.fresh_files.push(rel.clone());
        Ok(FileVal { path: rel, name: name.to_string(), mime, size: bytes.len() as i64, public, data: None })
    }

    /// A file a row is about to hold: bytes not stored yet are stored now, and the file stays.
    pub fn hold_file(&mut self, f: &Rc<FileVal>, public: bool) -> XR<Rc<FileVal>> {
        let f = match &f.data {
            Some(d) => Rc::new(self.store_file(&f.name, d, public)?),
            None => f.clone(),
        };
        if let Some(i) = self.fresh_files.iter().position(|p| *p == f.path) {
            self.fresh_files.remove(i);
            if self.tx_depth > 0 {
                self.kept_files.push((f.path.clone(), self.tx_depth));
            }
        }
        Ok(f)
    }

    /// A file no row holds any more: deleted now, or when the outermost transaction ends.
    pub fn drop_file(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        if self.tx_depth == 0 {
            remove(&self.sh.files_root, path);
        } else {
            self.doomed_files.push((path.to_string(), self.tx_depth));
        }
    }

    /// The end of the transaction at `depth`. Kept and dropped files move out a level, and leaving the
    /// outermost one deletes the dropped files. A rollback deletes the files its rows took and keeps the
    /// ones they let go.
    pub fn files_tx_end(&mut self, depth: u32, ok: bool) {
        let root = self.sh.files_root.clone();
        if ok {
            let mut kept = Vec::new();
            for (p, d) in self.kept_files.drain(..) {
                if d < depth {
                    kept.push((p, d));
                } else if depth > 1 {
                    kept.push((p, depth - 1));
                }
            }
            self.kept_files = kept;
            let mut doomed = Vec::new();
            for (p, d) in self.doomed_files.drain(..) {
                if d < depth {
                    doomed.push((p, d));
                } else if depth > 1 {
                    doomed.push((p, depth - 1));
                } else {
                    remove(&root, &p);
                }
            }
            self.doomed_files = doomed;
        } else {
            let mut kept = Vec::new();
            for (p, d) in self.kept_files.drain(..) {
                if d >= depth {
                    remove(&root, &p);
                } else {
                    kept.push((p, d));
                }
            }
            self.kept_files = kept;
            self.doomed_files.retain(|(_, d)| *d < depth);
        }
    }
}
