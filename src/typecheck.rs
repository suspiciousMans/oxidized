// oxidized/src/typecheck.rs — a lightweight static check pass, run between
// parsing and transpilation so obvious mistakes surface as an oxidized-level
// error instead of either a `rustc` error on the *generated* Rust, or a
// runtime panic from the as_i64/as_f64/as_bool/as_string/index helpers.
//
// This deliberately doesn't try to be a full type system: oxidized values
// are dynamically typed by default (`DynamicValue` at the transpiler level),
// so a variable/expression with no statically-known type is simply treated
// as "could be anything" and never flagged. Only genuinely conflicting,
// statically-known information is reported.

use crate::ast::{Expr, Literal, Pattern, Span, Stmt, StmtKind, TypeAnn};
use crate::transpiler::{always_returns, rust_type_for};
use std::collections::HashMap;

/// Coarse type category used for conflict checks — deliberately coarser
/// than the transpiler's Rust-type strings (e.g. "i32" and "i64" both map
/// to `Int`), since we only care about "definitely incompatible", not
/// exact Rust type equality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int,
    Float,
    Str,
    Bool,
    List,
    Unknown,
}

/// Whether `expr` is a call to a top-level function declared to return a
/// tuple (and not to a variable of the same name).
fn returns_tuple(expr: &Expr, scope: &Scope) -> bool {
    matches!(expr, Expr::Call { callee, .. }
        if matches!(callee.as_ref(), Expr::Ident(f) if scope.tuple_fns.contains(f) && !scope.vars.contains_key(f)))
}

/// A value that is statically an enum, a Map, or a function: never a number.
fn non_numeric_value(expr: &Expr, scope: &Scope) -> Option<&'static str> {
    if enum_type_of(expr, scope).is_some() {
        return Some("an enum value");
    }
    match expr {
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::Ident(n)
                if matches!(n.as_str(), "map_new" | "map_set" | "map_remove")
                    && !scope.vars.contains_key(n)
                    && !scope.funcs.contains_key(n) =>
            {
                Some("a Map")
            }
            _ => None,
        },
        Expr::Lambda { .. } => Some("a function"),
        _ => None,
    }
}

/// What a value `is_composite_value` accepts is, for a diagnostic.
fn composite_desc(expr: &Expr) -> &'static str {
    match expr {
        Expr::Lambda { .. } | Expr::Ident(_) => "a function",
        _ => "a struct, enum or tuple value",
    }
}

/// Whether `expr` builds a struct, an enum value or a tuple (or is a function). `g::one()` parses
/// like an enum construction, but when `g` names no enum (it is an import
/// alias) it is an ordinary call, whose result can be anything.
fn is_composite_value(expr: &Expr, scope: &Scope) -> bool {
    match expr {
        Expr::StructInit { .. } | Expr::Tuple(_) => true,
        Expr::Lambda { .. } => true,
        // A declared function's bare name is a function value.
        Expr::Ident(n) => !scope.vars.contains_key(n) && scope.funcs.contains_key(n),
        Expr::EnumInit { enum_name, .. } => scope.enums.contains_key(enum_name),
        _ => false,
    }
}

/// A category as prose for diagnostics: `an Int`, `a String`, ...
fn a_ty(t: Ty) -> &'static str {
    match t {
        Ty::Int => "an Int",
        Ty::Float => "a Float",
        Ty::Str => "a String",
        Ty::Bool => "a Bool",
        Ty::List => "a List",
        Ty::Unknown => "a value",
    }
}

/// The category of a written type annotation (`Bool` is spelled both ways).
fn ann_category(ann: &TypeAnn) -> Ty {
    match ann {
        TypeAnn::Name(n) if n == "Bool" => Ty::Bool,
        other => category_from_type_name(&rust_type_for(other)),
    }
}

fn category_from_type_name(name: &str) -> Ty {
    match name {
        "i32" | "i64" => Ty::Int,
        "f32" | "f64" => Ty::Float,
        "String" | "string" => Ty::Str,
        "bool" => Ty::Bool,
        "Vec<DynamicValue>" => Ty::List,
        _ => Ty::Unknown,
    }
}

fn literal_category(lit: &Literal) -> Ty {
    match lit {
        Literal::Int(_) => Ty::Int,
        Literal::Float(_) => Ty::Float,
        Literal::Str(_) => Ty::Str,
        Literal::Bool(_) => Ty::Bool,
        Literal::None => Ty::Unknown,
    }
}

/// One method's name paired with its signature as `rust_type_for` strings:
/// (method name, param types including `self`, return type) — the shape
/// `Scope::methods` stores per struct, flattened into a tuple so a trait's
/// methods can keep their declaration order.
type MethodSig = (String, Vec<String>, String);

/// Declared signatures the checker consults to resolve the type of a call or a
/// field read: `fn_sigs` maps a top-level function to its declared parameter
/// and return types, `struct_fields` maps a struct to its fields' declared
/// types. (The `Rust type` maps above collapse every struct and enum name to
/// `DynamicValue`, which hides exactly what these need.)
#[derive(Default, Clone)]
struct Decls {
    fn_sigs: HashMap<String, (Vec<Option<TypeAnn>>, Option<TypeAnn>)>,
    struct_fields: HashMap<String, HashMap<String, TypeAnn>>,
}

struct Scope {
    decls: std::rc::Rc<Decls>,
    /// Category of the enclosing function's declared return type, when it
    /// has a primitive one — what a `return <value>` is checked against.
    ret_category: Ty,
    /// name -> Rust type string (as `rust_type_for` would emit it), or
    /// `None` when the variable's type isn't statically known.
    vars: HashMap<String, Option<String>>,
    /// name -> category inferred for an *unannotated* variable, when every
    /// value it has been given so far had that same known category (any
    /// disagreement, or an unknown value, makes it `Unknown`). Only the flow
    /// scope maintains it; nested function / lambda / match-arm scopes start
    /// empty, which just means fewer checks there.
    inferred: HashMap<String, Ty>,
    /// name -> struct name, for a variable statically known to hold a
    /// particular struct's value — separate from `vars` because every
    /// struct value is dynamically typed at the `vars`/`rust_type_for`
    /// level (`DynamicValue`); this is what lets a `MethodCall` resolve
    /// which `impl` block a receiver's method belongs to.
    var_struct_types: HashMap<String, String>,
    /// name -> enum name, mirroring `var_struct_types` — lets `Expr::Match`
    /// resolve a scrutinee's enum type for exhaustiveness checking.
    var_enum_types: HashMap<String, String>,
    /// Variables statically known to hold a tuple (a tuple literal or a tuple
    /// annotation), so assigning into one by index is reported at compile
    /// time. Like `inferred`, only the flow scope maintains it.
    tuple_vars: std::collections::HashSet<String>,
    /// Top-level functions declared to return a tuple (`-> (Int, Int)`), so
    /// `let t = f()` marks `t` in `tuple_vars`. `funcs` can't answer this:
    /// `rust_type_for` collapses a tuple type to `"DynamicValue"`.
    tuple_fns: std::rc::Rc<std::collections::HashSet<String>>,
    /// name -> (param Rust types, return Rust type), mirroring
    /// `transpiler::Ctx::funcs`.
    funcs: std::rc::Rc<HashMap<String, (Vec<String>, String)>>,
    /// struct name -> its declared field names, in declaration order.
    structs: std::rc::Rc<HashMap<String, Vec<String>>>,
    /// struct name -> method name -> (param Rust types including `self`,
    /// return Rust type).
    methods: std::rc::Rc<HashMap<String, HashMap<String, (Vec<String>, String)>>>,
    /// struct name -> method name -> the struct type that method returns,
    /// for the methods whose declared return type names one. `methods`
    /// can't answer this: `rust_type_for` collapses every struct name to
    /// `"DynamicValue"`. This is what lets `struct_type_of` see through a
    /// method call or an overloaded operator (`a + b + c`) to the struct
    /// the result holds.
    method_return_structs: std::rc::Rc<HashMap<String, HashMap<String, String>>>,
    /// struct name -> method name -> the raw base name of the operand
    /// param's annotation (params[1]) for two-param methods, for operator
    /// overloads. `methods` can't answer this: `rust_type_for` collapses
    /// a struct-typed param to `"DynamicValue"`, hiding a mismatch like
    /// `a + 1` against `__add__(self, other: V)` from `check_arg_types`.
    method_operand_types: std::rc::Rc<HashMap<String, HashMap<String, Option<String>>>>,
    /// struct name -> methods that assign to their receiver (`self.f = ...`),
    /// so a call through an unknown-typed receiver can be checked to have a
    /// variable to write the change back to.
    mutating_methods: std::rc::Rc<HashMap<String, std::collections::HashSet<String>>>,
    /// enum name -> its declared variants (name, payload types), in
    /// declaration order.
    enums: std::rc::Rc<HashMap<String, Vec<(String, Vec<TypeAnn>)>>>,
    /// function name -> (its type params, each param's raw declared type
    /// name or `None` if untyped) — only entries for a function whose
    /// `type_params` isn't empty; see `check_generic_consistency`. Kept
    /// separate from `funcs` (whose param types are already collapsed
    /// through `rust_type_for`, e.g. a type param `T` and a struct name
    /// both become `"DynamicValue"` there) since the raw annotation text
    /// is exactly what's needed to tell two `T`-typed params apart from an
    /// incidental pair of same-struct-typed ones.
    generic_funcs: std::rc::Rc<HashMap<String, GenericFn>>,
    /// variable name -> the traits its type parameter is bounded by, for the
    /// parameters of the function being checked (`fn f<T: Shape>(x: T)`). A
    /// nested scope that doesn't copy it simply checks less.
    type_bounds: HashMap<String, Vec<String>>,
    /// struct name -> (its type params, each field's name and raw declared
    /// type name or `None`) — mirrors `generic_funcs`, only entries for a
    /// struct whose `type_params` isn't empty.
    generic_structs: std::rc::Rc<HashMap<String, (Vec<String>, Vec<(String, Option<String>)>)>>,
    /// trait name -> its declared method signatures, in declaration order
    /// (a `Vec` rather than a `HashMap` so a diagnostic listing several of
    /// them reads in source order). A trait method is always a bodyless
    /// signature — see `StmtKind::TraitDef`.
    traits: std::rc::Rc<HashMap<String, Vec<MethodSig>>>,
    /// struct name -> the traits it implements, in declaration order — see
    /// `Expr::MethodCall`'s arm, which uses it to tell "no such method
    /// anywhere" apart from "declared by a trait this struct doesn't
    /// implement".
    trait_impls: std::rc::Rc<HashMap<String, Vec<String>>>,
    loop_depth: usize,
}

impl Scope {
    fn new() -> Self {
        let mut enums = HashMap::new();
        // A built-in enum, available without declaration — see
        // `transpiler::runtime_header`'s `parse_int`/`parse_float`/
        // `checked_div`/`map_try_get` for the fallible stdlib functions
        // that construct it, and `is_ok`/`is_err`/`unwrap`/`unwrap_or` for
        // ergonomic helpers alongside plain `match`. Every nested scope
        // either starts fresh via this constructor or clones `enums` from
        // an ancestor scope that already has it, so registering it here
        // once covers every scope uniformly.
        enums.insert(
            "Result".to_string(),
            vec![
                ("Ok".to_string(), vec![TypeAnn::Name("DynamicValue".to_string())]),
                ("Err".to_string(), vec![TypeAnn::Name("String".to_string())]),
            ],
        );
        // `Option` is another built-in enum: Some(T) and None()
        enums.insert(
            "Option".to_string(),
            vec![
                ("Some".to_string(), vec![TypeAnn::Name("DynamicValue".to_string())]),
                ("None".to_string(), vec![]),
            ],
        );
        let mut structs = HashMap::new();
        // Built-in Request struct for typed http_serve handlers.
        structs.insert(
            "Request".to_string(),
            vec![
                "method".to_string(),
                "path".to_string(),
                "query".to_string(),
                "headers".to_string(),
                "body".to_string(),
            ],
        );
        // Built-in Response struct for typed http_serve handlers.
        structs.insert(
            "Response".to_string(),
            vec![
                "status".to_string(),
                "body".to_string(),
                "headers".to_string(),
            ],
        );
        Scope {
            decls: std::rc::Rc::new(Decls::default()),
            vars: HashMap::new(),
            inferred: HashMap::new(),
            var_struct_types: HashMap::new(),
            tuple_vars: std::collections::HashSet::new(),
            tuple_fns: std::rc::Rc::new(std::collections::HashSet::new()),
            var_enum_types: HashMap::new(),
            funcs: std::rc::Rc::new(HashMap::new()),
            structs: std::rc::Rc::new(structs),
            methods: std::rc::Rc::new(HashMap::new()),
            method_return_structs: std::rc::Rc::new(HashMap::new()),
            method_operand_types: std::rc::Rc::new(HashMap::new()),
            mutating_methods: std::rc::Rc::new(HashMap::new()),
            ret_category: Ty::Unknown,
            enums: std::rc::Rc::new(enums),
            generic_funcs: std::rc::Rc::new(HashMap::new()),
            type_bounds: HashMap::new(),
            generic_structs: std::rc::Rc::new(HashMap::new()),
            traits: std::rc::Rc::new(HashMap::new()),
            trait_impls: std::rc::Rc::new(HashMap::new()),
            loop_depth: 0,
        }
    }

    /// Tracks `name`'s struct/enum type when `ty` names one of the known
    /// `structs`/`enums` — used for `let`/param bindings so a later
    /// `MethodCall`/`Match` on `name` can resolve its `impl` block or
    /// variants.
    fn track_named_type(&mut self, name: &str, ty: &TypeAnn) {
        // A `Box<Node>`-typed binding holds a `Node` — the indirection
        // isn't part of the struct identity a method call resolves against.
        let n = ty.base_name();
        if self.structs.contains_key(n) {
            self.var_struct_types.insert(name.to_string(), n.to_string());
        } else if self.enums.contains_key(n) {
            self.var_enum_types.insert(name.to_string(), n.to_string());
        }
    }

    /// The category an operator expression evaluates to when its left operand
    /// is a struct whose operator method declares a primitive return type;
    /// `Unknown` for built-in arithmetic or a struct-returning overload.
    fn operator_result_category(&self, operand: &Expr, method: Option<&str>) -> Ty {
        let (Some(method), Some(struct_name)) = (method, struct_type_of(operand, self)) else {
            return Ty::Unknown;
        };
        self.methods
            .get(&struct_name)
            .and_then(|m| m.get(method))
            .map(|(_, ret)| category_from_type_name(ret))
            .unwrap_or(Ty::Unknown)
    }

    /// The category a call to a generic function evaluates to when its return
    /// type is a bare type parameter (`fn id<T>(x: T) -> T`) that an argument
    /// pins down: either a parameter typed `T` itself, or `List<T>` given a
    /// list literal whose elements all share one known category.
    fn generic_return_category(&self, name: &str, args: &[Expr]) -> Option<Ty> {
        let (type_params, _, _) = self.generic_funcs.get(name)?;
        let (params, ret) = self.decls.fn_sigs.get(name)?;
        let Some(TypeAnn::Name(ret)) = ret else { return None };
        if !type_params.contains(ret) {
            return None;
        }
        for (param, arg) in params.iter().zip(args) {
            let found = match param {
                Some(TypeAnn::Name(p)) if p == ret => self.category_of(arg),
                Some(TypeAnn::Generic { name: g, args: targs })
                    if g == "List" && matches!(targs.as_slice(), [TypeAnn::Name(p)] if p == ret) =>
                {
                    match arg {
                        Expr::List(items) => {
                            let mut cats = items.iter().map(|i| self.category_of(i));
                            match cats.next() {
                                Some(first) if cats.all(|c| c == first) => first,
                                _ => Ty::Unknown,
                            }
                        }
                        _ => Ty::Unknown,
                    }
                }
                _ => Ty::Unknown,
            };
            if found != Ty::Unknown {
                return Some(found);
            }
        }
        None
    }

    fn category_of(&self, expr: &Expr) -> Ty {
        match expr {
            Expr::Literal(lit) => literal_category(lit),
            Expr::Ident(name) => match self.vars.get(name) {
                Some(Some(t)) => category_from_type_name(t),
                Some(None) => self.inferred.get(name).copied().unwrap_or(Ty::Unknown),
                None => Ty::Unknown,
            },
            Expr::List(_) => Ty::List,
            Expr::Cast { ty, .. } => ann_category(ty),
            // `a..b` desugars to `range(a, b)`, which is always a list.
            Expr::Call { callee, .. } if matches!(callee.as_ref(), Expr::Ident(n) if n == "range" && !self.funcs.contains_key("range")) => Ty::List,
            // A call evaluates to its declared return type, when it has one: a
            // user function by name (unless a variable of that name shadows it),
            // a method through its receiver's statically known struct.
            Expr::Call { callee, args } => match callee.as_ref() {
                Expr::Ident(n) if !self.vars.contains_key(n) => {
                    match self.generic_return_category(n, args) {
                        Some(c) => c,
                        None => self.funcs.get(n).map(|(_, ret)| category_from_type_name(ret)).unwrap_or(Ty::Unknown),
                    }
                }
                _ => Ty::Unknown,
            },
            Expr::MethodCall { receiver, method, .. } => struct_type_of(receiver, self)
                .and_then(|st| self.methods.get(&st).and_then(|m| m.get(method.as_str())))
                .map(|(_, ret)| category_from_type_name(ret))
                .unwrap_or(Ty::Unknown),
            // Comparisons and logical operators always yield a Bool.
            Expr::Binary {
                op: crate::ast::BinOp::Eq | crate::ast::BinOp::Ne | crate::ast::BinOp::Lt | crate::ast::BinOp::Gt
                    | crate::ast::BinOp::Le | crate::ast::BinOp::Ge | crate::ast::BinOp::And | crate::ast::BinOp::Or,
                ..
            } => Ty::Bool,
            Expr::Unary { op: crate::ast::UnOp::Not, .. } => Ty::Bool,
            // An overloaded operator evaluates to whatever its method declares.
            // Built-in arithmetic on two operands of one known category stays in
            // that category, so `-7.5 + 2` and `(1 + 2) + "a"` are still caught.
            Expr::Binary { lhs, op, rhs } => {
                let (l, r) = (self.category_of(lhs), self.category_of(rhs));
                let arithmetic = matches!(
                    op,
                    crate::ast::BinOp::Add | crate::ast::BinOp::Sub | crate::ast::BinOp::Mul
                        | crate::ast::BinOp::Div | crate::ast::BinOp::Mod
                );
                if arithmetic && l == r && matches!(l, Ty::Int | Ty::Float) {
                    l
                } else if matches!(op, crate::ast::BinOp::Add) && l == Ty::Str && r == Ty::Str {
                    Ty::Str
                } else {
                    self.operator_result_category(lhs, op.operator_method())
                }
            }
            Expr::Unary { expr, op } => match (op, self.category_of(expr)) {
                (crate::ast::UnOp::Neg, c @ (Ty::Int | Ty::Float)) => c,
                _ => self.operator_result_category(expr, op.operator_method()),
            },
            _ => Ty::Unknown,
        }
    }
}

/// One reported problem: a message plus, when available, the source
/// location of the statement it was raised from. `span` is `None` rather
/// than `Some(Span::default())` when no location info was available (e.g.
/// a program parsed via `Parser::new` in a unit test), so `Display` doesn't
/// print a meaningless "at line 0, col 0".
#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub message: String,
    pub span: Option<Span>,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.span {
            Some(span) => {
                write!(f, "{} at line {}, col {}", self.message, span.line, span.col)?;
                if let Some(file) = crate::ast::file_name(span.file) {
                    write!(f, " — in {}", file)?;
                }
                Ok(())
            }
            None => write!(f, "{}", self.message),
        }
    }
}

fn push_diag(errors: &mut Vec<Diagnostic>, span: Span, message: String) {
    errors.push(Diagnostic {
        message,
        span: if span.is_known() { Some(span) } else { None },
    });
}

/// Checks `program`, returning a diagnostic per problem found (empty when
/// the program looks sound). Each diagnostic carries the source location of
/// the statement it came from when one is available — see
/// `parser::Parser::new_with_positions`.
pub fn check(program: &[Stmt]) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    let mut scope = Scope::new();
    register_fn_signatures(program, std::rc::Rc::make_mut(&mut scope.funcs));
    scope.tuple_fns = std::rc::Rc::new(
        program
            .iter()
            .filter_map(|s| match &s.kind {
                StmtKind::Fn(fd) if matches!(fd.return_type, Some(crate::ast::TypeAnn::Tuple(_))) => Some(fd.name.clone()),
                _ => None,
            })
            .collect(),
    );
    register_struct_defs(program, std::rc::Rc::make_mut(&mut scope.structs));
    register_methods(program, std::rc::Rc::make_mut(&mut scope.methods), std::rc::Rc::make_mut(&mut scope.method_return_structs), std::rc::Rc::make_mut(&mut scope.method_operand_types));
    *std::rc::Rc::make_mut(&mut scope.mutating_methods) = crate::transpiler::mutating_methods_by_struct(program);
    register_enum_defs(program, std::rc::Rc::make_mut(&mut scope.enums));
    register_generic_funcs(program, std::rc::Rc::make_mut(&mut scope.generic_funcs));
    register_generic_structs(program, std::rc::Rc::make_mut(&mut scope.generic_structs));
    register_trait_defs(program, std::rc::Rc::make_mut(&mut scope.traits));
    register_trait_impls(program, std::rc::Rc::make_mut(&mut scope.trait_impls));
    register_decls(program, std::rc::Rc::make_mut(&mut scope.decls));
    check_duplicate_defs(program, &mut errors);
    check_struct_types(program, &scope, &mut errors);
    check_const_fns(program, &mut errors);
    check_stmts(program, &mut scope, &mut errors);
    errors
}

