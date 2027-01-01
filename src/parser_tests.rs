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
