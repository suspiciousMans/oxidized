// Regression tests for bugs found by the dogfood work stream.
use std::fs;
use std::process::Command;

fn run_src(name: &str, src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join("ox_dogfood_tests");
    fs::create_dir_all(&dir).ok();
    let path = dir.join(format!("{name}.ox"));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn check_src(name: &str, src: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join("ox_dogfood_tests");
    fs::create_dir_all(&dir).ok();
    let path = dir.join(format!("{name}.ox"));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(&path)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout),
    )
}

#[test]
fn matching_none_against_enum_patterns_falls_through_to_wildcard() {
    let (ok, out, err) = run_src(
        "none_match",
        r#"enum T { A(Int), B }
fn main() {
    let x = None
    let r = match x { T::A(n) => n, T::B() => 2, _ => 99 }
    print(r)
}"#,
    );
    assert!(ok, "{err}");
    assert_eq!(out.trim(), "99");
}
