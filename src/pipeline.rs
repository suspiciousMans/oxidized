// oxidized/src/pipeline.rs — the shared tokenize -> parse -> typecheck ->
// transpile -> rustc -> execute pipeline, used by both the CLI (main.rs)
// and the end-to-end tests (tests/integration.rs), so the two don't drift
// by hand-rolling their own copies of the rustc-invocation step.

use crate::ast::{Expr, FunctionDef, Stmt, StmtKind, TypeAnn};
use crate::jobobject::JobObject;
use crate::lexer::tokenize_with_spans;
use crate::manifest::Manifest;
use crate::parser::Parser;
use crate::transpiler::transpile;
use crate::typecheck;
use std::collections::{HashMap, HashSet};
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

/// A `mock fn` only exists under `oxidized test` (see `compile_tests_file`);
/// everywhere else it is ignored, so it can sit next to the native it replaces.
fn drop_mocks(program: &mut Vec<Stmt>) {
    program.retain(|s| !matches!(&s.kind, StmtKind::Fn(fd) if fd.is_mock));
}

fn check_program(program: &mut [Stmt]) -> Result<(), String> {
    // Only declarations can live at the top level of a program; anything
    // else would otherwise surface as a `rustc` "expected item" error.
    for stmt in program.iter() {
        if !matches!(
            stmt.kind,
            StmtKind::Fn(_)
                | StmtKind::StructDef(_)
                | StmtKind::EnumDef { .. }
                | StmtKind::ImplBlock { .. }
                | StmtKind::TraitDef { .. }
                | StmtKind::ImplTraitFor { .. }
                | StmtKind::Import { .. }
        ) {
            return Err(format!(
                "type error: statements aren't allowed at the top level — only fn/struct/enum/trait/impl/import \
                 declarations are; put code inside `fn main() {{ ... }}` at line {}, col {}",
                stmt.span.line, stmt.span.col
            ));
        }
    }
    // Trait default methods are copied into the impls that inherit them
    // here — after imports are spliced in, so a trait and its impls may live
    // in different files — and before the checker or transpiler see them.
    let timing = std::env::var_os("OXIDIZED_TIMING").is_some();
    let t0 = std::time::Instant::now();
    crate::traits::expand_defaults(program);
    if timing { eprintln!("[timing] traits::expand_defaults {:?}", t0.elapsed()); }
    // Field-named enum variants and struct patterns become positional.
    let t1 = std::time::Instant::now();
    let pattern_errors = crate::patterns::resolve(program);
    if timing { eprintln!("[timing] patterns::resolve {:?}", t1.elapsed()); }
    if !pattern_errors.is_empty() {
        return Err(pattern_errors.iter().map(|e| format!("type error: {e}")).collect::<Vec<_>>().join("\n"));
    }
    let t2 = std::time::Instant::now();
    let mut errors = typecheck::check(program);
    if timing { eprintln!("[timing] typecheck::check {:?}", t2.elapsed()); }
    if errors.is_empty() {
        let t3 = std::time::Instant::now();
        errors = crate::types::check(program);
        if timing { eprintln!("[timing] types::check {:?}", t3.elapsed()); }
    }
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
/// `typecheck::check_stmt`'s `StmtKind::Import` arm). Use `compile_file` /
/// `check_file` for source that uses `import`.
fn parse_and_check(source: &str) -> Result<Vec<Stmt>, String> {
    let mut program = parse_source(source)?;
    drop_mocks(&mut program);
    check_program(&mut program)?;
    Ok(program)
}

/// Full front end: tokenize -> parse -> typecheck -> transpile. Used by
/// `oxidized build`/`run` and by the e2e tests.
pub fn compile(source: &str) -> Result<String, String> {
    compile_impl(source, false)
}

/// An error unless the program declares `fn main` — what `run` needs and
/// `rustc` would otherwise report as a bare "`main` function not found".
fn require_main(program: &[Stmt]) -> Result<(), String> {
    let has_main = program
        .iter()
        .any(|s| matches!(&s.kind, StmtKind::Fn(fd) if fd.name == "main"));
    if has_main {
        Ok(())
    } else {
        Err("type error: the program has no `fn main()` — there is nothing to run".to_string())
    }
}

fn compile_impl(source: &str, need_main: bool) -> Result<String, String> {
    let mut program = parse_and_check(source)?;
    if need_main {
        require_main(&program)?;
    }
    // Compile-time evaluation runs between typecheck and codegen: the AST
    // is known-good by then, and every call it folds away is one the
    // transpiler never has to emit. A call it can't evaluate is left
    // untouched to run at runtime — see `consteval::fold`.
    crate::consteval::fold(&mut program);
    Ok(transpile(&program))
}

/// Front end without codegen: tokenize -> parse -> typecheck only. Used by
/// `oxidized check`, which should never write a `.rs` file or invoke
/// `rustc`.
pub fn check_only(source: &str) -> Result<(), String> {
    parse_and_check(source)?;
    Ok(())
}

/// The top-level name a spliced-in statement introduces into the flat
/// global scope, for `parse_file_with_imports`'s collision check — `None`
/// for statement kinds that don't declare a name (imports are already
/// resolved away by the time this runs; a stray top-level expression/let
/// isn't a "declaration" collisions matter for).
fn top_level_name(stmt: &Stmt) -> Option<&str> {
    match &stmt.kind {
        StmtKind::Fn(fd) => {
            // Mock functions are internal and don't collide with native declarations
            if fd.is_mock {
                None
            } else {
                Some(fd.name.as_str())
            }
        }
        StmtKind::StructDef(sd) => Some(sd.name.as_str()),
        StmtKind::EnumDef { name, .. } => Some(name.as_str()),
        StmtKind::TraitDef { name, .. } => Some(name.as_str()),
        _ => None,
    }
}

/// Parses `path` and recursively splices in every `import`ed file's
/// top-level statements (textual inclusion, like C's `#include`), resolving
/// each import relative to the directory of the file that imports it.
/// `visited` holds canonicalized paths already imported anywhere in the
/// graph, so a diamond import is only included once and a cycle can't
/// recurse forever. `seen_names` holds every top-level function/struct/enum
/// name spliced in so far (flatly — not through an `as`-aliased import),
/// mapped to the file that defined it, so two files (or the same file,
/// redefining something) that both declare `foo` are caught here instead of
/// silently colliding — this is detection only, not namespacing: both names
/// still land in the same flat scope. `seen_aliases` holds every `as` alias
/// used so far, mapped to the file it names, so reusing the same alias for
/// two different files is caught the same way a flat name collision is.
thread_local! {
    /// Canonical paths of the files currently being parsed (the import chain). An import that
    /// names one of them is a cycle and is skipped, even when it uses a new alias.
    static IMPORT_STACK: std::cell::RefCell<Vec<PathBuf>> = std::cell::RefCell::new(Vec::new());
}

/// Resolve a package import path: "pkg:name/file.ox" -> actual file path.
/// Looks for ox.toml in parent directories and uses the manifest to locate the dependency.
fn resolve_package_import(import_path: &str, from_dir: &Path) -> Result<PathBuf, String> {
    if !import_path.starts_with("pkg:") {
        return Ok(from_dir.join(import_path));
    }

    let pkg_spec = &import_path[4..]; // Remove "pkg:" prefix
    let parts: Vec<&str> = pkg_spec.split('/').collect();
    if parts.len() < 2 {
        return Err(format!("invalid package import: {}", import_path));
    }

    let pkg_name = parts[0];
    let file_path = parts[1..].join("/");

    // Look for ox.toml in the current directory and parent directories.
    let mut current_dir = from_dir.to_path_buf();
    loop {
        if let Ok(manifest) = Manifest::load(&current_dir) {
            if let Some(dep) = manifest.dependencies.get(pkg_name) {
                let target = dep.path.join(&file_path);
                return Ok(target);
            }
        }

        if !current_dir.pop() {
            break;
        }
    }

    Err(format!(
        "package '{}' not found in dependencies (looked in ox.toml)",
        pkg_name
    ))
}

struct ImportStackGuard;

impl Drop for ImportStackGuard {
    fn drop(&mut self) {
        IMPORT_STACK.with(|s| {
            s.borrow_mut().pop();
        });
    }
}

fn parse_file_with_imports(
    path: &Path,
    visited: &mut HashSet<PathBuf>,
    seen_names: &mut HashMap<String, PathBuf>,
    seen_aliases: &mut HashMap<String, PathBuf>,
) -> Result<Vec<Stmt>, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    IMPORT_STACK.with(|s| s.borrow_mut().push(path.canonicalize().unwrap_or_else(|_| path.to_path_buf())));
    let _import_guard = ImportStackGuard;
    // Spans of an imported (non-entry) file are stamped with its file id so a
    // later type error can say which file its line number refers to.
    let file_id = if visited.len() <= 1 { 0 } else { crate::ast::register_file(&path.display().to_string()) };
    let previous_file = crate::ast::set_current_file(file_id);
    let parsed = parse_source(&source);
    crate::ast::set_current_file(previous_file);
    let program = parsed.map_err(|e| format!("{} — in {}", e, path.display()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();

    let mut resolved = Vec::new();
    for stmt in program {
        if let StmtKind::Import { path: import_path, alias } = &stmt.kind {
            let target = resolve_package_import(import_path, &dir)?;
            let canonical = target.canonicalize().map_err(|e| {
                format!(
                    "cannot resolve import {:?} (line {}) from {}: {e}",
                    import_path,
                    stmt.span.line,
                    path.display()
                )
            })?;
            if IMPORT_STACK.with(|s| s.borrow().contains(&canonical)) {
                continue; // import cycle: that file is already being expanded further up the chain
            }
            let already_seen = !visited.insert(canonical.clone());
            if already_seen {
                match alias {
                    // a plain re-import (diamond / cycle): its names are already in scope
                    None => continue,
                    // the same alias for the same file again: nothing new to add
                    Some(a) if seen_aliases.get(a).and_then(|o| o.canonicalize().ok()).as_ref() == Some(&canonical) => continue,
                    // a NEW alias for a file already imported: it still needs its own namespaced copy
                    Some(_) => {}
                }
            }
            // An aliased import's own subtree gets an isolated `seen_names`
            // — its declarations (and anything it transitively imports
            // unaliased) are about to be namespaced under `alias` instead
            // of joining the shared flat namespace, so they must never be
            // checked against (or pollute) the caller's `seen_names`.
            let mut imported = match alias {
                Some(_) if already_seen => {
                    // fresh cycle guard (two entries so the nested parse is never mistaken for the entry file)
                    let mut fresh: HashSet<PathBuf> = HashSet::new();
                    fresh.insert(canonical.clone());
                    fresh.insert(PathBuf::from("<alias re-import>"));
                    parse_file_with_imports(&target, &mut fresh, &mut HashMap::new(), seen_aliases)?
                }
                Some(_) => parse_file_with_imports(&target, visited, &mut HashMap::new(), seen_aliases)?,
                None => parse_file_with_imports(&target, visited, seen_names, seen_aliases)?,
            };
            if let Some(alias) = alias {
                if let Some(origin) = seen_aliases.get(alias) {
                    if origin != &target {
                        return Err(format!(
                            "import alias `{alias}` already names {} — cannot also name {}",
                            origin.display(),
                            target.display()
                        ));
                    }
                } else {
                    seen_aliases.insert(alias.clone(), target.clone());
                }
                let names: HashSet<String> = imported
                    .iter()
                    .filter_map(top_level_name)
                    .map(str::to_string)
                    .collect();
                qualify_stmts(&mut imported, alias, &names);
            }
            resolved.extend(imported);
            continue;
        }
        if let Some(name) = top_level_name(&stmt) {
            if let Some(origin) = seen_names.get(name) {
                // The later definition is the one reported, with its position.
                let at = format!(" at line {}, col {}", stmt.span.line, stmt.span.col);
                return Err(if origin == path {
                    format!("duplicate top-level name `{name}` defined twice{at} — in {}", path.display())
                } else {
                    format!(
                        "duplicate top-level name `{name}` defined in both {} and {}{at} — in {}",
                        origin.display(),
                        path.display(),
                        path.display()
                    )
                });
            }
            seen_names.insert(name.to_string(), path.to_path_buf());
        }
        resolved.push(stmt);
    }
    Ok(resolved)
}

/// Rewrites every reference to one of `names` (a top-level function/
/// struct/enum name declared in the file these statements came from) to
/// `{alias}::{name}`, so an `import "x.ox" as {alias}` import's
/// declarations live in their own namespace instead of the shared flat one
/// an unaliased `import` still uses (see `top_level_name`'s collision
/// check above). Declarations, values used as values, calls,
/// constructions, and type annotations are all rewritten; a local
/// variable/parameter name is never touched, since typecheck resolves
/// those from a completely different namespace and `names` only ever holds
/// top-level declarations.
fn qualify_stmts(stmts: &mut [Stmt], alias: &str, names: &HashSet<String>) {
    for stmt in stmts {
        qualify_stmt(stmt, alias, names);
    }
}

fn qualify_name(name: &mut String, alias: &str, names: &HashSet<String>) {
    if names.contains(name) {
        *name = format!("{alias}::{name}");
    }
}

fn qualify_type_ann(ty: &mut TypeAnn, alias: &str, names: &HashSet<String>) {
    match ty {
        TypeAnn::Name(n) => qualify_name(n, alias, names),
        TypeAnn::Boxed(inner) => qualify_type_ann(inner, alias, names),
        TypeAnn::Tuple(items) => items.iter_mut().for_each(|t| qualify_type_ann(t, alias, names)),
        TypeAnn::Generic { name, args } => {
            qualify_name(name, alias, names);
            args.iter_mut().for_each(|t| qualify_type_ann(t, alias, names));
        }
    }
}

fn qualify_fn(fd: &mut FunctionDef, alias: &str, names: &HashSet<String>) {
    qualify_name(&mut fd.name, alias, names);
    qualify_bounds(fd, alias, names);
    for (_, ty) in &mut fd.params {
        if let Some(t) = ty {
            qualify_type_ann(t, alias, names);
        }
    }
    if let Some(t) = &mut fd.return_type {
        qualify_type_ann(t, alias, names);
    }
    qualify_stmts(&mut fd.body, alias, names);
}

/// A bound's trait (`fn f<T: Shape>`) lives in the same namespace as the
/// declarations, so it follows them into the alias.
fn qualify_bounds(fd: &mut FunctionDef, alias: &str, names: &HashSet<String>) {
    for (_, trait_name) in &mut fd.bounds {
        qualify_name(trait_name, alias, names);
    }
}

fn qualify_expr(expr: &mut Expr, alias: &str, names: &HashSet<String>) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Ident(name) => qualify_name(name, alias, names),
        Expr::Unary { expr, .. } => qualify_expr(expr, alias, names),
        Expr::Binary { lhs, rhs, .. } => {
            qualify_expr(lhs, alias, names);
            qualify_expr(rhs, alias, names);
        }
        Expr::Call { callee, args } => {
            qualify_expr(callee, alias, names);
            for a in args {
                qualify_expr(a, alias, names);
            }
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for i in items {
                qualify_expr(i, alias, names);
            }
        }
        Expr::Index { target, index } => {
            qualify_expr(target, alias, names);
            qualify_expr(index, alias, names);
        }
        Expr::FieldAccess { target, .. } => qualify_expr(target, alias, names),
        Expr::StructInit { name, fields } => {
            qualify_name(name, alias, names);
            for (_, v) in fields {
                qualify_expr(v, alias, names);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            qualify_expr(receiver, alias, names);
            for a in args {
                qualify_expr(a, alias, names);
            }
        }
        Expr::Lambda { body, .. } => qualify_stmts(body, alias, names),
        Expr::EnumInit { enum_name, variant, args } => {
            // `c::val(..)` parses as an enum construction; when `c` is a nested import alias
            // the function `c::val` was already qualified into `names`, so its call site needs
            // the outer alias in front of `c` too.
            if names.contains(&format!("{enum_name}::{variant}")) {
                *enum_name = format!("{alias}::{enum_name}");
            } else {
                qualify_name(enum_name, alias, names);
            }
            for a in args {
                qualify_expr(a, alias, names);
            }
        }
        Expr::Cast { value, .. } => qualify_expr(value, alias, names),
        Expr::Block(stmts) => qualify_stmts(stmts, alias, names),
        Expr::Match { scrutinee, arms } => {
            qualify_expr(scrutinee, alias, names);
            for (pat, body) in arms {
                if let crate::ast::Pattern::Guarded(_, g) = pat {
                    qualify_expr(g, alias, names);
                }
                qualify_pattern(pat, alias, names);
                qualify_expr(body, alias, names);
            }
        }
    }
}

/// The `Enum` in a written `Enum::Variant(..)` pattern names a declaration,
/// so it follows the declarations into the alias like any other type name.
fn qualify_pattern(pat: &mut crate::ast::Pattern, alias: &str, names: &HashSet<String>) {
    use crate::ast::Pattern;
    match pat {
        Pattern::EnumVariant { enum_name: Some(n), .. } | Pattern::Fields { enum_name: Some(n), .. } => {
            qualify_name(n, alias, names)
        }
        Pattern::Variant { enum_name, subs, .. } => {
            if let Some(n) = enum_name {
                qualify_name(n, alias, names);
            }
            subs.iter_mut().for_each(|p| qualify_pattern(p, alias, names));
        }
        Pattern::Tuple(items) => items.iter_mut().for_each(|p| qualify_pattern(p, alias, names)),
        Pattern::Guarded(inner, _) => qualify_pattern(inner, alias, names),
        Pattern::Struct { fields, .. } => fields.iter_mut().for_each(|(_, p)| qualify_pattern(p, alias, names)),
        _ => {}
    }
}

fn qualify_stmt(stmt: &mut Stmt, alias: &str, names: &HashSet<String>) {
    match &mut stmt.kind {
        StmtKind::Let { ty, value, .. } => {
            if let Some(t) = ty {
                qualify_type_ann(t, alias, names);
            }
            qualify_expr(value, alias, names);
        }
        StmtKind::Assign { value, .. } => qualify_expr(value, alias, names),
        StmtKind::Fn(fd) => qualify_fn(fd, alias, names),
        StmtKind::Return(Some(e)) => qualify_expr(e, alias, names),
        StmtKind::Return(None) => {}
        StmtKind::If { cond, then_block, else_block } => {
            qualify_expr(cond, alias, names);
            qualify_stmts(then_block, alias, names);
            if let Some(eb) = else_block {
                qualify_stmts(eb, alias, names);
            }
        }
        StmtKind::While { cond, body } => {
            qualify_expr(cond, alias, names);
            qualify_stmts(body, alias, names);
        }
        StmtKind::For { iterable, body, .. } => {
            qualify_expr(iterable, alias, names);
            qualify_stmts(body, alias, names);
        }
        StmtKind::Break | StmtKind::Continue => {}
        StmtKind::StructDef(sd) => {
            qualify_name(&mut sd.name, alias, names);
            for (_, trait_name) in &mut sd.bounds {
                qualify_name(trait_name, alias, names);
            }
            for (_, ty) in &mut sd.fields {
                if let Some(t) = ty {
                    qualify_type_ann(t, alias, names);
                }
            }
        }
        StmtKind::EnumDef { name, variants, .. } => {
            qualify_name(name, alias, names);
            for (_, payload) in variants {
                for t in payload {
                    qualify_type_ann(t, alias, names);
                }
            }
        }
        StmtKind::ImplBlock { struct_name, methods } => {
            qualify_name(struct_name, alias, names);
            for fd in methods {
                qualify_fn(fd, alias, names);
            }
        }
        StmtKind::TraitDef { name, methods } => {
            qualify_name(name, alias, names);
            for fd in methods {
                qualify_fn(fd, alias, names);
            }
        }
        StmtKind::ImplTraitFor { trait_name, struct_name, methods } => {
            qualify_name(trait_name, alias, names);
            qualify_name(struct_name, alias, names);
            for fd in methods {
                qualify_fn(fd, alias, names);
            }
        }
        StmtKind::FieldAssign { target, value, .. } => {
            qualify_expr(target, alias, names);
            qualify_expr(value, alias, names);
        }
        StmtKind::IndexAssign { target, index, value } => {
            qualify_expr(target, alias, names);
            qualify_expr(index, alias, names);
            qualify_expr(value, alias, names);
        }
        StmtKind::Import { .. } => {}
        StmtKind::ExprStmt(e) => qualify_expr(e, alias, names),
    }
}

/// Like `compile`, but for a real file on disk: resolves `import`
/// statements relative to `path`'s directory before typechecking.
pub fn compile_file(path: &Path) -> Result<String, String> {
    compile_file_impl(path, false)
}

fn compile_file_impl(path: &Path, need_main: bool) -> Result<String, String> {
    let mut visited = HashSet::new();
    if let Ok(canonical) = path.canonicalize() {
        visited.insert(canonical);
    }
    let mut program = parse_file_with_imports(path, &mut visited, &mut HashMap::new(), &mut HashMap::new())?;
    drop_mocks(&mut program);
    check_program(&mut program)?;
    if need_main {
        require_main(&program)?;
    }
    crate::consteval::fold(&mut program);
    Ok(transpile(&program))
}

/// Like `check_only`, but for a real file on disk — see `compile_file`.
pub fn check_file(path: &Path) -> Result<(), String> {
    let mut visited = HashSet::new();
    if let Ok(canonical) = path.canonicalize() {
        visited.insert(canonical);
    }
    let mut program = parse_file_with_imports(path, &mut visited, &mut HashMap::new(), &mut HashMap::new())?;
    drop_mocks(&mut program);
    check_program(&mut program)
}

/// Compiles `rs_path` with `rustc`, writing the binary to `bin_path`.
/// Stack for rustc's compile thread (bytes): deep generated expressions need it.
const RUSTC_STACK: &str = "1073741824";

pub fn rustc_compile(rs_path: &Path, bin_path: &Path) -> io::Result<ExitStatus> {
    // rustc recurses once per nesting level of an expression; a long operator
    // chain (parenthesised link by link in the generated code) overflowed its
    // default stack and crashed it. Its main thread honours RUST_MIN_STACK.
    let opt = opt_enabled();
    let cached = cache_path(rs_path, opt);
    if let Some(c) = &cached {
        if c.is_file() && std::fs::copy(c, bin_path).is_ok() {
            return Ok(exit_ok());
        }
    }
    let mut cmd = Command::new("rustc");
    cmd.env("RUST_MIN_STACK", RUSTC_STACK).arg(rs_path).arg("-o").arg(bin_path);
    if opt {
        cmd.arg("-C").arg("opt-level=3");
    }
    let status = cmd.status()?;
    if status.success() {
        if let Some(c) = &cached {
            if let Some(dir) = c.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // Copy to a temp name then rename, so a concurrent run never sees a partial binary.
            let tmp = c.with_extension(format!("tmp{}", std::process::id()));
            if std::fs::copy(bin_path, &tmp).is_ok() && std::fs::rename(&tmp, c).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    Ok(status)
}

/// True when optimised (`-C opt-level=3`) builds are requested: `-O` /
/// `--release` on the command line, or `OXIDIZED_OPT=1`.
pub fn opt_enabled() -> bool {
    std::env::var("OXIDIZED_OPT").is_ok_and(|v| v != "0" && !v.is_empty())
}

fn exit_ok() -> ExitStatus {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::from_raw(0)
    }
    #[cfg(windows)]
    {
        std::os::windows::process::ExitStatusExt::from_raw(0)
    }
}

/// Where the compiled binary for this generated source is cached: keyed on
/// the source text, the opt level and the rustc version. `OXIDIZED_NO_CACHE=1`
/// disables it.
fn cache_path(rs_path: &Path, opt: bool) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    if std::env::var("OXIDIZED_NO_CACHE").is_ok_and(|v| v != "0" && !v.is_empty()) {
        return None;
    }
    let src = std::fs::read(rs_path).ok()?;
    let ver = Command::new("rustc").arg("-vV").output().ok()?.stdout;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&src, &ver, opt).hash(&mut h);
    let ext = if cfg!(windows) { ".exe" } else { "" };
    Some(std::env::temp_dir().join("oxidized_cache").join(format!("{:016x}{ext}", h.finish())))
}

