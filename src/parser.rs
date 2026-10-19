// oxidized/src/parser.rs — hand-written recursive-descent parser.
// Consumes a slice of Tokens and produces an AST (Vec<Stmt>).
// Errors on unexpected tokens or unexpected end of input.

use crate::ast::{Expr, Literal, Pattern, Span, Stmt, StmtKind, TypeAnn};
use crate::lexer::Token;

/// Reserved binding names of the `match` that `expr?` desugars to.
pub const TRY_OK: &str = "__try_v";
pub const TRY_ERR: &str = "__try_e";

/// Whether `e` is the `match` built by `expr?` (see `Parser::try_postfix`).
pub fn is_try_match(e: &Expr) -> bool {
    matches!(e, Expr::Match { arms, .. } if arms.len() == 2
        && matches!(&arms[0].0, Pattern::EnumVariant { bindings, .. } if bindings.len() == 1 && bindings[0] == TRY_OK))
}

pub struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    current: Option<&'a Token>,
    /// 1-based (line, col) per token, aligned with `tokens` — only present
    /// when constructed via `new_with_positions`. When absent, error
    /// messages are identical to today's (no location suffix).
    positions: Option<&'a [(usize, usize)]>,
    /// Statements a single source statement expanded into beyond the one
    /// `parse_stmt` returned (a destructuring `let (a, b) = ...` becomes a
    /// temporary plus one `let` per name); the statement-list loops drain it.
    pending: Vec<Stmt>,
    tuple_temps: usize,
    /// Where `?` is being parsed: 0 = top level, 1 = a function body,
    /// 2 = a closure body — see `try_postfix`.
    fn_ctx: u8,
    /// Current expression/statement nesting, bounded by `MAX_NESTING` so absurdly
    /// nested source is a readable error and never a native stack overflow.
    depth: usize,
}

