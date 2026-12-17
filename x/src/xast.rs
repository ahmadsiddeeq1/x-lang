//! Built apps carry their syntax trees instead of their sources: each file's tree of logical lines with its tokens,
//! in a compact binary form (every distinct text stored once, numbers as varints). Comments and spacing aren't in
//! it, so the sources don't ship, and a built app neither lexes nor checks its program again when it starts.
//!
//! The form: `XAST1`, the settings (JSON, such as a desktop app's window), the text table, then each file's name
//! and nodes. A node is its indent, its line (as a step from the node before), its tokens and children; a token
//! is one byte (kind, spacing, whether it has parts, whether its line moved on), its text's number, the step to
//! its line when it moved, and the parts of an interpolated string. Texts are numbered by use, most used first.

use crate::lexer::{Node, StrPart, Tok, TK};
use std::collections::HashMap;

/// The first bytes of a tree payload. A runtime whose binary holds them can read trees (`x build` looks).
pub const MAGIC: &[u8; 5] = b"XAST1";

pub struct Trees {
    pub settings: serde_json::Value,
    pub files: Vec<String>,
    pub trees: Vec<Vec<Node>>,
}

const KINDS: [TK; 10] = [TK::Name, TK::Num, TK::Dur, TK::Size, TK::Pct, TK::Str, TK::Regex, TK::Color, TK::Op, TK::Nl];

fn kind_code(k: TK) -> u8 {
    KINDS.iter().position(|x| *x == k).unwrap_or(0) as u8
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// A signed step as a varint (small negative and positive numbers stay one byte).
fn zigzag(out: &mut Vec<u8>, v: i64) {
    varint(out, ((v << 1) ^ (v >> 63)) as u64);
}

/// Every text in the trees, most used first, so the common ones (`(`, `,`, names used everywhere) take one byte.
fn table(files: &[String], trees: &[Vec<Node>]) -> (Vec<String>, HashMap<String, u64>) {
    fn walk<'a>(n: &'a Node, seen: &mut HashMap<&'a str, (usize, usize)>) {
        let mut add = |s: &'a str| {
            let next = seen.len();
            seen.entry(s).or_insert((0, next)).0 += 1;
        };
        for t in &n.toks {
            add(&t.v);
            for p in &t.parts {
                match p {
                    StrPart::Lit(s) | StrPart::Expr(s, _) => add(s),
                }
            }
        }
        for k in &n.kids {
            walk(k, seen);
        }
    }
    let mut seen: HashMap<&str, (usize, usize)> = HashMap::new();
    for (name, tree) in files.iter().zip(trees) {
        let next = seen.len();
        seen.entry(name).or_insert((0, next)).0 += 1;
        for n in tree {
            walk(n, &mut seen);
        }
    }
    let mut all: Vec<(&str, (usize, usize))> = seen.into_iter().collect();
    // by use, then by first appearance, so the same program gives the same bytes
    all.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.1 .1.cmp(&b.1 .1)));
    let list: Vec<String> = all.iter().map(|(s, _)| s.to_string()).collect();
    let ids = list.iter().enumerate().map(|(i, s)| (s.clone(), i as u64)).collect();
    (list, ids)
}

struct Enc {
    body: Vec<u8>,
    ids: HashMap<String, u64>,
    /// The line of the node before, in file order: a node's line is written as the step from it.
    last: i64,
}

impl Enc {
    fn text(&mut self, s: &str) {
        let id = self.ids[s];
        varint(&mut self.body, id);
    }

    fn node(&mut self, n: &Node) {
        varint(&mut self.body, n.indent as u64);
        zigzag(&mut self.body, n.line as i64 - self.last);
        self.last = n.line as i64;
        varint(&mut self.body, n.toks.len() as u64);
        let mut line = n.line as i64;
        for t in &n.toks {
            // a token's line is written only where the logical line goes on to the next one
            let moved = t.line as i64 != line;
            self.body.push(kind_code(t.k) | if t.sp { 0x10 } else { 0 } | if t.parts.is_empty() { 0 } else { 0x20 } | if moved { 0x40 } else { 0 });
            self.text(&t.v);
            if moved {
                zigzag(&mut self.body, t.line as i64 - line);
                line = t.line as i64;
            }
            if !t.parts.is_empty() {
                varint(&mut self.body, t.parts.len() as u64);
                for p in &t.parts {
                    match p {
                        StrPart::Lit(s) => {
                            self.body.push(0);
                            self.text(s);
                        }
                        StrPart::Expr(s, l) => {
                            self.body.push(1);
                            self.text(s);
                            zigzag(&mut self.body, *l as i64 - t.line as i64);
                        }
                    }
                }
            }
        }
        varint(&mut self.body, n.kids.len() as u64);
        for k in &n.kids {
            self.node(k);
        }
    }
}

