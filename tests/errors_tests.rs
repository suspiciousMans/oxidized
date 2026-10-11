// Tests for the `?` operator, fallible builtins, Result helpers and the
// `main` error convention. Drives the real `oxidized` binary.
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_errors_tests");
    fs::create_dir_all(&d).ok();
    d
}

fn run(name: &str, src: &str) -> Output {
    let path = work_dir().join(name);
    fs::write(&path, src).unwrap();
    Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&path).output().unwrap()
}

fn check(name: &str, src: &str) -> Output {
    let path = work_dir().join(name);
    fs::write(&path, src).unwrap();
    Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("check").arg(&path).output().unwrap()
}

fn stdout_of(name: &str, src: &str) -> String {
    let out = run(name, src);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn rejected(name: &str, src: &str, needle: &str) {
    let out = check(name, src);
    let msg = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success(), "expected a diagnostic, got success for {name}");
    assert!(msg.contains(needle), "diagnostic for {name} lacks `{needle}`: {msg}");
}

#[test]
fn try_unwraps_ok_and_returns_err_early() {
    let src = r#"
fn twice(s) {
    let n = parse_int(s)?
    return Result::Ok(n * 2)
}
fn main() {
    print(twice("21"))
    print(twice("x"))
}
"#;
    assert_eq!(stdout_of("t1.ox", src), "Ok(42)\nErr(cannot parse \"x\" as an Int)");
}

#[test]
fn try_works_in_nested_expressions_loops_match_arms_and_methods() {
    let src = r#"
struct Acc { total: Int }
impl Acc {
    fn add_text(self, s) {
        let n = parse_int(s)?
        return Result::Ok(self.total + n)
    }
}
fn nested(a, b) {
    return Result::Ok(parse_int(a)? * 10 + parse_int(b)?)
}
fn in_loop(items) {
    let t = 0
    for s in items {
        t = t + parse_int(s)?
    }
    return Result::Ok(t)
}
fn in_while(s) {
    let i = 0
    while i < 3 {
        if i == 2 { let v = parse_int(s)? print(v) }
        i = i + 1
    }
    return Result::Ok(i)
}
fn in_arm(k, s) {
    let v = match k {
        1 => parse_int(s)?,
        _ => 0
    }
    return Result::Ok(v)
}
fn chained(s) {
    let r = nested(s, "1")?
    return Result::Ok(r + 1)
}
fn main() {
    print(nested("4", "2"))
    print(nested("4", "z"))
    print(in_loop(["1", "2", "3"]))
    print(in_loop(["1", "b", "3"]))
    print(in_while("9"))
    print(in_arm(1, "5"))
    print(in_arm(1, "q"))
    print(in_arm(2, "q"))
    print(chained("3"))
    print(chained("w"))
    let a = Acc(total: 5)
    print(a.add_text("10"))
    print(a.add_text("n"))
}
"#;
    let out = stdout_of("t2.ox", src);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "Ok(42)");
    assert!(lines[1].starts_with("Err(cannot parse \"z\""));
    assert_eq!(lines[2], "Ok(6)");
    assert!(lines[3].starts_with("Err("));
    assert_eq!(lines[4], "9");
    assert_eq!(lines[5], "Ok(3)");
    assert_eq!(lines[6], "Ok(5)");
    assert!(lines[7].starts_with("Err("));
    assert_eq!(lines[8], "Ok(0)");
    assert_eq!(lines[9], "Ok(32)");
    assert!(lines[10].starts_with("Err("));
    assert_eq!(lines[11], "Ok(15)");
    assert!(lines[12].starts_with("Err("));
}

#[test]
fn err_escaping_main_prints_to_stderr_and_exits_1() {
    let src = r#"
fn load(s) {
    let n = parse_int(s)?
    return Result::Ok(n)
}
fn main() {
    print("start")
    let v = load("12")?
    print(v)
    let w = load("nope")?
    print("unreachable")
}
"#;
    let out = run("t3.ox", src);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "start\n12");
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "error: cannot parse \"nope\" as an Int");
}

#[test]
fn main_that_succeeds_still_exits_0_silently() {
    let src = "fn f() { let n = parse_int(\"1\")?\n return Result::Ok(n) }\nfn main() { let a = f()?\n print(a) }";
    let out = run("t4.ox", src);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
}

#[test]
fn main_can_return_an_explicit_err() {
    let out = run("t5.ox", "fn main() { print(1)\n return Result::Err(\"boom\") }");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "error: boom");
}

