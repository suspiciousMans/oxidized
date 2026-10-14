// Regression tests for the second October 2026 bug hunt:
// 1. calling a method call's result (`s.mk()(4)`) or a parenthesized callee
//    (`(f)(1)`) failed to parse;
// 2. a `(` starting a new line was read as calling the previous line's call
//    or index result, so `print(x)` then `(fn() { ... })()` reached rustc;
// 3. the callee of a non-name call was never checked, so `nope(1)(2)` and
//    calling an `Int` or a no-value result reached rustc or panicked;
// 4. a function whose only `return`s sit in `match` arm blocks was treated
//    as returning nothing, so using its result was rejected;
// 5. `for c in "ab"` passed the checker and panicked at run time.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn ox(cmd: &str, src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join("ox_callee_forms_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_callee.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(cmd).arg(&path).output().unwrap();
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

#[test]
fn method_call_result_can_be_called() {
    runs_with(
        "struct S { f: Int }\n\
         impl S { fn mk(self) { return fn(x) { return x + self.f } } }\n\
         fn main() {\n    let s = S(f: 3)\n    print(s.mk()(4))\n}\n",
        "7\n",
    );
}

#[test]
fn parenthesized_callees_can_be_called() {
    runs_with(
        "fn inc(x) { return x + 1 }\n\
         fn main() {\n    let f = fn(x) { return x * 2 }\n    let m = {\"g\": fn(x) { return x - 1 }}\n    \
         print((inc)(1), (f)(4), (m.g)(10))\n}\n",
        "2 8 9\n",
    );
}

#[test]
fn paren_on_a_new_line_starts_a_new_statement() {
    runs_with(
        "fn main() {\n    let xs = [1]\n    print(xs[0])\n    (fn() { print(2) })()\n    \
         let a = xs[0]\n    (fn() { print(a + 2) })()\n}\n",
        "1\n2\n3\n",
    );
}

#[test]
fn call_arguments_may_still_span_lines() {
    runs_with(
        "fn mk(a) { return fn(b, c) { return a + b + c } }\n\
         fn main() {\n    print(mk(1)(\n        2,\n        3\n    ))\n}\n",
        "6\n",
    );
}

#[test]
fn inner_call_of_a_call_chain_is_checked() {
    rejected_with("fn main() {\n    print(nope(1)(2))\n}\n", "nope");
    rejected_with(
        "fn mk(a) { return fn(b) { return a + b } }\nfn main() {\n    print(mk(1, 2)(3))\n}\n",
        "argument",
    );
}

#[test]
fn calling_a_known_non_function_is_rejected() {
    rejected_with("fn mk(a: Int) -> Int { return a }\nfn main() {\n    print(mk(1)(2))\n}\n", "not a function");
    rejected_with("fn main() {\n    let a = 1\n    print((a + 1)(2))\n}\n", "not a function");
    rejected_with("fn main() {\n    print(1)(2)\n}\n", "no value");
}

#[test]
fn returns_inside_match_arm_blocks_give_the_function_a_value() {
    runs_with(
        "fn f(x) { match x { 0 => { return \"zero\" }, _ => { let y = x * 2\n return \"d{y}\" } } }\n\
         fn g(x) { match x { 0 => { if true { return \"a\" } }, _ => {} } }\n\
         fn main() {\n    let n: String = f(4)\n    print(f(0), n, g(0), g(1))\n}\n",
        "zero d8 a None\n",
    );
}

#[test]
fn looping_over_a_known_string_is_rejected() {
    rejected_with("fn main() {\n    for c in \"ab\" { print(c) }\n}\n", "chars(s)");
    runs_with("fn main() {\n    for c in chars(\"ab\") { print(c) }\n}\n", "a\nb\n");
}
