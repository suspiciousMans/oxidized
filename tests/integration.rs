// oxidized/tests/integration.rs — full pipeline: .ox → tokenize → parse → typecheck → transpile → rustc → run
use std::fs;
use std::path::PathBuf;

use oxidized::pipeline;

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_integration");
    fs::create_dir_all(&d).ok();
    d
}

fn run_oxidized(src: &str, name: &str) -> PathBuf {
    let dir = work_dir();
    let ox = dir.join(name);
    fs::write(&ox, src).unwrap();
    let src = fs::read_to_string(&ox).unwrap();
    let rust = pipeline::compile(&src).unwrap();
    let rs_name = name.strip_suffix(".ox").unwrap();
    let rs = dir.join(format!("{rs_name}.rs"));
    fs::write(&rs, &rust).unwrap();
    rs
}

fn rustc(rs: &PathBuf) -> PathBuf {
    let stem = rs.file_stem().unwrap().to_str().unwrap();
    let bin = rs.with_file_name(format!("_ox_bin_{stem}"));
    let status = pipeline::rustc_compile(rs, &bin).expect("rustc failed");
    assert!(status.success(), "rustc returned non-zero for {:?}", rs);
    bin
}

fn run_bin(bin: &PathBuf) -> String {
    let out = pipeline::run_captured(bin).expect("binary failed to run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.is_empty(), "binary printed to stderr: {stderr}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn e2e_hello_prints_hello_world() {
    let src = r#"fn main() { print("hello", "world") }"#;
    let rs = run_oxidized(src, "hello.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "hello world");
}

#[test]
fn e2e_fib_prints_numbers() {
    let src = r#"fn main() { let a = 0; let b = 1; while (a < 10) { print(a); let c = a + b; let a = b; let b = c } }"#;
    let rs = run_oxidized(src, "fib.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "0\n1\n1\n2\n3\n5\n8");
}

#[test]
fn e2e_static_type_annotations_work() {
    let src = r#"fn main() { fn f(x: i32) -> i32 { return x + 1 } let y: i32 = f(3); print(y) }"#;
    let rs = run_oxidized(src, "static.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "4");
}

#[test]
fn e2e_assert_fails_on_wrong_value() {
    let src = r#"fn main() { let x: i32 = 3; assert(x == 4) }"#;
    let rs = run_oxidized(src, "assert.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).unwrap();
    assert!(!status.success(), "assert(3 == 4) should panic");
}

#[test]
fn e2e_logical_and_short_circuits() {
    let src = r#"fn main() {
        let a = 5
        let b = 0
        if a > 0 && b > 0 {
            print("both positive")
        } else {
            print("not both positive")
        }
    }"#;
    let rs = run_oxidized(src, "logical_and.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "not both positive");
}

#[test]
fn e2e_list_indexing() {
    let src = r#"fn main() {
        let xs = [10, 20, 30]
        print(xs[1])
    }"#;
    let rs = run_oxidized(src, "index.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "20");
}

#[test]
fn e2e_not_inverts_branch() {
    let src = r#"fn main() {
        let flag = false
        if !flag {
            print("inverted")
        } else {
            print("not inverted")
        }
    }"#;
    let rs = run_oxidized(src, "not.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "inverted");
}

#[test]
fn e2e_index_out_of_bounds_panics() {
    let src = r#"fn main() {
        let xs = [1, 2]
        print(xs[5])
    }"#;
    let rs = run_oxidized(src, "index_oob.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).unwrap();
    assert!(!status.success(), "out-of-bounds index should panic");
}

#[test]
fn e2e_fizzbuzz_for_range_mod() {
    let src = r#"fn main() {
        for i in range(1, 16) {
            if i % 15 == 0 {
                print("FizzBuzz")
            } else {
                if i % 3 == 0 {
                    print("Fizz")
                } else {
                    if i % 5 == 0 {
                        print("Buzz")
                    } else {
                        print(i)
                    }
                }
            }
        }
    }"#;
    let rs = run_oxidized(src, "fizzbuzz.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(
        got,
        "1\n2\nFizz\n4\nBuzz\nFizz\n7\n8\nFizz\nBuzz\n11\nFizz\n13\n14\nFizzBuzz"
    );
}

#[test]
fn e2e_break_stops_loop_early() {
    let src = r#"fn main() {
        for i in range(0, 10) {
            if i == 3 {
                break
            }
            print(i)
        }
    }"#;
    let rs = run_oxidized(src, "break_early.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "0\n1\n2");
}

#[test]
fn e2e_continue_skips_iteration() {
    let src = r#"fn main() {
        for i in range(0, 5) {
            if i % 2 == 0 {
                continue
            }
            print(i)
        }
    }"#;
    let rs = run_oxidized(src, "continue_skip.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "1\n3");
}

#[test]
fn e2e_typecheck_rejects_mismatched_program_before_rustc() {
    // A String value assigned to an i32-annotated binding — an oxidized-level
    // mistake the checker should catch without ever invoking rustc.
    let src = r#"fn main() { let x: i32 = "not a number" }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("type mismatch"), "error was: {err}");
}

#[test]
fn e2e_typecheck_error_includes_line_and_col() {
    let src = "fn main() {\n    let x: i32 = \"not a number\"\n}";
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("at line 2, col 5"), "error was: {err}");
}

#[test]
fn e2e_duplicate_top_level_name_across_imports_is_rejected() {
    let dir = work_dir().join("pipeline_import_collision_test");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.ox"), "fn helper() -> Int {\n    return 1\n}").unwrap();
    fs::write(dir.join("b.ox"), "fn helper() -> Int {\n    return 2\n}").unwrap();
    let entry = dir.join("main.ox");
    fs::write(
        &entry,
        "import \"a.ox\"\nimport \"b.ox\"\nfn main() { print(helper()) }",
    )
    .unwrap();

    let err = pipeline::compile_file(&entry).unwrap_err();
    assert!(err.contains("duplicate top-level name"), "error was: {err}");
    assert!(err.contains("helper"), "error was: {err}");
}

#[test]
fn e2e_aliased_import_namespaces_a_colliding_name() {
    // `helper` is declared in both the imported file and the importer —
    // an unaliased import of the same pair is `e2e_duplicate_top_level_
    // name_across_imports_is_rejected` above; aliasing avoids the
    // collision entirely instead of merely detecting it.
    let dir = work_dir().join("pipeline_qualified_import_test");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("shapes.ox"),
        "struct Circle {\n    r: Int\n}\n\nfn area(c) {\n    return c.r * c.r * 3\n}\n\nfn helper(x) {\n    return x + 1\n}",
    )
    .unwrap();
    let entry = dir.join("main.ox");
    fs::write(
        &entry,
        "import \"shapes.ox\" as shapes\n\n\
         fn helper(x) {\n    return x * 100\n}\n\n\
         fn main() {\n    \
             let c = shapes::Circle(r: 5)\n    \
             print(shapes::area(c))\n    \
             print(shapes::helper(2))\n    \
             print(helper(2))\n\
         }",
    )
    .unwrap();

    let rust = pipeline::compile_file(&entry).unwrap();
    let rs_path = dir.join("main.rs");
    fs::write(&rs_path, &rust).unwrap();
    let bin = rustc(&rs_path);
    let got = run_bin(&bin);
    assert_eq!(got, "75\n3\n200");
}

#[test]
fn e2e_aliased_import_struct_method_dispatch() {
    let dir = work_dir().join("pipeline_qualified_method_test");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("shapes.ox"),
        "struct Circle {\n    r: Int\n}\n\nimpl Circle {\n    fn area(self) -> Int {\n        return self.r * self.r * 3\n    }\n}",
    )
    .unwrap();
    let entry = dir.join("main.ox");
    fs::write(
        &entry,
        "import \"shapes.ox\" as shapes\n\nfn main() {\n    let c = shapes::Circle(r: 5)\n    print(c.area())\n}",
    )
    .unwrap();

    let rust = pipeline::compile_file(&entry).unwrap();
    let rs_path = dir.join("main.rs");
    fs::write(&rs_path, &rust).unwrap();
    let bin = rustc(&rs_path);
    let got = run_bin(&bin);
    assert_eq!(got, "75");
}

#[test]
fn e2e_reusing_an_import_alias_for_a_different_file_is_rejected() {
    let dir = work_dir().join("pipeline_alias_collision_test");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.ox"), "fn f() -> Int {\n    return 1\n}").unwrap();
    fs::write(dir.join("b.ox"), "fn f() -> Int {\n    return 2\n}").unwrap();
    let entry = dir.join("main.ox");
    fs::write(
        &entry,
        "import \"a.ox\" as m\nimport \"b.ox\" as m\nfn main() { print(m::f()) }",
    )
    .unwrap();

    let err = pipeline::compile_file(&entry).unwrap_err();
    assert!(err.contains("already names"), "error was: {err}");
}

#[test]
fn e2e_generic_function_and_struct() {
    let src = r#"fn identity<T>(x: T) -> T {
        return x
    }

    fn pair_first<T>(a: T, b: T) -> T {
        return a
    }

    struct Box<T> {
        value: T
    }

    fn main() {
        print(identity(5))
        print(identity("hello"))
        print(pair_first(1, 2))
        let b = Box(value: 42)
        print(b.value)
    }"#;
    let rs = run_oxidized(src, "generics.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "5\nhello\n1\n42");
}

#[test]
fn e2e_inconsistent_generic_call_is_a_typecheck_error() {
    let src = r#"fn pair_first<T>(a: T, b: T) -> T {
        return a
    }

    fn main() {
        print(pair_first(1, "two"))
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("resolves to both"), "error was: {err}");
}

#[test]
fn e2e_inconsistent_generic_struct_construction_is_a_typecheck_error() {
    let src = r#"struct Pair<T> {
        a: T,
        b: T
    }

    fn main() {
        let p = Pair(a: 1, b: "two")
        print(p.a)
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("resolves to both"), "error was: {err}");
}

