// oxidized/src/lexer.rs — hand-written scanner.
// Produces a Vec<Token> from source text. Errors on unexpected characters.

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Let,
    Fn,
    If,
    Else,
    While,
    For,
    In,
    Break,
    Continue,
    Struct,
    Impl,
    Enum,
    Match,
    As,
    Import,
    Return,
    /// `native` — modifier on a `fn` declaration (see `ast::FunctionDef::is_native`)
    Native,
    /// `mock` — modifier on a `fn` declaration to provide a test-only mock for a native (see `ast::FunctionDef::is_mock`)
    Mock,
    Print,
    Assert,
    True,
    False,
    None,
    Trait,
    Const,
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),
    // Operators
    Plus,      // +
    Minus,     // -
    Star,      // *
    Slash,     // /
    Percent,   // %
    Eq,        // ==
    Ne,        // !=
    Lt,        // <
    Gt,        // >
    Le,        // <=
    Ge,        // >=
    Assign,    // =
    PlusAssign,    // +=
    MinusAssign,   // -=
    StarAssign,    // *=
    SlashAssign,   // /=
    PercentAssign, // %=
    Colon,     // :
    RArrow,    // ->
    Semicolon, // ;
    Comma,     // ,
    LParen,    // (
    RParen,    // )
    LBrace,    // {
    RBrace,    // }
    LBracket,  // [
    RBracket,  // ]
    AmpAmp,    // &&
    PipePipe,  // ||
    Bang,      // !
    Question,  // ?  (postfix error propagation)
    Dot,       // .
    DotDot,    // ..
    ColonColon, // ::
    FatArrow,  // =>
    // Special
    Eof,
}

/// Tokenize the full source. Returns Err with a message on invalid input.
pub fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    tokenize_with_spans(source).map(|spanned| spanned.into_iter().map(|(t, ..)| t).collect())
}

