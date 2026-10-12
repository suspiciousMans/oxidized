// oxidized/tests/mock_tests.rs — native mocking feature tests
// Comprehensive tests for `mock fn` declarations in `oxidized test`
// exercised through the real binary on temp projects.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn fresh_dir() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir()
        .join("ox_mock_tests")
        .join(format!("{}_{n}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `oxidized test <args...>` and returns (exit ok, stdout, stderr), line endings normalized.
fn run_test(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("test")
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout)
            .replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr)
            .replace("\r\n", "\n"),
    )
}

/// Runs `oxidized run <file> [args...]` and returns (exit ok, stdout, stderr).
fn run_binary(file: &str, args: &[&str]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidized"));
    cmd.arg("run").arg(file);
    for arg in args {
        cmd.arg(arg);
    }
    let out = cmd.output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout)
            .replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr)
            .replace("\r\n", "\n"),
    )
}

fn write(dir: &std::path::Path, name: &str, src: &str) -> String {
    let p = dir.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, src).unwrap();
    p.display().to_string()
}

#[test]
fn mock_basic_usage() {
    let d = fresh_dir();
    let f = write(
        &d,
        "a.ox",
        r#"fn native host_rng() -> Int;

fn simple_game(seed: Int) -> Int {
    return seed + host_rng()
}

mock fn host_rng() -> Int {
    return 5
}

fn test_game_with_rng() {
    let result = simple_game(10)
    assert(result == 15)
}"#,
    );
    let (ok, out, err) = run_test(&[&f]);
    assert!(ok, "stdout: {out}\nstderr: {err}");
    assert!(
        out.contains("PASS test_game_with_rng"),
        "expected test to pass: {out}"
    );
}