#[test]
fn e2e_len_of_list_and_string() {
    let src = r#"fn main() {
        let xs = [1, 2, 3, 4]
        print(len(xs))
        let s = "hello"
        print(len(s))
    }"#;
    let rs = run_oxidized(src, "len.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "4\n5");
}

#[test]
fn e2e_push_returns_new_list() {
    let src = r#"fn main() {
        let xs = [1, 2]
        let ys = push(xs, 3)
        print(len(xs))
        print(len(ys))
        print(ys[2])
    }"#;
    let rs = run_oxidized(src, "push.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "2\n3\n3");
}

#[test]
fn e2e_map_basic_operations() {
    let src = r#"fn main() {
        let m = map_new()
        let m2 = map_set(m, "a", 1)
        let m3 = map_set(m2, "b", 2)
        print(len(m3))
        print(map_get(m3, "a"))
        print(map_has(m3, "b"))
        print(map_has(m3, "c"))
        let m4 = map_remove(m3, "a")
        print(len(m4))
        print(map_has(m4, "a"))
    }"#;
    let rs = run_oxidized(src, "map_basic.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "2\n1\ntrue\nfalse\n1\nfalse");
}

#[test]
fn e2e_map_set_overwrites_existing_key() {
    let src = r#"fn main() {
        let m = map_set(map_new(), "a", 1)
        let m2 = map_set(m, "a", 99)
        print(map_get(m2, "a"))
        print(len(m2))
    }"#;
    let rs = run_oxidized(src, "map_overwrite.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "99\n1");
}

