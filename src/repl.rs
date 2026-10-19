// oxidized/src/repl.rs
// Read-eval-print loop: accumulate definitions, evaluate expressions.
// Buffers multi-line input until braces/parens balance, then executes.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

/// Printed by the generated program just before the newest input runs: what
/// precedes it is the replay of earlier inputs, which must stay silent.
const MARK: &str = "@@OX-REPL-BEGIN-7f3a91@@";

/// REPL state. Items (fn/struct/enum/trait/impl) are top-level definitions.
/// The language has no globals and every evaluation is a fresh program, so
/// state is kept as a *log* of the inputs that changed it (`let`s, assignments,
/// loops that assign, mutating method calls). Each evaluation replays the log
/// at the top of `main` and prints only what the newest input prints; an input
/// joins the log only after it ran cleanly, so a failing one can't poison the
/// session. Every evaluation transpiles and runs a whole program, so it is
/// slow (hundreds of ms), by design.
pub struct Repl {
    items: Vec<String>,
    log: Vec<String>,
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
        Repl { items: Vec::new(), log: Vec::new(), seen_names: HashMap::new(), counter: 0 }
    }

    /// The program for `tail`: items, then the replayed log, the marker, `tail`.
    fn program_with(&self, items: &[String], tail: &str) -> String {
        let mut program = String::new();
        for def in items {
            program.push_str(def);
            program.push('\n');
        }
        program.push_str("fn main() {\n");
        for l in &self.log {
            program.push_str(l);
            program.push('\n');
        }
        if !tail.is_empty() {
            program.push_str(&format!("print(\"{MARK}\")\n"));
            program.push_str(tail);
        }
        program.push_str("}\n");
        program
    }

    fn program(&self, tail: &str) -> String {
        self.program_with(&self.items, tail)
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
            let probe = self.program_with(&items, "");
            match crate::pipeline::check_only(&probe) {
                Ok(()) => {
                    self.items = items;
                    if let Some(name) = extract_name(input) {
                        self.seen_names.insert(name, true);
                    }
                }
                Err(e) => eprintln!(" error: {}", strip_locations(&e)),
            }
        } else {
            self.evaluate(input);
        }
    }

    /// Evaluates one input: a `let`, a statement (`x = 5`, a loop, a call), or
    /// an expression whose value is echoed. Input that isn't a value (`print(x)`,
    /// `x = 5`, a `for` loop) runs as a statement instead.
    fn evaluate(&mut self, input: &str) {
        let is_let = input.starts_with("let ");
        let mut tail = format!("{input}\n");
        if !is_let {
            let as_value = format!("let __repl_result = {input}\nprint(__repl_result)\n");
            if crate::pipeline::check_only(&self.program(&as_value)).is_ok() {
                tail = as_value;
            }
        }
        // Report the input as written, not the `__repl_result` wrapper.
        if let Err(e) = crate::pipeline::check_only(&self.program(&tail)) {
            eprintln!(" error: {}", strip_locations(&e));
            return;
        }
        self.counter += 1;
        let dir = std::env::temp_dir().join(format!("ox_repl_{}", std::process::id()));
        let name = format!("repl_{}", self.counter);
        match crate::pipeline::compile_and_run_source_captured(&self.program(&tail), &dir, &name) {
            Ok((status, stdout, stderr)) => {
                // Only what follows the marker belongs to this input.
                let fresh = match stdout.split_once(&format!("{MARK}\n")) {
                    Some((_, after)) => after,
                    None => "",
                };
                print!("{fresh}");
                let _ = io::stdout().flush();
                if status.success() {
                    // A `let`, an assignment (anywhere in the input) or a method
                    // call may change state: keep it for the next evaluation.
                    if is_let || changes_state(input) {
                        self.log.push(input.to_string());
                        if let Some(name) = extract_name(input) {
                            self.seen_names.insert(name, true);
                        }
                    }
                } else {
                    eprint!("{stderr}");
                    eprintln!(" error: evaluation failed");
                }
            }
            Err(e) => eprintln!(" error: {}", strip_locations(&e)),
        }
    }

    /// Check if braces/parens/brackets are balanced in the input, ignoring
    /// string contents and `#` / `//` comments.
    fn is_balanced(&self, input: &str) -> bool {
        let mut brace_count = 0;
        let mut paren_count = 0;
        let mut bracket_count = 0;
        let mut in_string = false;
        let mut escape_next = false;
        let mut in_comment = false;
        let mut prev = '\0';

        for c in input.chars() {
            if in_comment {
                if c == '\n' {
                    in_comment = false;
                }
                prev = c;
                continue;
            }
            if escape_next {
                escape_next = false;
                prev = c;
                continue;
            }

            if c == '\\' {
                escape_next = true;
                continue;
            }

            if c == '"' {
                in_string = !in_string;
                prev = c;
                continue;
            }

            if in_string {
                prev = c;
                continue;
            }

            if c == '#' || (c == '/' && prev == '/') {
                in_comment = true;
                prev = c;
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
            prev = c;
        }

        brace_count == 0 && paren_count == 0 && bracket_count == 0
    }
}

/// Removes ` at line L, col C` from each line of a diagnostic and drops the
/// source excerpt: the positions refer to the hidden program the REPL builds
/// around the input, not to anything the user typed.
fn strip_locations(err: &str) -> String {
    let mut out = Vec::new();
    for line in err.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("-->") || trimmed.starts_with('|') || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) && trimmed.contains('|') {
            continue;
        }
        match line.find(" at line ") {
            Some(i) => out.push(line[..i].to_string()),
            None => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

/// Whether running `input` could change state a later input will see: it
/// assigns somewhere, or calls a method (which may mutate its receiver).
fn changes_state(input: &str) -> bool {
    let Ok(tokens) = crate::lexer::tokenize(input) else {
        return false;
    };
    use crate::lexer::Token;
    tokens.iter().enumerate().any(|(i, t)| match t {
        Token::Assign
        | Token::PlusAssign
        | Token::MinusAssign
        | Token::StarAssign
        | Token::SlashAssign
        | Token::PercentAssign => true,
        Token::Dot => matches!((tokens.get(i + 1), tokens.get(i + 2)), (Some(Token::Ident(_)), Some(Token::LParen))),
        _ => false,
    })
}

/// Whether `input` is an assignment statement (`x = 1`, `x += 1`,
/// `xs[0] = 2`, `p.x -= 1`) rather than an expression or a comparison.
#[allow(dead_code)]
fn is_assignment(input: &str) -> bool {
    let Ok(tokens) = crate::lexer::tokenize(input) else {
        return false;
    };
    use crate::lexer::Token;
    let mut depth = 0i32;
    for t in &tokens {
        match t {
            Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
            Token::RParen | Token::RBracket | Token::RBrace => depth -= 1,
            Token::Assign
            | Token::PlusAssign
            | Token::MinusAssign
            | Token::StarAssign
            | Token::SlashAssign
            | Token::PercentAssign
                if depth == 0 =>
            {
                return true
            }
            _ => {}
        }
    }
    false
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
    fn test_is_assignment() {
        assert!(is_assignment("x = 5"));
        assert!(is_assignment("xs[0] += 1"));
        assert!(is_assignment("p.x -= 2"));
        assert!(!is_assignment("x == 5"));
        assert!(!is_assignment("print(x)"));
        assert!(!is_assignment("f(fn() { y = 1 })"));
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
