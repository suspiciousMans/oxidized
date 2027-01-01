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
        assert!(rust.contains("return x + DynamicValue::Int(1)"));
    }

    #[test]
    fn transpile_if() {
        let rust = transpile_source("if (x > 0) { let y = 1 } else { let y = 2 }");
        assert!(rust.contains("if x > DynamicValue::Int(0) {"));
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
            rust.contains("DynamicValue::list(vec![DynamicValue::Int(1), DynamicValue::Int(2)]")
        );
    }

    #[test]
    fn transpile_type_annotations() {
        let rust =
            transpile_source("fn add(a: Int, b: Int) -> Int { return a + b }");
        assert!(rust.contains("fn add(a: i64, b: i64) -> i64"));
        assert!(rust.contains("return a + b;"));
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
        assert!(rust.contains("__ox_idx(&xs, DynamicValue::Int(0)).into_owned()"), "{rust}");
    }

    #[test]
    fn transpile_index_unwraps_to_concrete_type() {
        let rust = transpile_source("let xs = [1, 2]\nlet y: i32 = xs[0]");
        assert!(rust.contains("__ox_idx(&xs, DynamicValue::Int(0)).into_owned().as_i64()"), "{rust}");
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
        assert!(rust.contains("__ox_fld(&p, \"x\").clone()"), "{rust}");
    }

    #[test]
    fn transpile_field_access_unwraps_to_concrete_type() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)\nlet n: i32 = p.x");
        assert!(rust.contains("__ox_fld(&p, \"x\").clone().as_i64()"), "{rust}");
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
