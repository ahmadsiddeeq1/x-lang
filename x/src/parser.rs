// Expressions, statements, fields and blocks. Ported from proto/xcheck.py.

use crate::ast::*;
use crate::lexer::{lex, Node, StrPart, Tok, TK};

#[derive(Debug, Clone)]
pub struct PErr {
    pub line: u32,
    pub msg: String,
}

pub type R<T> = Result<T, PErr>;

pub fn perr<T>(line: u32, msg: impl Into<String>) -> R<T> {
    Err(PErr { line, msg: msg.into() })
}

pub struct P<'a> {
    pub t: &'a [Tok],
    pub i: usize,
    pub line: u32,
}

const API_METHODS: [&str; 4] = ["get", "post", "put", "delete"];
const ORDER_WORDS: [&str; 5] = ["desc", "asc", "nulls", "first", "last"];

fn bin_op(t: &Tok, p: &P) -> Option<(BinOp, u8)> {
    if t.k == TK::Op {
        return match t.v.as_str() {
            "??" => Some((BinOp::Coalesce, 3)),
            "==" => Some((BinOp::Eq, 7)),
            "!=" => Some((BinOp::Ne, 7)),
            "<" => Some((BinOp::Lt, 7)),
            "<=" => Some((BinOp::Le, 7)),
            ">" => Some((BinOp::Gt, 7)),
            ">=" => Some((BinOp::Ge, 7)),
            "+" => Some((BinOp::Add, 9)),
            "-" => Some((BinOp::Sub, 9)),
            "*" => Some((BinOp::Mul, 10)),
            "/" => Some((BinOp::Div, 10)),
            "%" => Some((BinOp::Mod, 10)),
            _ => None,
        };
    }
    if t.k == TK::Name {
        return match t.v.as_str() {
            "or" => Some((BinOp::Or, 4)),
            "and" => Some((BinOp::And, 5)),
            "in" => Some((BinOp::In, 7)),
            "not" if p.is_name_at("in", 1) => Some((BinOp::NotIn, 7)),
            _ => None,
        };
    }
    None
}

pub fn parse_dur(v: &str) -> i64 {
    let (num, unit) = split_unit(v);
    let n: f64 = num.parse().unwrap_or(0.0);
    let ms = match unit {
        "ms" => 1.0,
        "s" => 1000.0,
        "m" => 60_000.0,
        "h" => 3_600_000.0,
        "d" => 86_400_000.0,
        _ => 1.0,
    };
    (n * ms) as i64
}

