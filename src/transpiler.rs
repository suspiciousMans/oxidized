// oxidized/src/transpiler.rs — AST → Rust text.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

pub(crate) fn rust_type_for(ann: &TypeAnn) -> String {
    match ann {
        TypeAnn::Name(name) => match name.as_str() {
            "i32" => "i32".into(),
            "i64" => "i64".into(),
            "f32" => "f32".into(),
            "f64" => "f64".into(),
            "String" | "string" => "String".into(),
            "bool" => "bool".into(),
            "Int" => "i64".into(),
            "Float" => "f64".into(),
            "List" => "Vec<DynamicValue>".into(),
            // Any other name (e.g. a struct type) isn't a distinct Rust
            // type at the transpiler level — struct values are just
            // DynamicValue::Struct at runtime — so treat it as dynamic
            // rather than emitting a nonexistent Rust type name.
            _ => "DynamicValue".into(),
        },
    }
}

pub fn runtime_header() -> String {
    r##"
// A first-class function value: Rc gives cheap Clone regardless of the
// underlying closure's own Cloneness (dyn Fn can't derive it), and the
// manual Debug/PartialEq/PartialOrd impls below let DynamicValue keep
// deriving all three despite wrapping a trait object that implements none
// of them itself.
#[derive(Clone)]
pub struct OxFn(std::rc::Rc<dyn Fn(Vec<DynamicValue>) -> DynamicValue>);

impl OxFn {
    pub fn new(f: impl Fn(Vec<DynamicValue>) -> DynamicValue + 'static) -> Self {
        OxFn(std::rc::Rc::new(f))
    }
    pub fn call(&self, args: Vec<DynamicValue>) -> DynamicValue {
        (self.0)(args)
    }
}

impl std::fmt::Debug for OxFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<function>")
    }
}

impl PartialEq for OxFn {
    fn eq(&self, _other: &Self) -> bool {
        false
    }
}

impl PartialOrd for OxFn {
    fn partial_cmp(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }
}

#[derive(Clone, Debug, PartialOrd)]
pub enum DynamicValue {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    List(Vec<DynamicValue>),
    // Vec<(field name, value)>, not a HashMap, so this still derives
    // PartialOrd (needed for </>/<=/>= between DynamicValues elsewhere)
    // and preserves declaration order for Debug/to_string output.
    Struct(String, Vec<(String, DynamicValue)>),
    Function(OxFn),
    None,
}

impl std::ops::Add for DynamicValue {
    type Output = DynamicValue;
    fn add(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a + b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a + b),
            (DynamicValue::Str(a), DynamicValue::Str(b)) => DynamicValue::Str(a + &b),
            _ => panic!("type error in +"),
        }
    }
}

impl std::ops::Sub for DynamicValue {
    type Output = DynamicValue;
    fn sub(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a - b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a - b),
            _ => panic!("type error in -"),
        }
    }
}

impl std::ops::Mul for DynamicValue {
    type Output = DynamicValue;
    fn mul(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a * b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a * b),
            _ => panic!("type error in *"),
        }
    }
}

impl std::ops::Div for DynamicValue {
    type Output = DynamicValue;
    fn div(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a / b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a / b),
            _ => panic!("type error in /"),
        }
    }
}

impl std::ops::Rem for DynamicValue {
    type Output = DynamicValue;
    fn rem(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a % b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a % b),
            _ => panic!("type error in %"),
        }
    }
}

impl std::ops::Neg for DynamicValue {
    type Output = DynamicValue;
    fn neg(self) -> DynamicValue {
        match self {
            DynamicValue::Int(a) => DynamicValue::Int(-a),
            DynamicValue::Float(a) => DynamicValue::Float(-a),
            _ => panic!("type error in unary -"),
        }
    }
}

impl PartialEq for DynamicValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => a == b,
            (DynamicValue::Float(a), DynamicValue::Float(b)) => (a - b).abs() < 1e-9,
            (DynamicValue::Str(a), DynamicValue::Str(b)) => a == b,
            (DynamicValue::Bool(a), DynamicValue::Bool(b)) => a == b,
            (DynamicValue::List(a), DynamicValue::List(b)) => a == b,
            (DynamicValue::Struct(an, af), DynamicValue::Struct(bn, bf)) => an == bn && af == bf,
            (DynamicValue::None, DynamicValue::None) => true,
            _ => false,
        }
    }
}

impl DynamicValue {
    pub fn is_truthy(&self) -> bool {
        match self {
            DynamicValue::Bool(b) => *b,
            DynamicValue::None => false,
            _ => true,
        }
    }

