// oxidized/src/consteval.rs — compile-time evaluation of `const fn` calls.
//
// Two halves, both driven by the same rules:
//
//   * `violations` — the *declaration* side, called from `typecheck`: a
//     `const fn`'s body may only use the pure subset of the language this
//     module can evaluate, so a const fn that does I/O, builds a
//     struct/list/map, calls a runtime function, or reads a name it didn't
//     declare is rejected where it's written rather than silently never
//     folding.
//   * `fold` — the *call* side, run between typecheck and transpile: every
//     call to a const fn whose arguments are all literals is evaluated here
//     and replaced in the AST by the resulting literal.
//
// Evaluation is deliberately total and failure-tolerant: `eval_*` returns
// `Option`, and `None` anywhere (an overflow, a division by zero, a loop
// that outruns the step budget, an unsupported expression) just leaves the
// call in place to run at runtime, exactly as it would have without this
// pass. That is the one invariant this module must not break — folding may
// never *change* a program's behavior, only move work earlier, so every
// operation below either reproduces the runtime semantics in
// `transpiler::runtime_header` exactly or declines to fold.

use crate::ast::{BinOp, Expr, FunctionDef, Literal, Stmt, StmtKind, TypeAnn, UnOp};
use std::collections::{HashMap, HashSet};

/// Statements and expressions the evaluator will run before giving up.
/// Generous enough for real compile-time arithmetic (naive `fib(20)`, which
/// is ~300k steps, folds), while an accidental infinite loop in a const fn
/// costs a quarter of a second and then falls back to runtime instead of
/// hanging the compiler.
const MAX_STEPS: usize = 2_000_000;

/// How deep const-fn calls may nest, so a recursive const fn with no base
/// case fails instead of blowing the compiler's own stack.
const MAX_DEPTH: usize = 128;

/// The names of every `const fn` declared in `stmts` (top level only —
/// `const fn` is a declaration, and declarations nested in a function body
/// are only visible there).
pub fn const_fn_names(stmts: &[Stmt]) -> HashSet<String> {
    stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StmtKind::Fn(fd) if fd.is_const => Some(fd.name.clone()),
            _ => None,
        })
        .collect()
}

/// Every way `fd` steps outside the const-evaluable subset, as diagnostic
/// messages (empty when it's a well-formed const fn). `const_fns` is the
/// set of const-fn names in scope — a const fn may only call another const
/// fn, which also rules out every builtin, and with it all I/O.
pub fn violations(fd: &FunctionDef, const_fns: &HashSet<String>) -> Vec<String> {
    let mut v = Vec::new();
    let mut bound: HashSet<String> = fd.params.iter().map(|(n, _)| n.clone()).collect();
    if !fd.type_params.is_empty() {
        v.push(format!(
            "const fn `{}` declares type parameters, which compile-time evaluation doesn't support",
            fd.name
        ));
    }
    check_stmts(&fd.name, &fd.body, const_fns, &mut bound, &mut v);
    v
}

fn check_stmts(
    fn_name: &str,
    stmts: &[Stmt],
    const_fns: &HashSet<String>,
    bound: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { name, value, .. } => {
                check_expr(fn_name, value, const_fns, bound, out);
                bound.insert(name.clone());
            }
            StmtKind::Assign { name, value } => {
                check_expr(fn_name, value, const_fns, bound, out);
                if !bound.contains(name) {
                    out.push(format!(
                        "const fn `{fn_name}` assigns to `{name}`, which it never declared — \
                         a const fn can only touch its own parameters and locals"
                    ));
                }
            }
            StmtKind::Return(Some(e)) => check_expr(fn_name, e, const_fns, bound, out),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::If { cond, then_block, else_block } => {
                check_expr(fn_name, cond, const_fns, bound, out);
                // Each branch gets its own copy of the bound set: a name
                // declared in one branch isn't in scope after the `if`
                // from the other's point of view.
                let mut then_bound = bound.clone();
                check_stmts(fn_name, then_block, const_fns, &mut then_bound, out);
                if let Some(eb) = else_block {
                    let mut else_bound = bound.clone();
                    check_stmts(fn_name, eb, const_fns, &mut else_bound, out);
                }
            }
            StmtKind::While { cond, body } => {
                check_expr(fn_name, cond, const_fns, bound, out);
                let mut inner = bound.clone();
                check_stmts(fn_name, body, const_fns, &mut inner, out);
            }
            StmtKind::ExprStmt(e) => check_expr(fn_name, e, const_fns, bound, out),
            other => out.push(format!(
                "const fn `{fn_name}` uses {}, which compile-time evaluation doesn't support",
                describe_stmt(other)
            )),
        }
    }
}

