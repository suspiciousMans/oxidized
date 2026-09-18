// oxidized/src/ast.rs
// v1 AST — the data model the parser produces and the transpiler consumes.
// Extend as the language grows.

#[derive(Debug, Clone, PartialEq)]
pub enum TypeAnn {
    // A static type annotation as written by the user.
    // Stored as the user wrote it (e.g. "i32", "String"); the
    // transpiler maps common names to Rust types in a separate step.
    Name(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Literal(Literal),
    Ident(String),
    /// `expr.bin_op expr`  (binary, e.g. `a + b`)
    Binary {
        lhs: Box<Expr>,
        op: BinOp,
        rhs: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    /// List literal: `[1, 2, 3]`
    List(Vec<Expr>),
    /// Unary operation: `-expr` or `!expr`
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    /// Indexing: `target[index]`
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
    },
    /// Field access: `target.field`
    FieldAccess {
        target: Box<Expr>,
        field: String,
    },
    /// Struct construction with named fields: `Point(x: 1, y: 2)`
    StructInit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
    Mod,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

/// `struct Name { field: Type, ... }`. The transpiler doesn't need this to
/// emit a construction expression (which names its own fields directly),
/// but `typecheck` uses it to catch a construction with a missing, extra,
/// or typo'd field name.
#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<(String, Option<TypeAnn>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDef {
    pub name: String,
    pub params: Vec<(String, Option<TypeAnn>)>,
    pub return_type: Option<TypeAnn>,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let {
        name: String,
        ty: Option<TypeAnn>,
        value: Expr,
    },
    Assign {
        name: String,
        value: Expr,
    },
    Fn(FunctionDef),
    Return(Option<Expr>),
    If {
        cond: Expr,
        then_block: Vec<Stmt>,
        else_block: Option<Vec<Stmt>>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    /// `for var in iterable { body }` — iterates over a list.
    For {
        var: String,
        iterable: Expr,
        body: Vec<Stmt>,
    },
    Break,
    Continue,
    StructDef(StructDef),
    /// `import "path.ox"` — resolved by `pipeline::compile_file` via
    /// textual inclusion (the imported file's top-level statements are
    /// spliced in) before typecheck/transpile ever run. A raw `Stmt::Import`
    /// reaching either of those means it was never resolved — e.g. because
    /// compilation went through the file-path-less `pipeline::compile`,
    /// which can't resolve a relative path.
    Import(String),
    ExprStmt(Expr),
}
