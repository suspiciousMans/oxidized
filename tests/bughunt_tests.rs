// Regression tests for bugs found while bug-hunting. Each asserts real output.
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

fn go(sub: &str, src: &str) -> (bool, String, String) {
    let d = std::env::temp_dir().join("ox_bughunt_tests");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("b_{}_{}.ox", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::write(&p, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(sub).arg(&p).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn run_ok(src: &str) -> String {
    let (ok, out, err) = go("run", src);
    assert!(ok, "program failed:\n{err}\n--- program ---\n{src}");
    out
}

// ---- a variable shadows a top-level function of the same name

#[test]
fn a_parameter_named_like_a_function_is_called_as_the_parameter() {
    // Used to emit a direct call to the top-level `max` with the wrong arity.
    let src = "fn max(a: Int, b: Int) -> Int { if a > b { return a } return b }\nfn apply(max, x) { return max(x) }\nfn main() {\n  print(apply(fn(v) { return v + 1 }, 3))\n  print(max(2, 9))\n}\n";
    assert_eq!(run_ok(src), "4\n9");
}

#[test]
fn a_local_closure_shadows_a_function_of_the_same_name() {
    let src = "fn f(x: Int) -> Int { return x }\nfn main() {\n  let f = fn(a) { return a + \"!\" }\n  print(f(\"hi\"))\n}\n";
    assert_eq!(run_ok(src), "hi!");
}

#[test]
fn the_type_pass_does_not_apply_a_shadowed_signature() {
    for src in [
        "fn f(x: Int) -> Int { return x }\nfn main() {\n  let f = fn(a) { return a }\n  let s: String = f(\"hello\")\n  print(s)\n}\n",
        "fn f(x: Int) -> Int { return x }\nfn g(f) { return f(\"hello\") }\nfn main() { print(g(fn(a) { return a })) }\n",
    ] {
        let (ok, _, err) = go("check", src);
        assert!(ok, "valid program rejected:\n{err}\n{src}");
    }
}

// ---- Option support in the unwrap family

#[test]
fn unwrap_family_accepts_option() {
    let src = "fn pick(flag: Bool) -> Option<Int> {\n  if flag { return Some(1) }\n  return Option::None()\n}\nfn main() {\n  print(unwrap(pick(true)))\n  print(unwrap_or(pick(true), 7))\n  print(unwrap_or(pick(false), 7))\n  print(unwrap_or_else(pick(false), fn(e) { return 11 }))\n  print(unwrap_or_else(pick(true), fn(e) { return 11 }))\n}\n";
    assert_eq!(run_ok(src), "1\n1\n7\n11\n1");
}

#[test]
fn the_none_literal_works_with_unwrap_or() {
    let src = "fn main() {\n  let x = None\n  print(unwrap_or(x, 5))\n}\n";
    assert_eq!(run_ok(src), "5");
}

#[test]
fn is_some_and_is_none() {
    let src = "fn main() {\n  print(is_some(Some(1)))\n  print(is_none(Some(1)))\n  print(is_some(Option::None()))\n  print(is_none(Option::None()))\n  print(is_none(None))\n  print(is_some(None))\n}\n";
    assert_eq!(run_ok(src), "true\nfalse\nfalse\ntrue\ntrue\nfalse");
}

#[test]
fn unwrap_of_none_panics_with_a_clear_message() {
    let (ok, _, err) = go("run", "fn main() { print(unwrap(Option::None())) }\n");
    assert!(!ok);
    assert!(err.contains("called unwrap() on a None"), "{err}");
}

#[test]
fn unwrap_of_err_still_reports_the_error() {
    let (ok, _, err) = go("run", "fn main() { print(unwrap(Err(\"boom\"))) }\n");
    assert!(!ok);
    assert!(err.contains("called unwrap() on an Err: boom"), "{err}");
}

#[test]
fn unwrap_rejects_non_wrapped_values() {
    let (ok, _, err) = go("run", "fn main() { print(unwrap(5)) }\n");
    assert!(!ok);
    assert!(err.contains("expects a Result or Option"), "{err}");
}

// ---- scaling and robustness: these used to crash, hang, or take minutes

/// Runs `oxidized <sub> <file>` and kills it after `secs`; returns (exit code, stderr, timed_out).
fn go_limited(sub: &str, src: &str, secs: u64) -> (Option<i32>, String, bool) {
    let d = std::env::temp_dir().join("ox_bughunt_tests");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("L_{}_{}.ox", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::write(&p, src).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg(sub)
        .arg(&p)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut err = String::new();
            if let Some(mut e) = child.stderr.take() {
                use std::io::Read;
                let _ = e.read_to_string(&mut err);
            }
            return (status.code(), err, false);
        }
        if start.elapsed().as_secs() >= secs {
            let _ = child.kill();
            return (None, String::new(), true);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn nested_calls_check_in_linear_time() {
    // The type pass used to walk every argument twice per level: 2^depth work.
    let d = 80;
    let src = format!("fn f(x: Int) -> Int {{ return x }}\nfn main() {{ print({}1{}) }}\n", "f(".repeat(d), ")".repeat(d));
    let (code, err, timed_out) = go_limited("check", &src, 30);
    assert!(!timed_out, "check of {d} nested calls did not finish in 30s (exponential again?)");
    assert_eq!(code, Some(0), "{err}");
}

#[test]
fn a_large_file_checks_in_linear_time() {
    // typecheck used to deep-clone every global table per function: 56k lines took 90s.
    let mut src = String::new();
    for i in 0..6000 {
        src.push_str(&format!("fn f{i}(a: Int, b: Int) -> Int {{\n    let x = a + b * {i}\n    if x > 10 {{\n        return x - 1\n    }}\n    return x + 1\n}}\n"));
    }
    src.push_str("fn main() { print(f0(1, 2)) }\n");
    let (code, err, timed_out) = go_limited("check", &src, 30);
    assert!(!timed_out, "checking 6000 functions did not finish in 30s (quadratic again?)");
    assert_eq!(code, Some(0), "{err}");
}

#[test]
fn lexing_a_large_file_is_linear_and_fmt_is_fast() {
    let mut src = String::new();
    for i in 0..6000 {
        src.push_str(&format!("fn g{i}(a: Int) -> Int {{\n    return a + {i}\n}}\n"));
    }
    let (code, err, timed_out) = go_limited("fmt", &src, 30);
    assert!(!timed_out, "fmt of a 18k-line file did not finish in 30s (lexer quadratic again?)");
    assert_eq!(code, Some(0), "{err}");
}

#[test]
fn deep_but_reasonable_nesting_does_not_crash() {
    // These overflowed the 1 MB main-thread stack (native crash, exit 0xC00000FD).
    let parens = format!("fn main() {{ print({}1{}) }}\n", "(".repeat(3000), ")".repeat(3000));
    let (code, err, to) = go_limited("check", &parens, 60);
    assert!(!to);
    assert_eq!(code, Some(0), "3000 nested parens: {err}");
    let sum = format!("fn main() {{ print({}) }}\n", vec!["1"; 3000].join(" + "));
    let (code, err, to) = go_limited("check", &sum, 60);
    assert!(!to);
    assert_eq!(code, Some(0), "3000-term sum: {err}");
}

#[test]
fn absurd_nesting_is_a_clean_error_not_a_crash() {
    let parens = format!("fn main() {{ print({}1{}) }}\n", "(".repeat(20000), ")".repeat(20000));
    let (code, err, to) = go_limited("check", &parens, 120);
    assert!(!to);
    assert_eq!(code, Some(1), "expected a normal error exit, got {code:?}: {err}");
    assert!(err.contains("nested too deeply"), "{err}");
    let blocks = format!("fn main() {{\n{}print(1)\n{}}}\n", "if true {\n".repeat(6000), "}\n".repeat(6000));
    let (code, err, to) = go_limited("check", &blocks, 120);
    assert!(!to);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("nested too deeply"), "{err}");
}

#[test]
fn error_positions_survive_the_incremental_lexer() {
    // Tabs, CRLF, multi-byte characters and many lines before the error.
    let mut src = String::new();
    for i in 0..200 {
        src.push_str(&format!("# a comment \u{e9}\u{4e16}\r\nfn ok{i}() {{ return 1 }}\r\n"));
    }
    src.push_str("fn main() {\r\n\tlet x: Int = \"s\"\r\n}\r\n");
    let (ok, _, err) = go("check", &src);
    assert!(!ok);
    // 200 * 2 lines, then `fn main() {` is line 401, the bad `let` is line 402, col 2 (after the tab).
    assert!(err.contains("at line 402, col 2"), "{err}");
}
