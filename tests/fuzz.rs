// Simple property-based testing without external fuzzing crates.
// Generates random token sequences and verifies the lexer/parser don't crash.

use oxidized::lexer;
use oxidized::parser::Parser;
use rand::Rng;

const TOKENS: &[&str] = &[
    "fn", "let", "if", "else", "while", "for", "return", "break", "continue",
    "struct", "enum", "impl", "match", "import", "in",
    "(", ")", "{", "}", "[", "]", ",", ":", ";", "=", "==", "!=", "<", ">", 
    "<=", ">=", "+", "-", "*", "/", "&&", "||", "!",
    "x", "y", "foo", "bar", "main", "0", "1", "42", "3.14", "\"hello\"", "'c'",
    // newer syntax: ranges, tuples, traits, const/native fns, casts, interpolation
    "..", ".", "trait", "native", "const", "as", "Box", "<", "_", "=>", "::",
    "\"a{x}b\"", "\"{{\"", "\"{\"", "(1, 2)", "int", "str", "args", "None",
];

fn generate_random_source(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| TOKENS[rng.gen_range(0..TOKENS.len())])
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn fuzz_lexer_doesnt_crash() {
    for i in 0..1000 {
        let source = generate_random_source(i % 50 + 5);
        // Should either lex successfully or return Err, never panic
        let _ = lexer::tokenize(&source);
    }
}

#[test]
fn fuzz_parser_doesnt_crash() {
    for i in 0..500 {
        let source = format!("fn main() {{ {} }}", generate_random_source(i % 20 + 3));
        if let Ok(tokens) = lexer::tokenize(&source) {
            let mut parser = Parser::new(&tokens);
            // Should either parse or return Err, never panic
            let _ = parser.parse_program();
        }
    }
}

#[test]
fn fuzz_arithmetic_expressions() {
    // Test that random arithmetic expressions evaluate without crashing
    for _ in 0..1000 {
        let mut rng = rand::thread_rng();
        let a = rng.gen_range(0..100);
        let b = rng.gen_range(0..100);
        let op = ["+", "-", "*", "/"][rng.gen_range(0..4)];
        
        let source = format!("fn main() {{ print({} {} {}) }}", a, op, b);
        assert!(lexer::tokenize(&source).is_ok());
    }
}

// ---------------------------------------------------------------------
// Whole-pipeline robustness: whatever the input, `pipeline::compile`
// (lex -> parse -> typecheck -> transpile) must return Ok or Err — a panic
// anywhere is a compiler bug.
// ---------------------------------------------------------------------

use oxidized::pipeline;

/// Iteration count; raise it with `FUZZ_ROUNDS=50000 cargo test --test fuzz`
/// for a longer soak.
fn fuzz_rounds(default: usize) -> usize {
    std::env::var("FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Compiles `source`, returning the panic message if the compiler panicked.
fn compile_panic_message(source: &str) -> Option<String> {
    let src = source.to_string();
    // Silence the default hook so thousands of expected-Err inputs stay quiet;
    // failures are reported once, with their input, by the caller.
    std::panic::catch_unwind(move || {
        let _ = pipeline::compile(&src);
    })
    .err()
    .map(|p| {
        p.downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_else(|| "<non-string panic>".into())
    })
}

/// Panic messages seen so far, with the shortest input that caused each.
#[derive(Default)]
struct Failures(std::collections::BTreeMap<String, String>);

impl Failures {
    fn check(&mut self, source: &str) {
        if let Some(msg) = compile_panic_message(source) {
            let entry = self.0.entry(msg).or_insert_with(|| source.to_string());
            if source.len() < entry.len() {
                *entry = source.to_string();
            }
        }
    }

    fn assert_none(self) {
        if self.0.is_empty() {
            return;
        }
        let report: Vec<String> = self.0.iter().map(|(m, s)| format!("panic: {m}\n--- input ---\n{s}\n")).collect();
        panic!("the compiler panicked ({} distinct):\n{}", report.len(), report.join("\n"));
    }
}

#[test]
fn fuzz_pipeline_on_token_soup() {
    let mut failures = Failures::default();
    for i in 0..fuzz_rounds(1500) {
        let source = format!("fn main() {{ {} }}", generate_random_source(i % 25 + 3));
        failures.check(&source);
    }
    failures.assert_none();
}

/// Splits `source` into rough tokens (words, numbers, single punctuation,
/// whitespace runs) so mutations stay near valid programs.
fn pieces(source: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in source.chars() {
        if c.is_alphanumeric() || c == '_' {
            cur.push(c);
        } else {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(c.to_string());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[test]
fn fuzz_pipeline_on_mutated_example_programs() {
    let mut rng = rand::thread_rng();
    let mut corpus: Vec<String> = Vec::new();
    for entry in std::fs::read_dir("examples").unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("ox") {
            corpus.push(std::fs::read_to_string(path).unwrap());
        }
    }
    assert!(!corpus.is_empty());
    let mut failures = Failures::default();
    for round in 0..fuzz_rounds(1500) {
        let base = &corpus[round % corpus.len()];
        let mut parts = pieces(base);
        for _ in 0..rng.gen_range(1..=4) {
            if parts.is_empty() {
                break;
            }
            let i = rng.gen_range(0..parts.len());
            match rng.gen_range(0..4) {
                0 => {
                    parts.remove(i);
                }
                1 => {
                    let dup = parts[i].clone();
                    parts.insert(i, dup);
                }
                2 => {
                    let j = rng.gen_range(0..parts.len());
                    parts.swap(i, j);
                }
                _ => parts[i] = TOKENS[rng.gen_range(0..TOKENS.len())].to_string(),
            }
        }
        failures.check(&parts.concat());
    }
    failures.assert_none();
}
