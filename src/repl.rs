// oxidized/src/repl.rs
// Read-eval-print loop: accumulate definitions, evaluate expressions.
// Buffers multi-line input until braces/parens balance, then executes.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

/// REPL state. Items (fn/struct/enum/trait/impl) are top-level definitions;
/// `let` lines are statements replayed at the top of `main` for every
/// evaluation, because the language has no globals. Side effects in a `let`
/// therefore repeat. Every evaluation transpiles and runs a whole program, so
/// it is slow (hundreds of ms), by design.
pub struct Repl {
    items: Vec<String>,
    lets: Vec<String>,
    seen_names: HashMap<String, bool>,
    counter: usize,
}

fn is_item(input: &str) -> bool {
    ["fn ", "const fn ", "struct ", "enum ", "trait ", "impl", "import "]
        .iter()
        .any(|k| input.starts_with(k))
}

impl Repl {
    pub fn new() -> Self {
        Repl {
            items: Vec::new(),
            lets: Vec::new(),
            seen_names: HashMap::new(),
            counter: 0,
        }
    }

    fn program(&self, tail: &str) -> String {
        let mut program = String::new();
        for def in &self.items {
            program.push_str(def);
            program.push('\n');
        }
        program.push_str("fn main() {
");
        for l in &self.lets {
            program.push_str(l);
            program.push('\n');
        }
        program.push_str(tail);
        program.push_str("}
");
        program
    }

    /// Start the REPL: read from stdin, evaluate each expression or definition.
    /// Prompts are only shown when stdin is a terminal, so piped use is clean.
    pub fn run(&mut self) -> io::Result<()> {
        use std::io::IsTerminal;
        let stdin = io::stdin();
        let interactive = stdin.is_terminal();
        let mut reader = stdin.lock();
        let stdout = io::stdout();
        let mut buffer = String::new();

        loop {
            if interactive {
                print!("> ");
                stdout.lock().flush()?;
            }
            buffer.clear();
            if reader.read_line(&mut buffer)? == 0 {
                break;
            }
            let mut input = buffer.trim().to_string();
            if input == "exit" || input == "quit" {
                break;
            }
            if input.is_empty() {
                continue;
            }
            // Keep reading until braces/parens/brackets balance.
            while !self.is_balanced(&input) {
                if interactive {
                    print!("  ");
                    stdout.lock().flush()?;
                }
                let mut next_line = String::new();
                if reader.read_line(&mut next_line)? == 0 {
                    break;
                }
                input.push('\n');
                input.push_str(next_line.trim());
            }
            self.handle(&input);
            stdout.lock().flush()?;
        }
        Ok(())
    }

    fn handle(&mut self, input: &str) {
        if is_item(input) {
            let mut items = self.items.clone();
            items.push(input.to_string());
            let probe = self.with_items(&items);
            match crate::pipeline::check_only(&probe) {
                Ok(()) => {
                    self.items = items;
                    if let Some(name) = extract_name(input) {
                        self.seen_names.insert(name, true);
                    }
                }
                Err(e) => eprintln!(" error: {}", e),
            }
        } else if input.starts_with("let ") {
            let mut lets = self.lets.clone();
            lets.push(input.to_string());
            let saved = std::mem::replace(&mut self.lets, lets);
            match crate::pipeline::check_only(&self.program("")) {
                Ok(()) => {
                    if let Some(name) = extract_name(input) {
                        self.seen_names.insert(name, true);
                    }
                }
                Err(e) => {
                    self.lets = saved;
                    eprintln!(" error: {}", e);
                }
            }
        } else {
            self.eval_expression(input);
        }
    }

    fn with_items(&self, items: &[String]) -> String {
        let mut program = String::new();
        for def in items {
            program.push_str(def);
            program.push('\n');
        }
        program.push_str("fn main() {
");
        for l in &self.lets {
            program.push_str(l);
            program.push('\n');
        }
        program.push_str("}
");
        program
    }

    /// Evaluate an expression by compiling and running a temporary program.
    fn eval_expression(&mut self, expr: &str) {
        let tail = format!("let __repl_result = {}
print(__repl_result)
", expr);
        let program = self.program(&tail);
        if let Err(e) = crate::pipeline::check_only(&program) {
            eprintln!(" error: {}", e);
            return;
        }
        self.counter += 1;
        let dir = std::env::temp_dir().join(format!("ox_repl_{}", std::process::id()));
        let name = format!("repl_{}", self.counter);
        match crate::pipeline::compile_and_run_source(&program, &dir, &name) {
            Ok(status) if status.success() => {}
            Ok(_) => eprintln!(" error: evaluation failed"),
            Err(e) => eprintln!(" error: {}", e),
        }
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
