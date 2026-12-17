// Tokens, logical lines and the indent tree. Ported from proto/xcheck.py.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TK {
    Name,
    Num,
    Dur,
    Size,
    Pct,
    Str,
    Regex,
    Color,
    Op,
    Nl,
}

#[derive(Clone, Debug)]
pub enum StrPart {
    Lit(String),
    Expr(String, u32),
}

#[derive(Clone, Debug)]
pub struct Tok {
    pub k: TK,
    pub v: String,
    pub line: u32,
    pub sp: bool,
    pub parts: Vec<StrPart>,
}

impl Tok {
    pub fn new(k: TK, v: &str, line: u32, sp: bool) -> Tok {
        Tok { k, v: v.to_string(), line, sp, parts: Vec::new() }
    }
    pub fn is_op(&self, v: &str) -> bool {
        self.k == TK::Op && self.v == v
    }
    pub fn is_name(&self, v: &str) -> bool {
        self.k == TK::Name && self.v == v
    }
}

#[derive(Debug)]
pub struct LexError {
    pub line: u32,
    pub msg: String,
}

const OPS: [&str; 32] = [
    "...", "..", "?.", "??", "=>", "->", "==", "!=", "<=", ">=", "+=", "-=", "+", "-", "*", "/", "%", "<",
    ">", "=", "!", "?", ":", ",", ".", "(", ")", "[", "]", "{", "}", "|",
];

fn unit_kind(u: &str) -> TK {
    match u {
        "KB" | "MB" | "GB" => TK::Size,
        "%" => TK::Pct,
        _ => TK::Dur,
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}
fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn regex_ok(toks: &[Tok]) -> bool {
    match toks.last() {
        None => true,
        Some(t) => match t.k {
            TK::Nl => true,
            TK::Op => !matches!(t.v.as_str(), ")" | "]" | "}"),
            TK::Name => matches!(t.v.as_str(), "return" | "and" | "or" | "not" | "in" | "if" | "else"),
            _ => false,
        },
    }
}

fn unescape(c: char) -> char {
    match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        other => other,
    }
}

/// Splits string text (already without quotes) into literal and `{expr}` parts.
fn split_parts(s: &[char], mut line: u32, raw_escapes: bool) -> Result<Vec<StrPart>, LexError> {
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut j = 0;
    let n = s.len();
    while j < n {
        let ch = s[j];
        if ch == '\\' && j + 1 < n && !raw_escapes {
            buf.push(unescape(s[j + 1]));
            j += 2;
            continue;
        }
        if ch == '{' {
            let mut k = j + 1;
            let mut depth = 1;
            let eline = line;
            let mut in_str = false;
            while k < n && depth > 0 {
                let c2 = s[k];
                if in_str {
                    if c2 == '\\' {
                        k += 2;
                        continue;
                    }
                    if c2 == '"' {
                        in_str = false;
                    }
                } else if c2 == '"' {
                    in_str = true;
                } else if c2 == '{' {
                    depth += 1;
                } else if c2 == '}' {
                    depth -= 1;
                }
                if c2 == '\n' {
                    line += 1;
                }
                k += 1;
            }
            if depth > 0 {
                return Err(LexError { line: eline, msg: "unclosed { in a string".into() });
            }
            if !buf.is_empty() {
                parts.push(StrPart::Lit(std::mem::take(&mut buf)));
            }
            let inner: String = s[j + 1..k - 1].iter().collect();
            parts.push(StrPart::Expr(inner, eline));
            j = k;
            continue;
        }
        if ch == '\n' {
            line += 1;
        }
        buf.push(ch);
        j += 1;
    }
    if !buf.is_empty() {
        parts.push(StrPart::Lit(buf));
    }
    Ok(parts)
}

/// Removes the first and last line of a `"""` string and their common indent.
fn dedent(raw: &[char]) -> Vec<char> {
    let text: String = raw.iter().collect();
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.first().map_or(false, |l| l.trim().is_empty()) {
        lines.remove(0);
    }
    if lines.last().map_or(false, |l| l.trim().is_empty()) {
        lines.pop();
    }
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    let out: Vec<String> = lines
        .iter()
        .map(|l| {
            let l = l.trim_end_matches('\r');
            if l.len() >= indent { l[indent..].to_string() } else { l.trim_start().to_string() }
        })
        .collect();
    out.join("\n").chars().collect()
}