    pub fn to_string(&self) -> String {
        match self {
            DynamicValue::Int(n) => n.to_string(),
            DynamicValue::Float(n) => {
                if (*n - n.round()).abs() < 1e-9 {
                    format!("{:.1}", n)
                } else {
                    format!("{}", n)
                }
            }
            DynamicValue::Str(s) => s.clone(),
            DynamicValue::Bool(b) => {
                if *b { "true".into() } else { "false".into() }
            }
            DynamicValue::None => "None".into(),
            DynamicValue::List(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                format!("[{}]", parts.join(", "))
            }
            DynamicValue::Struct(name, fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, v.to_string()))
                    .collect();
                format!("{} {{ {} }}", name, parts.join(", "))
            }
            DynamicValue::Function(_) => "<function>".into(),
        }
    }

    pub fn as_i64(&self) -> i64 {
        match self {
            DynamicValue::Int(n) => *n,
            _ => panic!("type error: expected Int, got {:?}", self),
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            DynamicValue::Float(n) => *n,
            DynamicValue::Int(n) => *n as f64,
            _ => panic!("type error: expected Float, got {:?}", self),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            DynamicValue::Bool(b) => *b,
            _ => panic!("type error: expected Bool, got {:?}", self),
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            DynamicValue::Str(s) => s.clone(),
            _ => panic!("type error: expected Str, got {:?}", self),
        }
    }

    pub fn index(&self, i: i64) -> DynamicValue {
        match self {
            DynamicValue::List(items) => items
                .get(i as usize)
                .cloned()
                .unwrap_or_else(|| panic!("index {} out of bounds (len {})", i, items.len())),
            DynamicValue::Str(s) => {
                let chars: Vec<char> = s.chars().collect();
                chars
                    .get(i as usize)
                    .map(|c| DynamicValue::Str(c.to_string()))
                    .unwrap_or_else(|| panic!("index {} out of bounds (len {})", i, chars.len()))
            }
            other => panic!("type error: cannot index into {:?}", other),
        }
    }

    pub fn into_list(self) -> Vec<DynamicValue> {
        match self {
            DynamicValue::List(items) => items,
            other => panic!("type error: expected List, got {:?}", other),
        }
    }

    pub fn field(&self, name: &str) -> DynamicValue {
        match self {
            DynamicValue::Struct(struct_name, fields) => fields
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| panic!("no field `{}` on struct `{}`", name, struct_name)),
            other => panic!("type error: cannot access field `{}` on {:?}", name, other),
        }
    }

    pub fn call_fn(&self, args: Vec<DynamicValue>) -> DynamicValue {
        match self {
            DynamicValue::Function(f) => f.call(args),
            other => panic!("type error: expected a function, got {:?}", other),
        }
    }
}

pub fn print(val: DynamicValue) {
    println!("{}", val.to_string());
}

pub fn assert_expr(cond: bool, msg: String) {
    assert!(cond, "{}", msg);
}

pub fn range(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    DynamicValue::List((a.as_i64()..b.as_i64()).map(DynamicValue::Int).collect())
}

pub fn len(val: DynamicValue) -> DynamicValue {
    match val {
        DynamicValue::List(items) => DynamicValue::Int(items.len() as i64),
        DynamicValue::Str(s) => DynamicValue::Int(s.chars().count() as i64),
        other => panic!("type error: len() expects a List or String, got {:?}", other),
    }
}

// Functional-style push: returns a new list with `val` appended, rather
// than mutating `list` in place — fits the language's existing
// reassign-via-`let`/`=` idiom (e.g. `xs = push(xs, 4)`) without needing
// to thread `&mut` references through call codegen for one builtin.
pub fn push(list: DynamicValue, val: DynamicValue) -> DynamicValue {
    match list {
        DynamicValue::List(mut items) => {
            items.push(val);
            DynamicValue::List(items)
        }
        other => panic!("type error: push() expects a List, got {:?}", other),
    }
}

pub fn slice(val: DynamicValue, start: DynamicValue, end: DynamicValue) -> DynamicValue {
    let s = start.as_i64().max(0) as usize;
    let e = (end.as_i64().max(0) as usize).max(s);
    match val {
        DynamicValue::Str(str_val) => {
            let chars: Vec<char> = str_val.chars().collect();
            let e = e.min(chars.len());
            let s = s.min(e);
            DynamicValue::Str(chars[s..e].iter().collect())
        }
        DynamicValue::List(items) => {
            let e = e.min(items.len());
            let s = s.min(e);
            DynamicValue::List(items[s..e].to_vec())
        }
        other => panic!("type error: slice() expects a List or String, got {:?}", other),
    }
}
"##.to_string()
}

struct Ctx {
    vars: HashMap<String, Option<String>>,
    funcs: HashMap<String, (Vec<String>, String)>,
    return_type: Option<String>,
    assigned: Vec<String>,
    use_counts: HashMap<String, usize>,
}

impl Ctx {
    fn new() -> Self {
        Ctx {
            vars: HashMap::new(),
            funcs: HashMap::new(),
            return_type: None,
            assigned: Vec::new(),
            use_counts: HashMap::new(),
        }
    }

    fn enter_fn(
        &mut self,
        name: &str,
        params: &[(String, Option<TypeAnn>)],
        ret: &Option<TypeAnn>,
    ) {
        let param_tys: Vec<String> = params
            .iter()
            .map(|(_, ty)| {
                ty.as_ref()
                    .map(|t| rust_type_for(t))
                    .unwrap_or_else(|| "DynamicValue".into())
            })
            .collect();
        let ret_ty = ret
            .as_ref()
            .map(|t| rust_type_for(t))
            .unwrap_or_else(|| "DynamicValue".into());
        self.funcs.insert(name.into(), (param_tys, ret_ty.clone()));
        self.return_type = Some(ret_ty);
        for (name, ty) in params {
            let rust_ty = ty.as_ref().map(|t| rust_type_for(t));
            self.vars.insert(name.clone(), rust_ty);
        }
    }
}

