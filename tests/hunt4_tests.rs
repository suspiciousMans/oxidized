// Regression tests for the fourth October 2026 bug hunt: a stale static
// struct type after rebinding, enum ordering, `--help`, and tuples returned
// from functions declared to return one.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn src_file(src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("ox_hunt4_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_hunt4.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    path
}

fn ox(cmd: &str, src: &str) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(cmd).arg(src_file(src)).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn runs_with(src: &str, want: &str) {
    let (ok, out, err) = ox("run", src);
    assert!(ok, "stderr: {}", err.chars().take(800).collect::<String>());
    assert_eq!(out, want);
}

fn rejected_with(src: &str, fragment: &str) {
    let (ok, _, err) = ox("check", src);
    assert!(!ok, "expected a compile error containing {fragment:?}");
    assert!(err.contains(fragment), "error was: {}", err.chars().take(800).collect::<String>());
}

const PQ: &str = "struct P { x: Int }\nstruct Q { y: Int }\n\
    impl P { fn get(self) -> Int { return self.x }\n fn inc(self) -> P { return P(x: self.x + 1) } }\n\
    impl Q { fn get(self) -> Int { return 100 + self.y } }\n";

#[test]
fn rebinding_a_struct_variable_forgets_its_static_type() {
    // `p.get()` used to call `P_get` directly on the Int / List.
    let (ok, _, err) = ox("run", &format!("{PQ}fn main() {{\n    let p = P(x: 1)\n    let p = 5\n    print(p.get())\n}}\n"));
    assert!(!ok && err.contains("cannot call method `get` on Int(5)"), "{err}");
    let (ok, _, err) = ox("run", &format!("{PQ}fn main() {{\n    let p = P(x: 1)\n    p = [1]\n    print(p.get())\n}}\n"));
    assert!(!ok && err.contains("cannot call method `get` on List"), "{err}");
}

#[test]
fn a_struct_assigned_in_one_branch_dispatches_on_the_value() {
    runs_with(
        &format!(
            "{PQ}fn main() {{\n    let p = P(x: 1)\n    if false {{ p = Q(y: 2) }}\n    print(p.get())\n    \
             if true {{ p = Q(y: 2) }}\n    print(p.get())\n    let r = P(x: 1)\n    if true {{ let r = Q(y: 3) }}\n    print(r.get())\n}}\n"
        ),
        "1\n102\n103\n",
    );
    runs_with(
        &format!("{PQ}fn main() {{\n    let p = P(x: 1)\n    p = p.inc()\n    let p = p.inc()\n    let b = p.inc()\n    print(p.get(), b.get())\n}}\n"),
        "3 4\n",
    );
}

#[test]
fn calling_a_method_on_a_known_primitive_is_a_compile_error() {
    rejected_with(&format!("{PQ}fn main() {{\n    let x = 5\n    print(x.get())\n}}\n"), "cannot call method `get` on an Int");
    rejected_with(&format!("{PQ}fn main() {{\n    print(\"abc\".get())\n}}\n"), "cannot call method `get` on a String");
}

#[test]
fn enum_values_order_by_declaration() {
    runs_with(
        "enum C { Red(), Green(), Blue() }\nenum N { Zed(Int), Alpha(Int) }\n\
         fn main() {\n    print(C::Red() < C::Green(), C::Green() < C::Blue(), N::Zed(9) < N::Alpha(0), N::Zed(1) < N::Zed(2))\n    \
         print(sort([C::Blue(), C::Red(), C::Green()]), sort([Err(\"x\"), Ok(2), Ok(1)]))\n    \
         enum L { B(), A() }\n    print(L::B() < L::A())\n}\n",
        "true true true true\n[Red, Green, Blue] [Ok(1), Ok(2), Err(x)]\ntrue\n",
    );
}

#[test]
fn help_prints_usage_and_succeeds() {
    for args in [vec!["--help"], vec!["-h"], vec!["help"], vec!["run", "--help"], vec!["test", "--help"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).args(&args).output().unwrap();
        assert!(out.status.success(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.starts_with("Usage:") && err.contains("oxidized repl"), "{args:?}: {err}");
    }
}

#[test]
fn help_after_the_file_still_reaches_the_program() {
    let path = src_file("fn main() {\n    print(args()[1])\n}\n");
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&path).arg("--help").output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "--help\n");
}

#[test]
fn a_tuple_returned_by_a_declared_function_cant_be_assigned_into() {
    rejected_with(
        "fn f() -> (Int, Int) { return (1, 2) }\nfn main() {\n    let t = f()\n    t[0] = 9\n}\n",
        "a tuple can't be assigned into",
    );
    // No false positives: a branch-local rebinding, or a variable named like the function.
    runs_with(
        "fn f() -> (Int, Int) { return (1, 2) }\nfn main() {\n    let t = [0, 0]\n    if false { let t = f() }\n    t[0] = 9\n    \
         let g = fn() { return [1] }\n    let u = g()\n    u[0] = 5\n    print(t, u)\n}\n",
        "[9, 0] [5]\n",
    );
}