pub fn parse_size(v: &str) -> i64 {
    let (num, unit) = split_unit(v);
    let n: f64 = num.parse().unwrap_or(0.0);
    let m = match unit {
        "KB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (n * m) as i64
}

fn split_unit(v: &str) -> (&str, &str) {
    let idx = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    (&v[..idx], &v[idx..])
}

impl<'a> P<'a> {
    pub fn new(t: &'a [Tok], line: u32) -> P<'a> {
        P { t, i: 0, line }
    }
    pub fn peek(&self) -> Option<&'a Tok> {
        self.t.get(self.i)
    }
    pub fn peek_at(&self, k: usize) -> Option<&'a Tok> {
        self.t.get(self.i + k)
    }
    pub fn eof(&self) -> bool {
        self.i >= self.t.len()
    }
    pub fn next(&mut self) -> R<&'a Tok> {
        match self.t.get(self.i) {
            Some(t) => {
                self.i += 1;
                Ok(t)
            }
            None => perr(self.line, "the line ends too early"),
        }
    }
    pub fn is_op(&self, v: &str) -> bool {
        self.peek().map_or(false, |t| t.is_op(v))
    }
    pub fn is_op_at(&self, v: &str, k: usize) -> bool {
        self.peek_at(k).map_or(false, |t| t.is_op(v))
    }
    pub fn is_name(&self, v: &str) -> bool {
        self.peek().map_or(false, |t| t.is_name(v))
    }
    pub fn is_name_at(&self, v: &str, k: usize) -> bool {
        self.peek_at(k).map_or(false, |t| t.is_name(v))
    }
    pub fn is_any_name(&self) -> bool {
        self.peek().map_or(false, |t| t.k == TK::Name)
    }
    pub fn err<T>(&self, msg: &str) -> R<T> {
        let line = self.peek().map_or(self.line, |t| t.line);
        let mut m = msg.to_string();
        if let Some(t) = self.peek() {
            if t.k == TK::Name && !msg.contains("unexpected") {
                m.push_str(&format!(" (at '{}')", t.v));
            }
        }
        perr(line, m)
    }
    pub fn expect_op(&mut self, v: &str) -> R<&'a Tok> {
        if !self.is_op(v) {
            return self.err(&format!("expected '{}'", v));
        }
        self.next()
    }
    pub fn expect_name(&mut self) -> R<&'a Tok> {
        if !self.is_any_name() {
            return self.err("expected a name");
        }
        self.next()
    }
    pub fn rest(&mut self) -> &'a [Tok] {
        let r = &self.t[self.i..];
        self.i = self.t.len();
        r
    }

    // ------------------------------------------------------------ expressions

    pub fn can_start(t: Option<&Tok>) -> bool {
        match t {
            None => false,
            Some(t) => match t.k {
                TK::Name => !matches!(t.v.as_str(), "if" | "else" | "and" | "or" | "desc" | "asc"),
                TK::Num | TK::Dur | TK::Size | TK::Pct | TK::Str | TK::Regex | TK::Color => true,
                TK::Op => matches!(t.v.as_str(), "(" | "[" | "{" | "-" | ".." | "..."),
                TK::Nl => false,
            },
        }
    }

    pub fn expr(&mut self, bp: u8) -> R<Expr> {
        let mut left = self.unary()?;
        loop {
            let t = match self.peek() {
                None => break,
                Some(t) => t,
            };
            if t.is_op("?") && bp <= 2 {
                self.next()?;
                let a = self.expr(0)?;
                self.expect_op(":")?;
                let b = self.expr(2)?;
                left = Expr::Tern(Box::new(left), Box::new(a), Box::new(b), t.line);
                continue;
            }
            if t.is_name("if") && bp <= 1 {
                self.next()?;
                let c = self.expr(2)?;
                left = Expr::Iff(Box::new(left), Box::new(c), t.line);
                continue;
            }
            if t.is_op("..") && bp <= 8 {
                self.next()?;
                if !P::can_start(self.peek()) {
                    left = Expr::Range(Some(Box::new(left)), None, t.line);
                    continue;
                }
                let r = self.expr(9)?;
                left = Expr::Range(Some(Box::new(left)), Some(Box::new(r)), t.line);
                continue;
            }
            let (op, p) = match bin_op(t, self) {
                Some(x) => x,
                None => break,
            };
            if p < bp {
                break;
            }
            self.next()?;
            if op == BinOp::NotIn {
                self.next()?;
            }
            let right = self.expr(p + 1)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right), t.line);
        }
        Ok(left)
    }

    pub fn unary(&mut self) -> R<Expr> {
        let t = match self.peek() {
            None => return self.err("expected a value"),
            Some(t) => t,
        };
        if t.is_op("-") {
            self.next()?;
            let e = self.expr(11)?;
            // fold negative literals
            return Ok(match e {
                Expr::Lit(Lit::Int(n), l) => Expr::Lit(Lit::Int(-n), l),
                Expr::Lit(Lit::Num(n), l) => Expr::Lit(Lit::Num(-n), l),
                other => Expr::Neg(Box::new(other), t.line),
            });
        }
        if t.is_name("not") {
            self.next()?;
            let e = self.expr(6)?;
            return Ok(Expr::Not(Box::new(e), t.line));
        }
        if t.is_op("...") {
            self.next()?;
            let e = self.expr(9)?;
            return Ok(Expr::Spread(Box::new(e), t.line));
        }
        if t.is_op("..") {
            self.next()?;
            let e = self.expr(9)?;
            return Ok(Expr::Range(None, Some(Box::new(e)), t.line));
        }
        let e = self.primary()?;
        self.postfix(e)
    }

    fn find_close(&self, from: usize) -> Option<usize> {
        find_close(self.t, from)
    }

    pub fn primary(&mut self) -> R<Expr> {
        let t = self.next()?;
        let ln = t.line;
        match t.k {
            TK::Name => {
                let v = t.v.as_str();
                if self.is_op("=>") {
                    self.next()?;
                    let body = self.lambda_body()?;
                    return Ok(Expr::Lambda(vec![v.to_string()], Box::new(body), ln));
                }
                if API_METHODS.contains(&v) {
                    if let Some(n) = self.peek() {
                        if n.k == TK::Name && n.sp {
                            return self.api(v, ln, false);
                        }
                    }
                }
                if v == "paged" {
                    if let Some(n) = self.peek() {
                        if n.k == TK::Name && API_METHODS.contains(&n.v.as_str()) {
                            let m = self.next()?.v.clone();
                            return self.api(&m, ln, true);
                        }
                    }
                }
                if v == "match" {
                    let subj = if P::can_start(self.peek()) { Some(Box::new(self.expr(0)?)) } else { None };
                    return Ok(Expr::Match(subj, Vec::new(), ln));
                }
                match v {
                    "true" => Ok(Expr::Lit(Lit::Bool(true), ln)),
                    "false" => Ok(Expr::Lit(Lit::Bool(false), ln)),
                    "null" => Ok(Expr::Lit(Lit::Null, ln)),
                    _ => Ok(Expr::Name(v.to_string(), ln)),
                }
            }
            TK::Num => {
                if t.v.contains('.') {
                    Ok(Expr::Lit(Lit::Num(t.v.parse().unwrap_or(0.0)), ln))
                } else {
                    match t.v.parse::<i64>() {
                        Ok(n) => Ok(Expr::Lit(Lit::Int(n), ln)),
                        Err(_) => Ok(Expr::Lit(Lit::Num(t.v.parse().unwrap_or(0.0)), ln)),
                    }
                }
            }
            TK::Dur => Ok(Expr::Lit(Lit::Dur(parse_dur(&t.v)), ln)),
            TK::Size => Ok(Expr::Lit(Lit::Size(parse_size(&t.v)), ln)),
            TK::Pct => {
                let n: f64 = t.v.trim_end_matches('%').parse().unwrap_or(0.0);
                Ok(Expr::Lit(Lit::Pct(n), ln))
            }
            TK::Regex => Ok(Expr::Lit(Lit::Regex(t.v.clone()), ln)),
            TK::Color => Ok(Expr::Lit(Lit::Color(t.v.clone()), ln)),
            TK::Str => Ok(Expr::Str(parse_str(t)?, ln)),
            TK::Op => {
                match t.v.as_str() {
                    "(" => {
                        let open = self.i - 1;
                        if let Some(j) = self.find_close(open) {
                            if j + 1 < self.t.len() && self.t[j + 1].is_op("=>") {
                                let params: Vec<String> =
                                    self.t[self.i..j].iter().filter(|x| x.k == TK::Name).map(|x| x.v.clone()).collect();
                                self.i = j + 2;
                                let body = self.lambda_body()?;
                                return Ok(Expr::Lambda(params, Box::new(body), ln));
                            }
                        }
                        if self.is_op(")") {
                            self.next()?;
                            return Ok(Expr::Tuple(Vec::new(), ln));
                        }
                        let mut items = vec![self.expr(0)?];
                        while self.is_op(",") {
                            self.next()?;
                            if self.is_op(")") {
                                break;
                            }
                            items.push(self.expr(0)?);
                        }
                        self.expect_op(")")?;
                        if items.len() == 1 {
                            Ok(items.pop().unwrap())
                        } else {
                            Ok(Expr::Tuple(items, ln))
                        }
                    }
                    "[" => {
                        let mut items = Vec::new();
                        while !self.is_op("]") {
                            items.push(self.expr(0)?);
                            if self.is_op(",") {
                                self.next()?;
                            } else if !self.is_op("]") {
                                return self.err("expected ',' or ']'");
                            }
                        }
                        self.next()?;
                        Ok(Expr::List(items, ln))
                    }
                    "{" => {
                        let mut entries = Vec::new();
                        while !self.is_op("}") {
                            if self.is_op("...") {
                                self.next()?;
                                entries.push((None, self.expr(0)?));
                            } else if self.peek().map_or(false, |x| x.k == TK::Name || x.k == TK::Str) && self.is_op_at(":", 1) {
                                let k = self.next()?;
                                self.next()?;
                                let key = if k.k == TK::Str { str_lit_text(k) } else { k.v.clone() };
                                entries.push((Some(key), self.expr(0)?));
                            } else if self.is_any_name() {
                                let k = self.next()?;
                                entries.push((Some(k.v.clone()), Expr::Name(k.v.clone(), k.line)));
                            } else {
                                return self.err("expected a key");
                            }
                            if self.is_op(",") {
                                self.next()?;
                            } else if !self.is_op("}") {
                                return self.err("expected ',' or '}'");
                            }
                        }
                        self.next()?;
                        Ok(Expr::Map(entries, ln))
                    }
                    _ => perr(ln, format!("unexpected '{}'", t.v)),
                }
            }
            TK::Nl => perr(ln, "unexpected line break"),
        }
    }

    fn lambda_body(&mut self) -> R<Expr> {
        let e = self.expr(0)?;
        if self.is_op("=") {
            let l = self.next()?.line;
            let v = self.expr(0)?;
            return Ok(Expr::AssignE(Box::new(e), Box::new(v), l));
        }
        Ok(e)
    }

    pub fn postfix(&mut self, mut e: Expr) -> R<Expr> {
        loop {
            let t = match self.peek() {
                Some(t) if t.k == TK::Op => t,
                _ => break,
            };
            if (t.v == "." || t.v == "?.") && self.peek_at(1).map_or(false, |x| x.k == TK::Name) {
                self.next()?;
                let name = self.next()?;
                e = Expr::Member(Box::new(e), name.v.clone(), t.v == "?.", name.line);
                continue;
            }
            if t.v == "(" && !t.sp {
                self.next()?;
                let (args, kwargs) = self.args(")")?;
                e = Expr::Call(Box::new(e), args, kwargs, t.line);
                continue;
            }
            if t.v == "[" && !t.sp {
                self.next()?;
                let idx = self.expr(0)?;
                self.expect_op("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx), t.line);
                continue;
            }
            if t.v == "{" && !t.sp {
                self.next()?;
                let items = self.out_items(Some("}"))?;
                self.expect_op("}")?;
                e = Expr::Pick(Box::new(e), items, t.line);
                continue;
            }
            break;
        }
        Ok(e)
    }

    pub fn args(&mut self, close: &str) -> R<(Vec<Arg>, Vec<(String, Expr)>)> {
        let mut args = Vec::new();
        let mut kwargs = Vec::new();
        while !self.is_op(close) {
            if self.eof() {
                return self.err(&format!("expected '{}'", close));
            }
            if self.is_any_name() && self.is_op_at(":", 1) {
                let k = self.next()?.v.clone();
                self.next()?;
                kwargs.push((k, self.expr(0)?));
            } else {
                let e = self.expr(0)?;
                let mut a = Arg { e, desc: false, nulls_first: None };
                while let Some(w) = self.peek() {
                    if w.k != TK::Name || !ORDER_WORDS.contains(&w.v.as_str()) {
                        break;
                    }
                    self.next()?;
                    match w.v.as_str() {
                        "desc" => a.desc = true,
                        "asc" => a.desc = false,
                        "first" => a.nulls_first = Some(true),
                        "last" => a.nulls_first = Some(false),
                        _ => {}
                    }
                }
                args.push(a);
            }
            if self.is_op(",") {
                self.next()?;
            } else if !self.is_op(close) {
                return self.err(&format!("expected ',' or '{}'", close));
            }
        }
        self.next()?;
        Ok((args, kwargs))
    }

    fn api(&mut self, method: &str, ln: u32, paged: bool) -> R<Expr> {
        let mut segs: Vec<ApiSeg> = Vec::new();
        let mut buf = String::new();
        let mut cur_expr: Option<Expr> = None;
        let mut first = true;
        loop {
            let t = match self.peek() {
                None => break,
                Some(t) => t,
            };
            if (!first && t.sp) || t.is_op("(") {
                break;
            }
            first = false;
            if t.is_op("/") {
                segs.push(match cur_expr.take() {
                    Some(e) => ApiSeg::Expr(e),
                    None => ApiSeg::Lit(std::mem::take(&mut buf)),
                });
                buf.clear();
                self.next()?;
                continue;
            }
            if t.is_op("{") {
                self.next()?;
                cur_expr = Some(self.expr(0)?);
                self.expect_op("}")?;
                continue;
            }
            if t.k == TK::Name || t.k == TK::Num || t.is_op("-") || t.is_op(":") {
                buf.push_str(&t.v);
                self.next()?;
                continue;
            }
            break;
        }
        segs.push(match cur_expr.take() {
            Some(e) => ApiSeg::Expr(e),
            None => ApiSeg::Lit(buf),
        });
        let (mut args, mut kwargs) = (Vec::new(), Vec::new());
        if self.is_op("(") && !self.peek().unwrap().sp {
            self.next()?;
            let r = self.args(")")?;
            args = r.0;
            kwargs = r.1;
        }
        let mut opts = Vec::new();
        if paged && self.is_name("on_first") && self.is_op_at("(", 1) {
            self.next()?;
            self.next()?;
            opts = self.args(")")?.0.into_iter().map(|a| a.e).collect();
        }
        Ok(Expr::Api(Box::new(ApiCall { method: method.to_string(), segs, args, kwargs, paged, opts, line: ln })))
    }

    pub fn out_items(&mut self, close: Option<&str>) -> R<Vec<OutItem>> {
        let mut items = Vec::new();
        while !self.eof() && !close.map_or(false, |c| self.is_op(c)) {
            let t = self.peek().unwrap();
            if t.is_op(",") {
                self.next()?;
                continue;
            }
            if t.is_op("...") {
                self.next()?;
                items.push(OutItem::Default);
                continue;
            }
            if t.k == TK::Name && self.is_op_at(":", 1) {
                self.next()?;
                self.next()?;
                let e = self.expr(0)?;
                items.push(OutItem::Key(t.v.clone(), e, false));
                continue;
            }
            if t.k == TK::Name && self.is_op_at("?", 1) && self.is_op_at(":", 2) {
                self.next()?;
                self.next()?;
                self.next()?;
                let e = self.expr(0)?;
                items.push(OutItem::Key(t.v.clone(), e, true));
                continue;
            }
            items.push(OutItem::Path(self.unary()?));
        }
        Ok(items)
    }

    // ------------------------------------------------------------ types and fields

    pub fn parse_type(&mut self) -> R<TypeRef> {
        let t = match self.peek() {
            None => return self.err("expected a type"),
            Some(t) => t,
        };
        if t.is_op("[") {
            self.next()?;
            let inner = self.parse_type()?;
            while !self.is_op("]") {
                if self.eof() {
                    return self.err("expected ']'");
                }
                self.next()?;
            }
            self.next()?;
            return Ok(TypeRef::List(Box::new(inner)));
        }
        if t.is_op("{") {
            match self.find_close(self.i) {
                None => return self.err("expected '}'"),
                Some(j) => self.i = j + 1,
            }
            return Ok(TypeRef::Map);
        }
        if t.is_name("fn") && self.is_op_at("(", 1) {
            self.next()?;
            match self.find_close(self.i) {
                None => return self.err("expected ')'"),
                Some(j) => self.i = j + 1,
            }
            return Ok(TypeRef::Fn);
        }
        if t.k == TK::Name && self.is_op_at("|", 1) {
            let mut vals = vec![self.next()?.v.clone()];
            while self.is_op("|") {
                self.next()?;
                vals.push(self.expect_name()?.v.clone());
            }
            return Ok(TypeRef::Inline(vals));
        }
        if t.k == TK::Name {
            self.next()?;
            return Ok(TypeRef::Named(t.v.clone(), t.line));
        }
        self.err("expected a type")
    }

    fn atom(&mut self) -> R<Option<Expr>> {
        let t = match self.peek() {
            None => return Ok(None),
            Some(t) => t,
        };
        if t.k == TK::Num {
            return Ok(Some(self.primary()?));
        }
        if t.is_op("-") && self.peek_at(1).map_or(false, |x| x.k == TK::Num) {
            self.next()?;
            let e = self.primary()?;
            return Ok(Some(match e {
                Expr::Lit(Lit::Int(n), l) => Expr::Lit(Lit::Int(-n), l),
                Expr::Lit(Lit::Num(n), l) => Expr::Lit(Lit::Num(-n), l),
                e => e,
            }));
        }
        if t.k == TK::Name
            && !matches!(
                t.v.as_str(),
                "unique" | "index" | "hidden" | "link" | "on" | "order" | "where" | "confirmed" | "current" | "distinct" | "different" | "mobile"
            )
        {
            self.next()?;
            let mut e = Expr::Name(t.v.clone(), t.line);
            while self.is_op(".") && self.peek_at(1).map_or(false, |x| x.k == TK::Name) {
                self.next()?;
                let n = self.next()?;
                e = Expr::Member(Box::new(e), n.v.clone(), false, n.line);
            }
            return Ok(Some(e));
        }
        Ok(None)
    }

    /// Modifiers, range limits and `?` after a type.
    pub fn limits(&mut self, f: &mut Field) -> R<()> {
        let is_file = matches!(&f.ty, Some(TypeRef::Named(n, _)) if n == "file" || n == "image");
        loop {
            let t = match self.peek() {
                None => break,
                Some(t) => t,
            };
            if t.is_name("mobile") {
                self.next()?;
                f.mobile = true;
                continue;
            }
            if is_file {
                if t.k == TK::Size {
                    f.max_size = Some(Expr::Lit(Lit::Size(parse_size(&t.v)), t.line));
                    self.next()?;
                    continue;
                }
                if t.k == TK::Name && FILE_EXTS.contains(&t.v.as_str()) {
                    f.exts.push(t.v.clone());
                    self.next()?;
                    continue;
                }
                if t.is_name("config") && self.is_op_at(".", 1) {
                    let e = self.atom()?;
                    f.max_size = e;
                    continue;
                }
            }
            break;
        }
        let save = self.i;
        let lo = self.atom()?;
        if self.is_op("..") {
            self.next()?;
            let hi = self.atom()?;
            f.lo = lo;
            f.hi = hi;
            f.has_range = true;
        } else {
            self.i = save;
        }
        if self.is_op("?") {
            self.next()?;
            f.nullable = true;
        }
        Ok(())
    }
}

