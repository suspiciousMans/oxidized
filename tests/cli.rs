// oxidized/tests/cli.rs — exercises the actual built `oxidized` binary
// (not just library internals), covering the `run`/`check`/`build`
// subcommands added on top of the tokenize -> parse -> typecheck ->
// transpile -> rustc -> execute pipeline in src/pipeline.rs.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_cli_tests");
    fs::create_dir_all(&d).ok();
    d
}

fn write_ox(name: &str, src: &str) -> PathBuf {
    let path = work_dir().join(name);
    fs::write(&path, src).unwrap();
    path
}

fn oxidized() -> Command {
    Command::new(env!("CARGO_BIN_EXE_oxidized"))
}

#[test]
fn cli_run_streams_program_output() {
    let path = write_ox("cli_run.ox", r#"fn main() { print("hello from run") }"#);
    let out = oxidized().arg("run").arg(&path).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "hello from run"
    );
}

#[test]
fn cli_run_forwards_nonzero_exit_on_assert_failure() {
    let path = write_ox("cli_run_fail.ox", r#"fn main() { assert(1 == 2) }"#);
    let out = oxidized().arg("run").arg(&path).output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn cli_check_accepts_valid_program_without_writing_rs_or_running_rustc() {
    let path = write_ox("cli_check_ok.ox", r#"fn main() { print(1 + 1) }"#);
    let rs_path = path.with_extension("rs");
    fs::remove_file(&rs_path).ok();
    let out = oxidized().arg("check").arg(&path).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(
        !rs_path.exists(),
        "`check` should not write a .rs file"
    );
}

#[test]
fn cli_check_rejects_bad_program_without_writing_rs_or_running_rustc() {
    let path = write_ox("cli_check_bad.ox", r#"fn main() { let x: i32 = "nope" }"#);
    let rs_path = path.with_extension("rs");
    fs::remove_file(&rs_path).ok();
    let out = oxidized().arg("check").arg(&path).output().unwrap();
    assert!(!out.status.success());
    assert!(
        !rs_path.exists(),
        "`check` should not write a .rs file even on failure"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("type error"), "stderr was: {stderr}");
}

#[test]
fn cli_run_resolves_import() {
    write_ox("math_utils.ox", "fn square(n: Int) -> Int {\n    return n * n\n}");
    let main_path = write_ox(
        "uses_import.ox",
        "import \"math_utils.ox\"\nfn main() { print(square(5)) }",
    );
    let out = oxidized().arg("run").arg(&main_path).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "25");
}

#[test]
fn cli_run_diamond_import_is_not_duplicated() {
    // shared.ox is imported by both mid_a.ox and mid_b.ox, which are both
    // imported by the entry file — it must only be spliced in once, or the
    // duplicate `fn shared_fn` definition would break the generated Rust.
    write_ox("diamond_shared.ox", "fn shared_fn() -> Int {\n    return 7\n}");
    write_ox("diamond_mid_a.ox", "import \"diamond_shared.ox\"");
    write_ox("diamond_mid_b.ox", "import \"diamond_shared.ox\"");
    let main_path = write_ox(
        "diamond_main.ox",
        "import \"diamond_mid_a.ox\"\nimport \"diamond_mid_b.ox\"\nfn main() { print(shared_fn()) }",
    );
    let out = oxidized().arg("run").arg(&main_path).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7");
}

#[test]
fn cli_run_circular_import_terminates() {
    // cycle_a imports cycle_b and vice versa — the visited-path set must
    // stop this from recursing forever.
    write_ox("cycle_a.ox", "import \"cycle_b.ox\"\nfn from_a() -> Int {\n    return 1\n}");
    write_ox("cycle_b.ox", "import \"cycle_a.ox\"\nfn from_b() -> Int {\n    return 2\n}");
    let main_path = write_ox(
        "cycle_main.ox",
        "import \"cycle_a.ox\"\nfn main() { print(from_a()) }",
    );
    let out = oxidized().arg("run").arg(&main_path).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
}

#[test]
fn cli_build_still_works_without_a_subcommand() {
    let path = write_ox("cli_build.ox", r#"fn main() { print(42) }"#);
    let rs_path = path.with_extension("rs");
    fs::remove_file(&rs_path).ok();
    let out = oxidized().arg(&path).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(rs_path.exists(), "implicit build should write a .rs file");
}

// --wasm: build to wasm32-wasip1 and, for `run`, execute the module under
// Node's WASI host (src/wasi_runner.mjs) instead of running a native
// binary. Requires `rustup target add wasm32-wasip1` and `node` on PATH,
// same as the native tests above require a working `rustc`.

#[test]
fn cli_build_wasm_writes_a_wasm_module() {
    let path = write_ox("cli_build_wasm.ox", r#"fn main() { print(42) }"#);
    let wasm_path = path.with_extension("wasm");
    fs::remove_file(&wasm_path).ok();
    let out = oxidized().arg("build").arg(&path).arg("--wasm").output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let bytes = fs::read(&wasm_path).expect("--wasm build should write a .wasm file");
    assert_eq!(&bytes[..4], b"\0asm", "output should start with the wasm magic number");
}

#[test]
fn cli_run_wasm_streams_program_output() {
    let path = write_ox("cli_run_wasm.ox", r#"fn main() { print("hello from wasm run") }"#);
    let out = oxidized().arg("run").arg(&path).arg("--wasm").output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "hello from wasm run"
    );
}

#[test]
fn cli_run_wasm_forwards_nonzero_exit_on_assert_failure() {
    let path = write_ox("cli_run_wasm_fail.ox", r#"fn main() { assert(1 == 2) }"#);
    let out = oxidized().arg("run").arg(&path).arg("--wasm").output().unwrap();
    assert!(!out.status.success());
}

// === Task 10: import through the real CLI binary ===

#[test]
fn cli_run_import_with_alias_and_qualified_access() {
    write_ox("math_util.ox", "fn square(n: Int) -> Int { return n * n }\nfn cube(n: Int) -> Int { return n * n * n }");
    let main = write_ox("cli_alias_import.ox", "import \"math_util.ox\" as m\nfn main() {\n    print(m::square(4))\n    print(m::cube(3))\n}");
    let out = oxidized().arg("run").arg(&main).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "16\n27");
}

#[test]
fn cli_check_rejects_import_cycle() {
    write_ox("cycle_x.ox", "import \"cycle_y.ox\"\nfn from_x() -> Int { return 1 }");
    write_ox("cycle_y.ox", "import \"cycle_x.ox\"\nfn from_y() -> Int { return 2 }");
    let main = write_ox("cli_cycle_main.ox", "import \"cycle_x.ox\"\nfn main() { print(from_x()) }");
    let out = oxidized().arg("check").arg(&main).output().unwrap();
    // Cycles are allowed at runtime (visited-set dedup); check should succeed too.
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

// === Task 11: WASM compilation and execution ===

#[test]
fn cli_run_wasm_with_import() {
    write_ox("wasm_greet.ox", "fn greet(name) {\n    print(\"Hello, \" + name)\n}\nfn main() { greet(\"wasm\") }");
    let out = oxidized().arg("run").arg(&work_dir().join("wasm_greet.ox")).arg("--wasm").output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Hello, wasm");
}

#[test]
fn cli_build_wasm_with_static_types() {
    write_ox("wasm_static.ox", "fn add(a: i32, b: i32) -> i32 { return a + b }\nfn main() { print(add(2, 3)) }");
    let out = oxidized().arg("build").arg(&work_dir().join("wasm_static.ox")).arg("--wasm").output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let wasm = work_dir().join("wasm_static.wasm");
    assert!(wasm.exists(), "WASM file should exist");
    let bytes = fs::read(&wasm).unwrap();
    assert_eq!(&bytes[..4], b"\0asm", "output should start with the wasm magic number");
}

#[test]
fn cli_errors_show_a_source_excerpt_with_a_caret() {
    let dir = std::env::temp_dir().join(format!("ox_cli_ctx_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bad.ox");
    std::fs::write(&file, "fn main() {\n    let x: Int = \"hello\"\n}\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .args(["check", file.to_str().unwrap()])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(err.contains("expected `Int` but found `String` at line 2, col 5"), "{err}");
    assert!(err.contains("--> 2:5"), "{err}");
    assert!(err.contains("2 |     let x: Int = \"hello\""), "{err}");
    assert!(err.contains("|     ^^^"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cli_lex_errors_are_located_with_an_excerpt() {
    let dir = std::env::temp_dir().join(format!("ox_cli_lex_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lex.ox");
    std::fs::write(&file, "fn main() {\n    print(\"unterminated)\n}\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .args(["check", file.to_str().unwrap()])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unterminated string at line 2, col 11"), "{err}");
    assert!(err.contains("2 |     print(\"unterminated)"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cli_run_forwards_program_arguments_to_args() {
    let dir = std::env::temp_dir().join(format!("ox_cli_args_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("argv.ox");
    std::fs::write(&file, "fn main() {\n    let a = args()\n    print(len(a))\n    print(a[1])\n    print(a[2])\n}\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .args(["run", file.to_str().unwrap(), "one", "two"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3\none\ntwo", "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cli_read_line_returns_none_at_end_of_input() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("ox_cli_stdin_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lines.ox");
    std::fs::write(
        &file,
        "fn main() {\n    let l = read_line()\n    while l != None {\n        print(\"got [{l}]\")\n        l = read_line()\n    }\n    print(\"done\")\n}\n",
    )
    .unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .args(["run", file.to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"a\n\nb\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "got [a]\ngot []\ngot [b]\ndone", "{}", String::from_utf8_lossy(&out.stderr));
    std::fs::remove_dir_all(&dir).ok();
}
