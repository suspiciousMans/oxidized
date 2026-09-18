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

use crate::ast::{Expr, Literal, Stmt};
use crate::transpiler::rust_type_for;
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
    /// name -> (param Rust types, return Rust type), mirroring
    /// `transpiler::Ctx::funcs`.
    funcs: HashMap<String, (Vec<String>, String)>,
    /// struct name -> its declared field names, in declaration order.
    structs: HashMap<String, Vec<String>>,
    loop_depth: usize,
}

impl Scope {
    fn new() -> Self {
        Scope {
            vars: HashMap::new(),
            funcs: HashMap::new(),
            structs: HashMap::new(),
            loop_depth: 0,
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
            _ => Ty::Unknown,
        }
    }
}

/// Checks `program`, returning a diagnostic per problem found (empty when
/// the program looks sound). Diagnostics don't include source locations —
/// see `parser::Parser::new_with_positions` for that layer of the pipeline.
pub fn check(program: &[Stmt]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut scope = Scope::new();
    register_fn_signatures(program, &mut scope.funcs);
    register_struct_defs(program, &mut scope.structs);
    check_stmts(program, &mut scope, &mut errors);
    errors
}

fn register_fn_signatures(stmts: &[Stmt], funcs: &mut HashMap<String, (Vec<String>, String)>) {
    for stmt in stmts {
        if let Stmt::Fn(fd) = stmt {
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
        if let Stmt::StructDef(sd) = stmt {
            let field_names: Vec<String> = sd.fields.iter().map(|(n, _)| n.clone()).collect();
            structs.insert(sd.name.clone(), field_names);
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
];

fn check_stmts(stmts: &[Stmt], scope: &mut Scope, errors: &mut Vec<String>) {
    for stmt in stmts {
        check_stmt(stmt, scope, errors);
    }
}

fn check_stmt(stmt: &Stmt, scope: &mut Scope, errors: &mut Vec<String>) {
    match stmt {
        Stmt::Let { name, ty, value } => {
            check_expr(value, scope, errors);
            let ann_ty = ty.as_ref().map(rust_type_for);
            if let Some(t) = &ann_ty {
                let expected = category_from_type_name(t);
                let actual = scope.category_of(value);
                if expected != Ty::Unknown && actual != Ty::Unknown && expected != actual {
                    errors.push(format!(
                        "type mismatch: `{name}` is annotated `{t}` but assigned a value of a different type"
                    ));
                }
            }
            scope.vars.insert(name.clone(), ann_ty);
        }
        Stmt::Assign { name, value } => {
            check_expr(value, scope, errors);
            if !scope.vars.contains_key(name) {
                errors.push(format!("assignment to undeclared variable `{name}`"));
            }
        }
        Stmt::Fn(fd) => {
            let mut inner = Scope::new();
            inner.funcs = scope.funcs.clone();
            inner.structs = scope.structs.clone();
            register_fn_signatures(&fd.body, &mut inner.funcs);
            register_struct_defs(&fd.body, &mut inner.structs);
            for (pname, pty) in &fd.params {
                inner.vars.insert(pname.clone(), pty.as_ref().map(rust_type_for));
            }
            check_stmts(&fd.body, &mut inner, errors);
        }
        Stmt::Return(Some(e)) => check_expr(e, scope, errors),
        Stmt::Return(None) => {}
        Stmt::If {
            cond,
            then_block,
            else_block,
        } => {
            check_expr(cond, scope, errors);
            check_stmts(then_block, scope, errors);
            if let Some(eb) = else_block {
                check_stmts(eb, scope, errors);
            }
        }
        Stmt::While { cond, body } => {
            check_expr(cond, scope, errors);
            scope.loop_depth += 1;
            check_stmts(body, scope, errors);
            scope.loop_depth -= 1;
        }
        Stmt::For { var, iterable, body } => {
            check_expr(iterable, scope, errors);
            scope.vars.insert(var.clone(), None);
            scope.loop_depth += 1;
            check_stmts(body, scope, errors);
            scope.loop_depth -= 1;
        }
        Stmt::Break => {
            if scope.loop_depth == 0 {
                errors.push("`break` used outside of a loop".to_string());
            }
        }
        Stmt::Continue => {
            if scope.loop_depth == 0 {
                errors.push("`continue` used outside of a loop".to_string());
            }
        }
        // Already registered up front by `register_struct_defs`.
        Stmt::StructDef(_) => {}
        // Imports should already have been resolved (spliced in) by
        // `pipeline::compile_file` before typecheck runs — reaching here
        // unresolved means compilation went through a path with no file
        // context to resolve a relative import against.
        Stmt::Import(path) => {
            errors.push(format!(
                "`import \"{path}\"` requires file-based compilation and cannot be resolved here"
            ));
        }
        Stmt::ExprStmt(e) => check_expr(e, scope, errors),
    }
}

fn check_expr(expr: &Expr, scope: &Scope, errors: &mut Vec<String>) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Ident(name) => {
            // A bare function name used as a value (not as a direct call —
            // Expr::Call's arm below never recurses into `callee` through
            // this generic path) can only be wrapped into a uniform
            // Vec<DynamicValue> -> DynamicValue runtime closure when every
            // param and the return are dynamically typed; a statically
            // typed function's real Rust signature doesn't fit that shape.
            if let Some((param_types, ret_ty)) = scope.funcs.get(name) {
                let all_dynamic =
                    ret_ty == "DynamicValue" && param_types.iter().all(|t| t == "DynamicValue");
                if !all_dynamic {
                    errors.push(format!(
                        "function `{name}` cannot be used as a value because it has static type annotations \
                         (only functions with no type annotations can be passed around as values)"
                    ));
                }
            }
        }
        Expr::Unary { expr, .. } => check_expr(expr, scope, errors),
        Expr::Binary { lhs, op, rhs } => {
            check_expr(lhs, scope, errors);
            check_expr(rhs, scope, errors);
            use crate::ast::BinOp::*;
            if matches!(op, Add | Sub | Mul | Div | Mod) {
                let l = scope.category_of(lhs);
                let r = scope.category_of(rhs);
                if l != Ty::Unknown && r != Ty::Unknown && l != r {
                    errors.push(format!(
                        "type mismatch in arithmetic expression: {:?} vs {:?}",
                        l, r
                    ));
                }
            }
        }
        Expr::List(items) => {
            for i in items {
                check_expr(i, scope, errors);
            }
        }
        Expr::Index { target, index } => {
            check_expr(target, scope, errors);
            check_expr(index, scope, errors);
        }
        Expr::Call { callee, args } => {
            for a in args {
                check_expr(a, scope, errors);
            }
            if let Expr::Ident(name) = callee.as_ref() {
                if BUILTIN_FNS.contains(&name.as_str()) {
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
                            errors.push(format!(
                                "call to `{name}` has {} argument(s), expected {}",
                                args.len(),
                                param_types.len()
                            ));
                        }
                    }
                    None => {
                        errors.push(format!("call to undefined function `{name}`"));
                    }
                }
            }
        }
        Expr::FieldAccess { target, .. } => {
            // Field names aren't tracked through variable types in this
            // coarse checker, so a bad field name here can only be caught
            // at runtime (via `DynamicValue::field`'s panic).
            check_expr(target, scope, errors);
        }
        Expr::StructInit { name, fields } => {
            for (_, v) in fields {
                check_expr(v, scope, errors);
            }
            match scope.structs.get(name) {
                Some(declared) => {
                    let given: Vec<&String> = fields.iter().map(|(n, _)| n).collect();
                    for d in declared {
                        if !given.iter().any(|g| *g == d) {
                            errors.push(format!(
                                "struct `{name}` construction is missing field `{d}`"
                            ));
                        }
                    }
                    for g in &given {
                        if !declared.contains(g) {
                            errors.push(format!(
                                "struct `{name}` has no field `{g}`"
                            ));
                        }
                    }
                }
                None => {
                    errors.push(format!("construction of undefined struct `{name}`"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn check_source(source: &str) -> Vec<String> {
        let tokens = tokenize(source).expect("lex");
        let program = Parser::new(&tokens).parse_program().expect("parse");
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
        let errors = check_source("for x in xs { continue }");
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
}
