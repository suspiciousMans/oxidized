// oxidized/tests/test_runner_natives_tests.rs — `oxidized test` on programs that declare
// host-provided `fn native` functions (like the dungeon_oxide game rules).
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn run_tests(files: &[(&str, &str)], entry: &str) -> (bool, String) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join("ox_native_tests").join(format!("{}_{n}", std::process::id()));
    fs::create_dir_all(dir.join("tests")).unwrap();
    for (name, src) in files {
        fs::write(dir.join(name), src).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("test").arg(dir.join(entry)).output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text.replace("\r\n", "\n"))
}

const RULES: &str = "fn native host_depth() -> Int;\nfn native host_damage(amount: Float);\nfn native host_name() -> String;\nfn native host_alive(i: Int) -> Bool;\nfn clamp(v: Int, lo: Int, hi: Int) -> Int {\n    if v < lo {\n        return lo\n    }\n    if v > hi {\n        return hi\n    }\n    return v\n}\nfn danger() -> Int {\n    return host_depth() * 2\n}\n";

#[test]
fn pure_functions_of_a_native_declaring_file_can_be_tested() {
    let (ok, out) = run_tests(
        &[
            ("rules.ox", RULES),
            ("tests/t.ox", "import \"../rules.ox\"\nfn test_clamp_low() {\n    assert_eq(clamp(-5, 0, 10), 0)\n}\nfn test_clamp_high() {\n    assert_eq(clamp(50, 0, 10), 10)\n}\nfn test_clamp_inside() {\n    assert_eq(clamp(7, 0, 10), 7)\n}\n"),
        ],
        "tests/t.ox",
    );
    assert!(ok, "{out}");
    assert!(out.contains("3 passed, 0 failed"), "{out}");
}

#[test]
fn a_test_that_reaches_a_host_function_fails_loudly_and_others_still_run() {
    let (ok, out) = run_tests(
        &[
            ("rules.ox", RULES),
            ("tests/t.ox", "import \"../rules.ox\"\nfn test_needs_the_host() {\n    assert_eq(danger(), 0)\n}\nfn test_pure() {\n    assert_eq(clamp(3, 0, 10), 3)\n}\n"),
        ],
        "tests/t.ox",
    );
    assert!(!ok, "{out}");
    assert!(out.contains("PASS test_pure"), "{out}");
    assert!(out.contains("FAIL test_needs_the_host") && out.contains("host_depth"), "the failure must name the native: {out}");
    assert!(out.contains("1 passed, 1 failed"), "{out}");
}

#[test]
fn every_native_return_type_gets_a_stand_in_that_compiles() {
    // Unit, Int, Float, Bool and String returns, plus multi-argument natives, all declared
    // but never called: the program only has to compile.
    let (ok, out) = run_tests(
        &[("tests/t.ox", "fn native a() -> Int;\nfn native b(x: Float, y: Float) -> Float;\nfn native c(s: String) -> String;\nfn native d(i: Int) -> Bool;\nfn native e(x: Float);\nfn test_ok() {\n    assert(true)\n}\n")],
        "tests/t.ox",
    );
    assert!(ok, "{out}");
    assert!(out.contains("1 passed, 0 failed"), "{out}");
}
