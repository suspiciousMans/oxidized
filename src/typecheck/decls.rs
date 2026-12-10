use super::*;

/// Rejects a `const fn` whose body steps outside the subset the compiler
/// can evaluate — I/O, aggregates, calls to runtime functions, reads of
/// anything but its own parameters and locals. The rules themselves live in
/// `consteval::violations`, next to the evaluator that relies on them, so
/// the two can't drift; a const fn the evaluator would always refuse is a
/// mistake worth reporting at the declaration rather than silently never
/// folding.
pub(super) fn check_const_fns(stmts: &[Stmt], errors: &mut Vec<Diagnostic>) {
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
pub(super) fn check_struct_types(stmts: &[Stmt], scope: &Scope, errors: &mut Vec<Diagnostic>) {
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
pub(super) fn find_struct_cycle<'a>(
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
pub(super) fn check_duplicate_defs(stmts: &[Stmt], errors: &mut Vec<Diagnostic>) {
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
pub(super) fn check_duplicate_type_params(params: &[String], owner: &str, errors: &mut Vec<Diagnostic>, span: Span) {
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
pub(super) fn check_duplicate_methods(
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
pub(super) fn check_arg_types(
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
pub(super) fn check_return_paths(fd: &crate::ast::FunctionDef, errors: &mut Vec<Diagnostic>, span: Span) {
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

pub(super) fn register_fn_signatures(stmts: &[Stmt], funcs: &mut HashMap<String, (Vec<String>, String)>) {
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

pub(super) fn register_decls(stmts: &[Stmt], decls: &mut Decls) {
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

pub(super) fn register_struct_defs(stmts: &[Stmt], structs: &mut HashMap<String, Vec<String>>) {
    for stmt in stmts {
        if let StmtKind::StructDef(sd) = &stmt.kind {
            let field_names: Vec<String> = sd.fields.iter().map(|(n, _)| n.clone()).collect();
            structs.insert(sd.name.clone(), field_names);
        }
    }
}

pub(super) fn register_enum_defs(stmts: &[Stmt], enums: &mut HashMap<String, Vec<(String, Vec<TypeAnn>)>>) {
    for stmt in stmts {
        if let StmtKind::EnumDef { name, variants, .. } = &stmt.kind {
            enums.insert(name.clone(), variants.clone());
        }
    }
}

pub(super) fn register_generic_funcs(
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

pub(super) fn register_generic_structs(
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
pub(super) fn check_bounds(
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
pub(super) fn check_trait_typed_params(fn_name: &str, args: &[Expr], scope: &Scope, errors: &mut Vec<Diagnostic>, span: Span) {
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
pub(super) fn check_bounded_method_call(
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
pub(super) fn check_generic_consistency(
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
pub(super) fn signature_of(fd: &crate::ast::FunctionDef) -> (Vec<String>, String) {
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
pub(super) fn format_signature(name: &str, param_tys: &[String], ret_ty: &str) -> String {
    format!("fn {name}({}) -> {ret_ty}", param_tys.join(", "))
}

pub(super) fn register_methods(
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

pub(super) fn register_trait_defs(stmts: &[Stmt], traits: &mut HashMap<String, Vec<MethodSig>>) {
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

pub(super) fn register_trait_impls(stmts: &[Stmt], trait_impls: &mut HashMap<String, Vec<String>>) {
    for stmt in stmts {
        if let StmtKind::ImplTraitFor { trait_name, struct_name, .. } = &stmt.kind {
            let entry = trait_impls.entry(struct_name.clone()).or_default();
            if !entry.contains(trait_name) {
                entry.push(trait_name.clone());
            }
        }
    }
}

