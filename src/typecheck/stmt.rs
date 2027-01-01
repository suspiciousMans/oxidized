use super::*;

/// Runs `f` for a nested block: names first bound inside it stop existing
/// when it ends (the generated Rust scopes them the same way), so using one
/// afterwards is reported here rather than by `rustc`.
pub(super) fn in_block_scope(scope: &mut Scope, f: impl FnOnce(&mut Scope)) {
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

pub(super) fn check_stmts(stmts: &[Stmt], scope: &mut Scope, errors: &mut Vec<Diagnostic>) {
    for stmt in stmts {
        check_stmt(stmt, scope, errors);
    }
}

pub(super) fn check_stmt(stmt: &Stmt, scope: &mut Scope, errors: &mut Vec<Diagnostic>) {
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
pub(super) fn unimplemented_trait_hint(struct_name: &str, method: &str, scope: &Scope) -> String {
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
pub(super) fn check_impl_methods(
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
pub(super) fn check_type_ann(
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

pub(super) fn type_name_is_known(name: &str, scope: &Scope) -> bool {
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
pub(super) fn check_trait_def(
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
pub(super) fn check_default_method(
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
pub(super) fn check_trait_impl(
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

