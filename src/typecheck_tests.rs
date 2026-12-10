    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn check_source(source: &str) -> Vec<String> {
        check_source_diags(source).into_iter().map(|d| d.message).collect()
    }

    fn check_source_diags(source: &str) -> Vec<Diagnostic> {
        let tokens = tokenize(source).expect("lex");
        let program = Parser::new(&tokens).parse_program().expect("parse");
        check(&program)
    }

    /// Unlike `check_source`, parses with real source positions (mirroring
    /// `pipeline::parse_source`) so diagnostics carry a `Span`.
    fn check_source_with_spans(source: &str) -> Vec<Diagnostic> {
        let spans = crate::lexer::tokenize_with_spans(source).expect("lex");
        let tokens: Vec<_> = spans.iter().map(|(t, ..)| t.clone()).collect();
        let positions: Vec<(usize, usize)> = spans.iter().map(|(_, l, c)| (*l, *c)).collect();
        let program = Parser::new_with_positions(&tokens, &positions)
            .parse_program()
            .expect("parse");
        check(&program)
    }

    #[test]
    fn arithmetic_keeps_its_category_through_negation_and_nesting() {
        for src in [
            "fn main() { print(-7.5 + 2) }",
            "fn main() { print((1 + 2) + \"a\") }",
            "fn main() { print(-1.5 * 2) }",
            "fn main() { let a: Int = 1\n print(-a + 2.5) }",
        ] {
            let errors = check_source(src);
            assert!(
                errors.iter().any(|e| e.contains("type mismatch in arithmetic")),
                "`{src}` should be rejected, got {errors:?}"
            );
        }
        for src in [
            "fn main() { print(-7.5 + 2.0) }",
            "fn main() { print((1 + 2) * -3) }",
            "fn main() { print((\"a\" + \"b\") + \"c\") }",
        ] {
            let errors = check_source(src);
            assert!(errors.is_empty(), "`{src}` should be accepted, got {errors:?}");
        }
    }

    #[test]
    fn compound_assignment_desugars_and_is_checked_like_plain_assignment() {
        let ok = check_source("fn main() { let a: Int = 1\n a += 2\n a *= 3 + 4 }");
        assert!(ok.is_empty(), "unexpected errors: {ok:?}");
        let bad = check_source("fn main() { let a: Int = 1\n a += 2.5 }");
        assert!(bad.iter().any(|e| e.contains("type mismatch in arithmetic")), "got {bad:?}");
        let undeclared = check_source("fn main() { z += 1 }");
        assert!(undeclared.iter().any(|e| e.contains("undeclared variable `z`")), "got {undeclared:?}");
        let field = check_source("struct P { x: Int } fn main() { let p = P(x: 1)\n p.x -= 1 }");
        assert!(field.is_empty(), "unexpected errors: {field:?}");
    }

    #[test]
    fn unannotated_variables_get_an_inferred_category() {
        for src in [
            "fn main() { let x = -2.5\n print(x % 2) }",
            "fn main() { let a = 1\n let b = 2.0\n print(a + b) }",
            "fn main() { let s = \"x\"\n print(s + 1) }",
            "fn main() { let a = 1\n a = a + 1\n print(a + 0.5) }",
        ] {
            let errors = check_source(src);
            assert!(errors.iter().any(|e| e.contains("type mismatch in arithmetic")), "`{src}` got {errors:?}");
        }
        // A variable that changes type anywhere stays dynamic.
        for src in [
            "fn main() { let x = 1\n x = \"a\"\n print(x + \"b\") }",
            "fn f() { return \"z\" } fn main() { let x = 1\n x = f()\n print(x + \"b\") }",
            "fn main() { let x = 1\n let x = \"a\"\n print(x + \"b\") }",
            "fn main() { let x = 1\n for x in [1.5] { print(x + 0.5) } }",
            "fn g(x) { return x + 0.5 } fn main() { let x = 1\n print(g(2.5)) }",
        ] {
            let errors = check_source(src);
            assert!(errors.is_empty(), "`{src}` should be accepted, got {errors:?}");
        }
    }

    #[test]
    fn non_integer_indexes_are_rejected_on_reads_too() {
        for src in [
            "fn main() { let xs = [1, 2]\n print(xs[1 && 2]) }",
            "fn main() { let xs = [1, 2]\n print(xs[len(xs) || 2]) }",
            "fn main() { let xs = [1, 2]\n print(xs[\"a\"]) }",
            "fn main() { let xs = [1, 2]\n print(xs[1.5]) }",
        ] {
            let errors = check_source(src);
            assert!(errors.iter().any(|e| e.contains("index must be an Int")), "`{src}` got {errors:?}");
        }
        assert!(check_source("fn main() { let xs = [1, 2]\n print(xs[len(xs) - 1]) }").is_empty());
    }

    #[test]
    fn index_and_nested_assignment_are_checked() {
        let ok = check_source(
            "struct P { x: Int } struct O { p: P, v: List } \
             fn main() { let g = [[0]]\n g[0][0] = 1\n g[0][0] += 2\n \
             let t: List = [[0]]\n t[0][0] = 1\n t[0] = [2]\n \
             let o = O(p: P(x: 1), v: [1])\n o.p.x = 2\n o.v[0] = 3 }",
        );
        assert!(ok.is_empty(), "unexpected errors: {ok:?}");
        for (src, want) in [
            ("fn main() { zs[0] = 1 }", "undeclared variable `zs`"),
            ("fn main() { let n: Int = 1\n n[0] = 2 }", "annotated `i64`"),
            ("fn main() { let xs: List = [1]\n xs.f[0] = 2 }", "which has no fields"),
            ("fn main() { let xs = [1]\n xs[\"a\"] = 2 }", "index must be an Int"),
            ("fn g() { return [1] } fn main() { g()[0] = 1 }", "cannot assign to an element here"),
            ("fn p() { print(1) } fn main() { let xs = [1]\n xs[0] = p() }", "no value"),
        ] {
            let errors = check_source(src);
            assert!(errors.iter().any(|e| e.contains(want)), "`{src}`: wanted `{want}`, got {errors:?}");
        }
    }

    #[test]
    fn compound_assignment_rejects_index_and_call_targets() {
        for src in ["fn f() { return 0 } fn main() { let xs = [1]\n xs[f()] += 1 }", "fn f() { return 1 } fn main() { f().x += 1 }"] {
            let tokens = tokenize(src).expect("lex");
            let err = Parser::new(&tokens).parse_program().expect_err(src);
            assert!(err.contains("compound assignment"), "got {err}");
        }
    }

    #[test]
    fn valid_program_has_no_errors() {
        let errors = check_source("fn add(a: i32, b: i32) -> i32 { return a + b } let y = add(1, 2)");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_dynamic_program_has_no_errors() {
        let errors = check_source("let x = 5\nlet y = x\nprint(y)");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_annotated_let_type_mismatch() {
        let errors = check_source(r#"let x: i32 = "hello""#);
        assert!(errors.iter().any(|e| e.contains("type mismatch")));
    }

    #[test]
    fn catches_call_to_undefined_function() {
        let errors = check_source("mystery(1, 2)");
        assert!(errors.iter().any(|e| e.contains("undefined function")));
    }

    #[test]
    fn catches_call_arity_mismatch() {
        let errors = check_source("fn add(a: i32, b: i32) -> i32 { return a + b } add(1)");
        assert!(errors.iter().any(|e| e.contains("argument")));
    }

    #[test]
    fn catches_assignment_to_undeclared_variable() {
        let errors = check_source("x = 5");
        assert!(errors.iter().any(|e| e.contains("undeclared variable")));
    }

    #[test]
    fn catches_arithmetic_type_mismatch() {
        let errors = check_source(r#"let x: i32 = 1
let y: String = "a"
let z = x + y"#);
        assert!(errors.iter().any(|e| e.contains("arithmetic")));
    }

    #[test]
    fn catches_break_outside_loop() {
        let errors = check_source("break");
        assert!(errors.iter().any(|e| e.contains("break")));
    }

    #[test]
    fn catches_continue_outside_loop() {
        let errors = check_source("if true { continue }");
        assert!(errors.iter().any(|e| e.contains("continue")));
    }

    #[test]
    fn break_inside_loop_is_fine() {
        let errors = check_source("while true { break }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn break_inside_for_loop_is_fine() {
        let errors = check_source("let xs = [1, 2]\nfor x in xs { continue }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn print_and_assert_are_not_undefined() {
        let errors = check_source(r#"print("hi", 1)
assert(true, "ok")"#);
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_struct_construction_has_no_errors() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1, y: 2)\nprint(p.x)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_construction_of_undefined_struct() {
        let errors = check_source("let p = Point(x: 1, y: 2)");
        assert!(errors.iter().any(|e| e.contains("undefined struct")));
    }

    #[test]
    fn catches_missing_field_in_struct_construction() {
        let errors = check_source("struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1)");
        assert!(errors.iter().any(|e| e.contains("missing field")));
    }

    #[test]
    fn catches_unknown_field_in_struct_construction() {
        let errors =
            check_source("struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1, y: 2, z: 3)");
        assert!(errors.iter().any(|e| e.contains("no field")));
    }

    #[test]
    fn valid_method_call_has_no_errors() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.dist())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_method_call_with_args_has_no_errors() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn add(self, dx: Int) -> Int {\n        return self.x + dx\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.add(3))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_call_to_undefined_method() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.nope())",
        );
        assert!(errors.iter().any(|e| e.contains("no method")));
    }

    #[test]
    fn catches_method_call_arity_mismatch() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn add(self, dx: Int) -> Int {\n        return self.x + dx\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.add(1, 2))",
        );
        assert!(errors.iter().any(|e| e.contains("argument")));
    }

    #[test]
    fn method_call_on_unknown_receiver_is_dispatched_at_runtime() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x\n    }\n}\n\
             fn make() {\n    return Point(x: 1, y: 2)\n}\n\
             let p = make()\nprint(p.dist())",
        );
        assert!(errors.is_empty(), "{errors:?}");
        let errors = check_source("let p = 1\nprint(p.nobody())");
        assert!(errors.iter().any(|e| e.contains("cannot call method `nobody` on an Int")), "{errors:?}");
        let errors = check_source("fn mk() {\n    return 1\n}\nlet p = mk()\nprint(p.nobody())");
        assert!(errors.iter().any(|e| e.contains("no struct defines a method `nobody`")), "{errors:?}");
    }

    #[test]
    fn method_can_call_sibling_method_on_self() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn x_val(self) -> Int {\n        return self.x\n    }\n\
             fn dist(self) -> Int {\n        return self.x_val()\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nprint(p.dist())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_body_has_no_errors_for_valid_code() {
        let errors = check_source("let y = 10\nlet f = fn(x) {\n    return x + y\n}\nprint(f(5))");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_param_shadows_outer_variable() {
        // Inside the lambda, `y` refers to the param (an Int), not the
        // outer String — no arithmetic type-mismatch should be reported.
        let errors = check_source(
            "let y = \"hello\"\nlet f = fn(y) {\n    return y + 1\n}\nprint(f(5))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_body_still_typechecks_undefined_calls() {
        let errors = check_source("let f = fn(x) {\n    return mystery(x)\n}");
        assert!(errors.iter().any(|e| e.contains("undefined function")));
    }

    #[test]
    fn lambda_can_read_captured_variable_without_error() {
        let errors = check_source(
            "let count = 5\nlet f = fn() {\n    return count\n}\nprint(f())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn assignment_to_captured_variable_inside_lambda_is_allowed() {
        // A stateful closure — see `transpiler::emit_lambda`'s
        // `Rc<RefCell<_>>` handling for a mutated capture.
        let errors = check_source(
            "let count = 0\nlet inc = fn() {\n    count = count + 1\n    return count\n}\nprint(inc())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_local_let_reassignment_is_not_a_captured_mutation_error() {
        // `n` is declared fresh inside the lambda (shadowing nothing) — its
        // later reassignment is the ordinary reassign-via-`let` idiom, not
        // a mutation of anything captured.
        let errors = check_source(
            "let f = fn() {\n    let n = 0\n    n = n + 1\n    return n\n}\nprint(f())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn lambda_can_call_struct_method_on_captured_receiver() {
        let errors = check_source(
            "struct Point {\n    x: Int,\n    y: Int\n}\n\
             impl Point {\n    fn dist(self) -> Int {\n        return self.x + self.y\n    }\n}\n\
             let p = Point(x: 1, y: 2)\nlet f = fn() {\n    return p.dist()\n}\nprint(f())",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn valid_enum_construction_has_no_errors() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet p = Shape::Point()",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_construction_of_undefined_enum() {
        let errors = check_source("let x = Bogus::Foo(1)");
        assert!(errors.iter().any(|e| e.contains("undefined enum")));
    }

    #[test]
    fn catches_construction_of_undefined_variant() {
        let errors = check_source("enum Shape {\n    Circle(Int)\n}\nlet x = Shape::Square(1)");
        assert!(errors.iter().any(|e| e.contains("no variant")));
    }

    #[test]
    fn catches_enum_construction_arity_mismatch() {
        let errors = check_source("enum Shape {\n    Circle(Int)\n}\nlet x = Shape::Circle(1, 2)");
        assert!(errors.iter().any(|e| e.contains("argument")));
    }

    #[test]
    fn exhaustive_match_has_no_errors() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r) => r,\n    Point() => 0\n}\nprint(a)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_non_exhaustive_match() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r) => r\n}\nprint(a)",
        );
        assert!(errors.iter().any(|e| e.contains("not exhaustive")));
    }

    #[test]
    fn wildcard_pattern_satisfies_exhaustiveness() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int),\n    Point\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r) => r,\n    _ => 0\n}\nprint(a)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn binding_pattern_satisfies_exhaustiveness_and_binds_whole_value() {
        let errors = check_source("let a = match 5 {\n    0 => \"zero\",\n    x => \"many\"\n}\nprint(a)");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_match_on_undeclared_variant_name() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int)\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Square(r) => r\n}\nprint(a)",
        );
        assert!(errors.iter().any(|e| e.contains("no variant")));
    }

    #[test]
    fn catches_variant_pattern_binding_arity_mismatch() {
        let errors = check_source(
            "enum Shape {\n    Circle(Int)\n}\n\
             let c = Shape::Circle(5)\nlet a = match c {\n    Circle(r, extra) => r\n}\nprint(a)",
        );
        assert!(errors.iter().any(|e| e.contains("payload value")));
    }

    #[test]
    fn match_on_unknown_typed_scrutinee_skips_exhaustiveness() {
        // `n` here is an untyped function param — its enum type (if any)
        // isn't statically known, so a non-exhaustive-looking match is not
        // flagged, consistent with every other `Unknown`-typed check.
        let errors = check_source(
            "fn describe(n) {\n    return match n {\n        0 => \"zero\",\n        x => \"many\"\n    }\n}",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn collection_builtin_called_as_function_dispatches_to_struct_method() {
        let errors = check_source(
            "struct Stack {\n    items: List\n}\n\
             impl Stack {\n    fn push(self, v: Int) -> Int {\n        return len(self.items) + v\n    }\n}\n\
             let s = Stack(items: [1, 2])\nprint(push(s, 3))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn collection_builtin_on_struct_without_override_is_undefined_method() {
        let errors = check_source(
            "struct Stack {\n    items: List\n}\n\
             let s = Stack(items: [1, 2])\nprint(push(s, 3))",
        );
        assert!(errors.iter().any(|e| e.contains("no method")));
    }

    #[test]
    fn collection_builtin_on_plain_list_is_unaffected() {
        let errors = check_source("let xs = [1, 2]\nprint(push(xs, 3))");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn map_builtins_have_no_errors() {
        let errors = check_source(
            "let m = map_set(map_new(), \"a\", 1)\n\
             print(map_get(m, \"a\"))\nprint(map_has(m, \"a\"))\n\
             print(map_remove(m, \"a\"))\nprint(map_keys(m))\nprint(map_values(m))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn math_builtins_have_no_errors() {
        let errors = check_source(
            "print(abs(-5))\nprint(min(1, 2))\nprint(max(1, 2))\n\
             print(sqrt(4))\nprint(pow(2, 3))\nprint(floor(1.5))\n\
             print(ceil(1.5))\nprint(round(1.5))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn string_builtins_have_no_errors() {
        let errors = check_source(
            "print(upper(\"a\"))\nprint(lower(\"A\"))\nprint(trim(\" a \"))\n\
             print(split(\"a,b\", \",\"))\nprint(join([\"a\", \"b\"], \",\"))\n\
             print(contains(\"ab\", \"a\"))\nprint(starts_with(\"ab\", \"a\"))\n\
             print(ends_with(\"ab\", \"b\"))\nprint(replace(\"ab\", \"a\", \"x\"))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn result_construction_and_match_has_no_errors() {
        let errors = check_source(
            "let r = Result::Ok(5)\n\
             let a = match r {\n    Result::Ok(v) => v,\n    Result::Err(e) => 0\n}\nprint(a)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn result_match_is_exhaustive_with_just_ok_and_err() {
        // Result is pre-registered like any other enum, so its
        // exhaustiveness check applies the same way.
        let errors = check_source("let r = Result::Ok(5)\nlet a = match r {\n    Result::Ok(v) => v\n}\nprint(a)");
        assert!(errors.iter().any(|e| e.contains("not exhaustive")));
    }

    #[test]
    fn fallible_builtins_have_no_errors() {
        let errors = check_source(
            "let r1 = parse_int(\"5\")\nprint(is_ok(r1))\nprint(unwrap(r1))\nprint(unwrap_or(r1, 0))\n\
             let r2 = parse_float(\"5.0\")\nprint(is_err(r2))\n\
             let r3 = checked_div(1, 0)\nprint(r3)\n\
             let m = map_new()\nlet r4 = map_try_get(m, \"x\")\nprint(r4)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn generic_function_call_with_consistent_types_has_no_errors() {
        let errors = check_source(
            "fn identity<T>(x: T) -> T {\n    return x\n}\n\
             print(identity(5))\nprint(identity(\"hi\"))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn generic_function_call_with_same_type_param_twice_is_consistent() {
        let errors = check_source(
            "fn pair_first<T>(a: T, b: T) -> T {\n    return a\n}\nprint(pair_first(1, 2))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_inconsistent_generic_function_call() {
        let errors = check_source(
            "fn pair_first<T>(a: T, b: T) -> T {\n    return a\n}\nprint(pair_first(1, \"two\"))",
        );
        assert!(errors.iter().any(|e| e.contains("type parameter") && e.contains("resolves to both")));
    }

    #[test]
    fn generic_struct_construction_with_consistent_types_has_no_errors() {
        let errors = check_source(
            "struct Pair {\n    a: Int,\n    b: Int\n}\nstruct Box<T> {\n    value: T\n}\n\
             let b = Box(value: 42)\nprint(b.value)",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_inconsistent_generic_struct_construction() {
        let errors = check_source(
            "struct Pair<T> {\n    a: T,\n    b: T\n}\nlet p = Pair(a: 1, b: \"two\")\nprint(p.a)",
        );
        assert!(errors.iter().any(|e| e.contains("type parameter") && e.contains("resolves to both")));
    }

    #[test]
    fn generic_function_with_unknown_typed_arg_is_not_flagged() {
        // `x` here is an untyped param — its category is Unknown, which
        // never conflicts with anything, consistent with every other check
        // in this module.
        let errors = check_source(
            "fn pair_first<T>(a: T, b: T) -> T {\n    return a\n}\n\
             fn wrapper(x) {\n    return pair_first(x, 5)\n}",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_unresolved_import() {
        // `check_source` parses without any file context — an `import`
        // reaching typecheck unresolved means it couldn't be spliced in.
        let errors = check_source(r#"import "utils.ox""#);
        assert!(errors.iter().any(|e| e.contains("file-based compilation")));
    }

    #[test]
    fn untyped_function_used_as_value_has_no_errors() {
        let errors = check_source("fn inc(x) {\n    return x + 1\n}\nlet f = inc\nprint(f(5))");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_typed_function_used_as_value() {
        let errors = check_source(
            "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\nlet f = add",
        );
        assert!(errors.iter().any(|e| e.contains("cannot be used as a value")));
    }

    #[test]
    fn calling_a_function_value_is_not_flagged_as_undefined_or_wrong_arity() {
        let errors = check_source(
            "fn inc(x) {\n    return x + 1\n}\nfn apply(f, x) {\n    return f(x)\n}\nprint(apply(inc, 5))",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn diagnostic_without_position_info_has_no_span() {
        let errors = check_source_diags("x = 5");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].span, None);
        assert!(!errors[0].to_string().contains("at line"));
    }

    #[test]
    fn diagnostic_with_position_info_has_span_on_the_offending_line() {
        let errors = check_source_with_spans("y = 1\nmystery(1)");
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].span, Some(Span { line: 1, col: 1, file: 0 }));
        assert_eq!(errors[1].span, Some(Span { line: 2, col: 1, file: 0 }));
        assert!(errors[0].to_string().contains("at line 1, col 1"));
    }

    #[test]
    fn arity_error_reports_the_call_statements_span() {
        let errors = check_source_with_spans(
            "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\nadd(1)",
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].span, Some(Span { line: 4, col: 1, file: 0 }));
    }
    #[test]
    fn trait_impl_satisfying_its_trait_has_no_errors() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float }\n             struct Sq { s: Float }\n             impl Shape for Sq { fn area(self) -> Float { return self.s * self.s } }\n             fn main() { let q = Sq(s: 2.0) print(q.area()) }",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_missing_trait_method() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float fn name(self) -> String }\n             struct Sq { s: Float }\n             impl Shape for Sq { fn area(self) -> Float { return self.s } }",
        );
        assert!(errors.iter().any(|e| e.contains("does not implement method `name`")), "{errors:?}");
    }

    #[test]
    fn catches_trait_method_signature_mismatch() {
        let errors = check_source(
            "trait Shape { fn scaled(self, k: Float) -> Float }\n             struct Sq { s: Float }\n             impl Shape for Sq { fn scaled(self) -> Float { return self.s } }",
        );
        assert!(errors.iter().any(|e| e.contains("signature")), "{errors:?}");
    }

    #[test]
    fn catches_trait_method_without_self() {
        let errors = check_source("trait Shape { fn area(w: Float) -> Float }");
        assert!(errors.iter().any(|e| e.contains("must take `self`")), "{errors:?}");
    }

    #[test]
    fn catches_duplicate_method_across_impl_blocks() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float }\n             struct Sq { s: Float }\n             impl Sq { fn area(self) -> Float { return self.s } }\n             impl Shape for Sq { fn area(self) -> Float { return self.s } }",
        );
        assert!(errors.iter().any(|e| e.contains("duplicate definition of method `Sq.area`")), "{errors:?}");
    }

    #[test]
    fn unknown_method_names_the_trait_that_declares_it() {
        let errors = check_source(
            "trait Shape { fn area(self) -> Float }\n             struct Sq { s: Float }\n             fn main() { let q = Sq(s: 1.0) print(q.area()) }",
        );
        assert!(errors.iter().any(|e| e.contains("trait `Shape` declares `area`")), "{errors:?}");
    }

    #[test]
    fn catches_self_recursive_struct_without_indirection() {
        let errors = check_source("struct Node { val: Int, next: Node }");
        assert!(
            errors.iter().any(|e| e.contains("`Node` is infinitely recursive: Node -> Node")),
            "{errors:?}"
        );
    }

    #[test]
    fn catches_mutually_recursive_structs_without_indirection() {
        let errors = check_source("struct A { b: B }\nstruct B { a: A }");
        assert_eq!(
            errors.iter().filter(|e| e.contains("infinitely recursive")).count(),
            1,
            "a cycle should be reported once: {errors:?}"
        );
        assert!(errors.iter().any(|e| e.contains("A -> B -> A")), "{errors:?}");
    }

    #[test]
    fn boxed_self_reference_is_accepted() {
        let errors = check_source("struct Node { val: Int, next: Box<Node> }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn boxing_one_edge_breaks_a_mutual_cycle() {
        let errors = check_source("struct A { b: Box<B> }\nstruct B { a: A }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn field_may_name_a_struct_declared_later() {
        let errors = check_source("struct A { b: Box<B> }\nstruct B { v: Int }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_unknown_struct_field_type() {
        let errors = check_source("struct A { b: Nope }");
        assert!(errors.iter().any(|e| e.contains("unknown type `Nope`")), "{errors:?}");
    }

    #[test]
    fn struct_type_param_is_a_legal_field_type() {
        let errors = check_source("struct Wrap<T> { inner: T }");
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_cast_to_boxed_type() {
        let errors = check_source("struct Node { v: Int }\nfn main() { let n = Node(v: 1) let m = n as Box<Node> print(m) }");
        assert!(errors.iter().any(|e| e.contains("declaration-level marker")), "{errors:?}");
    }

    const VEC2_IMPL: &str = "struct V { x: Int }\n         impl V {\n           fn __add__(self, other: V) -> V { return V(x: self.x + other.x) }\n           fn __mul__(self, k: Int) -> V { return V(x: self.x * k) }\n           fn __neg__(self) -> V { return V(x: 0 - self.x) }\n         }\n";

    #[test]
    fn operator_overloads_typecheck_clean() {
        let errors = check_source(&format!(
            "{VEC2_IMPL}fn main() {{ let a = V(x: 1) let b = V(x: 2) let c = a + b + a let d = -a * 3 print(c.x) print(d.x) }}"
        ));
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn catches_arithmetic_on_struct_without_operator_method() {
        let errors = check_source(
            "struct P { x: Int }\nfn main() { let a = P(x: 1) let b = P(x: 2) print(a - b) }",
        );
        assert!(
            errors.iter().any(|e| e.contains("does not define operator `-`")),
            "{errors:?}"
        );
    }

    #[test]
    fn catches_operator_method_arity() {
        let errors = check_source(
            "struct P { x: Int }\nimpl P { fn __add__(self, a: Int, b: Int) -> P { return self } }",
        );
        assert!(
            errors.iter().any(|e| e.contains("must take exactly 2 parameter")),
            "{errors:?}"
        );
    }

    #[test]
    fn catches_operator_operand_type_mismatch() {
        let errors = check_source(&format!(
            "{VEC2_IMPL}fn main() {{ let a = V(x: 1) print(a * \"two\") }}"
        ));
        assert!(errors.iter().any(|e| e.contains("operator `*`")), "{errors:?}");
    }

    #[test]
    fn catches_struct_on_the_right_of_a_primitive() {
        let errors = check_source(&format!(
            "{VEC2_IMPL}fn main() {{ let a = V(x: 1) let n: Int = 2 print(n * a) }}"
        ));
        assert!(errors.iter().any(|e| e.contains("left operand")), "{errors:?}");
    }

    #[test]
    fn comparison_operators_are_not_overloadable() {
        // `==` on structs keeps its built-in meaning, so no `__eq__` is
        // looked for and nothing is reported.
        let errors = check_source(
            "struct P { x: Int }\nfn main() { let a = P(x: 1) let b = P(x: 1) print(a == b) }",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }

    #[test]
    fn method_call_chain_resolves_through_a_struct_return_type() {
        let errors = check_source(
            "struct P { x: Int }\n             impl P { fn twice(self) -> P { return P(x: self.x * 2) } }\n             fn main() { let a = P(x: 1) print(a.twice().twice().x) }",
        );
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
    }
