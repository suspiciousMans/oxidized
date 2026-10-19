// oxidized/tests/test_runner_tests.rs — `oxidized test`, assert_eq / assert_ne,
// exercised through the real binary.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn fresh_dir() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join("ox_test_runner_tests").join(format!("{}_{n}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `oxidized test <args...>` and returns (exit ok, stdout, stderr), line endings normalized.
fn run_test(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("test").args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn write(dir: &std::path::Path, name: &str, src: &str) -> String {
    let p = dir.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, src).unwrap();
    p.display().to_string()
}

#[test]
fn all_passing_exits_zero_and_ignores_main() {
    let d = fresh_dir();
    let f = write(&d, "a.ox", "fn test_one() { assert(1 + 1 == 2) }\nfn test_two() { assert_eq(\"a\", \"a\") }\nfn main() { print(\"MAIN RAN\") }\n");
    let (ok, out, err) = run_test(&[&f]);
    assert!(ok, "{out}\n{err}");
    assert!(out.contains("PASS test_one") && out.contains("PASS test_two"), "{out}");
    assert!(out.contains("2 passed, 0 failed"), "{out}");
    assert!(!out.contains("MAIN RAN"), "main must not run under `test`: {out}");
}

#[test]
fn failures_are_reported_with_reasons_and_exit_nonzero() {
    let d = fresh_dir();
    let f = write(
        &d,
        "b.ox",
        "fn test_eq() { assert_eq(1 + 1, 3) }\nfn test_msg() { assert(false, \"custom words\") }\nfn test_panic() { print(unwrap(parse_int(\"zz\"))) }\nfn test_err() { return Err(\"boom\") }\nfn test_good() { assert(true) }\n",
    );
    let (ok, out, _) = run_test(&[&f]);
    assert!(!ok, "{out}");
    assert!(out.contains("FAIL test_eq") && out.contains("assert_eq failed: left=2, right=3"), "{out}");
    assert!(out.contains("FAIL test_msg") && out.contains("custom words"), "{out}");
    assert!(out.contains("FAIL test_panic") && out.contains("cannot parse"), "{out}");
    assert!(out.contains("FAIL test_err") && out.contains("returned Err: boom"), "{out}");
    assert!(out.contains("PASS test_good"), "one failure must not stop the others: {out}");
    assert!(out.contains("1 passed, 4 failed"), "{out}");
}

#[test]
fn a_returned_ok_passes_and_functions_with_params_are_not_tests() {
    let d = fresh_dir();
    let f = write(&d, "c.ox", "fn test_ok() { return Ok(1) }\nfn test_needs_arg(x) { assert(false) }\nfn helper() { assert(false) }\n");
    let (ok, out, err) = run_test(&[&f]);
    assert!(ok, "{out}\n{err}");
    assert!(out.contains("1 passed, 0 failed") && !out.contains("test_needs_arg"), "{out}");
}

#[test]
fn test_output_is_captured_and_shown_only_for_failures() {
    let d = fresh_dir();
    let f = write(&d, "d.ox", "fn test_quiet() { print(\"noise from a passing test\") }\nfn test_loud() {\n    print(\"context before failing\")\n    assert_eq(1, 2)\n}\n");
    let (_, out, _) = run_test(&[&f]);
    assert!(out.contains("| context before failing"), "{out}");
    assert!(!out.contains("noise from a passing test"), "{out}");
    let (_, out, _) = run_test(&[&f, "--nocapture"]);
    assert!(out.contains("| noise from a passing test"), "{out}");
}

#[test]
fn filter_selects_by_substring() {
    let d = fresh_dir();
    let f = write(&d, "e.ox", "fn test_alpha() { assert(true) }\nfn test_beta() { assert(false) }\nfn test_alpine() { assert(true) }\n");
    let (ok, out, _) = run_test(&[&f, "--filter", "alp"]);
    assert!(ok, "{out}");
    assert!(out.contains("PASS test_alpha") && out.contains("PASS test_alpine") && !out.contains("test_beta"), "{out}");
    assert!(out.contains("2 passed, 0 failed"), "{out}");
}

#[test]
fn exit_inside_a_test_fails_it_and_marks_the_rest_not_run() {
    let d = fresh_dir();
    let f = write(&d, "f.ox", "fn test_a() { assert(true) }\nfn test_b() { exit(3) }\nfn test_c() { assert(true) }\n");
    let (ok, out, _) = run_test(&[&f]);
    assert!(!ok);
    assert!(out.contains("PASS test_a") && out.contains("FAIL test_b") && out.contains("exit code 3"), "{out}");
    assert!(out.contains("FAIL test_c") && out.contains("not run"), "{out}");
}

#[test]
fn directory_mode_finds_test_files_recursively_and_aggregates() {
    let d = fresh_dir();
    write(&d, "test_one.ox", "fn test_x() { assert(true) }\n");
    write(&d, "sub/two_test.ox", "fn test_y() { assert(true) }\nfn test_z() { assert(false) }\n");
    write(&d, "sub/not_a_test_file.ox", "fn test_never() { assert(false) }\n");
    let (ok, out, _) = run_test(&[&d.display().to_string()]);
    assert!(!ok, "{out}");
    assert!(out.contains("PASS test_x") && out.contains("PASS test_y") && out.contains("FAIL test_z"), "{out}");
    assert!(!out.contains("test_never"), "{out}");
    assert!(out.contains("2 passed, 1 failed"), "{out}");
}

#[test]
fn imports_are_resolved_relative_to_the_test_file() {
    let d = fresh_dir();
    write(&d, "lib.ox", "fn double(x) { return x * 2 }\n");
    let f = write(&d, "test_lib.ox", "import \"lib.ox\"\nfn test_double() { assert_eq(double(21), 42) }\n");
    let (ok, out, err) = run_test(&[&f]);
    assert!(ok, "{out}\n{err}");
    assert!(out.contains("PASS test_double"), "{out}");
}

#[test]
fn compile_errors_fail_the_run_with_a_located_message() {
    let d = fresh_dir();
    let f = write(&d, "g.ox", "fn test_bad() {\n    let x: Int = \"s\"\n}\n");
    let (ok, _, err) = run_test(&[&f]);
    assert!(!ok);
    assert!(err.contains("type mismatch") && err.contains("line 2"), "{err}");
}

#[test]
fn assert_eq_shows_the_types_when_the_text_matches() {
    let d = fresh_dir();
    let f = write(&d, "h.ox", "fn test_t() { assert_eq(1, \"1\") }\n");
    let (_, out, _) = run_test(&[&f]);
    // Same text, different kinds: the failure names each kind.
    assert!(out.contains("left=1 (Int), right=1 (String)"), "{out}");
}

#[test]
fn run_is_unaffected_by_test_functions() {
    let d = fresh_dir();
    let f = write(&d, "i.ox", "fn test_never_runs_here() { print(\"WRONG\") }\nfn main() { print(\"only main\") }\n");
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&f).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success());
    assert_eq!(text.trim_end(), "only main");
}
