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

struct Scope {
    /// name -> Rust type string (as `rust_type_for` would emit it), or
    /// `None` when the variable's type isn't statically known.
    vars: HashMap<String, Option<String>>,
    /// name -> struct name, for a variable statically known to hold a
    /// particular struct's value — separate from `vars` because every
    /// struct value is dynamically typed at the `vars`/`rust_type_for`
    /// level (`DynamicValue`); this is what lets a `MethodCall` resolve
    /// which `impl` block a receiver's method belongs to.
    var_struct_types: HashMap<String, String>,
    /// name -> enum name, mirroring `var_struct_types` — lets `Expr::Match`
    /// resolve a scrutinee's enum type for exhaustiveness checking.
    var_enum_types: HashMap<String, String>,
    /// name -> (param Rust types, return Rust type), mirroring
    /// `transpiler::Ctx::funcs`.
    funcs: HashMap<String, (Vec<String>, String)>,
    /// struct name -> its declared field names, in declaration order.
    structs: HashMap<String, Vec<String>>,
    /// struct name -> method name -> (param Rust types including `self`,
    /// return Rust type).
    methods: HashMap<String, HashMap<String, (Vec<String>, String)>>,
    /// enum name -> its declared variants (name, payload types), in
    /// declaration order.
    enums: HashMap<String, Vec<(String, Vec<TypeAnn>)>>,
    /// function name -> (its type params, each param's raw declared type
    /// name or `None` if untyped) — only entries for a function whose
    /// `type_params` isn't empty; see `check_generic_consistency`. Kept
    /// separate from `funcs` (whose param types are already collapsed
    /// through `rust_type_for`, e.g. a type param `T` and a struct name
    /// both become `"DynamicValue"` there) since the raw annotation text
    /// is exactly what's needed to tell two `T`-typed params apart from an
    /// incidental pair of same-struct-typed ones.
    generic_funcs: HashMap<String, (Vec<String>, Vec<Option<String>>)>,
    /// struct name -> (its type params, each field's name and raw declared
    /// type name or `None`) — mirrors `generic_funcs`, only entries for a
    /// struct whose `type_params` isn't empty.
    generic_structs: HashMap<String, (Vec<String>, Vec<(String, Option<String>)>)>,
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
        Scope {
            vars: HashMap::new(),
            var_struct_types: HashMap::new(),
            var_enum_types: HashMap::new(),
            funcs: HashMap::new(),
            structs: HashMap::new(),
            methods: HashMap::new(),
            enums,
            generic_funcs: HashMap::new(),
            generic_structs: HashMap::new(),
            loop_depth: 0,
        }
    }

    /// Tracks `name`'s struct/enum type when `ty` names one of the known
    /// `structs`/`enums` — used for `let`/param bindings so a later
    /// `MethodCall`/`Match` on `name` can resolve its `impl` block or
    /// variants.
    fn track_named_type(&mut self, name: &str, ty: &TypeAnn) {
        let TypeAnn::Name(n) = ty;
        if self.structs.contains_key(n) {
            self.var_struct_types.insert(name.to_string(), n.clone());
        } else if self.enums.contains_key(n) {
            self.var_enum_types.insert(name.to_string(), n.clone());
        }
    }

    fn category_of(&self, expr: &Expr) -> Ty {
        match expr {
            Expr::Literal(lit) => literal_category(lit),
            Expr::Ident(name) => self
                .vars
                .get(name)
                .and_then(|t| t.as_deref())
                .map(category_from_type_name)
                .unwrap_or(Ty::Unknown),
            Expr::Cast { ty, .. } => category_from_type_name(&rust_type_for(ty)),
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
            Some(span) => write!(f, "{} at line {}, col {}", self.message, span.line, span.col),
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
    register_fn_signatures(program, &mut scope.funcs);
    register_struct_defs(program, &mut scope.structs);
    register_methods(program, &mut scope.methods);
    register_enum_defs(program, &mut scope.enums);
    register_generic_funcs(program, &mut scope.generic_funcs);
    register_generic_structs(program, &mut scope.generic_structs);
    check_duplicate_defs(program, &mut errors);
    check_stmts(program, &mut scope, &mut errors);
    errors
}

/// Two functions, structs, or enums with the same name in one scope —
/// otherwise only caught by `rustc`, on the generated code.
fn check_duplicate_defs(stmts: &[Stmt], errors: &mut Vec<Diagnostic>) {
    let mut seen = std::collections::HashSet::new();
    for stmt in stmts {
        let name = match &stmt.kind {
            StmtKind::Fn(fd) => &fd.name,
            StmtKind::StructDef(sd) => &sd.name,
            StmtKind::EnumDef { name, .. } => name,
            _ => continue,
        };
        if !seen.insert(name.clone()) {
            push_diag(errors, stmt.span, format!("duplicate definition of `{name}`"));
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
    args: &[Expr],
    scope: &Scope,
    errors: &mut Vec<Diagnostic>,
    span: Span,
) -> bool {
    let mut any = false;
    for (i, (pt, arg)) in param_types.iter().zip(args).enumerate() {
        let expected = category_from_type_name(pt);
        let actual = scope.category_of(arg);
        let widening = actual == Ty::Int && expected == Ty::Float;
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
    let Some(ann) = &fd.return_type else { return };
    let ty = rust_type_for(ann);
    if fd.name != "main" && ty != "DynamicValue" && !always_returns(&fd.body) {
        push_diag(errors, span, format!(
            "function `{}` is declared to return `{}` but not every path through it returns a value",
            fd.name,
            match ann { TypeAnn::Name(n) => n },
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
            let ret_ty = fd
                .return_type
                .as_ref()
                .map(rust_type_for)
                .unwrap_or_else(|| "DynamicValue".into());
            funcs.insert(fd.name.clone(), (param_tys, ret_ty));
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
        if let StmtKind::EnumDef { name, variants } = &stmt.kind {
            enums.insert(name.clone(), variants.clone());
        }
    }
}

/// The raw declared type name for a param/field annotation — `None` for an
/// untyped one. Unlike `rust_type_for`, this doesn't collapse a type param
/// and a struct name to the same `"DynamicValue"` string; see
/// `Scope::generic_funcs`.
fn raw_type_name(ty: &Option<TypeAnn>) -> Option<String> {
    match ty {
        Some(TypeAnn::Name(n)) => Some(n.clone()),
        None => None,
    }
}

fn register_generic_funcs(
    stmts: &[Stmt],
    generic_funcs: &mut HashMap<String, (Vec<String>, Vec<Option<String>>)>,
) {
    for stmt in stmts {
        if let StmtKind::Fn(fd) = &stmt.kind {
            if !fd.type_params.is_empty() {
                let param_types: Vec<Option<String>> =
                    fd.params.iter().map(|(_, ty)| raw_type_name(ty)).collect();
                generic_funcs.insert(fd.name.clone(), (fd.type_params.clone(), param_types));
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

fn register_methods(
    stmts: &[Stmt],
    methods: &mut HashMap<String, HashMap<String, (Vec<String>, String)>>,
) {
    for stmt in stmts {
        if let StmtKind::ImplBlock { struct_name, methods: fns } = &stmt.kind {
            let entry = methods.entry(struct_name.clone()).or_default();
            for fd in fns {
                let param_tys: Vec<String> = fd
                    .params
                    .iter()
                    .map(|(_, ty)| {
                        ty.as_ref()
                            .map(rust_type_for)
                            .unwrap_or_else(|| "DynamicValue".into())
                    })
                    .collect();
                let ret_ty = fd
                    .return_type
                    .as_ref()
                    .map(rust_type_for)
                    .unwrap_or_else(|| "DynamicValue".into());
                entry.insert(fd.name.clone(), (param_tys, ret_ty));
            }
        }
    }
}

const BUILTIN_FNS: &[&str] = &[
    "print",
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
    "unwrap",
    "unwrap_or",
];

/// The collection builtins that generalize to a user struct's own
/// same-named method — see `Expr::Call`'s arm.
const COLLECTION_FNS: &[&str] = &["push", "slice", "len"];

fn check_stmts(stmts: &[Stmt], scope: &mut Scope, errors: &mut Vec<Diagnostic>) {
    for stmt in stmts {
        check_stmt(stmt, scope, errors);
    }
}

fn check_stmt(stmt: &Stmt, scope: &mut Scope, errors: &mut Vec<Diagnostic>) {
    let span = stmt.span;
    match &stmt.kind {
        StmtKind::Let { name, ty, value } => {
            check_expr(value, scope, errors, span);
            let ann_ty = ty.as_ref().map(rust_type_for);
            if let Some(t) = &ann_ty {
                let expected = category_from_type_name(t);
                let actual = scope.category_of(value);
                if expected != Ty::Unknown && actual != Ty::Unknown && expected != actual {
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
            if let Expr::StructInit { name: sname, .. } = value {
                scope.var_struct_types.insert(name.clone(), sname.clone());
            } else if let Expr::EnumInit { enum_name, .. } = value {
                if scope.enums.contains_key(enum_name) {
                    scope.var_enum_types.insert(name.clone(), enum_name.clone());
                }
            } else if let Some(t) = ty {
                scope.track_named_type(name, t);
            }
            scope.vars.insert(name.clone(), ann_ty);
        }
        StmtKind::Assign { name, value } => {
            check_expr(value, scope, errors, span);
            if !scope.vars.contains_key(name) {
                push_diag(errors, span, format!("cannot assign to undeclared variable `{name}` — declare it first with `let {name} = ...`"));
            }
        }
        StmtKind::Fn(fd) => {
            let mut inner = Scope::new();
            inner.funcs = scope.funcs.clone();
            inner.structs = scope.structs.clone();
            inner.methods = scope.methods.clone();
            inner.enums = scope.enums.clone();
            inner.generic_funcs = scope.generic_funcs.clone();
            inner.generic_structs = scope.generic_structs.clone();
            register_fn_signatures(&fd.body, &mut inner.funcs);
            register_struct_defs(&fd.body, &mut inner.structs);
            register_methods(&fd.body, &mut inner.methods);
            register_enum_defs(&fd.body, &mut inner.enums);
            register_generic_funcs(&fd.body, &mut inner.generic_funcs);
            register_generic_structs(&fd.body, &mut inner.generic_structs);
            for (pname, pty) in &fd.params {
                inner.vars.insert(pname.clone(), pty.as_ref().map(rust_type_for));
                if let Some(t) = pty {
                    inner.track_named_type(pname, t);
                }
            }
            check_duplicate_defs(&fd.body, errors);
            check_return_paths(fd, errors, span);
            check_stmts(&fd.body, &mut inner, errors);
        }
        StmtKind::EnumDef { .. } => {}
        StmtKind::FieldAssign { target, field, value } => {
            check_expr(value, scope, errors, span);
            let Expr::Ident(name) = target.as_ref() else {
                push_diag(errors, span, format!(
                    "cannot assign to field `{field}` here — only a variable's own field can be assigned (`x.{field} = ...`)"
                ));
                return;
            };
            match scope.vars.get(name) {
                None => push_diag(errors, span, format!("assignment to a field of undeclared variable `{name}`")),
                Some(Some(t)) if t != "DynamicValue" => push_diag(errors, span, format!(
                    "cannot assign to field `{field}` of `{name}`: it's typed `{t}`, not a struct"
                )),
                _ => {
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
            for fd in methods {
                let mut inner = Scope::new();
                inner.funcs = scope.funcs.clone();
                inner.structs = scope.structs.clone();
                inner.methods = scope.methods.clone();
                inner.enums = scope.enums.clone();
                inner.generic_funcs = scope.generic_funcs.clone();
                inner.generic_structs = scope.generic_structs.clone();
                register_fn_signatures(&fd.body, &mut inner.funcs);
                register_struct_defs(&fd.body, &mut inner.structs);
                register_methods(&fd.body, &mut inner.methods);
                register_enum_defs(&fd.body, &mut inner.enums);
                register_generic_funcs(&fd.body, &mut inner.generic_funcs);
                register_generic_structs(&fd.body, &mut inner.generic_structs);
                for (pname, pty) in &fd.params {
                    inner.vars.insert(pname.clone(), pty.as_ref().map(rust_type_for));
                    if pname == "self" {
                        inner.var_struct_types.insert(pname.clone(), struct_name.clone());
                    } else if let Some(t) = pty {
                        inner.track_named_type(pname, t);
                    }
                }
                check_duplicate_defs(&fd.body, errors);
                check_return_paths(fd, errors, span);
                check_stmts(&fd.body, &mut inner, errors);
            }
        }
        StmtKind::Return(Some(e)) => check_expr(e, scope, errors, span),
        StmtKind::Return(None) => {}
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            check_expr(cond, scope, errors, span);
            check_stmts(then_block, scope, errors);
            if let Some(eb) = else_block {
                check_stmts(eb, scope, errors);
            }
        }
        StmtKind::While { cond, body } => {
            check_expr(cond, scope, errors, span);
            scope.loop_depth += 1;
            check_stmts(body, scope, errors);
            scope.loop_depth -= 1;
        }
        StmtKind::For { var, iterable, body } => {
            check_expr(iterable, scope, errors, span);
            scope.vars.insert(var.clone(), None);
            scope.loop_depth += 1;
            check_stmts(body, scope, errors);
            scope.loop_depth -= 1;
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

/// `span` is the enclosing statement's span — checks stay statement-granular
/// (see `check_stmt`) rather than tracking a span per-expression.
fn check_expr(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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
            if let Some((param_types, ret_ty)) = scope.funcs.get(name) {
                let all_dynamic =
                    ret_ty == "DynamicValue" && param_types.iter().all(|t| t == "DynamicValue");
                if !all_dynamic {
                    push_diag(errors, span, format!(
                        "function `{name}` cannot be used as a value because it has static type annotations \
                         (only functions with no type annotations can be passed around as values)"
                    ));
                }
            }
        }
        Expr::Unary { expr, .. } => check_expr(expr, scope, errors, span),
        Expr::Binary { lhs, op, rhs } => {
            check_expr(lhs, scope, errors, span);
            check_expr(rhs, scope, errors, span);
            use crate::ast::BinOp::*;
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
        Expr::List(items) => {
            for i in items {
                check_expr(i, scope, errors, span);
            }
        }
        Expr::Index { target, index } => {
            check_expr(target, scope, errors, span);
            check_expr(index, scope, errors, span);
        }
        Expr::Cast { value, ty } => {
            check_expr(value, scope, errors, span);
            let TypeAnn::Name(n) = ty;
            if rust_type_for(ty) == "DynamicValue" && !scope.structs.contains_key(n) && !scope.enums.contains_key(n) {
                push_diag(errors, span, format!("cannot cast to unknown type `{n}`"));
            }
        }
        Expr::Call { callee, args } => {
            for a in args {
                check_expr(a, scope, errors, span);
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
                    return;
                }
                if !shadowed && BUILTIN_FNS.contains(&name.as_str()) {
                    return;
                }
                if scope.vars.contains_key(name) {
                    // Calling a function value held in a variable — arity
                    // isn't statically known here.
                    return;
                }
                match scope.funcs.get(name) {
                    Some((param_types, _)) => {
                        if param_types.len() != args.len() {
                            push_diag(errors, span, format!(
                                "call to `{name}` has {} argument(s), expected {}",
                                args.len(),
                                param_types.len()
                            ));
                        } else if !check_arg_types(&format!("`{name}`"), param_types, args, scope, errors, span) {
                            if let Some((type_params, raw_param_types)) = scope.generic_funcs.get(name) {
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
        Expr::FieldAccess { target, .. } => {
            // Field names aren't tracked through variable types in this
            // coarse checker, so a bad field name here can only be caught
            // at runtime (via `DynamicValue::field`'s panic).
            check_expr(target, scope, errors, span);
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
                            check_arg_types(
                                &format!("method `{struct_name}.{method}`"),
                                &param_types[1..],
                                args,
                                scope,
                                errors,
                                span,
                            );
                        }
                    }
                    None => {
                        push_diag(errors, span, format!("struct `{struct_name}` has no method `{method}`"));
                    }
                },
                None => {
                    push_diag(errors, span, format!(
                        "cannot call method `{method}` on a value of unknown type — method calls \
                         require a receiver whose struct type is statically known"
                    ));
                }
            }
        }
        Expr::Lambda { params, body } => {
            // Unlike a named `fn`'s inner scope (which starts fresh —
            // named functions don't capture), a lambda's body sees the
            // enclosing scope's bindings by value, so `vars` /
            // `var_struct_types` are cloned in rather than left empty.
            let mut inner = Scope::new();
            inner.funcs = scope.funcs.clone();
            inner.structs = scope.structs.clone();
            inner.methods = scope.methods.clone();
            inner.enums = scope.enums.clone();
            inner.generic_funcs = scope.generic_funcs.clone();
            inner.generic_structs = scope.generic_structs.clone();
            inner.vars = scope.vars.clone();
            inner.var_struct_types = scope.var_struct_types.clone();
            inner.var_enum_types = scope.var_enum_types.clone();
            register_fn_signatures(body, &mut inner.funcs);
            register_struct_defs(body, &mut inner.structs);
            register_methods(body, &mut inner.methods);
            register_enum_defs(body, &mut inner.enums);
            register_generic_funcs(body, &mut inner.generic_funcs);
            register_generic_structs(body, &mut inner.generic_structs);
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
                            push_diag(errors, span, format!("construction of undefined enum `{enum_name}`"));
                        }
                    }
                }
            }
        }
        Expr::Match { scrutinee, arms } => {
            check_expr(scrutinee, scope, errors, span);
            let enum_name = enum_type_of(scrutinee, scope);
            let declared_variants = enum_name.as_ref().and_then(|n| scope.enums.get(n));

            // Wildcard/Binding both match unconditionally — either one
            // present makes the match exhaustive regardless of which
            // variants were separately covered.
            let mut covered: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut has_catch_all = false;

            for (pattern, body) in arms {
                let mut arm_scope = Scope::new();
                arm_scope.vars = scope.vars.clone();
                arm_scope.var_struct_types = scope.var_struct_types.clone();
                arm_scope.var_enum_types = scope.var_enum_types.clone();
                arm_scope.funcs = scope.funcs.clone();
                arm_scope.structs = scope.structs.clone();
                arm_scope.methods = scope.methods.clone();
                arm_scope.enums = scope.enums.clone();
                arm_scope.generic_funcs = scope.generic_funcs.clone();
                arm_scope.generic_structs = scope.generic_structs.clone();
                arm_scope.loop_depth = scope.loop_depth;

                match pattern {
                    Pattern::Wildcard => has_catch_all = true,
                    Pattern::Binding(name) => {
                        has_catch_all = true;
                        arm_scope.vars.insert(name.clone(), None);
                    }
                    Pattern::Literal(_) => {}
                    Pattern::EnumVariant { variant, bindings } => {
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
                }

                check_expr(body, &arm_scope, errors, span);
            }

            // Skip exhaustiveness entirely when the scrutinee's enum type
            // isn't statically known — consistent with every other checker
            // in this module never flagging an `Unknown`-typed value.
            if let (Some(name), Some(variants)) = (&enum_name, declared_variants) {
                if !has_catch_all {
                    let missing: Vec<&str> = variants
                        .iter()
                        .map(|(v, _)| v.as_str())
                        .filter(|v| !covered.contains(v))
                        .collect();
                    if !missing.is_empty() {
                        let suggestions: Vec<String> = missing.iter()
                            .map(|v| format!("  {name}::{v}(...) => ..."))
                            .collect();
                        push_diag(errors, span, format!(
                            "match on `{name}` is not exhaustive — missing variant(s): {}\nhelp: add arms for: {}",
                            missing.join(", "),
                            suggestions.join("\n")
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
        // Only when `enum_name` is a real enum — see `Expr::EnumInit`'s
        // check_expr arm, which resolves the same node as a qualified
        // function call when it isn't.
        Expr::EnumInit { enum_name, .. } if scope.enums.contains_key(enum_name) => {
            Some(enum_name.clone())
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
        _ => None,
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
    fn catches_method_call_on_unknown_receiver() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             fn make() {\n    return Point(x: 1, y: 2)\n}\n\
             let p = make()\nprint(p.dist())",
        );
        assert!(errors.iter().any(|e| e.contains("unknown type")));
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
        assert_eq!(errors[0].span, Some(Span { line: 1, col: 1 }));
        assert_eq!(errors[1].span, Some(Span { line: 2, col: 1 }));
        assert!(errors[0].to_string().contains("at line 1, col 1"));
    }

    #[test]
    fn arity_error_reports_the_call_statements_span() {
        let errors = check_source_with_spans(
            "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\nadd(1)",
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].span, Some(Span { line: 4, col: 1 }));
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