fn collect_assigned(stmts: &[Stmt], seen: &mut HashSet<String>, assigned: &mut Vec<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Assign { name, .. } => {
                if !assigned.contains(name) {
                    assigned.push(name.clone());
                }
            }
            Stmt::Let { name, .. } => {
                // A repeated `let` for a name already in scope is emitted as
                // a reassignment (see emit_stmt), so its original binding
                // needs `mut`.
                if seen.contains(name) {
                    if !assigned.contains(name) {
                        assigned.push(name.clone());
                    }
                } else {
                    seen.insert(name.clone());
                }
            }
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                // then/else are mutually exclusive scopes at runtime, so a
                // name declared independently in both isn't a reassignment —
                // scan each branch against its own copy of `seen`.
                let mut then_seen = seen.clone();
                collect_assigned(then_block, &mut then_seen, assigned);
                if let Some(eb) = else_block {
                    let mut else_seen = seen.clone();
                    collect_assigned(eb, &mut else_seen, assigned);
                }
            }
            Stmt::While { body, .. } => {
                collect_assigned(body, seen, assigned);
            }
            Stmt::For { body, .. } => {
                collect_assigned(body, seen, assigned);
            }
            _ => {}
        }
    }
}

/// Counts how many times each identifier is read in a function/program body,
/// so `ident_ref` knows when a non-Copy value needs `.clone()` to avoid a
/// use-after-move (e.g. a loop variable read in more than one statement).
fn count_uses(stmts: &[Stmt], counts: &mut HashMap<String, usize>) {
    fn count_in_expr(expr: &Expr, counts: &mut HashMap<String, usize>) {
        match expr {
            Expr::Literal(_) => {}
            Expr::Ident(name) => {
                *counts.entry(name.clone()).or_insert(0) += 1;
            }
            Expr::Unary { expr, .. } => count_in_expr(expr, counts),
            Expr::Binary { lhs, rhs, .. } => {
                count_in_expr(lhs, counts);
                count_in_expr(rhs, counts);
            }
            Expr::Call { callee, args } => {
                count_in_expr(callee, counts);
                for a in args {
                    count_in_expr(a, counts);
                }
            }
            Expr::List(items) => {
                for i in items {
                    count_in_expr(i, counts);
                }
            }
            Expr::Index { target, index } => {
                count_in_expr(target, counts);
                count_in_expr(index, counts);
            }
            Expr::FieldAccess { target, .. } => count_in_expr(target, counts),
            Expr::StructInit { fields, .. } => {
                for (_, v) in fields {
                    count_in_expr(v, counts);
                }
            }
        }
    }

    for stmt in stmts {
        match stmt {
            Stmt::Let { value, .. } => count_in_expr(value, counts),
            Stmt::Assign { value, .. } => count_in_expr(value, counts),
            Stmt::Return(Some(e)) => count_in_expr(e, counts),
            Stmt::Return(None) => {}
            Stmt::If {
                cond,
                then_block,
                else_block,
            } => {
                count_in_expr(cond, counts);
                count_uses(then_block, counts);
                if let Some(eb) = else_block {
                    count_uses(eb, counts);
                }
            }
            Stmt::While { cond, body } => {
                count_in_expr(cond, counts);
                count_uses(body, counts);
            }
            Stmt::For { iterable, body, .. } => {
                count_in_expr(iterable, counts);
                count_uses(body, counts);
            }
            Stmt::Break | Stmt::Continue => {}
            Stmt::ExprStmt(e) => count_in_expr(e, counts),
            Stmt::Fn(_) => {}
            Stmt::StructDef(_) => {}
            // Resolved (spliced away) before transpile ever runs — see
            // `Stmt::Import`'s doc comment in ast.rs.
            Stmt::Import(_) => {}
        }
    }
}

/// Emits a reference to a variable as an owned value. Non-Copy types
/// (anything but the primitive numeric/bool types) get `.clone()`d when
/// they're read more than once in scope, since `DynamicValue`/`String`
/// aren't `Copy` and a bare reference would move the binding.
fn ident_ref(name: &str, var_ty: &Option<String>, ctx: &Ctx) -> String {
    let is_copy_primitive = matches!(var_ty.as_deref(), Some("i32" | "i64" | "f32" | "f64" | "bool"));
    let reused = ctx.use_counts.get(name).copied().unwrap_or(0) > 1;
    if !is_copy_primitive && reused {
        format!("{name}.clone()")
    } else {
        name.to_string()
    }
}

/// Wraps a runtime-dynamic value into the concrete primitive/String Rust
/// type a static context expects, panicking (via the `as_*` helpers in the
/// runtime header) if the actual variant doesn't match — e.g. passing a
/// dynamically-typed variable into a function with a statically-typed
/// parameter.
fn unwrap_from_dynamic(code: &str, concrete_ty: &str) -> String {
    match concrete_ty {
        "i32" => format!("({code}.as_i64() as i32)"),
        "i64" => format!("{code}.as_i64()"),
        "f32" => format!("({code}.as_f64() as f32)"),
        "f64" => format!("{code}.as_f64()"),
        "bool" => format!("{code}.as_bool()"),
        "String" | "string" => format!("{code}.as_string()"),
        _ => code.to_string(),
    }
}

