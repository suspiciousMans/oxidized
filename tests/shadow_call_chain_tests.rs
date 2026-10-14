// Regression tests for two bugs found in the October 2026 bug hunt:
// 1. a local `let` that shadows a typed function failed to check;
// 2. calling the result of a call (`make(10)(1)`) failed to parse.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn run_src(src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join("ox_shadow_call_chain_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_shadow.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&path).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn local_let_shadowing_a_typed_function_runs() {
    let (ok, out, err) = run_src(
        "fn g(x: Int) -> Int { return x }\n\
         fn main() {\n    let g = 5\n    print(g)\n}\n",
    );
    assert!(ok, "stderr: {err}");
    assert_eq!(out.trim(), "5");
}

#[test]
fn local_let_shadowing_a_typed_function_keeps_the_function_when_called() {
    let (ok, out, err) = run_src(
        "fn g(x: Int) -> Int { return x + 1 }\n\
         fn main() {\n    print(g(1))\n    let g = 5\n    print(g)\n}\n",
    );
    assert!(ok, "stderr: {err}");
    assert_eq!(out.trim(), "2\n5");
}

#[test]
fn call_result_can_be_called_directly() {
    let (ok, out, err) = run_src(
        "fn make(a) { return fn(b) { return a + b } }\n\
         fn main() {\n    print(make(10)(1))\n}\n",
    );
    assert!(ok, "stderr: {err}");
    assert_eq!(out.trim(), "11");
}

#[test]
fn chained_calls_thread_through_multiple_levels() {
    let (ok, out, err) = run_src(
        "fn make(a) { return fn(b) { return fn(c) { return a + b + c } } }\n\
         fn main() {\n    print(make(1)(2)(3))\n}\n",
    );
    assert!(ok, "stderr: {err}");
    assert_eq!(out.trim(), "6");
}