#[test]
fn e2e_map_keys_and_values_and_print() {
    let src = r#"fn main() {
        let m = map_set(map_set(map_new(), "a", 1), "b", 2)
        print(map_keys(m))
        print(map_values(m))
        print(m)
    }"#;
    let rs = run_oxidized(src, "map_keys_values.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "[a, b]\n[1, 2]\n{a: 1, b: 2}");
}

#[test]
fn e2e_map_get_missing_key_panics() {
    let src = r#"fn main() {
        let m = map_new()
        print(map_get(m, "missing"))
    }"#;
    let rs = run_oxidized(src, "map_missing_key.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "expected a panic (non-zero exit) for a missing key");
}

#[test]
fn e2e_math_builtins() {
    let src = r#"fn main() {
        print(abs(-5))
        print(abs(-5.5))
        print(min(3, 7))
        print(max(3, 7))
        print(min(3, 7.5))
        print(sqrt(16))
        print(pow(2, 10))
        print(floor(3.7))
        print(ceil(3.2))
        print(round(3.5))
    }"#;
    let rs = run_oxidized(src, "math_builtins.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "5\n5.5\n3\n7\n3.0\n4.0\n1024.0\n3\n4\n4");
}

#[test]
fn e2e_string_builtins() {
    let src = r#"fn main() {
        print(upper("hello"))
        print(lower("WORLD"))
        print(trim("  padded  "))
        print(split("a,b,c", ","))
        print(join(["x", "y", "z"], "-"))
        print(contains("hello world", "world"))
        print(contains([1, 2, 3], 2))
        print(contains([1, 2, 3], 9))
        print(starts_with("hello", "he"))
        print(ends_with("hello", "lo"))
        print(replace("foo bar foo", "foo", "baz"))
    }"#;
    let rs = run_oxidized(src, "string_builtins.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(
        got,
        "HELLO\nworld\npadded\n[a, b, c]\nx-y-z\ntrue\ntrue\nfalse\ntrue\ntrue\nbaz bar baz"
    );
}