/// Rejects a `const fn` whose body steps outside the subset the compiler
/// can evaluate — I/O, aggregates, calls to runtime functions, reads of
/// anything but its own parameters and locals. The rules themselves live in
/// `consteval::violations`, next to the evaluator that relies on them, so
/// the two can't drift; a const fn the evaluator would always refuse is a
/// mistake worth reporting at the declaration rather than silently never
/// folding.
fn check_const_fns(stmts: &[Stmt], errors: &mut Vec<Diagnostic>) {
    let const_fns = crate::consteval::const_fn_names(stmts);
    if const_fns.is_empty() {
        return;
    }
    for stmt in stmts {
        if let StmtKind::Fn(fd) = &stmt.kind
            && fd.is_const
        {
            for message in crate::consteval::violations(fd, &const_fns) {
                push_diag(errors, stmt.span, message);
            }
        }
    }
}

/// Resolves every struct field's declared type, then rejects any struct
/// that would be infinitely large.
///
/// This is the second of two passes: `check`'s `register_*` calls have
/// already collected every declared struct/enum/trait name (pass one), so a
/// field here may name a struct declared *later* in the file, or the struct
/// currently being declared — neither of which a single forward pass could
/// resolve.
///
/// A struct that contains itself by value has no finite size, exactly as in
/// Rust: `struct Node { next: Node }` and the mutual
/// `struct A { b: B } struct B { a: A }` are both rejected. `Box<T>` makes
/// the field a reference instead and breaks the cycle — see
/// `TypeAnn::Boxed` for why that costs nothing in the generated code.
fn check_struct_types(stmts: &[Stmt], scope: &Scope, errors: &mut Vec<Diagnostic>) {
    let defs: Vec<(&crate::ast::StructDef, Span)> = stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StmtKind::StructDef(sd) => Some((sd, stmt.span)),
            _ => None,
        })
        .collect();

    for (sd, span) in &defs {
        for (tp, tr) in &sd.bounds {
            if !scope.traits.contains_key(tr) {
                push_diag(errors, *span, format!("`{tp}: {tr}` on struct `{}` names an undefined trait `{tr}`", sd.name));
            }
        }
        for (fname, fty) in &sd.fields {
            let Some(fty) = fty else { continue };
            // One of the struct's own type params is a legal field type —
            // it isn't a concrete type to resolve (see `generic_structs`).
            check_type_ann(
                fty,
                &sd.type_params,
                &format!("struct `{}` field `{fname}`", sd.name),
                scope,
                errors,
                *span,
            );
        }
    }

    // One edge per field that holds another struct *by value*; a `Box<...>`
    // field is a reference and so contributes no edge.
    let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
    for (sd, _) in &defs {
        let targets: Vec<&str> = sd
            .fields
            .iter()
            .filter_map(|(_, fty)| fty.as_ref())
            .filter(|fty| !fty.is_indirect())
            .map(|fty| fty.base_name())
            .filter(|base| scope.structs.contains_key(*base))
            .collect();
        edges.insert(sd.name.as_str(), targets);
    }

    let mut reported: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (sd, _) in &defs {
        if reported.contains(sd.name.as_str()) {
            continue;
        }
        let Some(cycle) = find_struct_cycle(
            sd.name.as_str(),
            &edges,
            &mut Vec::new(),
            &mut std::collections::HashSet::new(),
        ) else {
            continue;
        };
        // Report once per cycle, against the struct the cycle closes on
        // (which isn't necessarily the one the search started from).
        for n in &cycle {
            reported.insert(n);
        }
        let head = cycle[0];
        let span = defs
            .iter()
            .find(|(d, _)| d.name == head)
            .map(|(_, sp)| *sp)
            .unwrap_or_default();
        push_diag(errors, span, format!(
            "struct `{head}` is infinitely recursive: {} — a struct can't contain itself by value; \
             declare one field along that path as `Box<...>` to hold a reference instead",
            cycle.join(" -> ")
        ));
    }
}

/// Depth-first search for a by-value containment cycle reachable from
/// `name`, returned as the cycle itself (`["A", "B", "A"]`) rather than the
/// whole path walked to reach it. `path`/`on_path` are the current DFS
/// stack, as a list (for the report) and a set (for the O(1) back-edge
/// test).
fn find_struct_cycle<'a>(
    name: &'a str,
    edges: &HashMap<&'a str, Vec<&'a str>>,
    path: &mut Vec<&'a str>,
    on_path: &mut std::collections::HashSet<&'a str>,
) -> Option<Vec<&'a str>> {
    path.push(name);
    on_path.insert(name);
    let found = edges.get(name).and_then(|targets| {
        targets.iter().find_map(|target| {
            if on_path.contains(target) {
                let start = path.iter().position(|n| n == target).unwrap_or(0);
                let mut cycle = path[start..].to_vec();
                cycle.push(target);
                Some(cycle)
            } else {
                find_struct_cycle(target, edges, path, on_path)
            }
        })
    });
    path.pop();
    on_path.remove(name);
    found
}

/// Two functions, structs, or enums with the same name in one scope —
/// otherwise only caught by `rustc`, on the generated code.
fn check_duplicate_defs(stmts: &[Stmt], errors: &mut Vec<Diagnostic>) {
    let mut seen = std::collections::HashSet::new();
    // (struct, method) pairs across every impl block, inherent or trait:
    // each one becomes a free `{Struct}_{method}` function in the generated
    // Rust (see `transpiler::emit_stmt`), so two definitions of the same
    // method — even split across an inherent block and a trait impl —
    // would collide there.
    let mut seen_methods = std::collections::HashSet::new();
    let mut seen_impls = std::collections::HashSet::new();
    for stmt in stmts {
        let name = match &stmt.kind {
            StmtKind::Fn(fd) => {
                check_duplicate_type_params(&fd.type_params, &fd.name, errors, stmt.span);
                &fd.name
            }
            StmtKind::StructDef(sd) => {
                check_duplicate_type_params(&sd.type_params, &sd.name, errors, stmt.span);
                &sd.name
            }
            StmtKind::EnumDef { name, variants, .. } => {
                let mut seen_variants = std::collections::HashSet::new();
                for (v, _) in variants {
                    if !seen_variants.insert(v.as_str()) {
                        push_diag(errors, stmt.span, format!("duplicate variant `{v}` in enum `{name}`"));
                    }
                }
                name
            }
            StmtKind::TraitDef { name, .. } => name,
            StmtKind::ImplBlock { struct_name, methods } => {
                check_duplicate_methods(struct_name, methods, &mut seen_methods, errors, stmt.span);
                continue;
            }
            StmtKind::ImplTraitFor { trait_name, struct_name, methods } => {
                if !seen_impls.insert((trait_name.clone(), struct_name.clone())) {
                    push_diag(errors, stmt.span, format!(
                        "trait `{trait_name}` is implemented more than once for `{struct_name}`"
                    ));
                }
                check_duplicate_methods(struct_name, methods, &mut seen_methods, errors, stmt.span);
                continue;
            }
            _ => continue,
        };
        if !seen.insert(name.clone()) {
            push_diag(errors, stmt.span, format!("duplicate definition of `{name}`"));
        }
    }
}

/// A type parameter list that repeats a name (`fn f<T, T>`).
fn check_duplicate_type_params(params: &[String], owner: &str, errors: &mut Vec<Diagnostic>, span: Span) {
    let mut seen = std::collections::HashSet::new();
    for p in params {
        if !seen.insert(p.as_str()) {
            push_diag(errors, span, format!("duplicate type parameter `{p}` in `{owner}`"));
        }
    }
}

/// Records each `(struct, method)` this impl block defines, reporting any
/// already recorded — see `check_duplicate_defs`, whose `seen` set this
/// shares across every impl block in one statement list.
fn check_duplicate_methods(
    struct_name: &str,
    methods: &[crate::ast::FunctionDef],
    seen: &mut std::collections::HashSet<(String, String)>,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    for fd in methods {
        if !seen.insert((struct_name.to_string(), fd.name.clone())) {
            push_diag(errors, span, format!(
                "duplicate definition of method `{struct_name}.{}`",
                fd.name
            ));
        }
    }
}

/// Reports each argument whose statically-known type conflicts with its
/// parameter's declared type, returning whether any did. An integer passed
/// for a float parameter is fine (it's widened); the reverse would lose
/// the fraction, so it needs an explicit `as`.
fn check_arg_types(
    what: &str,
    param_types: &[String],
    args: &[&Expr],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) -> bool {
    let mut any = false;
    for (i, (pt, arg)) in param_types.iter().zip(args).enumerate() {
        let expected = category_from_type_name(pt);
        let actual = scope.category_of(arg);
        let widening = actual == Ty::Int && expected == Ty::Float;
        if expected != Ty::Unknown && is_composite_value(arg, scope) {
            push_diag(errors, span, format!(
                "argument {} of {what} expects `{pt}` but was given {}",
                i + 1,
                composite_desc(arg)
            ));
            any = true;
            continue;
        }
        if expected != Ty::Unknown && matches!(arg, Expr::Literal(Literal::None)) {
            push_diag(errors, span, format!(
                "argument {} of {what} expects `{pt}`, so `None` isn't allowed there",
                i + 1
            ));
            any = true;
            continue;
        }
        if expected != Ty::Unknown && actual != Ty::Unknown && expected != actual && !widening {
            push_diag(errors, span, format!(
                "argument {} of {what} expects `{pt}` but was given a {actual:?} value",
                i + 1
            ));
            any = true;
        }
    }
    any
}

/// A function declared to return a concrete type (`-> Int`, `-> String`,
/// ...) whose body can fall off its end without returning one. Untyped and
/// struct-typed functions return `None` in that case instead.
fn check_return_paths(fd: &crate::ast::FunctionDef, errors: &mut Vec<Diagnostic>, span: Span) {
    // A `fn native` declaration has no body to return from — the host
    // crate's implementation is responsible for its own return type.
    if fd.is_native {
        return;
    }
    // A bare `return` is only legal in a function that returns nothing; it
    // can't coexist with `return <value>` (untyped) or a declared return type.
    let (mut has_value, mut has_bare) = (false, false);
    collect_returns(&fd.body, &mut has_value, &mut has_bare);
    if fd.name == "main" && has_value && main_returns_non_result(&fd.body) {
        push_diag(errors, span, "`main` can't return a value".to_string());
    }
    if has_bare && (has_value || (fd.return_type.is_some() && fd.name != "main")) {
        push_diag(errors, span, format!(
            "function `{}` returns a value elsewhere, so a bare `return` (without a value) isn't allowed",
            fd.name
        ));
    }
    let Some(ann) = &fd.return_type else { return };
    let ty = rust_type_for(ann);
    if fd.name != "main" && ty != "DynamicValue" && !always_returns(&fd.body) {
        push_diag(errors, span, format!(
            "function `{}` is declared to return `{}` but not every path through it returns a value",
            fd.name,
            ann,
        ));
    }
}

fn register_fn_signatures(stmts: &[Stmt], funcs: &mut HashMap<String, (Vec<String>, String)>) {
    for stmt in stmts {
        if let StmtKind::Fn(fd) = &stmt.kind {
            let param_tys: Vec<String> = fd
                .params
                .iter()
                .map(|(_, ty)| {
                    ty.as_ref()
                        .map(rust_type_for)
                        .unwrap_or_else(|| "DynamicValue".into())
                })
                .collect();
            // An unannotated function that never returns a value is a unit
            // function: `"()"` (not `"DynamicValue"`) so a call to it can be
            // told apart from one that produces something — see `is_unit_call`.
            let ret_ty = match &fd.return_type {
                Some(t) => rust_type_for(t),
                None if fd.name != "main" && !crate::transpiler::body_returns_value(&fd.body) => "()".into(),
                None => "DynamicValue".into(),
            };
            funcs.insert(fd.name.clone(), (param_tys, ret_ty));
        }
    }
}

fn register_decls(stmts: &[Stmt], decls: &mut Decls) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Fn(fd) => {
                let params = fd.params.iter().map(|(_, ty)| ty.clone()).collect();
                decls.fn_sigs.insert(fd.name.clone(), (params, fd.return_type.clone()));
            }
            StmtKind::StructDef(sd) => {
                let fields = sd.fields.iter().filter_map(|(n, ty)| Some((n.clone(), ty.clone()?))).collect();
                decls.struct_fields.insert(sd.name.clone(), fields);
            }
            _ => {}
        }
    }
}

fn register_struct_defs(stmts: &[Stmt], structs: &mut HashMap<String, Vec<String>>) {
    for stmt in stmts {
        if let StmtKind::StructDef(sd) = &stmt.kind {
            let field_names: Vec<String> = sd.fields.iter().map(|(n, _)| n.clone()).collect();
            structs.insert(sd.name.clone(), field_names);
        }
    }
}

fn register_enum_defs(stmts: &[Stmt], enums: &mut HashMap<String, Vec<(String, Vec<TypeAnn>)>>) {
    for stmt in stmts {
        if let StmtKind::EnumDef { name, variants, .. } = &stmt.kind {
            enums.insert(name.clone(), variants.clone());
        }
    }
}

/// The raw declared type name for a param/field annotation — `None` for an
/// untyped one. Unlike `rust_type_for`, this doesn't collapse a type param
/// and a struct name to the same `"DynamicValue"` string; see
/// `Scope::generic_funcs`.
fn raw_type_name(ty: &Option<TypeAnn>) -> Option<String> {
    // `Box<T>` resolves to `T` here: indirection doesn't change which type
    // parameter a position binds.
    ty.as_ref().map(|t| t.base_name().to_string())
}

/// A generic function as the call-site checks see it: its type parameters,
/// each parameter's raw declared type name, and its `(type parameter, trait)`
/// bounds.
type GenericFn = (Vec<String>, Vec<Option<String>>, Vec<(String, String)>);

fn register_generic_funcs(
    stmts: &[Stmt],
    generic_funcs: &mut HashMap<String, GenericFn>,
) {
    for stmt in stmts {
        if let StmtKind::Fn(fd) = &stmt.kind {
            if !fd.type_params.is_empty() {
                let param_types: Vec<Option<String>> =
                    fd.params.iter().map(|(_, ty)| raw_type_name(ty)).collect();
                generic_funcs.insert(fd.name.clone(), (fd.type_params.clone(), param_types, fd.bounds.clone()));
            }
        }
        // A bounded struct's construction and a generic method's call are
        // checked like a generic function call; they live in the same table
        // under keys no identifier can spell (`struct Name`, `Struct.method`).
        if let StmtKind::StructDef(sd) = &stmt.kind
            && !sd.bounds.is_empty()
        {
            let field_types: Vec<Option<String>> = sd.fields.iter().map(|(_, ty)| raw_type_name(ty)).collect();
            generic_funcs.insert(format!("struct {}", sd.name), (sd.type_params.clone(), field_types, sd.bounds.clone()));
        }
        if let StmtKind::ImplBlock { struct_name, methods } | StmtKind::ImplTraitFor { struct_name, methods, .. } = &stmt.kind {
            for fd in methods.iter().filter(|fd| !fd.type_params.is_empty()) {
                let param_types: Vec<Option<String>> = fd.params.iter().map(|(_, ty)| raw_type_name(ty)).collect();
                generic_funcs.insert(format!("{struct_name}.{}", fd.name), (fd.type_params.clone(), param_types, fd.bounds.clone()));
            }
        }
    }
}

fn register_generic_structs(
    stmts: &[Stmt],
    generic_structs: &mut HashMap<String, (Vec<String>, Vec<(String, Option<String>)>)>,
) {
    for stmt in stmts {
        if let StmtKind::StructDef(sd) = &stmt.kind {
            if !sd.type_params.is_empty() {
                let fields: Vec<(String, Option<String>)> = sd
                    .fields
                    .iter()
                    .map(|(fname, ty)| (fname.clone(), raw_type_name(ty)))
                    .collect();
                generic_structs.insert(sd.name.clone(), (sd.type_params.clone(), fields));
            }
        }
    }
}

/// A call to a generic function with `T: Trait` bounds: each argument in a
/// position typed `T` must be a value of a struct implementing every bound
/// trait. An argument of unknown type is skipped, as everywhere in this
/// checker; a primitive or list can never implement a trait.
fn check_bounds(
    fn_name: &str,
    raw_param_types: &[Option<String>],
    bounds: &[(String, String)],
    args: &[&Expr],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    for ((declared, arg), _) in raw_param_types.iter().zip(args).zip(0..) {
        let Some(declared) = declared else { continue };
        for (_, trait_name) in bounds.iter().filter(|(tp, _)| tp == declared) {
            let what = format!("`{declared}: {trait_name}` in call to `{fn_name}`");
            if let Some(struct_name) = struct_type_of(arg, scope) {
                let implements = scope.trait_impls.get(&struct_name).is_some_and(|t| t.contains(trait_name));
                if !implements {
                    push_diag(errors, span, format!(
                        "{what}: struct `{struct_name}` doesn't implement trait `{trait_name}` — \
                         add `impl {trait_name} for {struct_name} {{ ... }}`"
                    ));
                }
            } else if let Expr::Ident(var) = arg
                && let Some(held) = scope.type_bounds.get(var)
            {
                if !held.contains(trait_name) {
                    push_diag(errors, span, format!(
                        "{what}: `{var}` is only known to implement {}, not `{trait_name}` — \
                         add `{trait_name}` to its bounds",
                        held.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ")
                    ));
                }
            } else {
                let cat = scope.category_of(arg);
                if matches!(cat, Ty::Int | Ty::Float | Ty::Str | Ty::Bool | Ty::List) {
                    push_diag(errors, span, format!(
                        "{what}: a {cat:?} can't implement a trait — only structs do"
                    ));
                }
            }
        }
    }
}

/// A parameter declared with a trait as its type (`fn f(s: Shape)`) accepts
/// only structs; reports an argument that is definitely a primitive or list.
fn check_trait_typed_params(fn_name: &str, args: &[Expr], scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    let Some((params, _)) = scope.decls.fn_sigs.get(fn_name) else { return };
    for (i, (declared, arg)) in params.iter().zip(args).enumerate() {
        let Some(declared) = declared else { continue };
        if !scope.traits.contains_key(declared.base_name()) {
            continue;
        }
        let cat = scope.category_of(arg);
        if matches!(cat, Ty::Int | Ty::Float | Ty::Str | Ty::Bool | Ty::List) {
            push_diag(errors, span, format!(
                "call to `{fn_name}`: argument {} must implement trait `{}`, but a {cat:?} can't implement a trait — only structs do",
                i + 1,
                declared.base_name()
            ));
        }
    }
}