/// Infers a concrete Rust type for an untyped `let`'s value, when one is
/// statically known — currently: copying an already-typed variable, or
/// calling a function with a declared (non-DynamicValue) return type.
/// Without this, `let s = add(2, 3)` where `add(..) -> Int` would track `s`
/// as dynamically-typed even though `add` actually returns a concrete `i64`.
fn infer_type(expr: &Expr, ctx: &Ctx) -> Option<String> {
    match expr {
        Expr::Ident(name) => ctx.vars.get(name).cloned().flatten(),
        Expr::Call { callee, .. } => {
            if let Expr::Ident(callee_name) = callee.as_ref() {
                if let Some((_, ret)) = ctx.funcs.get(callee_name) {
                    if !ret.is_empty() && ret != "DynamicValue" {
                        return Some(ret.clone());
                    }
                }
            }
            None
        }
        _ => None,
    }
}

pub fn transpile(program: &[Stmt]) -> String {
    let header = runtime_header();
    let mut ctx = Ctx::new();
    let mut body = String::new();

    // First pass: collect function signatures
    for stmt in program {
        if let Stmt::Fn(fd) = stmt {
            let param_tys: Vec<String> = fd
                .params
                .iter()
                .map(|(_, ty)| {
                    ty.as_ref()
                        .map(|t| rust_type_for(t))
                        .unwrap_or_else(|| "".into())
                })
                .collect();
            let ret_ty = if fd.name == "main" {
                "()".into()
            } else {
                fd
                    .return_type
                    .as_ref()
                    .map(|t| rust_type_for(t))
                    .unwrap_or_else(|| "".into())
            };
            ctx.funcs.insert(fd.name.clone(), (param_tys, ret_ty));
        }
    }

    let mut seen = HashSet::new();
    collect_assigned(program, &mut seen, &mut ctx.assigned);
    count_uses(program, &mut ctx.use_counts);

    for stmt in program {
        emit_stmt(stmt, &mut ctx, &mut body, "");
    }

    format!("{header}\n{body}\n")
}

fn emit_stmt(
    stmt: &Stmt,
    ctx: &mut Ctx,
    out: &mut String,
    indent: &str,
) {
    match stmt {
        Stmt::Let { name, ty, value } => {
            let rust_ty = ty
                .as_ref()
                .map(|t| rust_type_for(t))
                .or_else(|| infer_type(value, ctx));
            let val = emit_expr_typed(value, ctx, rust_ty.clone());
            let already_declared = ctx.vars.contains_key(name);
            if already_declared {
                // The variable already has a binding in this function's flat
                // scope (loops/if-blocks share ctx.vars) — reuse it via
                // assignment instead of shadowing, so mutations made inside
                // a loop body are visible to the loop condition.
                out.push_str(&format!("{indent}{name} = {val};\n"));
                if let Some(t) = rust_ty {
                    ctx.vars.insert(name.clone(), Some(t));
                }
            } else {
                let is_mut = ctx.assigned.contains(name);
                let prefix = if is_mut { "mut " } else { "" };
                if let Some(t) = rust_ty {
                    out.push_str(&format!("{indent}let {prefix}{name}: {t} = {val};\n"));
                    ctx.vars.insert(name.clone(), Some(t));
                } else {
                    out.push_str(&format!("{indent}let {prefix}{name} = {val};\n"));
                    ctx.vars.insert(name.clone(), None);
                }
            }
        }
        Stmt::Fn(fd) => {
            let param_tys: Vec<String> = fd
                .params
                .iter()
                .map(|(_, ty)| {
                    ty.as_ref()
                        .map(|t| rust_type_for(t))
                        .unwrap_or_else(|| "DynamicValue".into())
                })
                .collect();
            let ret_ty = if fd.name == "main" {
                "()".into()
            } else {
                fd.return_type
                    .as_ref()
                    .map(|t| rust_type_for(t))
                    .unwrap_or_else(|| "DynamicValue".into())
            };
            // Register before emitting so sibling statements that call this
            // function (which may come later in program order) resolve its
            // real parameter/return types instead of falling back to
            // DynamicValue for everything.
            ctx.funcs.insert(fd.name.clone(), (param_tys, ret_ty));
            emit_fn(fd, out, indent, &ctx.funcs, &ctx.assigned);
        }
        Stmt::Assign { name, value } => {
            let expected = ctx.vars.get(name).cloned().flatten();
            let val = emit_expr_typed(value, ctx, expected);
            out.push_str(&format!("{indent}{name} = {val};\n"));
        }
        Stmt::Return(expr) => {
            if let Some(e) = expr {
                out.push_str(&format!(
                    "{indent}return {val};\n",
                    val = emit_expr_typed(e, ctx, ctx.return_type.clone())
                ));
            } else {
                out.push_str(&format!("{indent}return;\n"));
            }
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
        } => {
            out.push_str(&format!(
                "{indent}if {cond} {{\n",
                cond = emit_expr(cond, ctx)
            ));
            for s in then_block {
                emit_stmt(s, ctx, out, &format!("{indent}    "));
            }
            out.push_str(&format!("{indent}    }} else {{\n"));
            if let Some(eb) = else_block {
                for s in eb {
                    emit_stmt(s, ctx, out, &format!("{indent}        "));
                }
            }
            out.push_str(&format!("{indent}    }}\n"));
        }
        Stmt::While { cond, body: wb } => {
            out.push_str(&format!(
                "{indent}while {cond} {{\n",
                cond = emit_expr(cond, ctx)
            ));
            for s in wb {
                emit_stmt(s, ctx, out, &format!("{indent}    "));
            }
            out.push_str(&format!("{indent}}}\n"));
        }
        Stmt::For { var, iterable, body } => {
            let iter_code = emit_expr(iterable, ctx);
            let is_mut = ctx.assigned.contains(var);
            let mut_kw = if is_mut { "mut " } else { "" };
            out.push_str(&format!(
                "{indent}for {mut_kw}{var} in ({iter_code}).into_list() {{\n"
            ));
            ctx.vars.insert(var.clone(), None);
            for s in body {
                emit_stmt(s, ctx, out, &format!("{indent}    "));
            }
            out.push_str(&format!("{indent}}}\n"));
        }
        Stmt::Break => {
            out.push_str(&format!("{indent}break;\n"));
        }
        Stmt::Continue => {
            out.push_str(&format!("{indent}continue;\n"));
        }
        // Purely informational — construction expressions name their own
        // fields, so nothing needs to be emitted for the declaration itself.
        Stmt::StructDef(_) => {}
        // Resolved (spliced away) before transpile ever runs — see
        // `Stmt::Import`'s doc comment in ast.rs.
        Stmt::Import(_) => {}
        Stmt::ExprStmt(e) => {
            out.push_str(&format!(
                "{indent}{val};\n",
                val = emit_expr(e, ctx)
            ));
        }
    }
}