/// The `rustc` target used for WASM output. WASI (rather than
/// wasm32-unknown-unknown) so the generated code's `println!`/exit-code
/// usage keeps working without a custom JS host filling in missing
/// imports — `wasi_runner.mjs` below just needs to supply WASI preview1.
const WASM_TARGET: &str = "wasm32-wasip1";

/// Compiles `rs_path` with `rustc --target wasm32-wasip1`, writing the
/// module to `wasm_path`. Requires `rustup target add wasm32-wasip1`.
pub fn rustc_compile_wasm(rs_path: &Path, wasm_path: &Path) -> io::Result<ExitStatus> {
    Command::new("rustc")
        .env("RUST_MIN_STACK", RUSTC_STACK)
        .arg(rs_path)
        .arg("--target")
        .arg(WASM_TARGET)
        // The native build runs `main` on a 1 GiB thread; the default wasm
        // stack (1 MiB) overflowed at a recursion depth of a few thousand.
        .arg("-C")
        .arg("link-arg=-zstack-size=268435456")
        .arg("-o")
        .arg(wasm_path)
        .status()
}

/// The WASI host script run alongside a compiled `.wasm` module — Node has
/// no CLI flag to execute a WASI module directly, so this is embedded at
/// build time and written out next to the module at run time.
const WASI_RUNNER: &str = include_str!("wasi_runner.mjs");

