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
