// oxidized/src/main.rs — CLI: build/run/check .ox programs.
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::process;

use oxidized::pipeline;

fn main() {
    // Deeply nested source (a long `a + b + c ...` chain, thousands of nested
    // parentheses) recurses through the parser, checkers and transpiler. The OS
    // main-thread stack is about 1 MB, which is a native crash (not an error
    // message) well inside realistic input, so run the whole CLI on a thread
    // with a large reserved stack. The memory is only committed if it is used.
    let worker = std::thread::Builder::new()
        .name("oxidized".into())
        .stack_size(1 << 30)
        .spawn(real_main)
        .expect("failed to start the compiler thread");
    if worker.join().is_err() {
        process::exit(101);
    }
}

fn real_main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    // `--help` right after `oxidized` or after a command (before any file:
    // `oxidized run prog.ox --help` still hands `--help` to the program).
    let is_help = |a: &str| matches!(a, "-h" | "--help" | "help");
    let commands = ["build", "run", "check", "lint", "fmt", "test", "lsp", "repl", "doc", "init"];
    if is_help(&args[1]) || (commands.contains(&args[1].as_str()) && args.get(2).is_some_and(|a| a == "-h" || a == "--help")) {
        print_usage();
        process::exit(0);
    }

    // `-O` / `--release` right after the subcommand: optimised rustc build.
    let mut args = args;
    if args.len() > 2 && (args[2] == "-O" || args[2] == "--release") {
        args.remove(2);
        // SAFETY: single-threaded at this point, before any work starts.
        unsafe { env::set_var("OXIDIZED_OPT", "1") };
    }
    match args[1].as_str() {
        "build" => cmd_build(&args[2..]),
        "run" => cmd_run(&args[2..]),
        "check" => cmd_check(&args[2..]),
        "lint" => cmd_lint(&args[2..]),
        "fmt" => cmd_fmt(&args[2..]),
        "test" => cmd_test(&args[2..]),
        "lsp" => cmd_lsp(),
        "repl" => cmd_repl(),
        "doc" => cmd_doc(&args[2..]),
        "init" => cmd_init(&args[2..]),
        // No subcommand: today's default behavior, kept working unchanged.
        // A first word that is neither a command nor an existing file, with
        // more arguments after it, is a mistyped command (`oxidized chek a.ox`).
        word if args.len() > 2 && !word.starts_with('-') && !word.ends_with(".ox") && !std::path::Path::new(word).exists() => {
            eprintln!("oxidized: unknown command `{word}`");
            print_usage();
            process::exit(1);
        }
        _ => cmd_build(&args[1..]),
    }
}

fn print_usage() {
    eprintln!("Usage:");
    eprintln!("  oxidized <file.ox> [-o <output.rs>]        (implicit `build`)");
    eprintln!("  oxidized build <file.ox> [-o <output.rs>]  transpile to Rust");
    eprintln!("  oxidized run <file.ox> [args...]            compile and execute (args reach `args()`)");
    eprintln!("  oxidized check <file.ox> [--json]           typecheck only (--json for JSON diagnostics)");
    eprintln!("  oxidized lint [--json] [--deny-warnings] <file.ox>...  Verdigris lint (warnings only)");
    eprintln!("  oxidized fmt [--check|--write] <file.ox>... format source (stdout by default; `-` = stdin)");
    eprintln!("  oxidized test <file.ox|dir>... [--filter s] [--nocapture]  run every `fn test_*()`");
    eprintln!("  oxidized doc <file.ox>                     render `///` doc comments as markdown");
    eprintln!("  oxidized repl                              read-eval-print loop");
    eprintln!("  oxidized lsp                               language server on stdin/stdout");
    eprintln!("  oxidized init [--name <pkg>]               create ox.toml and src/lib.ox here");
    eprintln!();
    eprintln!("  -O, --release  (right after the subcommand) compile with rustc -C opt-level=3
  --wasm     with `build`: emit a .wasm module (target wasm32-wasip1)");
    eprintln!("             instead of Rust source; with `run`: compile to WASM and");
    eprintln!("             execute it under Node's WASI host instead of natively.");
}

/// Pulls `--wasm` out of `args` wherever it appears, returning the flag and
/// the remaining args in their original relative order.
fn take_wasm_flag(args: &[String]) -> (bool, Vec<String>) {
    let wasm = args.iter().any(|a| a == "--wasm");
    let rest = args.iter().filter(|a| *a != "--wasm").cloned().collect();
    (wasm, rest)
}

fn read_source(input: &str) -> String {
    if input == "-" {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf).expect("reading stdin");
        buf
    } else {
        fs::read_to_string(input).unwrap_or_else(|e| {
            eprintln!(" oxidized: cannot read '{}': {}", input, e);
            process::exit(1);
        })
    }
}

