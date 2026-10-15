// Regression tests for the third October 2026 bug hunt.
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn src_file(src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("ox_hunt3_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_hunt3.ox", std::process::id()));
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

fn with_stdin(args: &[&str], input: &str) -> (bool, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    // Reading to the end would hang forever on a process that never exits;
    // poll with a deadline instead.
    let start = std::time::Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed() > std::time::Duration::from_secs(120) {
            child.kill().unwrap();
            panic!("`oxidized {}` did not exit after its input closed", args.join(" "));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn option_none_and_the_none_literal_are_one_value() {
    runs_with(
        "fn f(x) { if x { return 1 } }\n\
         fn main() {\n    print(Option::None() == None, map_has({None: 1}, Option::None()))\n    \
         print(match f(false) { None() => \"none\", v => \"v\" })\n    \
         print(match None { Some(v) => v, None() => 0 }, match Option::Some(4) { Some(v) => v, None() => 0 })\n}\n",
        "true true\nnone\n0 4\n",
    );
}

#[test]
fn modulo_on_a_struct_is_a_compile_error() {
    rejected_with("struct V { x: Int }\nfn main() {\n    let v = V(x: 1)\n    print(v % 2)\n}\n", "isn't overloadable");
    rejected_with("struct V { x: Int }\nfn main() {\n    let v = V(x: 1)\n    print(2 % v)\n}\n", "isn't overloadable");
}

#[test]
fn an_int_widens_to_a_float_annotated_let() {
    runs_with("fn main() {\n    let f: Float = 3\n    let g: Float = 2 * 3\n    print(f, g + 0.5)\n}\n", "3.0 6.5\n");
    rejected_with("fn main() {\n    let b: Bool = 1\n}\n", "mismatch");
}

#[test]
fn assigning_into_a_string_by_index_is_a_compile_error() {
    rejected_with("fn main() {\n    let s = \"ab\"\n    s[0] = \"z\"\n}\n", "String can't be assigned into");
    rejected_with("fn main() {\n    let s: String = \"ab\"\n    s[0] = \"z\"\n}\n", "String can't be assigned into");
}

#[test]
fn reassigned_variables_compile_without_rustc_warnings() {
    let (ok, out, err) = ox("run", "fn main() {\n    let x = 2\n    x = 10\n    print(x)\n}\n");
    assert!(ok && out == "10\n", "out={out} err={err}");
    assert!(!err.contains("warning"), "rustc warned: {err}");
}

#[test]
fn a_mistyped_command_is_reported_as_one() {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).args(["chek", "a.ox"]).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown command `chek`"));
}

#[test]
fn repl_runs_statements_and_keeps_assignments() {
    let (ok, out, err) = with_stdin(
        &["repl"],
        "let x = 2\nprint(\"hi\", x)\nx = 10\nx * 2\nlet xs = [1, 2]\nxs[9] = 1\nxs[0] += 5\nxs\nprint(nope)\n",
    );
    assert!(ok, "{err}");
    assert_eq!(out, "hi 2\n20\n[6, 2]\n");
    assert!(err.contains("undefined variable `nope`") && !err.contains("__repl_result"), "{err}");
}

#[test]
fn lsp_exits_when_its_input_closes() {
    let (ok, _, err) = with_stdin(&["lsp"], "");
    assert!(ok, "{err}");
}