/// A human-readable name for the statement kinds a const fn can't contain,
/// for the diagnostic above.
fn describe_stmt(kind: &StmtKind) -> &'static str {
    match kind {
        StmtKind::For { .. } => "a `for` loop (there are no const-evaluable collections to iterate)",
        StmtKind::FieldAssign { .. } => "a field assignment (structs aren't const-evaluable)",
        StmtKind::IndexAssign { .. } => "an index assignment (lists aren't const-evaluable)",
        StmtKind::Fn(_) => "a nested function declaration",
        StmtKind::StructDef(_) => "a nested struct declaration",
        StmtKind::EnumDef { .. } => "a nested enum declaration",
        StmtKind::ImplBlock { .. } | StmtKind::ImplTraitFor { .. } => "a nested impl block",
        StmtKind::TraitDef { .. } => "a nested trait declaration",
        StmtKind::Import { .. } => "an import",
        _ => "an unsupported statement",
    }
}

fn check_expr(
    fn_name: &str,
    expr: &Expr,
    const_fns: &HashSet<String>,
    bound: &HashSet<String>,
    out: &mut Vec<String>,
) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Ident(name) => {
            if !bound.contains(name) {
                out.push(format!(
                    "const fn `{fn_name}` reads `{name}`, which isn't one of its parameters or \
                     locals — compile-time evaluation has no access to anything else"
                ));
            }
        }
        Expr::Unary { expr, .. } => check_expr(fn_name, expr, const_fns, bound, out),
        Expr::Binary { lhs, rhs, .. } => {
            check_expr(fn_name, lhs, const_fns, bound, out);
            check_expr(fn_name, rhs, const_fns, bound, out);
        }
        Expr::Cast { value, ty } => {
            check_expr(fn_name, value, const_fns, bound, out);
            if !is_const_castable(ty) {
                out.push(format!(
                    "const fn `{fn_name}` casts to `{ty}`, which compile-time evaluation doesn't \
                     support — only casts between numbers, strings, and bools"
                ));
            }
        }
        Expr::Call { callee, args } => {
            for a in args {
                check_expr(fn_name, a, const_fns, bound, out);
            }
            match callee.as_ref() {
                // A const fn may only call another const fn. Builtins are
                // excluded by the same rule, which is what rules out I/O
                // (`print`), mutation (`push`, `map_set`) and anything else
                // with an effect.
                Expr::Ident(name) if const_fns.contains(name) => {}
                Expr::Ident(name) if bound.contains(name) => out.push(format!(
                    "const fn `{fn_name}` calls `{name}`, a value passed in at runtime — \
                     a const fn can only call another `const fn`"
                )),
                Expr::Ident(name) => out.push(format!(
                    "const fn `{fn_name}` calls `{name}`, which isn't a `const fn` — \
                     declare it `const fn` (or drop the call) so the call can be evaluated \
                     at compile time"
                )),
                _ => out.push(format!(
                    "const fn `{fn_name}` calls a computed function value, which compile-time \
                     evaluation doesn't support"
                )),
            }
        }
        other => out.push(format!(
            "const fn `{fn_name}` uses {}, which compile-time evaluation doesn't support",
            describe_expr(other)
        )),
    }
}

fn describe_expr(expr: &Expr) -> &'static str {
    match expr {
        Expr::List(_) => "a list literal",
        Expr::Tuple(_) => "a tuple literal",
        Expr::Block(_) => "a block",
        Expr::Index { .. } => "an index expression",
        Expr::FieldAccess { .. } => "a field access",
        Expr::StructInit { .. } => "a struct construction",
        Expr::MethodCall { .. } => "a method call",
        Expr::Lambda { .. } => "a lambda",
        Expr::EnumInit { .. } => "an enum construction",
        Expr::Match { .. } => "a `match` expression",
        _ => "an unsupported expression",
    }
}

/// Whether `as {ty}` is a conversion the evaluator reproduces — the scalar
/// targets only. A cast to a struct/enum name is a runtime reinterpretation
/// of a value this module never holds.
fn is_const_castable(ty: &TypeAnn) -> bool {
    matches!(
        ty.base_name(),
        "i32" | "i64" | "Int" | "f32" | "f64" | "Float" | "String" | "string" | "bool"
    ) && !ty.is_indirect()
}