/// Prints a failed compile, with a source excerpt under each located error.
/// `input` is the file path (or `-` for stdin, whose text is `stdin_source`).
fn report_error(e: &str, input: &str, stdin_source: Option<&str>) {
    let source = match stdin_source {
        Some(s) => s.to_string(),
        None => fs::read_to_string(input).unwrap_or_default(),
    };
    eprintln!(" oxidized: {}", pipeline::with_source_context(e, &source));
}

fn cmd_build(args: &[String]) {
    let (wasm, args) = take_wasm_flag(args);
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = &args[0];
    let default_ext = if wasm { "wasm" } else { "rs" };
    let (output_path, stdout) = if args.len() >= 2 && args[1] == "-o" {
        if args.len() < 3 {
            eprintln!(" oxidized: -o requires an output path");
            process::exit(1);
        }
        (Some(args[2].clone()), false)
    } else if input == "-" {
        (None, true)
    } else {
        let stem = input.rsplit_once('.').map(|(s, _)| s).unwrap_or(input);
        (Some(format!("{}.{}", stem, default_ext)), false)
    };

    let stdin_source = (input == "-").then(|| read_source(input));
    let result = match &stdin_source {
        Some(src) => pipeline::compile(src),
        None => pipeline::compile_file(std::path::Path::new(input)),
    };
    let rust_source = result.unwrap_or_else(|e| {
        report_error(&e, input, stdin_source.as_deref());
        process::exit(1);
    });

    if !wasm {
        if stdout {
            io::stdout()
                .write_all(rust_source.as_bytes())
                .expect("writing stdout");
        } else if let Some(ref path) = output_path {
            match fs::write(path, &rust_source) {
                Ok(_) => println!(" oxidized: wrote {}", path),
                Err(e) => {
                    eprintln!(" oxidized: cannot write '{}': {}", path, e);
                    process::exit(1);
                }
            }
        }
        return;
    }

    // --wasm: rustc needs a real .rs file on disk to compile from, so stage
    // one in a scratch dir regardless of where the final .wasm module goes.
    // Per-process, so concurrent builds can't clobber each other's files.
    let work_dir = env::temp_dir().join(format!("oxidized_build_wasm_{}", process::id()));
    fs::create_dir_all(&work_dir).unwrap_or_else(|e| {
        eprintln!(" oxidized: cannot create scratch dir: {}", e);
        process::exit(1);
    });
    let rs_path = work_dir.join("build.rs");
    fs::write(&rs_path, &rust_source).unwrap_or_else(|e| {
        eprintln!(" oxidized: cannot write scratch file: {}", e);
        process::exit(1);
    });

    // Always compile to a scratch path, never straight to `output_path` —
    // rustc treats a literal "-o -" as "write to stdout" itself, which
    // would race with (and corrupt around) our own status message below;
    // routing the bytes ourselves keeps "-" a literal filename for `-o`,
    // matching the non-wasm branch above.
    let wasm_scratch_path = work_dir.join("build.wasm");
    let status = pipeline::rustc_compile_wasm(&rs_path, &wasm_scratch_path).unwrap_or_else(|e| {
        eprintln!(" oxidized: failed to run rustc: {}", e);
        process::exit(1);
    });
    if !status.success() {
        eprintln!(" oxidized: rustc failed compiling to wasm32-wasip1 (is it installed? `rustup target add wasm32-wasip1`)");
        process::exit(1);
    }
    let bytes = fs::read(&wasm_scratch_path).expect("reading compiled wasm module");
    fs::remove_dir_all(&work_dir).ok();

    if stdout {
        io::stdout().write_all(&bytes).expect("writing stdout");
    } else {
        let path = output_path.unwrap();
        match fs::write(&path, &bytes) {
            Ok(_) => println!(" oxidized: wrote {}", path),
            Err(e) => {
                eprintln!(" oxidized: cannot write '{}': {}", path, e);
                process::exit(1);
            }
        }
    }
}

