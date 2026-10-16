// oxidized/src/patterns.rs
// Nested patterns and struct-style enum variants.
//
// Two independent pieces live here, both kept out of the big modules so they
// merge cleanly:
//
// * `resolve` — a pass that runs right after parsing/import splicing and
//   before the checker. It knows every `enum` and `struct`, so it can turn
//   what the parser could only guess at into canonical forms:
//     - `E::V(field: expr)` (parsed as a struct construction) -> a positional
//       `Expr::EnumInit` in declaration order;
//     - `E::V { field, other: pat, .. }` / `Name { x, y: 0 }` patterns ->
//       positional `Variant` patterns / `Struct` patterns;
//     - `Name(p, q)` where `Name` is a struct and not a variant -> `Struct`.
//   After it runs, nothing downstream sees field-named variants.
// * `exhaustive` / `unreachable_arms` — the match-coverage algorithm (a
//   standard "usefulness" matrix check) over nested patterns.

use std::collections::HashMap;

use crate::ast::{Expr, FunctionDef, Literal, Pattern, Stmt, StmtKind, TypeAnn};

type EnumDefs = HashMap<String, (Vec<(String, Vec<TypeAnn>)>, Vec<(String, Vec<String>)>)>;

struct Env {
    enums: EnumDefs,
    structs: HashMap<String, Vec<String>>,
}

impl Env {
    /// Does any enum declare a variant called `name`?
    fn is_variant(&self, name: &str) -> bool {
        self.enums.values().any(|(vs, _)| vs.iter().any(|(v, _)| v == name))
    }
}

/// Rewrites field-named variant constructions/patterns and struct patterns
/// into their positional forms. Returns a message per problem found.
pub fn resolve(program: &mut [Stmt]) -> Vec<String> {
    let mut env = Env { enums: HashMap::new(), structs: HashMap::new() };
    collect_decls(program, &mut env);
    let mut errs = Vec::new();
    walk_stmts(program, &env, &mut errs);
    errs
}

fn collect_decls(stmts: &[Stmt], env: &mut Env) {
    for s in stmts {
        match &s.kind {
            StmtKind::EnumDef { name, variants, variant_fields, .. } => {
                env.enums.insert(name.clone(), (variants.clone(), variant_fields.clone()));
            }
            StmtKind::StructDef(sd) => {
                env.structs.insert(sd.name.clone(), sd.fields.iter().map(|(n, _)| n.clone()).collect());
            }
            _ => {}
        }
    }
}

fn walk_stmts(stmts: &mut [Stmt], env: &Env, errs: &mut Vec<String>) {
    for s in stmts {
        let at = if s.span.is_known() { format!(" at line {}, col {}", s.span.line, s.span.col) } else { String::new() };
        let mut local = Vec::new();
        walk_stmt_kind(&mut s.kind, env, &mut local);
        errs.extend(local.into_iter().map(|e| format!("{e}{at}")));
    }
}

fn walk_fn(fd: &mut FunctionDef, env: &Env, errs: &mut Vec<String>) {
    walk_stmts(&mut fd.body, env, errs);
}

fn walk_stmt_kind(kind: &mut StmtKind, env: &Env, errs: &mut Vec<String>) {
    match kind {
        StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } | StmtKind::ExprStmt(value) => walk_expr(value, env, errs),
        StmtKind::Return(Some(e)) => walk_expr(e, env, errs),
        StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        StmtKind::FieldAssign { target, value, .. } => {
            walk_expr(target, env, errs);
            walk_expr(value, env, errs);
        }
        StmtKind::IndexAssign { target, index, value } => {
            walk_expr(target, env, errs);
            walk_expr(index, env, errs);
            walk_expr(value, env, errs);
        }
        StmtKind::Fn(fd) => walk_fn(fd, env, errs),
        StmtKind::If { cond, then_block, else_block } => {
            walk_expr(cond, env, errs);
            walk_stmts(then_block, env, errs);
            if let Some(eb) = else_block {
                walk_stmts(eb, env, errs);
            }
        }
        StmtKind::While { cond, body } => {
            walk_expr(cond, env, errs);
            walk_stmts(body, env, errs);
        }
        StmtKind::For { iterable, body, .. } => {
            walk_expr(iterable, env, errs);
            walk_stmts(body, env, errs);
        }
        StmtKind::ImplBlock { methods, .. } | StmtKind::ImplTraitFor { methods, .. } | StmtKind::TraitDef { methods, .. } => {
            for fd in methods {
                walk_fn(fd, env, errs);
            }
        }
        StmtKind::StructDef(_) | StmtKind::EnumDef { .. } | StmtKind::Import { .. } => {}
    }
}

