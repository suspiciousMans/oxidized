// oxidized/src/parser.rs — hand-written recursive-descent parser.
// Consumes a slice of Tokens and produces an AST (Vec<Stmt>).
// Errors on unexpected tokens or unexpected end of input.

use crate::ast::{Expr, Literal, Stmt, TypeAnn};
use crate::lexer::Token;

pub struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    current: Option<&'a Token>,
    /// 1-based (line, col) per token, aligned with `tokens` — only present
    /// when constructed via `new_with_positions`. When absent, error
    /// messages are identical to today's (no location suffix).
    positions: Option<&'a [(usize, usize)]>,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token]) -> Self {
        let mut p = Parser { tokens, pos: 0, current: None, positions: None };
        p.advance();
        p
    }

    /// Like `new`, but threads per-token source locations (from
    /// `lexer::tokenize_with_spans`) into parse-error messages.
    pub fn new_with_positions(tokens: &'a [Token], positions: &'a [(usize, usize)]) -> Self {
        let mut p = Parser { tokens, pos: 0, current: None, positions: Some(positions) };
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

    pub fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        while self.current != Some(&Token::Eof) {
            stmts.push(self.parse_stmt()?);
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

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        match self.peek() {
            Some(Token::Let) => self.parse_let(),
            Some(Token::Fn) => self.parse_fn(),
            Some(Token::Return) => self.parse_return(),
            Some(Token::If) => self.parse_if(),
            Some(Token::While) => self.parse_while(),
            Some(Token::For) => self.parse_for(),
            Some(Token::Struct) => self.parse_struct_def(),
            Some(Token::Import) => self.parse_import(),
            Some(Token::Break) => {
                self.bump();
                Ok(Stmt::Break)
            }
            Some(Token::Continue) => {
                self.bump();
                Ok(Stmt::Continue)
            }
            Some(Token::Ident(_)) => {
                // Could be `let x = ...` (already handled above) or `x = ...` (assignment).
                // Look ahead: if the next token is `=`, it's an assignment statement.
                if self.tokens.get(self.pos) == Some(&Token::Assign) {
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
            | Some(Token::Bang) => self.parse_expr_stmt(),
            Some(Token::Eof) => Err("unexpected EOF".into()),
            Some(Token::Semicolon) => {
                // Semicolons are optional statement separators — skip and retry.
                self.bump();
                self.parse_stmt()
            }
            Some(other) => Err(format!("unexpected token {:?} in statement position{}", other, self.loc())),
            None => Err("unexpected EOF".into()),
        }
    }

    fn parse_let(&mut self) -> Result<Stmt, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected identifier after `let`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        let ty = if self.peek() == Some(&Token::Colon) {
            self.bump();
            let err_idx = self.pos.saturating_sub(1);
            match self.bump() {
                Token::Ident(ann) => Some(TypeAnn::Name(ann.clone())),
                other => return Err(format!("expected type name after `:`, found {:?}{}", other, self.loc_at(err_idx))),
            }
        } else {
            None
        };
        self.expect(Token::Assign)?;
        let value = self.parse_expr()?;
        Ok(Stmt::Let { name, ty, value })
    }

    fn parse_fn(&mut self) -> Result<Stmt, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected function name after `fn`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        self.expect(Token::LParen)?;
        let params = self.parse_fn_params()?;
        let return_type = if self.peek() == Some(&Token::RArrow) {
            self.bump();
            let err_idx = self.pos.saturating_sub(1);
            match self.bump() {
                Token::Ident(ann) => Some(TypeAnn::Name(ann.clone())),
                other => return Err(format!("expected return type after `->`, found {:?}{}", other, self.loc_at(err_idx))),
            }
        } else {
            None
        };
        let body = self.parse_block()?;
        Ok(Stmt::Fn(crate::ast::FunctionDef { name, params, return_type, body }))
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
                    let err_idx = self.pos.saturating_sub(1);
                    match self.bump() {
                        Token::Ident(ann) => Some(TypeAnn::Name(ann.clone())),
                        other => return Err(format!("expected type name in parameter, found {:?}{}", other, self.loc_at(err_idx))),
                    }
                } else {
                    None
                };
                params.push((name, ty));
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RParen)?;
        Ok(params)
    }

    fn parse_return(&mut self) -> Result<Stmt, String> {
        self.bump();
        let expr = if let Some(tok) = self.peek() {
            match tok {
                Token::RBrace | Token::Eof | Token::Let | Token::Fn
                | Token::If | Token::While | Token::Return | Token::Else
                | Token::For | Token::Break | Token::Continue | Token::Struct | Token::Import => None,
                _ => Some(self.parse_expr()?),
            }
        } else {
            None
        };
        Ok(Stmt::Return(expr))
    }

    fn parse_assign(&mut self) -> Result<Stmt, String> {
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected identifier in assignment, found {:?}{}", other, self.loc_at(err_idx))),
        };
        self.expect(Token::Assign)?;
        let value = self.parse_expr()?;
        Ok(Stmt::Assign { name, value })
    }

    fn parse_if(&mut self) -> Result<Stmt, String> {
        self.bump();
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let else_block = if self.peek() == Some(&Token::Else) {
            self.bump();
            if self.peek() == Some(&Token::If) {
                let inner = self.parse_if()?;
                Some(vec![inner])
            } else {
                Some(self.parse_block()?)
            }
        } else {
            None
        };
        Ok(Stmt::If { cond, then_block, else_block })
    }

    fn parse_while(&mut self) -> Result<Stmt, String> {
        self.bump();
        let cond = self.parse_expr()?;
        let body = self.parse_block()?;
        Ok(Stmt::While { cond, body })
    }

    fn parse_for(&mut self) -> Result<Stmt, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let var = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected identifier after `for`, found {:?}{}", other, self.loc_at(err_idx))),
        };
        self.expect(Token::In)?;
        let iterable = self.parse_expr()?;
        let body = self.parse_block()?;
        Ok(Stmt::For { var, iterable, body })
    }

    fn parse_struct_def(&mut self) -> Result<Stmt, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        let name = match self.bump() {
            Token::Ident(name) => name.clone(),
            other => return Err(format!("expected struct name after `struct`, found {:?}{}", other, self.loc_at(err_idx))),
        };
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
                    let err_idx = self.pos.saturating_sub(1);
                    match self.bump() {
                        Token::Ident(ann) => Some(TypeAnn::Name(ann.clone())),
                        other => return Err(format!("expected type name for field, found {:?}{}", other, self.loc_at(err_idx))),
                    }
                } else {
                    None
                };
                fields.push((field_name, ty));
                if self.peek() == Some(&Token::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RBrace)?;
        Ok(Stmt::StructDef(crate::ast::StructDef { name, fields }))
    }

    fn parse_import(&mut self) -> Result<Stmt, String> {
        self.bump();
        let err_idx = self.pos.saturating_sub(1);
        match self.bump() {
            Token::Str(path) => Ok(Stmt::Import(path.clone())),
            other => Err(format!("expected a string path after `import`, found {:?}{}", other, self.loc_at(err_idx))),
        }
    }

    fn parse_expr_stmt(&mut self) -> Result<Stmt, String> {
        let expr = self.parse_expr()?;
        Ok(Stmt::ExprStmt(expr))
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(Token::LBrace)?;
        let mut stmts = Vec::new();
        while self.peek() != Some(&Token::RBrace) {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(Token::RBrace)?;
        Ok(stmts)
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_or()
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
        let mut lhs = self.parse_add_sub()?;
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
            let rhs = self.parse_add_sub()?;
            lhs = Expr::Binary {
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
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
                let field = match self.bump() {
                    Token::Ident(name) => name.clone(),
                    other => return Err(format!("expected field name after `.`, found {:?}{}", other, self.loc_at(err_idx))),
                };
                expr = Expr::FieldAccess {
                    target: Box::new(expr),
                    field,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let err_idx = self.pos.saturating_sub(1);
        match self.bump() {
            Token::Int(n) => Ok(Expr::Literal(Literal::Int(*n))),
            Token::Float(n) => Ok(Expr::Literal(Literal::Float(*n))),
            Token::Str(s) => Ok(Expr::Literal(Literal::Str(s.clone()))),
            Token::True => Ok(Expr::Literal(Literal::Bool(true))),
            Token::False => Ok(Expr::Literal(Literal::Bool(false))),
            Token::None => Ok(Expr::Literal(Literal::None)),
            Token::Print => {
                // `print(...)` — keyword-token call.
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    let mut args = Vec::new();
                    if self.peek() != Some(&Token::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.peek() == Some(&Token::Comma) {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(Token::RParen)?;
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
                    let mut args = Vec::new();
                    if self.peek() != Some(&Token::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.peek() == Some(&Token::Comma) {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(Token::RParen)?;
                    Ok(Expr::Call {
                        callee: Box::new(Expr::Ident("assert".into())),
                        args,
                    })
                } else {
                    Err("expected `(` after assert".into())
                }
            }
            Token::Ident(name) => {
                if self.peek() == Some(&Token::LParen) {
                    self.bump();
                    // Disambiguate struct construction `Name(field: expr,
                    // ...)` from a regular positional call `name(expr, ...)`
                    // by checking whether the first argument looks like
                    // `ident :` — oxidized has no named function arguments,
                    // so this pattern is unambiguous.
                    let is_struct_init = matches!(self.peek(), Some(Token::Ident(_)))
                        && self.tokens.get(self.pos) == Some(&Token::Colon);
                    if is_struct_init {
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
                            } else {
                                break;
                            }
                        }
                        self.expect(Token::RParen)?;
                        Ok(Expr::StructInit {
                            name: name.clone(),
                            fields,
                        })
                    } else {
                        let mut args = Vec::new();
                        if self.peek() != Some(&Token::RParen) {
                            loop {
                                args.push(self.parse_expr()?);
                                if self.peek() == Some(&Token::Comma) {
                                    self.bump();
                                } else {
                                    break;
                                }
                            }
                        }
                        self.expect(Token::RParen)?;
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
                let expr = self.parse_expr()?;
                self.expect(Token::RParen)?;
                Ok(expr)
            }
            Token::LBracket => {
                let mut items = Vec::new();
                if self.peek() != Some(&Token::RBracket) {
                    loop {
                        items.push(self.parse_expr()?);
                        if self.peek() == Some(&Token::Comma) {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Token::RBracket)?;
                Ok(Expr::List(items))
            }
            other => Err(format!("unexpected token {:?} in expression{}", other, self.loc_at(err_idx))),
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
        match &stmts[0] {
            Stmt::Let { name, ty, value } => {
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
        match &stmts[0] {
            Stmt::Let { name, ty, value } => {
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
        match &stmts[0] {
            Stmt::Fn(fd) => {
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
        match &stmts[0] {
            Stmt::Fn(fd) => assert_eq!(fd.return_type.as_ref(), Some(&TypeAnn::Name("i32".into()))),
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_if_else() {
        let src = "if true {\n    let x = 1\n} else {\n    let x = 2\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0] {
            Stmt::If { cond, then_block, else_block } => {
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
        match &stmts[0] {
            Stmt::While { cond, body } => {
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
        match &stmts[0] {
            Stmt::For { var, iterable, body } => {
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
        match &stmts[0] {
            Stmt::For { body, .. } => match &body[0] {
                Stmt::While { body: inner, .. } => {
                    assert!(matches!(inner[0], Stmt::Break));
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
        match &stmts[0] {
            Stmt::While { body, .. } => match &body[0] {
                Stmt::If { then_block, .. } => {
                    assert!(matches!(then_block[0], Stmt::Continue));
                }
                other => panic!("expected If, got {:?}", other),
            },
            other => panic!("expected While, got {:?}", other),
        }
    }

    #[test]
    fn parse_modulo() {
        let stmts = parse("5 % 2").unwrap();
        match &stmts[0] {
            Stmt::ExprStmt(Expr::Binary { op, .. }) => {
                assert_eq!(op, &crate::ast::BinOp::Mod);
            }
            other => panic!("expected Binary Mod, got {:?}", other),
        }
    }

    #[test]
    fn parse_struct_def() {
        let stmts = parse("struct Point {\n    x: Int,\n    y: Int\n}").unwrap();
        match &stmts[0] {
            Stmt::StructDef(sd) => {
                assert_eq!(sd.name, "Point");
                assert_eq!(sd.fields.len(), 2);
                assert_eq!(sd.fields[0].0, "x");
                assert_eq!(sd.fields[1].0, "y");
            }
            other => panic!("expected StructDef, got {:?}", other),
        }
    }

    #[test]
    fn parse_struct_init() {
        let stmts = parse("let p = Point(x: 1, y: 2)").unwrap();
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::ExprStmt(Expr::Call { args, .. }) => {
                assert_eq!(args.len(), 2);
            }
            other => panic!("expected Call, got {:?}", other),
        }
    }

    #[test]
    fn parse_import() {
        let stmts = parse(r#"import "utils.ox""#).unwrap();
        match &stmts[0] {
            Stmt::Import(path) => assert_eq!(path, "utils.ox"),
            other => panic!("expected Import, got {:?}", other),
        }
    }

    #[test]
    fn parse_import_requires_string_path() {
        assert!(parse("import 5").is_err());
    }

    #[test]
    fn parse_expr_stmt_call() {
        let stmts = parse("print(1 + 2)").unwrap();
        match &stmts[0] {
            Stmt::ExprStmt(expr) => match expr {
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
        match &stmts[0] {
            Stmt::ExprStmt(expr) => match expr {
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
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::ExprStmt(Expr::Binary { op, lhs, rhs }) => {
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
        match &stmts[0] {
            Stmt::ExprStmt(Expr::Binary { op, lhs, rhs }) => {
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
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
        match &stmts[0] {
            Stmt::Fn(fd) => assert!(fd.body.is_empty()),
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_return_none() {
        let src = "fn f() {\n    return\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0] {
            Stmt::Fn(fd) => match &fd.body[0] {
                Stmt::Return(None) => {}
                other => panic!("expected Return(None), got {:?}", other),
            },
            other => panic!("expected Fn, got {:?}", other),
        }
    }

    #[test]
    fn parse_else_if() {
        let src = "if false {\n    let a = 1\n} else if true {\n    let a = 2\n}";
        let stmts = parse(src).unwrap();
        match &stmts[0] {
            Stmt::If { else_block, .. } => {
                let else_stmts = else_block.as_ref().unwrap();
                assert_eq!(else_stmts.len(), 1);
                match &else_stmts[0] {
                    Stmt::If { cond, .. } => assert!(matches!(cond, Expr::Literal(Literal::Bool(true)))),
                    other => panic!("expected inner If, got {:?}", other),
                }
            }
            other => panic!("expected If, got {:?}", other),
        }
    }

    #[test]
    fn parse_float_expr() {
        let stmts = parse("let x = 1.5 + 2.0").unwrap();
        match &stmts[0] {
            Stmt::Let { value, .. } => match value {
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
}
