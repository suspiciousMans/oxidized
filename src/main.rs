// oxidized/src/main.rs — minimal CLI: read .ox, write .rs.
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::process;

use oxidized::lexer::tokenize;
use oxidized::parser::Parser;
use oxidized::transpiler::transpile;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: oxidized <file.ox> [-o <output.rs>]");
        eprintln!("  If -o is omitted, writes <file>.rs next to the input.");
        process::exit(1);
    }

    let input = &args[1];
    let (output_path, stdout) = if args.len() >= 3 && args[2] == "-o" {
        if args.len() < 4 {
            eprintln!(" oxidized: -o requires an output path");
            process::exit(1);
        }
        (Some(args[3].clone()), false)
    } else if input == "-" {
        (None, true)
    } else {
        let stem = input
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(input);
        (Some(format!("{}.rs", stem)), false)
    };

    let source = if input == "-" {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf).expect("reading stdin");
        buf
    } else {
        match fs::read_to_string(input) {
            Ok(s) => s,
            Err(e) => {
                eprintln!(" oxidized: cannot read '{}': {}", input, e);
                process::exit(1);
            }
        }
    };

    let tokens = tokenize(&source).unwrap_or_else(|e| {
        eprintln!(" oxidized: lex error: {}", e);
        process::exit(1);
    });
    let program = Parser::new(&tokens)
        .parse_program()
        .unwrap_or_else(|e| {
            eprintln!(" oxidized: parse error: {}", e);
            process::exit(1);
        });
    let rust_source = transpile(&program);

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