fn walk_expr(expr: &mut Expr, env: &Env, errs: &mut Vec<String>) {
    match expr {
        Expr::Literal(_) | Expr::Ident(_) => {}
        Expr::Binary { lhs, rhs, .. } => {
            walk_expr(lhs, env, errs);
            walk_expr(rhs, env, errs);
        }
        Expr::Call { callee, args } => {
            walk_expr(callee, env, errs);
            args.iter_mut().for_each(|a| walk_expr(a, env, errs));
        }
        Expr::List(items) | Expr::Tuple(items) => items.iter_mut().for_each(|a| walk_expr(a, env, errs)),
        Expr::Block(stmts) => walk_stmts(stmts, env, errs),
        Expr::Lambda { body, .. } => walk_stmts(body, env, errs),
        Expr::Unary { expr: inner, .. } | Expr::Cast { value: inner, .. } | Expr::FieldAccess { target: inner, .. } => {
            walk_expr(inner, env, errs)
        }
        Expr::Index { target, index } => {
            walk_expr(target, env, errs);
            walk_expr(index, env, errs);
        }
        Expr::MethodCall { receiver, args, .. } => {
            walk_expr(receiver, env, errs);
            args.iter_mut().for_each(|a| walk_expr(a, env, errs));
        }
        Expr::EnumInit { enum_name, variant, args } => {
            args.iter_mut().for_each(|a| walk_expr(a, env, errs));
            if let Some((_, vf)) = env.enums.get(enum_name.as_str()) {
                if vf.iter().any(|(v, _)| v == variant) {
                    errs.push(format!(
                        "variant `{enum_name}::{variant}` has named fields; construct it as `{enum_name}::{variant}(field: value, ...)`"
                    ));
                }
            }
        }
        Expr::StructInit { fields, .. } => {
            fields.iter_mut().for_each(|(_, v)| walk_expr(v, env, errs));
            rewrite_variant_init(expr, env, errs);
        }
        Expr::Match { scrutinee, arms } => {
            walk_expr(scrutinee, env, errs);
            for (pat, body) in arms {
                resolve_pattern(pat, env, errs);
                walk_pattern_guard(pat, env, errs);
                walk_expr(body, env, errs);
            }
        }
    }
}

fn walk_pattern_guard(pat: &mut Pattern, env: &Env, errs: &mut Vec<String>) {
    if let Pattern::Guarded(_, g) = pat {
        walk_expr(g, env, errs);
    }
}

/// `E::V(a: 1, b: 2)` -> `EnumInit` with the arguments in declaration order.
fn rewrite_variant_init(expr: &mut Expr, env: &Env, errs: &mut Vec<String>) {
    let Expr::StructInit { name, fields } = expr else { return };
    let Some((ename, vname)) = name.split_once("::") else { return };
    let Some((variants, vfields)) = env.enums.get(ename) else { return };
    let (ename, vname) = (ename.to_string(), vname.to_string());
    if !variants.iter().any(|(v, _)| v == &vname) {
        errs.push(format!("enum `{ename}` has no variant `{vname}`"));
        return;
    }
    let Some((_, declared)) = vfields.iter().find(|(v, _)| v == &vname) else {
        errs.push(format!(
            "variant `{ename}::{vname}` has a positional payload; construct it as `{ename}::{vname}(value, ...)`, not with `field: value`"
        ));
        return;
    };
    let mut args = Vec::new();
    for (i, (f, _)) in fields.iter().enumerate() {
        if !declared.contains(f) {
            errs.push(format!("variant `{ename}::{vname}` has no field `{f}` (fields: {})", declared.join(", ")));
        } else if fields[..i].iter().any(|(g, _)| g == f) {
            errs.push(format!("field `{f}` is given twice in `{ename}::{vname}(...)`"));
        }
    }
    for d in declared {
        match fields.iter().position(|(f, _)| f == d) {
            Some(i) => args.push(fields[i].1.clone()),
            None => errs.push(format!("missing field `{d}` in `{ename}::{vname}(...)`")),
        }
    }
    if args.len() == declared.len() {
        *expr = Expr::EnumInit { enum_name: ename, variant: vname, args };
    }
}