fn cmd_run(args: &[String]) {
    let (wasm, args) = take_wasm_flag(args);
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = &args[0];
    // Everything after the file (optionally after a `--`) goes to the program.
    let rest = &args[1..];
    pipeline::set_program_args(rest.strip_prefix(&["--".to_string()]).unwrap_or(rest).to_vec());
    pipeline::set_program_name(input.clone());
    // One directory per `oxidized run` process: the generated files are named
    // after the source file's stem, so two runs sharing a directory (two
    // `main.ox` in different folders) overwrote each other's binary.
    let root = env::temp_dir().join(if wasm { "oxidized_run_wasm" } else { "oxidized_run" });
    prune_stale_run_dirs(&root);
    let work_dir = root.join(process::id().to_string());
    let stdin_source = (input == "-").then(|| read_source(input));
    let result = match (input.as_str(), wasm) {
        ("-", false) => pipeline::compile_and_run_source(stdin_source.as_deref().unwrap(), &work_dir, "program"),
        ("-", true) => pipeline::compile_and_run_source_wasm(stdin_source.as_deref().unwrap(), &work_dir, "program"),
        (_, false) => pipeline::compile_and_run_file(std::path::Path::new(input), &work_dir),
        (_, true) => pipeline::compile_and_run_file_wasm(std::path::Path::new(input), &work_dir),
    };
    // `process::exit` skips destructors, so clean up explicitly.
    let _ = fs::remove_dir_all(&work_dir);
    match result {
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(e) => {
            report_error(&e, input, stdin_source.as_deref());
            process::exit(1);
        }
    }
}