/// Runs a compiled `.wasm` module under Node's WASI implementation, with
/// inherited stdio so output streams live, forwarding the module's exit
/// code. Writes `wasi_runner.mjs` into `wasm_path`'s parent directory to
/// use as the host script. Requires `node` (with `node:wasi` support) on
/// `PATH`.
pub fn run_wasm_streaming(wasm_path: &Path) -> io::Result<ExitStatus> {
    let runner_path = wasm_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("wasi_runner.mjs");
    std::fs::write(&runner_path, WASI_RUNNER)?;
    with_program_name(&mut Command::new("node"))
        .env("NODE_NO_WARNINGS", "1")
        // Node's default (~1 MB) allows only a few thousand nested calls into
        // wasm; stay just under the usual 8 MB OS stack.
        .arg("--stack-size=7600")
        .arg(&runner_path)
        .arg(wasm_path)
        .args(program_args())
        .status()
}

/// Runs `bin_path` with inherited stdio, so a real user sees the program's
/// output live, and forwards its exit status. The primary way to execute a
/// compiled program — used by `oxidized run`.
///
/// On Windows, the child is placed in a Job Object that will kill it if the
/// wrapper process dies for any reason. If job creation fails, falls back
/// silently to normal behavior.
pub fn run_streaming(bin_path: &Path) -> io::Result<ExitStatus> {
    crate::jobobject::install_ctrl_handler();
    let mut child = with_program_name(&mut Command::new(bin_path)).args(program_args()).spawn()?;
    
    // Attempt to place the child in a job object on Windows.
    // If it fails (e.g., wrapper is already in a non-nested job), continue anyway.
    let _job = JobObject::create_and_assign(&mut child);
    
    // Wait for the child and return its exit status.
    child.wait()
}