/// Deepest nesting of expressions/blocks the parser accepts. Far beyond any
/// human-written program, and safe on the compiler thread's 1 GiB stack.
const MAX_NESTING: usize = 5000;

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        let mut p = Parser { tokens, pos: 0, current: None, positions: None, pending: Vec::new(), tuple_temps: 0, fn_ctx: 0, depth: 0 };
        p.advance();
        p
    }

    /// Like `new`, but threads per-token source locations (from
    /// `lexer::tokenize_with_spans`) into parse-error messages.
    pub fn new_with_positions(tokens: &'a [Token], positions: &'a [(usize, usize)]) -> Self {
        let mut p = Parser { tokens, pos: 0, current: None, positions: Some(positions), pending: Vec::new(), tuple_temps: 0, fn_ctx: 0, depth: 0 };
        p.advance();
        p
    }

    /// `" at line L, col C"` for the token at `idx`, or "" when no position
    /// info is available — keeping error text unchanged for callers of
    /// `new`.
    fn loc_at(&self, idx: usize) -> String {
        match self.positions {
            Some(positions) => match positions.get(idx) {
                Some(&(line, col)) => format!(" at line {line}, col {col}"),
                None => String::new(),
            },
            None => String::new(),
        }
    }

    /// `loc_at` for the current (not-yet-bumped) token.
    fn loc(&self) -> String {
        self.loc_at(self.pos.saturating_sub(1))
    }

    /// Whether the current token sits on a later line than the one before it.
    /// Statements need no separator, so `f(x)` followed by a line starting
    /// with `(` must not read as calling `f(x)`'s result. False without
    /// position info.
    fn current_on_new_line(&self) -> bool {
        let (Some(positions), Some(cur)) = (self.positions, self.pos.checked_sub(1)) else {
            return false;
        };
        match (cur.checked_sub(1).and_then(|prev| positions.get(prev)), positions.get(cur)) {
            (Some(&(prev_line, _)), Some(&(cur_line, _))) => cur_line > prev_line,
            _ => false,
        }
    }

    /// The `Span` of the token at `idx`, or `Span::default()` (unknown) when
    /// no position info is available — see `loc_at`.
    fn span_at(&self, idx: usize) -> Span {
        match self.positions {
            Some(positions) => match positions.get(idx) {
                Some(&(line, col)) => Span { line, col, file: crate::ast::current_file() },
                None => Span::default(),
            },
            None => Span::default(),
        }
    }

    /// Whether the current token sits on the same source line as the one before
    /// it (always false when the parser has no position info).
    fn on_line_of_previous_token(&self) -> bool {
        match self.positions {
            Some(positions) if self.pos >= 2 => {
                matches!((positions.get(self.pos - 1), positions.get(self.pos - 2)), (Some(a), Some(b)) if a.0 == b.0)
            }
            _ => false,
        }
    }

    /// `span_at` for the current (not-yet-bumped) token.
    fn span(&self) -> Span {
        self.span_at(self.pos.saturating_sub(1))
    }

    pub fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        while self.current != Some(&Token::Eof) {
            stmts.push(self.parse_stmt()?);
            stmts.append(&mut self.pending);
        }
        Ok(stmts)
    }

    fn advance(&mut self) {
        self.current = self.tokens.get(self.pos);
        if self.current.is_some() {
            self.pos += 1;
        }
    }

    fn bump(&mut self) -> &'a Token {
        let t = self.current.unwrap_or(&Token::Eof);
        self.advance();
        t
    }

    fn peek(&self) -> Option<&Token> {
        self.current
    }

    fn expect(&mut self, want: Token) -> Result<(), String> {
        match self.current.take() {
            Some(actual) if *actual == want => {
                self.advance();
                Ok(())
            }
            Some(actual) => Err(format!("expected {:?}, found {:?}{}", want, actual, self.loc())),
            None => Err(format!("expected {:?}, found EOF{}", want, self.loc())),
        }
    }

    /// Parses one type annotation: a plain type name, or `Box<T>` for an
    /// explicitly indirect one (see `TypeAnn::Boxed`). `what` names the
    /// grammar position for the error message, e.g. `"type name in
    /// parameter"`.
    /// `let (a, b) = expr` — evaluates `expr` once into a temporary, checks it
    /// is a tuple of the right size, then binds each name by indexing:
    ///
    /// ```text
    /// let __tup0 = expr
    /// __ox_tuple_arity(__tup0, 2)
    /// let a = __tup0[0]
    /// let b = __tup0[1]
    /// ```
    ///
    /// Nested patterns (`let ((a, b), c) = ...`) index through the nesting;
    /// `_` skips an element.
    fn parse_let_destructure(&mut self, err_idx: usize) -> Result<StmtKind, String> {
        let pattern = self.parse_pattern()?;
        let ty = if self.peek() == Some(&Token::Colon) {
            self.bump();
            Some(self.parse_type_ann("type name after `:`")?)
        } else {
            None
        };
        self.expect(Token::Assign)?;
        let value = self.parse_expr()?;
        let span = self.span_at(err_idx);
        if let (Pattern::Tuple(ps), Expr::Tuple(items)) = (&pattern, &value) {
            if ps.len() != items.len() {
                return Err(format!(
                    "tuple pattern has {} element(s) but the value has {}{}",
                    ps.len(),
                    items.len(),
                    self.loc_at(err_idx)
                ));
            }
        }
        let temp = format!("__tup{}", self.tuple_temps);
        self.tuple_temps += 1;
        let mut rest = Vec::new();
        self.destructure(&pattern, Expr::Ident(temp.clone()), span, err_idx, &mut rest)?;
        self.pending.extend(rest);
        Ok(StmtKind::Let { name: temp, ty, value })
    }

    /// Emits the statements binding `pattern` against the value of `source`.
    fn destructure(&self, pattern: &Pattern, source: Expr, span: Span, err_idx: usize, out: &mut Vec<Stmt>) -> Result<(), String> {
        match pattern {
            Pattern::Wildcard => {}
            Pattern::Binding(name) => out.push(Stmt {
                kind: StmtKind::Let { name: name.clone(), ty: None, value: source },
                span,
            }),
            Pattern::Tuple(items) => {
                out.push(Stmt {
                    kind: StmtKind::ExprStmt(Expr::Call {
                        callee: Box::new(Expr::Ident("__ox_tuple_arity".into())),
                        args: vec![source.clone(), Expr::Literal(Literal::Int(items.len() as i64))],
                    }),
                    span,
                });
                for (i, p) in items.iter().enumerate() {
                    let elem = Expr::Index {
                        target: Box::new(source.clone()),
                        index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                    };
                    self.destructure(p, elem, span, err_idx, out)?;
                }
            }
            Pattern::Literal(_)
            | Pattern::EnumVariant { .. }
            | Pattern::Variant { .. }
            | Pattern::Fields { .. }
            | Pattern::Struct { .. }
            | Pattern::Guarded(..) => {
                return Err(format!(
                    "a `let` pattern can only contain names, `_` and nested tuples{}",
                    self.loc_at(err_idx)
                ));
            }
        }
        Ok(())
    }

    /// An identifier optionally qualified by an import alias: `Name` or
    /// `alias::Name`, returned joined as `"alias::Name"` (the form
    /// `pipeline::qualify_stmts` gives the aliased file's own declarations).
    fn parse_qualified_name(&mut self, what: &str) -> Result<String, String> {
        let err_idx = self.pos.saturating_sub(1);
        let mut name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected {what}, found {:?}{}", other, self.loc_at(err_idx))),
        };
        if self.peek() == Some(&Token::ColonColon) {
            self.bump();
            let err_idx = self.pos.saturating_sub(1);
            match self.bump() {
                Token::Ident(member) => {
                    name.push_str("::");
                    name.push_str(member);
                }
                other => return Err(format!("expected a name after `{name}::`, found {:?}{}", other, self.loc_at(err_idx))),
            }
        }
        Ok(name)
    }

    fn parse_type_ann(&mut self, what: &str) -> Result<TypeAnn, String> {
        if self.peek() == Some(&Token::LParen) {
            self.bump();
            let mut items = Vec::new();
            loop {
                items.push(self.parse_type_ann("a type inside a tuple type")?);
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
            self.expect(Token::RParen)?;
            return Ok(TypeAnn::Tuple(items));
        }
        let name = self.parse_qualified_name(what)?;
        // `Box` is special — it's a standalone generic type constructor that maps to `Boxed`
        // instead of `Generic`, and it REQUIRES a type argument
        if name == "Box" {
            if self.peek() == Some(&Token::Lt) {
                self.bump();
                let inner = self.parse_type_ann("a type name inside `Box<...>`")?;
                self.expect(Token::Gt)?;
                return Ok(TypeAnn::Boxed(Box::new(inner)));
            } else {
                return Err(format!("Box type requires a type argument: Box<T>{}", self.loc()));
            }
        }
        // Check for generic type parameters: `Name<Type1, Type2, ...>`
        if self.peek() == Some(&Token::Lt) {
            self.bump();
            let mut args = Vec::new();
            loop {
                args.push(self.parse_type_ann("a type inside generic parameters")?);
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    if self.peek() == Some(&Token::Gt) {
                        break;
                    }
                } else {
                    break;
                }
            }
            self.expect(Token::Gt)?;
            return Ok(TypeAnn::Generic { name, args });
        }
        Ok(TypeAnn::Name(name))
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            self.depth -= 1;
            return Err(format!("blocks are nested too deeply (more than {MAX_NESTING} levels){}", self.loc()));
        }
        let r = self.parse_stmt_inner();
        self.depth -= 1;
        r
    }

    fn parse_stmt_inner(&mut self) -> Result<Stmt, String> {
        // Semicolons are optional statement separators — skip them before
        // recording the statement's start span.
        while self.peek() == Some(&Token::Semicolon) {
            self.bump();
        }
        let span = self.span();
        let kind = self.parse_stmt_kind()?;
        Ok(Stmt { kind, span })
    }

    fn parse_stmt_kind(&mut self) -> Result<StmtKind, String> {
        match self.peek() {
            Some(Token::Let) => self.parse_let(),
            Some(Token::Fn) => self.parse_fn(),
            Some(Token::Mock) => self.parse_fn(),  // `mock fn ...` — reuse parse_fn
            Some(Token::Const) => self.parse_const_fn(),
            Some(Token::Return) => self.parse_return(),
            Some(Token::If) => self.parse_if(),
            Some(Token::While) => self.parse_while(),
            Some(Token::For) => self.parse_for(),
            Some(Token::Struct) => self.parse_struct_def(),
            Some(Token::Enum) => self.parse_enum_def(),
            Some(Token::Trait) => self.parse_trait_def(),
            Some(Token::Impl) => self.parse_impl_block(),
            Some(Token::Import) => self.parse_import(),
            Some(Token::Break) => {
                self.bump();
                Ok(StmtKind::Break)
            }
            Some(Token::Continue) => {
                self.bump();
                Ok(StmtKind::Continue)
            }
            Some(Token::Ident(_)) => {
                // Could be `let x = ...` (already handled above) or `x = ...` (assignment).
                // Look ahead: if the next token is `=`, it's an assignment statement.
                if self.tokens.get(self.pos) == Some(&Token::Assign)
                    || self.tokens.get(self.pos).is_some_and(|t| compound_op(t).is_some())
                {
                    self.parse_assign()
                } else {
                    self.parse_expr_stmt()
                }
            }
            Some(Token::Print)
            | Some(Token::Assert)
            | Some(Token::LParen)
            | Some(Token::LBracket)
            | Some(Token::Int(_))
            | Some(Token::Float(_))
            | Some(Token::Str(_))
            | Some(Token::True)
            | Some(Token::False)
            | Some(Token::None)
            | Some(Token::Minus)
            | Some(Token::Bang)
            | Some(Token::Match) => self.parse_expr_stmt(),
            Some(Token::Eof) | None => Err(format!("unexpected EOF{}", self.loc_at(self.pos.min(self.tokens.len().saturating_sub(1))))),
            Some(other) => Err(format!("unexpected token {:?} in statement position{}", other, self.loc())),
        }
    }

    fn parse_let(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        if self.peek() == Some(&Token::LParen) {
            return self.parse_let_destructure(err_idx);
        }
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected identifier after `let`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let ty = if self.peek() == Some(&Token::Colon) {
            self.bump();
            Some(self.parse_type_ann("type name after `:`")?)
        } else {
            None
        };
        self.expect(Token::Assign)?;
        let value = self.parse_expr()?;
        Ok(StmtKind::Let { name, ty, value })
    }

    /// `const fn ...` — an ordinary function declaration restricted to the
    /// const-evaluable subset (see `ast::FunctionDef::is_const`). `const` is
    /// only a prefix on `fn`; there are no `const` *variables* (and so no
    /// mutable globals for a const fn to read).
    fn parse_const_fn(&mut self) -> Result<StmtKind, String> {
        self.bump(); // consume `const`
        if self.peek() != Some(&Token::Fn) {
            return Err(format!(
                "expected `fn` after `const`, found {:?}{}",
                self.peek().unwrap_or(&Token::Eof),
                self.loc()
            ));
        }
        match self.parse_fn()? {
            StmtKind::Fn(mut fd) => {
                fd.is_const = true;
                Ok(StmtKind::Fn(fd))
            }
            _ => unreachable!("parse_fn always returns StmtKind::Fn"),
        }
    }

    fn parse_fn(&mut self) -> Result<StmtKind, String> {
        // Handle both `fn` and `mock` keywords
        let is_mock_keyword = self.peek() == Some(&Token::Mock);
        self.bump();  // Consume `fn` or `mock`
        
        // If we saw `mock`, the next token should be `fn`
        if is_mock_keyword {
            if self.peek() != Some(&Token::Fn) {
                return Err(format!(
                    "expected `fn` after `mock`, found {:?}{}",
                    self.peek(),
                    self.loc_at(self.pos.saturating_sub(1))
                ));
            }
            self.bump();  // Consume the `fn`
        }
        
        // `fn native name(...)` — an optional `native` modifier between the
        // `fn` keyword and the name. A native declaration has no oxidized
        // body to parse, so the `;`-terminated signature form is accepted
        // here; a braced body is still parsed (and simply never transpiled)
        // so the error surfaces as a missing host symbol at link time
        // rather than as a confusing parse error.
        //
        // `mock fn name(...)` — an optional `mock` modifier for test-only mocks.
        // A mock declares an implementation of a native for testing purposes.
        // Mocks must have a body and are only used under `oxidized test`.
        let is_native = if self.peek() == Some(&Token::Native) {
            self.bump();
            true
        } else {
            false
        };
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected function name after `fn`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let (type_params, bounds) = self.parse_optional_type_params()?;
        self.expect(Token::LParen)?;
        let params = self.parse_fn_params()?;
        let return_type = if self.peek() == Some(&Token::RArrow) {
            self.bump();
            Some(self.parse_type_ann("return type after `->`")?)
        } else {
            None
        };
        let body = if is_native && self.peek() == Some(&Token::Semicolon) {
            self.bump();
            Vec::new()
        } else if is_native {
            return Err(format!(
                "`fn native {name}` is implemented by the host and can't have a body — end the signature with `;`{}",
                self.loc_at(self.pos.saturating_sub(1))
            ));
        } else {
            let saved = std::mem::replace(&mut self.fn_ctx, 1);
            let body = self.parse_block();
            self.fn_ctx = saved;
            body?
        };
        Ok(StmtKind::Fn(crate::ast::FunctionDef { name, type_params, bounds, params, return_type, body, is_native, is_const: false, is_default: false, is_mock: is_mock_keyword }))
    }

    /// Parses an optional `<T, U, ...>` type-parameter list right after a
    /// `fn`/`struct` name — empty when there's no `<` there at all. `<`/`>`
    /// are otherwise only ever binary comparison operators, and never
    /// appear directly after a just-declared name in that grammar position,
    /// so this one token of lookahead is unambiguous.
    fn parse_optional_type_params(&mut self) -> Result<(Vec<String>, Vec<(String, String)>), String> {
        if self.peek() != Some(&Token::Lt) {
            return Ok((Vec::new(), Vec::new()));
        }
        self.bump();
        let mut params = Vec::new();
        let mut bounds = Vec::new();
        loop {
            let err_idx = self.pos.saturating_sub(1);
            let name = match self.bump() {
                Token::Ident(n) => n.clone(),
                other => return Err(format!("expected type parameter name, found {:?}{}", other, self.loc_at(err_idx))),
            };
            // `T: Trait` or `T: Trait + Other` — the trait(s) a type argument must implement.
            if self.peek() == Some(&Token::Colon) {
                self.bump();
                loop {
                    let trait_name = self.parse_qualified_name(&format!("a trait name after `{name}:`"))?;
                    bounds.push((name.clone(), trait_name));
                    if self.peek() == Some(&Token::Plus) {
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
            params.push(name);
            if self.peek() == Some(&Token::Comma) {
                self.bump();
                // A trailing comma before the closer is allowed.
                if self.peek() == Some(&Token::Gt) {
                    break;
                }
            } else {
                break;
            }
        }
        self.expect(Token::Gt)?;
        Ok((params, bounds))
    }

    fn parse_fn_params(&mut self) -> Result<Vec<(String, Option<TypeAnn>)>, String> {
        let mut params = Vec::new();
        if self.peek() != Some(&Token::RParen) {
            loop {
                let err_idx = self.pos.saturating_sub(1);
                let name = match self.bump() {
                    Token::Ident(name) => name.clone(),
                    other => return Err(format!("expected parameter name, found {:?}{}", other, self.loc_at(err_idx))),
                };
                let ty = if self.peek() == Some(&Token::Colon) {
                    self.bump();
                    Some(self.parse_type_ann("type name in parameter")?)
                } else {
                    None
                };
                params.push((name, ty));
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    // A trailing comma before the closer is allowed.
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RParen)?;
        Ok(params)
    }

    fn parse_return(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let expr = if let Some(tok) = self.peek() {
            match tok {
                // `fn` starts a value (a lambda literal) only when directly
                // followed by `(` — `return` immediately followed by a
                // *named* function declaration statement (`fn name(...)`)
                // is still `return` with no value, same as the other
                // statement-starting keywords below.
                Token::Fn if self.tokens.get(self.pos) == Some(&Token::LParen) => {
                    Some(self.parse_expr()?)
                }
                // Likewise `return if c { a } else { b }` returns a value when the
                // `if` shares the `return`'s line; an `if` on the next line is a
                // statement after a bare `return`.
                Token::If if self.on_line_of_previous_token() => Some(self.parse_expr()?),
                Token::RBrace | Token::Eof | Token::Let | Token::Fn
                | Token::If | Token::While | Token::Return | Token::Else
                | Token::For | Token::Break | Token::Continue | Token::Struct | Token::Import => None,
                _ => Some(self.parse_expr()?),
            }
        } else {
            None
        };
        Ok(StmtKind::Return(expr))
    }

    fn parse_assign(&mut self) -> Result<StmtKind, String> {
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected identifier in assignment, found {:?}{}", other, self.loc_at(err_idx))),
        };
        // `x op= e` is sugar for `x = x op (e)`.
        if let Some(op) = self.peek().and_then(compound_op) {
            self.bump();
            let rhs = self.parse_expr()?;
            let value = Expr::Binary {
                lhs: Box::new(Expr::Ident(name.clone())),
                op,
                rhs: Box::new(rhs),
            };
            return Ok(StmtKind::Assign { name, value });
        }
        self.expect(Token::Assign)?;
        let value = self.parse_expr()?;
        Ok(StmtKind::Assign { name, value })
    }

    fn parse_if(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let else_block = if self.peek() == Some(&Token::Else) {
            self.bump();
            if self.peek() == Some(&Token::If) {
                // The nested `if` isn't reached through `parse_stmt`, so its
                // span has to be captured here instead.
                let inner_span = self.span();
                let inner_kind = self.parse_if()?;
                Some(vec![Stmt { kind: inner_kind, span: inner_span }])
            } else {
                Some(self.parse_block()?)
            }
        } else {
            None
        };
        Ok(StmtKind::If { cond, then_block, else_block })
    }

    /// `if cond { a } else { b }` used as a value (the `if` keyword has already
    /// been consumed). It is sugar for `match cond { true => a, _ => b }`, so a
    /// branch is one expression or a block whose last statement is the value,
    /// exactly like a `match` arm; the `else` is required.
    fn parse_if_expr(&mut self) -> Result<Expr, String> {
        let cond = self.parse_expr()?;
        let mut then_stmts = self.parse_block()?;
        if then_stmts.is_empty() {
            return Err(format!("an `if` used as a value needs a value in its `then` block, but it is empty{}", self.loc()));
        }
        tail_if_to_value(&mut then_stmts);
        if self.peek() != Some(&Token::Else) {
            return Err(format!("an `if` used as a value needs an `else` branch{}", self.loc()));
        }
        self.bump();
        let else_body = if self.peek() == Some(&Token::If) {
            self.bump();
            self.parse_if_expr()?
        } else {
            let mut stmts = self.parse_block()?;
            if stmts.is_empty() {
                return Err(format!("an `if` used as a value needs a value in its `else` block, but it is empty{}", self.loc()));
            }
            tail_if_to_value(&mut stmts);
            branch_body(stmts)
        };
        Ok(if_as_match(cond, branch_body(then_stmts), else_body))
    }

    fn parse_while(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let cond = self.parse_expr()?;
        let body = self.parse_block()?;
        Ok(StmtKind::While { cond, body })
    }

    fn parse_for(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let var = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected identifier after `for`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        self.expect(Token::In)?;
        let iterable = self.parse_expr()?;
        let body = self.parse_block()?;
        Ok(StmtKind::For { var, iterable, body })
    }

    fn parse_struct_def(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected struct name after `struct`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let (type_params, bounds) = self.parse_optional_type_params()?;
        self.expect(Token::LBrace)?;
        let mut fields = Vec::new();
        if self.peek() != Some(&Token::RBrace) {
            loop {
                let err_idx = self.pos.saturating_sub(1);
                let field_name = match self.bump() {
                    Token::Ident(name) => name.clone(),
                    other => return Err(format!("expected field name, found {:?}{}", other, self.loc_at(err_idx))),
                };
                let ty = if self.peek() == Some(&Token::Colon) {
                    self.bump();
                    Some(self.parse_type_ann("type name for field")?)
                } else {
                    None
                };
                fields.push((field_name, ty));
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    // A trailing comma before the closer is allowed.
                    if self.peek() == Some(&Token::RBrace) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RBrace)?;
        Ok(StmtKind::StructDef(crate::ast::StructDef { name, type_params, bounds, fields }))
    }

    fn parse_enum_def(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected enum name after `enum`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let (type_params, bounds) = self.parse_optional_type_params()?;
        self.expect(Token::LBrace)?;
        let mut variants = Vec::new();
        let mut variant_fields: Vec<(String, Vec<String>)> = Vec::new();
        if self.peek() != Some(&Token::RBrace) {
            loop {
                let err_idx = self.pos.saturating_sub(1);
                let variant_name = match self.bump() {
                    Token::Ident(name) => name.clone(),
                    other => return Err(format!("expected variant name, found {:?}{}", other, self.loc_at(err_idx))),
                };
                let mut payload = Vec::new();
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    if self.peek() != Some(&Token::RParen) {
                        loop {
                            payload.push(self.parse_type_ann("type name in variant payload")?);
                            if self.peek() == Some(&Token::Comma) {
                                self.bump();
                                // A trailing comma before the closer is allowed.
                                if self.peek() == Some(&Token::RParen) {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(Token::RParen)?;
                } else if self.peek() == Some(&Token::LBrace) {
                    // Struct-style variant: `V { field: Type, ... }`.
                    let (names, types) = self.parse_struct_variant_fields(&variant_name)?;
                    payload = types;
                    variant_fields.push((variant_name.clone(), names));
                }
                variants.push((variant_name, payload));
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    // A trailing comma before the closer is allowed.
                    if self.peek() == Some(&Token::RBrace) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RBrace)?;
        Ok(StmtKind::EnumDef { name, type_params, bounds, variants, variant_fields })
    }

    fn parse_impl_block(&mut self) -> Result<StmtKind, String> {
        self.bump(); // consume `impl`
        // Parse optional impl-level generics: `impl<T> Struct<T>`
        let (impl_type_params, impl_bounds) = self.parse_optional_type_params()?;
        let first_name = self.parse_qualified_name("struct or trait name after `impl`")?;
        // One token of lookahead separates `impl Trait for Struct { ... }`
        // from a plain inherent `impl Struct { ... }`; `for` can't start
        // anything else in this grammar position.
        if self.peek() == Some(&Token::For) {
            self.bump(); // consume `for`
            let struct_name = self.parse_qualified_name("struct name after `for`")?;
            let method_generics = self.parse_optional_type_params()?;
            let mut methods = self.parse_method_block()?;
            // Merge impl-level and method-level generics
            merge_impl_generics(&mut methods, (impl_type_params, impl_bounds));
            merge_impl_generics(&mut methods, method_generics);
            Ok(StmtKind::ImplTraitFor { trait_name: first_name, struct_name, methods })
        } else {
            // `impl Wrapper<T> { ... }` or `impl<T> Wrapper<T> { ... }`: the impl's type parameters are in
            // scope in every method, so they are folded into each method's
            // own `type_params`/`bounds` (no separate AST slot needed).
            let method_generics = self.parse_optional_type_params()?;
            let mut methods = self.parse_method_block()?;
            // Merge impl-level and method-level generics
            merge_impl_generics(&mut methods, (impl_type_params, impl_bounds));
            merge_impl_generics(&mut methods, method_generics);
            Ok(StmtKind::ImplBlock { struct_name: first_name, methods })
        }
    }

    /// `{ fn ... { ... } fn ... { ... } }` — the shared body of an inherent
    /// `impl Struct` block and an `impl Trait for Struct` block, whose
    /// methods are written identically (a trait impl carries no syntax of
    /// its own beyond the header).
    fn parse_method_block(&mut self) -> Result<Vec<crate::ast::FunctionDef>, String> {
        self.expect(Token::LBrace)?;
        let mut methods = Vec::new();
        if self.peek() == Some(&Token::Const) {
            return Err(format!(
                "a method can't be `const` — compile-time evaluation applies to top-level                  `const fn` declarations only{}",
                self.loc()
            ));
        }
        while self.peek() == Some(&Token::Fn) {
            match self.parse_fn()? {
                StmtKind::Fn(fd) => methods.push(fd),
                _ => unreachable!("parse_fn always returns StmtKind::Fn"),
            }
        }
        self.expect(Token::RBrace)?;
        Ok(methods)
    }

    /// `trait Name { fn method(self, ...) -> Ret ... }` — the methods are
    /// signatures only (bodyless; see `parse_trait_method_sig`), so a trait
    /// is a pure contract with no default implementations.
    fn parse_trait_def(&mut self) -> Result<StmtKind, String> {
        self.bump(); // consume `trait`
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected trait name after `trait`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        self.expect(Token::LBrace)?;
        let mut methods = Vec::new();
        while self.peek() == Some(&Token::Fn) {
            methods.push(self.parse_trait_method()?);
            // An optional `;` after a signature — same leniency as
            // `parse_stmt`'s statement separators.
            while self.peek() == Some(&Token::Semicolon) {
                self.bump();
            }
        }
        self.expect(Token::RBrace)?;
        Ok(StmtKind::TraitDef { name, methods })
    }

    /// One method inside a `trait` block: a bodyless `fn name(params) -> Ret`
    /// signature, or — when a `{` follows the signature — a default
    /// implementation, parsed like any other function and flagged
    /// `is_default` (see `StmtKind::TraitDef`).
    fn parse_trait_method(&mut self) -> Result<crate::ast::FunctionDef, String> {
        let start = self.pos;
        let sig = self.parse_trait_method_sig()?;
        if self.peek() != Some(&Token::LBrace) {
            return Ok(sig);
        }
        self.pos = start;
        match self.parse_fn()? {
            StmtKind::Fn(mut fd) => {
                fd.is_default = true;
                Ok(fd)
            }
            _ => unreachable!("parse_fn always returns StmtKind::Fn"),
        }
    }

    /// The signature half of a trait method: `fn name(params) -> Ret`,
    /// leaving the cursor on whatever follows (a `{` means a default body).
    fn parse_trait_method_sig(&mut self) -> Result<crate::ast::FunctionDef, String> {
        self.bump(); // consume `fn`
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected method name after `fn`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let (type_params, bounds) = self.parse_optional_type_params()?;
        self.expect(Token::LParen)?;
        let params = self.parse_fn_params()?;
        let return_type = if self.peek() == Some(&Token::RArrow) {
            self.bump();
            Some(self.parse_type_ann("return type after `->`")?)
        } else {
            None
        };
        Ok(crate::ast::FunctionDef { name, type_params, bounds, params, return_type, body: Vec::new(), is_native: false, is_const: false, is_default: false, is_mock: false })
    }

    fn parse_import(&mut self) -> Result<StmtKind, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let path = match self.bump() {
            Token::Str(path) => path.clone(),
            other => return Err(format!("expected a string path after `import`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let alias = if self.peek() == Some(&Token::As) {
            self.bump();
            let err_idx = self.pos.saturating_sub(1);
            match self.bump() {
                Token::Ident(name) => Some(name.clone()),
                other => return Err(format!("expected an alias name after `as`, found {:?}{}", other, self.loc_at(err_idx))),
            }
        } else {
            None
        };
        Ok(StmtKind::Import { path, alias })
    }

    fn parse_expr_stmt(&mut self) -> Result<StmtKind, String> {
        let expr = self.parse_expr()?;
        if let Some(op) = self.peek().and_then(compound_op) {
            let err_idx = self.pos;
            // The target is read once to build the sum and once to store, so it
            // must not contain a call (which would run twice).
            if !matches!(expr, Expr::FieldAccess { .. } | Expr::Index { .. }) || !is_pure(&expr) {
                return Err(format!(
                    "compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`) works on a variable, a \
                     struct field or a list element whose path has no calls (`x.f += ...`, \
                     `xs[i] += ...`){}",
                    self.loc_at(err_idx)
                ));
            }
            self.bump();
            let rhs = self.parse_expr()?;
            let value = Expr::Binary { lhs: Box::new(expr.clone()), op, rhs: Box::new(rhs) };
            return Ok(Self::place_assign(expr, value));
        }
        if self.peek() == Some(&Token::Assign) {
            let err_idx = self.pos;
            return match expr {
                Expr::FieldAccess { .. } | Expr::Index { .. } => {
                    self.bump();
                    let value = self.parse_expr()?;
                    Ok(Self::place_assign(expr, value))
                }
                _ => Err(format!(
                    "cannot assign to this expression — only a variable (`x = ...`), a struct \
                     field (`x.field = ...`) or a list element (`xs[i] = ...`) can be assigned to{}",
                    self.loc_at(err_idx)
                )),
            };
        }
        Ok(StmtKind::ExprStmt(expr))
    }

    /// `place = value` for a field or element place.
    fn place_assign(place: Expr, value: Expr) -> StmtKind {
        match place {
            Expr::FieldAccess { target, field } => StmtKind::FieldAssign { target, field, value },
            Expr::Index { target, index } => StmtKind::IndexAssign { target, index: *index, value },
            _ => unreachable!("callers only pass field or index places"),
        }
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(Token::LBrace)?;
        let mut stmts = Vec::new();
        while self.peek() != Some(&Token::RBrace) {
            stmts.push(self.parse_stmt()?);
            stmts.append(&mut self.pending);
        }
        self.expect(Token::RBrace)?;
        Ok(stmts)
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            self.depth -= 1;
            return Err(format!("expression is nested too deeply (more than {MAX_NESTING} levels){}", self.loc()));
        }
        let r = self.parse_or();
        self.depth -= 1;
        r
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_and()?;
        while self.peek() == Some(&Token::PipePipe) {
            self.bump();
            let rhs = self.parse_and()?;
            lhs = Expr::Binary {
                lhs: Box::new(lhs),
                op: crate::ast::BinOp::Or,
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_comparison()?;
        while self.peek() == Some(&Token::AmpAmp) {
            self.bump();
            let rhs = self.parse_comparison()?;
            lhs = Expr::Binary {
                lhs: Box::new(lhs),
                op: crate::ast::BinOp::And,
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_range()?;
        loop {
            let op = match self.peek() {
                Some(Token::Eq) => Some(crate::ast::BinOp::Eq),
                Some(Token::Ne) => Some(crate::ast::BinOp::Ne),
                Some(Token::Lt) => Some(crate::ast::BinOp::Lt),
                Some(Token::Gt) => Some(crate::ast::BinOp::Gt),
                Some(Token::Le) => Some(crate::ast::BinOp::Le),
                Some(Token::Ge) => Some(crate::ast::BinOp::Ge),
                _ => None,
            };
            if op.is_none() {
                break;
            }
            let op = op.unwrap();
            self.bump();
            let rhs = self.parse_range()?;
            lhs = Expr::Binary {
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_range(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_add_sub()?;
        while self.peek() == Some(&Token::DotDot) {
            self.bump();
            let rhs = self.parse_add_sub()?;
            if self.peek() == Some(&Token::DotDot) {
                return Err(format!(
                    "ranges can't be chained (`a..b..c`) — a range has exactly two bounds{}",
                    self.loc_at(self.pos.saturating_sub(1))
                ));
            }
            // Desugar `a..b` to `range(a, b)` immediately — the transpiler and
            // typechecker already know how to handle `range()` calls.
            lhs = Expr::Call {
                callee: Box::new(Expr::Ident("range".to_string())),
                args: vec![lhs, rhs],
            };
        }
        Ok(lhs)
    }

    fn parse_add_sub(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_mul_div()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => Some(crate::ast::BinOp::Add),
                Some(Token::Minus) => Some(crate::ast::BinOp::Sub),
                _ => None,
            };
            if op.is_none() {
                break;
            }
            let op = op.unwrap();
            self.bump();
            let rhs = self.parse_mul_div()?;
            lhs = Expr::Binary {
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => Some(crate::ast::BinOp::Mul),
                Some(Token::Slash) => Some(crate::ast::BinOp::Div),
                Some(Token::Percent) => Some(crate::ast::BinOp::Mod),
                _ => None,
            };
            if op.is_none() {
                break;
            }
            let op = op.unwrap();
            self.bump();
            let rhs = self.parse_unary()?;
            lhs = Expr::Binary {
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.peek() == Some(&Token::Minus) {
            self.bump();
            let expr = self.parse_unary()?;
            Ok(Expr::Unary {
                op: crate::ast::UnOp::Neg,
                expr: Box::new(expr),
            })
        } else if self.peek() == Some(&Token::Bang) {
            self.bump();
            let expr = self.parse_unary()?;
            Ok(Expr::Unary {
                op: crate::ast::UnOp::Not,
                expr: Box::new(expr),
            })
        } else {
            self.parse_postfix()
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.peek() == Some(&Token::LBracket) {
                self.bump();
                let index = self.parse_expr()?;
                self.expect(Token::RBracket)?;
                expr = Expr::Index {
                    target: Box::new(expr),
                    index: Box::new(index),
                };
            } else if self.peek() == Some(&Token::Dot) {
                self.bump();
                let err_idx = self.pos.saturating_sub(1);
                // `t.0` — positional tuple access, the same as `t[0]`.
                if let Some(&Token::Int(n)) = self.peek() {
                    self.bump();
                    expr = Expr::Index {
                        target: Box::new(expr),
                        index: Box::new(Expr::Literal(Literal::Int(n))),
                    };
                    continue;
                }
                let field = match self.bump() {
                    Token::Ident(name) => name.clone(),
                    other => return Err(format!("expected field name after `.`, found {:?}{}", other, self.loc_at(err_idx))),
                };
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let args = self.parse_call_args()?;
                    expr = Expr::MethodCall {
                        receiver: Box::new(expr),
                        method: field,
                        args,
                    };
                } else {
                    expr = Expr::FieldAccess {
                        target: Box::new(expr),
                        field,
                    };
                }
            } else if self.peek() == Some(&Token::LParen)
                && matches!(expr, Expr::Index { .. } | Expr::Call { .. } | Expr::MethodCall { .. })
                && !self.current_on_new_line()
            {
                // `ops[i](x)` — calling a function stored in a list or map;
                // `make(10)(1)` / `s.mk()(1)` — calling the function a call returned.
                // A `(` that starts a new line starts a new statement instead:
                // `print(x)` then `(fn() { ... })()` on the next line.
                self.bump();
                let args = self.parse_call_args()?;
                expr = Expr::Call { callee: Box::new(expr), args };
            } else if self.peek() == Some(&Token::Question) {
                self.bump();
                expr = self.try_postfix(expr)?;
            } else if self.peek() == Some(&Token::As) {
                // `expr as TypeName` — type cast suffix, binds tighter than
                // binary ops (same precedence tier as `.` field access).
                self.bump();
                let ty = self.parse_type_ann("type name after `as`")?;
                expr = Expr::Cast {
                    value: Box::new(expr),
                    ty,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    /// `expr?` — desugared right here into
    /// `match expr { Result::Ok(__try_v) => __try_v, Result::Err(__try_e) => { return Result::Err(__try_e) } }`
    /// so every later pass already understands it. The names are reserved
    /// markers (`is_try_match` recognizes the shape for the checker and for
    /// return-type inference).
    fn try_postfix(&mut self, expr: Expr) -> Result<Expr, String> {
        let at = self.loc_at(self.pos.saturating_sub(2));
        match self.fn_ctx {
            0 => return Err(format!("`?` can only be used inside a function body{at}")),
            2 => return Err(format!(
                "`?` can't be used inside a closure: its `return` would only leave the closure — `match` on the Result there instead{at}"
            )),
            _ => {}
        }
        let sp = self.span_at(self.pos.saturating_sub(2));
        let stmt = |kind| Stmt { kind, span: sp };
        Ok(Expr::Match {
            scrutinee: Box::new(expr),
            arms: vec![
                (
                    Pattern::EnumVariant { variant: "Ok".into(), bindings: vec![TRY_OK.into()], enum_name: None },
                    Expr::Ident(TRY_OK.into()),
                ),
                (
                    Pattern::EnumVariant { variant: "Err".into(), bindings: vec![TRY_ERR.into()], enum_name: None },
                    Expr::Block(vec![stmt(StmtKind::Return(Some(Expr::EnumInit {
                        enum_name: "Result".into(),
                        variant: "Err".into(),
                        args: vec![Expr::Ident(TRY_ERR.into())],
                    })))]),
                ),
            ],
        })
    }

    /// Parses a comma-separated argument list up to (and consuming) the
    /// closing `)`. The opening `(` must already have been consumed.
    fn parse_call_args(&mut self) -> Result<Vec<Expr>, String> {
        let mut args = Vec::new();
        if self.peek() != Some(&Token::RParen) {
            loop {
                args.push(self.parse_expr()?);
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    // A trailing comma before the closer is allowed.
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RParen)?;
        Ok(args)
    }

    /// True when the token right after an already-consumed `(` looks like
    /// the start of a struct construction's named-field list (`ident :`)
    /// rather than a positional argument list — oxidized has no named
    /// function arguments, so this one token of lookahead is unambiguous.
    fn is_struct_init_field_list(&self) -> bool {
        matches!(self.peek(), Some(Token::Ident(_))) && self.tokens.get(self.pos) == Some(&Token::Colon)
    }

    /// Parses a struct construction's `field: expr, ...` list up to (and
    /// consuming) the closing `)`. The opening `(` must already have been
    /// consumed, and `is_struct_init_field_list` must already have
    /// confirmed this isn't a positional argument list.
    fn parse_struct_init_fields(&mut self) -> Result<Vec<(String, Expr)>, String> {
        let mut fields = Vec::new();
        loop {
            let err_idx = self.pos.saturating_sub(1);
            let field_name = match self.bump() {
                Token::Ident(n) => n.clone(),
                other => return Err(format!("expected field name, found {:?}{}", other, self.loc_at(err_idx))),
            };
            self.expect(Token::Colon)?;
            let value = self.parse_expr()?;
            fields.push((field_name, value));
            if self.peek() == Some(&Token::Comma) {
                self.bump();
                // A trailing comma before the closer is allowed.
                if self.peek() == Some(&Token::RParen) {
                    break;
                }
            } else {
                break;
            }
        }
        self.expect(Token::RParen)?;
        Ok(fields)
    }

    /// Parses a lambda's parameter list up to (and consuming) the closing
    /// `)`. The opening `(` must already have been consumed. Unlike
    /// `parse_fn_params`, a type annotation on any parameter is a parse
    /// error — lambdas are always fully dynamic (see `Expr::Lambda`).
    fn parse_lambda_params(&mut self) -> Result<Vec<String>, String> {
        let mut params = Vec::new();
        if self.peek() != Some(&Token::RParen) {
            loop {
                let err_idx = self.pos.saturating_sub(1);
                let name = match self.bump() {
                    Token::Ident(name) => name.clone(),
                    other => return Err(format!("expected parameter name, found {:?}{}", other, self.loc_at(err_idx))),
                };
                if self.peek() == Some(&Token::Colon) {
                    return Err(format!("lambda parameters cannot have type annotations{}", self.loc()));
                }
                params.push(name);
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    // A trailing comma before the closer is allowed.
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RParen)?;
        Ok(params)
    }

    /// Parses one `match` arm's pattern (the part before `=>`). Not
    /// ambiguous with the arm's expression body — they occupy fixed,
    /// structurally distinct grammar positions — so this needs no
    /// lookahead tricks beyond the one token that already distinguishes a
    /// variant pattern (`Name(...)` or `Enum::Name(...)`) from a plain
    /// catch-all `Binding` (a bare name with no following `(`).
    fn parse_pattern(&mut self) -> Result<Pattern, String> {
        let err_idx = self.pos.saturating_sub(1);
        match self.bump() {
            Token::Int(n) => Ok(Pattern::Literal(Literal::Int(*n))),
            Token::Float(n) => Ok(Pattern::Literal(Literal::Float(*n))),
            Token::Str(s) => {
                // Same brace rules as an expression string (`"}}"` is `}`),
                // but a pattern can't interpolate.
                let s = s.clone();
                match self.interpolated_string(&s, err_idx)? {
                    Expr::Literal(lit @ Literal::Str(_)) => Ok(Pattern::Literal(lit)),
                    _ => Err(format!(
                        "a string pattern can't contain `{{expr}}` interpolation (write `{{{{` for a literal brace){}",
                        self.loc_at(err_idx)
                    )),
                }
            }
            Token::True => Ok(Pattern::Literal(Literal::Bool(true))),
            Token::False => Ok(Pattern::Literal(Literal::Bool(false))),
            Token::Minus => match self.bump() {
                Token::Int(n) => Ok(Pattern::Literal(Literal::Int(-*n))),
                Token::Float(n) => Ok(Pattern::Literal(Literal::Float(-*n))),
                other => Err(format!("expected a number after `-` in a pattern, found {:?}{}", other, self.loc_at(err_idx))),
            },
            Token::Ident(name) if name == "_" => Ok(Pattern::Wildcard),
            Token::LParen => {
                let mut items = Vec::new();
                if self.peek() != Some(&Token::RParen) {
                    loop {
                        items.push(self.parse_pattern()?);
                        if self.peek() == Some(&Token::Comma) {
                            self.bump();
                            if self.peek() == Some(&Token::RParen) {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Token::RParen)?;
                Ok(Pattern::Tuple(items))
            }
            Token::Ident(name) => {
                let name = name.clone();
                let mut variant = name.clone();
                let mut enum_name = None;
                if self.peek() == Some(&Token::ColonColon) {
                    self.bump();
                    let err_idx = self.pos.saturating_sub(1);
                    variant = match self.bump() {
                        Token::Ident(v) => v.clone(),
                        Token::None => "None".to_string(),
                        other => return Err(format!("expected variant name after `::` in pattern, found {:?}{}", other, self.loc_at(err_idx))),
                    };
                    enum_name = Some(name.clone());
                    // `alias::Enum::Variant(..)`: the enum is `alias::Enum`.
                    if self.peek() == Some(&Token::ColonColon) {
                        self.bump();
                        let err_idx = self.pos.saturating_sub(1);
                        enum_name = Some(format!("{name}::{variant}"));
                        variant = match self.bump() {
                            Token::Ident(v) => v.clone(),
                            Token::None => "None".to_string(),
                            other => return Err(format!("expected variant name after `::` in pattern, found {:?}{}", other, self.loc_at(err_idx))),
                        };
                    }
                }
                // The qualifier as written (the code below also fills in
                // `Option`/`Result` for a bare `Some`/`Ok`/`Err`).
                let written_enum = enum_name.clone();
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let subs = self.parse_pattern_list()?;
                    // Payloads that are all plain names keep the flat form.
                    let flat: Option<Vec<String>> = subs
                        .iter()
                        .map(|p| match p {
                            Pattern::Binding(n) => Some(n.clone()),
                            Pattern::Wildcard => Some("_".to_string()),
                            _ => None,
                        })
                        .collect();
                    match flat {
                        Some(bindings) => {
                            // Special handling for `Some(x)` and `Ok(x)` / `Err(e)` without enum name
                            if variant == "Some" && enum_name.is_none() {
                                enum_name = Some("Option".to_string());
                            } else if (variant == "Ok" || variant == "Err") && enum_name.is_none() {
                                enum_name = Some("Result".to_string());
                            }
                            Ok(Pattern::EnumVariant { variant, bindings, enum_name: written_enum })
                        }
                        None => {
                            // Same special handling for nested patterns
                            if variant == "Some" && enum_name.is_none() {
                                enum_name = Some("Option".to_string());
                            } else if (variant == "Ok" || variant == "Err") && enum_name.is_none() {
                                enum_name = Some("Result".to_string());
                            }
                            Ok(Pattern::Variant { variant, subs, enum_name: written_enum })
                        }
                    }
                } else if self.peek() == Some(&Token::LBrace) {
                    self.bump();
                    let (fields, rest) = self.parse_pattern_fields()?;
                    Ok(Pattern::Fields { enum_name, name: variant, fields, rest })
                } else if variant != name {
                    // `Enum::Variant` with no parens — unambiguous (a plain
                    // `Binding` never contains `::`), so a zero-payload
                    // variant doesn't need the empty-parens rule here.
                    Ok(Pattern::EnumVariant { variant, bindings: Vec::new(), enum_name: written_enum })
                } else {
                    Ok(Pattern::Binding(name))
                }
            }
            Token::None => {
                // `None()` — enum variant for Option
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let subs = self.parse_pattern_list()?;
                    // Check if all are plain names (shouldn't be for None with no args)
                    let flat: Option<Vec<String>> = subs
                        .iter()
                        .map(|p| match p {
                            Pattern::Binding(n) => Some(n.clone()),
                            Pattern::Wildcard => Some("_".to_string()),
                            _ => None,
                        })
                        .collect();
                    match flat {
                        Some(bindings) => Ok(Pattern::EnumVariant {
                            variant: "None".to_string(),
                            bindings,
                            enum_name: None,
                        }),
                        None => Ok(Pattern::Variant {
                            variant: "None".to_string(),
                            subs,
                            enum_name: None,
                        }),
                    }
                } else {
                    Err(format!("`None` in pattern must be followed by `()`, found{}", self.loc_at(err_idx)))
                }
            }
            other => Err(format!("unexpected token {:?} in pattern{}", other, self.loc_at(err_idx))),
        }
    }

    /// A comma-separated pattern list up to (and consuming) the closing
    /// `)`; the opening `(` must already have been consumed.
    fn parse_pattern_list(&mut self) -> Result<Vec<Pattern>, String> {
        let mut subs = Vec::new();
        if self.peek() != Some(&Token::RParen) {
            loop {
                subs.push(self.parse_pattern()?);
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                    // A trailing comma before the closer is allowed.
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RParen)?;
        Ok(subs)
    }

    /// `field, other: pattern, ..` up to (and consuming) the closing `}` of
    /// a struct-style pattern. A bare `field` is shorthand for
    /// `field: field`.
    fn parse_pattern_fields(&mut self) -> Result<(Vec<(String, Pattern)>, bool), String> {
        let mut fields: Vec<(String, Pattern)> = Vec::new();
        let mut rest = false;
        while self.peek() != Some(&Token::RBrace) {
            if self.peek() == Some(&Token::DotDot) {
                self.bump();
                rest = true;
                break;
            }
            let err_idx = self.pos.saturating_sub(1);
            let fname = match self.bump() {
                Token::Ident(n) => n.clone(),
                other => return Err(format!("expected a field name in struct pattern, found {:?}{}", other, self.loc_at(err_idx))),
            };
            if fields.iter().any(|(n, _)| n == &fname) {
                return Err(format!("field `{fname}` appears twice in one pattern{}", self.loc_at(err_idx)));
            }
            let pat = if self.peek() == Some(&Token::Colon) {
                self.bump();
                self.parse_pattern()?
            } else {
                Pattern::Binding(fname.clone())
            };
            fields.push((fname, pat));
            if self.peek() == Some(&Token::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(Token::RBrace)?;
        Ok((fields, rest))
    }

    /// `{ field: Type, ... }` of a struct-style enum variant, starting at
    /// the `{`. Returns the field names and their types in order.
    fn parse_struct_variant_fields(&mut self, variant: &str) -> Result<(Vec<String>, Vec<TypeAnn>), String> {
        self.expect(Token::LBrace)?;
        let mut names: Vec<String> = Vec::new();
        let mut types = Vec::new();
        while self.peek() != Some(&Token::RBrace) {
            let err_idx = self.pos.saturating_sub(1);
            let fname = match self.bump() {
                Token::Ident(n) => n.clone(),
                other => return Err(format!("expected a field name in variant `{variant}`, found {:?}{}", other, self.loc_at(err_idx))),
            };
            if names.contains(&fname) {
                return Err(format!("variant `{variant}` declares field `{fname}` twice{}", self.loc_at(err_idx)));
            }
            self.expect(Token::Colon)?;
            types.push(self.parse_type_ann("type name in variant field")?);
            names.push(fname);
            if self.peek() == Some(&Token::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        if names.is_empty() {
            return Err(format!("struct-style variant `{variant}` needs at least one field; write it without braces{}", self.loc_at(self.pos.saturating_sub(1))));
        }
        self.expect(Token::RBrace)?;
        Ok((names, types))
    }

    /// A string literal, with `{expr}` segments interpolated.
    ///
    /// `"hi {name}, {n + 1}"` desugars to
    /// `"hi " + (name as String) + ", " + ((n + 1) as String)`, so nothing
    /// downstream (checker, transpiler) needs to know interpolation exists.
    /// `{{` and `}}` are literal braces; an empty `{}` is left as written so
    /// placeholder-style text keeps working. A string with no braces at all
    /// is returned untouched.
    fn interpolated_string(&self, s: &str, err_idx: usize) -> Result<Expr, String> {
        if !s.contains('{') && !s.contains('}') {
            return Ok(Expr::Literal(Literal::Str(s.to_string())));
        }
        let chars: Vec<char> = s.chars().collect();
        let mut parts: Vec<Expr> = Vec::new();
        let mut text = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    text.push('{');
                    i += 2;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    text.push('}');
                    i += 2;
                }
                '{' => {
                    let mut depth = 1;
                    let mut j = i + 1;
                    while j < chars.len() && depth > 0 {
                        match chars[j] {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                        j += 1;
                    }
                    if depth > 0 {
                        return Err(format!(
                            "unclosed `{{` in string interpolation (write `{{{{` for a literal brace){}",
                            self.loc_at(err_idx)
                        ));
                    }
                    let inner: String = chars[i + 1..j - 1].iter().collect();
                    if inner.trim().is_empty() {
                        text.push_str("{}");
                    } else {
                        if !text.is_empty() {
                            parts.push(Expr::Literal(Literal::Str(std::mem::take(&mut text))));
                        }
                        parts.push(self.parse_interpolation(inner.trim(), err_idx)?);
                    }
                    i = j;
                }
                c => {
                    text.push(c);
                    i += 1;
                }
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(Expr::Literal(Literal::Str(text)));
        }
        // Start from a string so `"{a}{b}"` concatenates rather than adds.
        let mut iter = parts.into_iter();
        let mut acc = iter.next().expect("at least one part");
        if !matches!(acc, Expr::Literal(Literal::Str(_))) {
            acc = Expr::Binary {
                lhs: Box::new(Expr::Literal(Literal::Str(String::new()))),
                op: crate::ast::BinOp::Add,
                rhs: Box::new(acc),
            };
        }
        for part in iter {
            acc = Expr::Binary { lhs: Box::new(acc), op: crate::ast::BinOp::Add, rhs: Box::new(part) };
        }
        Ok(acc)
    }

    /// Parses one `{...}` interpolation body into `(expr as String)`.
    fn parse_interpolation(&self, inner: &str, err_idx: usize) -> Result<Expr, String> {
        let fail = |why: String| format!("bad string interpolation `{{{inner}}}`: {why}{}", self.loc_at(err_idx));
        let tokens = crate::lexer::tokenize(inner).map_err(&fail)?;
        let mut sub = Parser::new(&tokens);
        sub.fn_ctx = self.fn_ctx;
        let expr = sub.parse_expr().map_err(&fail)?;
        if sub.pos < tokens.len() {
            return Err(fail("expected a single expression".into()));
        }
        Ok(Expr::Cast { value: Box::new(expr), ty: TypeAnn::Name("String".into()) })
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let err_idx = self.pos.saturating_sub(1);
        match self.bump() {
            Token::Int(n) => Ok(Expr::Literal(Literal::Int(*n))),
            Token::Float(n) => Ok(Expr::Literal(Literal::Float(*n))),
            Token::Str(s) => self.interpolated_string(s, err_idx),
            Token::True => Ok(Expr::Literal(Literal::Bool(true))),
            Token::False => Ok(Expr::Literal(Literal::Bool(false))),
            Token::None => {
                // `None` can be either:
                // 1. A literal value: `None` (for backward compat with dynamic code)
                // 2. An enum variant: `None()` (for Option type)
                if self.peek() == Some(&Token::LParen) {
                    // `None()` — treat as enum variant construction
                    self.bump(); // consume `(`
                    let args = self.parse_call_args()?;
                    Ok(Expr::EnumInit {
                        enum_name: "Option".to_string(),
                        variant: "None".to_string(),
                        args,
                    })
                } else {
                    // `None` literal — backward compat with dynamic code
                    Ok(Expr::Literal(Literal::None))
                }
            }
            Token::Fn => {
                // `fn(params) { body }` — a lambda literal, expression
                // position only (a statement starting with `fn` is always
                // a named function declaration — see `parse_stmt_kind`).
                self.expect(Token::LParen)?;
                let params = self.parse_lambda_params()?;
                if self.peek() == Some(&Token::RArrow) {
                    return Err(format!("lambda cannot have a return type annotation{}", self.loc()));
                }
                let saved = std::mem::replace(&mut self.fn_ctx, 2);
                let body = self.parse_block();
                self.fn_ctx = saved;
                Ok(Expr::Lambda { params, body: body? })
            }
            Token::If => self.parse_if_expr(),
            Token::Match => {
                // Scrutinee is parsed the same way `if`/`while` parse their
                // condition — `parse_expr()` directly, never a
                // struct-init-permissive variant — so a following `{`
                // starts the match's arm list rather than being misread as
                // a struct literal (see `parse_if`).
                let scrutinee = self.parse_expr()?;
                self.expect(Token::LBrace)?;
                let mut arms = Vec::new();
                while self.peek() != Some(&Token::RBrace) {
                    let mut pattern = self.parse_pattern()?;
                    if self.peek() == Some(&Token::If) {
                        self.bump();
                        let guard = self.parse_expr()?;
                        pattern = Pattern::Guarded(Box::new(pattern), Box::new(guard));
                    }
                    self.expect(Token::FatArrow)?;
                    // `=> { stmts }` — a block arm; anything else is one expression.
                    let body = if self.peek() == Some(&Token::LBrace) {
                        let mut stmts = self.parse_block()?;
                        tail_if_to_value(&mut stmts);
                        Expr::Block(stmts)
                    } else {
                        self.parse_expr()?
                    };
                    arms.push((pattern, body));
                    if self.peek() == Some(&Token::Comma) {
                        self.bump();
                        // A trailing comma before the closer is allowed.
                        if self.peek() == Some(&Token::RBrace) {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                self.expect(Token::RBrace)?;
                Ok(Expr::Match { scrutinee: Box::new(scrutinee), arms })
            }
            Token::Print => {
                // `print(...)` — keyword-token call.
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let args = self.parse_call_args()?;
                    Ok(Expr::Call {
                        callee: Box::new(Expr::Ident("print".into())),
                        args,
                    })
                } else {
                    Err("expected `(` after print".into())
                }
            }
            Token::Assert => {
                // `assert(...)` — keyword-token call.
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let args = self.parse_call_args()?;
                    Ok(Expr::Call {
                        callee: Box::new(Expr::Ident("assert".into())),
                        args,
                    })
                } else {
                    Err("expected `(` after assert".into())
                }
            }
            Token::Ident(name) => {
                if self.peek() == Some(&Token::ColonColon) {
                    self.bump();
                    let err_idx = self.pos.saturating_sub(1);
                    let member = match self.bump() {
                        Token::Ident(v) => v.clone(),
                        // `Option::None()`: `None` is a keyword token but is also a variant name.
                        Token::None => "None".to_string(),
                        other => return Err(format!("expected a name after `::`, found {:?}{}", other, self.loc_at(err_idx))),
                    };
                    // `alias::Enum::Variant(..)`: a variant of an enum that an
                    // `import ... as alias` brought in under the qualified name
                    // `alias::Enum`.
                    if self.peek() == Some(&Token::ColonColon) {
                        self.bump();
                        let err_idx = self.pos.saturating_sub(1);
                        let variant = match self.bump() {
                            Token::Ident(v) => v.clone(),
                            Token::None => "None".to_string(),
                            other => return Err(format!("expected a variant name after `{name}::{member}::`, found {:?}{}", other, self.loc_at(err_idx))),
                        };
                        if self.peek() != Some(&Token::LParen) {
                            return Err(format!(
                                "`{name}::{member}::{variant}` must be followed by `(` — enum variants are always constructed with parentheses, even with no payload{}",
                                self.loc_at(self.pos.saturating_sub(2))
                            ));
                        }
                        self.bump();
                        let args = self.parse_call_args()?;
                        return Ok(Expr::EnumInit { enum_name: format!("{name}::{member}"), variant, args });
                    }
                    if self.peek() != Some(&Token::LParen) {
                        return Err(format!(
                            "`{name}::{member}` must be followed by `(` — enum variants are always \
                             constructed with parentheses, even with no payload (`{name}::{member}()`){}",
                            self.loc_at(self.pos.saturating_sub(2))
                        ));
                    }
                    self.bump();
                    // A qualified path is ambiguous at parse time between
                    // an enum-variant construction and a reference into an
                    // `import ... as {name}`-aliased module (a qualified
                    // function call or struct construction) — see
                    // `pipeline::qualify_stmts`. Named fields (`field:
                    // value`, disambiguated the same way as the unqualified
                    // case just below) can only be a qualified struct
                    // construction; positional args are resolved later, once
                    // both the enum and alias namespaces are known (see
                    // `typecheck::check_expr`'s `Expr::EnumInit` arm).
                    if self.is_struct_init_field_list() {
                        let fields = self.parse_struct_init_fields()?;
                        Ok(Expr::StructInit { name: format!("{name}::{member}"), fields })
                    } else {
                        let args = self.parse_call_args()?;
                        Ok(Expr::EnumInit { enum_name: name.clone(), variant: member, args })
                    }
                } else if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    if self.is_struct_init_field_list() {
                        let fields = self.parse_struct_init_fields()?;
                        Ok(Expr::StructInit { name: name.clone(), fields })
                    } else {
                        let args = self.parse_call_args()?;
                        // `Ok(x)` / `Err(e)` are shorthand for `Result::Ok(x)` / `Result::Err(e)`.
                        // `Some(x)` is shorthand for `Option::Some(x)`.
                        // All these names are reserved, so a program can never define its own.
                        if name == "Ok" || name == "Err" {
                            if args.len() != 1 {
                                return Err(format!(
                                    "`{}` takes exactly one value, got {}{}",
                                    name,
                                    args.len(),
                                    self.loc_at(err_idx)
                                ));
                            }
                            return Ok(Expr::EnumInit {
                                enum_name: "Result".into(),
                                variant: name.clone(),
                                args,
                            });
                        } else if name == "Some" {
                            if args.len() != 1 {
                                return Err(format!(
                                    "`Some` takes exactly one value, got {}{}",
                                    args.len(),
                                    self.loc_at(err_idx)
                                ));
                            }
                            return Ok(Expr::EnumInit {
                                enum_name: "Option".into(),
                                variant: "Some".to_string(),
                                args,
                            });
                        }
                        Ok(Expr::Call {
                            callee: Box::new(Expr::Ident(name.clone())),
                            args,
                        })
                    }
                } else {
                    Ok(Expr::Ident(name.clone()))
                }
            }
            Token::LParen => {
                let first = self.parse_expr()?;
                if self.peek() != Some(&Token::Comma) {
                    self.expect(Token::RParen)?;
                    // `(fn(x) { ... })(5)` — an immediately-invoked lambda;
                    // `(f)(5)` — any parenthesized callee. The checker rejects
                    // one that can't be a function (`(a + b)(1)`).
                    if self.peek() == Some(&Token::LParen) && !self.current_on_new_line() {
                        self.bump();
                        let args = self.parse_call_args()?;
                        return Ok(Expr::Call { callee: Box::new(first), args });
                    }
                    return Ok(first);
                }
                // `(a, b, ...)` — a tuple. A trailing comma is allowed, and
                // is how a one-element tuple is written: `(a,)`.
                let mut items = vec![first];
                while self.peek() == Some(&Token::Comma) {
                    self.bump();
                    if self.peek() == Some(&Token::RParen) {
                        break;
                    }
                    items.push(self.parse_expr()?);
                }
                self.expect(Token::RParen)?;
                Ok(Expr::Tuple(items))
            }
            Token::LBracket => {
                let mut items = Vec::new();
                if self.peek() != Some(&Token::RBracket) {
                    loop {
                        items.push(self.parse_expr()?);
                        if self.peek() == Some(&Token::Comma) {
                            self.bump();
                            // A trailing comma before the closer is allowed.
                            if self.peek() == Some(&Token::RBracket) {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Token::RBracket)?;
                Ok(Expr::List(items))
            }
            Token::LBrace => {
                // Map literal `{k: v, ...}`: desugared to nested
                // `map_set(map_set(map_new(), k, v), ...)` so the checker,
                // transpiler and runtime need no new node. `{}` is an empty map.
                let call = |name: &str, args: Vec<Expr>| Expr::Call {
                    callee: Box::new(Expr::Ident(name.to_string())),
                    args,
                };
                let mut acc = call("map_new", Vec::new());
                if self.peek() != Some(&Token::RBrace) {
                    loop {
                        let key = self.parse_expr()?;
                        self.expect(Token::Colon)?;
                        let val = self.parse_expr()?;
                        acc = call("map_set", vec![acc, key, val]);
                        if self.peek() == Some(&Token::Comma) {
                            self.bump();
                            // A trailing comma before the closer is allowed.
                            if self.peek() == Some(&Token::RBrace) {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Token::RBrace)?;
                Ok(acc)
            }
            other => Err(format!("unexpected token {:?} in expression{}", other, self.loc_at(err_idx))),
        }
    }
}

/// Adds an `impl Name<T: Bound, ...>` header's type parameters and bounds to
/// each of its methods (skipping names a method already declares itself).
fn merge_impl_generics(methods: &mut [crate::ast::FunctionDef], generics: (Vec<String>, Vec<(String, String)>)) {
    let (type_params, bounds) = generics;
    if type_params.is_empty() {
        return;
    }
    for fd in methods {
        for tp in &type_params {
            if !fd.type_params.contains(tp) {
                fd.type_params.push(tp.clone());
            }
        }
        for b in &bounds {
            if !fd.bounds.contains(b) {
                fd.bounds.push(b.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn parse(source: &str) -> Result<Vec<Stmt>, String> {
        let tokens = tokenize(source).map_err(|e| e.to_string())?;
        Parser::new(&tokens).parse_program()
    }

    fn is_int5(e: &Expr) -> bool {
        matches!(e, Expr::Literal(Literal::Int(5)))
    }

    #[test]
    fn parse_let_int() {
        let stmts = parse("let x = 5").unwrap();
        assert_eq!(stmts.len(), 1);
        match &stmts[0].kind {
            StmtKind::Let { name, ty, value } => {
                assert_eq!(name, "x");
                assert!(ty.is_none());
                assert!(is_int5(value));
            }
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_let_with_type() {
        let stmts = parse("let x: i32 = 5").unwrap();
        assert_eq!(stmts.len(), 1);
        match &stmts[0].kind {
            StmtKind::Let { name, ty, value } => {
                assert_eq!(name, "x");
                assert_eq!(ty.as_ref(), Some(&TypeAnn::Name("i32".into())));
                assert!(is_int5(value));
            }
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_fn_no_ret() {
        let src = "fn add(a: i32, b: i32) {\n    let r = a + b\n    return r\n}";
        let stmts = parse(src).unwrap();
        assert_eq!(stmts.len(), 1);
        match &stmts[0].kind {
            StmtKind::Fn(fd) => {
                assert_eq!(fd.name, "add");
                assert_eq!(fd.params.len(), 2);
                assert_eq!(&fd.params[0].0, "a");
                assert_eq!(&fd.params[0].1, &Some(TypeAnn::Name("i32".into())));
                assert_eq!(&fd.params[1].0, "b");
                assert_eq!(&fd.params[1].1, &Some(TypeAnn::Name("i32".into())));
                assert!(fd.return_type.is_none());
                assert_eq!(fd.body.len(), 2);
            }
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_fn_with_ret() {
        let src = "fn id(x: i32) -> i32 {\n    return x\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => assert_eq!(fd.return_type.as_ref(), Some(&TypeAnn::Name("i32".into()))),
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn if_as_a_value_is_a_two_armed_match() {
        let stmts = parse("let y = if a > 1 { 10 } else if a > 0 { 5 } else { 0 }").unwrap();
        let StmtKind::Let { value: Expr::Match { arms, .. }, .. } = &stmts[0].kind else {
            panic!("expected a match, got {:?}", stmts[0].kind)
        };
        assert_eq!(arms.len(), 2);
        assert!(matches!(arms[0].0, Pattern::Literal(Literal::Bool(true))));
        assert!(matches!(arms[1].0, Pattern::Wildcard));
        // The `else if` nests as the second arm's value.
        assert!(matches!(arms[1].1, Expr::Match { .. }));
        // A non-Bool-looking condition keeps statement-`if` truthiness via `!!`.
        let stmts = parse("let y = if a { 1 } else { 2 }").unwrap();
        let StmtKind::Let { value: Expr::Match { scrutinee, .. }, .. } = &stmts[0].kind else { panic!() };
        assert!(matches!(scrutinee.as_ref(), Expr::Unary { op: crate::ast::UnOp::Not, .. }));
    }

    #[test]
    fn if_as_a_value_requires_else() {
        let err = parse("let y = if a { 1 }").unwrap_err();
        assert!(err.contains("needs an `else`"), "{err}");
    }

    #[test]
    fn a_trailing_if_else_in_a_match_arm_block_gives_the_block_its_value() {
        let stmts = parse("let r = match e { E::A() => { if c { 1 } else { 2 } }, E::B() => { 3 } }").unwrap();
        let StmtKind::Let { value: Expr::Match { arms, .. }, .. } = &stmts[0].kind else { panic!() };
        let Expr::Block(body) = &arms[0].1 else { panic!("expected a block") };
        assert!(matches!(&body[0].kind, StmtKind::ExprStmt(Expr::Match { .. })), "{:?}", body[0].kind);
        // Without an `else` the `if` stays a statement.
        let stmts = parse("match e { E::A() => { if c { f() } }, E::B() => { g() } }").unwrap();
        let StmtKind::ExprStmt(Expr::Match { arms, .. }) = &stmts[0].kind else { panic!() };
        let Expr::Block(body) = &arms[0].1 else { panic!("expected a block") };
        assert!(matches!(&body[0].kind, StmtKind::If { .. }));
    }

    #[test]
    fn parse_if_else() {
        let src = "if true {\n    let x = 1\n} else {\n    let x = 2\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::If { cond, then_block, else_block } => {
                assert!(matches!(cond, Expr::Literal(Literal::Bool(true))));
                assert_eq!(then_block.len(), 1);
                assert!(else_block.is_some());
                assert_eq!(else_block.as_ref().unwrap().len(), 1);
            }
            other => panic!("expected If, got {:?}", other),
        }
    }

    #[test]
    fn parse_while() {
        let src = "while true {\n    print(1)\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::While { cond, body } => {
                assert!(matches!(cond, Expr::Literal(Literal::Bool(true))));
                assert_eq!(body.len(), 1);
            }
            other => panic!("expected While, got {:?}", other),
        }
    }

    #[test]
    fn parse_for_loop() {
        let src = "for x in xs {\n    print(x)\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::For { var, iterable, body } => {
                assert_eq!(var, "x");
                assert!(matches!(iterable, Expr::Ident(n) if n == "xs"));
                assert_eq!(body.len(), 1);
            }
            other => panic!("expected For, got {:?}", other),
        }
    }

    #[test]
    fn parse_break_in_nested_loop() {
        let src = "for x in xs {\n    while true {\n        break\n    }\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::For { body, .. } => match &body[0].kind {
                StmtKind::While { body: inner, .. } => {
                    assert!(matches!(inner[0].kind, StmtKind::Break));
                }
                other => panic!("expected While, got {:?}", other),
            },
            other => panic!("expected For, got {:?}", other),
        }
    }

    #[test]
    fn parse_continue_inside_if() {
        let src = "while true {\n    if x {\n        continue\n    }\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::While { body, .. } => match &body[0].kind {
                StmtKind::If { then_block, .. } => {
                    assert!(matches!(then_block[0].kind, StmtKind::Continue));
                }
                other => panic!("expected If, got {:?}", other),
            },
            other => panic!("expected While, got {:?}", other),
        }
    }

    #[test]
    fn parse_modulo() {
        let stmts = parse("5 % 2").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(Expr::Binary { op, .. }) => {
                assert_eq!(op, &crate::ast::BinOp::Mod);
            }
            other => panic!("expected Binary Mod, got {:?}", other),
        }
    }

    #[test]
    fn parse_struct_def() {
        let stmts = parse("struct Point {\n    x: Int,\n    y: Int\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::StructDef(sd) => {
                assert_eq!(sd.name, "Point");
                assert_eq!(sd.fields.len(), 2);
                assert_eq!(sd.fields[0].0, "x");
                assert_eq!(sd.fields[1].0, "y");
            }
            other => panic!("expected StructDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_impl_block() {
        let src = "impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n    fn add(self, other) {\n        return self\n    }\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::ImplBlock { struct_name, methods } => {
                assert_eq!(struct_name, "Point");
                assert_eq!(methods.len(), 2);
                assert_eq!(methods[0].name, "dist");
                assert_eq!(methods[0].params[0].0, "self");
                assert_eq!(methods[1].name, "add");
                assert_eq!(methods[1].params.len(), 2);
            }
            other => panic!("expected ImplBlock, got {:?}", other),
        }
    }

    #[test]
    fn parse_generic_fn() {
        let stmts = parse("fn identity<T>(x: T) -> T {\n    return x\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => {
                assert_eq!(fd.type_params, vec!["T".to_string()]);
                assert_eq!(fd.params[0].1, Some(TypeAnn::Name("T".into())));
            }
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_generic_fn_multiple_type_params() {
        let stmts = parse("fn pair<A, B>(a: A, b: B) {\n    return a\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => {
                assert_eq!(fd.type_params, vec!["A".to_string(), "B".to_string()]);
            }
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_non_generic_fn_has_empty_type_params() {
        let stmts = parse("fn f(x) {\n    return x\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => assert!(fd.type_params.is_empty()),
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_generic_struct() {
        let stmts = parse("struct Box<T> {\n    value: T\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::StructDef(sd) => {
                assert_eq!(sd.type_params, vec!["T".to_string()]);
                assert_eq!(sd.fields[0].1, Some(TypeAnn::Name("T".into())));
            }
            other => panic!("expected StructDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_empty_impl_block() {
        let stmts = parse("impl Point {\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::ImplBlock { struct_name, methods } => {
                assert_eq!(struct_name, "Point");
                assert!(methods.is_empty());
            }
            other => panic!("expected ImplBlock, got {:?}", other),
        }
    }

    #[test]
    fn parse_method_call() {
        let stmts = parse("let d = p.dist()").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::MethodCall { receiver, method, args } => {
                    assert!(matches!(receiver.as_ref(), Expr::Ident(n) if n == "p"));
                    assert_eq!(method, "dist");
                    assert!(args.is_empty());
                }
                other => panic!("expected MethodCall, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_method_call_with_args() {
        let stmts = parse("p.add(q, 1)").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(Expr::MethodCall { method, args, .. }) => {
                assert_eq!(method, "add");
                assert_eq!(args.len(), 2);
            }
            other => panic!("expected MethodCall, got {:?}", other),
        }
    }

    #[test]
    fn parse_method_call_is_not_confused_with_field_access() {
        let stmts = parse("let x = p.field").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => {
                assert!(matches!(value, Expr::FieldAccess { .. }));
            }
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_lambda() {
        let stmts = parse("let f = fn(x, y) {\n    return x + y\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Lambda { params, body } => {
                    assert_eq!(params, &vec!["x".to_string(), "y".to_string()]);
                    assert_eq!(body.len(), 1);
                }
                other => panic!("expected Lambda, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_lambda_no_params() {
        let stmts = parse("let f = fn() {\n    return 1\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Lambda { params, .. } => assert!(params.is_empty()),
                other => panic!("expected Lambda, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_lambda_rejects_param_type_annotation() {
        assert!(parse("let f = fn(x: i32) { return x }").is_err());
    }

    #[test]
    fn parse_lambda_rejects_return_type_annotation() {
        assert!(parse("let f = fn(x) -> i32 { return x }").is_err());
    }

    #[test]
    fn parse_return_of_named_fn_declaration_is_still_no_value() {
        // `return` immediately followed by a *named* function declaration
        // statement is `return` with no value, not an attempt to return a
        // lambda — see `parse_return`'s `Token::Fn` arm.
        let src = "fn f() {\n    return\n    fn g() {\n    }\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => {
                assert_eq!(fd.body.len(), 2);
                assert!(matches!(&fd.body[0].kind, StmtKind::Return(None)));
                assert!(matches!(&fd.body[1].kind, StmtKind::Fn(_)));
            }
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_return_of_lambda() {
        let stmts = parse("fn f() {\n    return fn(x) {\n        return x\n    }\n}").unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => match &fd.body[0].kind {
                StmtKind::Return(Some(Expr::Lambda { .. })) => {}
                other => panic!("expected Return(Some(Lambda)), got {:?}", other),
            },
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_enum_def() {
        let src = "enum Shape {\n    Circle(Int),\n    Rect(Int, Int),\n    Point\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::EnumDef { name, variants, .. } => {
                assert_eq!(name, "Shape");
                assert_eq!(variants.len(), 3);
                assert_eq!(variants[0].0, "Circle");
                assert_eq!(variants[0].1, vec![TypeAnn::Name("Int".into())]);
                assert_eq!(variants[1].0, "Rect");
                assert_eq!(variants[1].1.len(), 2);
                assert_eq!(variants[2].0, "Point");
                assert!(variants[2].1.is_empty());
            }
            other => panic!("expected EnumDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_enum_construction() {
        let stmts = parse("let c = Shape::Circle(5)").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::EnumInit { enum_name, variant, args } => {
                    assert_eq!(enum_name, "Shape");
                    assert_eq!(variant, "Circle");
                    assert_eq!(args.len(), 1);
                }
                other => panic!("expected EnumInit, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_enum_construction_no_args() {
        let stmts = parse("let p = Shape::Point()").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::EnumInit { variant, args, .. } => {
                    assert_eq!(variant, "Point");
                    assert!(args.is_empty());
                }
                other => panic!("expected EnumInit, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_qualified_struct_construction() {
        // `alias::Name(field: value)` — named fields disambiguate this
        // from `alias::Variant(args)` enum construction at parse time; see
        // `Parser::is_struct_init_field_list`.
        let stmts = parse("let c = shapes::Circle(r: 5)").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::StructInit { name, fields } => {
                    assert_eq!(name, "shapes::Circle");
                    assert_eq!(fields.len(), 1);
                    assert_eq!(fields[0].0, "r");
                }
                other => panic!("expected StructInit, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_qualified_call_parses_as_enum_init_pending_resolution() {
        // Positional args are ambiguous between an enum-variant
        // construction and a qualified function call until typecheck knows
        // both the enum and import-alias namespaces — see
        // `typecheck::check_expr`'s `Expr::EnumInit` arm.
        let stmts = parse("let x = shapes::helper(1, 2)").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::EnumInit { enum_name, variant, args } => {
                    assert_eq!(enum_name, "shapes");
                    assert_eq!(variant, "helper");
                    assert_eq!(args.len(), 2);
                }
                other => panic!("expected EnumInit, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_match_with_variant_and_wildcard() {
        let src = "let a = match s {\n    Circle(r) => r,\n    _ => 0\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Match { scrutinee, arms } => {
                    assert!(matches!(scrutinee.as_ref(), Expr::Ident(n) if n == "s"));
                    assert_eq!(arms.len(), 2);
                    match &arms[0].0 {
                        Pattern::EnumVariant { variant, bindings, .. } => {
                            assert_eq!(variant, "Circle");
                            assert_eq!(bindings, &vec!["r".to_string()]);
                        }
                        other => panic!("expected EnumVariant pattern, got {:?}", other),
                    }
                    assert!(matches!(arms[1].0, Pattern::Wildcard));
                }
                other => panic!("expected Match, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_match_with_qualified_variant_pattern() {
        let src = "let a = match s {\n    Shape::Circle(r) => r,\n    Shape::Point => 0\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Match { arms, .. } => {
                    match &arms[0].0 {
                        Pattern::EnumVariant { variant, .. } => assert_eq!(variant, "Circle"),
                        other => panic!("expected EnumVariant, got {:?}", other),
                    }
                    match &arms[1].0 {
                        Pattern::EnumVariant { variant, bindings, .. } => {
                            assert_eq!(variant, "Point");
                            assert!(bindings.is_empty());
                        }
                        other => panic!("expected EnumVariant, got {:?}", other),
                    }
                }
                other => panic!("expected Match, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_match_with_literal_and_binding_patterns() {
        let src = "let a = match n {\n    0 => \"zero\",\n    x => \"many\"\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Match { arms, .. } => {
                    assert!(matches!(arms[0].0, Pattern::Literal(Literal::Int(0))));
                    assert!(matches!(&arms[1].0, Pattern::Binding(n) if n == "x"));
                }
                other => panic!("expected Match, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_struct_init() {
        let stmts = parse("let p = Point(x: 1, y: 2)").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::StructInit { name, fields } => {
                    assert_eq!(name, "Point");
                    assert_eq!(fields.len(), 2);
                    assert_eq!(fields[0].0, "x");
                    assert!(matches!(fields[0].1, Expr::Literal(Literal::Int(1))));
                }
                other => panic!("expected StructInit, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_field_access() {
        let stmts = parse("let x = p.x").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::FieldAccess { target, field } => {
                    assert!(matches!(target.as_ref(), Expr::Ident(n) if n == "p"));
                    assert_eq!(field, "x");
                }
                other => panic!("expected FieldAccess, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_chained_field_access() {
        let stmts = parse("let x = a.b.c").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::FieldAccess { target, field } => {
                    assert_eq!(field, "c");
                    assert!(matches!(target.as_ref(), Expr::FieldAccess { field, .. } if field == "b"));
                }
                other => panic!("expected FieldAccess, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_plain_call_is_not_confused_with_struct_init() {
        let stmts = parse("f(1, 2)").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(Expr::Call { args, .. }) => {
                assert_eq!(args.len(), 2);
            }
            other => panic!("expected Call, got {:?}", other),
        }
    }

    #[test]
    fn parse_import() {
        let stmts = parse(r#"import "utils.ox""#).unwrap();
        match &stmts[0].kind {
            StmtKind::Import { path, alias } => {
                assert_eq!(path, "utils.ox");
                assert!(alias.is_none());
            }
            other => panic!("expected Import, got {:?}", other),
        }
    }

    #[test]
    fn parse_import_with_alias() {
        let stmts = parse(r#"import "shapes.ox" as shapes"#).unwrap();
        match &stmts[0].kind {
            StmtKind::Import { path, alias } => {
                assert_eq!(path, "shapes.ox");
                assert_eq!(alias.as_deref(), Some("shapes"));
            }
            other => panic!("expected Import, got {:?}", other),
        }
    }

    #[test]
    fn parse_import_alias_requires_identifier() {
        assert!(parse(r#"import "shapes.ox" as "oops""#).is_err());
    }

    #[test]
    fn parse_import_requires_string_path() {
        assert!(parse("import 5").is_err());
    }

    #[test]
    fn parse_expr_stmt_call() {
        let stmts = parse("print(1 + 2)").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(expr) => match expr {
                Expr::Call { callee, args } => {
                    assert_eq!(args.len(), 1);
                    match &args[0] {
                        Expr::Binary { op, .. } => assert_eq!(op, &crate::ast::BinOp::Add),
                        other => panic!("expected Add, got {:?}", other),
                    }
                    match callee.as_ref() {
                        Expr::Ident(n) if n == "print" => {}
                        other => panic!("expected print, got {:?}", other),
                    }
                }
                other => panic!("expected Call, got {:?}", other),
            },
            other => panic!("expected ExprStmt, got {:?}", other),
        }
    }

    #[test]
    fn parse_binary_precedence() {
        let stmts = parse("1 + 2 * 3").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(expr) => match expr {
                Expr::Binary { op, lhs, rhs } => {
                    assert_eq!(op, &crate::ast::BinOp::Add);
                    assert!(matches!(lhs.as_ref(), Expr::Literal(Literal::Int(1))));
                    match rhs.as_ref() {
                        Expr::Binary { op: rhs_op, lhs: rhs_lhs, rhs: rhs_rhs } => {
                            assert_eq!(rhs_op, &crate::ast::BinOp::Mul);
                            assert!(matches!(rhs_lhs.as_ref(), Expr::Literal(Literal::Int(2))));
                            assert!(matches!(rhs_rhs.as_ref(), Expr::Literal(Literal::Int(3))));
                        }
                        other => panic!("expected inner Binary, got {:?}", other),
                    }
                }
                other => panic!("expected outer Binary, got {:?}", other),
            },
            other => panic!("expected ExprStmt, got {:?}", other),
        }
    }

    #[test]
    fn parse_unary_minus() {
        let stmts = parse("let x = -5").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Unary { op, expr } => {
                    assert_eq!(op, &crate::ast::UnOp::Neg);
                    assert!(matches!(expr.as_ref(), Expr::Literal(Literal::Int(5))));
                }
                other => panic!("expected Unary, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_logical_precedence() {
        // `a || b && c` should group as `a || (b && c)`.
        let stmts = parse("a || b && c").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(Expr::Binary { op, lhs, rhs }) => {
                assert_eq!(op, &crate::ast::BinOp::Or);
                assert!(matches!(lhs.as_ref(), Expr::Ident(n) if n == "a"));
                match rhs.as_ref() {
                    Expr::Binary { op: inner_op, .. } => {
                        assert_eq!(inner_op, &crate::ast::BinOp::And);
                    }
                    other => panic!("expected inner And, got {:?}", other),
                }
            }
            other => panic!("expected outer Or, got {:?}", other),
        }
    }

    #[test]
    fn parse_not_binds_tighter_than_and() {
        // `!a && b` should parse as `(!a) && b`, not `!(a && b)`.
        let stmts = parse("!a && b").unwrap();
        match &stmts[0].kind {
            StmtKind::ExprStmt(Expr::Binary { op, lhs, rhs }) => {
                assert_eq!(op, &crate::ast::BinOp::And);
                match lhs.as_ref() {
                    Expr::Unary { op: crate::ast::UnOp::Not, expr } => {
                        assert!(matches!(expr.as_ref(), Expr::Ident(n) if n == "a"));
                    }
                    other => panic!("expected Not, got {:?}", other),
                }
                assert!(matches!(rhs.as_ref(), Expr::Ident(n) if n == "b"));
            }
            other => panic!("expected And, got {:?}", other),
        }
    }

    #[test]
    fn parse_index() {
        let stmts = parse("let x = xs[0]").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Index { target, index } => {
                    assert!(matches!(target.as_ref(), Expr::Ident(n) if n == "xs"));
                    assert!(matches!(index.as_ref(), Expr::Literal(Literal::Int(0))));
                }
                other => panic!("expected Index, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_nested_index() {
        let stmts = parse("let x = xs[0][1]").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Index { target, .. } => {
                    assert!(matches!(target.as_ref(), Expr::Index { .. }));
                }
                other => panic!("expected outer Index, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_unterminated_index_errors() {
        assert!(parse("let x = xs[0").is_err());
    }

    #[test]
    fn parse_list() {
        let stmts = parse("let xs = [1, 2, 3]").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::List(items) => {
                    assert_eq!(items.len(), 3);
                    assert!(matches!(&items[0], Expr::Literal(Literal::Int(1))));
                }
                other => panic!("expected List, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_empty_block() {
        let src = "fn f() {\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => assert!(fd.body.is_empty()),
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_return_none() {
        let src = "fn f() {\n    return\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => match &fd.body[0].kind {
                StmtKind::Return(None) => {}
                other => panic!("expected Return(None), got {:?}", other),
            },
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_else_if() {
        let src = "if false {\n    let a = 1\n} else if true {\n    let a = 2\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::If { else_block, .. } => {
                let else_stmts = else_block.as_ref().unwrap();
                assert_eq!(else_stmts.len(), 1);
                match &else_stmts[0].kind {
                    StmtKind::If { cond, .. } => assert!(matches!(cond, Expr::Literal(Literal::Bool(true)))),
                    other => panic!("expected inner If, got {:?}", other),
                }
            }
            other => panic!("expected If, got {:?}", other),
        }
    }

    #[test]
    fn parse_float_expr() {
        let stmts = parse("let x = 1.5 + 2.0").unwrap();
        match &stmts[0].kind {
            StmtKind::Let { value, .. } => match value {
                Expr::Binary { lhs, rhs, .. } => {
                    assert!(matches!(lhs.as_ref(), Expr::Literal(Literal::Float(1.5))));
                    assert!(matches!(rhs.as_ref(), Expr::Literal(Literal::Float(2.0))));
                }
                other => panic!("expected Binary, got {:?}", other),
            },
            other => panic!("expected Let, got {:?}", other),
        }
    }

    #[test]
    fn parse_error_unexpected_token() {
        let err = parse("let = 5").unwrap_err();
        assert!(err.contains("identifier"));
    }

    #[test]
    fn parse_error_unexpected_eof() {
        let err = parse("let x =").unwrap_err();
        assert!(err.contains("EOF") || err.contains("unexpected"));
    }

    #[test]
    fn parse_error_missing_rbrace() {
        let err = parse("fn f() {").unwrap_err();
        assert!(err.contains('}') || err.contains("EOF"));
    }

    #[test]
    fn parse_error_with_positions_includes_location() {
        // `let` on its own line has no identifier following it — a parse
        // error on line 2.
        let spans = crate::lexer::tokenize_with_spans("let x = 1\nlet = 5").unwrap();
        let tokens: Vec<Token> = spans.iter().map(|(t, ..)| t.clone()).collect();
        let positions: Vec<(usize, usize)> = spans.iter().map(|(_, l, c)| (*l, *c)).collect();
        let err = Parser::new_with_positions(&tokens, &positions)
            .parse_program()
            .unwrap_err();
        assert!(err.contains("line 2"), "error was: {err}");
    }
    #[test]
    fn parse_trait_def_with_bodyless_signatures() {
        let src = "trait Shape {\n    fn area(self) -> Float\n    fn scaled(self, k: Float) -> Float;\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::TraitDef { name, methods } => {
                assert_eq!(name, "Shape");
                assert_eq!(methods.len(), 2);
                assert_eq!(methods[0].name, "area");
                assert!(methods[0].body.is_empty());
                assert_eq!(methods[1].params.len(), 2);
                assert_eq!(&methods[1].params[1].1, &Some(TypeAnn::Name("Float".into())));
            }
            other => panic!("expected TraitDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_trait_method_body_is_a_default_implementation() {
        let src = "trait Shape {\n    fn area(self) -> Float\n    fn name(self) -> String { return \"shape\" }\n    fn hook(self) {}\n}";
        match &parse(src).unwrap()[0].kind {
            StmtKind::TraitDef { methods, .. } => {
                assert_eq!(methods.len(), 3);
                assert!(!methods[0].is_default && methods[0].body.is_empty());
                assert!(methods[1].is_default && methods[1].body.len() == 1);
                // An empty body is still a default (a no-op hook), not a signature.
                assert!(methods[2].is_default && methods[2].body.is_empty());
            }
            other => panic!("expected TraitDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_impl_trait_for_struct() {
        let src = "impl Shape for Rect {\n    fn area(self) -> Float { return self.w }\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::ImplTraitFor { trait_name, struct_name, methods } => {
                assert_eq!(trait_name, "Shape");
                assert_eq!(struct_name, "Rect");
                assert_eq!(methods.len(), 1);
                assert_eq!(methods[0].body.len(), 1);
            }
            other => panic!("expected ImplTraitFor, got {:?}", other),
        }
    }

    #[test]
    fn parse_plain_impl_block_still_works() {
        let src = "impl Rect {\n    fn area(self) -> Float { return self.w }\n}";
        let stmts = parse(src).unwrap();
        assert!(matches!(&stmts[0].kind, StmtKind::ImplBlock { struct_name, .. } if struct_name == "Rect"));
    }

    #[test]
    fn parse_boxed_field_type() {
        let src = "struct Node {\n    val: Int,\n    next: Box<Node>\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::StructDef(sd) => {
                assert_eq!(sd.fields[0].1, Some(TypeAnn::Name("Int".into())));
                assert_eq!(
                    sd.fields[1].1,
                    Some(TypeAnn::Boxed(Box::new(TypeAnn::Name("Node".into()))))
                );
            }
            other => panic!("expected StructDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_boxed_param_and_return_types() {
        let src = "fn f(n: Box<Node>) -> Box<Node> { return n }";
        let stmts = parse(src).unwrap();
        match &stmts[0].kind {
            StmtKind::Fn(fd) => {
                let boxed = Some(TypeAnn::Boxed(Box::new(TypeAnn::Name("Node".into()))));
                assert_eq!(fd.params[0].1, boxed);
                assert_eq!(fd.return_type, boxed.map(|t| t));
            }
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_bare_box_is_rejected() {
        let err = parse("struct Node { next: Box }").unwrap_err();
        assert!(err.contains("Box type requires a type argument"), "error was: {err}");
    }

}

/// The binary operator a compound-assignment token stands for.
fn compound_op(tok: &Token) -> Option<crate::ast::BinOp> {
    use crate::ast::BinOp;
    match tok {
        Token::PlusAssign => Some(BinOp::Add),
        Token::MinusAssign => Some(BinOp::Sub),
        Token::StarAssign => Some(BinOp::Mul),
        Token::SlashAssign => Some(BinOp::Div),
        Token::PercentAssign => Some(BinOp::Mod),
        _ => None,
    }
}

/// Whether evaluating `expr` twice is harmless: variables, literals, field
/// accesses, indexing and arithmetic over those — no calls, lambdas or blocks.
fn is_pure(expr: &Expr) -> bool {
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => true,
        Expr::FieldAccess { target, .. } => is_pure(target),
        Expr::Index { target, index } => is_pure(target) && is_pure(index),
        Expr::Binary { lhs, rhs, .. } => is_pure(lhs) && is_pure(rhs),
        Expr::Unary { expr, .. } => is_pure(expr),
        _ => false,
    }
}

/// A branch of an `if` used as a value: a lone expression stands for itself,
/// anything else is a block whose last statement gives the value.
fn branch_body(mut stmts: Vec<Stmt>) -> Expr {
    if stmts.len() == 1 && matches!(stmts[0].kind, StmtKind::ExprStmt(_)) {
        match stmts.pop().map(|s| s.kind) {
            Some(StmtKind::ExprStmt(e)) => e,
            _ => unreachable!(),
        }
    } else {
        Expr::Block(stmts)
    }
}

/// `if cond { then } else { otherwise }` as a two-armed `match` on the
/// condition's truth value. A condition that isn't evidently a Bool is wrapped
/// in `!!` so it keeps the statement `if`'s truthiness rules (only `false` and
/// `None` are falsy) instead of being compared against `true`.
fn if_as_match(cond: Expr, then_body: Expr, else_body: Expr) -> Expr {
    use crate::ast::{BinOp, UnOp};
    let evidently_bool = matches!(
        &cond,
        Expr::Literal(Literal::Bool(_))
            | Expr::Unary { op: UnOp::Not, .. }
            | Expr::Binary {
                op: BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge | BinOp::And | BinOp::Or,
                ..
            }
    );
    let scrutinee = if evidently_bool {
        cond
    } else {
        let not = |e| Expr::Unary { op: UnOp::Not, expr: Box::new(e) };
        not(not(cond))
    };
    Expr::Match {
        scrutinee: Box::new(scrutinee),
        arms: vec![
            (Pattern::Literal(Literal::Bool(true)), then_body),
            (Pattern::Wildcard, else_body),
        ],
    }
}

/// In a `match` arm block (or a value-`if` branch), a final `if ... else ...`
/// statement gives the block its value, so it is rewritten into the
/// equivalent match expression. An `if` without `else` (or an `else if` chain
/// that ends without one) can't give a value and stays a statement.
fn tail_if_to_value(stmts: &mut Vec<Stmt>) {
    let Some(last) = stmts.last_mut() else { return };
    if let StmtKind::If { cond, then_block, else_block } = &last.kind
        && let Some(expr) = if_stmt_as_expr(cond, then_block, else_block.as_deref())
    {
        last.kind = StmtKind::ExprStmt(expr);
    }
}

fn if_stmt_as_expr(cond: &Expr, then_block: &[Stmt], else_block: Option<&[Stmt]>) -> Option<Expr> {
    let else_stmts = else_block?;
    let mut then_stmts = then_block.to_vec();
    tail_if_to_value(&mut then_stmts);
    let else_body = match else_stmts {
        // `else if ...`: the parser stores the nested `if` as the sole statement.
        [Stmt { kind: StmtKind::If { cond: c2, then_block: t2, else_block: e2 }, .. }] => {
            if_stmt_as_expr(c2, t2, e2.as_deref())?
        }
        other => {
            let mut stmts = other.to_vec();
            tail_if_to_value(&mut stmts);
            branch_body(stmts)
        }
    };
    Some(if_as_match(cond.clone(), branch_body(then_stmts), else_body))
}