/// Removes per-process run directories left behind by runs that were killed
/// before they could clean up (their process id is no longer alive).
fn prune_stale_run_dirs(root: &std::path::Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        // Only on Linux can liveness be checked cheaply; elsewhere leave them.
        if cfg!(target_os = "linux") && !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// `oxidized lint [--json] [--deny-warnings] <file>...` — Verdigris, the fast
/// parse-only lint pass. Exits 1 only with `--deny-warnings` and findings.
fn cmd_lint(args: &[String]) {
    let json = args.iter().any(|a| a == "--json");
    let deny = args.iter().any(|a| a == "--deny-warnings");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if files.is_empty() {
        print_usage();
        process::exit(1);
    }
    let mut report = oxidized::diagnostics::DiagnosticReport::new();
    for f in files {
        let src = read_source(f);
        report.diagnostics.extend(oxidized::verdigris::lint_source(&src, f).diagnostics);
    }
    if json {
        println!("{}", report.to_json().unwrap_or_default());
    } else {
        for d in &report.diagnostics {
            println!("{}:{}:{}: warning: {}", d.file, d.line, d.col, d.message);
        }
        if report.diagnostics.is_empty() {
            println!(" verdigris: no findings");
        }
    }
    if deny && !report.diagnostics.is_empty() {
        process::exit(1);
    }
}

fn cmd_check(args: &[String]) {
    let json = args.iter().any(|a| a == "--json");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    
    if files.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = files[0];
    let stdin_source = (input.as_str() == "-").then(|| read_source(input));
    let result = match &stdin_source {
        Some(src) => pipeline::check_only(src),
        None => pipeline::check_file(std::path::Path::new(input)),
    };
    
    if json {
        // Output JSON diagnostics.
        let report = match result {
            Ok(()) => oxidized::diagnostics::DiagnosticReport::new(),
            Err(e) => oxidized::diagnostics::diagnostics_from_error(&e, input),
        };
        match report.to_json() {
            Ok(json_str) => {
                io::stdout()
                    .write_all(json_str.as_bytes())
                    .expect("writing JSON to stdout");
                io::stdout().write_all(b"\n").ok();
            }
            Err(e) => {
                eprintln!(" oxidized: JSON serialization failed: {}", e);
                process::exit(1);
            }
        }
        // Exit with 0 for empty diagnostics, 1 if there were errors.
        if !report.diagnostics.is_empty() {
            process::exit(1);
        }
    } else {
        match result {
            Ok(()) => println!(" oxidized: no errors"),
            Err(e) => {
                report_error(&e, input, stdin_source.as_deref());
                process::exit(1);
            }
        }
    }
}

/// `oxidized fmt`: prints formatted source (default), rewrites files (`--write`/`-w`),
/// or exits 1 if any file is not already formatted (`--check`).
fn cmd_fmt(args: &[String]) {
    let check = args.iter().any(|a| a == "--check");
    let write = args.iter().any(|a| a == "--write" || a == "-w");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--") && *a != "-w").collect();
    if files.is_empty() || (check && write) {
        print_usage();
        process::exit(1);
    }
    let mut unformatted = false;
    for input in files {
        let source = read_source(input);
        let formatted = oxidized::fmt::format_source(&source).unwrap_or_else(|e| {
            report_error(&e, input, Some(&source));
            process::exit(2);
        });
        if check {
            if formatted != source {
                eprintln!(" oxidized: {} is not formatted", input);
                unformatted = true;
            }
        } else if write && input != "-" {
            if formatted != source {
                fs::write(input, &formatted).unwrap_or_else(|e| {
                    eprintln!(" oxidized: cannot write '{}': {}", input, e);
                    process::exit(1);
                });
            }
        } else {
            io::stdout().write_all(formatted.as_bytes()).expect("writing stdout");
        }
    }
    if unformatted {
        process::exit(1);
    }
}

/// Collects `test_*.ox` / `*_test.ox` files under `dir`, recursively.
fn collect_test_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_test_files(&p, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".ox") && (name.starts_with("test_") || name.ends_with("_test.ox")) {
                out.push(p);
            }
        }
    }
}

