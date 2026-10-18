// oxidized/src/ast.rs
// v1 AST — the data model the parser produces and the transpiler consumes.
// Extend as the language grows.

/// A 1-based (line, col) source location, reusing the lexer's existing
/// position tracking. `Span::default()` (line 0) means "unknown" — e.g. a
/// `Stmt` parsed without `Parser::new_with_positions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    /// 0 = the entry file (or unknown); otherwise a 1-based id from `register_file`.
    /// Lets a diagnostic about an `import`ed file say which file the line is in.
    pub file: u32,
}

thread_local! {
    static CURRENT_FILE: std::cell::Cell<u32> = std::cell::Cell::new(0);
    static FILE_NAMES: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
}

/// The file id the parser stamps onto every span it creates (0 = entry file).
pub fn current_file() -> u32 {
    CURRENT_FILE.with(|c| c.get())
}

/// Sets the file id for spans parsed from now on; returns the previous one.
pub fn set_current_file(id: u32) -> u32 {
    CURRENT_FILE.with(|c| c.replace(id))
}

/// Registers an imported file's path and returns its (stable, 1-based) id.
pub fn register_file(path: &str) -> u32 {
    FILE_NAMES.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(i) = n.iter().position(|p| p == path) {
            return (i + 1) as u32;
        }
        n.push(path.to_string());
        n.len() as u32
    })
}

/// The path registered for `id`, if any (None for 0 = entry file).
pub fn file_name(id: u32) -> Option<String> {
    if id == 0 {
        return None;
    }
    FILE_NAMES.with(|n| n.borrow().get((id - 1) as usize).cloned())
}

impl Span {
    pub fn is_known(&self) -> bool {
        self.line != 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeAnn {
    // A static type annotation as written by the user.
    // Stored as the user wrote it (e.g. "i32", "String"); the
    // transpiler maps common names to Rust types in a separate step.
    Name(String),
    /// `(T1, T2, ...)` — a tuple type.
    Tuple(Vec<TypeAnn>),
    /// `Box<T>` — a deliberately *indirect* reference to `T`. This is the
    /// only generic type constructor in v1, and it exists for one reason:
    /// a struct field whose type refers (directly or through other structs)
    /// back to the struct being declared is an infinitely large type, and
    /// `Box` is how the declaration says "this field is a pointer to a `T`,
    /// not a `T` inline" — see `typecheck::check_struct_types`, which
    /// rejects such a cycle unless some edge along it is boxed.
    ///
    /// It has no effect on generated code: every oxidized struct value is a
    /// `DynamicValue::Struct` whose fields already live behind a heap
    /// `Vec`, so the generated Rust is finite-sized with or without it (see
    /// `transpiler::rust_type_for`).
    Boxed(Box<TypeAnn>),
    /// `Generic<T, ...>` — a generic type instantiation like `Pair<Int, String>`,
    /// `Result<Int, String>`, or `Option<Int>`. The name is the generic type
    /// and args are the type parameters being instantiated.
    Generic { name: String, args: Vec<TypeAnn> },
}

impl TypeAnn {
    /// The type name this annotation ultimately refers to, looking through
    /// any `Box<...>` layers — e.g. `"Node"` for both `Node` and
    /// `Box<Box<Node>>`.
    pub fn base_name(&self) -> &str {
        match self {
            TypeAnn::Name(n) => n,
            TypeAnn::Boxed(inner) => inner.base_name(),
            TypeAnn::Generic { name, .. } => name,
            // A tuple has no single named type; it never names a struct.
            TypeAnn::Tuple(_) => "(tuple)",
        }
    }

    /// Whether this annotation puts a pointer between the declaring type
    /// and `base_name` — i.e. whether it breaks a size cycle.
    pub fn is_indirect(&self) -> bool {
        matches!(self, TypeAnn::Boxed(_))
    }
}

impl std::fmt::Display for TypeAnn {
    /// Renders the annotation as the user would write it — used in
    /// diagnostics that quote a declared type.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TypeAnn::Name(n) => write!(f, "{n}"),
            TypeAnn::Boxed(inner) => write!(f, "Box<{inner}>"),
            TypeAnn::Generic { name, args } => {
                write!(f, "{name}<")?;
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{arg}")?;
                }
                write!(f, ">")
            }
            TypeAnn::Tuple(items) => {
                write!(f, "(")?;
                for (i, t) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{t}")?;
                }
                write!(f, ")")
            }
        }
    }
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
    /// Tuple literal: `(1, "a", true)` — two or more positional values
    /// (or one with a trailing comma, `(1,)`). Read back with `t.0` / `t[0]`
    /// or by destructuring in `let (a, b) = ...` and `match` patterns.
    Tuple(Vec<Expr>),
    /// `{ stmt ... }` as the body of a `match` arm: the statements run in
    /// order, and the arm's value is its last statement if that is an
    /// expression statement (otherwise the arm produces no value). Only the
    /// parser's match-arm rule builds one, so it never appears elsewhere.
    Block(Vec<Stmt>),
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
    /// Cast expression: `value as TypeName` — coerces a value to a
    /// statically-known type at runtime (e.g. `5 as f64`, `"3" as i32`).
    Cast {
        value: Box<Expr>,
        ty: TypeAnn,
    },
    /// Struct construction with named fields: `Point(x: 1, y: 2)`
    StructInit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    /// `receiver.method(args)` — static dispatch resolved by typecheck to a
    /// declared `impl` method; see `StmtKind::ImplBlock`.
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Expr>,
    },
    /// `fn(params) { body }` — a lambda literal with by-value capture of
    /// enclosing variables. Always fully dynamic: unlike `FunctionDef`,
    /// params carry no type annotation (the parser rejects one), so there's
    /// no `Option<TypeAnn>` here to stay unused.
    Lambda {
        params: Vec<String>,
        body: Vec<Stmt>,
    },
    /// `EnumName::Variant(args)` construction.
    EnumInit {
        enum_name: String,
        variant: String,
        args: Vec<Expr>,
    },
    /// `match scrutinee { pattern => expr, ... }`. Each arm's body is a
    /// single expression (not a statement block) — there's no block-expr
    /// form in this AST, so a multi-statement arm isn't expressible; the
    /// common "match with a side-effecting single call per arm" idiom still
    /// works since any `Expr` (including a `Call`) can be an arm's body,
    /// and a `match` used for effect is itself just an ordinary
    /// `StmtKind::ExprStmt`.
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<(Pattern, Expr)>,
    },
}

