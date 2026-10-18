// oxidized/src/types.rs
//
// A second, structural type pass that runs AFTER `typecheck::check` has
// accepted a program. `typecheck` works on coarse categories (Int / String /
// Struct ...); this pass tracks full types: `Pair<Int, String>`,
// `Result<Int, String>`, `List<Int>`, tuples, and substitutes generic type
// parameters. It is deliberately conservative: whenever a type cannot be
// determined it becomes `Any`, and `Any` is compatible with everything, so
// the pass only reports errors it can PROVE. It never changes codegen.
//
// Pieces: `Ty` (the type), `subst` / `match_ty` (generic instantiation by
// one-way matching), `compat` (assignability), and `Env` (a bidirectional
// walker: `check(expr, expected)` pushes an expected type down, `synth(expr)`
// computes one bottom-up). Int widens to Float everywhere (the language
// widens at call sites; strict `let` mismatches are the old checker's job).

use crate::ast::*;
use crate::typecheck::Diagnostic;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    /// Unknown: compatible with everything.
    Any,
    /// The type of an expression that never produces a value (`return ...`).
    Never,
    Int,
    Float,
    Str,
    Bool,
    List(Box<Ty>),
    Tuple(Vec<Ty>),
    /// A struct or enum instantiation: name + type arguments.
    Named(String, Vec<Ty>),
    /// A generic type parameter, opaque inside its own definition.
    Param(String),
}

impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ty::Any => write!(f, "Any"),
            Ty::Never => write!(f, "Never"),
            Ty::Int => write!(f, "Int"),
            Ty::Float => write!(f, "Float"),
            Ty::Str => write!(f, "String"),
            Ty::Bool => write!(f, "Bool"),
            Ty::List(e) => {
                if **e == Ty::Any {
                    write!(f, "List")
                } else {
                    write!(f, "List<{e}>")
                }
            }
            Ty::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().map(|t| t.to_string()).collect();
                write!(f, "({})", parts.join(", "))
            }
            Ty::Named(n, a) => {
                if a.is_empty() {
                    write!(f, "{n}")
                } else {
                    let parts: Vec<String> = a.iter().map(|t| t.to_string()).collect();
                    write!(f, "{n}<{}>", parts.join(", "))
                }
            }
            Ty::Param(p) => write!(f, "{p}"),
        }
    }
}

/// Replaces type parameters using `b`. With `unbound_any`, parameters that
/// have no binding become `Any` (instantiating a call); otherwise they stay.
pub fn subst(t: &Ty, b: &HashMap<String, Ty>, unbound_any: bool) -> Ty {
    match t {
        Ty::Param(p) => match b.get(p) {
            Some(x) => x.clone(),
            None => {
                if unbound_any {
                    Ty::Any
                } else {
                    t.clone()
                }
            }
        },
        Ty::List(e) => Ty::List(Box::new(subst(e, b, unbound_any))),
        Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|x| subst(x, b, unbound_any)).collect()),
        Ty::Named(n, a) => Ty::Named(n.clone(), a.iter().map(|x| subst(x, b, unbound_any)).collect()),
        _ => t.clone(),
    }
}

/// Binds type parameters in `pat` by matching it against the concrete `act`.
/// The first binding wins; an `Any` actual never binds.
pub fn match_ty(pat: &Ty, act: &Ty, b: &mut HashMap<String, Ty>) {
    match (pat, act) {
        (Ty::Param(p), a) if !matches!(a, Ty::Any | Ty::Never) => {
            b.entry(p.clone()).or_insert_with(|| a.clone());
        }
        (Ty::List(x), Ty::List(y)) => match_ty(x, y, b),
        (Ty::Tuple(xs), Ty::Tuple(ys)) if xs.len() == ys.len() => {
            for (x, y) in xs.iter().zip(ys) {
                match_ty(x, y, b);
            }
        }
        (Ty::Named(n, xs), Ty::Named(m, ys)) if n == m && xs.len() == ys.len() => {
            for (x, y) in xs.iter().zip(ys) {
                match_ty(x, y, b);
            }
        }
        _ => {}
    }
}

