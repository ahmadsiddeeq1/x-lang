// The syntax tree of an X program.

#[derive(Debug, Clone)]
pub enum Lit {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Dur(i64),
    Size(i64),
    Pct(f64),
    Regex(String),
    Color(String),
}

#[derive(Debug, Clone)]
pub enum StrSeg {
    Lit(String),
    Expr(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Coalesce,
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

impl BinOp {
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Coalesce => "??",
            BinOp::Or => "or",
            BinOp::And => "and",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::In => "in",
            BinOp::NotIn => "not in",
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
        }
    }
}

/// A positional argument; `desc`, `asc` and `nulls first|last` may follow it (for `order`).
#[derive(Debug, Clone)]
pub struct Arg {
    pub e: Expr,
    pub desc: bool,
    pub nulls_first: Option<bool>,
}

#[derive(Debug, Clone)]
pub enum ApiSeg {
    Lit(String),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct ApiCall {
    pub method: String,
    pub segs: Vec<ApiSeg>,
    pub args: Vec<Arg>,
    pub kwargs: Vec<(String, Expr)>,
    pub paged: bool,
    /// The arguments of a paged call's `on_first(...)`.
    pub opts: Vec<Expr>,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub enum OutItem {
    Default,
    Key(String, Expr, bool),
    Path(Expr),
}

#[derive(Debug, Clone)]
pub struct Arm {
    pub pats: Vec<Expr>,
    pub body: Vec<Stmt>,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Name(String, u32),
    Lit(Lit, u32),
    Str(Vec<StrSeg>, u32),
    Lambda(Vec<String>, Box<Expr>, u32),
    Api(Box<ApiCall>),
    Match(Option<Box<Expr>>, Vec<Arm>, u32),
    Transaction(Vec<Stmt>, u32),
    Tuple(Vec<Expr>, u32),
    List(Vec<Expr>, u32),
    Map(Vec<(Option<String>, Expr)>, u32),
    Member(Box<Expr>, String, bool, u32),
    Call(Box<Expr>, Vec<Arg>, Vec<(String, Expr)>, u32),
    Index(Box<Expr>, Box<Expr>, u32),
    Pick(Box<Expr>, Vec<OutItem>, u32),
    Bin(BinOp, Box<Expr>, Box<Expr>, u32),
    Not(Box<Expr>, u32),
    Neg(Box<Expr>, u32),
    Spread(Box<Expr>, u32),
    Range(Option<Box<Expr>>, Option<Box<Expr>>, u32),
    Tern(Box<Expr>, Box<Expr>, Box<Expr>, u32),
    Iff(Box<Expr>, Box<Expr>, u32),
    AssignE(Box<Expr>, Box<Expr>, u32),
}

impl Expr {
    pub fn line(&self) -> u32 {
        match self {
            Expr::Name(_, l)
            | Expr::Lit(_, l)
            | Expr::Str(_, l)
            | Expr::Lambda(_, _, l)
            | Expr::Match(_, _, l)
            | Expr::Transaction(_, l)
            | Expr::Tuple(_, l)
            | Expr::List(_, l)
            | Expr::Map(_, l)
            | Expr::Member(_, _, _, l)
            | Expr::Call(_, _, _, l)
            | Expr::Index(_, _, l)
            | Expr::Pick(_, _, l)
            | Expr::Bin(_, _, _, l)
            | Expr::Not(_, l)
            | Expr::Neg(_, l)
            | Expr::Spread(_, l)
            | Expr::Range(_, _, l)
            | Expr::Tern(_, _, _, l)
            | Expr::Iff(_, _, l)
            | Expr::AssignE(_, _, l) => *l,
            Expr::Api(a) => a.line,
        }
    }
    pub fn name(&self) -> Option<&str> {
        if let Expr::Name(n, _) = self {
            Some(n.as_str())
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Key(String),
    Expr(Expr),
}

#[derive(Debug, Clone, Default)]
pub struct Clauses {
    pub status: Option<i64>,
    pub msg: Option<Msg>,
    pub meta: Option<Expr>,
    pub with: Option<Expr>,
    pub data: Option<Expr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
}

#[derive(Debug, Clone)]
pub struct Catch {
    pub ty: Option<String>,
    pub var: Option<String>,
    pub body: Vec<Stmt>,
}

/// A statement that only the apps run: go, back, toast, error, copy, open, haptic, item, on, menu, debounce.
#[derive(Debug, Clone)]
pub struct UiStmt {
    pub kind: String,
    /// The values in the line, for the checks (a go target and its `with`, a toast text, an item's icon, label and condition).
    pub exprs: Vec<Expr>,
    /// The `-> action` of `on` and `item`.
    pub act: Option<Box<Stmt>>,
    /// The indented block of `menu`, `debounce` and `on`.
    pub body: Vec<Stmt>,
    /// A bare word in the line: a menu item's icon, the kind of `haptic`, or the event of `on`.
    pub word: Option<String>,
    /// A menu item marked `error`.
    pub error: bool,
    /// The delay of `debounce`, in milliseconds.
    pub ms: i64,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Expr(Expr),
    Assign(Vec<Expr>, AssignOp, Expr, u32),
    If(Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>, u32),
    For(Vec<String>, Expr, Vec<Stmt>, u32),
    Return(Vec<Expr>, Clauses, u32),
    Check(Expr, Box<Stmt>, u32),
    Fail(Option<String>, Option<Expr>, Clauses, u32),
    Invalid(String, String, u32),
    Try(Vec<Stmt>, Vec<Catch>, u32),
    Lock(Expr, Option<Expr>, Option<Expr>, Vec<Stmt>, u32),
    Queue(Expr, u32),
    Report(Expr, u32),
    Expect(Expr, u32),
    Continue(u32),
    Break(u32),
    Transaction(Vec<Stmt>, u32),
    Ui(Box<UiStmt>, u32),
}

impl Stmt {
    pub fn line(&self) -> u32 {
        match self {
            Stmt::Expr(e) => e.line(),
            Stmt::Assign(_, _, _, l)
            | Stmt::If(_, _, l)
            | Stmt::For(_, _, _, l)
            | Stmt::Return(_, _, l)
            | Stmt::Check(_, _, l)
            | Stmt::Fail(_, _, _, l)
            | Stmt::Invalid(_, _, l)
            | Stmt::Try(_, _, l)
            | Stmt::Lock(_, _, _, _, l)
            | Stmt::Queue(_, l)
            | Stmt::Report(_, l)
            | Stmt::Expect(_, l)
            | Stmt::Continue(l)
            | Stmt::Break(l)
            | Stmt::Transaction(_, l)
            | Stmt::Ui(_, l) => *l,
        }
    }
}

// ---------------------------------------------------------------- declarations

#[derive(Debug, Clone)]
pub enum TypeRef {
    Named(String, u32),
    List(Box<TypeRef>),
    Map,
    Fn,
    Inline(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sc {
    Int,
    Num,
    Bool,
    Text,
    Date,
    Time,
    Json,
    Email,
    Phone,
    Url,
    Color,
    Password,
    Image,
    File,
    Dur,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Scalar(Sc),
    Enum(String),
    Record(String),
    List(Box<Kind>),
    BelongsTo(String),
    HasMany(String, String),
    Link(String, LinkInfo),
    Map,
    FnT,
    Extern(String),
    ExternMany(String),
    Unknown,
}

#[derive(Debug, Clone)]
pub struct LinkInfo {
    pub table: String,
    pub my_col: String,
    pub other_col: String,
}

#[derive(Debug, Clone)]
pub struct OrderSpec {
    pub field: String,
    pub desc: bool,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub ty: Option<TypeRef>,
    pub kind: Kind,
    pub nullable: bool,
    pub lo: Option<Expr>,
    pub hi: Option<Expr>,
    pub has_range: bool,
    pub default: Option<Expr>,
    pub label: Option<String>,
    pub unique: bool,
    pub index: bool,
    pub hidden: bool,
    pub link: bool,
    pub confirmed: bool,
    pub current: bool,
    pub distinct: bool,
    pub mobile: bool,
    pub on_delete: Option<String>,
    pub order: Vec<OrderSpec>,
    pub rules: Vec<(String, String)>,
    pub where_: Option<Expr>,
    pub exts: Vec<String>,
    pub max_size: Option<Expr>,
    pub line: u32,
    pub file: usize,
}

impl Field {
    pub fn new(name: &str, line: u32, file: usize) -> Field {
        Field {
            name: name.to_string(),
            ty: None,
            kind: Kind::Unknown,
            nullable: false,
            lo: None,
            hi: None,
            has_range: false,
            default: None,
            label: None,
            unique: false,
            index: false,
            hidden: false,
            link: false,
            confirmed: false,
            current: false,
            distinct: false,
            mobile: false,
            on_delete: None,
            order: Vec::new(),
            rules: Vec::new(),
            where_: None,
            exts: Vec::new(),
            max_size: None,
            line,
            file,
        }
    }
    /// A field stored in the model's own table (not a has-many or link).
    pub fn is_column(&self) -> bool {
        !matches!(self.kind, Kind::HasMany(..) | Kind::Link(..) | Kind::ExternMany(_))
    }
    pub fn column(&self) -> String {
        match self.kind {
            Kind::BelongsTo(_) | Kind::Extern(_) => format!("{}_id", self.name),
            _ => self.name.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum FnBody {
    Expr(Expr),
    Block(Vec<Stmt>),
    None,
}

#[derive(Debug, Clone)]
pub struct FnDef {
    pub name: String,
    pub params: Vec<Field>,
    pub ret: Option<TypeRef>,
    pub body: FnBody,
    pub line: u32,
    pub file: usize,
}

#[derive(Debug, Clone)]
pub struct OutDef {
    pub params: Vec<Field>,
    pub items: Vec<OutItem>,
}

#[derive(Debug, Clone)]
pub struct EnumValue {
    pub name: String,
    pub label: Option<String>,
    pub cols: Vec<(String, bool)>,
}

#[derive(Debug, Clone)]
pub struct EnumDef {
    pub name: String,
    pub cols: Vec<(String, String)>,
    pub values: Vec<EnumValue>,
    pub fns: std::collections::HashMap<String, FnDef>,
    pub line: u32,
    pub file: usize,
}

impl EnumDef {
    pub fn has(&self, v: &str) -> bool {
        self.values.iter().any(|x| x.name == v)
    }
}

#[derive(Debug, Clone)]
pub struct Model {
    pub name: String,
    pub table: String,
    pub ulid: bool,
    pub soft: bool,
    pub owner: Option<String>,
    pub ext: bool,
    pub fields: Vec<Field>,
    pub computed: Vec<(String, Expr)>,
    pub fns: std::collections::HashMap<String, FnDef>,
    pub outs: std::collections::HashMap<String, OutDef>,
    pub indexes: Vec<(bool, Vec<String>)>,
    pub hooks: Vec<(String, Vec<Stmt>)>,
    pub prunes: Vec<Expr>,
    /// `client name Type`: fields only the apps keep.
    pub client: Vec<Field>,
    /// The line of each entry of `indexes`.
    pub index_lines: Vec<u32>,
    pub line: u32,
    pub file: usize,
}

impl Model {
    pub fn field(&self, n: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == n)
    }
    pub fn computed(&self, n: &str) -> Option<&Expr> {
        self.computed.iter().find(|c| c.0 == n).map(|c| &c.1)
    }
    pub fn field_by_column(&self, col: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.is_column() && f.column() == col)
    }
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub method: String,
    pub base: String,
    pub segs: Vec<String>,
    pub params: Vec<Field>,
    pub public: bool,
    pub admin: bool,
    pub rate: Option<String>,
    pub rate_line: u32,
    pub body: Vec<Stmt>,
    pub plain: bool,
    pub ext: bool,
    pub line: u32,
    pub file: usize,
}

impl Endpoint {
    pub fn path(&self) -> String {
        format!("{}/{}", self.base.trim_end_matches('/'), self.segs.join("/"))
    }
}

#[derive(Debug, Clone)]
pub struct RateLimit {
    pub count: i64,
    pub per_ms: i64,
    pub key: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct RateDef {
    pub name: String,
    pub limits: Vec<RateLimit>,
}

#[derive(Debug, Clone, Default)]
pub struct App {
    pub name: String,
    pub targets: Vec<String>,
    pub db: String,
    pub locale: String,
    pub region: String,
    pub timezone: String,
    pub rates: Vec<RateDef>,
}

#[derive(Debug, Clone)]
pub struct Auth {
    pub user: String,
    pub login: Vec<String>,
    pub token: Option<Expr>,
    pub active: Option<Expr>,
    pub admin: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub name: String,
    pub params: Vec<Field>,
    pub tries: i64,
    pub backoff: Vec<Expr>,
    pub timeout: Option<Expr>,
    pub body: Vec<Stmt>,
    pub on_fail: Vec<Stmt>,
    pub line: u32,
    pub file: usize,
}

#[derive(Debug, Clone)]
pub enum EverySpec {
    Interval(i64),
    Daily(u32, u32),
    Weekly(u32, u32, u32),
}

#[derive(Debug, Clone)]
pub struct Every {
    pub spec: EverySpec,
    pub body: Vec<Stmt>,
    pub line: u32,
    pub file: usize,
}

#[derive(Debug, Clone)]
pub struct Test {
    pub name: String,
    pub body: Vec<Stmt>,
    pub line: u32,
    pub file: usize,
}
