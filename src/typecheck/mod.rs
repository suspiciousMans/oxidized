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

mod expr;
use self::expr::*;
mod stmt;
use self::stmt::*;
mod decls;
use self::decls::*;
mod patterns;
use self::patterns::*;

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

#[cfg(test)]
mod tests;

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

#[cfg(test)]
mod builtin_arity_tests;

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