/// `x.method(args)` where `x`'s type is a type parameter bounded by `traits`:
/// the method has to be one of those traits' (and take the declared number of
/// arguments), since nothing else is known to exist on every possible `T`.
fn check_bounded_method_call(
    var: &str,
    traits: &[String],
    method: &str,
    arg_count: usize,
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    let declared = traits
        .iter()
        .filter_map(|t| scope.traits.get(t))
        .flat_map(|sigs| sigs.iter())
        .find(|(name, ..)| name == method);
    match declared {
        Some((_, params, _)) => {
            let want = params.len().saturating_sub(1);
            if want != arg_count {
                push_diag(errors, span, format!(
                    "call to `{var}.{method}` has {arg_count} argument(s), but the trait declares {want}"
                ));
            }
        }
        None => push_diag(errors, span, format!(
            "`{var}` is only known to implement {}, and none of them declares a method `{method}`",
            traits.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Checks that, within one call or one struct construction, every argument
/// position sharing the same type-parameter name resolves to the same
/// coarse `Ty` category — a lightweight stand-in for real generic
/// unification (full Hindley-Milner inference is out of scope for this
/// checker, same as everywhere else in this module). `positions` pairs
/// each argument's raw declared type name (`None` for untyped or a
/// concrete/struct/enum-typed position, which never needs unifying) with
/// the expression actually passed there, in declaration order. An
/// `Unknown`-categorized argument is skipped entirely, consistent with
/// this checker never flagging a value of statically-unknown type.
fn check_generic_consistency(
    type_params: &[String],
    positions: &[(Option<String>, &Expr)],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
    context: &str,
) {
    let mut bound: HashMap<&str, Ty> = HashMap::new();
    for (declared, arg_expr) in positions {
        let Some(declared) = declared else { continue };
        if !type_params.iter().any(|p| p == declared) {
            continue;
        }
        let actual = scope.category_of(arg_expr);
        if actual == Ty::Unknown {
            continue;
        }
        match bound.get(declared.as_str()) {
            Some(prev) if *prev != actual => {
                push_diag(errors, span, format!(
                    "{context}: type parameter `{declared}` resolves to both {:?} and {:?}",
                    prev, actual
                ));
            }
            _ => {
                bound.insert(declared.as_str(), actual);
            }
        }
    }
}

/// `fd`'s signature as the `rust_type_for` strings the checker compares:
/// its parameter types (including `self`, which is just an ordinary
/// untyped first parameter here) and its return type, each defaulting to
/// `"DynamicValue"` when unannotated.
fn signature_of(fd: &crate::ast::FunctionDef) -> (Vec<String>, String) {
    let param_tys: Vec<String> = fd
        .params
        .iter()
        .map(|(_, ty)| {
            ty.as_ref()
                .map(rust_type_for)
                .unwrap_or_else(|| "DynamicValue".into())
        })
        .collect();
    // Mirrors `register_fn_signatures`: an unannotated method that never
    // returns a value is a unit method (`"()"`), which `is_unit_call` relies on.
    let ret_ty = match &fd.return_type {
        Some(t) => rust_type_for(t),
        None if !crate::transpiler::body_returns_value(&fd.body) => "()".into(),
        None => "DynamicValue".into(),
    };
    (param_tys, ret_ty)
}

/// Renders a signature the way the source declared it, for a diagnostic:
/// `fn name(T, U) -> R`.
fn format_signature(name: &str, param_tys: &[String], ret_ty: &str) -> String {
    format!("fn {name}({}) -> {ret_ty}", param_tys.join(", "))
}

fn register_methods(
    stmts: &[Stmt],
    methods: &mut HashMap<String, HashMap<String, (Vec<String>, String)>>,
    return_structs: &mut HashMap<String, HashMap<String, String>>,
    operand_types: &mut HashMap<String, HashMap<String, Option<String>>>,
) {
    for stmt in stmts {
        // A trait impl's methods belong to the struct exactly like an
        // inherent impl's do — dispatch is static either way (see
        // `Expr::MethodCall`), so there's one flat method table per struct
        // and nothing at the call site needs to know which block a method
        // came from.
        let (struct_name, fns) = match &stmt.kind {
            StmtKind::ImplBlock { struct_name, methods: fns } => (struct_name, fns),
            StmtKind::ImplTraitFor { struct_name, methods: fns, .. } => (struct_name, fns),
            _ => continue,
        };
        let entry = methods.entry(struct_name.clone()).or_default();
        let operand_entry = operand_types.entry(struct_name.clone()).or_default();
        for fd in fns {
            entry.insert(fd.name.clone(), signature_of(fd));
            // For two-param methods (the operator-overload shape), keep
            // the operand param's raw annotation base name so the
            // operator check can see `other: V` after `signature_of` has
            // collapsed it to `"DynamicValue"`.
            if fd.params.len() == 2 {
                operand_entry.insert(
                    fd.name.clone(),
                    fd.params[1].1.as_ref().map(|t| t.base_name().to_string()),
                );
            }
        }
        // A declared return type that isn't a builtin is a struct (or enum)
        // name — recorded raw, since `signature_of` has already collapsed
        // it to `"DynamicValue"`. Whether it really names a struct is
        // settled at lookup time (see `struct_type_of`).
        let ret_entry = return_structs.entry(struct_name.clone()).or_default();
        for fd in fns {
            if let Some(ret) = &fd.return_type
                && rust_type_for(ret) == "DynamicValue"
            {
                ret_entry.insert(fd.name.clone(), ret.base_name().to_string());
            }
        }
    }
}

fn register_trait_defs(stmts: &[Stmt], traits: &mut HashMap<String, Vec<MethodSig>>) {
    for stmt in stmts {
        if let StmtKind::TraitDef { name, methods } = &stmt.kind {
            let sigs = methods
                .iter()
                .map(|fd| {
                    let (param_tys, ret_ty) = signature_of(fd);
                    (fd.name.clone(), param_tys, ret_ty)
                })
                .collect();
            traits.insert(name.clone(), sigs);
        }
    }
}

fn register_trait_impls(stmts: &[Stmt], trait_impls: &mut HashMap<String, Vec<String>>) {
    for stmt in stmts {
        if let StmtKind::ImplTraitFor { trait_name, struct_name, .. } = &stmt.kind {
            let entry = trait_impls.entry(struct_name.clone()).or_default();
            if !entry.contains(trait_name) {
                entry.push(trait_name.clone());
            }
        }
    }
}

const BUILTIN_FNS: &[&str] = &[
    "print",
    "__ox_tuple_arity",
    "assert",
    "assert_expr",
    "range",
    "len",
    "push",
    "slice",
    "map_new",
    "map_set",
    "map_get",
    "map_has",
    "map_remove",
    "map_keys",
    "map_values",
    "abs",
    "min",
    "max",
    "sqrt",
    "pow",
    "floor",
    "args",
    "read_line",
    "ceil",
    "round",
    "upper",
    "lower",
    "trim",
    "split",
    "join",
    "contains",
    "starts_with",
    "ends_with",
    "args",
    "read_line",
    "int",
    "float",
    "str",
    "bool",
    "replace",
    "parse_int",
    "parse_float",
    "checked_div",
    "map_try_get",
    "is_ok",
    "is_err",
    "is_some",
    "is_none",
    "unwrap",
    "unwrap_or",
    "unwrap_err",
    "try_index",
    "try_slice",
    "try_ord",
    "try_chr",
    "checked_add",
    "checked_sub",
    "checked_mul",
    "map_err",
    "ok_or",
    "unwrap_or_else",
    "sort",
    "sort_by_key",
    "sort_by",
    "reverse",
    "sum",
    "chars",
    "ord",
    "chr",
    "index_of",
    "bit_and",
    "bit_or",
    "bit_xor",
    "bit_not",
    "shl",
    "shr",
    "read_file", "write_file", "append_file", "file_exists", "list_dir", "remove_file", "make_dir", "read_bytes", "write_bytes", "hex_encode", "hex_decode", "base64_encode", "base64_decode",
    "env", "exit", "now_ms", "mono_ms", "sleep_ms", "json_parse", "json_stringify", "json_pretty",
    "split_lines", "pad_left", "pad_right", "repeat", "format_float", "trim_start", "trim_end",
    "http_get", "http_serve", "route_match", "query_parse",
    "cookie_parse", "sha256", "hmac_sha256", "const_time_eq", "random_hex",
    "pbkdf2_sha256", "random_bytes_hex", "password_hash", "password_verify",
    "http_serve_pool", "with_lock", "shared_get", "shared_set", "shared_update",
    "assert_eq", "assert_ne",
    "db_open", "db_close", "db_exec", "db_query", "db_last_insert_id",
    "time_parts", "time_format", "time_parse_iso",
];

/// Fixed argument counts of the runtime-library builtins (`print` and
/// `assert` are variadic and handled separately). Kept in step with the
/// signatures in `transpiler::runtime_header` by a unit test below.
const BUILTIN_ARITY: &[(&str, usize)] = &[
    ("range", 2), ("len", 1), ("push", 2), ("slice", 3), ("map_new", 0), ("map_set", 3),
    ("map_get", 2), ("map_has", 2), ("map_remove", 2), ("map_keys", 1), ("map_values", 1),
    ("abs", 1), ("min", 2), ("max", 2), ("sqrt", 1), ("pow", 2), ("floor", 1), ("ceil", 1),
    ("round", 1), ("upper", 1), ("lower", 1), ("trim", 1), ("split", 2), ("join", 2),
    ("contains", 2), ("starts_with", 2), ("ends_with", 2), ("replace", 3), ("parse_int", 1),
    ("parse_float", 1), ("checked_div", 2), ("map_try_get", 2), ("is_ok", 1), ("is_err", 1), ("is_some", 1), ("is_none", 1),
    ("unwrap", 1), ("unwrap_or", 2), ("unwrap_err", 1), ("try_index", 2), ("try_slice", 3), ("try_ord", 1),
    ("try_chr", 1), ("checked_add", 2), ("checked_sub", 2), ("checked_mul", 2), ("map_err", 2),
    ("ok_or", 2), ("unwrap_or_else", 2), ("sort", 1), ("sort_by", 2), ("reverse", 1), ("sum", 1),
    ("chars", 1), ("ord", 1), ("chr", 1), ("index_of", 2), ("bit_and", 2), ("bit_or", 2),
    ("bit_xor", 2), ("bit_not", 1), ("shl", 2), ("shr", 2),
];

/// The collection builtins that generalize to a user struct's own
/// same-named method — see `Expr::Call`'s arm.
const COLLECTION_FNS: &[&str] = &["push", "slice", "len"];

/// Whether `stmts` (a function body) directly declares any fn/struct/enum/trait/impl,
/// i.e. whether the `register_*` functions would add anything to the scope tables.
fn declares_items(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(
            s.kind,
            StmtKind::Fn(_)
                | StmtKind::StructDef(_)
                | StmtKind::EnumDef { .. }
                | StmtKind::TraitDef { .. }
                | StmtKind::ImplBlock { .. }
                | StmtKind::ImplTraitFor { .. }
        )
    })
}

/// Runs `f` for a nested block: names first bound inside it stop existing
/// when it ends (the generated Rust scopes them the same way), so using one
/// afterwards is reported here rather than by `rustc`.
fn in_block_scope(scope: &mut Scope, f: impl FnOnce(&mut Scope)) {
    use std::collections::HashSet;
    let vars: HashSet<String> = scope.vars.keys().cloned().collect();
    let structs: HashSet<String> = scope.var_struct_types.keys().cloned().collect();
    let enums: HashSet<String> = scope.var_enum_types.keys().cloned().collect();
    f(scope);
    scope.vars.retain(|k, _| vars.contains(k));
    scope.inferred.retain(|k, _| vars.contains(k));
    scope.var_struct_types.retain(|k, _| structs.contains(k));
    scope.var_enum_types.retain(|k, _| enums.contains(k));
    scope.tuple_vars.retain(|k| vars.contains(k));
}

fn check_stmts(stmts: &[Stmt], scope: &mut Scope, errors: &mut Vec<Diagnostic>) {
    for stmt in stmts {
        check_stmt(stmt, scope, errors);
    }
}

fn check_stmt(stmt: &Stmt, scope: &mut Scope, errors: &mut Vec<Diagnostic>) {
    let span = stmt.span;
    match &stmt.kind {
        StmtKind::Let { name, ty, value } => {
            check_binding_name(name, "a variable name", errors, span);
            check_expr(value, scope, errors, span);
            // A new binding is no longer the bounded type parameter's value.
            scope.type_bounds.remove(name);
            if is_unit_call(value, scope) {
                push_diag(errors, span, format!("`{name}` can't hold the result of `print`/`assert`: it produces no value"));
            }
            if let (Some(crate::ast::TypeAnn::Tuple(want)), Expr::Tuple(have)) = (ty.as_ref(), value) {
                if want.len() != have.len() {
                    push_diag(errors, span, format!(
                        "type mismatch: `{name}` is annotated with a {}-element tuple type but assigned a {}-element tuple",
                        want.len(),
                        have.len()
                    ));
                }
            }
            if let Some(t) = ty {
                check_type_ann(t, &[], &format!("`{name}`"), scope, errors, span);
            }
            if let Some(t) = ty {
                if ann_category(t) != Ty::Unknown && is_composite_value(value, scope) {
                    push_diag(errors, span, format!("`{name}` is annotated `{t}` but assigned {}", composite_desc(value)));
                }
                if ann_category(t) != Ty::Unknown && matches!(value, Expr::Literal(Literal::None)) {
                    push_diag(errors, span, format!("`{name}` is annotated `{t}`, so it can't be `None`"));
                }
            }
            let ann_ty = ty.as_ref().map(rust_type_for);
            if let Some(t) = &ann_ty {
                let expected = category_from_type_name(t);
                let actual = scope.category_of(value);
                // An Int widens to a Float, as in assignments, arguments and returns.
                let widens = expected == Ty::Float && actual == Ty::Int;
                if expected != Ty::Unknown && actual != Ty::Unknown && expected != actual && !widens {
                    let found = match actual {
                        Ty::Int => "Int",
                        Ty::Float => "Float",
                        Ty::Str => "String",
                        Ty::Bool => "Bool",
                        Ty::List => "List",
                        Ty::Unknown => "unknown",
                    };
                    push_diag(errors, span, format!(
                        "type mismatch: `{name}` expected `{}` but found `{found}`", oxidized_type_name(t)
                    ));
                }
            }
            let tuple_value = matches!(value, Expr::Tuple(_))
                || matches!(ty, Some(crate::ast::TypeAnn::Tuple(_)))
                || returns_tuple(value, scope);
            // A re-`let` is a reassignment (maybe in one branch of an `if`):
            // it can keep the tuple mark, only a fresh `let` can add it.
            if !tuple_value {
                scope.tuple_vars.remove(name);
            } else if !scope.vars.contains_key(name) {
                scope.tuple_vars.insert(name.clone());
            }
            // Re-`let` rebinds the name, so drop what it held before (a stale
            // struct type made `p.get()` resolve on a value that's now an Int).
            // Mirrors the transpiler's `StmtKind::Let` arm.
            let new_struct = struct_type_of(value, scope);
            let new_enum = enum_type_of(value, scope);
            let prior_struct = scope.var_struct_types.remove(name);
            let prior_enum = scope.var_enum_types.remove(name);
            // A re-`let` of a bound name is a reassignment that may sit in one
            // branch of an `if`: keep only a type every value agrees on.
            if scope.vars.contains_key(name) {
                let enum_of_value = new_enum
                    .clone()
                    .or_else(|| ty.as_ref().map(|t| t.base_name().to_string()).filter(|n| scope.enums.contains_key(n)));
                let struct_of_value = ty.as_ref().map(|t| t.base_name().to_string()).filter(|n| scope.structs.contains_key(n)).or(new_struct);
                if let Some(s) = prior_struct.filter(|s| struct_of_value.as_ref() == Some(s)) {
                    scope.var_struct_types.insert(name.clone(), s);
                }
                if let Some(e) = prior_enum.filter(|e| enum_of_value.as_ref() == Some(e)) {
                    scope.var_enum_types.insert(name.clone(), e);
                }
            } else if let Some(t) = ty {
                scope.track_named_type(name, t);
            } else if let Some(sname) = new_struct {
                scope.var_struct_types.insert(name.clone(), sname);
            } else if let Some(ename) = new_enum {
                scope.var_enum_types.insert(name.clone(), ename);
            }
            if ann_ty.is_none() {
                // Re-`let`ting a bound name reassigns it, so merge with what it held.
                let cat = scope.category_of(value);
                let prior = scope
                    .vars
                    .contains_key(name)
                    .then(|| scope.inferred.get(name).copied().unwrap_or(Ty::Unknown));
                scope.inferred.insert(name.clone(), prior.map_or(cat, |p| if p == cat { cat } else { Ty::Unknown }));
            } else {
                scope.inferred.remove(name);
            }
            scope.vars.insert(name.clone(), ann_ty);
        }
        StmtKind::Assign { name, value } => {
            check_expr(value, scope, errors, span);
            forbid_unit_value(value, scope, errors, span);
            if name == "self" {
                push_diag(errors, span, "cannot assign to `self`: assign its fields (`self.x = ...`) instead".to_string());
            }
            // Keep a static struct/enum type only while every value given to the
            // variable agrees (mirrors the transpiler's `StmtKind::Assign` arm);
            // an assignment can't introduce one, since it may sit in one branch
            // of an `if`. An annotated variable keeps its declared type.
            if matches!(scope.vars.get(name), Some(None)) {
                if struct_type_of(value, scope) != scope.var_struct_types.get(name).cloned() {
                    scope.var_struct_types.remove(name);
                }
                let same_enum = enum_type_of(value, scope).is_some_and(|e| scope.var_enum_types.get(name) == Some(&e));
                if !same_enum {
                    scope.var_enum_types.remove(name);
                }
            }
            // Like the struct type below: an assignment may sit in one branch
            // of an `if`, so it can keep the tuple mark but never add it.
            if !(matches!(value, Expr::Tuple(_)) || returns_tuple(value, scope)) {
                scope.tuple_vars.remove(name);
            }
            if matches!(scope.vars.get(name), Some(None)) {
                let cat = scope.category_of(value);
                let prior = scope.inferred.get(name).copied().unwrap_or(Ty::Unknown);
                scope.inferred.insert(name.clone(), if prior == cat { cat } else { Ty::Unknown });
            }
            if !scope.vars.contains_key(name) {
                push_diag(errors, span, format!("cannot assign to undeclared variable `{name}` — declare it first with `let {name} = ...`"));
            }
            // Assigning to a variable of a known type: the value must fit it.
            if let Some(Some(declared)) = scope.vars.get(name) {
                let want = category_from_type_name(declared);
                let got = scope.category_of(value);
                let composite = is_composite_value(value, scope) || matches!(value, Expr::Literal(Literal::None));
                let widening = want == Ty::Float && got == Ty::Int;
                if want != Ty::Unknown && (composite || (got != Ty::Unknown && got != want && !widening)) {
                    push_diag(errors, span, format!(
                        "cannot assign this value to `{name}`, which holds {}",
                        oxidized_type_name(declared)
                    ));
                }
            }
        }
        StmtKind::Fn(fd) => {
            check_binding_name(&fd.name, "a function name", errors, span);
            for (pname, _) in &fd.params {
                check_binding_name(pname, "a parameter name", errors, span);
            }
            for (pname, pty) in &fd.params {
                if let Some(t) = pty {
                    check_type_ann(t, &fd.type_params, &format!("parameter `{pname}` of `{}`", fd.name), scope, errors, span);
                }
            }
            if let Some(t) = &fd.return_type {
                check_type_ann(t, &fd.type_params, &format!("the return type of `{}`", fd.name), scope, errors, span);
            }
            for (tp, tr) in &fd.bounds {
                if !scope.traits.contains_key(tr) {
                    push_diag(errors, span, format!(
                        "`{tp}: {tr}` in `{}` names an undefined trait `{tr}`", fd.name
                    ));
                }
            }
            let mut inner = Scope::new();
            inner.ret_category = fd.return_type.as_ref().map(ann_category).unwrap_or(Ty::Unknown);
            inner.funcs = scope.funcs.clone();
            inner.tuple_fns = scope.tuple_fns.clone();
            inner.structs = scope.structs.clone();
            inner.methods = scope.methods.clone();
            inner.method_return_structs = scope.method_return_structs.clone();
            inner.method_operand_types = scope.method_operand_types.clone();
            inner.mutating_methods = scope.mutating_methods.clone();
            inner.enums = scope.enums.clone();
            inner.generic_funcs = scope.generic_funcs.clone();
            inner.generic_structs = scope.generic_structs.clone();
            inner.traits = scope.traits.clone();
            inner.trait_impls = scope.trait_impls.clone();
            inner.decls = scope.decls.clone();
            // Only a body that declares nested items needs its own copy of the (shared) global
            // tables; copying them for every function made checking quadratic in program size.
            if declares_items(&fd.body) {
                register_fn_signatures(&fd.body, std::rc::Rc::make_mut(&mut inner.funcs));
                register_struct_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.structs));
                register_methods(&fd.body, std::rc::Rc::make_mut(&mut inner.methods), std::rc::Rc::make_mut(&mut inner.method_return_structs), std::rc::Rc::make_mut(&mut inner.method_operand_types));
                register_enum_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.enums));
                register_generic_funcs(&fd.body, std::rc::Rc::make_mut(&mut inner.generic_funcs));
                register_generic_structs(&fd.body, std::rc::Rc::make_mut(&mut inner.generic_structs));
                register_trait_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.traits));
                register_trait_impls(&fd.body, std::rc::Rc::make_mut(&mut inner.trait_impls));
            }
            for (pname, pty) in &fd.params {
                inner.vars.insert(pname.clone(), pty.as_ref().map(rust_type_for));
                if let Some(t) = pty {
                    inner.track_named_type(pname, t);
                    let traits: Vec<String> = fd
                        .bounds
                        .iter()
                        .filter(|(tp, _)| tp == t.base_name())
                        .map(|(_, tr)| tr.clone())
                        .collect();
                    if !traits.is_empty() {
                        inner.type_bounds.insert(pname.clone(), traits);
                    }
                }
            }
            check_duplicate_defs(&fd.body, errors);
            check_struct_types(&fd.body, &inner, errors);
            check_return_paths(fd, errors, span);
            check_stmts(&fd.body, &mut inner, errors);
        }
        StmtKind::EnumDef { .. } => {}
        StmtKind::IndexAssign { target, index, value } => {
            check_expr(value, scope, errors, span);
            forbid_unit_value(value, scope, errors, span);
            check_expr(index, scope, errors, span);
            if matches!(scope.category_of(target), Ty::List | Ty::Str)
                && matches!(scope.category_of(index), Ty::Str | Ty::Bool | Ty::Float | Ty::List)
            {
                push_diag(errors, span, "a list index must be an Int".to_string());
            }
            if matches!(scope.category_of(target), Ty::Int | Ty::Float | Ty::Bool) {
                push_diag(errors, span, format!("cannot index into a {:?}", scope.category_of(target)));
            } else if matches!(target.as_ref(), Expr::Tuple(_))
                || matches!(target.as_ref(), Expr::Ident(n) if scope.tuple_vars.contains(n))
            {
                push_diag(errors, span, "a tuple can't be assigned into by index — build a new one: `t = (v, t.1)`".to_string());
            } else if scope.category_of(target) == Ty::Str
                // an annotated String gets `check_place`'s annotation message instead
                && !crate::transpiler::place_root(target).is_some_and(|r| matches!(scope.vars.get(r), Some(Some(_))))
            {
                push_diag(errors, span, "a String can't be assigned into by index — build a new one (`slice`, `+`, `replace`)".to_string());
            }
            check_place(target, "an element", scope, errors, span);
        }
        StmtKind::FieldAssign { target, field, value } if !matches!(target.as_ref(), Expr::Ident(_)) => {
            check_expr(value, scope, errors, span);
            forbid_unit_value(value, scope, errors, span);
            check_place(target, &format!("field `{field}`"), scope, errors, span);
        }
        StmtKind::FieldAssign { target, field, value } => {
            check_expr(value, scope, errors, span);
            let Expr::Ident(name) = target.as_ref() else {
                unreachable!("guarded by the arm above")
            };
            match scope.vars.get(name) {
                None => push_diag(errors, span, format!("assignment to a field of undeclared variable `{name}`")),
                Some(Some(t)) if t != "DynamicValue" => push_diag(errors, span, format!(
                    "cannot assign to field `{field}` of `{name}`: it's typed `{t}`, not a struct"
                )),
                _ => {
                    if matches!(scope.category_of(target), Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::List) {
                        push_diag(errors, span, format!(
                            "cannot assign to field `{field}` of `{name}`: it's a {:?}, not a struct",
                            scope.category_of(target)
                        ));
                    }
                    if let Some(sname) = scope.var_struct_types.get(name)
                        && let Some(fields) = scope.structs.get(sname)
                        && !fields.contains(field)
                    {
                        push_diag(errors, span, format!("struct `{sname}` has no field `{field}`"));
                    }
                }
            }
        }
        StmtKind::ImplBlock { struct_name, methods } => {
            check_impl_methods(struct_name, methods, scope, errors, span);
        }
        StmtKind::TraitDef { name, methods } => {
            check_trait_def(name, methods, scope, errors, span);
            for fd in methods.iter().filter(|m| m.is_default) {
                check_default_method(name, fd, scope, errors, span);
            }
        }
        StmtKind::ImplTraitFor { trait_name, struct_name, methods } => {
            check_trait_impl(trait_name, struct_name, methods, scope, errors, span);
            check_impl_methods(struct_name, methods, scope, errors, span);
        }
        StmtKind::Return(Some(e)) => {
            check_expr(e, scope, errors, span);
            forbid_unit_value(e, scope, errors, span);
            if scope.ret_category != Ty::Unknown && matches!(e, Expr::Literal(Literal::None)) {
                push_diag(errors, span, format!(
                    "this function is declared to return a {:?}, so `return None` isn't allowed", scope.ret_category
                ));
            }
            if scope.ret_category != Ty::Unknown && is_composite_value(e, scope) {
                push_diag(errors, span, format!(
                    "this function is declared to return a {:?} but this `return` gives {}",
                    scope.ret_category,
                    composite_desc(e)
                ));
            }
            let (want, got) = (scope.ret_category, scope.category_of(e));
            let numeric = |t: Ty| matches!(t, Ty::Int | Ty::Float);
            if want != Ty::Unknown && got != Ty::Unknown && want != got && !(numeric(want) && numeric(got)) {
                push_diag(errors, span, format!(
                    "this function is declared to return a {want:?} but this `return` gives a {got:?}"
                ));
            }
        }
        StmtKind::Return(None) => {}
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            check_expr(cond, scope, errors, span);
            forbid_unit_value(cond, scope, errors, span);
            in_block_scope(scope, |scope| check_stmts(then_block, scope, errors));
            if let Some(eb) = else_block {
                in_block_scope(scope, |scope| check_stmts(eb, scope, errors));
            }
        }
        StmtKind::While { cond, body } => {
            check_expr(cond, scope, errors, span);
            forbid_unit_value(cond, scope, errors, span);
            in_block_scope(scope, |scope| {
                scope.loop_depth += 1;
                check_stmts(body, scope, errors);
                scope.loop_depth -= 1;
            });
        }
        StmtKind::For { var, iterable, body } => {
            check_expr(iterable, scope, errors, span);
            forbid_unit_value(iterable, scope, errors, span);
            if matches!(scope.category_of(iterable), Ty::Int | Ty::Float | Ty::Bool) {
                push_diag(errors, span, format!(
                    "cannot loop over a {:?} — `for` needs a List (use `range(a, b)` for a count)",
                    scope.category_of(iterable)
                ));
            } else if scope.category_of(iterable) == Ty::Str {
                push_diag(errors, span, "cannot loop over a String — `for` needs a List (use `chars(s)` for its characters)".to_string());
            } else if matches!(iterable, Expr::Tuple(_)) || matches!(iterable, Expr::Ident(n) if scope.tuple_vars.contains(n)) {
                push_diag(errors, span, "cannot loop over a tuple — `for` needs a List".to_string());
            } else if matches!(iterable, Expr::Literal(Literal::None)) {
                push_diag(errors, span, "cannot loop over `None` — `for` needs a List".to_string());
            }
            check_binding_name(var, "a loop variable", errors, span);
            in_block_scope(scope, |scope| {
                scope.vars.insert(var.clone(), None);
                scope.inferred.remove(var);
                scope.type_bounds.remove(var);
                scope.loop_depth += 1;
                check_stmts(body, scope, errors);
                scope.loop_depth -= 1;
            });
        }
        StmtKind::Break => {
            if scope.loop_depth == 0 {
                push_diag(errors, span, "`break` used outside of a loop".to_string());
            }
        }
        StmtKind::Continue => {
            if scope.loop_depth == 0 {
                push_diag(errors, span, "`continue` used outside of a loop".to_string());
            }
        }
        // Already registered up front by `register_struct_defs`.
        StmtKind::StructDef(_) => {}
        // Imports should already have been resolved (spliced in) by
        // `pipeline::compile_file` before typecheck runs — reaching here
        // unresolved means compilation went through a path with no file
        // context to resolve a relative import against.
        StmtKind::Import { path, .. } => {
            push_diag(errors, span, format!(
                "`import \"{path}\"` requires file-based compilation and cannot be resolved here"
            ));
        }
        StmtKind::ExprStmt(e) => check_expr(e, scope, errors, span),
    }
}

