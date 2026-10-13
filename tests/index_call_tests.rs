// Calling a function value read out of a list or map: `ops[i](x)`.
// Before the fix the parser silently dropped the argument list, so the
// program ran but computed the wrong thing (or failed to compile).
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn run_src(src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join("ox_index_call_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_index_call.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&path).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn call_function_stored_in_list_passes_the_argument() {
    let (ok, out, err) = run_src(
        "fn double(x) { return x * 2 }\n\
         fn inc(x) { return x + 1 }\n\
         fn main() {\n    let ops = [double, inc]\n    print(ops[0](5))\n    print(ops[1](5))\n}\n",
    );
    assert!(ok, "stderr: {err}");
    assert_eq!(out.trim(), "10\n6");
}

#[test]
fn call_in_a_loop_threads_state_through_a_list_of_functions() {
    let (ok, out, err) = run_src(
        "struct Pt { v: Int }\n\
         fn bump(p) { return Pt(v: p.v + 1) }\n\
         fn run_ops(c, ops) {\n    let i = 0\n    let out = c\n    while i < len(ops) {\n        out = ops[i](out)\n        i = i + 1\n    }\n    return out\n}\n\
         fn main() {\n    let r = run_ops(Pt(v: 1), [bump, bump, bump])\n    print(r.v)\n}\n",
    );
    assert!(ok, "stderr: {err}");
    assert_eq!(out.trim(), "4");
}