/// Replaces every call to a `const fn` whose arguments are all literals
/// with the literal that call evaluates to, throughout `program`. Runs
/// after typecheck (so the AST is known-good) and before transpile.
///
/// Folding is bottom-up, so a nested call like `quad(double(2))` collapses
/// in one pass: the inner call becomes a literal, which then makes the
/// outer call's arguments literal too.
pub fn fold(program: &mut Vec<Stmt>) {
    let const_fns: HashMap<String, FunctionDef> = program
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StmtKind::Fn(fd) if fd.is_const => Some((fd.name.clone(), fd.clone())),
            _ => None,
        })
        .collect();
    if const_fns.is_empty() {
        return;
    }
    let evaluator = Evaluator { fns: &const_fns };
    fold_stmts(program, &evaluator);
}

fn fold_stmts(stmts: &mut [Stmt], ev: &Evaluator) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } => fold_expr(value, ev),
            StmtKind::Return(Some(e)) | StmtKind::ExprStmt(e) => fold_expr(e, ev),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::If { cond, then_block, else_block } => {
                fold_expr(cond, ev);
                fold_stmts(then_block, ev);
                if let Some(eb) = else_block {
                    fold_stmts(eb, ev);
                }
            }
            StmtKind::While { cond, body } => {
                fold_expr(cond, ev);
                fold_stmts(body, ev);
            }
            StmtKind::For { iterable, body, .. } => {
                fold_expr(iterable, ev);
                fold_stmts(body, ev);
            }
            StmtKind::FieldAssign { target, value, .. } => {
                fold_expr(target, ev);
                fold_expr(value, ev);
            }
            StmtKind::IndexAssign { target, index, value } => {
                fold_expr(target, ev);
                fold_expr(index, ev);
                fold_expr(value, ev);
            }
            StmtKind::Fn(fd) => fold_stmts(&mut fd.body, ev),
            StmtKind::ImplBlock { methods, .. } | StmtKind::ImplTraitFor { methods, .. } => {
                for fd in methods {
                    fold_stmts(&mut fd.body, ev);
                }
            }
            StmtKind::StructDef(_)
            | StmtKind::EnumDef { .. }
            | StmtKind::TraitDef { .. }
            | StmtKind::Import { .. } => {}
        }
    }
}

fn fold_expr(expr: &mut Expr, ev: &Evaluator) {
    // Children first: that's what makes a nested const call collapse in a
    // single pass.
    match expr {
        Expr::Literal(_) | Expr::Ident(_) => return,
        Expr::Unary { expr: inner, .. }
        | Expr::Cast { value: inner, .. }
        | Expr::FieldAccess { target: inner, .. } => fold_expr(inner, ev),
        Expr::Binary { lhs, rhs, .. } => {
            fold_expr(lhs, ev);
            fold_expr(rhs, ev);
        }
        Expr::Index { target, index } => {
            fold_expr(target, ev);
            fold_expr(index, ev);
        }
        Expr::List(items) | Expr::Tuple(items) => items.iter_mut().for_each(|i| fold_expr(i, ev)),
        Expr::StructInit { fields, .. } => fields.iter_mut().for_each(|(_, v)| fold_expr(v, ev)),
        Expr::MethodCall { receiver, args, .. } => {
            fold_expr(receiver, ev);
            args.iter_mut().for_each(|a| fold_expr(a, ev));
        }
        Expr::EnumInit { args, .. } => args.iter_mut().for_each(|a| fold_expr(a, ev)),
        Expr::Lambda { body, .. } | Expr::Block(body) => fold_stmts(body, ev),
        Expr::Match { scrutinee, arms } => {
            fold_expr(scrutinee, ev);
            for (pat, body) in arms {
                if let crate::ast::Pattern::Guarded(_, g) = pat {
                    fold_expr(g, ev);
                }
                fold_expr(body, ev);
            }
        }
        Expr::Call { callee, args } => {
            fold_expr(callee, ev);
            args.iter_mut().for_each(|a| fold_expr(a, ev));
        }
    }

    // Then this node, if it's a const call with all-literal arguments.
    let Expr::Call { callee, args } = expr else { return };
    let Expr::Ident(name) = callee.as_ref() else { return };
    if !ev.fns.contains_key(name) {
        return;
    }
    let mut lits = Vec::with_capacity(args.len());
    for a in args.iter() {
        match a {
            Expr::Literal(l) => lits.push(l.clone()),
            // Anything else is only known at runtime — leave the call.
            _ => return,
        }
    }
    if let Some(value) = ev.call(name, &lits, 0, &mut 0) {
        // `inf` and `NaN` have no literal form in the generated Rust; leave
        // the call and let the runtime produce them.
        if matches!(value, Literal::Float(f) if !f.is_finite()) {
            return;
        }
        *expr = Expr::Literal(value);
    }
}