/// `" — trait `T` declares it, but `S` doesn't implement `T`"` when some
/// declared trait would have supplied `method` for `struct_name`, else the
/// empty string. Turns the common "forgot the impl block" mistake into a
/// diagnostic that names what's missing.
fn unimplemented_trait_hint(struct_name: &str, method: &str, scope: &Scope) -> String {
    let implemented = scope.trait_impls.get(struct_name);
    let candidate = scope.traits.iter().find(|(tname, sigs)| {
        sigs.iter().any(|(m, ..)| m == method)
            && !implemented.is_some_and(|ts| ts.contains(tname))
    });
    match candidate {
        Some((tname, _)) => format!(
            " — trait `{tname}` declares `{method}`, but `{struct_name}` has no \
             `impl {tname} for {struct_name}` block"
        ),
        None => String::new(),
    }
}

/// Typechecks the method bodies of one `impl` block — shared by the
/// inherent `impl Struct` and the `impl Trait for Struct` arms, which
/// differ only in the checks applied to the method *signatures* (see
/// `check_trait_impl`). Each body gets a fresh scope (named functions and
/// methods don't capture) with `self` bound to `struct_name`, so a method
/// can call the receiver's other methods — including ones that came from a
/// trait impl, since `register_methods` puts both kinds in one table.
fn check_impl_methods(
    struct_name: &str,
    methods: &[crate::ast::FunctionDef],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    for fd in methods {
        // An inherited trait default was checked once against the trait.
        if fd.is_default {
            continue;
        }
        for (pname, _) in &fd.params {
            check_binding_name(pname, "a parameter name", errors, span);
        }
        if fd.params.first().map(|(n, _)| n.as_str()) != Some("self") {
            push_diag(errors, span, format!(
                "method `{}` in `impl {struct_name}` must take `self` as its first parameter",
                fd.name
            ));
        }
        check_operator_method_arity(struct_name, fd, errors, span);
        for (tp, tr) in &fd.bounds {
            if !scope.traits.contains_key(tr) {
                push_diag(errors, span, format!(
                    "`{tp}: {tr}` in `{struct_name}.{}` names an undefined trait `{tr}`", fd.name
                ));
            }
        }
        for (pname, pty) in &fd.params {
            if let Some(t) = pty {
                check_type_ann(t, &fd.type_params, &format!("parameter `{pname}` of `{struct_name}.{}`", fd.name), scope, errors, span);
            }
        }
        if let Some(t) = &fd.return_type {
            check_type_ann(t, &fd.type_params, &format!("the return type of `{struct_name}.{}`", fd.name), scope, errors, span);
        }
        let mut inner = Scope::new();
            inner.ret_category = fd.return_type.as_ref().map(ann_category).unwrap_or(Ty::Unknown);
        inner.funcs = scope.funcs.clone();
        inner.tuple_fns = scope.tuple_fns.clone();
        inner.structs = scope.structs.clone();
        inner.methods = scope.methods.clone();
        inner.method_return_structs = scope.method_return_structs.clone();
        inner.method_operand_types = scope.method_operand_types.clone();
        inner.mutating_methods = scope.mutating_methods.clone();
        inner.enums = scope.enums.clone();
        inner.generic_funcs = scope.generic_funcs.clone();
        inner.generic_structs = scope.generic_structs.clone();
        inner.traits = scope.traits.clone();
        inner.trait_impls = scope.trait_impls.clone();
        inner.decls = scope.decls.clone();
        register_fn_signatures(&fd.body, std::rc::Rc::make_mut(&mut inner.funcs));
        register_struct_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.structs));
        register_methods(&fd.body, std::rc::Rc::make_mut(&mut inner.methods), std::rc::Rc::make_mut(&mut inner.method_return_structs), std::rc::Rc::make_mut(&mut inner.method_operand_types));
        register_enum_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.enums));
        register_generic_funcs(&fd.body, std::rc::Rc::make_mut(&mut inner.generic_funcs));
        register_generic_structs(&fd.body, std::rc::Rc::make_mut(&mut inner.generic_structs));
        register_trait_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.traits));
        register_trait_impls(&fd.body, std::rc::Rc::make_mut(&mut inner.trait_impls));
        for (pname, pty) in &fd.params {
            inner.vars.insert(pname.clone(), pty.as_ref().map(rust_type_for));
            if pname == "self" {
                inner.var_struct_types.insert(pname.clone(), struct_name.to_string());
            } else if let Some(t) = pty {
                inner.track_named_type(pname, t);
                let traits: Vec<String> = fd
                    .bounds
                    .iter()
                    .filter(|(tp, _)| tp == t.base_name())
                    .map(|(_, tr)| tr.clone())
                    .collect();
                if !traits.is_empty() {
                    inner.type_bounds.insert(pname.clone(), traits);
                }
            }
        }
        check_duplicate_defs(&fd.body, errors);
        check_struct_types(&fd.body, &inner, errors);
        check_return_paths(fd, errors, span);
        check_stmts(&fd.body, &mut inner, errors);
    }
}

/// Whether `name` names a type an annotation can refer to: a builtin
/// `rust_type_for` maps to a concrete Rust type, or a declared
/// struct/enum/trait. Anything else is a typo (or a generic type param,
/// which trait methods don't get — see `check_trait_def`).
/// Reports every type name in `ty` that is neither built in, declared by the
/// program, nor one of the in-scope generic `type_params`. Without this an
/// unknown name silently degrades to a dynamic value, and the mistake only
/// surfaces later as a confusing `rustc` error.
fn check_type_ann(
    ty: &TypeAnn,
    type_params: &[String],
    what: &str,
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    match ty {
        TypeAnn::Name(n) => {
            if !type_params.iter().any(|p| p == n) && !type_name_is_known(n, scope) {
                push_diag(errors, span, format!("{what} has unknown type `{n}`"));
            }
        }
        TypeAnn::Boxed(inner) => check_type_ann(inner, type_params, what, scope, errors, span),
        TypeAnn::Tuple(items) => items
            .iter()
            .for_each(|t| check_type_ann(t, type_params, what, scope, errors, span)),
        TypeAnn::Generic { name, args } => {
            // Check the base name is known
            if !type_name_is_known(name, scope) {
                push_diag(errors, span, format!("{what} uses unknown type `{name}`"));
            }
            // Check each type argument
            for arg in args {
                check_type_ann(arg, type_params, what, scope, errors, span);
            }
        }
    }
}

fn type_name_is_known(name: &str, scope: &Scope) -> bool {
    rust_type_for(&TypeAnn::Name(name.to_string())) != "DynamicValue"
        // Accepted spellings that are carried as dynamic values at runtime.
        || matches!(name, "Bool" | "Map")
        || scope.structs.contains_key(name)
        || scope.enums.contains_key(name)
        || scope.traits.contains_key(name)
}

/// A `trait` declaration on its own terms, before any struct implements
/// it: every method is a bodyless signature (the parser enforces that),
/// declared once, taking `self` first since dispatch is by receiver (see
/// `Expr::MethodCall`), and annotated only with types the program declares.
fn check_trait_def(
    name: &str,
    methods: &[crate::ast::FunctionDef],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    let mut seen = std::collections::HashSet::new();
    for fd in methods {
        if !seen.insert(fd.name.clone()) {
            push_diag(errors, span, format!(
                "trait `{name}` declares method `{}` more than once",
                fd.name
            ));
        }
        if !fd.type_params.is_empty() {
            push_diag(errors, span, format!(
                "trait method `{name}.{}` declares type parameters, which trait methods don't support",
                fd.name
            ));
        }
        match fd.params.first() {
            Some((p, _)) if p == "self" => {}
            _ => push_diag(errors, span, format!(
                "trait method `{name}.{}` must take `self` as its first parameter",
                fd.name
            )),
        }
        for (pname, pty) in fd.params.iter().skip(1) {
            if let Some(TypeAnn::Name(n)) = pty
                && !type_name_is_known(n, scope)
            {
                push_diag(errors, span, format!(
                    "trait method `{name}.{}` parameter `{pname}` has unknown type `{n}`",
                    fd.name
                ));
            }
        }
        if let Some(TypeAnn::Name(n)) = &fd.return_type
            && !type_name_is_known(n, scope)
        {
            push_diag(errors, span, format!(
                "trait method `{name}.{}` returns unknown type `{n}`",
                fd.name
            ));
        }
    }
}

/// A trait's default method body, checked once with a receiver that is only
/// known to implement the trait itself (so `self.m()` must be a method the
/// trait declares, exactly as for a `T: Trait` parameter). Impls that inherit
/// the default carry a copy that `check_impl_methods` skips.
fn check_default_method(
    trait_name: &str,
    fd: &crate::ast::FunctionDef,
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    let mut inner = Scope::new();
    inner.ret_category = fd.return_type.as_ref().map(ann_category).unwrap_or(Ty::Unknown);
    inner.funcs = scope.funcs.clone();
    inner.tuple_fns = scope.tuple_fns.clone();
    inner.structs = scope.structs.clone();
    inner.methods = scope.methods.clone();
    inner.method_return_structs = scope.method_return_structs.clone();
    inner.method_operand_types = scope.method_operand_types.clone();
    inner.mutating_methods = scope.mutating_methods.clone();
    inner.enums = scope.enums.clone();
    inner.generic_funcs = scope.generic_funcs.clone();
    inner.generic_structs = scope.generic_structs.clone();
    inner.traits = scope.traits.clone();
    inner.trait_impls = scope.trait_impls.clone();
    inner.decls = scope.decls.clone();
    register_fn_signatures(&fd.body, std::rc::Rc::make_mut(&mut inner.funcs));
    register_struct_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.structs));
    register_methods(&fd.body, std::rc::Rc::make_mut(&mut inner.methods), std::rc::Rc::make_mut(&mut inner.method_return_structs), std::rc::Rc::make_mut(&mut inner.method_operand_types));
    register_enum_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.enums));
    register_generic_funcs(&fd.body, std::rc::Rc::make_mut(&mut inner.generic_funcs));
    register_generic_structs(&fd.body, std::rc::Rc::make_mut(&mut inner.generic_structs));
    register_trait_defs(&fd.body, std::rc::Rc::make_mut(&mut inner.traits));
    register_trait_impls(&fd.body, std::rc::Rc::make_mut(&mut inner.trait_impls));
    for (pname, pty) in &fd.params {
        inner.vars.insert(pname.clone(), pty.as_ref().map(rust_type_for));
        if pname == "self" {
            inner.type_bounds.insert(pname.clone(), vec![trait_name.to_string()]);
        } else if let Some(t) = pty {
            inner.track_named_type(pname, t);
        }
    }
    check_duplicate_defs(&fd.body, errors);
    check_struct_types(&fd.body, &inner, errors);
    check_return_paths(fd, errors, span);
    check_stmts(&fd.body, &mut inner, errors);
}

/// The contract half of `impl Trait for Struct`: the trait and struct both
/// have to exist, every method the trait declares has to be defined with
/// exactly the declared signature, and nothing else may be defined here (an
/// extra method belongs in a plain `impl Struct` block). Signatures are
/// compared as `rust_type_for` strings, so an unannotated parameter matches
/// an unannotated one and anything dynamic matches anything dynamic —
/// consistent with how the rest of this checker treats dynamic values.
fn check_trait_impl(
    trait_name: &str,
    struct_name: &str,
    methods: &[crate::ast::FunctionDef],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    if !scope.structs.contains_key(struct_name) {
        push_diag(errors, span, format!(
            "`impl {trait_name} for {struct_name}` names undefined struct `{struct_name}`"
        ));
    }
    let Some(declared) = scope.traits.get(trait_name) else {
        push_diag(errors, span, format!("implementation of undefined trait `{trait_name}`"));
        return;
    };
    for (mname, want_params, want_ret) in declared {
        match methods.iter().find(|fd| &fd.name == mname) {
            Some(fd) => {
                let (got_params, got_ret) = signature_of(fd);
                if &got_params != want_params || &got_ret != want_ret {
                    let hint = if &got_ret != want_ret {
                        " — a method with no `-> Type` is unit unless it returns a value; \
                         annotate the return type on both the trait and the impl"
                    } else {
                        ""
                    };
                    push_diag(errors, span, format!(
                        "method `{mname}` in `impl {trait_name} for {struct_name}` has a signature that \
                         doesn't match the trait: expected `{}`, found `{}`{hint}",
                        format_signature(mname, want_params, want_ret),
                        format_signature(mname, &got_params, &got_ret)
                    ));
                }
            }
            None => push_diag(errors, span, format!(
                "`impl {trait_name} for {struct_name}` does not implement method `{mname}` \
                 declared by trait `{trait_name}` — expected `{}`",
                format_signature(mname, want_params, want_ret)
            )),
        }
    }
    for fd in methods {
        if !declared.iter().any(|(m, ..)| m == &fd.name) {
            push_diag(errors, span, format!(
                "`{}` is not a method of trait `{trait_name}` — define it in a plain \
                 `impl {struct_name}` block instead",
                fd.name
            ));
        }
    }
}

/// `span` is the enclosing statement's span — checks stay statement-granular
/// (see `check_stmt`) rather than tracking a span per-expression.
/// Validates the container of an assignment into a nested place
/// (`g[i][j] = v`, `o.p.x = v`): it must be rooted at a declared, untyped (or
/// `List`-free dynamic) variable — not a call result — since the generated
/// code takes a mutable reference down the path from that variable.
fn check_place(target: &Expr, what: &str, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    let Some(root) = crate::transpiler::place_root(target) else {
        push_diag(errors, span, format!(
            "cannot assign to {what} here — only a variable, or a field/element reached from a \
             variable, can be assigned into (not a call result or other expression)"
        ));
        return;
    };
    check_expr(target, scope, errors, span);
    match scope.vars.get(root) {
        None => push_diag(errors, span, format!("assignment into undeclared variable `{root}`")),
        // A `List`-annotated variable is fine as long as the path indexes it
        // first (`xs[i]...`), since a list has no fields.
        Some(Some(t)) if t == "Vec<DynamicValue>" => {
            if root_step_is_field(target) {
                push_diag(errors, span, format!("cannot assign to {what}: `{root}` is a List, which has no fields"));
            }
        }
        Some(Some(t)) if t == "String" && !root_step_is_field(target) => {
            push_diag(errors, span, "a String can't be assigned into by index — build a new one (`slice`, `+`, `replace`)".to_string());
        }
        Some(Some(t)) if t != "DynamicValue" => {
            let t = t.as_str();
            push_diag(errors, span, format!(
                "cannot assign to {what} of `{root}`: it's annotated `{t}` — drop the annotation to \
                 assign into its elements or fields"
            ));
        }
        _ => {}
    }
}

/// Whether the first step taken from the root variable of a place is a
/// field access (`x.f...`) rather than an index (`x[i]...`).
fn root_step_is_field(expr: &Expr) -> bool {
    match expr {
        Expr::FieldAccess { target, .. } => matches!(target.as_ref(), Expr::Ident(_)) || root_step_is_field(target),
        Expr::Index { target, .. } => root_step_is_field(target),
        _ => false,
    }
}

