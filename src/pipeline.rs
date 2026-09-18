// oxidized/src/pipeline.rs — the shared tokenize -> parse -> typecheck ->
// transpile -> rustc -> execute pipeline, used by both the CLI (main.rs)
// and the end-to-end tests (tests/integration.rs), so the two don't drift
// by hand-rolling their own copies of the rustc-invocation step.

use crate::ast::Stmt;
use crate::lexer::tokenize_with_spans;
use crate::parser::Parser;
use crate::transpiler::transpile;
use crate::typecheck;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};

fn parse_source(source: &str) -> Result<Vec<Stmt>, String> {
    let spans = tokenize_with_spans(source).map_err(|e| format!("lex error: {e}"))?;
    let tokens: Vec<_> = spans.iter().map(|(t, ..)| t.clone()).collect();
    let positions: Vec<(usize, usize)> = spans.iter().map(|(_, l, c)| (*l, *c)).collect();
    Parser::new_with_positions(&tokens, &positions)
        .parse_program()
        .map_err(|e| format!("parse error: {e}"))
}

fn check_program(program: &[Stmt]) -> Result<(), String> {
    let errors = typecheck::check(program);
    if !errors.is_empty() {
        return Err(errors
            .iter()
            .map(|e| format!("type error: {e}"))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    Ok(())
}

/// tokenize -> parse -> typecheck, collapsing all three failure points into
/// one `Result`. Shared by `compile` and `check_only` below.
///
/// `import` is not supported here — there's no file path to resolve a
/// relative import against — and is reported as a type error (see
/// `typecheck::check_stmt`'s `Stmt::Import` arm). Use `compile_file` /
/// `check_file` for source that uses `import`.
fn parse_and_check(source: &str) -> Result<Vec<Stmt>, String> {
    let program = parse_source(source)?;
    check_program(&program)?;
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

/// Parses `path` and recursively splices in every `import`ed file's
/// top-level statements (textual inclusion, like C's `#include`), resolving
/// each import relative to the directory of the file that imports it.
/// `visited` holds canonicalized paths already imported anywhere in the
/// graph, so a diamond import is only included once and a cycle can't
/// recurse forever.
///
/// This is a flat model: imported declarations land in the same global
/// scope as everything else, with no per-file namespacing — two imported
/// files defining the same function/struct name will collide, just as they
/// would if pasted into one file by hand.
fn parse_file_with_imports(path: &Path, visited: &mut HashSet<PathBuf>) -> Result<Vec<Stmt>, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    let program = parse_source(&source).map_err(|e| format!("{} — in {}", e, path.display()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();

    let mut resolved = Vec::new();
    for stmt in program {
        match stmt {
            Stmt::Import(import_path) => {
                let target = dir.join(&import_path);
                let canonical = target
                    .canonicalize()
                    .map_err(|e| format!("cannot resolve import \"{import_path}\" from {}: {e}", path.display()))?;
                if !visited.insert(canonical) {
                    continue; // already imported somewhere in this graph
                }
                resolved.extend(parse_file_with_imports(&target, visited)?);
            }
            other => resolved.push(other),
        }
    }
    Ok(resolved)
}

/// Like `compile`, but for a real file on disk: resolves `import`
/// statements relative to `path`'s directory before typechecking.
pub fn compile_file(path: &Path) -> Result<String, String> {
    let mut visited = HashSet::new();
    if let Ok(canonical) = path.canonicalize() {
        visited.insert(canonical);
    }
    let program = parse_file_with_imports(path, &mut visited)?;
    check_program(&program)?;
    Ok(transpile(&program))
}

/// Like `check_only`, but for a real file on disk — see `compile_file`.
pub fn check_file(path: &Path) -> Result<(), String> {
    let mut visited = HashSet::new();
    if let Ok(canonical) = path.canonicalize() {
        visited.insert(canonical);
    }
    let program = parse_file_with_imports(path, &mut visited)?;
    check_program(&program)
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

/// Writes `rust_source` and compiles+runs it in `work_dir` (named after
/// `name`) with streamed output, forwarding the program's exit status.
/// Shared by the two `compile_and_run_*` entry points below.
fn write_compile_and_run(rust_source: &str, work_dir: &Path, name: &str) -> Result<ExitStatus, String> {
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let rs_path: PathBuf = work_dir.join(format!("{name}.rs"));
    std::fs::write(&rs_path, rust_source).map_err(|e| e.to_string())?;
    let bin_path = work_dir.join(format!("_ox_bin_{name}"));
    let status = rustc_compile(&rs_path, &bin_path).map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("rustc failed compiling the generated code for '{name}'"));
    }
    run_streaming(&bin_path).map_err(|e| e.to_string())
}

/// The full `run` pipeline for a source string with no file context (e.g.
/// piped in on stdin) — `import` isn't supported here, see `compile`.
pub fn compile_and_run_source(source: &str, work_dir: &Path, name: &str) -> Result<ExitStatus, String> {
    let rust_source = compile(source)?;
    write_compile_and_run(&rust_source, work_dir, name)
}

/// The full `run` pipeline for a real file on disk, supporting `import`
/// (resolved relative to `path`) via `compile_file`.
pub fn compile_and_run_file(path: &Path, work_dir: &Path) -> Result<ExitStatus, String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");
    let rust_source = compile_file(path)?;
    write_compile_and_run(&rust_source, work_dir, name)
}