/// The compile-time interpreter. Holds only the const fns it may call —
/// there is nothing else in scope, which is the whole of "no mutable
/// globals": the language has no globals, and a const fn can't read a name
/// it didn't declare (enforced by `violations`).
struct Evaluator<'a> {
    fns: &'a HashMap<String, FunctionDef>,
}

/// How a statement sequence ended — `Return` carries the value out through
/// every enclosing block.
enum Flow {
    Normal,
    Break,
    Continue,
    Return(Literal),
}

type Env = HashMap<String, Literal>;

impl Evaluator<'_> {
    /// Evaluates `name(args)`, or `None` if it can't be evaluated at
    /// compile time for any reason — which always means "leave the call to
    /// run at runtime", never "the program is wrong".
    fn call(&self, name: &str, args: &[Literal], depth: usize, steps: &mut usize) -> Option<Literal> {
        if depth > MAX_DEPTH {
            return None;
        }
        let fd = self.fns.get(name)?;
        if fd.params.len() != args.len() {
            return None;
        }
        let mut env: Env = fd
            .params
            .iter()
            .map(|(p, _)| p.clone())
            .zip(args.iter().cloned())
            .collect();
        match self.exec_block(&fd.body, &mut env, depth, steps)? {
            Flow::Return(v) => Some(v),
            // Falling off the end of a function yields `None`, the same as
            // the generated Rust does for a dynamically typed function.
            _ => Some(Literal::None),
        }
    }

    fn exec_block(
        &self,
        stmts: &[Stmt],
        env: &mut Env,
        depth: usize,
        steps: &mut usize,
    ) -> Option<Flow> {
        for stmt in stmts {
            *steps += 1;
            if *steps > MAX_STEPS {
                return None;
            }
            match &stmt.kind {
                StmtKind::Let { name, value, .. } => {
                    let v = self.eval(value, env, depth, steps)?;
                    env.insert(name.clone(), v);
                }
                StmtKind::Assign { name, value } => {
                    let v = self.eval(value, env, depth, steps)?;
                    env.insert(name.clone(), v);
                }
                StmtKind::Return(Some(e)) => {
                    let v = self.eval(e, env, depth, steps)?;
                    return Some(Flow::Return(v));
                }
                StmtKind::Return(None) => return Some(Flow::Return(Literal::None)),
                StmtKind::Break => return Some(Flow::Break),
                StmtKind::Continue => return Some(Flow::Continue),
                StmtKind::ExprStmt(e) => {
                    self.eval(e, env, depth, steps)?;
                }
                StmtKind::If { cond, then_block, else_block } => {
                    let c = self.eval(cond, env, depth, steps)?;
                    let flow = if is_truthy(&c) {
                        self.exec_block(then_block, env, depth, steps)?
                    } else if let Some(eb) = else_block {
                        self.exec_block(eb, env, depth, steps)?
                    } else {
                        Flow::Normal
                    };
                    if !matches!(flow, Flow::Normal) {
                        return Some(flow);
                    }
                }
                StmtKind::While { cond, body } => loop {
                    *steps += 1;
                    if *steps > MAX_STEPS {
                        return None;
                    }
                    let c = self.eval(cond, env, depth, steps)?;
                    if !is_truthy(&c) {
                        break;
                    }
                    match self.exec_block(body, env, depth, steps)? {
                        Flow::Break => break,
                        Flow::Normal | Flow::Continue => {}
                        ret @ Flow::Return(_) => return Some(ret),
                    }
                },
                // Rejected by `violations` at the declaration; unreachable
                // for a program that typechecked, and a graceful "don't
                // fold" if it somehow isn't.
                _ => return None,
            }
        }
        Some(Flow::Normal)
    }

    fn eval(&self, expr: &Expr, env: &Env, depth: usize, steps: &mut usize) -> Option<Literal> {
        *steps += 1;
        if *steps > MAX_STEPS {
            return None;
        }
        match expr {
            Expr::Literal(l) => Some(l.clone()),
            Expr::Ident(name) => env.get(name).cloned(),
            Expr::Unary { op, expr } => {
                let v = self.eval(expr, env, depth, steps)?;
                match op {
                    // `checked_neg` for the one input that overflows
                    // (`i64::MIN`), so the runtime panic isn't folded away.
                    UnOp::Neg => match v {
                        Literal::Int(n) => n.checked_neg().map(Literal::Int),
                        Literal::Float(f) => Some(Literal::Float(-f)),
                        _ => None,
                    },
                    UnOp::Not => Some(Literal::Bool(!is_truthy(&v))),
                }
            }
            Expr::Binary { lhs, op, rhs } => {
                // `&&`/`||` short-circuit, matching the generated Rust.
                if matches!(op, BinOp::And | BinOp::Or) {
                    let l = is_truthy(&self.eval(lhs, env, depth, steps)?);
                    if (*op == BinOp::And) != l {
                        return Some(Literal::Bool(l));
                    }
                    let r = is_truthy(&self.eval(rhs, env, depth, steps)?);
                    return Some(Literal::Bool(r));
                }
                let l = self.eval(lhs, env, depth, steps)?;
                let r = self.eval(rhs, env, depth, steps)?;
                binary(*op, &l, &r)
            }
            Expr::Cast { value, ty } => {
                let v = self.eval(value, env, depth, steps)?;
                cast(&v, ty.base_name())
            }
            Expr::Call { callee, args } => {
                let Expr::Ident(name) = callee.as_ref() else { return None };
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a, env, depth, steps)?);
                }
                self.call(name, &vals, depth + 1, steps)
            }
            // Everything else is outside the const subset — `violations`
            // rejects it at the declaration.
            _ => None,
        }
    }
}