fn check_expr(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    forbid_unit_operands(expr, scope, errors, span);
    match expr {
        Expr::Literal(_) => {}
        Expr::Ident(name) if !scope.vars.contains_key(name)
            && !scope.funcs.contains_key(name)
            && !BUILTIN_FNS.contains(&name.as_str()) =>
        {
            push_diag(errors, span, format!("undefined variable `{name}` — did you mean to declare it with `let {name} = ...`?"));
        }
        Expr::Ident(name) => {
            // A bare function name used as a value (not as a direct call —
            // Expr::Call's arm below never recurses into `callee` through
            // this generic path) can only be wrapped into a uniform
            // Vec<DynamicValue> -> DynamicValue runtime closure when every
            // param and the return are dynamically typed; a statically
            // typed function's real Rust signature doesn't fit that shape.
            if BUILTIN_FNS.contains(&name.as_str())
                && !scope.funcs.contains_key(name)
                && !scope.vars.contains_key(name)
            {
                push_diag(errors, span, format!(
                    "builtin `{name}` cannot be used as a value — call it directly, or wrap it in a function of your own"
                ));
            }
            // A local variable shadows a same-named function, so the name
            // here refers to the variable and the function's signature
            // does not apply.
            if let Some((param_types, ret_ty)) = scope.funcs.get(name).filter(|_| !scope.vars.contains_key(name)) {
                let all_dynamic =
                    (ret_ty == "DynamicValue" || ret_ty == "()") && param_types.iter().all(|t| t == "DynamicValue");
                if !all_dynamic {
                    push_diag(errors, span, format!(
                        "function `{name}` cannot be used as a value because it has static type annotations \
                         (only functions with no type annotations can be passed around as values)"
                    ));
                }
            }
        }
        Expr::Unary { expr, op } => {
            check_expr(expr, scope, errors, span);
            if *op == crate::ast::UnOp::Neg {
                if let Some(what) = non_numeric_value(expr, scope) {
                    push_diag(errors, span, format!("cannot negate {what} with unary `-`"));
                }
            }
            if *op == crate::ast::UnOp::Neg && matches!(scope.category_of(expr), Ty::Str | Ty::Bool | Ty::List) {
                push_diag(errors, span, format!("cannot negate a {:?} with unary `-`", scope.category_of(expr)));
            }
            if let Some(method) = op.operator_method()
                && let Some(struct_name) = struct_type_of(expr, scope)
            {
                check_operator_overload(
                    &struct_name, method, op.symbol(), &[], scope, errors, span,
                );
            }
        }
        Expr::Binary { lhs, op, rhs } => {
            check_expr(lhs, scope, errors, span);
            check_expr(rhs, scope, errors, span);

            use crate::ast::BinOp::*;
            // `%` is never overloaded, so a struct on either side can only
            // fail at run time.
            if *op == Mod {
                if let Some(s) = struct_type_of(lhs, scope).or_else(|| struct_type_of(rhs, scope)) {
                    push_diag(errors, span, format!(
                        "`%` can't be applied to struct `{s}`: it isn't overloadable (only `+ - * /` and unary `-` are)"
                    ));
                }
            }
            // A struct on the left of an arithmetic operator dispatches to
            // the struct's own operator method.
            if let Some(method) = op.operator_method() {
                if let Some(struct_name) = struct_type_of(lhs, scope) {
                    check_operator_overload(
                        &struct_name, method, op.symbol(), &[rhs], scope, errors, span,
                    );
                    return;
                }
                // Dispatch only ever looks at the left operand, so a struct
                // on the right of a value that definitely isn't one can
                // never resolve — catch it here instead of at runtime.
                if scope.category_of(lhs) != Ty::Unknown
                    && let Some(rhs_struct) = struct_type_of(rhs, scope)
                {
                    push_diag(errors, span, format!(
                        "operator `{}` has a `{rhs_struct}` right operand but a {:?} left one — \
                         operator overloading dispatches on the left operand, so write \
                         `{rhs_struct}`-first or call the method directly",
                        op.symbol(),
                        scope.category_of(lhs)
                    ));
                    return;
                }
            }
            // Values of different kinds have no order (only Int with Float
            // does); the runtime panics, so report what the checker can see.
            if matches!(op, Lt | Gt | Le | Ge) {
                let (l, r) = (scope.category_of(lhs), scope.category_of(rhs));
                let numeric = |t: &Ty| matches!(t, Ty::Int | Ty::Float);
                if l != r && l != Ty::Unknown && r != Ty::Unknown && !(numeric(&l) && numeric(&r)) {
                    push_diag(errors, span, format!("cannot order {} against {} with `{}`", a_ty(l), a_ty(r), op.symbol()));
                } else if matches!(lhs.as_ref(), Expr::Literal(Literal::None)) || matches!(rhs.as_ref(), Expr::Literal(Literal::None)) {
                    push_diag(errors, span, format!("`None` has no order and can't be compared with `{}`", op.symbol()));
                } else {
                    match (struct_type_of(lhs, scope), struct_type_of(rhs, scope)) {
                        (Some(s), None) if r != Ty::Unknown => push_diag(errors, span, format!(
                            "cannot order struct `{s}` against {} with `{}`", a_ty(r), op.symbol()
                        )),
                        (None, Some(s)) if l != Ty::Unknown => push_diag(errors, span, format!(
                            "cannot order {} against struct `{s}` with `{}`", a_ty(l), op.symbol()
                        )),
                        (Some(a), Some(b)) if a != b => push_diag(errors, span, format!(
                            "cannot order struct `{a}` against struct `{b}` with `{}`", op.symbol()
                        )),
                        _ => {}
                    }
                }
            }
            if matches!(op, Add | Sub | Mul | Div | Mod)
                && (matches!(lhs.as_ref(), Expr::Literal(Literal::None)) || matches!(rhs.as_ref(), Expr::Literal(Literal::None)))
            {
                push_diag(errors, span, format!("`None` can't be used with the arithmetic operator `{}`", op.symbol()));
            }
            // A Bool is never a number; a String only supports `+`.
            if matches!(op, Add | Sub | Mul | Div | Mod) {
                for operand in [lhs.as_ref(), rhs.as_ref()] {
                    let cat = scope.category_of(operand);
                    let bad = cat == Ty::Bool || (cat == Ty::Str && !matches!(op, Add));
                    if bad {
                        push_diag(errors, span, format!("a {cat:?} can't be used with the arithmetic operator `{}`", op.symbol()));
                    }
                }
            }
            if matches!(op, Add | Sub | Mul | Div | Mod)
                && (matches!(lhs.as_ref(), Expr::Tuple(_) | Expr::List(_)) || matches!(rhs.as_ref(), Expr::Tuple(_) | Expr::List(_)))
            {
                push_diag(errors, span, format!("a tuple or list literal can't be used with the arithmetic operator `{}`", op.symbol()));
            }
            if matches!(op, Add | Sub | Mul | Div | Mod) {
                for operand in [lhs.as_ref(), rhs.as_ref()] {
                    if let Some(what) = non_numeric_value(operand, scope) {
                        push_diag(errors, span, format!("{what} can't be used with the arithmetic operator `{}`", op.symbol()));
                    }
                }
            }
            if matches!(op, Add | Sub | Mul | Div | Mod) {
                let l = scope.category_of(lhs);
                let r = scope.category_of(rhs);
                if l != Ty::Unknown && r != Ty::Unknown && l != r {
                    push_diag(errors, span, format!(
                        "type mismatch in arithmetic expression: {:?} vs {:?}",
                        l, r
                    ));
                }
            }
        }
        // Checked by the `Expr::Match` arm, which owns the arm's scope.
        Expr::Block(_) => {}
        Expr::List(items) | Expr::Tuple(items) => {
            for i in items {
                check_expr(i, scope, errors, span);
            }
        }
        Expr::Index { target, index } => {
            check_expr(target, scope, errors, span);
            check_expr(index, scope, errors, span);
            // A Map takes any key, so only a target known to be a List or String
            // pins the index to an Int.
            if matches!(scope.category_of(target), Ty::List | Ty::Str)
                && matches!(scope.category_of(index), Ty::Str | Ty::Bool | Ty::Float | Ty::List)
            {
                push_diag(errors, span, "a list index must be an Int".to_string());
            }
            if matches!(scope.category_of(target), Ty::Int | Ty::Float | Ty::Bool) {
                push_diag(errors, span, format!("cannot index into a {:?}", scope.category_of(target)));
            }
        }
        Expr::Cast { value, ty } => {
            check_expr(value, scope, errors, span);
            if ty.is_indirect() {
                // `Box<...>` says how a *declaration* stores a value; a
                // cast changes what a value is, which indirection never
                // does.
                push_diag(errors, span, format!(
                    "cannot cast to `{ty}` — `Box<...>` is a declaration-level marker, not a target type"
                ));
                return;
            }
            let n = ty.base_name();
            if rust_type_for(ty) == "DynamicValue" && !scope.structs.contains_key(n) && !scope.enums.contains_key(n) {
                push_diag(errors, span, format!("cannot cast to unknown type `{n}`"));
            }
        }
        Expr::Call { callee, args } => {
            for a in args {
                check_expr(a, scope, errors, span);
            }
            if matches!(callee.as_ref(), Expr::Literal(_) | Expr::Tuple(_) | Expr::List(_) | Expr::Binary { .. } | Expr::Unary { .. } | Expr::Cast { .. }) {
                push_diag(errors, span, "this expression is not a function and can't be called".to_string());
            } else if !matches!(callee.as_ref(), Expr::Ident(_)) {
                // `ops[i](x)`, `make(1)(2)`, `s.mk()(3)`: the callee is itself
                // an expression to check, and one of known non-function type
                // (`mk(1)` where `mk` returns `Int`) can't be called.
                check_expr(callee, scope, errors, span);
                forbid_unit_value(callee, scope, errors, span);
                let ty = scope.category_of(callee);
                if ty != Ty::Unknown {
                    push_diag(errors, span, format!("this expression is a {ty:?}, not a function, and can't be called"));
                }
            }
            if let Expr::Ident(name) = callee.as_ref() {
                // `push`/`slice`/`len` called as plain functions (rather
                // than `receiver.method(...)`) route to a struct's own
                // method of the same name when its first argument is a
                // struct that defines one — see
                // `typecheck::struct_type_of`'s doc comment and
                // `Expr::MethodCall`'s arm just below, which this mirrors.
                // A struct with no matching override, or a non-struct first
                // argument (a `List`/`String`, or anything of unknown type),
                // both fall through to the untouched builtin behavior.
                if COLLECTION_FNS.contains(&name.as_str()) {
                    if let Some(struct_name) = args.first().and_then(|a| struct_type_of(a, scope)) {
                        match scope.methods.get(&struct_name).and_then(|m| m.get(name)) {
                            Some((param_types, _)) => {
                                if param_types.len() != args.len() {
                                    push_diag(errors, span, format!(
                                        "call to method `{struct_name}.{name}` has {} argument(s), expected {}",
                                        args.len(),
                                        param_types.len()
                                    ));
                                }
                            }
                            None => {
                                push_diag(errors, span, format!("struct `{struct_name}` has no method `{name}`"));
                            }
                        }
                        return;
                    }
                }
                // A user function named like a CLI builtin (`int`, `args`, ...)
                // shadows it; fall through to the ordinary function checks.
                let shadowed = crate::transpiler::is_cli_builtin(name)
                    && (scope.funcs.contains_key(name) || scope.vars.contains_key(name));
                // `range(a, b)` (and so `a..b`) counts whole numbers.
                if name == "range" && !scope.funcs.contains_key(name) {
                    for a in args {
                        if matches!(scope.category_of(a), Ty::Float | Ty::Str | Ty::Bool) {
                            push_diag(errors, span, format!(
                                "range bounds must be Int, found {:?}", scope.category_of(a)
                            ));
                        }
                    }
                }
                if !shadowed && let Some(want) = crate::transpiler::cli_builtin_arity(name) {
                    if args.len() != want {
                        push_diag(errors, span, format!(
                            "call to builtin `{name}` has {} argument(s), expected {want}",
                            args.len()
                        ));
                    }
                    if name == "http_serve_pool" && args.len() == 3 {
                        if let Expr::Ident(n) = &args[2] {
                            if scope.funcs.get(n).is_some_and(|(ps, _)| ps.len() != 1) {
                                push_diag(errors, span,
                                    "http_serve_pool: the handler must take exactly one parameter (the request)".to_string());
                            }
                        }
                    }
                    return;
                }
                if !shadowed
                    && !scope.funcs.contains_key(name)
                    && !scope.vars.contains_key(name)
                {
                    let want = BUILTIN_ARITY.iter().find(|(n, _)| n == name).map(|(_, a)| *a);
                    let bad = match (name.as_str(), want) {
                        (_, Some(w)) => args.len() != w,
                        ("print", _) => args.is_empty(),
                        ("assert" | "assert_expr", _) => !(1..=2).contains(&args.len()),
                        _ => false,
                    };
                    if bad {
                        let expected = match (name.as_str(), want) {
                            (_, Some(w)) => format!("{w}"),
                            ("print", _) => "at least 1".to_string(),
                            _ => "1 or 2".to_string(),
                        };
                        push_diag(errors, span, format!(
                            "builtin `{name}` takes {expected} argument(s), but {} were given", args.len()
                        ));
                    }
                    check_builtin_arg_kinds(name, args, scope, errors, span);
                    if (name == "assert" || name == "assert_expr") && !scope.funcs.contains_key(name) && !scope.vars.contains_key(name) {
                        if let Some(first) = args.first() {
                            let cat = scope.category_of(first);
                            if matches!(cat, Ty::Int | Ty::Float | Ty::Str | Ty::List)
                                || matches!(first, Expr::Literal(Literal::None) | Expr::Tuple(_))
                                || is_composite_value(first, scope)
                            {
                                push_diag(errors, span, "`assert` expects a Bool condition".to_string());
                            }
                        }
                    }
                }
                if !shadowed && BUILTIN_FNS.contains(&name.as_str()) {
                    return;
                }
                if scope.vars.contains_key(name) {
                    if scope.category_of(callee) != Ty::Unknown {
                        push_diag(errors, span, format!(
                            "cannot call `{name}`: it is a {:?}, not a function", scope.category_of(callee)
                        ));
                    }
                    // Calling a function value held in a variable — arity
                    // isn't statically known here.
                    return;
                }
                match scope.funcs.get(name) {
                    Some((param_types, _)) => {
                        if param_types.len() == args.len() {
                            check_trait_typed_params(name, args, scope, errors, span);
                        }
                        if param_types.len() != args.len() {
                            push_diag(errors, span, format!(
                                "call to `{name}` has {} argument(s), expected {}",
                                args.len(),
                                param_types.len()
                            ));
                        } else if !check_arg_types(
                            &format!("`{name}`"),
                            param_types,
                            &args.iter().collect::<Vec<_>>(),
                            scope,
                            errors,
                            span,
                        ) {
                            if let Some((type_params, raw_param_types, bounds)) = scope.generic_funcs.get(name) {
                                check_bounds(name, raw_param_types, bounds, &args.iter().collect::<Vec<_>>(), scope, errors, span);
                                let positions: Vec<(Option<String>, &Expr)> = raw_param_types
                                    .iter()
                                    .cloned()
                                    .zip(args.iter())
                                    .collect();
                                check_generic_consistency(
                                    type_params,
                                    &positions,
                                    scope,
                                    errors,
                                    span,
                                    &format!("call to `{name}`"),
                                );
                            }
                        }
                    }
                    None => {
                        push_diag(errors, span, format!("call to undefined function `{name}`"));
                    }
                }
            }
        }
        Expr::FieldAccess { target, field } => {
            // Field names aren't tracked through variable types in this
            // coarse checker, so a bad field name here can only be caught
            // at runtime (via `DynamicValue::field`'s panic).
            check_expr(target, scope, errors, span);
            check_field_read(target, field, scope, errors, span);
        }
        Expr::StructInit { name, fields } => {
            for (_, v) in fields {
                check_expr(v, scope, errors, span);
            }
            match scope.structs.get(name) {
                Some(declared) => {
                    let given: Vec<&String> = fields.iter().map(|(n, _)| n).collect();
                    for d in declared {
                        if !given.iter().any(|g| *g == d) {
                            push_diag(errors, span, format!(
                                "struct `{name}` construction is missing field `{d}`"
                            ));
                        }
                    }
                    for g in &given {
                        if !declared.contains(g) {
                            push_diag(errors, span, format!(
                                "struct `{name}` has no field `{g}`"
                            ));
                        }
                    }
                }
                None => {
                    push_diag(errors, span, format!("construction of undefined struct `{name}`"));
                }
            }
            if let Some((_, _, bounds)) = scope.generic_funcs.get(&format!("struct {name}"))
                && let Some((_, declared_fields)) = scope.generic_structs.get(name)
            {
                let (raw_types, vals): (Vec<Option<String>>, Vec<&Expr>) = fields
                    .iter()
                    .filter_map(|(fname, fval)| {
                        declared_fields.iter().find(|(d, _)| d == fname).map(|(_, raw)| (raw.clone(), fval))
                    })
                    .unzip();
                check_bounds(name, &raw_types, bounds, &vals, scope, errors, span);
            }
            if let Some((type_params, declared_fields)) = scope.generic_structs.get(name) {
                let positions: Vec<(Option<String>, &Expr)> = fields
                    .iter()
                    .filter_map(|(fname, fval)| {
                        declared_fields
                            .iter()
                            .find(|(dname, _)| dname == fname)
                            .map(|(_, raw_ty)| (raw_ty.clone(), fval))
                    })
                    .collect();
                check_generic_consistency(
                    type_params,
                    &positions,
                    scope,
                    errors,
                    span,
                    &format!("construction of `{name}`"),
                );
            }
        }
        Expr::MethodCall { receiver, method, args } => {
            check_expr(receiver, scope, errors, span);
            for a in args {
                check_expr(a, scope, errors, span);
            }
            match struct_type_of(receiver, scope) {
                Some(struct_name) => match scope.methods.get(&struct_name).and_then(|m| m.get(method)) {
                    Some((param_types, _)) => {
                        // `self` occupies param_types[0] but isn't a caller-supplied arg.
                        let expected_args = param_types.len().saturating_sub(1);
                        if expected_args != args.len() {
                            push_diag(errors, span, format!(
                                "call to method `{struct_name}.{method}` has {} argument(s), expected {}",
                                args.len(),
                                expected_args
                            ));
                        } else {
                            if let Some((type_params, raw_param_types, bounds)) = scope.generic_funcs.get(&format!("{struct_name}.{method}")) {
                                let raw = raw_param_types.get(1..).unwrap_or(&[]);
                                let argv = args.iter().collect::<Vec<_>>();
                                check_bounds(&format!("{struct_name}.{method}"), raw, bounds, &argv, scope, errors, span);
                                let positions: Vec<(Option<String>, &Expr)> = raw.iter().cloned().zip(args.iter()).collect();
                                check_generic_consistency(type_params, &positions, scope, errors, span, &format!("call to `{struct_name}.{method}`"));
                            }
                            check_arg_types(
                                &format!("method `{struct_name}.{method}`"),
                                param_types.get(1..).unwrap_or(&[]),
                                &args.iter().collect::<Vec<_>>(),
                                scope,
                                errors,
                                span,
                            );
                        }
                    }
                    None => {
                        push_diag(errors, span, format!(
                            "struct `{struct_name}` has no method `{method}`{}",
                            unimplemented_trait_hint(&struct_name, method, scope)
                        ));
                    }
                },
                // The receiver's struct isn't known statically (an element of
                // a list, a parameter naming a trait, ...): the call is
                // dispatched at runtime on the value's struct name, so it is
                // valid as long as some struct defines the method with a
                // matching argument count.
                None => {
                    let recv_ty = scope.category_of(receiver);
                    if recv_ty != Ty::Unknown {
                        push_diag(errors, span, format!(
                            "cannot call method `{method}` on {}: only struct values have methods",
                            a_ty(recv_ty)
                        ));
                        return;
                    }
                    if let Expr::Ident(var) = receiver.as_ref()
                        && let Some(traits) = scope.type_bounds.get(var)
                    {
                        check_bounded_method_call(var, traits, method, args.len(), scope, errors, span);
                    }
                    let candidates: Vec<(&String, usize)> = scope
                        .methods
                        .iter()
                        .filter_map(|(s, m)| m.get(method).map(|(params, _)| (s, params.len().saturating_sub(1))))
                        .collect();
                    if candidates.is_empty() {
                        push_diag(errors, span, format!("no struct defines a method `{method}`"));
                    }
                    for (s, want) in &candidates {
                        if *want != args.len() {
                            push_diag(errors, span, format!(
                                "call to method `{s}.{method}` has {} argument(s), expected {want}", args.len()
                            ));
                        }
                    }
                    let mutates = scope.mutating_methods.values().any(|m| m.contains(method));
                    if mutates && !matches!(receiver.as_ref(), Expr::Ident(_)) {
                        push_diag(errors, span, format!(
                            "`{method}` changes its receiver, so it can only be called through a variable here — \
                             the receiver is a temporary whose change would be lost"
                        ));
                    }
                }
            }
        }
        Expr::Lambda { params, body } => {
            for p in params {
                check_binding_name(p, "a parameter name", errors, span);
            }
            // Unlike a named `fn`'s inner scope (which starts fresh —
            // named functions don't capture), a lambda's body sees the
            // enclosing scope's bindings by value, so `vars` /
            // `var_struct_types` are cloned in rather than left empty.
            let mut inner = Scope::new();
            inner.funcs = scope.funcs.clone();
            inner.tuple_fns = scope.tuple_fns.clone();
            inner.structs = scope.structs.clone();
            inner.methods = scope.methods.clone();
            inner.method_return_structs = scope.method_return_structs.clone();
            inner.method_operand_types = scope.method_operand_types.clone();
            inner.mutating_methods = scope.mutating_methods.clone();
            inner.enums = scope.enums.clone();
            inner.generic_funcs = scope.generic_funcs.clone();
            inner.generic_structs = scope.generic_structs.clone();
            inner.traits = scope.traits.clone();
            inner.trait_impls = scope.trait_impls.clone();
            inner.decls = scope.decls.clone();
            inner.vars = scope.vars.clone();
            inner.var_struct_types = scope.var_struct_types.clone();
            inner.var_enum_types = scope.var_enum_types.clone();
            register_fn_signatures(body, std::rc::Rc::make_mut(&mut inner.funcs));
            register_struct_defs(body, std::rc::Rc::make_mut(&mut inner.structs));
            register_methods(body, std::rc::Rc::make_mut(&mut inner.methods), std::rc::Rc::make_mut(&mut inner.method_return_structs), std::rc::Rc::make_mut(&mut inner.method_operand_types));
            register_enum_defs(body, std::rc::Rc::make_mut(&mut inner.enums));
            register_generic_funcs(body, std::rc::Rc::make_mut(&mut inner.generic_funcs));
            register_generic_structs(body, std::rc::Rc::make_mut(&mut inner.generic_structs));
            register_trait_defs(body, std::rc::Rc::make_mut(&mut inner.traits));
            register_trait_impls(body, std::rc::Rc::make_mut(&mut inner.trait_impls));
            for p in params {
                // A param always shadows any same-named outer binding —
                // dynamically typed, per the parser's ban on lambda type
                // annotations.
                inner.vars.insert(p.clone(), None);
                inner.var_struct_types.remove(p);
                inner.var_enum_types.remove(p);
            }
            check_stmts(body, &mut inner, errors);
        }
        Expr::EnumInit { enum_name, variant, args } => {
            for a in args {
                check_expr(a, scope, errors, span);
            }
            // `Name::Other(args)` is ambiguous at parse time between an
            // enum-variant construction and a qualified reference into an
            // `import ... as Name`-aliased module (see
            // `pipeline::qualify_stmts`, which renames a qualified
            // function to exactly `{enum_name}::{variant}`) — resolved
            // here once both namespaces are known. A real enum always
            // wins on a name clash between an enum and an alias.
            match scope.enums.get(enum_name) {
                Some(variants) => match variants.iter().find(|(v, _)| v == variant) {
                    Some((_, payload)) => {
                        if payload.len() != args.len() {
                            push_diag(errors, span, format!(
                                "construction of `{enum_name}::{variant}` has {} argument(s), expected {}",
                                args.len(),
                                payload.len()
                            ));
                        }
                    }
                    None => {
                        push_diag(errors, span, format!("enum `{enum_name}` has no variant `{variant}`"));
                    }
                },
                None => {
                    let qualified = format!("{enum_name}::{variant}");
                    match scope.funcs.get(&qualified) {
                        Some((param_types, _)) => {
                            if param_types.len() != args.len() {
                                push_diag(errors, span, format!(
                                    "call to `{qualified}` has {} argument(s), expected {}",
                                    args.len(),
                                    param_types.len()
                                ));
                            }
                        }
                        None => {
                            push_diag(errors, span, format!("construction of undefined enum `{enum_name}` (there is no enum or function `{qualified}`; if `{enum_name}` is an import alias, check that the imported file declares `{variant}`)"));
                        }
                    }
                }
            }
        }
        Expr::Match { scrutinee, arms } => {
            check_expr(scrutinee, scope, errors, span);
            if crate::parser::is_try_match(expr) {
                check_try_operand(scrutinee, scope, errors, span);
            }
            let enum_name = enum_type_of(scrutinee, scope);
            let declared_variants = enum_name.as_ref().and_then(|n| scope.enums.get(n));

            // Wildcard/Binding both match unconditionally — either one
            // present makes the match exhaustive regardless of which
            // variants were separately covered.
            let mut covered: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut has_catch_all = false;
            let mut tuple_arity_seen: Option<usize> = None;

            let catch_all_before_arms = has_catch_all;
            for (pattern, body) in arms {
                let (pattern, guard) = match pattern {
                    Pattern::Guarded(inner, g) => (inner.as_ref(), Some(g.as_ref())),
                    p => (p, None),
                };
                let mut pattern_names = Vec::new();
                collect_pattern_names(pattern, &mut pattern_names);
                for n in &pattern_names {
                    check_binding_name(n, "a pattern binding", errors, span);
                }
                check_duplicate_bindings(&pattern_names, errors, span);
                let catch_all_so_far = has_catch_all;
                let mut arm_scope = Scope::new();
                arm_scope.vars = scope.vars.clone();
                arm_scope.var_struct_types = scope.var_struct_types.clone();
                arm_scope.var_enum_types = scope.var_enum_types.clone();
                arm_scope.funcs = scope.funcs.clone();
                arm_scope.structs = scope.structs.clone();
                arm_scope.methods = scope.methods.clone();
                arm_scope.method_return_structs = scope.method_return_structs.clone();
                arm_scope.method_operand_types = scope.method_operand_types.clone();
                arm_scope.mutating_methods = scope.mutating_methods.clone();
                arm_scope.enums = scope.enums.clone();
                arm_scope.generic_funcs = scope.generic_funcs.clone();
                arm_scope.generic_structs = scope.generic_structs.clone();
                arm_scope.traits = scope.traits.clone();
                arm_scope.trait_impls = scope.trait_impls.clone();
                arm_scope.decls = scope.decls.clone();
                arm_scope.loop_depth = scope.loop_depth;

                match pattern {
                    Pattern::Wildcard => has_catch_all = true,
                    Pattern::Binding(name) => {
                        has_catch_all = true;
                        arm_scope.vars.insert(name.clone(), None);
                    }
                    Pattern::Literal(_) => {}
                    Pattern::Tuple(items) => {
                        match tuple_arity_seen {
                            Some(n) if n != items.len() => push_diag(errors, span, format!(
                                "tuple patterns in one match must all have the same size, found {n} and {}",
                                items.len()
                            )),
                            _ => tuple_arity_seen = Some(items.len()),
                        }
                        if let Expr::Tuple(values) = scrutinee.as_ref() {
                            if values.len() != items.len() {
                                push_diag(errors, span, format!(
                                    "tuple pattern has {} element(s) but the matched tuple has {}",
                                    items.len(),
                                    values.len()
                                ));
                            }
                        }
                        bind_pattern(pattern, None, &mut arm_scope, errors, span);
                        if pattern_is_irrefutable(pattern) {
                            has_catch_all = true;
                        }
                    }
                    Pattern::EnumVariant { variant, bindings, enum_name: written } => {
                        // `F::A(..)` against a scrutinee known to be an `E`.
                        if let (Some(w), Some(known)) = (written, enum_name.as_ref()) {
                            if w != known && scope.enums.contains_key(w) {
                                push_diag(errors, span, format!(
                                    "pattern `{w}::{variant}` names enum `{w}`, but the matched value is a `{known}`"
                                ));
                            }
                        }
                        match declared_variants.and_then(|vs| vs.iter().find(|(v, _)| v == variant)) {
                            Some((_, payload)) => {
                                covered.insert(variant.as_str());
                                if payload.len() != bindings.len() {
                                    push_diag(errors, span, format!(
                                        "pattern `{variant}` binds {} name(s), but the variant has {} payload value(s)",
                                        bindings.len(),
                                        payload.len()
                                    ));
                                }
                                for (bname, bty) in bindings.iter().zip(payload.iter()) {
                                    arm_scope.vars.insert(bname.clone(), Some(rust_type_for(bty)));
                                    arm_scope.track_named_type(bname, bty);
                                }
                                for extra in bindings.iter().skip(payload.len()) {
                                    arm_scope.vars.insert(extra.clone(), None);
                                }
                            }
                            None => {
                                // Only a real error when the enum type (and
                                // thus its variant set) is actually known —
                                // an unresolvable scrutinee already can't be
                                // exhaustiveness-checked either (see below).
                                if declared_variants.is_some() {
                                    push_diag(errors, span, format!(
                                        "enum `{}` has no variant `{variant}`",
                                        enum_name.as_deref().unwrap_or("?")
                                    ));
                                }
                                for bname in bindings {
                                    arm_scope.vars.insert(bname.clone(), None);
                                }
                            }
                        }
                    }
                    Pattern::Variant { .. } | Pattern::Struct { .. } => {
                        if let (Pattern::Variant { variant, enum_name: Some(w), .. }, Some(known)) = (pattern, enum_name.as_ref()) {
                            if w != known && scope.enums.contains_key(w) {
                                push_diag(errors, span, format!(
                                    "pattern `{w}::{variant}` names enum `{w}`, but the matched value is a `{known}`"
                                ));
                            }
                        }
                        bind_pattern(pattern, enum_name.as_ref().map(|n| TypeAnn::Name(n.clone())).as_ref(), &mut arm_scope, errors, span);
                    }
                    // Resolved away by `patterns::resolve`; only reachable
                    // after it already reported an error.
                    Pattern::Fields { .. } | Pattern::Guarded(..) => {}
                }

                if let Some(g) = guard {
                    check_expr(g, &arm_scope, errors, span);
                    if matches!(arm_scope.category_of(g), Ty::Int | Ty::Float | Ty::Str | Ty::List) {
                        push_diag(errors, span, "a `match` guard (`pattern if cond => ...`) must be a Bool".to_string());
                    }
                    // A guard can fail, so this arm covers nothing for sure.
                    has_catch_all = catch_all_so_far;
                }

                match body {
                    Expr::Block(stmts) => check_stmts(stmts, &mut arm_scope, errors),
                    _ => check_expr(body, &arm_scope, errors, span),
                }
            }
            let _ = catch_all_before_arms;

            let arm_pats: Vec<&Pattern> = arms.iter().map(|(p, _)| p).collect();
            for (i, why) in crate::patterns::unreachable_arms(&arm_pats) {
                push_diag(errors, span, format!("match arm {} is unreachable: it {why}", i + 1));
            }

            // A tuple scrutinee whose every element is a known enum or a Bool:
            // the combinations must be covered, too.
            if enum_name.is_none() {
                if let Expr::Tuple(items) = scrutinee.as_ref() {
                    let columns: Option<Vec<TypeAnn>> = items
                        .iter()
                        .map(|item| match enum_type_of(item, scope) {
                            Some(e) => Some(TypeAnn::Name(e)),
                            None if scope.category_of(item) == Ty::Bool => Some(TypeAnn::Name("Bool".to_string())),
                            None => None,
                        })
                        .collect();
                    if let Some(columns) = columns.filter(|c| !c.is_empty()) {
                        let missing = crate::patterns::uncovered_tuple_cases(&scope.enums, columns, &arm_pats);
                        if !missing.is_empty() {
                            push_diag(errors, span, format!(
                                "match on a tuple is not exhaustive — not covered: {}\nhelp: add arms for these cases, or a `_ => ...` arm",
                                missing.join(", ")
                            ));
                        }
                    }
                }
            }

            // Skip exhaustiveness entirely when the scrutinee's enum type
            // isn't statically known — consistent with every other checker
            // in this module never flagging an `Unknown`-typed value.
            if let (Some(name), Some(variants)) = (&enum_name, declared_variants) {
                let top_level_only = arms.iter().all(|(p, _)| matches!(p, Pattern::EnumVariant { .. } | Pattern::Wildcard | Pattern::Binding(_)));
                let missing_cases = crate::patterns::uncovered_cases(&scope.enums, name, &arm_pats);
                if !missing_cases.is_empty() {
                    if top_level_only {
                        let covered: std::collections::HashSet<&str> = arms
                            .iter()
                            .filter_map(|(p, _)| if let Pattern::EnumVariant { variant, .. } = p { Some(variant.as_str()) } else { None })
                            .collect();
                        let missing: Vec<&str> = variants.iter().map(|(v, _)| v.as_str()).filter(|v| !covered.contains(v)).collect();
                        let suggestions: Vec<String> = missing.iter().map(|v| format!("  {name}::{v}(...) => ...")).collect();
                        push_diag(errors, span, format!(
                            "match on `{name}` is not exhaustive — missing variant(s): {}\nhelp: add arms for: {}",
                            missing.join(", "),
                            suggestions.join("\n")
                        ));
                    } else {
                        push_diag(errors, span, format!(
                            "match on `{name}` is not exhaustive — not covered: {}\nhelp: add arms for these cases, or a `_ => ...` arm",
                            missing_cases.join(", ")
                        ));
                    }
                }
            }
        }
    }
}

