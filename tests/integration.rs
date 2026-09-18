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