#[test]
fn e2e_result_parse_int_success_and_failure() {
    let src = r#"fn main() {
        let good = parse_int("42")
        print(is_ok(good))
        print(unwrap(good))

        let bad = parse_int("nope")
        print(is_err(bad))
        print(unwrap_or(bad, -1))
    }"#;
    let rs = run_oxidized(src, "result_parse_int.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "true\n42\ntrue\n-1");
}

#[test]
fn e2e_result_checked_div_and_match() {
    let src = r#"fn describe(a, b) {
        return match checked_div(a, b) {
            Result::Ok(v) => "ok",
            Result::Err(e) => e
        }
    }

    fn main() {
        print(describe(10, 2))
        print(unwrap(checked_div(10, 2)))
        print(describe(10, 0))
    }"#;
    let rs = run_oxidized(src, "result_checked_div.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "ok\n5\ndivision by zero");
}

#[test]
fn e2e_result_map_try_get() {
    let src = r#"fn main() {
        let m = map_set(map_new(), "a", 1)
        print(unwrap(map_try_get(m, "a")))
        print(is_err(map_try_get(m, "z")))
    }"#;
    let rs = run_oxidized(src, "result_map_try_get.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "1\ntrue");
}

#[test]
fn e2e_result_unwrap_on_err_panics() {
    let src = r#"fn main() {
        print(unwrap(parse_int("nope")))
    }"#;
    let rs = run_oxidized(src, "result_unwrap_panics.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "expected a panic (non-zero exit) unwrapping an Err");
}

#[test]
fn e2e_result_parse_float() {
    let src = r#"fn main() {
        let r = parse_float("3.14")
        print(unwrap(r))
    }"#;
    let rs = run_oxidized(src, "result_parse_float.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "3.14");
}

#[test]
fn e2e_slice_list_and_string() {
    let src = r#"fn main() {
        let xs = [10, 20, 30, 40]
        let ys = slice(xs, 1, 3)
        print(len(ys))
        print(ys[0])
        print(ys[1])
        let s = "hello world"
        print(slice(s, 0, 5))
    }"#;
    let rs = run_oxidized(src, "slice.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "2\n20\n30\nhello");
}

#[test]
fn e2e_string_indexing() {
    let src = r#"fn main() {
        let s = "hello"
        print(s[0])
        print(s[4])
    }"#;
    let rs = run_oxidized(src, "str_index.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "h\no");
}