/// The enum type of `expr`, when statically known — mirrors
/// `struct_type_of`; used to resolve a `Match`'s exhaustiveness against the
/// scrutinee's declared variants.
fn enum_type_of(expr: &Expr, scope: &Scope) -> Option<String> {
    match expr {
        Expr::Ident(name) => scope.var_enum_types.get(name).cloned(),
        // A call to a function declared `-> SomeEnum`, or a field declared so.
        Expr::Call { .. } | Expr::FieldAccess { .. } => {
            let ty = declared_type_of(expr, scope)?;
            scope.enums.contains_key(ty.base_name()).then(|| ty.base_name().to_string())
        }
        // Only when `enum_name` is a real enum — see `Expr::EnumInit`'s
        // check_expr arm, which resolves the same node as a qualified
        // function call when it isn't.
        Expr::EnumInit { enum_name, .. } if scope.enums.contains_key(enum_name) => {
            Some(enum_name.clone())
        }
        _ => None,
    }
}

/// The declared type of a call to a top-level function (its return type) or
/// of a field read off a value of known struct type (the field's type) —
/// `None` for anything else, a generic result (`-> T`), or an unannotated
/// declaration.
fn declared_type_of(expr: &Expr, scope: &Scope) -> Option<TypeAnn> {
    match expr {
        Expr::Call { callee, .. } => {
            let Expr::Ident(name) = callee.as_ref() else { return None };
            if scope.vars.contains_key(name) || scope.generic_funcs.contains_key(name) {
                return None;
            }
            scope.decls.fn_sigs.get(name)?.1.clone()
        }
        Expr::FieldAccess { target, field } => {
            let st = struct_type_of(target, scope)?;
            if scope.generic_structs.contains_key(&st) {
                return None;
            }
            scope.decls.struct_fields.get(&st)?.get(field).cloned()
        }
        _ => None,
    }
}

/// The struct type of `expr`, when statically known — used to resolve which
/// `impl` block a `MethodCall`'s receiver belongs to. Anything not covered
/// here (a field access, another method call, ...) is a documented v1
/// limitation rather than an oversight — see `Expr::MethodCall`'s typecheck
/// arm, which hard-errors on `None`.
fn struct_type_of(expr: &Expr, scope: &Scope) -> Option<String> {
    match expr {
        Expr::Ident(name) => scope.var_struct_types.get(name).cloned(),
        Expr::StructInit { name, .. } => Some(name.clone()),
        // A call to a function declared `-> SomeStruct`, or a field declared so.
        Expr::Call { .. } | Expr::FieldAccess { .. } => {
            let ty = declared_type_of(expr, scope)?;
            scope.structs.contains_key(ty.base_name()).then(|| ty.base_name().to_string())
        }
        // A method whose declared return type names a struct: that's what
        // makes `a.scaled(2).x` and a chain of overloaded operators
        // (`a + b + c`, which nests one `__add__` inside another) resolve.
        Expr::MethodCall { receiver, method, .. } => {
            method_return_struct(receiver, method, scope)
        }
        Expr::Binary { lhs, op, .. } => {
            method_return_struct(lhs, op.operator_method()?, scope)
        }
        Expr::Unary { expr, op } => method_return_struct(expr, op.operator_method()?, scope),
        _ => None,
    }
}

/// The struct type `receiver.method(...)` evaluates to, when `receiver`'s
/// own struct type is known and that method declares a struct return type.
fn method_return_struct(receiver: &Expr, method: &str, scope: &Scope) -> Option<String> {
    let recv_struct = struct_type_of(receiver, scope)?;
    let returned = scope.method_return_structs.get(&recv_struct)?.get(method)?;
    scope.structs.contains_key(returned).then(|| returned.clone())
}

/// Checks one use of an overloadable operator whose left operand is a
/// struct: the struct has to define the operator's method (dispatch is on
/// the left operand alone), and the right operand has to fit its declared
/// parameter type. The method's own declaration is checked where it's
/// defined — see `check_operator_method_arity`.
fn check_operator_overload(
    struct_name: &str,
    method: &str,
    symbol: &str,
    args: &[&Expr],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    let Some((param_types, _)) = scope.methods.get(struct_name).and_then(|m| m.get(method)) else {
        let params = if args.is_empty() { "self" } else { "self, other" };
        push_diag(errors, span, format!(
            "struct `{struct_name}` does not define operator `{symbol}` — give it a \
             `fn {method}({params})` method in an `impl {struct_name}` block"
        ));
        return;
    };
    // `self` occupies param_types[0] but isn't an operand.
    if param_types.len() != args.len() + 1 {
        return; // already reported at the declaration
    }
    check_arg_types(
        &format!("operator `{symbol}` (method `{struct_name}.{method}`)"),
        param_types.get(1..).unwrap_or(&[]),
        args,
        scope,
        errors,
        span,
    );
    // A struct-typed operand collapses to `DynamicValue` in
    // `param_types`, so `check_arg_types` can't see a mismatch like
    // `a + 1` against `__add__(self, other: V)`. Consult the raw operand
    // annotation instead: only when the programmer wrote a struct name
    // there (the homogeneous-overload shape) do we flag an argument that
    // definitely isn't one — a literal or a variable with a known
    // primitive category. A scalar overload like `__mul__(self, k: Int)`
    // expects a primitive, so `a * 3` passes. Unknown-typed args pass, as
    // the checker is dynamic-by-default.
    // The reverse: a primitive-typed operand (`__mul__(self, k: Int)`) given a struct.
    if let (Some(param), [arg]) = (param_types.get(1), args) {
        let want = category_from_type_name(param);
        if want != Ty::Unknown {
            if let Some(got) = struct_type_of(arg, scope) {
                push_diag(errors, span, format!(
                    "operator `{symbol}` on `{struct_name}` expects {} operand but was given a `{got}`",
                    a_ty(want)
                ));
            }
        }
    }
    if scope.structs.contains_key(struct_name) && !args.is_empty() {
        let declared_operand = scope
            .method_operand_types
            .get(struct_name)
            .and_then(|m| m.get(method))
            .and_then(|raw| raw.as_deref());
        if let Some(declared) = declared_operand
            && scope.structs.contains_key(declared)
        {
            let arg_struct = struct_type_of(args[0], scope);
            let arg_cat = scope.category_of(args[0]);
            let definitely_not_struct = arg_struct.is_none()
                && matches!(arg_cat, Ty::Int | Ty::Float | Ty::Str | Ty::Bool | Ty::List);
            let wrong_struct = arg_struct.as_deref().is_some_and(|got| got != declared);
            if wrong_struct {
                push_diag(errors, span, format!(
                    "operator `{symbol}` on `{struct_name}` expects a `{declared}` operand but \
                     was given a `{}` — dispatch won't convert between structs",
                    arg_struct.as_deref().unwrap_or("?")
                ));
            } else if definitely_not_struct {
                push_diag(errors, span, format!(
                    "operator `{symbol}` on `{struct_name}` expects a `{declared}` operand but \
                     was given a {arg_cat:?} value — write the operand as a `{declared}` or call \
                     `{struct_name}.{method}` with an explicit conversion"
                ));
            }
        }
    }
}