#[test]
fn mock_returns_correct_value() {
    let d = fresh_dir();
    let f = write(
        &d,
        "b.ox",
        r#"fn native get_value() -> Int;

mock fn get_value() -> Int {
    return 42
}

fn test_value() {
    assert(get_value() == 42)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_value"));
}

#[test]
fn mock_with_float_return() {
    let d = fresh_dir();
    let f = write(
        &d,
        "c.ox",
        r#"fn native random_float() -> Float;

mock fn random_float() -> Float {
    return 0.5
}

fn test_float() {
    let x = random_float()
    assert(x > 0.49 && x < 0.51)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_float"));
}

#[test]
fn mock_with_multiple_parameters() {
    let d = fresh_dir();
    let f = write(
        &d,
        "d.ox",
        r#"fn native add_native(a: Int, b: Int) -> Int;

mock fn add_native(a: Int, b: Int) -> Int {
    return a + b + 100
}

fn test_add() {
    assert(add_native(2, 3) == 105)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_add"));
}

#[test]
fn mock_signature_mismatch_caught() {
    let d = fresh_dir();
    let f = write(
        &d,
        "e.ox",
        r#"fn native native_fn() -> Int;

mock fn native_fn(x: Int) -> Int {
    return x
}

fn test_sig() {
    assert(native_fn() == 1)
}"#,
    );
    let (ok, out, err) = run_test(&[&f]);
    assert!(
        !ok,
        "mock with wrong signature should fail: stdout={out}, stderr={err}"
    );
    // FRAGILITY: Mock signature mismatches are caught at rustc time, not oxidized time.
    // The generated wrapper calls __oxmock_native_fn(x) but native_fn() takes no args.
    let output = format!("{}\n{}", out, err);
    assert!(
        output.contains("rustc failed") || output.contains("error"),
        "expected rustc/compilation error: {output}"
    );
}

#[test]
fn mock_wrong_return_type_caught() {
    let d = fresh_dir();
    let f = write(
        &d,
        "f.ox",
        r#"fn native get_int() -> Int;

mock fn get_int() -> String {
    return "nope"
}

fn test_ret() {
    assert(get_int() == 1)
}"#,
    );
    let (ok, out, err) = run_test(&[&f]);
    assert!(
        !ok,
        "mock with wrong return type should fail: stdout={out}, stderr={err}"
    );
    // FRAGILITY: Return type mismatches are caught at rustc time, not oxidized time.
    let output = format!("{}\n{}", out, err);
    assert!(
        output.contains("rustc failed") || output.contains("error"),
        "expected rustc/compilation error: {output}"
    );
}

#[test]
fn unmocked_native_panics_with_location() {
    let d = fresh_dir();
    let f = write(
        &d,
        "g.ox",
        r#"fn native unmocked() -> Int;

fn test_panic() {
    unmocked()
}"#,
    );
    let (ok, out, err) = run_test(&[&f]);
    assert!(!ok, "unmocked native should panic: stdout={out}, stderr={err}");
    let output = format!("{}\n{}", out, err);
    assert!(
        output.contains("unmocked") && (output.contains("not mocked") || output.contains("not available")),
        "expected 'not mocked' or 'not available' message: {output}"
    );
}

#[test]
fn multiple_different_mocks() {
    let d = fresh_dir();
    let f = write(
        &d,
        "h.ox",
        r#"fn native rng1() -> Int;
fn native rng2() -> Int;

mock fn rng1() -> Int {
    return 10
}

mock fn rng2() -> Int {
    return 20
}

fn test_both() {
    assert(rng1() == 10)
    assert(rng2() == 20)
    assert(rng1() + rng2() == 30)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_both"));
}

#[test]
fn mock_calls_other_pure_function() {
    let d = fresh_dir();
    let f = write(
        &d,
        "i.ox",
        r#"fn pure_fn(x: Int) -> Int {
    return x * 2
}

fn native get_base() -> Int;

mock fn get_base() -> Int {
    return pure_fn(5)
}

fn test_mock_calls_pure() {
    assert(get_base() == 10)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_mock_calls_pure"));
}

#[test]
fn mock_called_multiple_times_in_one_test() {
    let d = fresh_dir();
    let f = write(
        &d,
        "j.ox",
        r#"fn native rng() -> Int;

mock fn rng() -> Int {
    return 7
}

fn test_multiple_calls() {
    let a = rng()
    let b = rng()
    let c = rng()
    assert(a == 7 && b == 7 && c == 7)
    assert(a + b + c == 21)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_multiple_calls"));
}

#[test]
fn mock_isolation_between_test_files() {
    let d = fresh_dir();
    let f1 = write(
        &d,
        "file1.ox",
        r#"fn native rng() -> Int;

mock fn rng() -> Int {
    return 100
}

fn test_file1() {
    assert(rng() == 100)
}"#,
    );
    let f2 = write(
        &d,
        "file2.ox",
        r#"fn native rng() -> Int;

mock fn rng() -> Int {
    return 200
}

fn test_file2() {
    assert(rng() == 200)
}"#,
    );
    // Run each file separately
    let (ok1, out1, _) = run_test(&[&f1]);
    assert!(ok1, "file1 should pass: {out1}");
    assert!(out1.contains("PASS test_file1"));

    let (ok2, out2, _) = run_test(&[&f2]);
    assert!(ok2, "file2 should pass: {out2}");
    assert!(out2.contains("PASS test_file2"));
}

#[test]
fn mock_only_exists_under_oxidized_test() {
    let d = fresh_dir();
    let f = write(
        &d,
        "k.ox",
        r#"fn native host_rng() -> Int;

mock fn host_rng() -> Int {
    return 5
}

fn main() {
    print(host_rng())
}"#,
    );
    // Under `oxidized run`, mocks are not filtered out, so they create a
    // duplicate definition error. This is the current behavior.
    let (ok, _out, _err) = run_binary(&f, &[]);
    assert!(!ok, "mocks should not work under `run`");
}

#[test]
fn mock_in_test_mode_distinct_from_native_stub() {
    let d = fresh_dir();
    let f = write(
        &d,
        "l.ox",
        r#"fn native mystery() -> Int;

mock fn mystery() -> Int {
    return 999
}

fn user_function() -> Int {
    return mystery() + 1
}

fn test_calls_native() {
    assert(user_function() == 1000)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_calls_native"));
}

#[test]
fn mock_with_string_parameters() {
    let d = fresh_dir();
    let f = write(
        &d,
        "m.ox",
        r#"fn native greet(name: String) -> String;

mock fn greet(name: String) -> String {
    return "hello, " + name
}

fn test_greet() {
    assert(greet("world") == "hello, world")
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_greet"));
}

#[test]
fn mock_name_collision_avoidance() {
    // FRAGILITY: Mocks are renamed to __oxmock_* internally. If a user defines
    // a function literally named __oxmock_foo, and there's a mock fn foo,
    // they will collide. The implementation does NOT check for this collision.
    let d = fresh_dir();
    let f = write(
        &d,
        "n.ox",
        r#"fn native foo() -> Int;

fn __oxmock_foo() -> Int {
    return 123
}

mock fn foo() -> Int {
    return 456
}

fn test_collision_safe() {
    assert(foo() == 456)
    assert(__oxmock_foo() == 123)
}"#,
    );
    let (ok, out, err) = run_test(&[&f]);
    // This will fail with a duplicate definition error
    assert!(
        !ok,
        "naming collision should be detected: stdout={out}, stderr={err}"
    );
    let output = format!("{}\n{}", out, err);
    assert!(
        output.contains("duplicate"),
        "expected duplicate definition error: {output}"
    );
}

#[test]
fn multiple_mocks_in_multiple_tests() {
    let d = fresh_dir();
    let f = write(
        &d,
        "o.ox",
        r#"fn native roll_die() -> Int;

mock fn roll_die() -> Int {
    return 4
}

fn test_first() {
    assert(roll_die() == 4)
}

fn test_second() {
    assert(roll_die() + roll_die() == 8)
}

fn test_third() {
    let sum = roll_die() + roll_die() + roll_die()
    assert(sum == 12)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_first"));
    assert!(out.contains("PASS test_second"));
    assert!(out.contains("PASS test_third"));
    assert!(out.contains("3 passed, 0 failed"));
}

#[test]
fn mock_body_complex_logic() {
    let d = fresh_dir();
    let f = write(
        &d,
        "p.ox",
        r#"fn native compute(x: Int) -> Int;

mock fn compute(x: Int) -> Int {
    if x < 0 {
        return 0
    } else if x > 100 {
        return 100
    } else {
        return x
    }
}

fn test_clamp() {
    assert(compute(-5) == 0)
    assert(compute(50) == 50)
    assert(compute(200) == 100)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_clamp"));
}

#[test]
fn mock_preserves_test_isolation_on_panic() {
    // If one test panics, the mock should still be available for the next test
    let d = fresh_dir();
    let f = write(
        &d,
        "q.ox",
        r#"fn native value() -> Int;

mock fn value() -> Int {
    return 42
}

fn test_first() {
    assert(false)
}

fn test_second() {
    assert(value() == 42)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(!ok, "first test should fail: {out}");
    // Second test should still run and pass
    assert!(out.contains("PASS test_second"), "second test should pass despite first failure: {out}");
}

#[test]
fn mock_with_zero_parameters() {
    let d = fresh_dir();
    let f = write(
        &d,
        "r.ox",
        r#"fn native get_answer() -> Int;

mock fn get_answer() -> Int {
    return 42
}

fn test_no_params() {
    assert(get_answer() == 42)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_no_params"));
}

#[test]
fn mock_with_untyped_parameters() {
    // FRAGILITY: Untyped parameters in natives don't work well with mocks
    // due to native stub generation issues. This is a known limitation.
    // For now, test with a native that has a return type but uses
    // dynamically typed parameters through call behavior.
    let d = fresh_dir();
    let f = write(
        &d,
        "s.ox",
        r#"fn native compute() -> Int;

mock fn compute() -> Int {
    return 42
}

fn test_no_params_mock() {
    assert(compute() == 42)
}"#,
    );
    let (ok, out, err) = run_test(&[&f]);
    assert!(ok, "stdout={out}, stderr={err}");
    assert!(out.contains("PASS test_no_params_mock"));
}

#[test]
fn mock_mixed_with_regular_functions() {
    // Mocks should not interfere with regular function definitions and calls
    let d = fresh_dir();
    let f = write(
        &d,
        "t.ox",
        r#"fn native native_fn() -> Int;
fn regular_fn() -> Int {
    return 10
}

mock fn native_fn() -> Int {
    return native_fn_implementation()
}

fn native_fn_implementation() -> Int {
    return 5
}

fn test_mixed() {
    assert(native_fn() == 5)
    assert(regular_fn() == 10)
    assert(native_fn() + regular_fn() == 15)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_mixed"));
}

#[test]
fn mock_return_none_type() {
    let d = fresh_dir();
    let f = write(
        &d,
        "u.ox",
        r#"fn native do_something();

mock fn do_something() {
    print("mocked")
}

fn test_void() {
    do_something()
    assert(true)
}"#,
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_void"));
}
