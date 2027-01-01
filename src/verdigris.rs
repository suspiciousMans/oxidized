// oxidized/src/verdigris.rs — Verdigris: fast, parse-only lint pass.
//
// Verdigris reports things that are *probably wrong* but that the type
// checker accepts, so every finding is a warning. It needs only the parser
// (no typecheck, no imports, no rustc), which makes it cheap enough to run on
// every keystroke from the LSP and in CI via `oxidized lint`.
//
// Rules (ids appear in the message as `[id]`):
//   unused-variable      a `let` binding that is never read
//   unreachable-code     statements after return/break/continue in a block
//   self-assign          `x = x`
//   constant-condition   `if true` / `if false` / `while false`
//   shadowed-variable    `let x` again in the same scope

use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticReport};
use crate::lexer::tokenize_with_spans;
use crate::parser::Parser;

/// Lints `source`. A lex/parse failure yields no lint findings: syntax errors
/// are `oxidized check`'s job, and Verdigris must never add noise on top.
pub fn lint_source(source: &str, file: &str) -> DiagnosticReport {
    let mut report = DiagnosticReport::new();
    let Ok(spans) = tokenize_with_spans(source) else { return report };
    let tokens: Vec<_> = spans.iter().map(|(t, ..)| t.clone()).collect();
    let positions: Vec<(usize, usize)> = spans.iter().map(|(_, l, c)| (*l, *c)).collect();
    let Ok(program) = Parser::new_with_positions(&tokens, &positions).parse_program() else {
        return report;
    };
    let mut l = Linter { file: file.to_string(), scopes: Vec::new(), out: Vec::new() };
    l.block(&program, false);
    l.out.sort_by_key(|d| (d.line, d.col));
    report.diagnostics = l.out;
    report
}

struct Var {
    name: String,
    span: Span,
    used: bool,
}

struct Linter {
    file: String,
    scopes: Vec<Vec<Var>>,
    out: Vec<Diagnostic>,
}

impl Linter {
    fn warn(&mut self, span: Span, id: &str, msg: String) {
        if !span.is_known() || span.file != 0 {
            return;
        }
        self.out.push(Diagnostic {
            file: self.file.clone(),
            line: span.line,
            col: span.col,
            end_col: 0,
            severity: "warning".into(),
            message: format!("[{id}] {msg}"),
        });
    }

