use super::*;

/// Reports a name bound twice in one pattern (`_` may repeat).
pub(super) fn check_duplicate_bindings(names: &[String], errors: &mut Vec<Diagnostic>, span: Span) {
    let mut seen = std::collections::HashSet::new();
    for n in names {
        if n != "_" && !seen.insert(n.clone()) {
            push_diag(errors, span, format!("`{n}` is bound more than once in one pattern"));
        }
    }
}

/// Whether a literal pattern can possibly match a value of the declared type.
pub(super) fn literal_fits(lit: &Literal, ty: &TypeAnn) -> bool {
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
pub(super) fn bind_pattern(pattern: &Pattern, ty: Option<&TypeAnn>, arm_scope: &mut Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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
pub(super) fn collect_pattern_names(pattern: &Pattern, out: &mut Vec<String>) {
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
pub(super) fn pattern_is_irrefutable(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Binding(_) | Pattern::Wildcard => true,
        Pattern::Tuple(items) => items.iter().all(pattern_is_irrefutable),
        Pattern::Struct { fields, .. } => fields.iter().all(|(_, p)| pattern_is_irrefutable(p)),
        Pattern::Literal(_) | Pattern::EnumVariant { .. } | Pattern::Variant { .. } | Pattern::Fields { .. } | Pattern::Guarded(..) => false,
    }
}

/// Whether `stmts` (not descending into nested `fn`s) contain a
/// `return <value>` and/or a bare `return`.
pub(super) fn collect_returns(stmts: &[Stmt], has_value: &mut bool, has_bare: &mut bool) {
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
pub(super) fn check_try_operand(operand: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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
pub(super) fn main_returns_non_result(stmts: &[Stmt]) -> bool {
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
pub(super) fn is_unit_call(expr: &Expr, scope: &Scope) -> bool {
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
pub(super) fn forbid_unit_value(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
    if is_unit_call(expr, scope) {
        push_diag(errors, span, "this expression produces no value and can't be used as one".to_string());
    }
}

/// Reports any direct child of `expr` that is a no-value expression.
pub(super) fn forbid_unit_operands(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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

/// Reports a binding name that would break the generated Rust.
pub(super) fn check_binding_name(name: &str, what: &str, errors: &mut Vec<Diagnostic>, span: Span) {
    if RUST_RESERVED.contains(&name) {
        push_diag(errors, span, format!(
            "`{name}` can't be used as {what}: it is reserved by the generated Rust — pick another name"
        ));
    }
}