fn emit_fn(
    fd: &FunctionDef,
    out: &mut String,
    indent: &str,
    parent_funcs: &HashMap<String, (Vec<String>, String)>,
    parent_assigned: &[String],
) {
    let param_types: Vec<String> = fd
        .params
        .iter()
        .map(|(_, ty)| {
            ty.as_ref()
                .map(|t| rust_type_for(t))
                .unwrap_or_else(|| "DynamicValue".into())
        })
        .collect();
    let param_names: Vec<String> = fd.params.iter().map(|(n, _)| n.clone()).collect();
    let return_type = if fd.name == "main" {
        "()".into()
    } else {
        fd.return_type
            .as_ref()
            .map(|t| rust_type_for(t))
            .unwrap_or_else(|| "DynamicValue".into())
    };

    out.push_str(&format!(
        "{indent}fn {name}({params}) -> {return_type} {{\n",
        name = fd.name,
        params = param_types
            .iter()
            .zip(&param_names)
            .map(|(ty, name)| format!("{name}: {ty}"))
            .collect::<Vec<_>>()
            .join(", "),
        return_type = return_type,
    ));

    let mut inner_ctx = Ctx::new();
    inner_ctx.enter_fn(&fd.name, &fd.params, &fd.return_type);
    // Inherit parent functions and assigned vars so calls from within
    // functions resolve correctly.
    for (k, v) in parent_funcs {
        inner_ctx.funcs.insert(k.clone(), v.clone());
    }
    for name in parent_assigned {
        inner_ctx.assigned.push(name.clone());
    }
    let mut seen: HashSet<String> = fd.params.iter().map(|(n, _)| n.clone()).collect();
    collect_assigned(&fd.body, &mut seen, &mut inner_ctx.assigned);
    count_uses(&fd.body, &mut inner_ctx.use_counts);

    for s in &fd.body {
        emit_stmt(s, &mut inner_ctx, out, &format!("{indent}    "));
    }

    out.push_str(&format!("{indent}}}\n"));
}

