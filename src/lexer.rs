// oxidized/src/lexer.rs — hand-written scanner.
// Produces a Vec<Token> from source text. Errors on unexpected characters.

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Let,
    Fn,
    If,
    Else,
    While,
    Return,
    Print,
    Assert,
    True,
    False,
    None,
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),
    // Operators
    Plus,      // +
    Minus,     // -
    Star,      // *
    Slash,     // /
    Eq,        // ==
    Ne,        // !=
    Lt,        // <
    Gt,        // >
    Le,        // <=
    Ge,        // >=
    Assign,    // =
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
    // Special
    Eof,
}

/// Tokenize the full source. Returns Err with a message on invalid input.
pub fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = source.chars().collect();
    let mut pos = 0;
    loop {
        skip_whitespace_and_comments(&chars, &mut pos)?;
        if pos >= chars.len() {
            tokens.push(Token::Eof);
            return Ok(tokens);
        }
        tokens.push(next_token(&chars, &mut pos)?);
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
        '+' => { *pos += 1; Ok(Token::Plus) }
        '-' => one_or_two(chars, pos, '>', '>', Token::RArrow, Token::Minus),
        '*' => { *pos += 1; Ok(Token::Star) }
        '/' => { *pos += 1; Ok(Token::Slash) }
        '=' => one_or_two(chars, pos, '=', '=', Token::Eq, Token::Assign),
        '!' => {
            if *pos + 1 < chars.len() && chars[*pos + 1] == '=' {
                *pos += 2;
                Ok(Token::Ne)
            } else {
                Err(format!("unexpected '!' at position {}", pos))
            }
        }
        '<' => one_or_two(chars, pos, '=', '=', Token::Le, Token::Lt),
        '>' => one_or_two(chars, pos, '=', '=', Token::Ge, Token::Gt),
        ':' => { *pos += 1; Ok(Token::Colon) }
        ',' => { *pos += 1; Ok(Token::Comma) }
        '(' => { *pos += 1; Ok(Token::LParen) }
        ')' => { *pos += 1; Ok(Token::RParen) }
        '{' => { *pos += 1; Ok(Token::LBrace) }
        '}' => { *pos += 1; Ok(Token::RBrace) }
        '[' => { *pos += 1; Ok(Token::LBracket) }
        ']' => { *pos += 1; Ok(Token::RBracket) }
        ';' => { *pos += 1; Ok(Token::Semicolon) }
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
        "return" => Token::Return,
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
    // If followed by '.' and another digit, it's a float.
    if *pos < chars.len()
        && chars[*pos] == '.'
        && *pos + 1 < chars.len()
        && chars[*pos + 1].is_ascii_digit()
    {
        *pos += 1; // consume '.'
        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
            *pos += 1;
        }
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
    // pos is at '.'; only valid as the start of a float like .5
    if *pos + 1 < chars.len() && chars[*pos + 1].is_ascii_digit() {
        let start = *pos;
        *pos += 1; // consume '.'
        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
            *pos += 1;
        }
        let s: String = chars[start..*pos].iter().collect();
        let f: f64 = s.parse().map_err(|e| format!("bad float '{}': {}", s, e))?;
        Ok(Token::Float(f))
    } else {
        Err(format!("unexpected '.' at position {}", pos))
    }
}

fn read_string(chars: &[char], pos: &mut usize) -> Result<Token, String> {
    // pos is at the opening '"'
    assert_eq!(chars[*pos], '"');
    *pos += 1;
    let mut s = String::new();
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
        } else {
            s.push(chars[*pos]);
            *pos += 1;
        }
    }
    if *pos >= chars.len() {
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
    fn test_trailing_dot_is_an_error() {
        // `5.` with nothing after the dot is invalid.
        let result = tokenize("5.");
        assert!(result.is_err());
    }

    #[test]
    fn test_empty_source() {
        let tokens = tokenize("").unwrap();
        assert_eq!(tokens, vec![Token::Eof]);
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