/// An operator method's declaration has a fixed shape: `__add__` and
/// friends take `self` plus one operand, `__neg__` takes only `self` (see
/// `ast::OPERATOR_METHODS`). Dispatch has nowhere to put extra operands, so
/// a wrong count is an error at the declaration rather than at every use.
fn check_operator_method_arity(
    struct_name: &str,
    fd: &crate::ast::FunctionDef,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) {
    let Some((_, want)) = crate::ast::OPERATOR_METHODS
        .iter()
        .find(|(name, _)| *name == fd.name)
    else {
        return;
    };
    if matches!(fd.name.as_str(), "__eq__" | "__lt__") && fd.params.len() == *want {
        // Comparison methods are consulted by `==` / `<` on any two values of
        // the struct, so they must answer a Bool, never change the receiver,
        // and accept another value of the same struct.
        let returns_bool = matches!(&fd.return_type, Some(TypeAnn::Name(n)) if n == "Bool");
        if !returns_bool {
            push_diag(errors, span, format!(
                "comparison method `{struct_name}.{}` must be declared `-> Bool`", fd.name
            ));
        }
        if !crate::transpiler::mutating_methods_of(&[fd]).is_empty() {
            push_diag(errors, span, format!(
                "comparison method `{struct_name}.{}` can't change `self` — comparing must not mutate", fd.name
            ));
        }
        if let Some((pname, Some(ann))) = fd.params.get(1)
            && ann.base_name() != struct_name
        {
            push_diag(errors, span, format!(
                "comparison method `{struct_name}.{}` compares two `{struct_name}` values, so \
                 parameter `{pname}` must be `{struct_name}` (or unannotated), not `{}`",
                fd.name, ann.base_name()
            ));
        }
    }
    if fd.params.len() != *want {
        push_diag(errors, span, format!(
            "operator method `{struct_name}.{}` must take exactly {want} parameter(s) \
             ({}), but takes {}",
            fd.name,
            if *want == 1 { "`self`" } else { "`self` and the right-hand operand" },
            fd.params.len()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn check_source(source: &str) -> Vec<String> {
        check_source_diags(source).into_iter().map(|d| d.message).collect()
    }

    fn check_source_diags(source: &str) -> Vec<Diagnostic> {
        let tokens = tokenize(source).expect("lex");
        let program = Parser::new(&tokens).parse_program().expect("parse");
        check(&program)
    }

    /// Unlike `check_source`, parses with real source positions (mirroring
    /// `pipeline::parse_source`) so diagnostics carry a `Span`.
    fn check_source_with_spans(source: &str) -> Vec<Diagnostic> {
        let spans = crate::lexer::tokenize_with_spans(source).expect("lex");
        let tokens: Vec<_> = spans.iter().map(|(t, ..)| t.clone()).collect();
        let positions: Vec<(usize, usize)> = spans.iter().map(|(_, l, c)| (*l, *c)).collect();
        let program = Parser::new_with_positions(&tokens, &positions)
            .parse_program()
            .expect("parse");
        check(&program)
    }

    #[test]
    fn arithmetic_keeps_its_category_through_negation_and_nesting() {
        for src in [
            "fn main() { print(-7.5 + 2) }",
            "fn main() { print((1 + 2) + \"a\") }",
            "fn main() { print(-1.5 * 2) }",
            "fn main() { let a: Int = 1\n print(-a + 2.5) }",
        ] {
            let errors = check_source(src);
            assert!(
                errors.iter().any(|e| e.contains("type mismatch in arithmetic")),
                "`{src}` should be rejected, got {errors:?}"
            );
        }
        for src in [
            "fn main() { print(-7.5 + 2.0) }",
            "fn main() { print((1 + 2) * -3) }",
            "fn main() { print((\"a\" + \"b\") + \"c\") }",
        ] {
            let errors = check_source(src);
            assert!(errors.is_empty(), "`{src}` should be accepted, got {errors:?}");
        }
    }

    #[test]
    fn compound_assignment_desugars_and_is_checked_like_plain_assignment() {
        let ok = check_source("fn main() { let a: Int = 1\n a += 2\n a *= 3 + 4 }");
        assert!(ok.is_empty(), "unexpected errors: {ok:?}");
        let bad = check_source("fn main() { let a: Int = 1\n a += 2.5 }");
        assert!(bad.iter().any(|e| e.contains("type mismatch in arithmetic")), "got {bad:?}");
        let undeclared = check_source("fn main() { z += 1 }");
        assert!(undeclared.iter().any(|e| e.contains("undeclared variable `z`")), "got {undeclared:?}");
        let field = check_source("struct P { x: Int } fn main() { let p = P(x: 1)\n p.x -= 1 }");
        assert!(field.is_empty(), "unexpected errors: {field:?}");
    }

    #[test]
    fn unannotated_variables_get_an_inferred_category() {
        for src in [
            "fn main() { let x = -2.5\n print(x % 2) }",
            "fn main() { let a = 1\n let b = 2.0\n print(a + b) }",
            "fn main() { let s = \"x\"\n print(s + 1) }",
            "fn main() { let a = 1\n a = a + 1\n print(a + 0.5) }",
        ] {
            let errors = check_source(src);
            assert!(errors.iter().any(|e| e.contains("type mismatch in arithmetic")), "`{src}` got {errors:?}");
        }
        // A variable that changes type anywhere stays dynamic.
        for src in [
            "fn main() { let x = 1\n x = \"a\"\n print(x + \"b\") }",
            "fn f() { return \"z\" } fn main() { let x = 1\n x = f()\n print(x + \"b\") }",
            "fn main() { let x = 1\n let x = \"a\"\n print(x + \"b\") }",
            "fn main() { let x = 1\n for x in [1.5] { print(x + 0.5) } }",
            "fn g(x) { return x + 0.5 } fn main() { let x = 1\n print(g(2.5)) }",
        ] {
            let errors = check_source(src);
            assert!(errors.is_empty(), "`{src}` should be accepted, got {errors:?}");
        }
    }

    #[test]
    fn non_integer_indexes_are_rejected_on_reads_too() {
        for src in [
            "fn main() { let xs = [1, 2]\n print(xs[1 && 2]) }",
            "fn main() { let xs = [1, 2]\n print(xs[len(xs) || 2]) }",
            "fn main() { let xs = [1, 2]\n print(xs[\"a\"]) }",
            "fn main() { let xs = [1, 2]\n print(xs[1.5]) }",
        ] {
            let errors = check_source(src);
            assert!(errors.iter().any(|e| e.contains("index must be an Int")), "`{src}` got {errors:?}");
        }
        assert!(check_source("fn main() { let xs = [1, 2]\n print(xs[len(xs) - 1]) }").is_empty());
    }

    #[test]
    fn index_and_nested_assignment_are_checked() {
        let ok = check_source(
            "struct P { x: Int } struct O { p: P, v: List } \
             fn main() { let g = [[0]]\n g[0][0] = 1\n g[0][0] += 2\n \
             let t: List = [[0]]\n t[0][0] = 1\n t[0] = [2]\n \
             let o = O(p: P(x: 1), v: [1])\n o.p.x = 2\n o.v[0] = 3 }",
        );
        assert!(ok.is_empty(), "unexpected errors: {ok:?}");
        for (src, want) in [
            ("fn main() { zs[0] = 1 }", "undeclared variable `zs`"),
            ("fn main() { let n: Int = 1\n n[0] = 2 }", "annotated `i64`"),
            ("fn main() { let xs: List = [1]\n xs.f[0] = 2 }", "which has no fields"),
            ("fn main() { let xs = [1]\n xs[\"a\"] = 2 }", "index must be an Int"),
            ("fn g() { return [1] } fn main() { g()[0] = 1 }", "cannot assign to an element here"),
            ("fn p() { print(1) } fn main() { let xs = [1]\n xs[0] = p() }", "no value"),
        ] {
            let errors = check_source(src);
            assert!(errors.iter().any(|e| e.contains(want)), "`{src}`: wanted `{want}`, got {errors:?}");
        }
    }

    #[test]
    fn compound_assignment_rejects_index_and_call_targets() {
        for src in ["fn f() { return 0 } fn main() { let xs = [1]\n xs[f()] += 1 }", "fn f() { return 1 } fn main() { f().x += 1 }"] {
            let tokens = tokenize(src).expect("lex");
            let err = Parser::new(&tokens).parse_program().expect_err(src);
            assert!(err.contains("compound assignment"), "got {err}");
        }
    }

    #[test]
    fn valid_program_has_no_errors() {
        let errors = check_source("fn add(a: i32, b: i32) -> i32 { return a + b } let y = add(1, 2)");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_dynamic_program_has_no_errors() {
        let errors = check_source("let x = 5\nlet y = x\nprint(y)");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_annotated_let_type_mismatch() {
        let errors = check_source(r#"let x: i32 = "hello""#);
        assert!(errors.iter().any(|e| e.contains("type mismatch")));
    }

    #[test]
    fn catches_call_to_undefined_function() {
        let errors = check_source("mystery(1, 2)");
        assert!(errors.iter().any(|e| e.contains("undefined function")));
    }

    #[test]
    fn catches_call_arity_mismatch() {
        let errors = check_source("fn add(a: i32, b: i32) -> i32 { return a + b } add(1)");
        assert!(errors.iter().any(|e| e.contains("argument")));
    }

    #[test]
    fn catches_assignment_to_undeclared_variable() {
        let errors = check_source("x = 5");
        assert!(errors.iter().any(|e| e.contains("undeclared variable")));
    }

    #[test]
    fn catches_arithmetic_type_mismatch() {
        let errors = check_source(r#"let x: i32 = 1
let y: String = "a"
let z = x + y"#);
        assert!(errors.iter().any(|e| e.contains("arithmetic")));
    }

    #[test]
    fn catches_break_outside_loop() {
        let errors = check_source("break");
        assert!(errors.iter().any(|e| e.contains("break")));
    }

    #[test]
    fn catches_continue_outside_loop() {
        let errors = check_source("if true { continue }");
        assert!(errors.iter().any(|e| e.contains("continue")));
    }

    #[test]
    fn break_inside_loop_is_fine() {
        let errors = check_source("while true { break }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn break_inside_for_loop_is_fine() {
        let errors = check_source("let xs = [1, 2]\nfor x in xs { continue }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn print_and_assert_are_not_undefined() {
        let errors = check_source(r#"print("hi", 1)
assert(true, "ok")"#);
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_struct_construction_has_no_errors() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1, y: 2)\nprint(p.x)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_construction_of_undefined_struct() {
        let errors = check_source("let p = Point(x: 1, y: 2)");
        assert!(errors.iter().any(|e| e.contains("undefined struct")));
    }

    #[test]
    fn catches_missing_field_in_struct_construction() {
        let errors = check_source("struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1)");
        assert!(errors.iter().any(|e| e.contains("missing field")));
    }

    #[test]
    fn catches_unknown_field_in_struct_construction() {
        let errors =
            check_source("struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1, y: 2, z: 3)");
        assert!(errors.iter().any(|e| e.contains("no field")));
    }

    #[test]
    fn valid_method_call_has_no_errors() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.dist())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_method_call_with_args_has_no_errors() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn add(self, dx: Int) -> Int {\n        return self.x + dx\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.add(3))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_call_to_undefined_method() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.nope())",
        );
        assert!(errors.iter().any(|e| e.contains("no method")));
    }

    #[test]
    fn catches_method_call_arity_mismatch() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn add(self, dx: Int) -> Int {\n        return self.x + dx\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.add(1, 2))",
        );
        assert!(errors.iter().any(|e| e.contains("argument")));
    }

    #[test]
    fn method_call_on_unknown_receiver_is_dispatched_at_runtime() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             fn make() {\n    return Point(x: 1, y: 2)\n}\n\
             let p = make()\nprint(p.dist())",
        );
        assert!(errors.is_empty(), "{errors:?}");
        let errors = check_source("let p = 1\nprint(p.nobody())");
        assert!(errors.iter().any(|e| e.contains("cannot call method `nobody` on an Int")), "{errors:?}");
        let errors = check_source("fn mk() {\n    return 1\n}\nlet p = mk()\nprint(p.nobody())");
        assert!(errors.iter().any(|e| e.contains("no struct defines a method `nobody`")), "{errors:?}");
    }

    #[test]
    fn method_can_call_sibling_method_on_self() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn x_val(self) -> Int {\n        return self.x\n    }\n\
             fn dist(self) -> Int {\n        return self.x_val()\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.dist())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_body_has_no_errors_for_valid_code() {
        let errors = check_source("let y = 10\nlet f = fn(x) {\n    return x + y\n}\nprint(f(5))");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_param_shadows_outer_variable() {
        // Inside the lambda, `y` refers to the param (an Int), not the
        // outer String — no arithmetic type-mismatch should be reported.
        let errors = check_source(
            "let y = \"hello\"\nlet f = fn(y) {\n    return y + 1\n}\nprint(f(5))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_body_still_typechecks_undefined_calls() {
        let errors = check_source("let f = fn(x) {\n    return mystery(x)\n}");
        assert!(errors.iter().any(|e| e.contains("undefined function")));
    }

    #[test]
    fn lambda_can_read_captured_variable_without_error() {
        let errors = check_source(
            "let count = 5\nlet f = fn() {\n    return count\n}\nprint(f())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn assignment_to_captured_variable_inside_lambda_is_allowed() {
        // A stateful closure — see `transpiler::emit_lambda`'s
        // `Rc<RefCell<_>>` handling for a mutated capture.
        let errors = check_source(
            "let count = 0\nlet inc = fn() {\n    count = count + 1\n    return count\n}\nprint(inc())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_local_let_reassignment_is_not_a_captured_mutation_error() {
        // `n` is declared fresh inside the lambda (shadowing nothing) — its
        // later reassignment is the ordinary reassign-via-`let` idiom, not
        // a mutation of anything captured.
        let errors = check_source(
            "let f = fn() {\n    let n = 0\n    n = n + 1\n    return n\n}\nprint(f())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_can_call_struct_method_on_captured_receiver() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x + self.y\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nlet f = fn() {\n    return p.dist()\n}\nprint(f())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_enum_construction_has_no_errors() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet p = Shape::Point()",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_construction_of_undefined_enum() {
        let errors = check_source("let x = Bogus::Foo(1)");
        assert!(errors.iter().any(|e| e.contains("undefined enum")));
    }

    #[test]
    fn catches_construction_of_undefined_variant() {
        let errors = check_source("enum Shape {\n    Circle(Int)\n}\nlet x = Shape::Square(1)");
        assert!(errors.iter().any(|e| e.contains("no variant")));
    }

    #[test]
    fn catches_enum_construction_arity_mismatch() {
        let errors = check_source("enum Shape {\n    Circle(Int)\n}\nlet x = Shape::Circle(1, 2)");
        assert!(errors.iter().any(|e| e.contains("argument")));
    }

    #[test]
    fn exhaustive_match_has_no_errors() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r) => r,\n    Point() => 0\n}\nprint(a)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_non_exhaustive_match() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r) => r\n}\nprint(a)",
        );
        assert!(errors.iter().any(|e| e.contains("not exhaustive")));
    }

    #[test]
    fn wildcard_pattern_satisfies_exhaustiveness() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r) => r,\n    _ => 0\n}\nprint(a)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn binding_pattern_satisfies_exhaustiveness_and_binds_whole_value() {
        let errors = check_source("let a = match 5 {\n    0 => \"zero\",\n    x => \"many\"\n}\nprint(a)");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_match_on_undeclared_variant_name() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int)\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Square(r) => r\n}\nprint(a)",
        );
        assert!(errors.iter().any(|e| e.contains("no variant")));
    }

    #[test]
    fn catches_variant_pattern_binding_arity_mismatch() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int)\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r, extra) => r\n}\nprint(a)",
        );
        assert!(errors.iter().any(|e| e.contains("payload value")));
    }

    #[test]
    fn match_on_unknown_typed_scrutinee_skips_exhaustiveness() {
        // `n` here is an untyped function param — its enum type (if any)
        // isn't statically known, so a non-exhaustive-looking match is not
        // flagged, consistent with every other `Unknown`-typed check.
        let errors = check_source(
            "fn describe(n) {\n    return match n {\n        0 => \"zero\",\n        x => \"many\"\n    }\n}",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn collection_builtin_called_as_function_dispatches_to_struct_method() {
        let errors = check_source(
            "struct Stack {\n    items: List\n}\n\
             impl Stack {\n    fn push(self, v: Int) -> Int {\n        return len(self.items) + v\n    }\n}\n\
             let s = Stack(items: [1, 2])\nprint(push(s, 3))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn collection_builtin_on_struct_without_override_is_undefined_method() {
        let errors = check_source(
            "struct Stack {\n    items: List\n}\n\
             let s = Stack(items: [1, 2])\nprint(push(s, 3))",
        );
        assert!(errors.iter().any(|e| e.contains("no method")));
    }

    #[test]
    fn collection_builtin_on_plain_list_is_unaffected() {
        let errors = check_source("let xs = [1, 2]\nprint(push(xs, 3))");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn map_builtins_have_no_errors() {
        let errors = check_source(
            "let m = map_set(map_new(), \"a\", 1)\n\
             print(map_get(m, \"a\"))\nprint(map_has(m, \"a\"))\n\
             print(map_remove(m, \"a\"))\nprint(map_keys(m))\nprint(map_values(m))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn math_builtins_have_no_errors() {
        let errors = check_source(
            "print(abs(-5))\nprint(min(1, 2))\nprint(max(1, 2))\n\
             print(sqrt(4))\nprint(pow(2, 3))\nprint(floor(1.5))\n\
             print(ceil(1.5))\nprint(round(1.5))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn string_builtins_have_no_errors() {
        let errors = check_source(
            "print(upper(\"a\"))\nprint(lower(\"A\"))\nprint(trim(\" a \"))\n\
             print(split(\"a,b\", \",\"))\nprint(join([\"a\", \"b\"], \",\"))\n\
             print(contains(\"ab\", \"a\"))\nprint(starts_with(\"ab\", \"a\"))\n\
             print(ends_with(\"ab\", \"b\"))\nprint(replace(\"ab\", \"a\", \"x\"))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn result_construction_and_match_has_no_errors() {
        let errors = check_source(
            "let r = Result::Ok(5)\n\
             let a = match r {\n    Result::Ok(v) => v,\n    Result::Err(e) => 0\n}\nprint(a)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn result_match_is_exhaustive_with_just_ok_and_err() {
        // Result is pre-registered like any other enum, so its
        // exhaustiveness check applies the same way.
        let errors = check_source("let r = Result::Ok(5)\nlet a = match r {\n    Result::Ok(v) => v\n}\nprint(a)");
        assert!(errors.iter().any(|e| e.contains("not exhaustive")));
    }

    #[test]
    fn fallible_builtins_have_no_errors() {
        let errors = check_source(
            "let r1 = parse_int(\"5\")\nprint(is_ok(r1))\nprint(unwrap(r1))\nprint(unwrap_or(r1, 0))\n\
             let r2 = parse_float(\"5.0\")\nprint(is_err(r2))\n\
             let r3 = checked_div(1, 0)\nprint(r3)\n\
             let m = map_new()\nlet r4 = map_try_get(m, \"x\")\nprint(r4)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn generic_function_call_with_consistent_types_has_no_errors() {
        let errors = check_source(
            "fn identity<T>(x: T) -> T {\n    return x\n}\n\
             print(identity(5))\nprint(identity(\"hi\"))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn generic_function_call_with_same_type_param_twice_is_consistent() {
        let errors = check_source(
            "fn pair_first<T>(a: T, b: T) -> T {\n    return a\n}\nprint(pair_first(1, 2))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_inconsistent_generic_function_call() {
        let errors = check_source(
            "fn pair_first<T>(a: T, b: T) -> T {\n    return a\n}\nprint(pair_first(1, \"two\"))",
        );
        assert!(errors.iter().any(|e| e.contains("type parameter") && e.contains("resolves to both")));
    }

    #[test]
    fn generic_struct_construction_with_consistent_types_has_no_errors() {
        let errors = check_source(
            "struct Pair {\n    a: Int,\n    b: Int\n}\nstruct Box<T> {\n    value: T\n}\n\
             let b = Box(value: 42)\nprint(b.value)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_inconsistent_generic_struct_construction() {
        let errors = check_source(
            "struct Pair<T> {\n    a: T,\n    b: T\n}\nlet p = Pair(a: 1, b: \"two\")\nprint(p.a)",
        );
        assert!(errors.iter().any(|e| e.contains("type parameter") && e.contains("resolves to both")));
    }

    #[test]
    fn generic_function_with_unknown_typed_arg_is_not_flagged() {
        // `x` here is an untyped param — its category is Unknown, which
        // never conflicts with anything, consistent with every other check
        // in this module.
        let errors = check_source(
            "fn pair_first<T>(a: T, b: T) -> T {\n    return a\n}\n\
             fn wrapper(x) {\n    return pair_first(x, 5)\n}",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_unresolved_import() {
        // `check_source` parses without any file context — an `import`
        // reaching typecheck unresolved means it couldn't be spliced in.
        let errors = check_source(r#"import "utils.ox""#);
        assert!(errors.iter().any(|e| e.contains("file-based compilation")));
    }

    #[test]
    fn untyped_function_used_as_value_has_no_errors() {
        let errors = check_source("fn inc(x) {\n    return x + 1\n}\nlet f = inc\nprint(f(5))");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_typed_function_used_as_value() {
        let errors = check_source(
            "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\nlet f = add",
        );
        assert!(errors.iter().any(|e| e.contains("cannot be used as a value")));
    }

    #[test]
    fn calling_a_function_value_is_not_flagged_as_undefined_or_wrong_arity() {
        let errors = check_source(
            "fn inc(x) {\n    return x + 1\n}\nfn apply(f, x) {\n    return f(x)\n}\nprint(apply(inc, 5))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn diagnostic_without_position_info_has_no_span() {
        let errors = check_source_diags("x = 5");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].span, None);
        assert!(!errors[0].to_string().contains("at line"));
    }

    #[test]
    fn diagnostic_with_position_info_has_span_on_the_offending_line() {
        let errors = check_source_with_spans("y = 1\nmystery(1)");
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].span, Some(Span { line: 1, col: 1, file: 0 }));
        assert_eq!(errors[1].span, Some(Span { line: 2, col: 1, file: 0 }));
        assert!(errors[0].to_string().contains("at line 1, col 1"));
    }

    #[test]
    fn arity_error_reports_the_call_statements_span() {
        let errors = check_source_with_spans(
            "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\nadd(1)",
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].span, Some(Span { line: 4, col: 1, file: 0 }));
    }
    #[test]
    fn trait_impl_satisfying_its_trait_has_no_errors() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float }\n             struct Sq { s: Float }\n             impl Shape for Sq { fn area(self) -> Float { return self.s * self.s } }\n             fn main() { let q = Sq(s: 2.0) print(q.area()) }",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_missing_trait_method() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float fn name(self) -> String }\n             struct Sq { s: Float }\n             impl Shape for Sq { fn area(self) -> Float { return self.s } }",
        );
        assert!(errors.iter().any(|e| e.contains("does not implement method `name`")), "{errors:?}");
    }

    #[test]
    fn catches_trait_method_signature_mismatch() {
        let errors = check_source(
            "trait Shape { fn scaled(self, k: Float) -> Float }\n             struct Sq { s: Float }\n             impl Shape for Sq { fn scaled(self) -> Float { return self.s } }",
        );
        assert!(errors.iter().any(|e| e.contains("signature")), "{errors:?}");
    }

    #[test]
    fn catches_trait_method_without_self() {
        let errors = check_source("trait Shape { fn area(w: Float) -> Float }");
        assert!(errors.iter().any(|e| e.contains("must take `self`")), "{errors:?}");
    }

    #[test]
    fn catches_duplicate_method_across_impl_blocks() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float }\n             struct Sq { s: Float }\n             impl Sq { fn area(self) -> Float { return self.s } }\n             impl Shape for Sq { fn area(self) -> Float { return self.s } }",
        );
        assert!(errors.iter().any(|e| e.contains("duplicate definition of method `Sq.area`")), "{errors:?}");
    }

    #[test]
    fn unknown_method_names_the_trait_that_declares_it() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float }\n             struct Sq { s: Float }\n             fn main() { let q = Sq(s: 1.0) print(q.area()) }",
        );
        assert!(errors.iter().any(|e| e.contains("trait `Shape` declares `area`")), "{errors:?}");
    }

    #[test]
    fn catches_self_recursive_struct_without_indirection() {
        let errors = check_source("struct Node { val: Int, next: Node }");
        assert!(
            errors.iter().any(|e| e.contains("`Node` is infinitely recursive: Node -> Node")),
            "{errors:?}"
        );
    }

    #[test]
    fn catches_mutually_recursive_structs_without_indirection() {
        let errors = check_source("struct A { b: B }\nstruct B { a: A }");
        assert_eq!(
            errors.iter().filter(|e| e.contains("infinitely recursive")).count(),
            1,
            "a cycle should be reported once: {errors:?}"
        );
        assert!(errors.iter().any(|e| e.contains("A -> B -> A")), "{errors:?}");
    }

    #[test]
    fn boxed_self_reference_is_accepted() {
        let errors = check_source("struct Node { val: Int, next: Box<Node> }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn boxing_one_edge_breaks_a_mutual_cycle() {
        let errors = check_source("struct A { b: Box<B> }\nstruct B { a: A }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn field_may_name_a_struct_declared_later() {
        let errors = check_source("struct A { b: Box<B> }\nstruct B { v: Int }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_unknown_struct_field_type() {
        let errors = check_source("struct A { b: Nope }");
        assert!(errors.iter().any(|e| e.contains("unknown type `Nope`")), "{errors:?}");
    }

    #[test]
    fn struct_type_param_is_a_legal_field_type() {
        let errors = check_source("struct Wrap<T> { inner: T }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_cast_to_boxed_type() {
        let errors = check_source("struct Node { v: Int }\nfn main() { let n = Node(v: 1) let m = n as Box<Node> print(m) }");
        assert!(errors.iter().any(|e| e.contains("declaration-level marker")), "{errors:?}");
    }

    const VEC2_IMPL: &str = "struct V { x: Int }\n         impl V {\n           fn __add__(self, other: V) -> V { return V(x: self.x + other.x) }\n           fn __mul__(self, k: Int) -> V { return V(x: self.x * k) }\n           fn __neg__(self) -> V { return V(x: 0 - self.x) }\n         }\n";

    #[test]
    fn operator_overloads_typecheck_clean() {
        let errors = check_source(&format!(
            "{VEC2_IMPL}fn main() {{ let a = V(x: 1) let b = V(x: 2) let c = a + b + a let d = -a * 3 print(c.x) print(d.x) }}"
        ));
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_arithmetic_on_struct_without_operator_method() {
        let errors = check_source(
            "struct P { x: Int }\nfn main() { let a = P(x: 1) let b = P(x: 2) print(a - b) }",
        );
        assert!(
            errors.iter().any(|e| e.contains("does not define operator `-`")),
            "{errors:?}"
        );
    }

    #[test]
    fn catches_operator_method_arity() {
        let errors = check_source(
            "struct P { x: Int }\nimpl P { fn __add__(self, a: Int, b: Int) -> P { return self } }",
        );
        assert!(
            errors.iter().any(|e| e.contains("must take exactly 2 parameter")),
            "{errors:?}"
        );
    }

    #[test]
    fn catches_operator_operand_type_mismatch() {
        let errors = check_source(&format!(
            "{VEC2_IMPL}fn main() {{ let a = V(x: 1) print(a * \"two\") }}"
        ));
        assert!(errors.iter().any(|e| e.contains("operator `*`")), "{errors:?}");
    }

    #[test]
    fn catches_struct_on_the_right_of_a_primitive() {
        let errors = check_source(&format!(
            "{VEC2_IMPL}fn main() {{ let a = V(x: 1) let n: Int = 2 print(n * a) }}"
        ));
        assert!(errors.iter().any(|e| e.contains("left operand")), "{errors:?}");
    }

    #[test]
    fn comparison_operators_are_not_overloadable() {
        // `==` on structs keeps its built-in meaning, so no `__eq__` is
        // looked for and nothing is reported.
        let errors = check_source(
            "struct P { x: Int }\nfn main() { let a = P(x: 1) let b = P(x: 1) print(a == b) }",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn method_call_chain_resolves_through_a_struct_return_type() {
        let errors = check_source(
            "struct P { x: Int }\n             impl P { fn twice(self) -> P { return P(x: self.x * 2) } }\n             fn main() { let a = P(x: 1) print(a.twice().twice().x) }",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

}

/// The user-facing name for a Rust type produced by `rust_type_for`, so
/// diagnostics speak oxidized (`Int`) rather than Rust (`i64`).
fn oxidized_type_name(rust_ty: &str) -> &str {
    match rust_ty {
        "i32" | "i64" => "Int",
        "f32" | "f64" => "Float",
        "bool" => "Bool",
        "Vec<DynamicValue>" => "List",
        other => other,
    }
}

/// Reports a name bound twice in one pattern (`_` may repeat).
fn check_duplicate_bindings(names: &[String], errors: &mut Vec<Diagnostic>, span: Span) {
    let mut seen = std::collections::HashSet::new();
    for n in names {
        if n != "_" && !seen.insert(n.clone()) {
            push_diag(errors, span, format!("`{n}` is bound more than once in one pattern"));
        }
    }
}

/// Whether a literal pattern can possibly match a value of the declared type.
fn literal_fits(lit: &Literal, ty: &TypeAnn) -> bool {
    let TypeAnn::Name(n) = ty else { return true };
    match n.as_str() {
        "Int" | "i32" | "i64" => matches!(lit, Literal::Int(_)),
        "Float" | "f32" | "f64" => matches!(lit, Literal::Float(_) | Literal::Int(_)),
        "String" | "string" => matches!(lit, Literal::Str(_)),
        "bool" => matches!(lit, Literal::Bool(_)),
        _ => true,
    }
}

/// Declares a (possibly nested) pattern's bindings in `arm_scope`, typing
/// each from the payload type it sits under when that's known, and checks
/// variant names, payload arity and literal types along the way. `None`
/// type = unknown: nothing is flagged, bindings stay dynamic.
fn bind_pattern(pattern: &Pattern, ty: Option<&TypeAnn>, arm_scope: &mut Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    match pattern {
        Pattern::Wildcard | Pattern::Fields { .. } => {}
        Pattern::Guarded(inner, _) => bind_pattern(inner, ty, arm_scope, errors, span),
        Pattern::Binding(n) => {
            arm_scope.vars.insert(n.clone(), ty.map(rust_type_for));
            if let Some(t) = ty {
                arm_scope.track_named_type(n, t);
            }
        }
        Pattern::Literal(l) => {
            if let Some(t) = ty {
                if !literal_fits(l, t) {
                    push_diag(errors, span, format!("pattern {l:?} can never match a value of type `{t}`"));
                }
            }
        }
        Pattern::Tuple(items) => {
            let tys: Option<&Vec<TypeAnn>> = match ty {
                Some(TypeAnn::Tuple(ts)) => Some(ts),
                _ => None,
            };
            if let Some(ts) = tys {
                if ts.len() != items.len() {
                    push_diag(errors, span, format!("tuple pattern has {} element(s) but the value has {}", items.len(), ts.len()));
                }
            }
            for (i, it) in items.iter().enumerate() {
                bind_pattern(it, tys.and_then(|ts| ts.get(i)), arm_scope, errors, span);
            }
        }
        Pattern::Struct { fields, .. } => {
            for (_, p) in fields {
                bind_pattern(p, None, arm_scope, errors, span);
            }
        }
        Pattern::EnumVariant { variant, .. } | Pattern::Variant { variant, .. } => {
            let subs: Vec<Pattern> = match pattern {
                Pattern::EnumVariant { bindings, .. } => {
                    bindings.iter().map(|b| if b == "_" { Pattern::Wildcard } else { Pattern::Binding(b.clone()) }).collect()
                }
                Pattern::Variant { subs, .. } => subs.clone(),
                _ => unreachable!(),
            };
            let by_type = ty.and_then(|t| arm_scope.enums.get(t.base_name()).map(|vs| (t.base_name().to_string(), vs.clone())));
            let found = by_type.or_else(|| {
                let mut hits = arm_scope.enums.iter().filter(|(_, vs)| vs.iter().any(|(v, _)| v == variant));
                let first = hits.next()?;
                if hits.next().is_some() { None } else { Some((first.0.clone(), first.1.clone())) }
            });
            match found {
                Some((en, vs)) => match vs.iter().find(|(v, _)| v == variant) {
                    Some((_, payload)) => {
                        if payload.len() != subs.len() {
                            push_diag(errors, span, format!(
                                "pattern `{variant}` has {} sub-pattern(s), but the variant has {} payload value(s)",
                                subs.len(),
                                payload.len()
                            ));
                        }
                        for (i, sp) in subs.iter().enumerate() {
                            bind_pattern(sp, payload.get(i), arm_scope, errors, span);
                        }
                    }
                    None => {
                        push_diag(errors, span, format!("enum `{en}` has no variant `{variant}`"));
                        for sp in &subs {
                            bind_pattern(sp, None, arm_scope, errors, span);
                        }
                    }
                },
                None => {
                    for sp in &subs {
                        bind_pattern(sp, None, arm_scope, errors, span);
                    }
                }
            }
        }
    }
}

/// Every name a pattern binds, in order.
fn collect_pattern_names(pattern: &Pattern, out: &mut Vec<String>) {
    match pattern {
        Pattern::Binding(n) => out.push(n.clone()),
        Pattern::EnumVariant { bindings, .. } => out.extend(bindings.iter().cloned()),
        Pattern::Tuple(items) => items.iter().for_each(|p| collect_pattern_names(p, out)),
        Pattern::Variant { subs, .. } => subs.iter().for_each(|p| collect_pattern_names(p, out)),
        Pattern::Fields { fields, .. } | Pattern::Struct { fields, .. } => fields.iter().for_each(|(_, p)| collect_pattern_names(p, out)),
        Pattern::Guarded(inner, _) => collect_pattern_names(inner, out),
        Pattern::Literal(_) | Pattern::Wildcard => {}
    }
}

/// Whether a pattern matches every value of the right shape (so it makes a
/// `match` exhaustive on its own).
fn pattern_is_irrefutable(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Binding(_) | Pattern::Wildcard => true,
        Pattern::Tuple(items) => items.iter().all(pattern_is_irrefutable),
        Pattern::Struct { fields, .. } => fields.iter().all(|(_, p)| pattern_is_irrefutable(p)),
        Pattern::Literal(_) | Pattern::EnumVariant { .. } | Pattern::Variant { .. } | Pattern::Fields { .. } | Pattern::Guarded(..) => false,
    }
}

/// Whether `stmts` (not descending into nested `fn`s) contain a
/// `return <value>` and/or a bare `return`.
fn collect_returns(stmts: &[Stmt], has_value: &mut bool, has_bare: &mut bool) {
    // An `expr?` returns the `Err` from inside an expression.
    if crate::transpiler::body_has_try(stmts) {
        *has_value = true;
    }
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Return(Some(_)) => *has_value = true,
            StmtKind::Return(None) => *has_bare = true,
            StmtKind::If { then_block, else_block, .. } => {
                collect_returns(then_block, has_value, has_bare);
                if let Some(eb) = else_block {
                    collect_returns(eb, has_value, has_bare);
                }
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                collect_returns(body, has_value, has_bare)
            }
            _ => {}
        }
    }
}

/// `expr?` needs a `Result`: reject an operand whose type is statically
/// known to be anything else (unknown types are left to the runtime).
fn check_try_operand(operand: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    let known = match scope.category_of(operand) {
        Ty::Unknown => enum_type_of(operand, scope)
            .filter(|n| n != "Result")
            .map(|n| format!("a `{n}` enum value"))
            .or_else(|| struct_type_of(operand, scope).map(|n| format!("a `{n}` struct value"))),
        t => Some(format!("{t:?}")),
    };
    if let Some(what) = known {
        push_diag(errors, span, format!(
            "`?` needs a Result (Ok/Err) to the left of it, but this expression is {what}"
        ));
    }
}

/// Whether `main` has a `return <value>` whose value isn't a literal
/// `Result::Ok(..)`/`Result::Err(..)` — `main` may only end with a Result
/// (an `Err` becomes `error: ..` on stderr and exit code 1; see README).
fn main_returns_non_result(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(Some(e)) => !matches!(e, Expr::EnumInit { enum_name, .. } if enum_name == "Result"),
        StmtKind::If { then_block, else_block, .. } => {
            main_returns_non_result(then_block) || else_block.as_ref().is_some_and(|b| main_returns_non_result(b))
        }
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => main_returns_non_result(body),
        _ => false,
    })
}

/// An expression that produces no value: a call to `print`/`assert`, to a
/// user function that never returns one, or a `match` whose arms all do.
/// Using its result anywhere a value is expected can only fail later,
/// inside `rustc`.
fn is_unit_call(expr: &Expr, scope: &Scope) -> bool {
    match expr {
        Expr::Call { callee, .. } => match callee.as_ref() {
            Expr::Ident(n) => match scope.funcs.get(n) {
                Some((_, ret)) => ret == "()",
                None => matches!(n.as_str(), "print" | "assert" | "assert_expr") && !scope.vars.contains_key(n),
            },
            _ => false,
        },
        Expr::MethodCall { receiver, method, .. } => struct_type_of(receiver, scope)
            .and_then(|s| scope.methods.get(&s).and_then(|m| m.get(method)).map(|(_, ret)| ret == "()"))
            .unwrap_or(false),
        Expr::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|(_, body)| is_unit_call(body, scope)),
        Expr::Block(stmts) => match stmts.last() {
            Some(Stmt { kind: StmtKind::ExprStmt(e), .. }) => is_unit_call(e, scope),
            _ => true,
        },
        _ => false,
    }
}

/// Reports `expr` itself when it is a no-value expression used where a value
/// is required (an assignment's right side, a `return`, a condition, ...).
fn forbid_unit_value(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    if is_unit_call(expr, scope) {
        push_diag(errors, span, "this expression produces no value and can't be used as one".to_string());
    }
}

/// Reports any direct child of `expr` that is a no-value expression.
fn forbid_unit_operands(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    let mut bad = |e: &Expr| {
        if is_unit_call(e, scope) {
            push_diag(errors, span, "this expression produces no value and can't be used as one".to_string());
        }
    };
    match expr {
        Expr::Binary { lhs, rhs, .. } => {
            bad(lhs);
            bad(rhs);
        }
        Expr::Unary { expr, .. } | Expr::Cast { value: expr, .. } => bad(expr),
        Expr::Index { target, index } => {
            bad(target);
            bad(index);
        }
        Expr::FieldAccess { target, .. } => bad(target),
        Expr::MethodCall { receiver, args, .. } => {
            bad(receiver);
            args.iter().for_each(&mut bad);
        }
        Expr::Call { args, .. } => args.iter().for_each(&mut bad),
        Expr::List(items) | Expr::Tuple(items) => items.iter().for_each(&mut bad),
        Expr::StructInit { fields, .. } => fields.iter().for_each(|(_, v)| bad(v)),
        Expr::EnumInit { args, .. } => args.iter().for_each(&mut bad),
        Expr::Match { scrutinee, arms } => {
            bad(scrutinee);
            // Arms that disagree: some produce nothing, others a concrete value.
            let unit = arms.iter().any(|(_, b)| is_unit_call(b, scope));
            let valued = arms.iter().any(|(_, b)| {
                matches!(b, Expr::Literal(_) | Expr::Binary { .. } | Expr::List(_) | Expr::Tuple(_) | Expr::Cast { .. } | Expr::StructInit { .. })
                    || (matches!(b, Expr::Block(_)) && !is_unit_call(b, scope))
            });
            if unit && valued {
                push_diag(errors, span, "the arms of this `match` disagree: some produce a value and others (like `print`) produce none".to_string());
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod builtin_arity_tests {
    use super::*;

    /// `BUILTIN_ARITY` must agree with the runtime library's real signatures.
    #[test]
    fn arity_table_matches_the_runtime_header() {
        let header = crate::transpiler::runtime_header();
        for (name, arity) in BUILTIN_ARITY {
            let sig = header
                .lines()
                .find(|l| l.starts_with(&format!("pub fn {name}(")))
                .unwrap_or_else(|| panic!("`{name}` is not a runtime function"));
            let params = sig.split_once('(').unwrap().1.split_once(')').unwrap().0.trim();
            let declared = if params.is_empty() { 0 } else { params.matches(':').count() };
            assert_eq!(declared, *arity, "arity of `{name}` drifted from the runtime header");
        }
    }
}

/// Words the generated Rust can't accept as a plain identifier: Rust's own
/// keywords (the ones oxidized doesn't already treat as keywords itself) and
/// the prelude / runtime names the generated code relies on.
// `gen` is deliberately absent: it is only reserved from edition 2024, and the
// generated code targets editions up to 2021 (a variable called `gen` is common).
const RUST_RESERVED: &[&str] = &[
    "abstract", "async", "await", "become", "box", "crate", "do", "dyn", "extern", "final",
    "loop", "macro", "mod", "move", "mut", "override", "priv", "pub", "ref", "static", "super",
    "try", "type", "typeof", "unsafe", "unsized", "use", "virtual", "where", "yield",
    "Self", "Some", "Ok", "Err", "Vec", "Option", "Result", "Box", "String", "Rc", "RefCell",
    "DynamicValue", "OxFn",
];

/// Reports a binding name that would break the generated Rust.
fn check_binding_name(name: &str, what: &str, errors: &mut Vec<Diagnostic>, span: Span) {
    if RUST_RESERVED.contains(&name) {
        push_diag(errors, span, format!(
            "`{name}` can't be used as {what}: it is reserved by the generated Rust — pick another name"
        ));
    }
}

/// `target.field` where `target`'s struct type is statically known must name
/// a declared field (a scalar or list has none at all); otherwise the program
/// only fails at runtime with "no field".
fn check_field_read(target: &Expr, field: &str, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    if matches!(scope.category_of(target), Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::List) {
        // Tuples are `Ty::Unknown`; only definitely-scalar values get here.
        push_diag(errors, span, format!(
            "cannot read field `{field}` of a {:?}, which has no fields",
            scope.category_of(target)
        ));
        return;
    }
    if let Some(sname) = struct_type_of(target, scope)
        && let Some(fields) = scope.structs.get(&sname)
        && !fields.contains(&field.to_string())
        && !field.chars().all(|c| c.is_ascii_digit())
    {
        push_diag(errors, span, format!("struct `{sname}` has no field `{field}`"));
    }
}

/// A builtin whose first argument is definitely the wrong kind (`len(5)`,
/// `upper([1])`, `push(3, 4)`) would only panic when it runs.
fn check_builtin_arg_kinds(name: &str, args: &[Expr], scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    let Some(first) = args.first() else { return };
    let cat = scope.category_of(first);
    let scalar = matches!(cat, Ty::Int | Ty::Float | Ty::Bool);
    let none = matches!(first, Expr::Literal(Literal::None));
    let (bad, wanted) = match name {
        "len" => (scalar || none, "a List, String or Map"),
        "push" | "sort" | "sort_by" | "sum" | "join" => (scalar, "a List"),
        "upper" | "lower" | "trim" | "chars" | "split" | "starts_with" | "ends_with" | "replace" | "ord" => {
            (scalar || cat == Ty::List, "a String")
        }
        _ => (false, ""),
    };
    if bad {
        let got = if none { "None".to_string() } else { format!("a {cat:?}") };
        push_diag(errors, span, format!("`{name}` expects {wanted}, but its first argument is {got}"));
    }
}
