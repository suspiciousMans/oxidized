// Regression tests: ordering values of different kinds, assigning into a
// tuple by index, and what `args()[0]` is under `oxidized run`.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn src_file(src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("ox_cmp_tuple_args_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_cta.ox", std::process::id()));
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

fn panics_with(src: &str, fragment: &str) {
    let (ok, _, err) = ox("run", src);
    assert!(!ok, "expected a runtime error containing {fragment:?}");
    assert!(err.contains(fragment), "error was: {}", err.chars().take(800).collect::<String>());
}

const DYN: &str = "fn i() { return 1 }\nfn s() { return \"x\" }\nfn n() { return None }\n";

#[test]
fn ordering_values_of_different_kinds_is_a_runtime_type_error() {
    panics_with(&format!("{DYN}fn main() {{\n    print(i() < s())\n}}\n"), "cannot order Int and String");
    panics_with(&format!("{DYN}fn main() {{\n    print(n() >= i())\n}}\n"), "cannot order None and Int");
    panics_with(&format!("{DYN}fn main() {{\n    print([i()] < [s()])\n}}\n"), "cannot order Int and String");
    panics_with(
        "struct A { v: Int }\nstruct B { v: Int }\nfn a() { return A(v: 1) }\nfn b() { return B(v: 1) }\n\
         fn main() {\n    print(a() < b())\n}\n",
        "cannot order A and B",
    );
}

#[test]
fn ordering_values_of_different_kinds_is_a_compile_error_when_visible() {
    rejected_with("fn main() {\n    print(1 < \"x\")\n}\n", "cannot order an Int against a String");
    rejected_with("fn main() {\n    print(true < 1)\n}\n", "cannot order a Bool against an Int");
    rejected_with("fn main() {\n    let a = 1\n    print(a < None)\n}\n", "`None` has no order");
    rejected_with(
        "struct A { v: Int }\nstruct B { v: Int }\nfn main() {\n    print(A(v: 1) < B(v: 1))\n}\n",
        "cannot order struct `A` against struct `B`",
    );
    rejected_with("struct A { v: Int }\nfn main() {\n    let a = A(v: 1)\n    print(a < 3)\n}\n", "against an Int");
}

#[test]
fn same_kind_ordering_and_cross_kind_equality_still_work() {
    runs_with(
        &format!(
            "{DYN}struct A {{ v: Int }}\nfn main() {{\n    \
             print(1 < 1.5, 2.0 >= 2, \"a\" < \"b\", [1, 2] < [1, 3], (1, \"b\") < (1, \"c\"), A(v: 1) < A(v: 2))\n    \
             print(i() == s(), i() != s(), n() == None)\n    \
             print(sort([[2, 1], [1, 5], [1, 2]]), sort([(2, \"a\"), (1, \"b\")]))\n}}\n"
        ),
        "true true true true true true\nfalse true true\n[[1, 2], [1, 5], [2, 1]] [(1, b), (2, a)]\n",
    );
}

#[test]
fn assigning_into_a_known_tuple_is_a_compile_error() {
    rejected_with("fn main() {\n    let t = (1, 2)\n    t[0] = 5\n}\n", "a tuple can't be assigned into");
    rejected_with(
        "fn f() -> (Int, Int) { return (1, 2) }\nfn main() {\n    let t: (Int, Int) = f()\n    t[1] = 0\n}\n",
        "a tuple can't be assigned into",
    );
}

#[test]
fn tuple_tracking_follows_rebinding() {
    runs_with(
        "fn main() {\n    let t = (1, 2)\n    t = [1, 2]\n    t[0] = 5\n    let u = (1, 2)\n    u = (9, u.1)\n    \
         let xs = [(1, 2)]\n    xs[0] = (3, 4)\n    print(t, u, xs)\n}\n",
        "[5, 2] (9, 2) [(3, 4)]\n",
    );
}

#[test]
fn args_starts_with_the_ox_file_under_run() {
    let path = src_file("fn main() {\n    let a = args()\n    print(a[0])\n    print(a[1])\n}\n");
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&path).arg("x").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("{}\nx\n", path.display()));
}