fn is_simple_sub(p: &Pattern) -> bool {
    matches!(p, Pattern::Binding(_) | Pattern::Wildcard)
}

/// Canonicalizes `Variant` with only name/`_` payloads back to the flat form
/// the checker has always understood.
fn make_variant(variant: String, subs: Vec<Pattern>, enum_name: Option<String>) -> Pattern {
    if subs.iter().all(is_simple_sub) {
        let bindings = subs
            .iter()
            .map(|p| match p {
                Pattern::Binding(n) => n.clone(),
                _ => "_".to_string(),
            })
            .collect();
        Pattern::EnumVariant { variant, bindings, enum_name }
    } else {
        Pattern::Variant { variant, subs, enum_name }
    }
}

fn resolve_pattern(pat: &mut Pattern, env: &Env, errs: &mut Vec<String>) {
    match pat {
        Pattern::Wildcard | Pattern::Binding(_) | Pattern::Literal(_) => {}
        Pattern::Tuple(items) => items.iter_mut().for_each(|p| resolve_pattern(p, env, errs)),
        Pattern::Guarded(inner, _) => resolve_pattern(inner, env, errs),
        Pattern::Struct { fields, .. } => fields.iter_mut().for_each(|(_, p)| resolve_pattern(p, env, errs)),
        Pattern::Variant { subs, .. } => {
            subs.iter_mut().for_each(|p| resolve_pattern(p, env, errs));
            positional_to_struct(pat, env, errs);
        }
        Pattern::EnumVariant { .. } => positional_to_struct(pat, env, errs),
        Pattern::Fields { enum_name, name, fields, rest } => {
            fields.iter_mut().for_each(|(_, p)| resolve_pattern(p, env, errs));
            let (enum_name, name, rest) = (enum_name.clone(), name.clone(), *rest);
            let given = std::mem::take(fields);
            match resolve_fields(enum_name.as_deref(), &name, given, rest, env, errs) {
                Some(p) => *pat = p,
                None => *pat = Pattern::Wildcard,
            }
        }
    }
}

/// `Name(p, q)` with `Name` a struct (and no enum variant of that name).
fn positional_to_struct(pat: &mut Pattern, env: &Env, errs: &mut Vec<String>) {
    let (name, subs): (String, Vec<Pattern>) = match pat {
        Pattern::EnumVariant { variant, bindings, .. } => (
            variant.clone(),
            bindings.iter().map(|b| if b == "_" { Pattern::Wildcard } else { Pattern::Binding(b.clone()) }).collect(),
        ),
        Pattern::Variant { variant, subs, .. } => (variant.clone(), subs.clone()),
        _ => return,
    };
    if env.is_variant(&name) {
        return;
    }
    let Some(declared) = env.structs.get(&name) else { return };
    if declared.len() != subs.len() {
        errs.push(format!(
            "struct pattern `{name}` has {} sub-pattern(s), but the struct has {} field(s)",
            subs.len(),
            declared.len()
        ));
        *pat = Pattern::Wildcard;
        return;
    }
    *pat = Pattern::Struct { name, fields: declared.iter().cloned().zip(subs).collect() };
}

