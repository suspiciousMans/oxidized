// oxidized/src/transpiler.rs — AST → Rust text.

use crate::ast::*;
use std::collections::HashMap;

fn rust_type_for(ann: &TypeAnn) -> String {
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
            _ => name.clone(),
        },
    }
}

fn runtime_header() -> String {
    r##"
#[derive(Clone, Debug, PartialOrd)]
pub enum DynamicValue {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    List(Vec<DynamicValue>),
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
            DynamicValue::Bool(b) => if *b { "true".into() } else { "false".into() },
            DynamicValue::None => "None".into(),
            DynamicValue::List(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                format!("[{}]", parts.join(", "))
            }
        }
    }
}

pub fn print(DynamicValue::Str, val: String) {
    println!("{}", val.to_string());
}

pub fn assert_expr(cond: bool, msg: String) {
    assert!(cond, "{}", msg);
}

 "##

struct Ctx {
    vars: HashMap<String, Option<String>>,
    funcs: HashMap<String, (Vec<String>, String)>,
    return_type: Option<String>,
}

impl Ctx {
    fn new() -> Self {
        Ctx {
            vars: HashMap::new(),
            funcs: HashMap::new(),
            return_type: None,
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

pub fn transpile(program: &[Stmt]) -> String {
    let header = runtime_header();
    let mut ctx = Ctx::new();
    let mut body = String::new();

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

    for stmt in program {
        emit_stmt(stmt, &mut ctx, &mut body);
    }

    format!("{header}\n{body}\n")
}

fn emit_stmt(stmt: &Stmt, ctx: &mut Ctx, out: &mut String) {
    match stmt {
        Stmt::Let { name, ty, value } => {
            let rust_ty = ty.as_ref().map(|t| rust_type_for(t));
            let val = emit_expr_typed(value, ctx, rust_ty.clone());
            let already_declared = ctx.vars.contains_key(name);
            if already_declared {
                out.push_str(&format!("    {name} = {val};\n"));
                if let Some(t) = rust_ty {
                    ctx.vars.insert(name.clone(), Some(t));
                }
            } else if let Some(t) = rust_ty {
                out.push_str(&format!("    let {name}: {t} = {val};\n"));
                ctx.vars.insert(name.clone(), Some(t));
            } else {
                out.push_str(&format!("    let {name} = {val};\n"));
                ctx.vars.insert(name.clone(), None);
            }
        }
        Stmt::Fn(fd) => emit_fn(fd, out),
        Stmt::Assign { name, value } => {
            let val = emit_expr_typed(value, ctx, None);
            out.push_str(&format!("    {name} = {val};\n"));
        }
        Stmt::Return(expr) => {
            if let Some(e) = expr {
                out.push_str(&format!(
                    "    return {};\n",
                    emit_expr_typed(e, ctx, ctx.return_type.clone())
                ));
            } else {
                out.push_str("    return;\n");
            }
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
        } => {
            out.push_str(&format!("    if {} {{\n", emit_expr(cond, ctx)));
            for s in then_block {
                emit_stmt(s, ctx, out);
            }
            out.push_str("    } else {\n");
            if let Some(eb) = else_block {
                for s in eb {
                    emit_stmt(s, ctx, out);
                }
            }
            out.push_str("    }\n");
        }
        Stmt::While { cond, body: wb } => {
            out.push_str(&format!("    while {} {{\n", emit_expr(cond, ctx)));
            for s in wb {
                emit_stmt(s, ctx, out);
            }
            out.push_str("    }\n");
        }
        Stmt::ExprStmt(e) => {
            out.push_str(&format!("    {};\n", emit_expr(e, ctx)));
        }
    }
}

fn emit_fn(fd: &FunctionDef, out: &mut String) {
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
        "fn {}({}) -> {return_type} {{\n",
        fd.name,
        param_types
            .iter()
            .zip(&param_names)
            .map(|(ty, name)| format!("{name}: {ty}"))
            .collect::<Vec<_>>()
            .join(", "),
    ));

    let mut inner_ctx = Ctx::new();
    inner_ctx.enter_fn(&fd.name, &fd.params, &fd.return_type);

    for s in &fd.body {
        emit_stmt(s, &mut inner_ctx, out);
    }

    out.push_str("}\n");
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
            Literal::Str(s) => match expected.as_deref() {
                Some("String") | Some("string") => lit_str(lit),
                _ => format!("DynamicValue::Str({})", lit_str(lit)),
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
                        "i32" | "i64" => format!("DynamicValue::Int({} as i64)", name),
                        "f32" | "f64" => format!("DynamicValue::Float({} as f64)", name),
                        "String" | "string" => format!("DynamicValue::Str({}.clone())", name),
                        "bool" => format!("DynamicValue::Bool({})", name),
                        _ => format!("DynamicValue::Str({}.clone())", name),
                    },
                    (Some(et), Some(vt)) if et == vt => name.clone(),
                    (Some(_), None) => name.clone(),
                    (None | Some("DynamicValue"), None) => name.clone(),
                    (Some(_), Some(_)) => name.clone(),
                }
            } else {
                name.clone()
            }
        }
        Expr::Unary { op, expr } => {
            let e = emit_expr(expr, ctx);
            match op {
                UnOp::Neg => format!("-{e}"),
            }
        }
        Expr::Binary { lhs, op, rhs } => {
            let l = emit_expr_typed(lhs, ctx, expected.clone());
            let r = emit_expr_typed(rhs, ctx, expected.clone());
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
            };
            format!("({l} {op_str} {r})")
        }
        Expr::Call { callee, args } => {
            let callee_str = emit_expr(callee, ctx);
            if callee_str == "print" {
                let args_str: Vec<String> =
                    args.iter().map(|a| emit_expr_typed(a, ctx, Some("DynamicValue".into())))
                    .collect();
                if args_str.len() == 1 {
                    format!("print(&{})", args_str[0])
                } else {
                    let parts: Vec<String> = args_str
                        .iter()
                        .map(|a| {
                            if a.starts_with("DynamicValue::Str(") {
                                a.trim_start_matches("DynamicValue::Str(")
                                    .trim_end_matches(")")
                                    .to_string()
                            } else {
                                format!("{}.to_string()", a)
                            }
                        })
                        .collect();
                    if parts.len() == 1 {
                        format!("print(DynamicValue::Str({}))", parts[0])
                    } else {
                        let joined = parts.join(" + \"\" + ");
                        format!("print(DynamicValue::Str({joined}))")
                    }
                }
            } else if callee_str == "assert_expr" || callee_str == "assert" {
                let arg = emit_expr_typed(&args[0], ctx, Some("bool".into()));
                let msg = if args.len() > 1 {
                    let m = emit_expr_typed(&args[1], ctx, Some("String".into()));
                    format!("{{\"{m}\"}})")
                } else {
                    "(\"assert\".to_string())".into()
                };
                format!("assert_expr({arg}, {msg}")
            } else {
                let fn_sig = if let Some((ptys, ret)) = ctx.funcs.get(&callee_str) {
                    (ptys.clone(), ret.clone())
                } else {
                    (
                        vec!["DynamicValue".into(); args.len()],
                        "DynamicValue".into(),
                    )
                };
                let param_types = fn_sig.0;
                let args_str: Vec<String> = args
                    .iter()
                    .zip(param_types.iter())
                    .map(|(a, pt)| emit_expr_typed(a, ctx, Some(pt.clone())))
                    .collect();
                format!("{}({})", callee_str, args_str.join(", "))
            }
        }
        Expr::List(items) => {
            let items_str: Vec<String> = items.iter().map(|i| emit_expr(i, ctx)).collect();
            format!("DynamicValue::List(vec![{}])", items_str.join(", "))
        }
    }
}

fn emit_expr(expr: &Expr, ctx: &Ctx) -> String {
    emit_expr_typed(expr, ctx, None)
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
        assert!(rust.contains("let x = "));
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
}
