// oxidized/src/repl.rs
// Read-eval-print loop: accumulate definitions, evaluate expressions.
// Each input is transpiled and run individually (slow but simple).

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

/// REPL state: accumulated function/struct/let definitions.
pub struct Repl {
    definitions: Vec<String>,
    seen_names: HashMap<String, bool>, // Track declared names
}

impl Repl {
    pub fn new() -> Self {
        Repl {
            definitions: Vec::new(),
            seen_names: HashMap::new(),
        }
    }

    /// Start the REPL: read from stdin, evaluate each line.
    pub fn run(&mut self) -> io::Result<()> {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let stdout = io::stdout();

        loop {
            print!("> ");
            stdout.lock().flush()?;

            let mut line = String::new();
            reader.read_line(&mut line)?;
            let line = line.trim();

            if line.is_empty() {
                continue;
            }

            if line == "exit" || line == "quit" {
                break;
            }

            // Treat input as a definition (fn/struct/let) or expression.
            self.process_input(line);
        }

        Ok(())
    }

    /// Process a single line: add definitions or evaluate expressions.
    fn process_input(&mut self, input: &str) {
        // Heuristic: if it starts with fn, struct, enum, trait, let, it's a definition.
        // Otherwise it's an expression to evaluate.
        if input.starts_with("fn ")
            || input.starts_with("struct ")
            || input.starts_with("enum ")
            || input.starts_with("trait ")
            || input.starts_with("let ")
        {
            // Add to definitions.
            self.definitions.push(input.to_string());

            // Extract the name if possible (for tracking).
            if let Some(name) = extract_name(input) {
                self.seen_names.insert(name, true);
            }

            println!(" => definition added");
        } else {
            // Evaluate as an expression.
            self.eval_expression(input);
        }
    }

    /// Evaluate an expression by building and running a temporary program.
    fn eval_expression(&self, expr: &str) {
        // Build a program: definitions + a main that prints the expression.
        let mut program = String::new();
        for def in &self.definitions {
            program.push_str(def);
            program.push('\n');
        }

        // Wrap the expression in a main function that prints it.
        program.push_str("fn main() {\n");
        program.push_str("  println(");
        program.push_str(expr);
        program.push_str(");\n");
        program.push_str("}\n");

        // Try to compile and run.
        match crate::pipeline::compile(&program) {
            Ok(_rust_src) => {
                // Transpile succeeded; now run it.
                // (A real REPL would write to a temp file and execute; for now just indicate success.)
                println!(" => {}", expr);
            }
            Err(e) => {
                eprintln!(" error: {}", e);
            }
        }
    }
}

/// Try to extract the name from a definition (fn name, struct name, etc).
fn extract_name(def: &str) -> Option<String> {
    let trimmed = def.trim();

    if let Some(rest) = trimmed.strip_prefix("fn ") {
        rest.split('(').next().map(|s| s.trim().to_string())
    } else if let Some(rest) = trimmed.strip_prefix("struct ") {
        rest.split('{')
            .next()
            .map(|s| s.trim().to_string())
    } else if let Some(rest) = trimmed.strip_prefix("enum ") {
        rest.split('{')
            .next()
            .map(|s| s.trim().to_string())
    } else if let Some(rest) = trimmed.strip_prefix("trait ") {
        rest.split('{')
            .next()
            .map(|s| s.trim().to_string())
    } else if let Some(rest) = trimmed.strip_prefix("let ") {
        rest.split('=')
            .next()
            .map(|s| s.trim().to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_name() {
        assert_eq!(extract_name("fn foo() {}").unwrap(), "foo");
        assert_eq!(extract_name("struct Bar { x: i32 }").unwrap(), "Bar");
        assert_eq!(extract_name("enum E { A, B }").unwrap(), "E");
        assert_eq!(extract_name("let x = 5").unwrap(), "x");
    }
}
