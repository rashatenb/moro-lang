use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct Program {
    pub imports: Vec<ImportDecl>,
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
    pub impls: Vec<ImplDef>,
    pub traits: Vec<TraitDef>,
    pub functions: Vec<Function>,
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub path: String,
    pub alias: Option<String>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct StructDef {
    pub is_pub: bool,
    pub is_class: bool,
    pub name: String,
    pub bases: Vec<String>,
    pub type_params: Vec<String>,
    pub fields: Vec<FieldDef>,
    pub methods: Vec<Function>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct EnumDef {
    pub is_pub: bool,
    pub name: String,
    pub type_params: Vec<String>,
    pub variants: Vec<EnumVariant>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct EnumVariant {
    pub name: String,
    pub fields: Vec<TypeName>,
}

#[derive(Debug, Clone)]
pub struct ImplDef {
    pub name: String,
    pub trait_name: Option<String>,
    pub type_params: Vec<String>,
    /// Concrete type arguments for `impl Trait<Args> for Type` (e.g. `Option[i64]`);
    /// empty for plain `impl Type<Params>` blocks. `type_params` keeps the
    /// canonical string form for the legacy scope/rename machinery.
    pub trait_args: Vec<TypeName>,
    pub methods: Vec<Function>,
    pub line: usize,
    pub col: usize,
}

/// A trait declaration: method signatures only (no bodies). Implemented via
/// `impl TraitName for Type { ... }`, which registers like a plain impl block
/// after the typechecker validates completeness and signatures.
#[derive(Debug, Clone)]
pub struct TraitDef {
    pub is_pub: bool,
    pub name: String,
    pub type_params: Vec<String>,
    pub methods: Vec<Function>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: String,
    pub ty: TypeName,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub is_pub: bool,
    pub name: String,
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeName>,
    pub body: Block,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub mutable: bool,
    pub name: String,
    pub ty: TypeName,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TypeName {
    I32,
    I64,
    F64,
    Bool,
    String,
    Unit,
    SelfType,
    Array(Box<TypeName>),
    Option(Box<TypeName>),
    Result(Box<TypeName>, Box<TypeName>),
    Map(Box<TypeName>, Box<TypeName>),
    Fn(Vec<TypeName>, Box<TypeName>),
    Named(String, Vec<TypeName>),
    Qualified { module: String, name: String, args: Vec<TypeName> },
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let { name: String, mutable: bool, ty: Option<TypeName>, value: Expr, line: usize, col: usize },
    Assign { name: String, value: Expr, line: usize, col: usize },
    Expr(Expr),
    Return { value: Option<Expr>, line: usize, col: usize },
    If { cond: Expr, then_block: Block, else_block: Option<Block>, line: usize, col: usize },
    While { cond: Expr, body: Block, line: usize, col: usize },
    For { name: String, iter: Expr, body: Block, line: usize, col: usize },
    ForRange { name: String, start: Expr, end: Expr, inclusive: bool, body: Block, line: usize, col: usize },
    Break { line: usize, col: usize },
    Continue { line: usize, col: usize },
    IndexAssign { target: Expr, index: Expr, value: Expr, line: usize, col: usize },
    FieldAssign { target: Expr, field: String, value: Expr, line: usize, col: usize },
    Match { expr: Expr, arms: Vec<MatchArm>, line: usize, col: usize },
    Block { block: Block, line: usize, col: usize },
}

#[derive(Debug, Clone)]
pub struct MatchExprArm {
    pub pattern: Pattern,
    pub guard: Option<Box<Expr>>,
    pub body: Expr,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Box<Expr>>,
    pub body: Block,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Wildcard(usize, usize),
    None(usize, usize),
    Some(String, usize, usize),
    Ok(String, usize, usize),
    Err(String, usize, usize),
    Int(i64, usize, usize),
    Str(String, usize, usize),
    Bool(bool, usize, usize),
    Bind(String, usize, usize),
    Enum { enum_name: String, variant: String, fields: Vec<Pattern>, line: usize, col: usize },
    Struct { name: String, fields: Vec<(String, Pattern)>, line: usize, col: usize },
}

#[derive(Debug, Clone)]
pub enum InterpPart {
    Lit(String),
    Expr(Box<Expr>),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i64, usize, usize),
    Float(f64, usize, usize),
    Bool(bool, usize, usize),
    String(String, usize, usize),
    InterpolatedString(Vec<InterpPart>, usize, usize),
    Ident(String, usize, usize),
    SelfVal(usize, usize),
    Array { elements: Vec<Expr>, line: usize, col: usize },
    Index { target: Box<Expr>, index: Box<Expr>, line: usize, col: usize },
    Field { target: Box<Expr>, field: String, line: usize, col: usize },
    StructLit { module: Option<String>, name: String, type_args: Vec<TypeName>, fields: Vec<(String, Expr)>, line: usize, col: usize },
    EnumConstruct { enum_name: String, variant: String, type_args: Vec<TypeName>, fields: Vec<Expr>, line: usize, col: usize },
    Call { module: Option<String>, callee: String, args: Vec<Expr>, line: usize, col: usize },
    Lambda { params: Vec<Param>, ret_ty: Option<TypeName>, body: Vec<Stmt>, line: usize, col: usize },
    Invoke { callee: Box<Expr>, args: Vec<Expr>, line: usize, col: usize },
    MethodCall { target: Box<Expr>, method: String, args: Vec<Expr>, line: usize, col: usize },
    Unary { op: UnaryOp, expr: Box<Expr>, line: usize, col: usize },
    Binary { op: BinaryOp, left: Box<Expr>, right: Box<Expr>, line: usize, col: usize },
    Match { expr: Box<Expr>, arms: Vec<MatchExprArm>, line: usize, col: usize },
    Try { expr: Box<Expr>, line: usize, col: usize },
    IfExpr { cond: Box<Expr>, then_block: Block, else_block: Block, line: usize, col: usize },
    Block { block: Block, line: usize, col: usize },
    Group(Box<Expr>),
}

impl Expr {
    pub fn line_col(&self) -> (usize, usize) {
        match self {
            Expr::Int(_, l, c) | Expr::Float(_, l, c) | Expr::Bool(_, l, c) | Expr::String(_, l, c)
            | Expr::InterpolatedString(_, l, c) | Expr::Ident(_, l, c) | Expr::SelfVal(l, c) => (*l, *c),
            Expr::Array { line, col, .. } | Expr::Index { line, col, .. } | Expr::Field { line, col, .. }
            | Expr::StructLit { line, col, .. } | Expr::EnumConstruct { line, col, .. } | Expr::Call { line, col, .. }
            | Expr::Lambda { line, col, .. } | Expr::Invoke { line, col, .. }
            | Expr::MethodCall { line, col, .. } | Expr::Unary { line, col, .. }
            | Expr::Binary { line, col, .. } | Expr::Match { line, col, .. } | Expr::Try { line, col, .. }
            | Expr::IfExpr { line, col, .. } | Expr::Block { line, col, .. } => (*line, *col),
            Expr::Group(inner) => inner.line_col(),
        }
    }
}

impl Stmt {
    pub fn line_col(&self) -> (usize, usize) {
        match self {
            Stmt::Expr(e) => e.line_col(),
            Stmt::Let { line, col, .. } | Stmt::Assign { line, col, .. } | Stmt::Return { line, col, .. }
            | Stmt::If { line, col, .. } | Stmt::While { line, col, .. } | Stmt::For { line, col, .. }
            | Stmt::ForRange { line, col, .. } | Stmt::Break { line, col }
            | Stmt::Continue { line, col } | Stmt::IndexAssign { line, col, .. }
            | Stmt::FieldAssign { line, col, .. } | Stmt::Match { line, col, .. }
            | Stmt::Block { line, col, .. } => (*line, *col),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum UnaryOp { Neg, Not }

#[derive(Debug, Clone, Copy)]
pub enum BinaryOp {
    Add, Sub, Mul, Div, Mod,
    Eq, NotEq, Lt, LtEq, Gt, GtEq,
    And, Or,
}