/// 1-based (line, column) of `pos` within `chars`, by rescanning from the
/// start: the reference the incremental tracking in `tokenize_with_spans` is
/// tested against (calling it per token made debug builds quadratic).
#[cfg(test)]
fn line_col_at(chars: &[char], pos: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for &c in &chars[..pos.min(chars.len())] {
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Like `tokenize`, but also returns each token's 1-based (line, column),
/// for diagnostics that need to point at real source locations.
pub fn tokenize_with_spans(source: &str) -> Result<Vec<(Token, usize, usize)>, String> {
    // A UTF-8 byte-order mark (some editors write one) is not part of the program.
    let source = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut tokens = Vec::new();
    let chars: Vec<char> = source.chars().collect();
    let mut pos = 0;
    // (line, col) of `cursor`, advanced incrementally so the whole pass is linear
    // (rescanning from the start for every token made lexing quadratic).
    let mut cursor = 0usize;
    let (mut cur_line, mut cur_col) = (1usize, 1usize);
    loop {
        skip_whitespace_and_comments(&chars, &mut pos)?;
        while cursor < pos.min(chars.len()) {
            if chars[cursor] == '\n' {
                cur_line += 1;
                cur_col = 1;
            } else {
                cur_col += 1;
            }
            cursor += 1;
        }
        let (line, col) = (cur_line, cur_col);
        if pos >= chars.len() {
            tokens.push((Token::Eof, line, col));
            return Ok(tokens);
        }
        // Locate a lexing error at the token's start, in the same
        // `at line L, col C` shape every other diagnostic uses.
        let tok = next_token(&chars, &mut pos).map_err(|e| format!("{e} at line {line}, col {col}"))?;
        tokens.push((tok, line, col));
    }
}

fn skip_whitespace_and_comments(chars: &[char], pos: &mut usize) -> Result<(), String> {
    loop {
        if *pos >= chars.len() {
            return Ok(());
        }
        match chars[*pos] {
            ' ' | '\t' | '\n' | '\r' => {
                *pos += 1;
            }
            '#' => {
                skip_line_comment(chars, pos);
            }
            '/' if *pos + 1 < chars.len() && chars[*pos + 1] == '/' => {
                skip_line_comment(chars, pos);
            }
            _ => return Ok(()),
        }
    }
}

fn skip_line_comment(chars: &[char], pos: &mut usize) {
    // pos is at '#' or '/'; skip to end of line (newline or EOF).
    while *pos < chars.len() && chars[*pos] != '\n' {
        *pos += 1;
    }
    // pos now at '\n' or EOF; main loop skips the newline as whitespace.
}

fn next_token(chars: &[char], pos: &mut usize) -> Result<Token, String> {
    let c = chars[*pos];
    match c {
        'a'..='z' | 'A'..='Z' | '_' => read_ident(chars, pos),
        '0'..='9' => read_number(chars, pos),
        '.' => read_leading_dot_float(chars, pos),
        '"' => read_string(chars, pos),
        '+' => one_or_two(chars, pos, '=', '=', Token::PlusAssign, Token::Plus),
        '-' if chars.get(*pos + 1) == Some(&'=') => { *pos += 2; Ok(Token::MinusAssign) }
        '-' => one_or_two(chars, pos, '>', '>', Token::RArrow, Token::Minus),
        '*' => one_or_two(chars, pos, '=', '=', Token::StarAssign, Token::Star),
        '/' => one_or_two(chars, pos, '=', '=', Token::SlashAssign, Token::Slash),
        '%' => one_or_two(chars, pos, '=', '=', Token::PercentAssign, Token::Percent),
        '=' => {
            if *pos + 1 < chars.len() && chars[*pos + 1] == '=' {
                *pos += 2;
                Ok(Token::Eq)
            } else if *pos + 1 < chars.len() && chars[*pos + 1] == '>' {
                *pos += 2;
                Ok(Token::FatArrow)
            } else {
                *pos += 1;
                Ok(Token::Assign)
            }
        }
        '!' => one_or_two(chars, pos, '=', '=', Token::Ne, Token::Bang),
        '<' => one_or_two(chars, pos, '=', '=', Token::Le, Token::Lt),
        '>' => one_or_two(chars, pos, '=', '=', Token::Ge, Token::Gt),
        '&' => {
            if *pos + 1 < chars.len() && chars[*pos + 1] == '&' {
                *pos += 2;
                Ok(Token::AmpAmp)
            } else {
                Err(format!("unexpected character '&' at position {}", *pos))
            }
        }
        '|' => {
            if *pos + 1 < chars.len() && chars[*pos + 1] == '|' {
                *pos += 2;
                Ok(Token::PipePipe)
            } else {
                Err(format!("unexpected character '|' at position {}", *pos))
            }
        }
        ':' => {
            if *pos + 1 < chars.len() && chars[*pos + 1] == ':' {
                *pos += 2;
                Ok(Token::ColonColon)
            } else {
                *pos += 1;
                Ok(Token::Colon)
            }
        }
        ',' => { *pos += 1; Ok(Token::Comma) }
        '(' => { *pos += 1; Ok(Token::LParen) }
        ')' => { *pos += 1; Ok(Token::RParen) }
        '{' => { *pos += 1; Ok(Token::LBrace) }
        '}' => { *pos += 1; Ok(Token::RBrace) }
        '[' => { *pos += 1; Ok(Token::LBracket) }
        ']' => { *pos += 1; Ok(Token::RBracket) }
        ';' => { *pos += 1; Ok(Token::Semicolon) }
        '?' => { *pos += 1; Ok(Token::Question) }
        _ => Err(format!(
            "unexpected character '{}' at position {}",
            c,
            *pos
        )),
    }
}

fn one_or_two(
    chars: &[char],
    pos: &mut usize,
    second: char,
    _second_val: char,
    two_token: Token,
    one_token: Token,
) -> Result<Token, String> {
    if *pos + 1 < chars.len() && chars[*pos + 1] == second {
        *pos += 2;
        Ok(two_token)
    } else {
        *pos += 1;
        Ok(one_token)
    }
}

fn read_ident(chars: &[char], pos: &mut usize) -> Result<Token, String> {
    let start = *pos;
    while *pos < chars.len() && (chars[*pos].is_alphanumeric() || chars[*pos] == '_') {
        *pos += 1;
    }
    let word: String = chars[start..*pos].iter().collect();
    let token = match word.as_str() {
        "let" => Token::Let,
        "fn" => Token::Fn,
        "if" => Token::If,
        "else" => Token::Else,
        "while" => Token::While,
        "for" => Token::For,
        "in" => Token::In,
        "break" => Token::Break,
        "continue" => Token::Continue,
        "struct" => Token::Struct,
        "impl" => Token::Impl,
        "enum" => Token::Enum,
        "match" => Token::Match,
        "as" => Token::As,
        "trait" => Token::Trait,
        "const" => Token::Const,
        "import" => Token::Import,
        "return" => Token::Return,
        "native" => Token::Native,
        "mock" => Token::Mock,
        "print" => Token::Print,
        "assert" => Token::Assert,
        "true" => Token::True,
        "false" => Token::False,
        "None" => Token::None,
        _ => Token::Ident(word),
    };
    Ok(token)
}

fn read_number(chars: &[char], pos: &mut usize) -> Result<Token, String> {
    let start = *pos;
    // Scan integer part (one or more digits).
    while *pos < chars.len() && chars[*pos].is_ascii_digit() {
        *pos += 1;
    }
    let mut is_float = false;
    // `t.0.1` — a number straight after a field/index dot is a tuple
    // position, so it never takes a fractional part (`0.1` would be a float).
    let tuple_position = start >= 2
        && chars[start - 1] == '.'
        && (chars[start - 2].is_alphanumeric() || matches!(chars[start - 2], '_' | ')' | ']'));
    // If followed by '.' and another digit, it's a float.
    if !tuple_position
        && *pos < chars.len()
        && chars[*pos] == '.'
        && *pos + 1 < chars.len()
        && chars[*pos + 1].is_ascii_digit()
    {
        is_float = true;
        *pos += 1; // consume '.'
        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
            *pos += 1;
        }
    }
    is_float |= read_exponent(chars, pos);
    if is_float {
        let s: String = chars[start..*pos].iter().collect();
        let f: f64 = s.parse().map_err(|e| format!("bad float '{}': {}", s, e))?;
        Ok(Token::Float(f))
    } else {
        let s: String = chars[start..*pos].iter().collect();
        let n: i64 = s.parse().map_err(|e| format!("bad int '{}': {}", s, e))?;
        Ok(Token::Int(n))
    }
}

fn read_leading_dot_float(chars: &[char], pos: &mut usize) -> Result<Token, String> {
    // pos is at '.' — either the start of a float like .5, or a lone `.`
    // for field access (`expr.field`), or `..` for ranges.
    if *pos + 1 < chars.len() && chars[*pos + 1] == '.' {
        *pos += 2; // consume both dots
        return Ok(Token::DotDot);
    }
    // `t.0` is positional tuple access, not the float `.0`: a dot glued to
    // the end of an identifier, `)`, `]` or a digit is always a field/index dot.
    let after_operand = *pos > 0
        && (chars[*pos - 1].is_alphanumeric() || matches!(chars[*pos - 1], '_' | ')' | ']'));
    if !after_operand && *pos + 1 < chars.len() && chars[*pos + 1].is_ascii_digit() {
        let start = *pos;
        *pos += 1; // consume '.'
        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
            *pos += 1;
        }
        read_exponent(chars, pos);
        let s: String = chars[start..*pos].iter().collect();
        let f: f64 = s.parse().map_err(|e| format!("bad float '{}': {}", s, e))?;
        Ok(Token::Float(f))
    } else {
        *pos += 1;
        Ok(Token::Dot)
    }
}