static PROGRAM_ARGS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
static PROGRAM_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The environment variable that carries the program's own name (the `.ox`
/// path given to `oxidized run`) to the compiled program, whose `args()[0]`
/// would otherwise be the temporary binary in the build cache.
pub const PROGRAM_NAME_ENV: &str = "OXIDIZED_PROGRAM";

/// Sets what `args()[0]` is for the program `oxidized run` executes. Call
/// once, before running; later calls are ignored.
pub fn set_program_name(name: String) {
    let _ = PROGRAM_NAME.set(name);
}

fn with_program_name(cmd: &mut Command) -> &mut Command {
    if let Some(name) = PROGRAM_NAME.get() {
        cmd.env(PROGRAM_NAME_ENV, name);
    }
    cmd
}

/// Sets the command-line arguments handed to the program `oxidized run`
/// executes (what `args()` returns after the program name). Call once,
/// before running; later calls are ignored.
pub fn set_program_args(args: Vec<String>) {
    let _ = PROGRAM_ARGS.set(args);
}

fn program_args() -> &'static [String] {
    PROGRAM_ARGS.get().map(Vec::as_slice).unwrap_or(&[])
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
    let name = &crate_safe_name(name);
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let rs_path: PathBuf = work_dir.join(format!("{name}.rs"));
    std::fs::write(&rs_path, standalone_crate(&rust_source)).map_err(|e| e.to_string())?;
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
    let rust_source = compile_impl(source, true)?;
    write_compile_and_run(&rust_source, work_dir, name)
}

