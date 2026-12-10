use super::*;

/// `span` is the enclosing statement's span — checks stay statement-granular
/// (see `check_stmt`) rather than tracking a span per-expression.
/// Validates the container of an assignment into a nested place
/// (`g[i][j] = v`, `o.p.x = v`): it must be rooted at a declared, untyped (or
/// `List`-free dynamic) variable — not a call result — since the generated
/// code takes a mutable reference down the path from that variable.
pub(super) fn check_place(target: &Expr, what: &str, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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
pub(super) fn root_step_is_field(expr: &Expr) -> bool {
    match expr {
        Expr::FieldAccess { target, .. } => matches!(target.as_ref(), Expr::Ident(_)) || root_step_is_field(target),
        Expr::Index { target, .. } => root_step_is_field(target),
        _ => false,
    }
}

pub(super) fn check_expr(expr: &Expr, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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

/// Checks one use of an overloadable operator whose left operand is a
/// struct: the struct has to define the operator's method (dispatch is on
/// the left operand alone), and the right operand has to fit its declared
/// parameter type. The method's own declaration is checked where it's
/// defined — see `check_operator_method_arity`.
pub(super) fn check_operator_overload(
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
pub(super) fn check_operator_method_arity(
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

/// `target.field` where `target`'s struct type is statically known must name
/// a declared field (a scalar or list has none at all); otherwise the program
/// only fails at runtime with "no field".
pub(super) fn check_field_read(target: &Expr, field: &str, scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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
pub(super) fn check_builtin_arg_kinds(name: &str, args: &[Expr], scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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