fn lex_string(src: &[char], i: usize, line: u32) -> Result<(Tok, usize, u32), LexError> {
    let n = src.len();
    let triple = i + 2 < n && src[i] == '"' && src[i + 1] == '"' && src[i + 2] == '"';
    let qlen = if triple { 3 } else { 1 };
    let mut j = i + qlen;
    let start = line;
    let mut line = line;
    let body_start = j;
    let mut brace = 0i32;
    loop {
        if j >= n {
            return Err(LexError { line: start, msg: "unterminated string".into() });
        }
        let ch = src[j];
        if brace == 0 {
            if triple {
                if j + 2 < n && src[j] == '"' && src[j + 1] == '"' && src[j + 2] == '"' {
                    break;
                }
            } else if ch == '"' {
                break;
            }
        }
        if ch == '\n' {
            if !triple && brace == 0 {
                return Err(LexError { line, msg: "unterminated string".into() });
            }
            line += 1;
        }
        if ch == '\\' && j + 1 < n {
            j += 2;
            continue;
        }
        if ch == '{' {
            brace += 1;
        } else if ch == '}' && brace > 0 {
            brace -= 1;
        } else if ch == '"' && brace > 0 {
            // a string inside {expr}: skip it
            let (_, nj, nl) = lex_string(src, j, line)?;
            j = nj;
            line = nl;
            continue;
        }
        j += 1;
    }
    let body = &src[body_start..j];
    let parts = if triple {
        let d = dedent(body);
        split_parts(&d, start + 1, false)?
    } else {
        split_parts(body, start, false)?
    };
    let mut t = Tok::new(TK::Str, "", start, true);
    t.parts = parts;
    Ok((t, j + qlen, line))
}

/// The `"""` code of a `native` block: no `{}` values and no `\` escapes, so the code stays as written.
fn lex_code(src: &[char], i: usize, line: u32) -> Result<(Tok, usize, u32), LexError> {
    let start = line;
    let mut line = line;
    let body = i + 3;
    let mut j = body;
    loop {
        if j + 3 > src.len() {
            return Err(LexError { line: start, msg: "unterminated string".into() });
        }
        if src[j] == '"' && src[j + 1] == '"' && src[j + 2] == '"' {
            break;
        }
        if src[j] == '\n' {
            line += 1;
        }
        j += 1;
    }
    let mut t = Tok::new(TK::Str, "", start, true);
    t.parts = vec![StrPart::Lit(dedent(&src[body..j]).into_iter().collect())];
    Ok((t, j + 3, line))
}

fn match_unit(src: &[char], j: usize) -> Option<&'static str> {
    let units = ["ms", "KB", "MB", "GB", "s", "m", "h", "d", "%"];
    for u in units {
        let uc: Vec<char> = u.chars().collect();
        if j + uc.len() <= src.len() && src[j..j + uc.len()] == uc[..] {
            let after = src.get(j + uc.len()).copied();
            if after.map_or(true, |c| !is_ident(c)) {
                return Some(u);
            }
        }
    }
    None
}

