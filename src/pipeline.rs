// oxidized/src/pipeline.rs — the shared tokenize -> parse -> typecheck ->
// transpile -> rustc -> execute pipeline, used by both the CLI (main.rs)
// and the end-to-end tests (tests/integration.rs), so the two don't drift
// by hand-rolling their own copies of the rustc-invocation step.

use crate::ast::Stmt;
use crate::lexer::tokenize_with_spans;
use crate::parser::Parser;
use crate::transpiler::transpile;
use crate::typecheck;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};

/// tokenize -> parse -> typecheck, collapsing all three failure points into
/// one `Result`. Shared by `compile` and `check_only` below.
fn parse_and_check(source: &str) -> Result<Vec<Stmt>, String> {
    let spans = tokenize_with_spans(source).map_err(|e| format!("lex error: {e}"))?;
    let tokens: Vec<_> = spans.iter().map(|(t, ..)| t.clone()).collect();
    let positions: Vec<(usize, usize)> = spans.iter().map(|(_, l, c)| (*l, *c)).collect();
    let program = Parser::new_with_positions(&tokens, &positions)
        .parse_program()
        .map_err(|e| format!("parse error: {e}"))?;
    let errors = typecheck::check(&program);
    if !errors.is_empty() {
        return Err(errors
            .iter()
            .map(|e| format!("type error: {e}"))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    Ok(program)
}

/// Full front end: tokenize -> parse -> typecheck -> transpile. Used by
/// `oxidized build`/`run` and by the e2e tests.
pub fn compile(source: &str) -> Result<String, String> {
    let program = parse_and_check(source)?;
    Ok(transpile(&program))
}

/// Front end without codegen: tokenize -> parse -> typecheck only. Used by
/// `oxidized check`, which should never write a `.rs` file or invoke
/// `rustc`.
pub fn check_only(source: &str) -> Result<(), String> {
    parse_and_check(source)?;
    Ok(())
}

/// Compiles `rs_path` with `rustc`, writing the binary to `bin_path`.
pub fn rustc_compile(rs_path: &Path, bin_path: &Path) -> io::Result<ExitStatus> {
    Command::new("rustc").arg(rs_path).arg("-o").arg(bin_path).status()
}

/// Runs `bin_path` with inherited stdio, so a real user sees the program's
/// output live, and forwards its exit status. The primary way to execute a
/// compiled program — used by `oxidized run`.
pub fn run_streaming(bin_path: &Path) -> io::Result<ExitStatus> {
    Command::new(bin_path).status()
}

/// Runs `bin_path`, capturing stdout/stderr instead of streaming them —
/// used by tests that need to assert on the program's output.
pub fn run_captured(bin_path: &Path) -> io::Result<Output> {
    Command::new(bin_path).output()
}

/// The full `run` pipeline: compile `source`, write the generated Rust and
/// compiled binary into `work_dir` (named after `name`), then execute it
/// with streamed output, forwarding its exit status.
pub fn compile_and_run(source: &str, work_dir: &Path, name: &str) -> Result<ExitStatus, String> {
    let rust_source = compile(source)?;
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let rs_path: PathBuf = work_dir.join(format!("{name}.rs"));
    std::fs::write(&rs_path, &rust_source).map_err(|e| e.to_string())?;
    let bin_path = work_dir.join(format!("_ox_bin_{name}"));
    let status = rustc_compile(&rs_path, &bin_path).map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("rustc failed compiling the generated code for '{name}'"));
    }
    run_streaming(&bin_path).map_err(|e| e.to_string())
}
