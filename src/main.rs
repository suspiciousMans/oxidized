// oxidized/src/main.rs — CLI: build/run/check .ox programs.
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process;

use oxidized::pipeline;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    match args[1].as_str() {
        "build" => cmd_build(&args[2..]),
        "run" => cmd_run(&args[2..]),
        "check" => cmd_check(&args[2..]),
        // No subcommand: today's default behavior, kept working unchanged.
        _ => cmd_build(&args[1..]),
    }
}

fn print_usage() {
    eprintln!("Usage:");
    eprintln!("  oxidized <file.ox> [-o <output.rs>]        (implicit `build`)");
    eprintln!("  oxidized build <file.ox> [-o <output.rs>]  transpile to Rust");
    eprintln!("  oxidized run <file.ox>                      compile and execute");
    eprintln!("  oxidized check <file.ox>                    typecheck only");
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

fn cmd_build(args: &[String]) {
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = &args[0];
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
        (Some(format!("{}.rs", stem)), false)
    };

    let source = read_source(input);
    let rust_source = pipeline::compile(&source).unwrap_or_else(|e| {
        eprintln!(" oxidized: {}", e);
        process::exit(1);
    });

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
}

fn cmd_run(args: &[String]) {
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = &args[0];
    let source = read_source(input);
    let name = PathBuf::from(input)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program")
        .to_string();
    let work_dir = env::temp_dir().join("oxidized_run");
    match pipeline::compile_and_run(&source, &work_dir, &name) {
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!(" oxidized: {}", e);
            process::exit(1);
        }
    }
}

fn cmd_check(args: &[String]) {
    if args.is_empty() {
        print_usage();
        process::exit(1);
    }
    let input = &args[0];
    let source = read_source(input);
    match pipeline::check_only(&source) {
        Ok(()) => println!(" oxidized: no errors"),
        Err(e) => {
            eprintln!(" oxidized: {}", e);
            process::exit(1);
        }
    }
}