/// A `match` arm's left-hand side. No nested/struct-style payload patterns
/// in v1 — a variant pattern's bindings are always simple names, one per
/// declared payload position (see `StmtKind::EnumDef`).
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// `EnumName::Variant(a, b)` or the unqualified `Variant(a, b)` —
    /// `bindings` must match the variant's declared payload arity. A
    /// zero-payload variant is still written with empty parens
    /// (`Variant()`) to keep this unambiguous with `Binding` below.
    EnumVariant {
        variant: String,
        bindings: Vec<String>,
        /// The `Enum` in `Enum::Variant(..)` as written; `None` when the
        /// pattern is unqualified (and for the built-in `Some`/`Ok`/`Err`).
        enum_name: Option<String>,
    },
    Literal(Literal),
    /// `_` — matches anything, binds nothing.
    Wildcard,
    /// A bare identifier with no following `(` — matches anything and
    /// binds the whole scrutinee value under that name. Also how a
    /// zero-payload variant would be *mistaken* for a catch-all if written
    /// without parens, which is exactly why `EnumVariant` requires them.
    Binding(String),
    /// `(p1, p2, ...)` — matches a tuple of exactly that many elements,
    /// each against its own sub-pattern (literal, `_`, a binding, or a
    /// nested tuple).
    Tuple(Vec<Pattern>),
    /// `Variant(p1, p2)` / `Enum::Variant(p1, p2)` where at least one
    /// sub-pattern is not a plain name (a nested variant, struct, tuple or
    /// literal pattern). All-name payloads stay `EnumVariant` above.
    Variant {
        variant: String,
        subs: Vec<Pattern>,
        /// As on `EnumVariant`: the qualifier as written, if any.
        enum_name: Option<String>,
    },
    /// `Enum::Variant { field, other: pat, .. }` / `Name { x, y: 0 }` as
    /// written; `patterns::resolve` rewrites it (before the checker runs)
    /// into `Variant` (positional, in declaration order, missing fields
    /// `_`) or `Struct`. `rest` is true when the source ended with `..`.
    Fields {
        enum_name: Option<String>,
        name: String,
        fields: Vec<(String, Pattern)>,
        rest: bool,
    },
    /// A struct pattern: the value must be a struct called `name`, and each
    /// listed field is matched against its sub-pattern. After
    /// `patterns::resolve` it lists every declared field in declaration
    /// order.
    Struct {
        name: String,
        fields: Vec<(String, Pattern)>,
    },
    /// `pattern if guard` — only matches when the guard is true. Arms with a
    /// guard never count towards exhaustiveness.
    Guarded(Box<Pattern>, Box<Expr>),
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

