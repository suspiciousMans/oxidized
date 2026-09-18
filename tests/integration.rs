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