fn emit_expr_typed(expr: &Expr, ctx: &Ctx, expected: Option<String>) -> String {
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Int(n) => match expected.as_deref() {
                Some("i32") => format!("{n}i32"),
                Some("i64") => format!("{n}i64"),
                Some("f32") => format!("{n}f32"),
                Some("f64") => format!("{n}f64"),
                Some("String") | Some("string") => lit_str(lit),
                Some("bool") => match lit {
                    Literal::Bool(b) => b.to_string(),
                    _ => format!("DynamicValue::Int({n})"),
                },
                _ => format!("DynamicValue::Int({n})"),
            },
            Literal::Float(n) => match expected.as_deref() {
                Some("f32") => format!("{n}f32"),
                Some("f64") => format!("{n}f64"),
                _ => format!("DynamicValue::Float({n})"),
            },
            Literal::Str(_) => match expected.as_deref() {
                Some("String") | Some("string") => format!("\"{}\".to_string()", lit_str(lit)),
                _ => format!("DynamicValue::Str(\"{}\".to_string())", lit_str(lit)),
            },
            Literal::Bool(b) => match expected.as_deref() {
                Some("bool") => b.to_string(),
                _ => format!("DynamicValue::Bool({b})"),
            },
            Literal::None => "DynamicValue::None".into(),
        },
        Expr::Ident(name) => {
            if let Some(var_ty) = ctx.vars.get(name) {
                match (expected.as_deref(), var_ty) {
                    (None | Some("DynamicValue"), Some(ty)) => match ty.as_str() {
                        "i32" | "i64" => format!("DynamicValue::Int({name} as i64)"),
                        "f32" | "f64" => format!("DynamicValue::Float({name} as f64)"),
                        "String" | "string" => format!("DynamicValue::Str({})", ident_ref(name, var_ty, ctx)),
                        "bool" => format!("DynamicValue::Bool({name})"),
                        // Already a DynamicValue at runtime (e.g. a struct
                        // value, or a custom type annotation) — no wrapping
                        // needed, just respect reuse-based cloning.
                        "DynamicValue" => ident_ref(name, var_ty, ctx),
                        _ => format!("DynamicValue::Str({})", ident_ref(name, var_ty, ctx)),
                    },
                    (Some(et), None) if et != "DynamicValue" => unwrap_from_dynamic(name, et),
                    _ => ident_ref(name, var_ty, ctx),
                }
            } else if let Some((param_types, _)) = ctx.funcs.get(name) {
                // A bare reference to a declared function (not a call) —
                // turn it into a first-class function value. typecheck
                // already rejected this for a statically-typed function
                // (see `typecheck::check_expr`'s `Expr::Ident` arm), so by
                // the time we get here every param is a plain DynamicValue.
                let arg_exprs: Vec<String> = (0..param_types.len())
                    .map(|i| format!("args[{i}].clone()"))
                    .collect();
                format!(
                    "DynamicValue::Function(OxFn::new(move |args: Vec<DynamicValue>| {name}({})))",
                    arg_exprs.join(", ")
                )
            } else {
                name.clone()
            }
        }
        Expr::Unary { op, expr } => {
            match op {
                UnOp::Neg => format!("-{}", emit_expr(expr, ctx)),
                UnOp::Not => format!("!({})", emit_bool_expr(expr, ctx)),
            }
        }
        Expr::Binary { lhs, op, rhs } if matches!(op, BinOp::And | BinOp::Or) => {
            // Short-circuit for real: emit native Rust &&/|| directly over
            // already-bool-producing operands (comparisons, other And/Or/Not),
            // or over `.is_truthy()` for anything else (a DynamicValue
            // operator overload would eagerly evaluate both sides instead).
            let l = emit_bool_expr(lhs, ctx);
            let r = emit_bool_expr(rhs, ctx);
            let op_str = if *op == BinOp::And { "&&" } else { "||" };
            format!("({l} {op_str} {r})")
        }
        Expr::Binary { lhs, op, rhs } => {
            // When expected is bool, both operands must be DynamicValue so
            // that PartialEq for DynamicValue is used.
            let expected_for_binop = if expected.as_deref() == Some("bool") {
                Some("DynamicValue".into())
            } else {
                expected.clone()
            };
            let l = emit_expr_typed(lhs, ctx, expected_for_binop.clone());
            let r = emit_expr_typed(rhs, ctx, expected_for_binop);
            let op_str = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Gt => ">",
                BinOp::Le => "<=",
                BinOp::Ge => ">=",
                BinOp::Mod => "%",
                BinOp::And | BinOp::Or => unreachable!("handled above"),
            };
            format!("({l} {op_str} {r})")
        }
        Expr::Call { callee, args } => {
            // For a direct call `f(...)`, resolve `f`'s bare name rather
            // than running it through the general Ident-emission logic —
            // that logic would wrap a declared function's plain name into
            // a first-class DynamicValue::Function value instead of naming
            // it for a direct Rust call.
            let callee_name = match callee.as_ref() {
                Expr::Ident(name) => Some(name.as_str()),
                _ => None,
            };
            let callee_str = match callee_name {
                Some(name) => name.to_string(),
                None => emit_expr(callee, ctx),
            };
            if callee_str == "print" {
                let args_str: Vec<String> = args
                    .iter()
                    .map(|a| emit_expr_typed(a, ctx, Some("DynamicValue".into())))
                    .collect();
                // Multi-arg print: format! each arg to String, then join with space
                if args_str.len() == 1 {
                    format!("print({})", args_str[0])
                } else {
                    let placeholders = vec!["{}"; args_str.len()].join(" ");
                    let to_strings: Vec<String> = args_str
                        .iter()
                        .map(|a| format!("({a}).to_string()"))
                        .collect();
                    format!(
                        "print(DynamicValue::Str(format!(\"{placeholders}\", {})))",
                        to_strings.join(", ")
                    )
                }
            } else if callee_str == "assert_expr" || callee_str == "assert" {
                let arg = emit_expr_typed(&args[0], ctx, Some("bool".into()));
                let msg = if args.len() > 1 {
                    let m = emit_expr_typed(&args[1], ctx, Some("String".into()));
                    m
                } else {
                    "\"assert\".to_string()".into()
                };
                format!("assert_expr({arg}, {msg})")
            } else if callee_name.is_some_and(|n| ctx.vars.contains_key(n) && !ctx.funcs.contains_key(n)) {
                // `callee` names a local variable holding a function value
                // (not a declared function) — dispatch through
                // DynamicValue::call_fn instead of a direct Rust call.
                let name = callee_name.unwrap();
                let args_str: Vec<String> = args
                    .iter()
                    .map(|a| emit_expr_typed(a, ctx, Some("DynamicValue".into())))
                    .collect();
                let var_ty = ctx.vars.get(name).cloned().flatten();
                let recv = ident_ref(name, &var_ty, ctx);
                let call = format!("{recv}.call_fn(vec![{}])", args_str.join(", "));
                match expected.as_deref() {
                    None | Some("DynamicValue") => call,
                    Some(et) => unwrap_from_dynamic(&call, et),
                }
            } else {
                let (param_types, ret_ty) = if let Some((ptys, ret)) = ctx.funcs.get(&callee_str) {
                    (ptys.clone(), ret.clone())
                } else {
                    (
                        vec!["DynamicValue".into(); args.len()],
                        "DynamicValue".into(),
                    )
                };
                let args_str: Vec<String> = args
                    .iter()
                    .zip(param_types.iter())
                    .map(|(a, pt)| emit_expr_typed(a, ctx, Some(pt.clone())))
                    .collect();
                let call = format!("{}({})", callee_str, args_str.join(", "));
                // The call's real Rust type is `ret_ty` regardless of what
                // the caller expects — convert between it and DynamicValue
                // in whichever direction the surrounding context needs.
                let wants_dynamic = matches!(expected.as_deref(), None | Some("DynamicValue"));
                let returns_dynamic = ret_ty.is_empty() || ret_ty == "DynamicValue";
                if wants_dynamic && !returns_dynamic {
                    match ret_ty.as_str() {
                        "i32" | "i64" => format!("DynamicValue::Int({call} as i64)"),
                        "f32" | "f64" => format!("DynamicValue::Float({call} as f64)"),
                        "String" | "string" => format!("DynamicValue::Str({call})"),
                        "bool" => format!("DynamicValue::Bool({call})"),
                        _ => call,
                    }
                } else if let Some(et) = expected.as_deref() {
                    if returns_dynamic && et != "DynamicValue" {
                        unwrap_from_dynamic(&format!("({call})"), et)
                    } else {
                        call
                    }
                } else {
                    call
                }
            }
        }
        Expr::List(items) => {
            let items_str: Vec<String> = items.iter().map(|i| emit_expr(i, ctx)).collect();
            format!("DynamicValue::List(vec![{}])", items_str.join(", "))
        }
        Expr::Index { target, index } => {
            let t = emit_expr(target, ctx);
            let i = emit_expr_typed(index, ctx, Some("i64".into()));
            let code = format!("{t}.index({i})");
            match expected.as_deref() {
                None | Some("DynamicValue") => code,
                Some(et) => unwrap_from_dynamic(&code, et),
            }
        }
        Expr::FieldAccess { target, field } => {
            let t = emit_expr(target, ctx);
            let code = format!("{t}.field(\"{field}\")");
            match expected.as_deref() {
                None | Some("DynamicValue") => code,
                Some(et) => unwrap_from_dynamic(&code, et),
            }
        }
        Expr::StructInit { name, fields } => {
            let fields_str: Vec<String> = fields
                .iter()
                .map(|(fname, fval)| {
                    let v = emit_expr_typed(fval, ctx, Some("DynamicValue".into()));
                    format!("(\"{fname}\".to_string(), {v})")
                })
                .collect();
            format!(
                "DynamicValue::Struct(\"{name}\".to_string(), vec![{}])",
                fields_str.join(", ")
            )
        }
    }
}