    fn push(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop(&mut self) {
        for v in self.scopes.pop().unwrap_or_default() {
            if !v.used && !v.name.starts_with('_') {
                self.warn(v.span, "unused-variable", format!("`{}` is never read (prefix with `_` to silence)", v.name));
            }
        }
    }

    /// Declares a name that is never reported (params, loop vars, pattern bindings).
    fn declare_exempt(&mut self, name: &str) {
        if let Some(s) = self.scopes.last_mut() {
            s.push(Var { name: name.to_string(), span: Span::default(), used: true });
        }
    }

    fn read(&mut self, name: &str) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(v) = scope.iter_mut().rev().find(|v| v.name == name) {
                v.used = true;
                return;
            }
        }
    }

    /// Lints a statement list. `scoped` pushes/pops a scope around it.
    fn block(&mut self, stmts: &[Stmt], scoped: bool) {
        if scoped {
            self.push();
        }
        let mut dead = false;
        for s in stmts {
            if dead {
                self.warn(s.span, "unreachable-code", "this code can never run".into());
                dead = false; // report once per block
            }
            self.stmt(s);
            if matches!(s.kind, StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue) {
                dead = true;
            }
        }
        if scoped {
            self.pop();
        }
    }

    fn func(&mut self, fd: &FunctionDef) {
        self.push();
        for (p, _) in &fd.params {
            self.declare_exempt(p);
        }
        self.declare_exempt("self");
        self.block(&fd.body, false);
        self.pop();
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let { name, value, .. } => {
                self.expr(value);
                let dup = self
                    .scopes
                    .last()
                    .is_some_and(|sc| sc.iter().any(|v| v.name == *name && !v.span.line.eq(&0)));
                if dup && !name.starts_with('_') {
                    self.warn(s.span, "shadowed-variable", format!("`{name}` is already declared in this scope"));
                }
                if let Some(sc) = self.scopes.last_mut() {
                    // `let` is 3 chars + a space; point at the name.
                    let span = Span { col: s.span.col + 4, ..s.span };
                    sc.push(Var { name: name.clone(), span, used: false });
                }
            }
            StmtKind::Assign { name, value } => {
                if matches!(value, Expr::Ident(n) if n == name) {
                    self.warn(s.span, "self-assign", format!("`{name}` is assigned to itself"));
                }
                self.expr(value);
            }
            StmtKind::FieldAssign { target, value, .. } => {
                self.expr(target);
                self.expr(value);
            }
            StmtKind::IndexAssign { target, index, value } => {
                self.expr(target);
                self.expr(index);
                self.expr(value);
            }
            StmtKind::Fn(fd) => self.func(fd),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                if let Expr::Literal(Literal::Bool(b)) = cond {
                    self.warn(s.span, "constant-condition", format!("condition is always `{b}`"));
                }
                self.expr(cond);
                self.block(then_block, true);
                if let Some(e) = else_block {
                    self.block(e, true);
                }
            }
            StmtKind::While { cond, body } => {
                if matches!(cond, Expr::Literal(Literal::Bool(false))) {
                    self.warn(s.span, "constant-condition", "condition is always `false`; the loop never runs".into());
                }
                self.expr(cond);
                self.block(body, true);
            }
            StmtKind::For { var, iterable, body } => {
                self.expr(iterable);
                self.push();
                self.declare_exempt(var);
                self.block(body, false);
                self.pop();
            }
            StmtKind::ImplBlock { methods, .. }
            | StmtKind::ImplTraitFor { methods, .. }
            | StmtKind::TraitDef { methods, .. } => {
                for m in methods {
                    self.func(m);
                }
            }
            StmtKind::ExprStmt(e) => self.expr(e),
            StmtKind::Break
            | StmtKind::Continue
            | StmtKind::StructDef(_)
            | StmtKind::EnumDef { .. }
            | StmtKind::Import { .. } => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Ident(n) => self.read(n),
            Expr::Literal(Literal::Str(s)) => self.interpolation(s),
            Expr::Literal(_) => {}
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Call { callee, args } => {
                self.expr(callee);
                args.iter().for_each(|a| self.expr(a));
            }
            Expr::List(v) | Expr::Tuple(v) => v.iter().for_each(|a| self.expr(a)),
            Expr::Block(stmts) => self.block(stmts, true),
            Expr::Unary { expr, .. } => self.expr(expr),
            Expr::Index { target, index } => {
                self.expr(target);
                self.expr(index);
            }
            Expr::FieldAccess { target, .. } => self.expr(target),
            Expr::Cast { value, .. } => self.expr(value),
            Expr::StructInit { fields, .. } => fields.iter().for_each(|(_, v)| self.expr(v)),
            Expr::MethodCall { receiver, args, .. } => {
                self.expr(receiver);
                args.iter().for_each(|a| self.expr(a));
            }
            Expr::Lambda { params, body } => {
                self.push();
                params.iter().for_each(|p| self.declare_exempt(p));
                self.block(body, false);
                self.pop();
            }
            Expr::EnumInit { args, .. } => args.iter().for_each(|a| self.expr(a)),
            Expr::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for (pat, body) in arms {
                    self.push();
                    self.pattern(pat);
                    self.expr(body);
                    self.pop();
                }
            }
        }
    }

    fn pattern(&mut self, p: &Pattern) {
        match p {
            Pattern::EnumVariant { bindings, .. } => bindings.iter().for_each(|b| self.declare_exempt(b)),
            Pattern::Binding(n) => self.declare_exempt(n),
            Pattern::Tuple(ps) => ps.iter().for_each(|p| self.pattern(p)),
            Pattern::Variant { subs, .. } => subs.iter().for_each(|p| self.pattern(p)),
            Pattern::Fields { fields, .. } | Pattern::Struct { fields, .. } => {
                fields.iter().for_each(|(_, p)| self.pattern(p))
            }
            Pattern::Guarded(p, g) => {
                self.pattern(p);
                self.expr(g);
            }
            Pattern::Literal(_) | Pattern::Wildcard => {}
        }
    }

    /// String literals interpolate `{expr}`; treat every identifier word inside
    /// braces as a read. Over-approximating reads only ever hides a warning.
    fn interpolation(&mut self, s: &str) {
        let mut depth = 0usize;
        let mut word = String::new();
        let mut words = Vec::new();
        for c in s.chars() {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                c if depth > 0 && (c.is_alphanumeric() || c == '_') => word.push(c),
                _ => {}
            }
            if !(depth > 0 && (c.is_alphanumeric() || c == '_')) && !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        words.iter().for_each(|w| self.read(w));
    }
}
