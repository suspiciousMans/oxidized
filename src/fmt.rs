// oxidized/src/fmt.rs — `oxidized fmt`: a deterministic, idempotent source formatter.
//
// Design (token-stream layout normalizer, not an AST printer):
//   * The language has no significant newlines or indentation (statements are
//     separated by the token grammar; the only line rule is `return if`, which
//     we preserve), and the real lexer discards comments. Printing from the AST
//     would therefore lose comments and blank-line structure, so instead we
//     re-scan the source with a trivia-preserving scanner, keep every token
//     verbatim (strings and numbers are copied byte for byte), keep the
//     author's line breaks (runs of blank lines collapse to one), and
//     normalize indentation (4 spaces per open `{ ( [`, +1 on continuation
//     lines), intra-line spacing, trailing whitespace and the final newline.
//   * Safety net: before returning, the output is re-lexed and must produce
//     exactly the same token stream as the input (and the same `return`/`if`
//     line relation). If not, formatting is refused rather than emitting
//     something with different meaning.
//   * Input must parse; invalid programs are reported, never reformatted.
use crate::lexer::{tokenize, tokenize_with_spans, Token};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Word,
    Str,
    Punct,
    Comment,
}

#[derive(Debug, Clone)]
struct Tok {
    text: String,
    kind: Kind,
    /// Newlines in the whitespace gap before this token.
    nl: usize,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

const PUNCT2: [&str; 14] = [
    "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "%=", "->", "=>", "&&", "||", "::",
];

fn scan(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks = Vec::new();
    let mut pos = 0;
    let mut nl = 0;
    while pos < chars.len() {
        let c = chars[pos];
        if c == '\n' {
            nl += 1;
            pos += 1;
        } else if c.is_whitespace() {
            pos += 1;
        } else if c == '#' || (c == '/' && chars.get(pos + 1) == Some(&'/')) {
            let start = pos;
            while pos < chars.len() && chars[pos] != '\n' {
                pos += 1;
            }
            let text: String = chars[start..pos].iter().collect();
            toks.push(Tok { text: text.trim_end().to_string(), kind: Kind::Comment, nl });
            nl = 0;
        } else if c == '"' {
            let start = pos;
            pos += 1;
            while pos < chars.len() && chars[pos] != '"' {
                if chars[pos] == '\\' {
                    pos += 1;
                } else if chars[pos] == '{' && chars.get(pos + 1) != Some(&'{') {
                    // interpolation: copy through the matching `}` (nested strings included)
                    let mut depth = 0usize;
                    while pos < chars.len() {
                        let d = chars[pos];
                        pos += 1;
                        match d {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            '"' => {
                                while pos < chars.len() && chars[pos] != '"' {
                                    if chars[pos] == '\\' {
                                        pos += 1;
                                    }
                                    pos += 1;
                                }
                                pos += 1;
                            }
                            _ => {}
                        }
                    }
                    continue;
                } else if chars[pos] == '{' {
                    pos += 1; // `{{`
                }
                pos += 1;
            }
            pos = (pos + 1).min(chars.len());
            toks.push(Tok { text: chars[start..pos].iter().collect(), kind: Kind::Str, nl });
            nl = 0;
        } else if is_word_char(c) && !c.is_ascii_digit() {
            let start = pos;
            while pos < chars.len() && is_word_char(chars[pos]) {
                pos += 1;
            }
            toks.push(Tok { text: chars[start..pos].iter().collect(), kind: Kind::Word, nl });
            nl = 0;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(pos + 1).is_some_and(|d| d.is_ascii_digit()) && !after_operand(&chars, pos)) {
            let start = pos;
            if c == '.' {
                pos += 1;
                while pos < chars.len() && chars[pos].is_ascii_digit() {
                    pos += 1;
                }
            } else {
                while pos < chars.len() && chars[pos].is_ascii_digit() {
                    pos += 1;
                }
                let tuple_position = start >= 2 && chars[start - 1] == '.' && after_operand(&chars, start - 1);
                if !tuple_position
                    && chars.get(pos) == Some(&'.')
                    && chars.get(pos + 1).is_some_and(|d| d.is_ascii_digit())
                {
                    pos += 1;
                    while pos < chars.len() && chars[pos].is_ascii_digit() {
                        pos += 1;
                    }
                }
            }
            // exponent
            if matches!(chars.get(pos), Some('e' | 'E')) {
                let mut d = pos + 1;
                if matches!(chars.get(d), Some('+' | '-')) {
                    d += 1;
                }
                if chars.get(d).is_some_and(|x| x.is_ascii_digit()) {
                    pos = d;
                    while pos < chars.len() && chars[pos].is_ascii_digit() {
                        pos += 1;
                    }
                }
            }
            toks.push(Tok { text: chars[start..pos].iter().collect(), kind: Kind::Word, nl });
            nl = 0;
        } else {
            let two: String = chars[pos..(pos + 2).min(chars.len())].iter().collect();
            let text = if two == ".." || PUNCT2.contains(&two.as_str()) {
                pos += 2;
                two
            } else {
                pos += 1;
                c.to_string()
            };
            toks.push(Tok { text, kind: Kind::Punct, nl });
            nl = 0;
        }
    }
    toks
}

/// Mirrors the lexer: a `.` glued to the end of an operand is a field/tuple dot.
fn after_operand(chars: &[char], dot: usize) -> bool {
    dot > 0 && (chars[dot - 1].is_alphanumeric() || matches!(chars[dot - 1], '_' | ')' | ']'))
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Plain,
    Unary,
    GenOpen,
    GenClose,
}

const KEYWORDS: [&str; 22] = [
    "let", "fn", "if", "else", "while", "for", "in", "break", "continue", "struct", "impl", "enum",
    "match", "as", "import", "return", "native", "print", "assert", "trait", "const", "pub",
];

fn is_keyword(t: &Tok) -> bool {
    t.kind == Kind::Word && KEYWORDS.contains(&t.text.as_str())
}

fn is_open(t: &Tok) -> bool {
    t.kind == Kind::Punct && matches!(t.text.as_str(), "(" | "[" | "{")
}

fn is_close(t: &Tok) -> bool {
    t.kind == Kind::Punct && matches!(t.text.as_str(), ")" | "]" | "}")
}

fn is(t: &Tok, s: &str) -> bool {
    t.kind == Kind::Punct && t.text == s
}

fn roles(toks: &[Tok]) -> Vec<Role> {
    let mut roles = vec![Role::Plain; toks.len()];
    let mut gen_depth = 0usize;
    let mut prev_code: Option<usize> = None;
    let mut prev2_code: Option<usize> = None;
    for i in 0..toks.len() {
        let t = &toks[i];
        if t.kind == Kind::Comment {
            continue;
        }
        let prev_operand = prev_code.is_some_and(|p| {
            let pt = &toks[p];
            match pt.kind {
                Kind::Str => true,
                Kind::Word => !is_keyword(pt),
                Kind::Punct => (is(pt, ")") || is(pt, "]")) || roles[p] == Role::GenClose,
                Kind::Comment => false,
            }
        });
        if is(t, "!") || (is(t, "-") && !prev_operand) {
            roles[i] = Role::Unary;
        } else if is(t, "<") {
            let declared = match (prev_code, prev2_code) {
                (Some(p), Some(q)) => {
                    toks[p].kind == Kind::Word
                        && (toks[p].text == "Box"
                            || (toks[q].kind == Kind::Word
                                && matches!(toks[q].text.as_str(), "fn" | "struct" | "enum" | "trait" | "impl")))
                }
                (Some(p), None) => toks[p].text == "Box",
                _ => false,
            };
            if declared {
                roles[i] = Role::GenOpen;
                gen_depth += 1;
            }
        } else if is(t, ">") && gen_depth > 0 {
            roles[i] = Role::GenClose;
            gen_depth -= 1;
        }
        prev2_code = prev_code;
        prev_code = Some(i);
    }
    roles
}

fn operand_end(t: &Tok, role: Role) -> bool {
    match t.kind {
        Kind::Str => true,
        Kind::Word => !is_keyword(t),
        Kind::Punct => is(t, ")") || is(t, "]") || role == Role::GenClose,
        Kind::Comment => false,
    }
}

fn space_between(p: &Tok, pr: Role, c: &Tok, cr: Role) -> bool {
    if pr == Role::Unary {
        return false;
    }
    if cr == Role::GenOpen || cr == Role::GenClose || pr == Role::GenOpen {
        return false;
    }
    if c.kind == Kind::Punct && matches!(c.text.as_str(), "," | ";" | ")" | "]" | "." | "::" | ":" | "..") {
        return false;
    }
    if p.kind == Kind::Punct && matches!(p.text.as_str(), "(" | "[" | "." | "::" | "..") {
        return false;
    }
    if is(c, "(") {
        // a call or a grouping paren
        return !(operand_end(p, pr) || (p.kind == Kind::Word && matches!(p.text.as_str(), "fn" | "print" | "assert")));
    }
    if is(c, "[") {
        return !operand_end(p, pr);
    }
    if is(p, "{") {
        return !is(c, "}");
    }
    if is(p, "}") {
        return !(c.kind == Kind::Punct && matches!(c.text.as_str(), ")" | "]" | "," | "." | ";"));
    }
    true
}

/// Whether a line whose last code token is `t` continues onto the next line.
fn continues_after(t: &Tok, role: Role) -> bool {
    t.kind == Kind::Punct
        && role != Role::GenClose
        && matches!(
            t.text.as_str(),
            "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "=" | "+=" | "-=" | "*="
                | "/=" | "%=" | "&&" | "||" | "->" | "=>" | "."
        )
        && role != Role::Unary
}

fn continues_before(t: &Tok) -> bool {
    t.kind == Kind::Punct && matches!(t.text.as_str(), "&&" | "||" | ".")
}

fn layout(toks: &[Tok]) -> String {
    let roles = roles(toks);
    let mut out = String::new();
    let mut depth = 0usize;
    let mut prev_code: Option<usize> = None;
    let mut prev_any: Option<usize> = None;
    for (i, t) in toks.iter().enumerate() {
        let first_on_line = out.is_empty() || t.nl > 0 || prev_any.is_some_and(|p| toks[p].kind == Kind::Comment);
        if first_on_line {
            if !out.is_empty() {
                out.push('\n');
                let after_opener = prev_any.is_some_and(|p| is_open(&toks[p]));
                if t.nl >= 2 && !after_opener && !is_close(t) {
                    out.push('\n');
                }
            }
            let closer = is_close(t);
            if closer {
                depth = depth.saturating_sub(1);
            }
            let mut level = depth;
            if t.kind != Kind::Comment {
                let cont = prev_code.is_some_and(|p| continues_after(&toks[p], roles[p])) || continues_before(t);
                if cont {
                    level += 1;
                }
            }
            for _ in 0..level {
                out.push_str("    ");
            }
            out.push_str(&t.text);
            if is_open(t) {
                depth += 1;
            } else if closer {
                // depth already lowered
            }
        } else {
            let p = prev_any.map(|p| (&toks[p], roles[p]));
            if t.kind == Kind::Comment {
                out.push_str("  ");
                out.push_str(&t.text);
            } else {
                if let Some((p, pr)) = p {
                    if space_between(p, pr, t, roles[i]) {
                        out.push(' ');
                    }
                }
                if is_close(t) {
                    depth = depth.saturating_sub(1);
                }
                out.push_str(&t.text);
                if is_open(t) {
                    depth += 1;
                }
            }
        }
        if t.kind != Kind::Comment {
            prev_code = Some(i);
        }
        prev_any = Some(i);
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Number of (return, if) pairs on one line vs split — the parser's only line-sensitive rule.
fn return_if_shape(src: &str) -> Result<Vec<bool>, String> {
    let toks = tokenize_with_spans(src)?;
    Ok(toks
        .windows(2)
        .filter(|w| w[0].0 == Token::Return && w[1].0 == Token::If)
        .map(|w| w[0].1 == w[1].1)
        .collect())
}

/// Formats `.ox` source. Errors if the source doesn't lex/parse, or (defensively)
/// if the formatted text would not lex to the identical token stream.
pub fn format_source(src: &str) -> Result<String, String> {
    let tokens = tokenize(src)?;
    crate::parser::Parser::new(&tokens).parse_program()?;
    let out = layout(&scan(src));
    let again = tokenize(&out).map_err(|e| format!("fmt internal error (output does not lex): {e}"))?;
    if again != tokens || return_if_shape(&out)? != return_if_shape(src)? {
        return Err("fmt internal error: formatting would change the token stream; refusing to format".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_and_indent() {
        let out = format_source("fn main(){let x=1+2*3\nif x>2{print( x )}else{print(-x)}}").unwrap();
        assert_eq!(
            out,
            "fn main() { let x = 1 + 2 * 3\n    if x > 2 { print(x) } else { print(-x) } }\n"
        );
    }

    #[test]
    fn comments_kept() {
        let src = "# top\nfn main() {  // trailing\n        print(1) # one\n\n\n    # own line\n}\n";
        assert_eq!(
            format_source(src).unwrap(),
            "# top\nfn main() {  // trailing\n    print(1)  # one\n\n    # own line\n}\n"
        );
    }

    #[test]
    fn generics_and_tuples() {
        let src = "fn f<T:A+B>(x:T)->Box<Int>{return t.0.1}\nfn main(){print(1..5)}\n";
        let out = format_source(src).unwrap();
        assert!(out.contains("fn f<T: A + B>(x: T) -> Box<Int> {"), "{out}");
        assert!(out.contains("t.0.1"));
        assert!(out.contains("1..5"));
    }

    #[test]
    fn return_if_line_rule_preserved() {
        let a = "fn f(c) {\n    return if c { 1 } else { 2 }\n}\nfn main() { print(f(true)) }\n";
        assert_eq!(format_source(a).unwrap(), a);
    }

    #[test]
    fn rejects_invalid() {
        assert!(format_source("fn main( {").is_err());
    }

    #[test]
    fn idempotent_on_messy_input() {
        let src = "fn  main ( ) {\nlet   s = \"a {1+2} b\"   // c\n   let  y=[1,2,\n3]\n   print( y [0] - -1 )\n}";
        let once = format_source(src).unwrap();
        assert_eq!(format_source(&once).unwrap(), once);
    }
}