/// Mirrors `DynamicValue::is_truthy` in the generated runtime: only `false`
/// and `None` are falsy — `0` and `""` are truthy.
fn is_truthy(v: &Literal) -> bool {
    match v {
        Literal::Bool(b) => *b,
        Literal::None => false,
        _ => true,
    }
}

/// One binary operation, reproducing the runtime's `DynamicValue`
/// operators exactly: same-kind operands only (a mixed `Int`/`Float`
/// arithmetic operation *panics* at runtime, so folding must decline), and
/// `checked_*` arithmetic so an overflow or division by zero declines too
/// rather than folding away a panic.
fn binary(op: BinOp, l: &Literal, r: &Literal) -> Option<Literal> {
    use Literal::{Bool, Float, Int, Str};
    match op {
        BinOp::Add => match (l, r) {
            (Int(a), Int(b)) => a.checked_add(*b).map(Int),
            (Float(a), Float(b)) => Some(Float(a + b)),
            (Str(a), Str(b)) => Some(Str(format!("{a}{b}"))),
            _ => None,
        },
        BinOp::Sub => match (l, r) {
            (Int(a), Int(b)) => a.checked_sub(*b).map(Int),
            (Float(a), Float(b)) => Some(Float(a - b)),
            _ => None,
        },
        BinOp::Mul => match (l, r) {
            (Int(a), Int(b)) => a.checked_mul(*b).map(Int),
            (Float(a), Float(b)) => Some(Float(a * b)),
            _ => None,
        },
        BinOp::Div => match (l, r) {
            (Int(a), Int(b)) => a.checked_div(*b).map(Int),
            // Float division by zero is an infinity at runtime, not a
            // panic, so it folds to the same infinity.
            (Float(a), Float(b)) => Some(Float(a / b)),
            _ => None,
        },
        BinOp::Mod => match (l, r) {
            (Int(a), Int(b)) => a.checked_rem(*b).map(Int),
            (Float(a), Float(b)) => Some(Float(a % b)),
            _ => None,
        },
        BinOp::Eq => equal(l, r).map(Bool),
        BinOp::Ne => equal(l, r).map(|e| Bool(!e)),
        BinOp::Lt => order(l, r).map(|o| Bool(o == std::cmp::Ordering::Less)),
        BinOp::Gt => order(l, r).map(|o| Bool(o == std::cmp::Ordering::Greater)),
        BinOp::Le => order(l, r).map(|o| Bool(o != std::cmp::Ordering::Greater)),
        BinOp::Ge => order(l, r).map(|o| Bool(o != std::cmp::Ordering::Less)),
        BinOp::And | BinOp::Or => unreachable!("short-circuited by the caller"),
    }
}