pub const FILE_EXTS: [&str; 22] = [
    "jpg", "jpeg", "png", "webp", "gif", "heic", "svg", "pdf", "mp4", "mov", "webm", "mp3", "wav", "m4a", "txt",
    "csv", "json", "doc", "docx", "xls", "xlsx", "zip",
];

pub fn find_close(toks: &[Tok], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (j, t) in toks.iter().enumerate().skip(from) {
        if t.k == TK::Op {
            match t.v.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

pub fn split_top(toks: &[Tok]) -> Vec<&[Tok]> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, t) in toks.iter().enumerate() {
        if t.k == TK::Op {
            match t.v.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "," if depth == 0 => {
                    parts.push(&toks[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < toks.len() {
        parts.push(&toks[start..]);
    }
    parts
}

pub fn str_lit_text(t: &Tok) -> String {
    let mut s = String::new();
    for p in &t.parts {
        match p {
            StrPart::Lit(x) => s.push_str(x),
            StrPart::Expr(x, _) => {
                s.push('{');
                s.push_str(x);
                s.push('}');
            }
        }
    }
    s
}

pub fn parse_str(t: &Tok) -> R<Vec<StrSeg>> {
    let mut out = Vec::new();
    for part in &t.parts {
        match part {
            StrPart::Lit(s) => out.push(StrSeg::Lit(s.clone())),
            StrPart::Expr(text, ln) => {
                let toks = match lex(text, *ln) {
                    Ok(t) => t,
                    Err(e) => return perr(e.line, e.msg),
                };
                let toks: Vec<Tok> = toks.into_iter().filter(|x| x.k != TK::Nl).collect();
                if toks.is_empty() {
                    return perr(*ln, "empty {} in a string");
                }
                let mut p = P::new(&toks, *ln);
                let e = p.expr(0)?;
                if !p.eof() {
                    return p.err("unexpected text in {}");
                }
                out.push(StrSeg::Expr(e));
            }
        }
    }
    Ok(out)
}

/// `name Type [limits][?] [= default] [mods] ["Label"]`; also params with rules.
/// Returns Err for syntax errors and Ok(Err((name, expr))) for a computed field `name = expr`.
pub fn parse_field(toks: &[Tok], line: u32, file: usize, param: bool) -> R<Result<Field, (String, Expr)>> {
    let mut p = P::new(toks, line);
    let name = p.expect_name()?;
    if p.is_op("=") && !param {
        p.next()?;
        let e = p.expr(0)?;
        if !p.eof() {
            return p.err("unexpected text after the value");
        }
        return Ok(Err((name.v.clone(), e)));
    }
    let mut f = Field::new(&name.v, name.line, file);
    f.ty = Some(p.parse_type()?);
    p.limits(&mut f)?;
    if p.is_op("=") {
        p.next()?;
        f.default = Some(p.expr(2)?);
    }
    while !p.eof() {
        let t = p.peek().unwrap();
        if t.k == TK::Str {
            f.label = Some(str_lit_text(t));
            p.next()?;
            continue;
        }
        if t.is_op("?") {
            p.next()?;
            f.nullable = true;
            continue;
        }
        if t.is_op("=") && f.default.is_none() {
            p.next()?;
            f.default = Some(p.expr(2)?);
            continue;
        }
        if t.k != TK::Name {
            return perr(t.line, format!("unexpected '{}'", t.v));
        }
        let v = t.v.as_str();
        p.next()?;
        if matches!(v, "unique" | "distinct" | "different") && p.is_op("(") && !p.peek().unwrap().sp {
            p.next()?;
            let arg = p.expect_name()?;
            p.expect_op(")")?;
            f.rules.push((v.to_string(), arg.v.clone()));
            continue;
        }
        match v {
            "unique" => f.unique = true,
            "index" => f.index = true,
            "hidden" => f.hidden = true,
            "link" => f.link = true,
            "confirmed" => f.confirmed = true,
            "current" => f.current = true,
            "distinct" => f.distinct = true,
            "mobile" => f.mobile = true,
            "on" if p.is_name("delete") => {
                p.next()?;
                let act = p.expect_name()?;
                if !matches!(act.v.as_str(), "cascade" | "null" | "restrict") {
                    return perr(act.line, "on delete takes cascade, null or restrict");
                }
                f.on_delete = Some(act.v.clone());
            }
            "order" => loop {
                let n = p.expect_name()?;
                let mut desc = false;
                while let Some(w) = p.peek() {
                    if w.k != TK::Name || !ORDER_WORDS.contains(&w.v.as_str()) {
                        break;
                    }
                    if w.v == "desc" {
                        desc = true;
                    }
                    p.next()?;
                }
                f.order.push(OrderSpec { field: n.v.clone(), desc });
                if p.is_op(",") {
                    p.next()?;
                    continue;
                }
                break;
            },
            "where" if param => {
                f.where_ = Some(p.expr(0)?);
            }
            _ => return perr(t.line, format!("unknown field option '{}'", v)),
        }
    }
    Ok(Ok(f))
}

/// `(a Type, b = default, ...)` starting at the '('.
pub fn parse_params(p: &mut P, file: usize) -> R<Vec<Field>> {
    if !p.is_op("(") {
        return Ok(Vec::new());
    }
    let j = match find_close(p.t, p.i) {
        None => return p.err("expected ')'"),
        Some(j) => j,
    };
    let inner = &p.t[p.i + 1..j];
    p.i = j + 1;
    let mut out = Vec::new();
    for part in split_top(inner) {
        if part.is_empty() {
            continue;
        }
        if part.len() >= 2 && part[0].k == TK::Name && part[1].is_op("=") {
            let mut f = Field::new(&part[0].v, part[0].line, file);
            let mut pp = P::new(&part[2..], part[0].line);
            f.default = Some(pp.expr(0)?);
            if !pp.eof() {
                return pp.err("unexpected text after the default");
            }
            out.push(f);
            continue;
        }
        if part.len() == 1 && part[0].k == TK::Name {
            out.push(Field::new(&part[0].v, part[0].line, file));
            continue;
        }
        match parse_field(part, part[0].line, file, true)? {
            Ok(f) => out.push(f),
            Err((n, _)) => return perr(part[0].line, format!("'{}' needs a type", n)),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- statements

enum Head {
    Done(Stmt),
    If(Expr, Option<Stmt>, u32),
    ElseIf(Expr, Option<Stmt>, u32),
    Else(Option<Stmt>, u32),
    For(Vec<String>, Expr, Option<Stmt>, u32),
    Try(u32),
    Catch(Option<String>, Option<String>, u32),
    Block(String, i64, u32),
    Lock(Expr, Option<Expr>, Option<Expr>, u32),
}

fn top_assign(toks: &[Tok]) -> Option<usize> {
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate() {
        if t.k != TK::Op {
            continue;
        }
        match t.v.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "=" | "+=" | "-=" if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn inline_rest(p: &mut P) -> R<Option<Stmt>> {
    if p.eof() {
        return Ok(None);
    }
    if !p.is_op(":") {
        return p.err("expected ':' or the end of the line");
    }
    p.next()?;
    let line = p.line;
    let rest = p.rest();
    if rest.is_empty() {
        return perr(line, "expected a statement after ':'");
    }
    Ok(Some(parse_stmt(rest, line)?))
}

fn parse_clauses(p: &mut P, cl: &mut Clauses) -> R<()> {
    while !p.eof() {
        let w = p.expect_name()?;
        match w.v.as_str() {
            "status" => {
                let n = p.next()?;
                if n.k != TK::Num {
                    return perr(n.line, "status takes a number");
                }
                cl.status = n.v.parse().ok();
            }
            "msg" => cl.msg = Some(parse_msg(p)?),
            "meta" => cl.meta = Some(p.expr(0)?),
            "with" => cl.with = Some(p.expr(0)?),
            _ => return perr(w.line, format!("expected status, msg, meta or with, not '{}'", w.v)),
        }
    }
    Ok(())
}

fn parse_msg(p: &mut P) -> R<Msg> {
    let t = match p.peek() {
        None => return p.err("msg takes a key, \"text\" or (expr)"),
        Some(t) => t,
    };
    if t.k == TK::Name {
        p.next()?;
        return Ok(Msg::Key(t.v.clone()));
    }
    if t.k == TK::Str || t.is_op("(") {
        return Ok(Msg::Expr(p.primary()?));
    }
    p.err("msg takes a key, \"text\" or (expr)")
}

fn parse_fail(p: &mut P, line: u32) -> R<Stmt> {
    let t = match p.peek() {
        None => return p.err("fail takes a code or an error value"),
        Some(t) => t,
    };
    let nxt = p.peek_at(1);
    let code_form = t.k == TK::Name
        && match nxt {
            None => true,
            Some(n) => {
                n.k == TK::Num
                    || ((n.is_op("{") || n.is_op("(")) && n.sp)
                    || (n.k == TK::Name && (n.v == "msg" || n.v == "with"))
            }
        };
    if !code_form {
        let e = p.expr(0)?;
        if !p.eof() {
            return p.err("unexpected text after the error value");
        }
        return Ok(Stmt::Fail(None, Some(e), Clauses::default(), line));
    }
    p.next()?;
    let mut cl = Clauses::default();
    if p.peek().map_or(false, |x| x.k == TK::Num) {
        cl.status = p.next()?.v.parse().ok();
    }
    if p.is_op("{") || p.is_op("(") {
        cl.data = Some(p.primary()?);
    }
    parse_clauses(p, &mut cl)?;
    Ok(Stmt::Fail(Some(t.v.clone()), None, cl, line))
}

pub fn parse_word(p: &mut P) -> R<String> {
    let mut w = p.expect_name()?.v.clone();
    while p.is_op("-") && !p.peek().unwrap().sp && p.peek_at(1).map_or(false, |x| x.k == TK::Name && !x.sp) {
        p.next()?;
        w.push('-');
        w.push_str(&p.next()?.v);
    }
    Ok(w)
}

fn ui_stmt(kind: &str, exprs: Vec<Expr>, act: Option<Stmt>, line: u32) -> Stmt {
    Stmt::Ui(
        Box::new(UiStmt { kind: kind.to_string(), exprs, act: act.map(Box::new), body: Vec::new(), word: None, error: false, ms: 0 }),
        line,
    )
}

fn parse_item(p: &mut P, line: u32) -> R<Stmt> {
    p.next()?;
    let mut exprs = Vec::new();
    let mut word = None;
    let mut error = false;
    if p.is_op("(") {
        exprs.push(p.primary()?);
    } else {
        word = Some(parse_word(p)?);
    }
    if !(p.peek().map_or(false, |x| x.k == TK::Str) || p.is_op("(")) {
        return p.err("item takes an icon and a \"Label\"");
    }
    exprs.push(p.primary()?);
    while !p.eof() && !p.is_op("->") {
        if p.is_name("error") {
            p.next()?;
            error = true;
        } else if p.is_name("if") {
            p.next()?;
            exprs.push(p.expr(0)?);
        } else {
            return p.err("unexpected text in a menu item");
        }
    }
    if !p.is_op("->") {
        return p.err("a menu item needs '-> action'");
    }
    p.next()?;
    let rest = p.rest();
    let act = parse_stmt(rest, line)?;
    let mut s = ui_stmt("item", exprs, Some(act), line);
    if let Stmt::Ui(u, _) = &mut s {
        u.word = word;
        u.error = error;
    }
    Ok(s)
}

/// One statement from one logical line (without its indented block).
pub fn parse_stmt(toks: &[Tok], line: u32) -> R<Stmt> {
    match parse_head(toks, line)? {
        Head::Done(s) => Ok(s),
        Head::If(c, Some(s), l) => Ok(Stmt::If(vec![(c, vec![s])], None, l)),
        Head::For(n, it, Some(s), l) => Ok(Stmt::For(n, it, vec![s], l)),
        _ => perr(line, "this statement needs an indented block"),
    }
}

fn parse_head(toks: &[Tok], line: u32) -> R<Head> {
    let mut p = P::new(toks, line);
    let t = match p.peek() {
        None => return perr(line, "empty statement"),
        Some(t) => t,
    };
    let v = if t.k == TK::Name { t.v.as_str() } else { "" };
    match v {
        "if" => {
            p.next()?;
            let c = p.expr(0)?;
            let s = inline_rest(&mut p)?;
            return Ok(Head::If(c, s, line));
        }
        "else" => {
            p.next()?;
            if p.is_name("if") {
                p.next()?;
                let c = p.expr(0)?;
                let s = inline_rest(&mut p)?;
                return Ok(Head::ElseIf(c, s, line));
            }
            let s = inline_rest(&mut p)?;
            return Ok(Head::Else(s, line));
        }
        "for" => {
            p.next()?;
            let mut names = vec![p.expect_name()?.v.clone()];
            if p.is_op(",") {
                p.next()?;
                names.push(p.expect_name()?.v.clone());
            }
            if !p.is_name("in") {
                return p.err("expected 'in'");
            }
            p.next()?;
            let it = p.expr(0)?;
            let s = inline_rest(&mut p)?;
            return Ok(Head::For(names, it, s, line));
        }
        "return" => {
            p.next()?;
            let mut exprs = Vec::new();
            if !p.eof() && !(p.is_name("status") || p.is_name("msg") || p.is_name("meta")) {
                exprs.push(p.expr(0)?);
                while p.is_op(",") {
                    p.next()?;
                    exprs.push(p.expr(0)?);
                }
            }
            let mut cl = Clauses::default();
            parse_clauses(&mut p, &mut cl)?;
            return Ok(Head::Done(Stmt::Return(exprs, cl, line)));
        }
        "check" => {
            p.next()?;
            let c = p.expr(0)?;
            if !p.is_name("else") {
                return p.err("expected 'else fail ...' or 'else invalid ...'");
            }
            p.next()?;
            let rest = p.rest();
            let s = parse_stmt(rest, line)?;
            return Ok(Head::Done(Stmt::Check(c, Box::new(s), line)));
        }
        "fail" => {
            p.next()?;
            return Ok(Head::Done(parse_fail(&mut p, line)?));
        }
        "invalid" if toks.len() > 1 => {
            p.next()?;
            let f = p.expect_name()?.v.clone();
            p.expect_op(":")?;
            let c = p.expect_name()?.v.clone();
            if !p.eof() {
                return p.err("unexpected text after the code");
            }
            return Ok(Head::Done(Stmt::Invalid(f, c, line)));
        }
        "try" if toks.len() == 1 => return Ok(Head::Try(line)),
        "continue" if toks.len() == 1 => return Ok(Head::Done(Stmt::Continue(line))),
        "break" if toks.len() == 1 => return Ok(Head::Done(Stmt::Break(line))),
        "back" if toks.len() == 1 => return Ok(Head::Done(ui_stmt("back", vec![], None, line))),
        "transaction" if toks.len() == 1 => return Ok(Head::Block("transaction".into(), 0, line)),
        "menu" if toks.len() == 1 => return Ok(Head::Block("menu".into(), 0, line)),
        "catch" => {
            p.next()?;
            let mut ty = None;
            let mut var = None;
            if p.is_any_name() && p.peek().unwrap().v.chars().next().map_or(false, |c| c.is_ascii_uppercase()) {
                ty = Some(p.next()?.v.clone());
            }
            if p.is_any_name() {
                var = Some(p.next()?.v.clone());
            }
            if !p.eof() {
                return p.err("unexpected text after catch");
            }
            return Ok(Head::Catch(ty, var, line));
        }
        "lock" if toks.len() > 1 => {
            p.next()?;
            let key = p.expr(0)?;
            let mut ttl = None;
            let mut wait = None;
            while !p.eof() {
                if p.is_name("wait") {
                    p.next()?;
                    wait = Some(p.expr(0)?);
                } else if ttl.is_none() {
                    ttl = Some(p.expr(0)?);
                } else {
                    return p.err("lock takes a key, a time and 'wait <time>'");
                }
            }
            return Ok(Head::Lock(key, ttl, wait, line));
        }
        "queue" if toks.len() > 1 => {
            p.next()?;
            let e = p.expr(0)?;
            if !p.eof() {
                return p.err("unexpected text after the job call");
            }
            return Ok(Head::Done(Stmt::Queue(e, line)));
        }
        "report" | "expect" | "toast" | "error" | "copy" | "open" if toks.len() > 1 => {
            p.next()?;
            let e = p.expr(0)?;
            if !p.eof() {
                return p.err("unexpected text after the value");
            }
            return Ok(Head::Done(match v {
                "report" => Stmt::Report(e, line),
                "expect" => Stmt::Expect(e, line),
                _ => ui_stmt(v, vec![e], None, line),
            }));
        }
        "go" if toks.len() > 1 => {
            p.next()?;
            let mut exprs = vec![p.expr(0)?];
            if p.is_name("with") {
                p.next()?;
                exprs.push(p.expr(0)?);
            }
            return Ok(Head::Done(ui_stmt("go", exprs, None, line)));
        }
        "haptic" if toks.len() > 1 => {
            p.next()?;
            let w = p.expect_name()?.v.clone();
            let mut s = ui_stmt("haptic", vec![], None, line);
            if let Stmt::Ui(u, _) = &mut s {
                u.word = Some(w);
            }
            return Ok(Head::Done(s));
        }
        "debounce" => {
            p.next()?;
            if p.peek().map_or(true, |x| x.k != TK::Dur) {
                return p.err("debounce takes a duration such as 250ms");
            }
            let ms = parse_dur(&p.next()?.v);
            return Ok(Head::Block("debounce".into(), ms, line));
        }
        "item" => return Ok(Head::Done(parse_item(&mut p, line)?)),
        "on" if p.peek_at(1).map_or(false, |x| x.k == TK::Name) => {
            p.next()?;
            let event = p.next()?.v.clone();
            let mut act = None;
            if p.is_op("->") {
                p.next()?;
                let rest = p.rest();
                act = Some(parse_stmt(rest, line)?);
            } else if !p.eof() {
                return p.err("expected '->'");
            }
            let mut s = ui_stmt("on", vec![], act, line);
            if let Stmt::Ui(u, _) = &mut s {
                u.word = Some(event);
            }
            return Ok(Head::Done(s));
        }
        _ => {}
    }
    if let Some(k) = top_assign(toks) {
        let mut targets = Vec::new();
        for part in split_top(&toks[..k]) {
            let mut tp = P::new(part, line);
            targets.push(tp.expr(0)?);
            if !tp.eof() {
                return tp.err("unexpected text before =");
            }
        }
        if targets.is_empty() {
            return perr(line, "expected a name before =");
        }
        let mut rp = P::new(&toks[k + 1..], line);
        if rp.eof() {
            return rp.err("expected a value after =");
        }
        let val = rp.expr(0)?;
        if !rp.eof() {
            return rp.err("unexpected text after the value");
        }
        let op = match toks[k].v.as_str() {
            "+=" => AssignOp::Add,
            "-=" => AssignOp::Sub,
            _ => AssignOp::Set,
        };
        return Ok(Head::Done(Stmt::Assign(targets, op, val, line)));
    }
    let e = p.expr(0)?;
    if !p.eof() {
        let t = p.peek().unwrap();
        return perr(t.line, format!("unexpected '{}'", if t.k == TK::Str { "text" } else { t.v.as_str() }));
    }
    Ok(Head::Done(Stmt::Expr(e)))
}

/// Parses the lines of an indented block into statements.
pub fn build_block(nodes: &[Node], errs: &mut Vec<PErr>) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        let n = &nodes[i];
        i += 1;
        let head = match parse_head(&n.toks, n.line) {
            Ok(h) => h,
            Err(e) => {
                errs.push(e);
                continue;
            }
        };
        match head {
            Head::Done(mut s) => {
                if !n.kids.is_empty() && !fill_hole(&mut s, &n.kids, errs) {
                    errs.push(PErr { line: n.kids[0].line, msg: "unexpected indented block".into() });
                }
                out.push(s);
            }
            Head::If(c, inline, l) => {
                let body = body_of(inline, n, errs);
                let mut chain = vec![(c, body)];
                let mut els = None;
                while i < nodes.len() {
                    let m = &nodes[i];
                    match parse_head(&m.toks, m.line) {
                        Ok(Head::ElseIf(c2, inl, _)) => {
                            i += 1;
                            chain.push((c2, body_of(inl, m, errs)));
                        }
                        Ok(Head::Else(inl, _)) => {
                            i += 1;
                            els = Some(body_of(inl, m, errs));
                            break;
                        }
                        _ => break,
                    }
                }
                out.push(Stmt::If(chain, els, l));
            }
            Head::ElseIf(_, _, l) | Head::Else(_, l) => {
                errs.push(PErr { line: l, msg: "'else' without an 'if' above it".into() });
            }
            Head::For(names, it, inline, l) => {
                let body = body_of(inline, n, errs);
                out.push(Stmt::For(names, it, body, l));
            }
            Head::Try(l) => {
                let body = build_block(&n.kids, errs);
                let mut catches = Vec::new();
                while i < nodes.len() {
                    let m = &nodes[i];
                    match parse_head(&m.toks, m.line) {
                        Ok(Head::Catch(ty, var, _)) => {
                            i += 1;
                            catches.push(Catch { ty, var, body: build_block(&m.kids, errs) });
                        }
                        _ => break,
                    }
                }
                if catches.is_empty() {
                    errs.push(PErr { line: l, msg: "'try' needs a 'catch' line after its block".into() });
                }
                out.push(Stmt::Try(body, catches, l));
            }
            Head::Catch(_, _, l) => errs.push(PErr { line: l, msg: "'catch' without a 'try' above it".into() }),
            Head::Block(kind, ms, l) => {
                if n.kids.is_empty() {
                    errs.push(PErr { line: l, msg: format!("'{}' needs an indented block", kind) });
                }
                let body = build_block(&n.kids, errs);
                if kind == "transaction" {
                    out.push(Stmt::Transaction(body, l));
                } else {
                    out.push(Stmt::Ui(Box::new(UiStmt { kind, exprs: vec![], act: None, body, word: None, error: false, ms }), l));
                }
            }
            Head::Lock(key, ttl, wait, l) => {
                if n.kids.is_empty() {
                    errs.push(PErr { line: l, msg: "'lock' needs an indented block".into() });
                }
                let body = build_block(&n.kids, errs);
                out.push(Stmt::Lock(key, ttl, wait, body, l));
            }
        }
    }
    out
}

fn body_of(inline: Option<Stmt>, n: &Node, errs: &mut Vec<PErr>) -> Vec<Stmt> {
    match inline {
        Some(mut s) => {
            if !n.kids.is_empty() && !fill_hole(&mut s, &n.kids, errs) {
                errs.push(PErr { line: n.kids[0].line, msg: "unexpected indented block after an inline statement".into() });
            }
            vec![s]
        }
        None => {
            if n.kids.is_empty() {
                errs.push(PErr { line: n.line, msg: "expected ':' and a statement, or an indented block".into() });
            }
            build_block(&n.kids, errs)
        }
    }
}

/// Gives the indented lines to a `match` or `transaction` value at the top of a statement.
pub fn fill_hole(s: &mut Stmt, kids: &[Node], errs: &mut Vec<PErr>) -> bool {
    match s {
        Stmt::Expr(e) => {
            if let Expr::Name(n, l) = e {
                if n == "transaction" {
                    let l = *l;
                    *s = Stmt::Transaction(build_block(kids, errs), l);
                    return true;
                }
            }
            fill_expr_hole(e, kids, errs)
        }
        Stmt::Assign(_, _, e, _) => fill_expr_hole(e, kids, errs),
        Stmt::Return(es, _, _) if es.len() == 1 => fill_expr_hole(&mut es[0], kids, errs),
        Stmt::If(chain, None, _) if chain.len() == 1 && chain[0].1.len() == 1 => {
            fill_hole(&mut chain[0].1[0], kids, errs)
        }
        Stmt::Ui(u, _) if u.kind == "on" && u.body.is_empty() => {
            u.body = build_block(kids, errs);
            true
        }
        _ => false,
    }
}

pub fn fill_expr_hole(e: &mut Expr, kids: &[Node], errs: &mut Vec<PErr>) -> bool {
    match e {
        Expr::Match(_, arms, _) if arms.is_empty() => {
            *arms = parse_arms(kids, errs);
            true
        }
        Expr::Name(n, l) if n == "transaction" => {
            let l = *l;
            *e = Expr::Transaction(build_block(kids, errs), l);
            true
        }
        _ => false,
    }
}

pub fn parse_arms(kids: &[Node], errs: &mut Vec<PErr>) -> Vec<Arm> {
    let mut arms = Vec::new();
    for k in kids {
        let r: R<Arm> = (|| {
            let mut p = P::new(&k.toks, k.line);
            let mut pats = Vec::new();
            if p.is_name("else") && p.is_op_at(":", 1) {
                p.next()?;
                p.next()?;
            } else {
                pats.push(p.expr(0)?);
                while p.is_op(",") {
                    p.next()?;
                    pats.push(p.expr(0)?);
                }
                p.expect_op(":")?;
            }
            let rest = p.rest();
            let body = if rest.is_empty() {
                if k.kids.is_empty() {
                    return perr(k.line, "a match arm needs a result after ':'");
                }
                build_block(&k.kids, errs)
            } else {
                let mut s = parse_stmt(rest, k.line)?;
                if !k.kids.is_empty() && !fill_hole(&mut s, &k.kids, errs) {
                    return perr(k.kids[0].line, "unexpected indented block");
                }
                vec![s]
            };
            Ok(Arm { pats, body, line: k.line })
        })();
        match r {
            Ok(a) => arms.push(a),
            Err(e) => errs.push(e),
        }
    }
    if arms.is_empty() && kids.is_empty() {
        // reported by the caller's checks
    }
    arms
}