#[test]
fn try_diagnostics() {
    rejected("d1.ox", "fn f() { let x = 5?\n return x }\nfn main() { f() }", "`?` needs a Result");
    rejected("d2.ox", "fn g() -> Int { return 1 }\nfn f() { let x = g()?\n return x }\nfn main() { f() }", "`?` needs a Result");
    rejected("d3.ox", "fn f() { let c = fn(s) { return parse_int(s)? }\n return c }\nfn main() { f() }", "inside a closure");
    rejected("d4.ox", "let x = parse_int(\"1\")?\nfn main() { print(x) }", "inside a function body");
    rejected("d5.ox", "fn main() { return 5 }", "`main` can't return a value");
    rejected("d6.ox", "fn f(s) { return\n}\nfn h(s) { if s == 1 { return }\n let x = parse_int(\"1\")?\n return x }\nfn main() { h(1) }", "bare `return`");
    rejected("d7.ox", "fn main() { print(try_index([1], 1, 2)) }", "argument");
    rejected("d8.ox", "fn main() { print(map_err(parse_int(\"1\"))) }", "argument");
}

#[test]
fn closure_calling_a_function_that_uses_try_is_fine() {
    let src = r#"
fn f(s) {
    let n = parse_int(s)?
    return Result::Ok(n + 1)
}
fn main() {
    let g = fn(s) { return unwrap_or(f(s), -1) }
    print(g("1"))
    print(g("a"))
}
"#;
    assert_eq!(stdout_of("t6.ox", src), "2\n-1");
}

#[test]
fn string_interpolation_may_contain_try() {
    let src = "fn f(s) { return Result::Ok(\"v={parse_int(s)?}\") }\nfn main() { print(f(\"3\"))\n print(f(\"x\")) }";
    let out = stdout_of("t7.ox", src);
    assert!(out.starts_with("Ok(v=3)\nErr("), "{out}");
}

#[test]
fn fallible_builtins() {
    let src = r#"
fn main() {
    print(try_index([10, 20, 30], 1))
    print(try_index([10, 20, 30], 3))
    print(try_index([10, 20, 30], -1))
    print(try_index("héllo", 1))
    print(try_slice([1, 2, 3, 4], 1, 3))
    print(try_slice("abcdef", 2, 9))
    print(try_slice("abcdef", 4, 2))
    print(try_ord("A"))
    print(try_ord("AB"))
    print(try_chr(97))
    print(try_chr(-5))
    print(checked_add(1, 2))
    print(checked_add(9223372036854775807, 1))
    print(checked_sub(-9223372036854775807 - 1, 1))
    print(checked_mul(4611686018427387904, 2))
    print(checked_mul(6, 7))
}
"#;
    let expect = [
        "Ok(20)",
        "Err(index 3 out of bounds (len 3))",
        "Err(index -1 out of bounds (len 3))",
        "Ok(é)",
        "Ok([2, 3])",
        "Err(slice 2..9 out of range (len 6))",
        "Err(slice 4..2 out of range (len 6))",
        "Ok(65)",
        "Err(ord() expects a one-character String, got \"AB\")",
        "Ok(a)",
        "Err(-5 is not a valid code point)",
        "Ok(3)",
        "Err(integer overflow in +)",
        "Err(integer overflow in -)",
        "Err(integer overflow in *)",
        "Ok(42)",
    ]
    .join("\n");
    assert_eq!(stdout_of("t8.ox", src), expect);
}

#[test]
fn result_helpers() {
    let src = r#"
fn main() {
    print(map_err(parse_int("x"), fn(e) { return "bad: " + e }))
    print(map_err(parse_int("4"), fn(e) { return "bad: " + e }))
    print(ok_or(3, "none"))
    print(ok_or(None, "none"))
    print(unwrap_or_else(parse_int("8"), fn(e) { return 0 }))
    print(unwrap_or_else(parse_int("z"), fn(e) { return len(e) }))
}
"#;
    assert_eq!(
        stdout_of("t9.ox", src),
        "Err(bad: cannot parse \"x\" as an Int)\nOk(4)\nOk(3)\nErr(none)\n8\n26"
    );
}

#[test]
fn user_function_may_shadow_new_builtin_names() {
    let src = "fn ok_or(a, b) { return a + b }\nfn main() { print(ok_or(1, 2)) }";
    assert_eq!(stdout_of("t10.ox", src), "3");
}
