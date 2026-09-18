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
    ExprStmt(Expr),
}