/// The generated source as a standalone crate for `rustc`. The raised
/// recursion limit (an inner attribute, so only valid at a crate root) lets
/// rustc expand deeply nested `vec![..]` and closure expressions; it is added
/// here rather than in `transpile`, whose output is also `include!`d into
/// embedders' modules, where an inner attribute is an error.
fn standalone_crate(rust_source: &str) -> String {
    format!("#![recursion_limit = \"4096\"]\n{rust_source}")
}

/// A file stem as a name rustc accepts for a crate: `foo.bar.ox` would
/// otherwise name the crate `foo.bar`.
fn crate_safe_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// Like `compile_and_run_source`, but captures what the program prints: the
/// REPL replays earlier inputs on every evaluation and needs to show only the
/// output of the newest one. Returns the exit status, stdout and stderr.
pub fn compile_and_run_source_captured(
    source: &str,
    work_dir: &Path,
    name: &str,
) -> Result<(ExitStatus, String, String), String> {
    let rust_source = compile_impl(source, true)?;
    let name = &crate_safe_name(name);
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let rs_path: PathBuf = work_dir.join(format!("{name}.rs"));
    std::fs::write(&rs_path, standalone_crate(&rust_source)).map_err(|e| e.to_string())?;
    let bin_path = work_dir.join(format!("_ox_bin_{name}"));
    // rustc's own diagnostics for a failing build go to stderr as usual.
    let status = rustc_compile(&rs_path, &bin_path).map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("rustc failed compiling the generated code for '{name}'"));
    }
    let out = with_program_name(&mut std::process::Command::new(&bin_path))
        .args(program_args())
        .output()
        .map_err(|e| e.to_string())?;
    Ok((
        out.status,
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// The full `run` pipeline for a real file on disk, supporting `import`
/// (resolved relative to `path`) via `compile_file`.
pub fn compile_and_run_file(path: &Path, work_dir: &Path) -> Result<ExitStatus, String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");
    let rust_source = compile_file_impl(path, true)?;
    write_compile_and_run(&rust_source, work_dir, name)
}

/// Like `write_compile_and_run`, but compiles to a WASM module and runs it
/// under Node's WASI host instead of running a native binary directly.
fn write_compile_and_run_wasm(rust_source: &str, work_dir: &Path, name: &str) -> Result<ExitStatus, String> {
    let name = &crate_safe_name(name);
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let rs_path: PathBuf = work_dir.join(format!("{name}.rs"));
    std::fs::write(&rs_path, standalone_crate(&rust_source)).map_err(|e| e.to_string())?;
    let wasm_path = work_dir.join(format!("_ox_bin_{name}.wasm"));
    let status = rustc_compile_wasm(&rs_path, &wasm_path).map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!(
            "rustc failed compiling the generated code for '{name}' (target {WASM_TARGET} — is it installed? `rustup target add {WASM_TARGET}`)"
        ));
    }
    run_wasm_streaming(&wasm_path).map_err(|e| e.to_string())
}