/// Every overloadable operator method, paired with the exact number of
/// parameters its declaration must have (`self` included): the binary ones
/// take `self` plus the right-hand operand, `__neg__` takes just `self`.
/// Arithmetic operators are overloadable by name (`__add__`...). Comparisons
/// are overloaded by two methods only: `__eq__` decides `==` and `!=`, and
/// `__lt__` decides `<`, `>`, `<=` and `>=` (a > b is b < a; a <= b is
/// not b < a), so the family can't contradict itself. They are not in
/// `BinOp::operator_method`: comparisons always run through the runtime's
/// `PartialEq`/`PartialOrd`, which consult these methods. `&&` and `||`
/// keep their built-in meaning.
pub const OPERATOR_METHODS: &[(&str, usize)] = &[
    ("__add__", 2),
    ("__sub__", 2),
    ("__mul__", 2),
    ("__div__", 2),
    ("__neg__", 1),
    ("__eq__", 2),
    ("__lt__", 2),
];

impl BinOp {
    /// The method a struct defines to overload this operator, or `None`
    /// when the operator isn't overloadable — see `OPERATOR_METHODS`.
    pub fn operator_method(&self) -> Option<&'static str> {
        match self {
            BinOp::Add => Some("__add__"),
            BinOp::Sub => Some("__sub__"),
            BinOp::Mul => Some("__mul__"),
            BinOp::Div => Some("__div__"),
            BinOp::Mod
            | BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Gt
            | BinOp::Le
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or => None,
        }
    }

    /// How this operator is written in source, for diagnostics.
    pub fn symbol(&self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Gt => ">",
            BinOp::Le => "<=",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }
}

impl UnOp {
    /// The method a struct defines to overload this operator — only unary
    /// minus is overloadable (`!` is defined for every value by
    /// truthiness).
    pub fn operator_method(&self) -> Option<&'static str> {
        match self {
            UnOp::Neg => Some("__neg__"),
            UnOp::Not => None,
        }
    }

    pub fn symbol(&self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::Not => "!",
        }
    }
}

/// `struct Name { field: Type, ... }`, or `struct Name<T, ...> { ... }` —
/// `type_params` is empty for a non-generic struct. The transpiler doesn't
/// need this to emit a construction expression (which names its own fields
/// directly), but `typecheck` uses it to catch a construction with a
/// missing, extra, or typo'd field name, and (when `type_params` isn't
/// empty) an inconsistent generic-field usage — see
/// `typecheck::check_generic_consistency`.
#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub type_params: Vec<String>,
    /// `(type parameter, trait)` pairs from `struct W<T: Shape> { ... }`; a
    /// construction must pass a struct implementing every bound trait for a
    /// field typed `T`.
    pub bounds: Vec<(String, String)>,
    pub fields: Vec<(String, Option<TypeAnn>)>,
}

/// `fn name(...) { ... }`, or `fn name<T, ...>(...) { ... }` — `type_params`
/// is empty for a non-generic function. A type param is otherwise an
/// ordinary `TypeAnn::Name` wherever it's used as a param/return
/// annotation: it's leniency purely at the `typecheck` level (see
/// `typecheck::check_generic_consistency`), never a distinct Rust type —
/// `rust_type_for`'s existing "unrecognized name" fallback already treats
/// it as dynamic, same as a struct type name, so the transpiler needs no
/// changes to support this.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDef {
    pub name: String,
    pub type_params: Vec<String>,
    /// `(type parameter, trait)` pairs from `fn f<T: Shape + Named>(...)`: a
    /// call must pass a value of a struct implementing every bound trait, and
    /// inside the body a method call on a `T`-typed parameter must be one the
    /// bound traits declare. Empty for an unbounded function.
    pub bounds: Vec<(String, String)>,
    pub params: Vec<(String, Option<TypeAnn>)>,
    pub return_type: Option<TypeAnn>,
    pub body: Vec<Stmt>,
    /// `fn native name(...)` — a declaration of a function implemented in
    /// Rust by the embedder rather than in oxidized. The signature is
    /// checked and used for arity/type-checking call sites, but the body is
    /// never transpiled: a call emits a plain Rust call to that name, so
    /// the host crate must provide a matching `fn` (see `emit_native_def`).
    pub is_native: bool,
    /// `const fn name(...)` — the function is restricted to a pure,
    /// side-effect-free subset (see `consteval`) so the compiler may
    /// evaluate a call to it with literal arguments and replace that call
    /// with the resulting literal. It stays an ordinary function in the
    /// generated Rust: the folding is an optimization, and any call the
    /// compiler can't evaluate (a non-literal argument, an overflow, a loop
    /// that outruns the evaluator's budget) is simply left to run at
    /// runtime.
    pub is_const: bool,
    /// `mock fn native_name(...)` — a test-only mock for a native function.
    /// When transpiling under `oxidized test`, the `__oxidized_natives` module
    /// uses this implementation instead of a panic stub.
    pub is_mock: bool,
    /// A trait method written with a body: the *default implementation* an
    /// `impl Trait for Struct` block inherits when it doesn't define the
    /// method itself. Only ever true on `TraitDef` methods; `traits::expand_defaults`
    /// copies the body into each such impl (with this flag cleared) before
    /// the checker runs, so everything downstream sees ordinary methods.
    pub is_default: bool,
}