fn resolve_fields(
    enum_name: Option<&str>,
    name: &str,
    given: Vec<(String, Pattern)>,
    rest: bool,
    env: &Env,
    errs: &mut Vec<String>,
) -> Option<Pattern> {
    // Which declaration is meant? A struct-style variant, or a struct.
    let mut variant_decls: Vec<(&str, &Vec<String>)> = Vec::new();
    for (en, (_, vfs)) in &env.enums {
        if enum_name.is_some_and(|q| q != en) {
            continue;
        }
        if let Some((_, fs)) = vfs.iter().find(|(v, _)| v == name) {
            variant_decls.push((en.as_str(), fs));
        }
    }
    let (declared, what, is_variant) = if let Some((en, fs)) = variant_decls.first() {
        if variant_decls.iter().any(|(_, f)| f != fs) {
            errs.push(format!("`{name} {{ .. }}` is ambiguous: several enums declare a struct-style variant `{name}` — write `Enum::{name} {{ .. }}`"));
            return None;
        }
        (*fs, format!("variant `{en}::{name}`"), true)
    } else if enum_name.is_none() && env.structs.contains_key(name) {
        (&env.structs[name], format!("struct `{name}`"), false)
    } else if let Some(q) = enum_name {
        if let Some((vs, _)) = env.enums.get(q) {
            if vs.iter().any(|(v, _)| v == name) {
                errs.push(format!("variant `{q}::{name}` has a positional payload; match it as `{q}::{name}(p, ...)`, not with `{{ field }}`"));
            } else {
                errs.push(format!("enum `{q}` has no variant `{name}`"));
            }
        } else {
            errs.push(format!("unknown enum `{q}` in pattern"));
        }
        return None;
    } else {
        errs.push(format!("unknown struct or struct-style variant `{name}` in pattern"));
        return None;
    };
    for (f, _) in &given {
        if !declared.contains(f) {
            errs.push(format!("{what} has no field `{f}` (fields: {})", declared.join(", ")));
            return None;
        }
    }
    let mut subs = Vec::new();
    for d in declared {
        match given.iter().find(|(f, _)| f == d) {
            Some((_, p)) => subs.push((d.clone(), p.clone())),
            None if rest => subs.push((d.clone(), Pattern::Wildcard)),
            None => {
                errs.push(format!("pattern for {what} is missing field `{d}` (list it, or end the pattern with `..`)"));
                return None;
            }
        }
    }
    Some(if is_variant {
        make_variant(name.to_string(), subs.into_iter().map(|(_, p)| p).collect(), enum_name.map(str::to_string))
    } else {
        Pattern::Struct { name: name.to_string(), fields: subs }
    })
}

// ---------------------------------------------------------------------------
// Coverage
// ---------------------------------------------------------------------------

pub type EnumMap = HashMap<String, Vec<(String, Vec<TypeAnn>)>>;

#[derive(Debug, Clone, PartialEq)]
enum Ctor {
    Variant(String),
    Tuple(usize),
    Struct(String),
    Lit(String),
}

#[derive(Debug, Clone, PartialEq)]
enum P {
    Wild,
    Ctor(Ctor, Vec<P>),
}

/// The abstract shape of a pattern; `None` for a guarded arm (which never
/// counts towards coverage).
fn abstract_pat(p: &Pattern) -> Option<P> {
    Some(match p {
        Pattern::Wildcard | Pattern::Binding(_) => P::Wild,
        Pattern::EnumVariant { variant, bindings, .. } => P::Ctor(Ctor::Variant(variant.clone()), vec![P::Wild; bindings.len()]),
        Pattern::Variant { variant, subs, .. } => {
            P::Ctor(Ctor::Variant(variant.clone()), subs.iter().map(abstract_pat).collect::<Option<_>>()?)
        }
        Pattern::Tuple(items) => P::Ctor(Ctor::Tuple(items.len()), items.iter().map(abstract_pat).collect::<Option<_>>()?),
        Pattern::Struct { name, fields } => {
            P::Ctor(Ctor::Struct(name.clone()), fields.iter().map(|(_, p)| abstract_pat(p)).collect::<Option<_>>()?)
        }
        Pattern::Literal(l) => P::Ctor(Ctor::Lit(format!("{l:?}")), vec![]),
        Pattern::Guarded(..) => return None,
        // Unresolved forms only occur after a reported error.
        Pattern::Fields { .. } => P::Wild,
    })
}

