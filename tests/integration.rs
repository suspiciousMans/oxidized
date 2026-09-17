// oxidized/tests/integration.rs — full pipeline: .ox → tokenize → parse → transpile → rustc → run
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use oxidized::lexer::tokenize;
use oxidized::parser::Parser;
use oxidized::transpiler::transpile;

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
    let tokens = tokenize(&src).unwrap();
    let program = Parser::new(&tokens).parse_program().unwrap();
    let rust = transpile(&program);
    let rs_name = name.strip_suffix(".ox").unwrap();
    let rs = dir.join(format!("{rs_name}.rs"));
    fs::write(&rs, &rust).unwrap();
    rs
}

fn rustc(rs: &PathBuf) -> PathBuf {
    let bin = rs.with_file_name("_ox_bin");
    let status = Command::new("rustc")
        .arg(rs)
        .arg("-o")
        .arg(&bin)
        .status()
        .expect("rustc failed");
    assert!(status.success(), "rustc returned non-zero for {:?}", rs);
    bin
}

fn run_bin(bin: &PathBuf) -> String {
    let out = Command::new(bin)
        .output()
        .expect("binary failed to run");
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
    let out = bin.extension().unwrap().to_str().unwrap().to_string();
    assert!(out == "bin", "assert test should compile");
    let status = Command::new(&bin).status().unwrap();
    assert!(!status.success(), "assert(3 == 4) should panic");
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