/// Consumes a scientific-notation exponent (`e10`, `E-3`, `e+5`) at `pos`
/// if one is there, returning whether it did. An `e` not followed by a
/// digit (optionally after a sign) is left alone.
fn read_exponent(chars: &[char], pos: &mut usize) -> bool {
    if *pos >= chars.len() || !matches!(chars[*pos], 'e' | 'E') {
        return false;
    }
    let mut digits_at = *pos + 1;
    if digits_at < chars.len() && matches!(chars[digits_at], '+' | '-') {
        digits_at += 1;
    }
    if digits_at >= chars.len() || !chars[digits_at].is_ascii_digit() {
        return false;
    }
    *pos = digits_at;
    while *pos < chars.len() && chars[*pos].is_ascii_digit() {
        *pos += 1;
    }
    true
}

fn read_string(chars: &[char], pos: &mut usize) -> Result<Token, String> {
    // pos is at the opening '"'
    assert_eq!(chars[*pos], '"');
    *pos += 1;
    let mut s = String::new();
    // Set once a `{` has opened an interpolation: if the string then never
    // closes, the likely cause is a brace meant literally (`"{\"a\": 1}"`).
    let mut saw_interpolation = false;
    while *pos < chars.len() && chars[*pos] != '"' {
        if chars[*pos] == '\\' {
            *pos += 1;
            if *pos >= chars.len() {
                return Err("unterminated string escape".into());
            }
            match chars[*pos] {
                '"' => s.push('"'),
                '\\' => s.push('\\'),
                'n' => s.push('\n'),
                't' => s.push('\t'),
                'r' => s.push('\r'),
                c => return Err(format!("bad string escape '\\{}'", c)),
            }
            *pos += 1;
        } else if chars[*pos] == '{' && chars.get(*pos + 1) != Some(&'{') {
            // An interpolation `{expr}`: copy it through verbatim — nested
            // string literals (`"{m["k"]}"`) and their escapes included — for
            // the parser to lex as an expression. Braces nest.
            saw_interpolation = true;
            let mut depth = 0usize;
            while *pos < chars.len() {
                let c = chars[*pos];
                if c == '\\' {
                    // No expression contains a backslash, so this `{` was
                    // meant as a literal brace — typically JSON text.
                    return Err("`\\` inside a `{...}` interpolation: `{` in a string starts an interpolation; \
                                write `{{` and `}}` for literal braces"
                        .into());
                }
                s.push(c);
                *pos += 1;
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    '"' => {
                        // a nested string literal, escapes kept as written
                        while *pos < chars.len() && chars[*pos] != '"' {
                            if chars[*pos] == '\\' && *pos + 1 < chars.len() {
                                s.push(chars[*pos]);
                                *pos += 1;
                            }
                            s.push(chars[*pos]);
                            *pos += 1;
                        }
                        if *pos < chars.len() {
                            s.push('"');
                            *pos += 1;
                        }
                    }
                    _ => {}
                }
            }
            if depth > 0 {
                return Err("unclosed `{` in string interpolation (write `{{` for a literal brace)".into());
            }
        } else if chars[*pos] == '{' {
            // `{{` — a literal brace, resolved by the parser along with `}}`.
            s.push_str("{{");
            *pos += 2;
        } else {
            s.push(chars[*pos]);
            *pos += 1;
        }
    }
    if *pos >= chars.len() {
        if saw_interpolation {
            return Err("unterminated string (a `{` in it started an interpolation; write `{{` for a literal brace)".into());
        }
        return Err("unterminated string".into());
    }
    // pos is at closing '"'
    *pos += 1;
    Ok(Token::Str(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_positions_match_a_rescan_from_the_start() {
        let src = "fn main() {\n    let s = \"a\\nb\" # note\n\n    print(s, 1.5)\n}\n// end\n";
        let chars: Vec<char> = src.chars().collect();
        let spans = tokenize_with_spans(src).unwrap();
        // Recover each token's start offset by re-lexing token by token.
        let mut pos = 0;
        for (tok, line, col) in &spans {
            skip_whitespace_and_comments(&chars, &mut pos).unwrap();
            assert_eq!((*line, *col), line_col_at(&chars, pos), "position of {tok:?}");
            if *tok != Token::Eof {
                next_token(&chars, &mut pos).unwrap();
            }
        }
    }

    #[test]
    fn test_keywords_and_punctuation() {
        let tokens = tokenize("let x = 5").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Let,
                Token::Ident("x".into()),
                Token::Assign,
                Token::Int(5),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_int_vs_float() {
        let tokens = tokenize("5 5.0 .5").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Int(5),
                Token::Float(5.0),
                Token::Float(0.5),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_string_literal() {
        let tokens = tokenize(r#"print("hello")"#).unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Print,
                Token::LParen,
                Token::Str("hello".into()),
                Token::RParen,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_string_with_escapes() {
        let tokens = tokenize(r#"print("line1\nline2\tend")"#).unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Print,
                Token::LParen,
                Token::Str("line1\nline2\tend".into()),
                Token::RParen,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_comments_are_skipped() {
        let tokens = tokenize("# this is a comment\nlet x = 5  // inline").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Let,
                Token::Ident("x".into()),
                Token::Assign,
                Token::Int(5),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_operators() {
        let tokens = tokenize("a + b - c * d / e == f != g < h > i <= j >= k").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Ident("a".into()),
                Token::Plus,
                Token::Ident("b".into()),
                Token::Minus,
                Token::Ident("c".into()),
                Token::Star,
                Token::Ident("d".into()),
                Token::Slash,
                Token::Ident("e".into()),
                Token::Eq,
                Token::Ident("f".into()),
                Token::Ne,
                Token::Ident("g".into()),
                Token::Lt,
                Token::Ident("h".into()),
                Token::Gt,
                Token::Ident("i".into()),
                Token::Le,
                Token::Ident("j".into()),
                Token::Ge,
                Token::Ident("k".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_braces_and_parens() {
        let tokens = tokenize("if (x) { } else { }").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::If,
                Token::LParen,
                Token::Ident("x".into()),
                Token::RParen,
                Token::LBrace,
                Token::RBrace,
                Token::Else,
                Token::LBrace,
                Token::RBrace,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_unterminated_string_errors() {
        let result = tokenize(r#"print("hello"#);
        assert!(result.is_err());
    }

    #[test]
    fn test_invalid_character_errors() {
        let result = tokenize("@");
        assert!(result.is_err());
    }

    #[test]
    fn test_trailing_dot_is_now_a_dot_token() {
        // `5.` used to be an error before `.` had any meaning of its own;
        // now that `.` is the field-access operator, `5.` is just `Int(5)`
        // followed by `Dot` — whether that's meaningful is a parser
        // question, not a lexer one.
        let tokens = tokenize("5.").unwrap();
        assert_eq!(tokens, vec![Token::Int(5), Token::Dot, Token::Eof]);
    }

    #[test]
    fn test_dot_for_field_access() {
        let tokens = tokenize("p.x").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Ident("p".into()),
                Token::Dot,
                Token::Ident("x".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_import_keyword() {
        let tokens = tokenize(r#"import "utils.ox""#).unwrap();
        assert_eq!(
            tokens,
            vec![Token::Import, Token::Str("utils.ox".into()), Token::Eof]
        );
    }

    #[test]
    fn test_empty_source() {
        let tokens = tokenize("").unwrap();
        assert_eq!(tokens, vec![Token::Eof]);
    }

    #[test]
    fn test_logical_operators() {
        let tokens = tokenize("a && b || !c").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Ident("a".into()),
                Token::AmpAmp,
                Token::Ident("b".into()),
                Token::PipePipe,
                Token::Bang,
                Token::Ident("c".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_lone_ampersand_or_pipe_is_an_error() {
        assert!(tokenize("a & b").is_err());
        assert!(tokenize("a | b").is_err());
    }

    #[test]
    fn test_for_break_continue_percent() {
        let tokens = tokenize("for x in xs { break } continue 5 % 2").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::For,
                Token::Ident("x".into()),
                Token::In,
                Token::Ident("xs".into()),
                Token::LBrace,
                Token::Break,
                Token::RBrace,
                Token::Continue,
                Token::Int(5),
                Token::Percent,
                Token::Int(2),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_tokenize_with_spans_tracks_line_and_col() {
        let spans = tokenize_with_spans("let x\n  = 5").unwrap();
        // `let` at line 1, col 1; `x` at line 1, col 5; `=` at line 2, col 3.
        assert_eq!((spans[0].1, spans[0].2), (1, 1));
        assert_eq!((spans[1].1, spans[1].2), (1, 5));
        assert_eq!((spans[2].1, spans[2].2), (2, 3));
    }

    #[test]
    fn test_tokenize_with_spans_error_includes_location() {
        let err = tokenize_with_spans("let x =\n  @").unwrap_err();
        assert!(err.contains("line 2"), "error was: {err}");
    }

    #[test]
    fn test_multiple_numbers() {
        let tokens = tokenize("1 2 3.14 0.5 100").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Int(1),
                Token::Int(2),
                Token::Float(3.14),
                Token::Float(0.5),
                Token::Int(100),
                Token::Eof,
            ]
        );
    }
}