/// `==` as the runtime defines it: same-kind comparisons, with floats
/// compared within the runtime's 1e-9 epsilon. Mixed kinds are `false`
/// there, but this declines instead — the generated code may compare
/// natively typed operands rather than `DynamicValue`s, and a static type
/// error is the checker's business, not this pass's.
fn equal(l: &Literal, r: &Literal) -> Option<bool> {
    use Literal::{Bool, Float, Int, None as Nil, Str};
    match (l, r) {
        (Int(a), Int(b)) => Some(a == b),
        (Float(a), Float(b)) => Some(a == b || (a - b).abs() < 1e-9),
        (Str(a), Str(b)) => Some(a == b),
        (Bool(a), Bool(b)) => Some(a == b),
        (Nil, Nil) => Some(true),
        _ => Option::None,
    }
}

/// Ordering for `<`/`>`/`<=`/`>=`, same-kind only (see `equal`). A `NaN`
/// operand has no ordering, so it declines.
fn order(l: &Literal, r: &Literal) -> Option<std::cmp::Ordering> {
    use Literal::{Bool, Float, Int, Str};
    match (l, r) {
        (Int(a), Int(b)) => Some(a.cmp(b)),
        (Float(a), Float(b)) => a.partial_cmp(b),
        (Str(a), Str(b)) => Some(a.cmp(b)),
        (Bool(a), Bool(b)) => Some(a.cmp(b)),
        _ => None,
    }
}