pub fn encode(settings: &serde_json::Value, files: &[String], trees: &[Vec<Node>]) -> Vec<u8> {
    let (list, ids) = table(files, trees);
    let mut e = Enc { body: Vec::new(), ids, last: 0 };
    varint(&mut e.body, files.len() as u64);
    for (name, tree) in files.iter().zip(trees) {
        e.text(name);
        e.last = 0;
        varint(&mut e.body, tree.len() as u64);
        for n in tree {
            e.node(n);
        }
    }
    let mut out = MAGIC.to_vec();
    let s = serde_json::to_vec(settings).unwrap_or_else(|_| b"{}".to_vec());
    varint(&mut out, s.len() as u64);
    out.extend_from_slice(&s);
    varint(&mut out, list.len() as u64);
    for t in &list {
        varint(&mut out, t.len() as u64);
        out.extend_from_slice(t.as_bytes());
    }
    out.extend_from_slice(&e.body);
    out
}

struct Dec<'a> {
    b: &'a [u8],
    i: usize,
    table: Vec<String>,
    last: i64,
}

impl Dec<'_> {
    fn byte(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }

    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= ((b & 0x7F) as u64) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }

    fn zigzag(&mut self) -> Option<i64> {
        let v = self.varint()?;
        Some(((v >> 1) as i64) ^ -((v & 1) as i64))
    }

    fn count(&mut self) -> Option<usize> {
        // no list is longer than what is left to read
        let n = self.varint()? as usize;
        (n <= self.b.len() - self.i).then_some(n)
    }

    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }

    fn text(&mut self) -> Option<String> {
        let id = self.varint()? as usize;
        self.table.get(id).cloned()
    }

    fn line(base: u32, step: i64) -> Option<u32> {
        u32::try_from(base as i64 + step).ok()
    }

    fn node(&mut self, file: usize, depth: usize) -> Option<Node> {
        if depth > 200 {
            return None;
        }
        let indent = self.varint()? as usize;
        let line = u32::try_from(self.last + self.zigzag()?).ok()?;
        self.last = line as i64;
        let nt = self.count()?;
        let mut toks = Vec::with_capacity(nt);
        let mut tline = line;
        for _ in 0..nt {
            let f = self.byte()?;
            let k = *KINDS.get((f & 0x0F) as usize)?;
            let v = self.text()?;
            if f & 0x40 != 0 {
                tline = Self::line(tline, self.zigzag()?)?;
            }
            let mut parts = Vec::new();
            if f & 0x20 != 0 {
                for _ in 0..self.count()? {
                    match self.byte()? {
                        0 => parts.push(StrPart::Lit(self.text()?)),
                        1 => {
                            let s = self.text()?;
                            parts.push(StrPart::Expr(s, Self::line(tline, self.zigzag()?)?));
                        }
                        _ => return None,
                    }
                }
            }
            toks.push(Tok { k, v, line: tline, sp: f & 0x10 != 0, parts });
        }
        let nk = self.count()?;
        let mut kids = Vec::with_capacity(nk);
        for _ in 0..nk {
            kids.push(self.node(file, depth + 1)?);
        }
        Some(Node { indent, toks, line, file, kids })
    }
}

/// The trees in a payload that `encode` wrote; None when it isn't one, or is cut short.
pub fn decode(b: &[u8]) -> Option<Trees> {
    if !b.starts_with(MAGIC) {
        return None;
    }
    let mut d = Dec { b, i: MAGIC.len(), table: Vec::new(), last: 0 };
    let n = d.count()?;
    let settings = serde_json::from_slice(d.bytes(n)?).ok()?;
    for _ in 0..d.count()? {
        let n = d.count()?;
        let s = String::from_utf8(d.bytes(n)?.to_vec()).ok()?;
        d.table.push(s);
    }
    let mut files = Vec::new();
    let mut trees = Vec::new();
    for fi in 0..d.count()? {
        files.push(d.text()?);
        d.last = 0;
        let mut tree = Vec::new();
        for _ in 0..d.count()? {
            tree.push(d.node(fi, 0)?);
        }
        trees.push(tree);
    }
    (d.i == b.len()).then_some(Trees { settings, files, trees })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(dir: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().map_or(false, |x| x == "x")).collect();
        files.sort();
        for f in files {
            out.push((f.file_name().unwrap().to_string_lossy().to_string(), std::fs::read_to_string(&f).unwrap()));
        }
        out
    }

    #[test]
    fn examples_round_trip() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples");
        for app in ["shop", "clinic", "quiz"] {
            let src = sources(&format!("{}/{}/src", root, app));
            let mut diags = Vec::new();
            let trees: Vec<Vec<Node>> = src.iter().enumerate().map(|(i, (n, t))| crate::lexer::read_tree(t, i, n, &mut diags)).collect();
            assert!(diags.is_empty(), "{}: {}", app, diags.len());
            let files: Vec<String> = src.iter().map(|s| s.0.clone()).collect();
            let settings = serde_json::json!({"desktop": {"id": "dev.x.test"}});
            let bin = encode(&settings, &files, &trees);
            let back = decode(&bin).expect("decodes");
            assert_eq!(back.files, files);
            assert_eq!(back.settings, settings);
            assert_eq!(format!("{:?}", back.trees), format!("{:?}", trees), "{}", app);
            let text: usize = src.iter().map(|s| s.1.len()).sum();
            println!("{}: {} bytes of sources, {} bytes of trees", app, text, bin.len());
            // cut short or changed, it is refused rather than misread
            assert!(decode(&bin[..bin.len() - 1]).is_none());
            let mut more = bin.clone();
            more.push(0);
            assert!(decode(&more).is_none());
        }
    }
}