#[test]
fn e2e_struct_construction_and_field_access() {
    let src = r#"struct Point {
        x: Int,
        y: Int
    }

    fn dist_sq(p: Point) -> Int {
        return p.x * p.x + p.y * p.y
    }

    fn main() {
        let p = Point(x: 3, y: 4)
        print(p.x)
        print(p.y)
        print(dist_sq(p))
    }"#;
    let rs = run_oxidized(src, "struct.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "3\n4\n25");
}

#[test]
fn e2e_struct_methods() {
    let src = r#"struct Point {
        x: Int,
        y: Int
    }

    impl Point {
        fn dist_sq(self) -> Int {
            return self.x * self.x + self.y * self.y
        }

        fn add(self, other: Point) -> Point {
            return Point(x: self.x + other.x, y: self.y + other.y)
        }
    }

    fn main() {
        let p = Point(x: 3, y: 4)
        print(p.dist_sq())
        let q = Point(x: 1, y: 1)
        let r = p.add(q)
        print(r.x)
        print(r.y)
    }"#;
    let rs = run_oxidized(src, "methods.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "25\n4\n5");
}

#[test]
fn e2e_method_calling_sibling_method_on_self() {
    let src = r#"struct Point {
        x: Int,
        y: Int
    }

    impl Point {
        fn x_val(self) -> Int {
            return self.x
        }

        fn double_x(self) -> Int {
            return self.x_val() * 2
        }
    }

    fn main() {
        let p = Point(x: 5, y: 0)
        print(p.double_x())
    }"#;
    let rs = run_oxidized(src, "method_self_call.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "10");
}

#[test]
fn e2e_collection_builtin_generalizes_to_struct_method() {
    let src = r#"struct Stack {
        items: List
    }

    impl Stack {
        fn push(self, v: Int) -> Int {
            return len(self.items) + v
        }

        fn size(self) -> Int {
            return len(self.items)
        }
    }

    fn main() {
        let s = Stack(items: [1, 2, 3])
        print(push(s, 10))
        print(s.push(20))
        print(s.size())
        let xs = [1, 2, 3]
        print(push(xs, 4)[3])
    }"#;
    let rs = run_oxidized(src, "collection.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "13\n23\n3\n4");
}

#[test]
fn e2e_method_call_on_undefined_method_is_a_typecheck_error() {
    let src = r#"struct Point {
        x: Int,
        y: Int
    }

    impl Point {
        fn dist(self) -> Int {
            return self.x
        }
    }

    fn main() {
        let p = Point(x: 1, y: 2)
        print(p.nope())
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("no method"), "error was: {err}");
}

#[test]
fn e2e_struct_field_typecheck_catches_missing_field() {
    let src = r#"struct Point {
        x: Int,
        y: Int
    }

    fn main() {
        let p = Point(x: 3)
        print(p.x)
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("missing field"), "error was: {err}");
}

#[test]
fn e2e_string_based_compile_rejects_import() {
    // `pipeline::compile` has no file path to resolve a relative import
    // against — `import` requires `pipeline::compile_file`.
    let err = pipeline::compile(r#"import "x.ox""#).unwrap_err();
    assert!(err.contains("file-based compilation"), "error was: {err}");
}

#[test]
fn e2e_compile_file_resolves_import_and_dedupes_diamond() {
    let dir = work_dir().join("pipeline_import_test");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("shared.ox"), "fn shared_val() -> Int {\n    return 9\n}").unwrap();
    fs::write(dir.join("mid_a.ox"), "import \"shared.ox\"").unwrap();
    fs::write(dir.join("mid_b.ox"), "import \"shared.ox\"").unwrap();
    let entry = dir.join("main.ox");
    fs::write(
        &entry,
        "import \"mid_a.ox\"\nimport \"mid_b.ox\"\nfn main() { print(shared_val()) }",
    )
    .unwrap();

    let rust = pipeline::compile_file(&entry).unwrap();
    let rs_path = dir.join("main.rs");
    fs::write(&rs_path, &rust).unwrap();
    let bin = rustc(&rs_path);
    let got = run_bin(&bin);
    assert_eq!(got, "9");
}