/// Can a value of type `act` be used where `exp` is expected?
pub fn compat(exp: &Ty, act: &Ty) -> bool {
    match (exp, act) {
        (Ty::Any, _) | (_, Ty::Any) | (Ty::Never, _) | (_, Ty::Never) => true,
        (Ty::Param(_), _) | (_, Ty::Param(_)) => true,
        (Ty::Int, Ty::Int) | (Ty::Float, Ty::Float) | (Ty::Str, Ty::Str) | (Ty::Bool, Ty::Bool) => true,
        (Ty::Float, Ty::Int) => true, // widening
        (Ty::List(a), Ty::List(b)) => compat(a, b),
        (Ty::Tuple(a), Ty::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| compat(x, y)),
        (Ty::Named(n, a), Ty::Named(m, b)) => {
            n == m && (a.len() != b.len() || a.iter().zip(b).all(|(x, y)| compat(x, y)))
        }
        _ => false,
    }
}

fn unify(a: Ty, b: Ty) -> Ty {
    match (a, b) {
        (Ty::Never, x) | (x, Ty::Never) => x,
        (x, y) if x == y => x,
        _ => Ty::Any,
    }
}

#[derive(Clone)]
struct Var {
    ty: Ty,
    annotated: bool,
}

struct Env {
    structs: HashMap<String, (Vec<String>, Vec<(String, Option<TypeAnn>)>)>,
    enums: HashMap<String, (Vec<String>, Vec<(String, Vec<TypeAnn>)>)>,
    funcs: HashMap<String, FunctionDef>,
    methods: HashMap<(String, String), FunctionDef>,
    errors: Vec<Diagnostic>,
    scopes: Vec<HashMap<String, Var>>,
    ret: Vec<Option<Ty>>,
    tparams: Vec<Vec<String>>,
    span: Span,
}

fn name_prim(n: &str) -> Option<Ty> {
    Some(match n {
        "Int" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" => Ty::Int,
        "Float" | "f32" | "f64" => Ty::Float,
        "String" | "str" => Ty::Str,
        "Bool" | "bool" => Ty::Bool,
        "List" => Ty::List(Box::new(Ty::Any)),
        _ => return None,
    })
}

impl Env {
    fn err(&mut self, msg: String) {
        let span = if self.span.is_known() { Some(self.span) } else { None };
        self.errors.push(Diagnostic { message: msg, span });
    }

    fn in_tparams(&self, n: &str) -> bool {
        self.tparams.iter().any(|v| v.iter().any(|p| p == n))
    }

    fn arity(&self, n: &str) -> Option<usize> {
        if let Some(s) = self.structs.get(n) {
            return Some(s.0.len());
        }
        self.enums.get(n).map(|e| e.0.len())
    }

    fn ann_to_ty(&mut self, ann: &TypeAnn) -> Ty {
        match ann {
            TypeAnn::Name(n) => {
                if let Some(t) = name_prim(n) {
                    return t;
                }
                if self.in_tparams(n) {
                    return Ty::Param(n.clone());
                }
                match self.arity(n) {
                    Some(k) => Ty::Named(n.clone(), vec![Ty::Any; k]),
                    None => Ty::Any,
                }
            }
            TypeAnn::Tuple(v) => Ty::Tuple(v.iter().map(|a| self.ann_to_ty(a)).collect()),
            TypeAnn::Boxed(i) => self.ann_to_ty(i),
            TypeAnn::Generic { name, args } => {
                let tys: Vec<Ty> = args.iter().map(|a| self.ann_to_ty(a)).collect();
                if name == "List" || name == "Vec" {
                    return Ty::List(Box::new(tys.into_iter().next().unwrap_or(Ty::Any)));
                }
                match self.arity(name) {
                    Some(k) if k == tys.len() => Ty::Named(name.clone(), tys),
                    Some(k) => {
                        self.err(format!(
                            "type `{name}` takes {k} type argument{} but {} {} given",
                            if k == 1 { "" } else { "s" },
                            tys.len(),
                            if tys.len() == 1 { "was" } else { "were" }
                        ));
                        Ty::Any
                    }
                    None => Ty::Any,
                }
            }
        }
    }