fn emit_expr(expr: &Expr, ctx: &Ctx) -> String {
    emit_expr_typed(expr, ctx, None)
}

/// True for expressions whose generated Rust code is already a native
/// `bool` (comparisons, `&&`/`||`, `!`) rather than a `DynamicValue`.
fn is_bool_producing(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Binary {
            op: BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Gt
                | BinOp::Le
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or,
            ..
        } | Expr::Unary { op: UnOp::Not, .. }
    )
}

/// Emits an expression as a native `bool`, for use inside `&&`/`||`/`!`
/// codegen. Bool-producing expressions are used as-is; anything else is
/// treated as a `DynamicValue` and unwrapped via `is_truthy()`.
fn emit_bool_expr(expr: &Expr, ctx: &Ctx) -> String {
    if is_bool_producing(expr) {
        emit_expr(expr, ctx)
    } else {
        format!(
            "({}).is_truthy()",
            emit_expr_typed(expr, ctx, Some("DynamicValue".into()))
        )
    }
}

fn lit_str(lit: &Literal) -> String {
    match lit {
        Literal::Str(s) => {
            let escaped = s
                .replace("\\", "\\\\")
                .replace("\"", "\\\"")
                .replace("\n", "\\n")
                .replace("\r", "\\r")
                .replace("\t", "\\t");
            escaped
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn transpile_source(source: &str) -> String {
        let tokens = tokenize(source).expect("lex");
        let program = Parser::new(&tokens).parse_program().expect("parse");
        transpile(&program)
    }

    #[test]
    fn transpile_let_int() {
        let rust = transpile_source("let x = 5");
        assert!(rust.contains("DynamicValue::Int(5)"));
        assert!(rust.contains("let x ="));
    }

    #[test]
    fn transpile_fn() {
        let rust = transpile_source("fn f(x) { return x + 1 }");
        assert!(rust.contains("fn f(x: DynamicValue) -> DynamicValue"));
        assert!(rust.contains("return (x + DynamicValue::Int(1))"));
    }

    #[test]
    fn transpile_if() {
        let rust = transpile_source("if (x > 0) { let y = 1 } else { let y = 2 }");
        assert!(rust.contains("if (x > DynamicValue::Int(0)) {"));
        assert!(rust.contains("let y = DynamicValue::Int(1)"));
    }

    #[test]
    fn transpile_print() {
        let rust = transpile_source("print(42)");
        assert!(rust.contains("print(DynamicValue::Int(42))"));
    }

    #[test]
    fn transpile_list() {
        let rust = transpile_source("let xs = [1, 2]");
        assert!(
            rust.contains("DynamicValue::List(vec![DynamicValue::Int(1), DynamicValue::Int(2)]")
        );
    }

    #[test]
    fn transpile_type_annotations() {
        let rust =
            transpile_source("fn add(a: Int, b: Int) -> Int { return a + b }");
        assert!(rust.contains("fn add(a: i64, b: i64) -> i64"));
        assert!(rust.contains("return (a + b)"));
    }

    #[test]
    fn transpile_assert() {
        let rust = transpile_source("let x = true assert(x)");
        assert!(rust.contains("assert_expr"));
        assert!(rust.contains("DynamicValue::Bool(true)"));
    }

    #[test]
    fn transpile_assert_with_msg() {
        let rust = transpile_source("assert(true, \"should pass\")");
        assert!(rust.contains("assert_expr"));
        assert!(rust.contains("\"should pass\""));
    }

    #[test]
    fn transpile_logical_and_or_short_circuit() {
        let rust = transpile_source("print(true && false)");
        assert!(rust.contains(".is_truthy() && ("));
        let rust = transpile_source("print(true || false)");
        assert!(rust.contains(".is_truthy() || ("));
    }

    #[test]
    fn transpile_not() {
        let rust = transpile_source("print(!true)");
        assert!(rust.contains("!((DynamicValue::Bool(true)).is_truthy())"));
    }

    #[test]
    fn transpile_index() {
        let rust = transpile_source("let xs = [1, 2]\nprint(xs[0])");
        assert!(rust.contains("xs.index("));
    }

    #[test]
    fn transpile_index_unwraps_to_concrete_type() {
        let rust = transpile_source("let xs = [1, 2]\nlet y: i32 = xs[0]");
        assert!(rust.contains("xs.index(0i64).as_i64()"));
    }

    #[test]
    fn transpile_for_loop_codegen() {
        let rust = transpile_source("for x in xs {\n    print(x)\n}");
        assert!(rust.contains("for x in (xs).into_list()"));
    }

    #[test]
    fn transpile_for_loop_reassigned_var_is_mut() {
        let rust = transpile_source("for x in xs {\n    x = x + 1\n}");
        assert!(rust.contains("for mut x in (xs).into_list()"));
    }

    #[test]
    fn transpile_break_and_continue() {
        let rust = transpile_source("while true {\n    break\n    continue\n}");
        assert!(rust.contains("break;"));
        assert!(rust.contains("continue;"));
    }

    #[test]
    fn transpile_modulo() {
        let rust = transpile_source("5 % 2");
        assert!(rust.contains("% DynamicValue::Int(2)"));
    }

    #[test]
    fn transpile_range_call() {
        let rust = transpile_source("for x in range(0, 10) {\n    print(x)\n}");
        assert!(rust.contains("range(DynamicValue::Int(0), DynamicValue::Int(10))"));
    }

    #[test]
    fn transpile_len_call() {
        let rust = transpile_source("let xs = [1, 2]\nprint(len(xs))");
        assert!(rust.contains("len(xs"));
    }

    #[test]
    fn transpile_push_call() {
        let rust = transpile_source("let xs = [1, 2]\nlet ys = push(xs, 3)");
        assert!(rust.contains("push(xs"));
    }

    #[test]
    fn transpile_slice_call() {
        let rust = transpile_source("let xs = [1, 2, 3]\nlet ys = slice(xs, 0, 2)");
        assert!(rust.contains("slice(xs"));
    }

    #[test]
    fn transpile_string_index() {
        let rust = transpile_source(r#"let s = "hello"
print(s[0])"#);
        assert!(rust.contains(".index("));
    }

    #[test]
    fn transpile_struct_init() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)");
        assert!(rust.contains("DynamicValue::Struct(\"Point\".to_string(), vec!["));
        assert!(rust.contains("(\"x\".to_string(), DynamicValue::Int(1))"));
        assert!(rust.contains("(\"y\".to_string(), DynamicValue::Int(2))"));
    }

    #[test]
    fn transpile_field_access() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)\nprint(p.x)");
        assert!(rust.contains("p.field(\"x\")"));
    }

    #[test]
    fn transpile_field_access_unwraps_to_concrete_type() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)\nlet n: i32 = p.x");
        assert!(rust.contains("p.field(\"x\").as_i64()"));
    }

    #[test]
    fn transpile_struct_def_emits_nothing() {
        let rust = transpile_source("struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1, y: 2)");
        assert!(!rust.contains("struct Point"));
    }

    #[test]
    fn transpile_function_as_value() {
        let rust = transpile_source("fn inc(x) {\n    return x + 1\n}\nlet f = inc");
        assert!(rust.contains("DynamicValue::Function(OxFn::new(move |args: Vec<DynamicValue>| inc(args[0].clone())"));
    }

    #[test]
    fn transpile_call_via_function_value() {
        let rust = transpile_source("fn inc(x) {\n    return x + 1\n}\nlet f = inc\nprint(f(5))");
        assert!(rust.contains("f.call_fn(vec!["));
    }
}