#[test]
fn e2e_function_as_first_class_value() {
    let src = r#"fn inc(x) {
        return x + 1
    }

    fn double(x) {
        return x * 2
    }

    fn apply(f, x) {
        return f(x)
    }

    fn main() {
        let g = inc
        print(g(5))
        print(apply(inc, 10))
        print(apply(double, 10))
    }"#;
    let rs = run_oxidized(src, "fn_value.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "6\n11\n20");
}

#[test]
fn e2e_closure_captures_by_value_and_is_unaffected_by_later_mutation() {
    let src = r#"fn main() {
        let y = 10
        let addY = fn(x) {
            return x + y
        }
        print(addY(5))
        y = 999
        print(addY(5))
    }"#;
    let rs = run_oxidized(src, "closure_capture.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "15\n15");
}

#[test]
fn e2e_closure_called_multiple_times() {
    let src = r#"fn main() {
        let y = 100
        let f = fn(x) {
            return x + y
        }
        print(f(1))
        print(f(2))
        print(f(3))
    }"#;
    let rs = run_oxidized(src, "closure_repeat.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "101\n102\n103");
}

#[test]
fn e2e_lambda_param_shadowing_does_not_capture_outer_variable() {
    let src = r#"fn main() {
        let y = 1000
        let f = fn(y) {
            return y * 2
        }
        print(f(3))
    }"#;
    let rs = run_oxidized(src, "closure_shadow.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "6");
}

#[test]
fn e2e_nested_closures_capture_transitively() {
    let src = r#"fn main() {
        let outer = 100
        let make_adder = fn(a) {
            return fn(b) {
                return a + b + outer
            }
        }
        let add5 = make_adder(5)
        print(add5(2))
        outer = 0
        print(add5(2))
    }"#;
    let rs = run_oxidized(src, "closure_nested.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "107\n107");
}

#[test]
fn e2e_closure_passed_as_higher_order_argument() {
    let src = r#"fn apply(f, x) {
        return f(x)
    }

    fn main() {
        let y = 10
        let addY = fn(x) {
            return x + y
        }
        print(apply(addY, 1))
    }"#;
    let rs = run_oxidized(src, "closure_apply.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "11");
}

#[test]
fn e2e_closure_can_call_struct_method_on_captured_receiver() {
    let src = r#"struct Point {
        x: Int,
        y: Int
    }

    impl Point {
        fn dist(self) -> Int {
            return self.x + self.y
        }
    }

    fn main() {
        let p = Point(x: 3, y: 4)
        let getDist = fn() {
            return p.dist()
        }
        print(getDist())
    }"#;
    let rs = run_oxidized(src, "closure_struct.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "7");
}

#[test]
fn e2e_lambda_mutating_captured_variable_is_a_stateful_closure() {
    let src = r#"fn main() {
        let counter = 0
        let inc = fn() {
            counter = counter + 1
            return counter
        }
        print(inc())
        print(inc())
        print(inc())
        print(counter)
    }"#;
    let rs = run_oxidized(src, "stateful_closure.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    // `counter` outside the closure is untouched by the closure's own
    // persistent state — see "Closures" in the README.
    assert_eq!(got, "1\n2\n3\n0");
}

#[test]
fn e2e_separately_constructed_stateful_closures_have_independent_state() {
    let src = r#"fn make_counter() {
        let n = 0
        let inc = fn() {
            n = n + 1
            return n
        }
        return inc
    }

    fn main() {
        let c1 = make_counter()
        print(c1())
        print(c1())
        let c2 = make_counter()
        print(c2())
        print(c1())
    }"#;
    let rs = run_oxidized(src, "independent_counters.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "1\n2\n1\n3");
}

