// oxidized/tests/result_tests.rs — bare `Ok(x)` / `Err(e)` constructors and
// `unwrap_err`, exercised through the real `oxidized` binary.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn run_src(sub: &str, src: &str) -> (bool, String, String) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join("ox_result_tests");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("r_{}_{n}.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(sub).arg(&path).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn ok(src: &str) -> String {
    let (success, out, err) = run_src("run", src);
    assert!(success, "stderr: {err}");
    out
}

#[test]
fn bare_constructors_equal_the_qualified_ones() {
    let out = ok(r#"fn main() {
    print(Ok(1) == Result::Ok(1))
    print(Err("x") == Result::Err("x"))
    print(Ok(1) == Err(1))
    print(Ok([1, 2]))
    print(Err({"code": 404}))
}"#);
    assert_eq!(out, "true\ntrue\nfalse\nOk([1, 2])\nErr({code: 404})");
}

#[test]
fn question_mark_chains_through_bare_constructors() {
    let out = ok(r#"fn half(n) {
    if n % 2 != 0 {
        return Err("odd: " + str(n))
    }
    return Ok(n / 2)
}
fn quarter(n) {
    let h = half(n)?
    return half(h)
}
fn main() {
    print(quarter(8))
    print(quarter(6))
    print(quarter(5))
}"#);
    assert_eq!(out, "Ok(2)\nErr(odd: 3)\nErr(odd: 5)");
}

#[test]
fn bare_variants_work_as_match_patterns() {
    let out = ok(r#"fn show(r) {
    match r {
        Ok(v) => print("ok " + str(v)),
        Err(e) => print("err " + e)
    }
}
fn main() {
    show(Ok(5))
    show(Err("bad"))
    show(parse_int("zz"))
}"#);
    assert_eq!(out, "ok 5\nerr bad\nerr cannot parse \"zz\" as an Int");
}

#[test]
fn return_inside_loops_with_results() {
    let out = ok(r#"fn first_neg(xs) {
    for x in xs {
        if x < 0 {
            return Err("negative: " + str(x))
        }
    }
    return Ok(len(xs))
}
fn main() {
    print(first_neg([1, 2, 3]))
    print(first_neg([1, -2, 3]))
}"#);
    assert_eq!(out, "Ok(3)\nErr(negative: -2)");
}

#[test]
fn unwrap_err_returns_the_payload_of_any_shape() {
    let out = ok(r#"fn main() {
    print(unwrap_err(Err("plain")))
    let e = unwrap_err(Err({"code": 404, "msg": "missing"}))
    print(e["code"])
    print(e["msg"])
    print(unwrap_err(parse_int("q")))
}"#);
    assert_eq!(out, "plain\n404\nmissing\ncannot parse \"q\" as an Int");
}

#[test]
fn unwrap_err_on_ok_panics_with_a_clear_message() {
    let (success, _, err) = run_src("run", "fn main() { print(unwrap_err(Ok(5))) }\n");
    assert!(!success);
    assert!(err.contains("called unwrap_err() on an Ok: 5"), "{err}");
}

#[test]
fn unwrap_err_rejects_a_non_result_and_wrong_arity() {
    let (success, _, err) = run_src("run", "fn main() { print(unwrap_err(5)) }\n");
    assert!(!success);
    assert!(err.contains("expects a Result"), "{err}");
    let (success, _, err) = run_src("check", "fn main() { print(unwrap_err()) }\n");
    assert!(!success && err.contains("takes 1 argument"), "{err}");
}

#[test]
fn wrong_number_of_values_is_a_located_parse_error() {
    for bad in ["Ok(1, 2)", "Err()"] {
        let (success, _, err) = run_src("check", &format!("fn main() {{\n    print({bad})\n}}\n"));
        assert!(!success);
        assert!(err.contains("takes exactly one value") && err.contains("line 2"), "{bad}: {err}");
    }
}

#[test]
fn ok_and_err_stay_reserved_names() {
    let (success, _, err) = run_src("check", "fn Ok(x) { return x }\nfn main() { print(1) }\n");
    assert!(!success && err.contains("reserved"), "{err}");
}
