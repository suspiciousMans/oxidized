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

fn rejects(name: &str, src: &str, needle: &str) {
    let (ok, msg) = check_src(name, src);
    assert!(!ok, "{name} should be rejected");
    assert!(msg.contains(needle), "{name}: expected `{needle}` in `{msg}`");
}

#[test]
fn reading_an_undeclared_field_is_a_compile_error() {
    rejects(
        "rd_field",
        "struct P { a: Int }\nfn main() { let p = P(a: 1)\n print(p.b) }",
        "has no field `b`",
    );
    // declared fields, tuple positions and untyped values still pass
    let (ok, msg) = check_src(
        "rd_field_ok",
        "struct P { a: Int }\nfn f(q) { return q.zzz }\nfn main() { let p = P(a: 1)\n let t = (1, 2)\n print(p.a + t.0) }",
    );
    assert!(ok, "{msg}");
}

#[test]
fn looping_over_or_indexing_a_scalar_is_a_compile_error() {
    rejects("for_int", "fn main() { for i in 5 { print(i) } }", "cannot loop over a Int");
    rejects("idx_int", "fn main() { let x = 3\n print(x[0]) }", "cannot index into a Int");
    rejects("fld_int", "fn main() { let x = 5\n x.foo = 3 }", "of `x`: it's a Int");
    rejects("fld_rd_int", "fn main() { let x = 5\n print(x.foo) }", "cannot read field");
}

#[test]
fn builtins_reject_a_scalar_where_a_collection_or_string_is_needed() {
    rejects("len_int", "fn main() { print(len(5)) }", "`len` expects");
    rejects("upper_list", "fn main() { print(upper([1])) }", "`upper` expects a String");
    rejects("push_int", "fn main() { let n = 1\n print(push(n, 2)) }", "`push` expects a List");
}

#[test]
fn braces_in_match_string_patterns_are_unescaped_like_expression_strings() {
    let (ok, out, err) = run_src(
        "pat_braces",
        r#"fn m(c) {
    return match c {
        "}}" => "close",
        "{{" => "open",
        _ => "other",
    }
}
fn main() {
    print(m("}"))
    print(m("{{"))
    print(m("x"))
}"#,
    );
    assert!(ok, "{err}");
    assert_eq!(out.trim(), "close\nopen\nother");
    rejects(
        "pat_interp",
        "fn main() { let x = 1\n let r = match \"a\" { \"{x}\" => 1, _ => 2 }\n print(r) }",
        "string pattern",
    );
}

#[test]
fn mixed_int_float_arithmetic_panic_names_the_operand_kinds() {
    let (ok, _out, err) = run_src(
        "mix_div",
        "fn half(a, b) { return a / b }\nfn main() { print(half(1.5, 2)) }",
    );
    assert!(!ok);
    assert!(err.contains("type error in /: cannot apply it to Float and Int"), "{err}");
}
