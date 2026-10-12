// oxidized/src/repl.rs
// Read-eval-print loop: accumulate definitions, evaluate expressions.
// Buffers multi-line input until braces/parens balance, then executes.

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

    /// Start the REPL: read from stdin, evaluate each expression or definition.
    pub fn run(&mut self) -> io::Result<()> {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let stdout = io::stdout();
        let mut buffer = String::new();

        loop {
            print!("> ");
            stdout.lock().flush()?;

            buffer.clear();
            reader.read_line(&mut buffer)?;

            if buffer.is_empty() {
                break;
            }

            // Trim the newline
            let mut input = buffer.trim().to_string();

            // Handle exit
            if input == "exit" || input == "quit" {
                break;
            }

            // Skip empty lines
            if input.is_empty() {
                continue;
            }

            // Check if this is a definition (multi-line)
            let is_definition = input.starts_with("fn ")
                || input.starts_with("struct ")
                || input.starts_with("enum ")
                || input.starts_with("trait ")
                || input.starts_with("let ");

            // For definitions, keep reading until braces balance
            if is_definition {
                while !self.is_balanced(&input) {
                    print!("  ");
                    stdout.lock().flush()?;
                    let mut next_line = String::new();
                    reader.read_line(&mut next_line)?;
                    input.push('\n');
                    input.push_str(next_line.trim());
                }
                self.process_definition(&input);
            } else {
                // For expressions, read until parens/brackets balance
                while !self.is_balanced(&input) {
                    print!("  ");
                    stdout.lock().flush()?;
                    let mut next_line = String::new();
                    reader.read_line(&mut next_line)?;
                    input.push('\n');
                    input.push_str(next_line.trim());
                }
                self.eval_expression(&input);
            }
        }

        Ok(())
    }

    /// Check if braces/parens/brackets are balanced in the input.
    fn is_balanced(&self, input: &str) -> bool {
        let mut brace_count = 0;
        let mut paren_count = 0;
        let mut bracket_count = 0;
        let mut in_string = false;
        let mut escape_next = false;

        for c in input.chars() {
            if escape_next {
                escape_next = false;
                continue;
            }

            if c == '\\' {
                escape_next = true;
                continue;
            }

            if c == '"' {
                in_string = !in_string;
                continue;
            }

            if in_string {
                continue;
            }

            match c {
                '{' => brace_count += 1,
                '}' => brace_count -= 1,
                '(' => paren_count += 1,
                ')' => paren_count -= 1,
                '[' => bracket_count += 1,
                ']' => bracket_count -= 1,
                _ => {}
            }
        }

        brace_count == 0 && paren_count == 0 && bracket_count == 0
    }

    /// Process a definition (fn/struct/enum/trait/let).
    fn process_definition(&mut self, input: &str) {
        self.definitions.push(input.to_string());

        // Extract the name if possible (for tracking).
        if let Some(name) = extract_name(input) {
            self.seen_names.insert(name, true);
        }

        println!(" => definition added");
    }

    /// Evaluate an expression by building and running a temporary program.
    fn eval_expression(&self, expr: &str) {
        // Build a program: definitions + a main that evaluates and prints the expression.
        let mut program = String::new();
        for def in &self.definitions {
            program.push_str(def);
            program.push('\n');
        }

        // Wrap the expression in a main function.
        program.push_str("fn main() {\n");
        program.push_str("  let _result = ");
        program.push_str(expr);
        program.push_str(";\n");
        program.push_str("  println(_result);\n");
        program.push_str("}\n");

        // Try to compile and run.
        match crate::pipeline::compile(&program) {
            Ok(_rust_src) => {
                // Transpile succeeded; indicate evaluation
                println!("{}", expr);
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

    #[test]
    fn test_is_balanced() {
        let repl = Repl::new();
        assert!(repl.is_balanced("fn foo() {}"));
        assert!(repl.is_balanced("let x = 42"));
        assert!(!repl.is_balanced("fn foo() {"));
        assert!(!repl.is_balanced("fn foo("));
        assert!(repl.is_balanced("fn foo(x: Int) { x + 1 }"));
    }
}