/// Every unguarded arm's abstract pattern, in order.
fn rows_of(pats: &[&Pattern]) -> Vec<Vec<P>> {
    pats.iter().filter_map(|p| abstract_pat(p)).map(|p| vec![p]).collect()
}

fn enum_of_variant<'a>(enums: &'a EnumMap, ty: &Option<TypeAnn>, variant: &str) -> Option<(&'a str, &'a Vec<(String, Vec<TypeAnn>)>)> {
    if let Some(t) = ty {
        if let Some((n, vs)) = enums.get_key_value(t.base_name()) {
            return Some((n.as_str(), vs));
        }
    }
    let mut found = enums.iter().filter(|(_, vs)| vs.iter().any(|(v, _)| v == variant));
    let first = found.next()?;
    if found.next().is_some() {
        return None;
    }
    Some((first.0.as_str(), first.1))
}

fn fmt_ctor(c: &Ctor, enum_name: Option<&str>, subs: &[String]) -> String {
    let args = subs.join(", ");
    match c {
        Ctor::Variant(v) => {
            let q = enum_name.map(|e| format!("{e}::")).unwrap_or_default();
            if subs.is_empty() { format!("{q}{v}()") } else { format!("{q}{v}({args})") }
        }
        Ctor::Tuple(_) => format!("({args})"),
        Ctor::Struct(n) => format!("{n}({args})"),
        Ctor::Lit(l) => l.clone(),
    }
}

/// Witnesses (one text per column) of value vectors no row matches. Empty
/// when `rows` cover everything. Capped so a hopeless match stays readable.
fn uncovered(rows: &[Vec<P>], tys: &[Option<TypeAnn>], enums: &EnumMap, limit: usize) -> Vec<Vec<String>> {
    if tys.is_empty() {
        return if rows.is_empty() { vec![vec![]] } else { vec![] };
    }
    let rest_tys = &tys[1..];
    let heads: Vec<(&Ctor, usize)> = rows
        .iter()
        .filter_map(|r| match &r[0] {
            P::Ctor(c, subs) => Some((c, subs.len())),
            P::Wild => None,
        })
        .collect();
    let default_rows = || -> Vec<Vec<P>> { rows.iter().filter(|r| r[0] == P::Wild).map(|r| r[1..].to_vec()).collect() };
    let prepend = |head: String, ws: Vec<Vec<String>>| -> Vec<Vec<String>> {
        ws.into_iter()
            .map(|mut w| {
                w.insert(0, head.clone());
                w
            })
            .collect()
    };
    let Some(&(first, _)) = heads.first() else {
        return prepend("_".into(), uncovered(&default_rows(), rest_tys, enums, limit));
    };

    // The complete constructor set for this column, when it's finite and known.
    let signature: Option<(Option<String>, Vec<(Ctor, Vec<Option<TypeAnn>>)>)> = match first {
        Ctor::Variant(v) => enum_of_variant(enums, &tys[0], v).map(|(en, vs)| {
            (
                Some(en.to_string()),
                vs.iter().map(|(n, payload)| (Ctor::Variant(n.clone()), payload.iter().cloned().map(Some).collect())).collect(),
            )
        }),
        Ctor::Tuple(n) => {
            let sub_tys = match &tys[0] {
                Some(TypeAnn::Tuple(ts)) if ts.len() == *n => ts.iter().cloned().map(Some).collect(),
                _ => vec![None; *n],
            };
            Some((None, vec![(Ctor::Tuple(*n), sub_tys)]))
        }
        Ctor::Struct(name) => {
            let arity = heads.iter().find(|(c, _)| *c == first).map(|(_, a)| *a).unwrap_or(0);
            Some((None, vec![(Ctor::Struct(name.clone()), vec![None; arity])]))
        }
        Ctor::Lit(l) => {
            if l == "Bool(true)" || l == "Bool(false)" {
                Some((None, vec![(Ctor::Lit("Bool(true)".into()), vec![]), (Ctor::Lit("Bool(false)".into()), vec![])]))
            } else {
                None
            }
        }
    };
    let Some((enum_name, ctors)) = signature else {
        // Infinite domain (ints, strings, ...) or an unresolvable variant:
        // only a catch-all row can cover the rest.
        if matches!(first, Ctor::Variant(_)) {
            // Unknown enum for this variant name: can't prove anything, and
            // can't disprove it either — assume covered.
            return vec![];
        }
        return prepend("_".into(), uncovered(&default_rows(), rest_tys, enums, limit));
    };
    let mut out: Vec<Vec<String>> = Vec::new();
    for (c, sub_tys) in ctors {
        let arity = sub_tys.len();
        let specialized: Vec<Vec<P>> = rows
            .iter()
            .filter_map(|r| match &r[0] {
                P::Ctor(rc, subs) if *rc == c && subs.len() == arity => {
                    Some(subs.iter().cloned().chain(r[1..].iter().cloned()).collect())
                }
                P::Wild => Some(std::iter::repeat_n(P::Wild, arity).chain(r[1..].iter().cloned()).collect()),
                _ => None,
            })
            .collect();
        let new_tys: Vec<Option<TypeAnn>> = sub_tys.iter().cloned().chain(rest_tys.iter().cloned()).collect();
        for w in uncovered(&specialized, &new_tys, enums, limit) {
            let (inner, rest) = w.split_at(arity);
            let head = fmt_ctor(&c, enum_name.as_deref(), inner);
            let mut full = vec![head];
            full.extend(rest.iter().cloned());
            out.push(full);
            if out.len() >= limit {
                return out;
            }
        }
    }
    out
}