#[test]
fn e2e_nested_lambda_shares_mutable_state_with_enclosing_lambda() {
    // The inner lambda's own capture of `n` shares the *same* cell `outer`
    // already wrapped it in (rather than an independent copy), since both
    // mutate it — see `transpiler::emit_lambda`'s "inherited" case.
    let src = r#"fn main() {
        let n = 0
        let outer = fn() {
            n = n + 1
            let inner = fn() {
                n = n + 10
                return n
            }
            return inner()
        }
        print(outer())
        print(outer())
    }"#;
    let rs = run_oxidized(src, "shared_mutable_capture.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "11\n22");
}

#[test]
fn e2e_lambda_rejects_typed_param() {
    let src = r#"fn main() {
        let f = fn(x: i32) {
            return x
        }
        print(f(1))
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("parse error"), "error was: {err}");
}

#[test]
fn e2e_enum_construction_and_match() {
    let src = r#"enum Shape {
        Circle(Int),
        Rect(Int, Int),
        Point
    }

    fn area(s) {
        return match s {
            Circle(r) => r * r * 3,
            Rect(w, h) => w * h,
            Point() => 0
        }
    }

    fn main() {
        let c = Shape::Circle(5)
        let r = Shape::Rect(3, 4)
        let p = Shape::Point()
        print(area(c))
        print(area(r))
        print(area(p))
    }"#;
    let rs = run_oxidized(src, "enum_match.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "75\n12\n0");
}

#[test]
fn e2e_enum_value_prints_variant_and_payload() {
    let src = r#"enum Shape {
        Circle(Int)
    }

    fn main() {
        let c = Shape::Circle(5)
        print(c)
    }"#;
    let rs = run_oxidized(src, "enum_print.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "Circle(5)");
}

#[test]
fn e2e_match_with_literal_and_binding_catch_all() {
    let src = r#"fn describe(n) {
        return match n {
            0 => "zero",
            1 => "one",
            x => "many"
        }
    }

    fn main() {
        print(describe(0))
        print(describe(1))
        print(describe(5))
    }"#;
    let rs = run_oxidized(src, "match_literal.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "zero\none\nmany");
}

#[test]
fn e2e_match_with_wildcard_catch_all() {
    let src = r#"enum Shape {
        Circle(Int),
        Rect(Int, Int),
        Point
    }

    fn main() {
        let c = Shape::Circle(5)
        let a = match c {
            Circle(r) => r,
            _ => 0
        }
        print(a)
    }"#;
    let rs = run_oxidized(src, "match_wildcard.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "5");
}

#[test]
fn e2e_non_exhaustive_match_is_a_typecheck_error() {
    let src = r#"enum Shape {
        Circle(Int),
        Point
    }

    fn main() {
        let c = Shape::Circle(5)
        let a = match c {
            Circle(r) => r
        }
        print(a)
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("not exhaustive"), "error was: {err}");
}

#[test]
fn e2e_typed_function_rejected_as_value() {
    let src = r#"fn add(a: i32, b: i32) -> i32 {
        return a + b
    }

    fn main() {
        let f = add
        print(f(1, 2))
    }"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("cannot be used as a value"), "error was: {err}");
}