/// The full WASM `run` pipeline for a source string with no file context
/// — see `compile_and_run_source`.
pub fn compile_and_run_source_wasm(source: &str, work_dir: &Path, name: &str) -> Result<ExitStatus, String> {
    let rust_source = compile_impl(source, true)?;
    write_compile_and_run_wasm(&rust_source, work_dir, name)
}

/// The full WASM `run` pipeline for a real file on disk, supporting
/// `import` — see `compile_and_run_file`.
pub fn compile_and_run_file_wasm(path: &Path, work_dir: &Path) -> Result<ExitStatus, String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");
    let rust_source = compile_file_impl(path, true)?;
    write_compile_and_run_wasm(&rust_source, work_dir, name)
}

/// Appends a source excerpt with a caret under the offending token to every
/// diagnostic line in `err` that carries an `at line L, col C` location:
///
/// ```text
/// type error: type mismatch: `x` expected `Int` but found `String` at line 2, col 5
///   --> 2:5
///    |
///  2 |     let x: Int = "hello"
///    |     ^^^
/// ```
///
/// `source` is the program the error came from; a diagnostic that names a
/// different file (` — in path`, from an import) is looked up there instead.
/// Lines without a location pass through untouched, so this is purely
/// additive on top of the existing message text.
pub fn with_source_context(err: &str, source: &str) -> String {
    let mut out = String::new();
    for line in err.lines() {
        out.push_str(line);
        out.push('\n');
        let Some((ln, col)) = parse_location(line) else { continue };
        let file_source;
        let text = match line.rsplit_once(" — in ") {
            Some((_, path)) => match std::fs::read_to_string(path.trim()) {
                Ok(s) => {
                    file_source = s;
                    file_source.as_str()
                }
                Err(_) => continue,
            },
            None => source,
        };
        let Some(src_line) = text.lines().nth(ln.saturating_sub(1)) else { continue };
        let width = ln.to_string().len();
        let pad = " ".repeat(width);
        let indent: String = src_line
            .chars()
            .take(col.saturating_sub(1))
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let token_len = src_line
            .chars()
            .skip(col.saturating_sub(1))
            .take_while(|c| !c.is_whitespace() && !"({[,;".contains(*c))
            .count()
            .max(1);
        out.push_str(&format!("  {pad}--> {ln}:{col}\n"));
        out.push_str(&format!("  {pad} |\n"));
        out.push_str(&format!("  {ln} | {src_line}\n"));
        out.push_str(&format!("  {pad} | {indent}{}\n", "^".repeat(token_len)));
    }
    out.trim_end().to_string()
}

/// `(line, col)` from a diagnostic's `at line L, col C` marker, if present.
fn parse_location(line: &str) -> Option<(usize, usize)> {
    let rest = &line[line.rfind("at line ")? + "at line ".len()..];
    let (ln, rest) = rest.split_once(", col ")?;
    let col: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some((ln.trim().parse().ok()?, col.parse().ok()?))
}

// ------------------------------------------------------------- test runner
//
// `oxidized test`: every top-level `fn test_*()` with no parameters is a
// test. The program is transpiled once, its own `main` wrapper is dropped, and
// a generated harness `main` runs each test under `catch_unwind` on a big
// stack (like the real `main`). The harness reports through markers on stdout
// delimited by U+0001 (which program output will not contain), so whatever a
// test prints is captured per test and never confused with the report.

/// What happened to one test.
#[derive(Debug, Clone)]
pub struct TestOutcome {
    pub name: String,
    pub passed: bool,
    /// Failure reason (empty when passed).
    pub message: String,
    /// Everything the test printed to stdout.
    pub output: String,
}

fn is_test_fn(fd: &FunctionDef) -> bool {
    fd.name.starts_with("test_") && fd.params.is_empty() && fd.type_params.is_empty() && !fd.is_native
}