    /// Converts an annotation with extra type parameters in scope.
    fn ann_in(&mut self, params: &[String], ann: &TypeAnn) -> Ty {
        self.tparams.push(params.to_vec());
        let t = self.ann_to_ty(ann);
        self.tparams.pop();
        t
    }

    fn declare(&mut self, name: &str, ty: Ty, annotated: bool) {
        let ty = if ty == Ty::Never { Ty::Any } else { ty };
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name.to_string(), Var { ty, annotated });
        }
    }

    fn lookup(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn lookup_mut(&mut self, name: &str) -> Option<&mut Var> {
        self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name))
    }

    // ---------------------------------------------------------------- exprs

    /// Checks `e` against `expected` and returns the type it has (so callers never
    /// need a second `synth` of the same expression: that doubled the work per nesting
    /// level, which made `f(f(f(...)))` exponential).
    fn check(&mut self, e: &Expr, expected: &Ty, ctx: &str) -> Ty {
        match (e, expected) {
            (Expr::EnumInit { enum_name, variant, args }, Ty::Named(en, eargs)) if enum_name == en => {
                if let Some((params, variants)) = self.enums.get(en).cloned() {
                    if let Some((_, payload)) = variants.iter().find(|v| &v.0 == variant) {
                        if payload.len() == args.len() && eargs.len() == params.len() {
                            let binds: HashMap<String, Ty> =
                                params.iter().cloned().zip(eargs.iter().cloned()).collect();
                            for (i, (a, pann)) in args.iter().zip(payload).enumerate() {
                                let pty = self.ann_in(&params, pann);
                                let want = subst(&pty, &binds, true);
                                let c = format!("`{enum_name}::{variant}` payload {}", i + 1);
                                self.check(a, &want, &c);
                            }
                            return expected.clone();
                        }
                    }
                }
            }
            (Expr::StructInit { name, fields }, Ty::Named(sn, sargs)) if name == sn => {
                if let Some((params, decl)) = self.structs.get(sn).cloned() {
                    if sargs.len() == params.len() {
                        let binds: HashMap<String, Ty> =
                            params.iter().cloned().zip(sargs.iter().cloned()).collect();
                        for (fname, fexpr) in fields {
                            if let Some((_, Some(ann))) = decl.iter().find(|d| &d.0 == fname) {
                                let fty = self.ann_in(&params, ann);
                                let want = subst(&fty, &binds, true);
                                let c = format!("field `{sn}.{fname}`");
                                self.check(fexpr, &want, &c);
                            }
                        }
                        return expected.clone();
                    }
                }
            }
            (Expr::List(items), Ty::List(el)) => {
                for it in items {
                    self.check(it, el, "list element");
                }
                return expected.clone();
            }
            (Expr::Tuple(items), Ty::Tuple(ts)) if items.len() == ts.len() => {
                for (i, (it, t)) in items.iter().zip(ts).enumerate() {
                    self.check(it, t, &format!("tuple element {i}"));
                }
                return expected.clone();
            }
            _ => {}
        }
        let actual = self.synth(e);
        if !compat(expected, &actual) {
            let mut msg = if ctx.is_empty() {
                format!("type mismatch: expected {expected} but found {actual}")
            } else {
                format!("type mismatch in {ctx}: expected {expected} but found {actual}")
            };
            if let Ty::Named(n, _) = &actual {
                if (n == "Result" || n == "Option")
                    && matches!(expected, Ty::Int | Ty::Float | Ty::Str | Ty::Bool)
                {
                    msg.push_str(&format!(" (a {n} must be unwrapped: use `unwrap(...)`, `unwrap_or(...)`, or `?`)"));
                }
            }
            self.err(msg);
        }
        actual
    }

    fn builtin_ret(&self, name: &str, args: &[Ty]) -> Option<Ty> {
        let first_payload = |a: Option<&Ty>| match a {
            Some(Ty::Named(n, xs)) if (n == "Result" || n == "Option") && !xs.is_empty() => xs[0].clone(),
            _ => Ty::Any,
        };
        Some(match name {
            "parse_int" => Ty::Named("Result".into(), vec![Ty::Int, Ty::Str]),
            "parse_float" => Ty::Named("Result".into(), vec![Ty::Float, Ty::Str]),
            "unwrap" | "unwrap_or" => first_payload(args.first()),
            "is_ok" | "is_err" | "is_some" | "is_none" => Ty::Bool,
            "len" => Ty::Int,
            "str" => Ty::Str,
            _ => return None,
        })
    }

    fn synth(&mut self, e: &Expr) -> Ty {
        match e {
            Expr::Literal(l) => match l {
                Literal::Int(_) => Ty::Int,
                Literal::Float(_) => Ty::Float,
                Literal::Str(_) => Ty::Str,
                Literal::Bool(_) => Ty::Bool,
                Literal::None => Ty::Any,
            },
            Expr::Ident(n) => self.lookup(n).map(|v| v.ty.clone()).unwrap_or(Ty::Any),
            Expr::Binary { lhs, op, rhs } => {
                let l = self.synth(lhs);
                let r = self.synth(rhs);
                match op {
                    BinOp::And | BinOp::Or | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => Ty::Bool,
                    _ => {
                        if l == r && matches!(l, Ty::Int | Ty::Float | Ty::Str) {
                            l
                        } else {
                            Ty::Any
                        }
                    }
                }
            }
            Expr::Unary { op, expr } => {
                let t = self.synth(expr);
                match op {
                    UnOp::Not => Ty::Bool,
                    UnOp::Neg => {
                        if matches!(t, Ty::Int | Ty::Float) {
                            t
                        } else {
                            Ty::Any
                        }
                    }
                }
            }
            Expr::Call { callee, args } => self.synth_call(callee, args),
            Expr::List(items) => {
                let mut el: Option<Ty> = None;
                for it in items {
                    let t = self.synth(it);
                    el = Some(match el {
                        None => t,
                        Some(prev) => unify(prev, t),
                    });
                }
                Ty::List(Box::new(el.map(|t| if t == Ty::Never { Ty::Any } else { t }).unwrap_or(Ty::Any)))
            }
            Expr::Tuple(items) => Ty::Tuple(items.iter().map(|i| self.synth(i)).collect()),
            Expr::Block(stmts) => self.synth_block(stmts),
            Expr::Index { target, index } => {
                let t = self.synth(target);
                self.synth(index);
                match t {
                    Ty::List(el) => *el,
                    Ty::Str => Ty::Str,
                    _ => Ty::Any,
                }
            }
            Expr::FieldAccess { target, field } => {
                let t = self.synth(target);
                match t {
                    Ty::Named(sn, sargs) => {
                        if let Some((params, decl)) = self.structs.get(&sn).cloned() {
                            if let Some((_, Some(ann))) = decl.iter().find(|d| &d.0 == field) {
                                let fty = self.ann_in(&params, ann);
                                let binds: HashMap<String, Ty> = if sargs.len() == params.len() {
                                    params.iter().cloned().zip(sargs.iter().cloned()).collect()
                                } else {
                                    HashMap::new()
                                };
                                return subst(&fty, &binds, true);
                            }
                        }
                        Ty::Any
                    }
                    Ty::Tuple(ts) => match field.parse::<usize>() {
                        Ok(i) if i < ts.len() => ts[i].clone(),
                        _ => Ty::Any,
                    },
                    _ => Ty::Any,
                }
            }
            Expr::Cast { value, ty } => {
                self.synth(value);
                self.ann_to_ty(ty)
            }
            Expr::StructInit { name, fields } => {
                let Some((params, decl)) = self.structs.get(name).cloned() else {
                    for (_, fe) in fields {
                        self.synth(fe);
                    }
                    return Ty::Any;
                };
                let mut binds: HashMap<String, Ty> = HashMap::new();
                for (fname, fexpr) in fields {
                    let fty = match decl.iter().find(|d| &d.0 == fname) {
                        Some((_, Some(ann))) => self.ann_in(&params, ann),
                        _ => {
                            self.synth(fexpr);
                            continue;
                        }
                    };
                    let want = subst(&fty, &binds, true);
                    let c = format!("field `{name}.{fname}`");
                    let actual = self.check(fexpr, &want, &c);
                    match_ty(&fty, &actual, &mut binds);
                }
                Ty::Named(
                    name.clone(),
                    params.iter().map(|p| binds.get(p).cloned().unwrap_or(Ty::Any)).collect(),
                )
            }
            Expr::MethodCall { receiver, method, args } => {
                let r = self.synth(receiver);
                if let Ty::Named(sn, sargs) = &r {
                    if let (Some(fd), Some((params, _))) =
                        (self.methods.get(&(sn.clone(), method.clone())).cloned(), self.structs.get(sn).cloned())
                    {
                        let mut binds: HashMap<String, Ty> = HashMap::new();
                        if sargs.len() == params.len() {
                            for (p, a) in params.iter().zip(sargs) {
                                if *a != Ty::Any {
                                    binds.insert(p.clone(), a.clone());
                                }
                            }
                        }
                        let mut all_params = params.clone();
                        all_params.extend(fd.type_params.iter().cloned());
                        let ptys: Vec<&(String, Option<TypeAnn>)> =
                            fd.params.iter().filter(|(n, _)| n != "self").collect();
                        let ctxname = format!("`{sn}.{method}`");
                        self.apply_args(&all_params, &ptys, args, &mut binds, &ctxname, &fd);
                        return match &fd.return_type {
                            Some(rt) => {
                                let t = self.ann_in(&all_params, rt);
                                subst(&t, &binds, true)
                            }
                            None => Ty::Any,
                        };
                    }
                }
                for a in args {
                    self.synth(a);
                }
                Ty::Any
            }
            Expr::Lambda { params, body } => {
                self.scopes.push(HashMap::new());
                for p in params {
                    self.declare(p, Ty::Any, false);
                }
                self.ret.push(None);
                for s in body {
                    self.stmt(s);
                }
                self.ret.pop();
                self.scopes.pop();
                Ty::Any
            }
            Expr::EnumInit { enum_name, variant, args } => {
                let Some((params, variants)) = self.enums.get(enum_name).cloned() else {
                    for a in args {
                        self.synth(a);
                    }
                    return Ty::Any;
                };
                let payload = variants.iter().find(|v| &v.0 == variant).map(|v| v.1.clone());
                let mut binds: HashMap<String, Ty> = HashMap::new();
                match payload {
                    Some(p) if p.len() == args.len() => {
                        for (i, (a, pann)) in args.iter().zip(&p).enumerate() {
                            let pty = self.ann_in(&params, pann);
                            let want = subst(&pty, &binds, true);
                            let c = format!("`{enum_name}::{variant}` payload {}", i + 1);
                            let actual = self.check(a, &want, &c);
                            match_ty(&pty, &actual, &mut binds);
                        }
                    }
                    _ => {
                        for a in args {
                            self.synth(a);
                        }
                    }
                }
                Ty::Named(
                    enum_name.clone(),
                    params.iter().map(|p| binds.get(p).cloned().unwrap_or(Ty::Any)).collect(),
                )
            }
            Expr::Match { scrutinee, arms } => {
                let st = self.synth(scrutinee);
                let mut result: Option<Ty> = None;
                for (pat, body) in arms {
                    self.scopes.push(HashMap::new());
                    self.bind_pattern(pat, &st);
                    let t = self.synth(body);
                    self.scopes.pop();
                    result = Some(match result {
                        None => t,
                        Some(prev) => unify(prev, t),
                    });
                }
                result.unwrap_or(Ty::Any)
            }
        }
    }

    fn synth_block(&mut self, stmts: &[Stmt]) -> Ty {
        self.scopes.push(HashMap::new());
        let mut out = Ty::Any;
        let n = stmts.len();
        for (i, s) in stmts.iter().enumerate() {
            let last = i + 1 == n;
            match &s.kind {
                StmtKind::ExprStmt(e) if last => {
                    self.span = s.span;
                    out = self.synth(e);
                }
                StmtKind::Return(_) if last => {
                    self.stmt(s);
                    out = Ty::Never;
                }
                _ => self.stmt(s),
            }
        }
        self.scopes.pop();
        out
    }

    /// Checks call arguments against parameter annotations and binds the
    /// callee's type parameters. Skipped when the counts differ (the old
    /// checker reports that).
    fn apply_args(
        &mut self,
        all_params: &[String],
        ptys: &[&(String, Option<TypeAnn>)],
        args: &[Expr],
        binds: &mut HashMap<String, Ty>,
        who: &str,
        fd: &FunctionDef,
    ) {
        if ptys.len() != args.len() {
            for a in args {
                self.synth(a);
            }
            return;
        }
        let bounded: Vec<String> = fd.bounds.iter().map(|(p, _)| p.clone()).collect();
        for (i, (a, (_, pann))) in args.iter().zip(ptys.iter()).enumerate() {
            let Some(pann) = pann else {
                self.synth(a);
                continue;
            };
            let pty = self.ann_in(all_params, pann);
            let want = subst(&pty, binds, true);
            let c = format!("argument {} of {who}", i + 1);
            let actual = self.check(a, &want, &c);
            match_ty(&pty, &actual, binds);
            binds.retain(|k, _| !bounded.contains(k));
        }
    }

    fn synth_call(&mut self, callee: &Expr, args: &[Expr]) -> Ty {
        if let Expr::Ident(name) = callee {
            // A local variable or parameter shadows a top-level function of the
            // same name: the call goes through the variable, whose type is unknown.
            if self.lookup(name).is_some() {
                for a in args {
                    self.synth(a);
                }
                return Ty::Any;
            }
            if let Some(fd) = self.funcs.get(name).cloned() {
                let ptys: Vec<&(String, Option<TypeAnn>)> = fd.params.iter().collect();
                let mut binds = HashMap::new();
                let who = format!("`{name}`");
                let tp = fd.type_params.clone();
                self.apply_args(&tp, &ptys, args, &mut binds, &who, &fd);
                return match &fd.return_type {
                    Some(rt) => {
                        let t = self.ann_in(&tp, rt);
                        subst(&t, &binds, true)
                    }
                    None => Ty::Any,
                };
            }
            let atys: Vec<Ty> = args.iter().map(|a| self.synth(a)).collect();
            return self.builtin_ret(name, &atys).unwrap_or(Ty::Any);
        }
        self.synth(callee);
        for a in args {
            self.synth(a);
        }
        Ty::Any
    }

    // ------------------------------------------------------------- patterns

    fn variant_payload(&mut self, variant: &str, st: &Ty) -> Option<Vec<Ty>> {
        let (en, eargs) = match st {
            Ty::Named(n, a) if self.enums.contains_key(n) => (n.clone(), a.clone()),
            Ty::Any => {
                let hits: Vec<String> = self
                    .enums
                    .iter()
                    .filter(|(_, (_, vs))| vs.iter().any(|v| v.0 == variant))
                    .map(|(k, _)| k.clone())
                    .collect();
                if hits.len() == 1 {
                    (hits[0].clone(), vec![])
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let (params, variants) = self.enums.get(&en).cloned()?;
        let payload = variants.iter().find(|v| v.0 == variant)?.1.clone();
        let binds: HashMap<String, Ty> = if eargs.len() == params.len() {
            params.iter().cloned().zip(eargs.iter().cloned()).collect()
        } else {
            HashMap::new()
        };
        Some(
            payload
                .iter()
                .map(|a| {
                    let t = self.ann_in(&params, a);
                    subst(&t, &binds, true)
                })
                .collect(),
        )
    }

    fn bind_pattern(&mut self, pat: &Pattern, st: &Ty) {
        match pat {
            Pattern::Wildcard | Pattern::Literal(_) => {}
            Pattern::Binding(n) => self.declare(n, st.clone(), false),
            Pattern::EnumVariant { variant, bindings, .. } => {
                let tys = self.variant_payload(variant, st);
                for (i, b) in bindings.iter().enumerate() {
                    let t = tys.as_ref().and_then(|v| v.get(i).cloned()).unwrap_or(Ty::Any);
                    self.declare(b, t, false);
                }
            }
            Pattern::Variant { variant, subs, .. } => {
                let tys = self.variant_payload(variant, st);
                for (i, p) in subs.iter().enumerate() {
                    let t = tys.as_ref().and_then(|v| v.get(i).cloned()).unwrap_or(Ty::Any);
                    self.bind_pattern(p, &t);
                }
            }
            Pattern::Tuple(ps) => {
                for (i, p) in ps.iter().enumerate() {
                    let t = match st {
                        Ty::Tuple(ts) if ts.len() == ps.len() => ts[i].clone(),
                        _ => Ty::Any,
                    };
                    self.bind_pattern(p, &t);
                }
            }
            Pattern::Struct { name, fields } => {
                for (f, p) in fields {
                    let mut t = Ty::Any;
                    if let (Some((params, decl)), Ty::Named(sn, sargs)) = (self.structs.get(name).cloned(), st) {
                        if sn == name && sargs.len() == params.len() {
                            if let Some((_, Some(ann))) = decl.iter().find(|d| &d.0 == f) {
                                let ft = self.ann_in(&params, ann);
                                let binds: HashMap<String, Ty> =
                                    params.iter().cloned().zip(sargs.iter().cloned()).collect();
                                t = subst(&ft, &binds, true);
                            }
                        }
                    }
                    self.bind_pattern(p, &t);
                }
            }
            Pattern::Fields { fields, .. } => {
                for (_, p) in fields {
                    self.bind_pattern(p, &Ty::Any);
                }
            }
            Pattern::Guarded(p, g) => {
                self.bind_pattern(p, st);
                self.synth(g);
            }
        }
    }

    // ----------------------------------------------------------- statements

    fn walk_block(&mut self, stmts: &[Stmt]) {
        self.scopes.push(HashMap::new());
        for s in stmts {
            self.stmt(s);
        }
        self.scopes.pop();
    }

    fn check_fn(&mut self, fd: &FunctionDef, extra: &[String], self_ty: Option<Ty>) {
        if fd.is_native || fd.is_mock && fd.body.is_empty() {
            return;
        }
        let mut tps = extra.to_vec();
        tps.extend(fd.type_params.iter().cloned());
        self.tparams.push(tps.clone());
        self.scopes.push(HashMap::new());
        for (pn, pa) in &fd.params {
            if pn == "self" {
                if let Some(t) = &self_ty {
                    self.declare("self", t.clone(), true);
                    continue;
                }
            }
            let t = match pa {
                Some(a) => self.ann_to_ty(a),
                None => Ty::Any,
            };
            self.declare(pn, t, pa.is_some());
        }
        let rt = fd.return_type.as_ref().map(|a| self.ann_to_ty(a));
        self.ret.push(rt);
        for s in &fd.body {
            self.stmt(s);
        }
        self.ret.pop();
        self.scopes.pop();
        self.tparams.pop();
    }

    fn stmt(&mut self, s: &Stmt) {
        self.span = s.span;
        match &s.kind {
            StmtKind::Let { name, ty, value } => match ty {
                Some(a) => {
                    let t = self.ann_to_ty(a);
                    self.check(value, &t, "");
                    self.declare(name, t, true);
                }
                None => {
                    let t = self.synth(value);
                    self.declare(name, t, false);
                }
            },
            StmtKind::Assign { name, value } => {
                let known = self.lookup(name).cloned();
                match known {
                    Some(v) if v.annotated => {
                        self.check(value, &v.ty, "");
                    }
                    Some(v) => {
                        let t = self.synth(value);
                        if t != v.ty {
                            if let Some(slot) = self.lookup_mut(name) {
                                slot.ty = Ty::Any;
                            }
                        }
                    }
                    None => {
                        self.synth(value);
                    }
                }
            }
            StmtKind::FieldAssign { target, field, value } => {
                let probe = Expr::FieldAccess { target: target.clone(), field: field.clone() };
                let want = self.synth(&probe);
                self.check(value, &want, "");
            }
            StmtKind::IndexAssign { target, index, value } => {
                self.synth(target);
                self.synth(index);
                self.synth(value);
            }
            StmtKind::Fn(fd) => self.check_fn(fd, &[], None),
            StmtKind::Return(opt) => {
                if let Some(e) = opt {
                    match self.ret.last().cloned() {
                        Some(Some(t)) => {
                            let is_try = matches!(e, Expr::EnumInit { enum_name, variant, args }
                                if enum_name == "Result" && variant == "Err"
                                    && matches!(args.first(), Some(Expr::Ident(n)) if n == "__try_e"));
                            let not_result = !matches!(&t, Ty::Named(n, _) if n == "Result") && !matches!(&t, Ty::Any | Ty::Param(_) | Ty::Never);
                            if is_try && not_result {
                                self.err(format!("`?` can only be used in a function that returns Result, but this function returns {t}"));
                            } else {
                                self.check(e, &t, "return value");
                            }
                        }
                        _ => {
                            self.synth(e);
                        }
                    }
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                self.synth(cond);
                self.walk_block(then_block);
                if let Some(eb) = else_block {
                    self.walk_block(eb);
                }
            }
            StmtKind::While { cond, body } => {
                self.synth(cond);
                self.walk_block(body);
            }
            StmtKind::For { var, iterable, body } => {
                let it = self.synth(iterable);
                self.scopes.push(HashMap::new());
                let el = match it {
                    Ty::List(e) => *e,
                    Ty::Str => Ty::Str,
                    _ => Ty::Any,
                };
                self.declare(var, el, false);
                for b in body {
                    self.stmt(b);
                }
                self.scopes.pop();
            }
            StmtKind::StructDef(sd) => {
                let fields: Vec<TypeAnn> = sd.fields.iter().filter_map(|(_, a)| a.clone()).collect();
                for a in &fields {
                    self.ann_in(&sd.type_params, a);
                }
            }
            StmtKind::EnumDef { type_params, variants, .. } => {
                for (_, payload) in variants {
                    for a in payload {
                        self.ann_in(type_params, a);
                    }
                }
            }
            StmtKind::ImplBlock { struct_name, methods } | StmtKind::ImplTraitFor { struct_name, methods, .. } => {
                let params = self.structs.get(struct_name).map(|s| s.0.clone()).unwrap_or_default();
                let self_ty = if self.structs.contains_key(struct_name) {
                    Some(Ty::Named(struct_name.clone(), params.iter().map(|p| Ty::Param(p.clone())).collect()))
                } else {
                    None
                };
                for m in methods {
                    self.span = s.span;
                    self.check_fn(m, &params, self_ty.clone());
                }
            }
            StmtKind::ExprStmt(e) => {
                self.synth(e);
            }
            StmtKind::TraitDef { .. } | StmtKind::Break | StmtKind::Continue | StmtKind::Import { .. } => {}
        }
    }
}

/// Runs the structural type pass over a program that already passed
/// `typecheck::check`. Returns only errors it can prove.
pub fn check(program: &[Stmt]) -> Vec<Diagnostic> {
    let mut env = Env {
        structs: HashMap::new(),
        enums: HashMap::new(),
        funcs: HashMap::new(),
        methods: HashMap::new(),
        errors: Vec::new(),
        scopes: vec![HashMap::new()],
        ret: Vec::new(),
        tparams: Vec::new(),
        span: Span::default(),
    };
    env.enums.insert(
        "Result".into(),
        (
            vec!["T".into(), "E".into()],
            vec![
                ("Ok".into(), vec![TypeAnn::Name("T".into())]),
                ("Err".into(), vec![TypeAnn::Name("E".into())]),
            ],
        ),
    );
    env.enums.insert(
        "Option".into(),
        (
            vec!["T".into()],
            vec![("Some".into(), vec![TypeAnn::Name("T".into())]), ("None".into(), vec![])],
        ),
    );
    for s in program {
        match &s.kind {
            StmtKind::StructDef(sd) => {
                env.structs.insert(sd.name.clone(), (sd.type_params.clone(), sd.fields.clone()));
            }
            StmtKind::EnumDef { name, type_params, variants, .. } => {
                env.enums.insert(name.clone(), (type_params.clone(), variants.clone()));
            }
            StmtKind::Fn(fd) => {
                env.funcs.insert(fd.name.clone(), fd.clone());
            }
            StmtKind::ImplBlock { struct_name, methods } | StmtKind::ImplTraitFor { struct_name, methods, .. } => {
                for m in methods {
                    env.methods.insert((struct_name.clone(), m.name.clone()), m.clone());
                }
            }
            _ => {}
        }
    }
    for s in program {
        env.stmt(s);
    }
    let mut seen = std::collections::HashSet::new();
    env.errors.retain(|d| {
        let key = (d.message.clone(), d.span.map(|s| (s.line, s.col, s.file)));
        seen.insert(key)
    });
    env.errors
}