pub fn lex(text: &str, first_line: u32) -> Result<Vec<Tok>, LexError> {
    let src: Vec<char> = text.chars().collect();
    let n = src.len();
    let mut toks: Vec<Tok> = Vec::new();
    let mut i = 0;
    let mut line = first_line;
    let mut at_start = true;
    let mut sp = true;
    // inside a `native` block, `"""` holds code in another language: read as written
    let mut native = false;
    while i < n {
        let c = src[i];
        if at_start {
            let mut j = i;
            while j < n && src[j] == ' ' {
                j += 1;
            }
            if j < n && src[j] == '\t' {
                return Err(LexError { line, msg: "tab in indentation: indent with 2 spaces".into() });
            }
            if j >= n {
                break;
            }
            if src[j] == '\r' || src[j] == '\n' {
                i = if src[j] == '\r' && j + 1 < n && src[j + 1] == '\n' { j + 2 } else { j + 1 };
                line += 1;
                continue;
            }
            if src[j] == '#' && (j + 1 >= n || matches!(src[j + 1], ' ' | '\r' | '\n')) {
                while j < n && src[j] != '\n' {
                    j += 1;
                }
                i = j;
                continue;
            }
            if j == i {
                native = src[j..].starts_with(&['n', 'a', 't', 'i', 'v', 'e', ' ']);
            }
            let mut t = Tok::new(TK::Nl, "", line, true);
            t.v = (j - i).to_string();
            toks.push(t);
            i = j;
            at_start = false;
            sp = true;
            continue;
        }
        if c == '\n' {
            line += 1;
            i += 1;
            at_start = true;
            continue;
        }
        if c == ' ' || c == '\r' || c == '\t' {
            i += 1;
            sp = true;
            continue;
        }
        if c == '#' {
            // color #hex, otherwise a comment
            let mut j = i + 1;
            while j < n && src[j].is_ascii_hexdigit() {
                j += 1;
            }
            let len = j - i - 1;
            let after_ok = j >= n || !is_ident(src[j]);
            if (3..=8).contains(&len) && after_ok {
                let v: String = src[i..j].iter().collect();
                toks.push(Tok::new(TK::Color, &v, line, sp));
                i = j;
                sp = false;
                continue;
            }
            while i < n && src[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '"' {
            let triple = i + 2 < n && src[i + 1] == '"' && src[i + 2] == '"';
            let (mut t, ni, nl) = if native && triple { lex_code(&src, i, line)? } else { lex_string(&src, i, line)? };
            t.sp = sp;
            toks.push(t);
            i = ni;
            line = nl;
            sp = false;
            continue;
        }
        if c == '/' && regex_ok(&toks) {
            let mut j = i + 1;
            let mut esc = false;
            let mut cls = false;
            loop {
                if j >= n || src[j] == '\n' {
                    return Err(LexError { line, msg: "unterminated regex".into() });
                }
                let ch = src[j];
                if esc {
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '[' {
                    cls = true;
                } else if ch == ']' {
                    cls = false;
                } else if ch == '/' && !cls {
                    break;
                }
                j += 1;
            }
            j += 1;
            while j < n && src[j].is_ascii_alphabetic() {
                j += 1;
            }
            let v: String = src[i..j].iter().collect();
            toks.push(Tok::new(TK::Regex, &v, line, sp));
            i = j;
            sp = false;
            continue;
        }
        if is_ident_start(c) {
            let mut j = i + 1;
            while j < n && is_ident(src[j]) {
                j += 1;
            }
            let v: String = src[i..j].iter().collect();
            toks.push(Tok::new(TK::Name, &v, line, sp));
            i = j;
            sp = false;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < n && src[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < n && src[j] == '.' && src[j + 1].is_ascii_digit() {
                j += 1;
                while j < n && src[j].is_ascii_digit() {
                    j += 1;
                }
            }
            let mut v: String = src[i..j].iter().collect();
            let mut kind = TK::Num;
            if let Some(u) = match_unit(&src, j) {
                kind = unit_kind(u);
                v.push_str(u);
                j += u.chars().count();
            }
            toks.push(Tok::new(kind, &v, line, sp));
            i = j;
            sp = false;
            continue;
        }
        let mut matched = false;
        for op in OPS.iter() {
            let oc: Vec<char> = op.chars().collect();
            if i + oc.len() <= n && src[i..i + oc.len()] == oc[..] {
                toks.push(Tok::new(TK::Op, op, line, sp));
                i += oc.len();
                sp = false;
                matched = true;
                break;
            }
        }
        if !matched {
            return Err(LexError { line, msg: format!("unexpected character '{}'", c) });
        }
    }
    Ok(toks)
}

// ---------------------------------------------------------------- lines and blocks

#[derive(Clone, Debug)]
pub struct Node {
    pub indent: usize,
    pub toks: Vec<Tok>,
    pub line: u32,
    pub file: usize,
    pub kids: Vec<Node>,
}

fn is_open(t: &Tok) -> bool {
    t.k == TK::Op && matches!(t.v.as_str(), "(" | "[" | "{")
}
fn is_close(t: &Tok) -> bool {
    t.k == TK::Op && matches!(t.v.as_str(), ")" | "]" | "}")
}

fn needs_comma(last: &Tok, first: &Tok) -> bool {
    const END_OPS: [&str; 26] = [
        "(", "[", "{", ",", "=>", ":", "?", "??", "+", "-", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=",
        "=", "..", "+=", "-=", "->", ".", "?.",
    ];
    const START_OPS: [&str; 20] = [
        ")", "]", "}", ",", ".", "?.", "??", "+", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=", "?", ":",
        "..",
    ];
    if last.k == TK::Op && (END_OPS.contains(&last.v.as_str()) || last.v == "|") {
        return false;
    }
    if last.k == TK::Name && matches!(last.v.as_str(), "and" | "or" | "not" | "in" | "if" | "else") {
        return false;
    }
    if first.k == TK::Op && (START_OPS.contains(&first.v.as_str()) || first.v == "=>" || first.v == "|") {
        return false;
    }
    if first.k == TK::Name && matches!(first.v.as_str(), "and" | "or" | "in" | "if" | "else") {
        return false;
    }
    true
}

pub struct Diag {
    pub file: String,
    pub line: u32,
    pub code: &'static str,
    pub msg: String,
    pub hint: Option<String>,
}

/// Reads one file into its tree of logical lines.
pub fn read_tree(text: &str, file: usize, fname: &str, diags: &mut Vec<Diag>) -> Vec<Node> {
    let toks = match lex(text, 1) {
        Ok(t) => t,
        Err(e) => {
            diags.push(Diag { file: fname.into(), line: e.line, code: "E100", msg: e.msg, hint: None });
            return Vec::new();
        }
    };
    for t in toks.iter().filter(|t| t.k == TK::Regex) {
        let end = t.v.rfind('/').unwrap_or(t.v.len());
        let pat = t.v.get(1..end).unwrap_or("");
        let mut b = regex::RegexBuilder::new(pat);
        b.ignore_whitespace(t.v[end..].contains('x'));
        if let Err(e) = b.build() {
            let msg = e.to_string();
            let (m, hint) = if msg.contains("look-around") {
                ("this regex uses look-around ((?=, (?!, (?<=), which X doesn't support".to_string(), Some("match the text around it instead".to_string()))
            } else {
                (format!("this regex is not valid: {}", msg.lines().last().unwrap_or("").trim().trim_start_matches("error: ")), None)
            };
            diags.push(Diag { file: fname.into(), line: t.line, code: "E100", msg: m, hint });
        }
    }
    let mut raw: Vec<(usize, Vec<Tok>, u32)> = Vec::new();
    for t in toks {
        if t.k == TK::Nl {
            raw.push((t.v.parse().unwrap_or(0), Vec::new(), t.line));
        } else if let Some(cur) = raw.last_mut() {
            cur.1.push(t);
        }
    }
    let mut lines: Vec<(usize, Vec<Tok>, u32)> = Vec::new();
    let mut depth: i32 = 0;
    for (indent, ts, ln) in raw {
        if ts.is_empty() {
            continue;
        }
        let cont_dot = ts[0].is_op(".") && ts.len() > 1 && ts[1].k == TK::Name;
        let join = !lines.is_empty() && (depth > 0 || cont_dot);
        let was_inside = depth > 0;
        for t in &ts {
            if is_open(t) {
                depth += 1;
            } else if is_close(t) {
                depth = (depth - 1).max(0);
            }
        }
        if join {
            let prev = &mut lines.last_mut().unwrap().1;
            if was_inside && needs_comma(prev.last().unwrap(), &ts[0]) {
                prev.push(Tok::new(TK::Op, ",", ts[0].line, false));
            }
            prev.extend(ts);
        } else {
            lines.push((indent, ts, ln));
        }
    }
    if depth > 0 {
        let ln = lines.last().map_or(1, |l| l.2);
        diags.push(Diag { file: fname.into(), line: ln, code: "E104", msg: "a bracket is not closed".into(), hint: None });
    }
    // build the tree
    let mut root: Vec<Node> = Vec::new();
    // stack of paths: indices into nested kids
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new(); // (indent, path)
    for (indent, ts, ln) in lines {
        if indent % 2 == 1 {
            diags.push(Diag { file: fname.into(), line: ln, code: "E101", msg: "indent with 2 spaces per level".into(), hint: None });
        }
        while let Some((ind, _)) = stack.last() {
            if *ind >= indent {
                stack.pop();
            } else {
                break;
            }
        }
        let parent_indent: i64 = stack.last().map_or(-2, |s| s.0 as i64);
        if indent as i64 > parent_indent + 2 {
            diags.push(Diag {
                file: fname.into(),
                line: ln,
                code: "E101",
                msg: "indented more than one level (2 spaces) deeper than the line above".into(),
                hint: None,
            });
        }
        let node = Node { indent, toks: ts, line: ln, file, kids: Vec::new() };
        let path: Vec<usize> = match stack.last() {
            None => {
                root.push(node);
                vec![root.len() - 1]
            }
            Some((_, p)) => {
                let mut cur = &mut root[p[0]];
                for &ix in &p[1..] {
                    cur = &mut cur.kids[ix];
                }
                cur.kids.push(node);
                let mut np = p.clone();
                np.push(cur.kids.len() - 1);
                np
            }
        };
        stack.push((indent, path));
    }
    root
}