/// `value as {target}`, mirroring the runtime's `cast_to`. Only the scalar
/// targets `is_const_castable` allows reach here.
fn cast(value: &Literal, target: &str) -> Option<Literal> {
    use Literal::{Bool, Float, Int, Str};
    match target {
        "i32" | "i64" | "Int" => match value {
            Int(n) => Some(Int(*n)),
            // A float-to-int cast truncates, as `as i64` does.
            Float(f) => Some(Int(*f as i64)),
            Str(s) => s.trim().parse::<i64>().ok().map(Int),
            Bool(b) => Some(Int(i64::from(*b))),
            _ => None,
        },
        "f32" | "f64" | "Float" => match value {
            Int(n) => Some(Float(*n as f64)),
            Float(f) => Some(Float(*f)),
            Str(s) => s.trim().parse::<f64>().ok().map(Float),
            _ => None,
        },
        "String" | "string" => match value {
            Int(n) => Some(Str(n.to_string())),
            // Matches the runtime's `to_string` for floats, which always
            // shows at least one decimal place for a whole number.
            Float(f) => Some(Str({
                let s = format!("{f}");
                if f.is_finite() && !s.contains('.') { format!("{s}.0") } else { s }
            })),
            Str(s) => Some(Str(s.clone())),
            Bool(b) => Some(Str(b.to_string())),
            _ => None,
        },
        "bool" => Some(Bool(is_truthy(value))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn parse(src: &str) -> Vec<Stmt> {
        let tokens = tokenize(src).expect("lex");
        Parser::new(&tokens).parse_program().expect("parse")
    }

    /// The folded value of `main`'s single `print(...)` argument.
    fn folded_print_arg(src: &str) -> Option<Literal> {
        let mut program = parse(src);
        fold(&mut program);
        for stmt in &program {
            if let StmtKind::Fn(fd) = &stmt.kind
                && fd.name == "main"
                && let Some(Stmt { kind: StmtKind::ExprStmt(Expr::Call { args, .. }), .. }) =
                    fd.body.first()
                && let Some(Expr::Literal(l)) = args.first()
            {
                return Some(l.clone());
            }
        }
        None
    }

    #[test]
    fn folds_a_simple_const_call() {
        let got = folded_print_arg(
            "const fn sq(n: Int) -> Int { return n * n }\nfn main() { print(sq(7)) }",
        );
        assert_eq!(got, Some(Literal::Int(49)));
    }

    #[test]
    fn folds_nested_const_calls() {
        let got = folded_print_arg(
            "const fn d(n: Int) -> Int { return n * 2 }\n\
             const fn q(n: Int) -> Int { return d(d(n)) }\n\
             fn main() { print(q(3)) }",
        );
        assert_eq!(got, Some(Literal::Int(12)));
    }

    #[test]
    fn folds_loops_and_branches() {
        let got = folded_print_arg(
            "const fn f(n: Int) -> Int {\n\
                 let acc = 1\n\
                 let i = 1\n\
                 while i <= n { acc = acc * i i = i + 1 }\n\
                 if acc > 0 { return acc }\n\
                 return 0\n\
             }\nfn main() { print(f(5)) }",
        );
        assert_eq!(got, Some(Literal::Int(120)));
    }

    #[test]
    fn declines_to_fold_an_overflow() {
        let got = folded_print_arg(
            "const fn big() -> Int { return 9223372036854775807 + 1 }\nfn main() { print(big()) }",
        );
        assert_eq!(got, None, "an overflow must stay a runtime panic");
    }

    #[test]
    fn declines_to_fold_a_non_finite_float() {
        for body in ["x / 0.0", "x / x * 0.0 / 0.0", "(x + 1.0) * 1e200 * 1e200"] {
            let src = format!("const fn f(x: Float) -> Float {{ return {body} }}\nfn main() {{ print(f(0.0)) }}");
            assert_eq!(folded_print_arg(&src), None, "{body}");
        }
    }

    #[test]
    fn declines_to_fold_division_by_zero() {
        let got = folded_print_arg(
            "const fn bad(n: Int) -> Int { return n / 0 }\nfn main() { print(bad(1)) }",
        );
        assert_eq!(got, None);
    }

    #[test]
    fn declines_to_fold_a_nonterminating_loop() {
        let got = folded_print_arg(
            "const fn spin() -> Int { while true { let x = 1 } return 0 }\n\
             fn main() { print(spin()) }",
        );
        assert_eq!(got, None);
    }

    #[test]
    fn declines_to_fold_unbounded_recursion() {
        let got = folded_print_arg(
            "const fn r(n: Int) -> Int { return r(n + 1) }\nfn main() { print(r(0)) }",
        );
        assert_eq!(got, None);
    }

    #[test]
    fn declines_to_fold_a_non_literal_argument() {
        let got = folded_print_arg(
            "const fn d(n: Int) -> Int { return n * 2 }\nfn main() { print(d(x)) }",
        );
        assert_eq!(got, None);
    }

    #[test]
    fn declines_to_fold_mixed_int_and_float_arithmetic() {
        // `Int + Float` panics at runtime, so it must not fold.
        let got = folded_print_arg(
            "const fn m(a: Int, b: Float) -> Float { return a + b }\nfn main() { print(m(1, 2.0)) }",
        );
        assert_eq!(got, None);
    }

    #[test]
    fn folds_string_and_cast_expressions() {
        let got = folded_print_arg(
            "const fn label(n: Int) -> String { return \"n=\" + n as String }\n\
             fn main() { print(label(3)) }",
        );
        assert_eq!(got, Some(Literal::Str("n=3".to_string())));
    }

    #[test]
    fn leaves_a_plain_fn_call_alone() {
        let got = folded_print_arg(
            "fn sq(n: Int) -> Int { return n * n }\nfn main() { print(sq(7)) }",
        );
        assert_eq!(got, None, "only `const fn` calls are folded");
    }

    #[test]
    fn violations_reject_io_and_runtime_calls() {
        let program = parse(
            "fn helper(n: Int) -> Int { return n }\n\
             const fn noisy(n: Int) -> Int { print(n) return helper(n) }",
        );
        let names = const_fn_names(&program);
        let fd = program
            .iter()
            .find_map(|s| match &s.kind {
                StmtKind::Fn(fd) if fd.is_const => Some(fd),
                _ => None,
            })
            .expect("const fn");
        let v = violations(fd, &names);
        assert!(v.iter().any(|m| m.contains("print")), "{v:?}");
        assert!(v.iter().any(|m| m.contains("helper")), "{v:?}");
    }

    #[test]
    fn violations_accept_the_const_subset() {
        let program = parse(
            "const fn f(n: Int) -> Int {\n\
                 let acc = 0\n\
                 let i = 0\n\
                 while i < n { acc = acc + i i = i + 1 if acc > 100 { break } }\n\
                 return acc\n\
             }",
        );
        let names = const_fn_names(&program);
        let fd = program
            .iter()
            .find_map(|s| match &s.kind {
                StmtKind::Fn(fd) => Some(fd),
                _ => None,
            })
            .expect("fn");
        assert!(violations(fd, &names).is_empty());
    }
}