/// Cases of the enum `enum_name` that `arms` leave uncovered, as pattern
/// texts (`Opt::Some(Pair::Two(_, _))`). Empty when the match is exhaustive.
/// Guarded arms are ignored (a guard can fail).
pub fn uncovered_cases(enums: &EnumMap, enum_name: &str, arms: &[&Pattern]) -> Vec<String> {
    let rows = rows_of(arms);
    uncovered(&rows, &[Some(TypeAnn::Name(enum_name.to_string()))], enums, 8)
        .into_iter()
        .map(|mut w| w.remove(0))
        .collect()
}

/// Witnesses for a tuple scrutinee whose columns have the given types
/// (enum names or `Bool`): the combinations `arms` leave uncovered, as
/// pattern texts. Empty when the match is exhaustive.
pub fn uncovered_tuple_cases(enums: &EnumMap, column_types: Vec<TypeAnn>, arms: &[&Pattern]) -> Vec<String> {
    let rows = rows_of(arms);
    uncovered(&rows, &[Some(TypeAnn::Tuple(column_types))], enums, 8)
        .into_iter()
        .map(|mut w| w.remove(0))
        .collect()
}

/// Indexes of arms that can never run, with the reason: an exact repeat of
/// an earlier unguarded arm's shape, or any arm after an unguarded catch-all.
pub fn unreachable_arms(arms: &[&Pattern]) -> Vec<(usize, &'static str)> {
    let mut out = Vec::new();
    let mut seen: Vec<P> = Vec::new();
    let mut catch_all = false;
    for (i, p) in arms.iter().enumerate() {
        let a = abstract_pat(p);
        if catch_all {
            out.push((i, "comes after an arm that matches everything"));
        } else if let Some(a) = &a {
            if seen.contains(a) {
                out.push((i, "repeats an earlier arm"));
            }
        }
        if let Some(a) = a {
            if is_irrefutable(&a) {
                catch_all = true;
            }
            seen.push(a);
        }
    }
    out
}

fn is_irrefutable(p: &P) -> bool {
    match p {
        P::Wild => true,
        P::Ctor(Ctor::Tuple(_), subs) | P::Ctor(Ctor::Struct(_), subs) => subs.iter().all(is_irrefutable),
        _ => false,
    }
}

/// True when a literal pattern is a boolean — used by callers that want to
/// skip literal checks.
pub fn is_bool_lit(l: &Literal) -> bool {
    matches!(l, Literal::Bool(_))
}