/// `oxidized test <file.ox|dir>... [--filter substr] [--nocapture]`
fn cmd_test(args: &[String]) {
    let mut filter: Option<String> = None;
    let mut nocapture = false;
    let mut paths: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--filter" => {
                i += 1;
                match args.get(i) {
                    Some(f) => filter = Some(f.clone()),
                    None => {
                        eprintln!(" oxidized: --filter needs a value");
                        process::exit(1);
                    }
                }
            }
            "--nocapture" => nocapture = true,
            other => paths.push(other.to_string()),
        }
        i += 1;
    }
    if paths.is_empty() {
        print_usage();
        process::exit(1);
    }
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for p in &paths {
        let path = std::path::Path::new(p);
        if path.is_dir() {
            collect_test_files(path, &mut files);
        } else {
            files.push(path.to_path_buf());
        }
    }
    files.sort();
    if files.is_empty() {
        eprintln!(" oxidized: no test files found (looked for test_*.ox and *_test.ox)");
        process::exit(1);
    }
    let multi = files.len() > 1;
    let (mut passed, mut failed) = (0usize, 0usize);
    for f in &files {
        match pipeline::run_tests_file(f, filter.as_deref()) {
            Err(e) => {
                report_error(&e, &f.display().to_string(), None);
                failed += 1;
            }
            Ok(outcomes) if outcomes.is_empty() => {
                if !multi {
                    eprintln!(" oxidized: no tests ran in {} (looking for `fn test_*()` with no parameters)", f.display());
                }
            }
            Ok(outcomes) => {
                if multi {
                    println!("{}", f.display());
                }
                for o in &outcomes {
                    if o.passed {
                        passed += 1;
                        println!("  PASS {}", o.name);
                    } else {
                        failed += 1;
                        println!("  FAIL {}", o.name);
                        println!("       {}", o.message);
                    }
                    if (nocapture || !o.passed) && !o.output.trim().is_empty() {
                        for line in o.output.trim_end().lines() {
                            println!("       | {line}");
                        }
                    }
                }
            }
        }
    }
    println!("\n{passed} passed, {failed} failed");
    if failed > 0 {
        process::exit(1);
    }
}

/// `oxidized lsp`: start the Language Server Protocol server.
fn cmd_lsp() {
    let mut server = oxidized::lsp::LanguageServer::new();
    if let Err(e) = server.run() {
        eprintln!(" oxidized LSP: {}", e);
        process::exit(1);
    }
}

/// `oxidized repl`: start the read-eval-print loop.
fn cmd_repl() {
    let mut repl = oxidized::repl::Repl::new();
    if let Err(e) = repl.run() {
        eprintln!(" oxidized REPL: {}", e);
        process::exit(1);
    }
}

/// `oxidized doc <file.ox>`: extract and render `///` doc comments as markdown.
fn cmd_doc(args: &[String]) {
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = &args[0];
    let source = read_source(input);

    // Try to parse and extract documentation.
    match oxidized::pipeline::parse_and_check_for_lsp(&source) {
        Ok(program) => {
            let markdown = oxidized::docgen::generate_markdown(&program, &source);
            io::stdout()
                .write_all(markdown.as_bytes())
                .expect("writing markdown to stdout");
        }
        Err(e) => {
            report_error(&e, input, Some(&source));
            process::exit(1);
        }
    }
}

/// `oxidized init [--name <pkg>]`: scaffold a new project with ox.toml and src/ directory.
fn cmd_init(args: &[String]) {
    let mut pkg_name = String::from("myproject");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--name" => {
                i += 1;
                if let Some(name) = args.get(i) {
                    pkg_name = name.clone();
                } else {
                    eprintln!(" oxidized: --name requires a value");
                    process::exit(1);
                }
            }
            _ => {
                eprintln!(" oxidized: unknown argument: {}", args[i]);
                process::exit(1);
            }
        }
        i += 1;
    }

    if pkg_name.is_empty() || !pkg_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        eprintln!(" oxidized: invalid package name {pkg_name:?}: use letters, digits, `_` and `-`");
        process::exit(1);
    }

    // Create src/ directory.
    if let Err(e) = fs::create_dir("src") {
        eprintln!(" oxidized: cannot create src/: {}", e);
        process::exit(1);
    }

    // Create src/lib.ox (empty library file).
    let lib_ox = "// Library for ".to_string() + &pkg_name + "\n";
    if let Err(e) = fs::write("src/lib.ox", &lib_ox) {
        eprintln!(" oxidized: cannot create src/lib.ox: {}", e);
        process::exit(1);
    }

    // Create ox.toml.
    let manifest = format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\n\n[dependencies]\n",
        pkg_name
    );
    if let Err(e) = fs::write("ox.toml", &manifest) {
        eprintln!(" oxidized: cannot create ox.toml: {}", e);
        process::exit(1);
    }

    println!(" oxidized: created package '{}' with ox.toml and src/lib.ox", pkg_name);
}