#[test]
fn e2e_multiline_comments_and_hashes() {
    let src = r#"# this is a comment
fn main() {
    // this too
    let x = 10  # inline
    print(x) // trailing
}"#;
    let rs = run_oxidized(src, "comments.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "10");
}

// An untyped function with no `return <value>` anywhere in its body (a
// void "procedure", only ever called for side effects) used to always get
// `-> DynamicValue` emitted regardless of what its body actually produced,
// which mismatched a body whose last statement was `;`-terminated (so Rust
// implicitly returned `()`). See `fn_return_type` in src/transpiler.rs.
#[test]
fn e2e_void_function_with_no_explicit_return_compiles() {
    let src = r#"fn log(msg) {
        if len(msg) > 0 {
            print(msg)
        } else {
            print("empty")
        }
    }

    fn main() {
        log("hello")
        log("")
    }"#;
    let rs = run_oxidized(src, "void_fn.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "hello\nempty");
}

// Same bug, but for a struct method instead of a free function — methods
// share `emit_fn` but had their own (unfixed) pre-registration pass.
#[test]
fn e2e_void_method_with_no_explicit_return_compiles() {
    let src = r#"struct Counter {
        n: Int
    }

    impl Counter {
        fn announce(self) {
            print("count is", self.n)
        }
    }

    fn main() {
        let c = Counter(n: 5)
        c.announce()
    }"#;
    let rs = run_oxidized(src, "void_method.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "count is 5");
}

// A bare `return` (no value) inside `main` used to mismatch, because the
// function body's inner type-checking context defaulted to `DynamicValue`
// for `return`'s expected type even though `main`'s declared Rust return
// type is unconditionally `()`.
#[test]
fn e2e_bare_return_inside_main_compiles() {
    let src = r#"fn main() {
        if true {
            return
        }
        print("unreachable")
    }"#;
    let rs = run_oxidized(src, "bare_return_main.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "");
}

// A boolean literal (or any non-comparison expression) used directly as an
// `if`/`while` condition used to transpile the condition to a bare
// `DynamicValue::Bool(true)`, which isn't a valid Rust `if`/`while`
// condition (only comparisons like `x > 0` happened to work, since Rust's
// `PartialOrd` impl for `DynamicValue` naturally yields a real `bool`).
// See the `emit_bool_expr` calls in `StmtKind::If`/`StmtKind::While`.
#[test]
fn e2e_bool_literal_condition_compiles() {
    let src = r#"fn main() {
        if true {
            print("yes")
        }
        let mut_flag = true
        while mut_flag {
            print("loop")
            mut_flag = false
        }
    }"#;
    let rs = run_oxidized(src, "bool_literal_cond.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "yes\nloop");
}

// Negating a typed numeric expression in a context that expects that same
// native type (e.g. `return -x` inside an `-> i32` function) used to
// always negate a `DynamicValue` instead, regardless of `expected` — valid
// when the caller wants a `DynamicValue` back, but not when it wants an
// `i32`/`f64`/etc. See the `UnOp::Neg` arm in `emit_expr_typed`.
#[test]
fn e2e_typed_negation_compiles() {
    let src = r#"fn negate(x: i32) -> i32 {
        return -x
    }
    fn negf(x: f64) -> f64 {
        return -x
    }
    fn main() {
        print(negate(5))
        print(negf(2.5))
    }"#;
    let rs = run_oxidized(src, "typed_neg.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "-5\n-2.5");
}

// `String + String` doesn't compile in Rust (only `String + &str` does),
// so a native-`String`-typed concatenation (a function returning `string`,
// or a `let x: string = ...`) needs its RHS borrowed — the untyped/dynamic
// path (`DynamicValue::Str + DynamicValue::Str`, via operator overloading)
// already worked and isn't what this covers. See the dedicated
// `Expr::Binary { op: BinOp::Add, .. }` arm (guarded on a `String`
// `expected`) in `emit_expr_typed`.
#[test]
fn e2e_typed_string_concat_compiles() {
    let src = r#"fn wrap(s: string) -> string {
        return "[" + s + "]"
    }
    fn main() {
        print(wrap("mid"))
        let x: string = "foo" + "bar"
        print(x)
    }"#;
    let rs = run_oxidized(src, "typed_str_concat.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "[mid]\nfoobar");
}

// A `List` type annotation maps to a native `Vec<DynamicValue>`, but list
// literals always emitted `DynamicValue::List(..)` and a `List`-typed
// variable passed back into a dynamic context was wrapped as
// `DynamicValue::Str(..)` — so any `List` annotation failed to compile.
#[test]
fn e2e_list_type_annotation_compiles() {
    let src = r#"fn first(xs: List) -> Int {
        return xs[0]
    }
    fn make() -> List {
        return [7, 8]
    }
    fn main() {
        let xs: List = [1, 2, 3]
        print(len(xs))
        for x in xs {
            print(x)
        }
        print(first(xs))
        print(len(make()))
    }"#;
    let rs = run_oxidized(src, "list_typed.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "3\n1\n2\n3\n1\n2");
}