/// Every `mock fn` must replace a `fn native` of the same name with the same
/// signature: a mismatch would otherwise surface as a rustc error in the
/// generated test program, and a mock with no native would silently do nothing.
/// Mocks have already been renamed to `__oxmock_<name>` by `compile_tests_file`.
fn validate_mocks(program: &[Stmt]) -> Result<(), String> {
    let sig = |fd: &FunctionDef| -> String {
        let params: Vec<String> = fd
            .params
            .iter()
            .map(|(_, t)| t.as_ref().map_or("?".to_string(), |t| t.to_string()))
            .collect();
        match &fd.return_type {
            Some(r) => format!("({}) -> {}", params.join(", "), r),
            None => format!("({})", params.join(", ")),
        }
    };
    for s in program {
        let StmtKind::Fn(mock) = &s.kind else { continue };
        let Some(name) = mock.name.strip_prefix("__oxmock_").filter(|_| mock.is_mock) else { continue };
        let native = program.iter().find_map(|n| match &n.kind {
            StmtKind::Fn(fd) if fd.is_native && fd.name == name => Some(fd),
            _ => None,
        });
        let at = format!(" at line {}, col {}", s.span.line, s.span.col);
        match native {
            None => {
                return Err(format!(
                    "type error: `mock fn {name}` has no matching `fn native {name}` to replace{at}"
                ))
            }
            Some(native) if sig(native) != sig(mock) => {
                return Err(format!(
                    "type error: `mock fn {name}` must match the native's signature: expected `fn {name}{}`, found `fn {name}{}`{at}",
                    sig(native),
                    sig(mock)
                ))
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Transpiles `path` (resolving imports) for testing. Returns the Rust source
/// ending in the test harness, plus the discovered test names in source order.
pub fn compile_tests_file(path: &Path) -> Result<(String, Vec<String>), String> {
    let mut visited = HashSet::new();
    if let Ok(canonical) = path.canonicalize() {
        visited.insert(canonical);
    }
    let mut program = parse_file_with_imports(path, &mut visited, &mut HashMap::new(), &mut HashMap::new())?;
    
    // Rename mock functions to __oxmock_* so they don't conflict with their native names
    // Do this BEFORE checking so the duplicate name checker doesn't see both the native and mock
    for s in &mut program {
        if let StmtKind::Fn(fd) = &mut s.kind {
            if fd.is_mock {
                fd.name = format!("__oxmock_{}", fd.name);
            }
        }
    }
    
    validate_mocks(&program)?;
    check_program(&mut program)?;
    let tests: Vec<String> = program
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Fn(fd) if is_test_fn(fd) => Some(fd.name.clone()),
            _ => None,
        })
        .collect();
    crate::consteval::fold(&mut program);
    
    let mut rust = transpile(&program);
    // Drop the program's own entry point: tests replace `main`.
    if let Some(i) = rust.find("\n#[cfg(not(target_arch = \"wasm32\"))]\nfn main() {") {
        rust.truncate(i + 1);
    }
    rust.push_str(&native_test_stubs(&program));
    rust.push_str(&test_harness(&tests));
    Ok((rust, tests))
}

/// Under `oxidized test` there is no embedding host, so a program that declares `fn native`
/// functions (the game rules do) would not even compile: the generated code imports
/// `crate::__oxidized_natives`, which only the host provides. This emits that module with one
/// stub per declared native.
///
/// If a test provides a `mock fn native_name(...)` implementation, that becomes the stub
/// (the mock is transpiled with the rest of the program and just called here).
/// Otherwise, the stub panics with a message naming the native, so a test that reaches
/// host code fails loudly instead of seeing fake data.
fn native_test_stubs(program: &[Stmt]) -> String {
    // Build a map from original native name to the mock's renamed function name
    // Mocks have already been renamed to __oxmock_<name> by compile_tests_file
    let mut mock_names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for s in program {
        let StmtKind::Fn(fd) = &s.kind else { continue };
        if fd.is_mock {
            // Extract the original native name from __oxmock_<name>
            if let Some(original) = fd.name.strip_prefix("__oxmock_") {
                mock_names.insert(original.to_string(), fd.name.clone());
            }
        }
    }

    let mut fns = String::new();
    for s in program {
        let StmtKind::Fn(fd) = &s.kind else { continue };
        if !fd.is_native {
            continue;
        }

        // If there's a mock for this native, the native stub just calls it
        if let Some(mock_fn_name) = mock_names.get(&fd.name) {
            let params_call: Vec<String> = (0..fd.params.len()).map(|i| format!("_a{i}")).collect();
            fns.push_str(&format!(
                "    pub fn {name}({params}) -> {ret} {{ {mock_fn_name}({params_call}) }}\n",
                name = fd.name,
                params = fd
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, (_, t))| format!("_a{i}: {}", type_to_rust_type(t.as_ref())))
                    .collect::<Vec<_>>()
                    .join(", "),
                ret = type_to_rust_type(fd.return_type.as_ref()),
                params_call = params_call.join(", ")
            ));
            continue;
        }

        // No mock: use panic stub
        let gens: Vec<String> = (0..fd.params.len()).map(|i| format!("T{i}")).collect();
        let params: Vec<String> = (0..fd.params.len()).map(|i| format!("_a{i}: T{i}")).collect();
        let generics = if gens.is_empty() {
            String::new()
        } else {
            format!("<{}>", gens.join(", "))
        };
        let ret = type_to_rust_type(fd.return_type.as_ref());
        fns.push_str(&format!(
            "    pub fn {name}{generics}({params}) -> {ret} {{ panic!(\"native function `{name}` is implemented by the host engine and is not available under `oxidized test`\") }}\n",
            name = fd.name,
            generics = generics,
            params = params.join(", "),
            ret = ret
        ));
    }
    if fns.is_empty() {
        return String::new();
    }
    format!(
        "\n#[allow(dead_code, unused_variables)]\npub mod __oxidized_natives {{\n    use super::*;\n{fns}}}\n"
    )
}

/// Converts a TypeAnn to a Rust type string (for native stubs).
fn type_to_rust_type(ty: Option<&TypeAnn>) -> String {
    match ty {
        None => "()".to_string(),
        Some(TypeAnn::Name(n)) => match n.as_str() {
            "Int" | "i64" | "i32" | "u32" | "u64" | "usize" => "i64",
            "Float" | "f64" | "f32" => "f64",
            "Bool" | "bool" => "bool",
            "String" | "str" => "String",
            _ => "DynamicValue",
        }
        .to_string(),
        Some(_) => "DynamicValue".to_string(),
    }
}

fn test_harness(tests: &[String]) -> String {
    let mut h = String::from(
        r##"
// ---- generated test harness ----
#[allow(dead_code)]
trait __OxTestOut { fn __ox_test_out(self) -> DynamicValue; }
impl __OxTestOut for () { fn __ox_test_out(self) -> DynamicValue { DynamicValue::None } }
impl __OxTestOut for DynamicValue { fn __ox_test_out(self) -> DynamicValue { self } }
impl __OxTestOut for i64 { fn __ox_test_out(self) -> DynamicValue { DynamicValue::Int(self) } }
impl __OxTestOut for f64 { fn __ox_test_out(self) -> DynamicValue { DynamicValue::Float(self) } }
impl __OxTestOut for bool { fn __ox_test_out(self) -> DynamicValue { DynamicValue::Bool(self) } }
impl __OxTestOut for String { fn __ox_test_out(self) -> DynamicValue { DynamicValue::Str(self) } }

fn __ox_test_run_all() {
    use std::io::Write;
    let filter: Option<String> = std::env::var("OX_TEST_FILTER").ok().filter(|f| !f.is_empty());
    std::panic::set_hook(Box::new(|_| {}));
    let tests: Vec<(&str, Box<dyn Fn() -> DynamicValue>)> = vec![
"##,
    );
    for t in tests {
        h.push_str(&format!(
            "        (\"{t}\", Box::new(|| __OxTestOut::__ox_test_out({t}()))),\n"
        ));
    }
    h.push_str(
        r##"    ];
    for (name, f) in tests.iter() {
        if let Some(flt) = &filter {
            if !name.contains(flt.as_str()) {
                continue;
            }
        }
        print!("\u{1}OXT-START {}\u{1}", name);
        let _ = std::io::stdout().flush();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f()));
        let verdict = match r {
            Ok(DynamicValue::Enum(ref n, ref v, ref p)) if n == "Result" && v == "Err" => {
                format!("FAIL returned Err: {}", p[0].to_string())
            }
            Ok(_) => "PASS".to_string(),
            Err(e) => {
                let msg = if let Some(s) = e.downcast_ref::<String>() {
                    s.clone()
                } else if let Some(s) = e.downcast_ref::<&str>() {
                    s.to_string()
                } else {
                    "test panicked".to_string()
                };
                format!("FAIL {}", msg)
            }
        };
        print!("\u{1}OXT-END {} {}\u{1}", name, verdict.replace('\u{1}', " "));
        let _ = std::io::stdout().flush();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let run = || { __ox_set_stack_base(); __ox_test_run_all(); };
    match std::thread::Builder::new().stack_size(1 << 30).spawn(run) {
        Ok(handle) => {
            if handle.join().is_err() {
                std::process::exit(101);
            }
        }
        Err(_) => __ox_test_run_all(),
    }
}
#[cfg(target_arch = "wasm32")]
fn main() { __ox_test_run_all(); }
"##,
    );
    h
}