/// A statement paired with the source location it starts at — see `Span`.
#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Let {
        name: String,
        ty: Option<TypeAnn>,
        value: Expr,
    },
    Assign {
        name: String,
        value: Expr,
    },
    /// `place.field = value` — updates one field of the struct held in a
    /// variable (including `self` inside a method, which makes that method
    /// update its caller's receiver) or reached from one through further
    /// fields and indexes (`o.p.x = v`). The checker requires `target` to be
    /// a place expression.
    FieldAssign {
        target: Box<Expr>,
        field: String,
        value: Expr,
    },
    /// `place[index] = value` — updates one element of the list held in a
    /// variable, or reached from one through fields and further indexes
    /// (`g[i][j] = v`, `self.items[i] = v`). `target` is a place expression.
    IndexAssign {
        target: Box<Expr>,
        index: Expr,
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
    /// `enum Name<T, ...> { Variant(Type, ...), ... }` — tuple-style payloads only
    /// (no struct-style `Variant { field: Type }` payload in v1).
    /// `type_params` is empty for a non-generic enum.
    EnumDef {
        name: String,
        type_params: Vec<String>,
        /// `(type parameter, trait)` pairs from `enum E<T: Shape> { ... }`
        bounds: Vec<(String, String)>,
        variants: Vec<(String, Vec<TypeAnn>)>,
        /// Field names of the struct-style variants (`V { a: T, b: U }`),
        /// whose payload types are in `variants` in the same order.
        /// Tuple-style variants have no entry.
        variant_fields: Vec<(String, Vec<String>)>,
    },
    /// `impl StructName { fn method(self, ...) { ... } }` — static dispatch
    /// only (see `Expr::MethodCall`); each method transpiles to a free
    /// function named `{StructName}_{method}`.
    ImplBlock {
        struct_name: String,
        methods: Vec<FunctionDef>,
    },
    /// `trait TraitName { fn method(self, ...) -> RetTy ... }` — a contract
    /// a struct can implement. A method is either a bodyless *signature*
    /// (every impl must define it) or, when `FunctionDef::is_default` is set,
    /// a default implementation that impls inherit unless they override it
    /// (see `traits::expand_defaults`). Purely a checker-level declaration —
    /// it emits no code (see `transpiler::emit_stmt`).
    TraitDef {
        name: String,
        methods: Vec<FunctionDef>,
    },
    /// `impl TraitName for StructName { ... }` — binds a trait's methods to
    /// a concrete struct. Dispatch is static, exactly as for `ImplBlock`:
    /// the methods join the struct's one flat method table and transpile to
    /// `{StructName}_{method}` free functions, so there's no vtable and no
    /// `TraitName`-typed value. `typecheck::check_trait_impl` enforces that
    /// the block defines every method the trait declares, with a matching
    /// signature, and nothing else.
    ImplTraitFor {
        trait_name: String,
        struct_name: String,
        methods: Vec<FunctionDef>,
    },
    /// `import "path.ox"` (`alias: None`) or `import "path.ox" as name`
    /// (`alias: Some("name")`) — resolved by `pipeline::compile_file` via
    /// textual inclusion (the imported file's top-level statements are
    /// spliced in) before typecheck/transpile ever run. A raw
    /// `StmtKind::Import` reaching either of those means it was never
    /// resolved — e.g. because compilation went through the
    /// file-path-less `pipeline::compile`, which can't resolve a relative
    /// path. An aliased import's declarations are qualified with
    /// `{alias}::` instead of splicing flatly into the shared namespace —
    /// see `pipeline::qualify_stmts`.
    Import {
        path: String,
        alias: Option<String>,
    },
    ExprStmt(Expr),
}

impl Expr {
    /// Returns true if this expression is "simple" (literal, identifier, or
    /// call with simple args) — used by the transpiler to decide whether
    /// parenthesization is needed for precedence.
    pub fn is_simple(&self) -> bool {
        match self {
            Expr::Literal(_) | Expr::Ident(_) => true,
            Expr::Call { callee, args } => {
                callee.is_simple() && args.iter().all(|a| a.is_simple())
            }
            Expr::Binary { .. } | Expr::Unary { .. } | Expr::Index { .. } 
            | Expr::FieldAccess { .. } | Expr::List(_) | Expr::Tuple(_) | Expr::Block(_) => false,
            // StructInit, MethodCall, Lambda, EnumInit — not simple, need parens
            _ => false,
        }
    }
}