/// Parses the harness's stdout into per-test outcomes. A test that started but
/// never finished (it called `exit`, aborted or crashed) is a failure, and the
/// tests after it are reported as not run.
fn parse_test_stdout(stdout: &str, expected: &[String], filter: Option<&str>, exit_note: &str) -> Vec<TestOutcome> {
    let mut outcomes: Vec<TestOutcome> = Vec::new();
    let mut current: Option<(String, String)> = None; // (name, output so far)
    for (i, seg) in stdout.split('\u{1}').enumerate() {
        if i % 2 == 0 {
            if let Some((_, out)) = current.as_mut() {
                out.push_str(seg);
            }
            continue;
        }
        if let Some(name) = seg.strip_prefix("OXT-START ") {
            current = Some((name.to_string(), String::new()));
        } else if let Some(rest) = seg.strip_prefix("OXT-END ") {
            let (name, verdict) = rest.split_once(' ').unwrap_or((rest, ""));
            let out = current.take().map(|(_, o)| o).unwrap_or_default();
            let (passed, message) = match verdict.strip_prefix("FAIL ") {
                Some(m) => (false, m.to_string()),
                None => (true, String::new()),
            };
            outcomes.push(TestOutcome { name: name.to_string(), passed, message, output: out });
        }
    }
    if let Some((name, out)) = current {
        outcomes.push(TestOutcome {
            name,
            passed: false,
            message: format!("the test process ended before the test finished ({exit_note})"),
            output: out,
        });
    }
    let ran: HashSet<&str> = outcomes.iter().map(|o| o.name.as_str()).collect();
    let missing: Vec<TestOutcome> = expected
        .iter()
        .filter(|n| filter.is_none_or(|f| n.contains(f)) && !ran.contains(n.as_str()))
        .map(|n| TestOutcome {
            name: n.clone(),
            passed: false,
            message: "not run: an earlier test ended the process".to_string(),
            output: String::new(),
        })
        .collect();
    outcomes.extend(missing);
    outcomes
}

/// Compiles and runs the tests of one `.ox` file. `Err` is a compile error.
pub fn run_tests_file(path: &Path, filter: Option<&str>) -> Result<Vec<TestOutcome>, String> {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let (rust, tests) = compile_tests_file(path)?;
    if tests.is_empty() {
        return Ok(Vec::new());
    }
    let work_dir = std::env::temp_dir().join("oxidized_test");
    std::fs::create_dir_all(&work_dir).map_err(|e| e.to_string())?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("tests");
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let unique = format!("{}_{}_{}", stem, std::process::id(), n);
    let rs_path = work_dir.join(format!("{unique}.rs"));
    let bin_path = work_dir.join(format!("_ox_bin_{unique}"));
    std::fs::write(&rs_path, standalone_crate(&rust)).map_err(|e| e.to_string())?;
    // Warnings in generated code are noise here; rustc's output is shown only if the build fails.
    let built = Command::new("rustc")
        .arg(&rs_path)
        .arg("-o")
        .arg(&bin_path)
        .arg("-A")
        .arg("warnings")
        .output()
        .map_err(|e| e.to_string())?;
    if !built.status.success() {
        return Err(format!(
            "rustc failed compiling the generated test program for '{}':
{}",
            path.display(),
            String::from_utf8_lossy(&built.stderr)
        ));
    }
    let out = Command::new(&bin_path)
        .env("OX_TEST_FILTER", filter.unwrap_or(""))
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&rs_path);
    let _ = std::fs::remove_file(&bin_path);
    let note = match out.status.code() {
        Some(c) => format!("exit code {c}"),
        None => "killed by a signal".to_string(),
    };
    Ok(parse_test_stdout(&String::from_utf8_lossy(&out.stdout), &tests, filter, &note))
}

/// Parse and check a source without file imports (used by LSP).
/// Returns the parsed AST if successful, or an error string.
/// Parses without checking: enough for an outline of a file that has type errors.
pub fn parse_for_outline(source: &str) -> Result<Vec<crate::ast::Stmt>, String> {
    parse_source(source)
}

pub fn parse_and_check_for_lsp(source: &str) -> Result<Vec<crate::ast::Stmt>, String> {
    let mut program = parse_source(source)?;
    drop_mocks(&mut program);
    check_program(&mut program)?;
    Ok(program)
}

#[cfg(test)]
mod source_context_tests {
    use super::*;

    #[test]
    fn adds_an_excerpt_with_a_caret() {
        let src = "fn main() {\n    let x: Int = \"hi\"\n}";
        let got = with_source_context("type error: nope at line 2, col 5", src);
        assert!(got.contains("--> 2:5"), "{got}");
        assert!(got.contains("2 |     let x: Int = \"hi\""), "{got}");
        assert!(got.contains("|     ^^^"), "{got}");
    }

    #[test]
    fn lines_without_a_location_pass_through() {
        assert_eq!(with_source_context("rustc failed", "x"), "rustc failed");
    }

    #[test]
    fn out_of_range_lines_are_ignored() {
        assert_eq!(with_source_context("bad at line 9, col 1", "x"), "bad at line 9, col 1");
    }
}
