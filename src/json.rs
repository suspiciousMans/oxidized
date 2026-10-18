// oxidized/src/json.rs
// Lightweight JSON encoder/decoder without external dependencies.
// Used by LSP, diagnostics, and other tooling that need JSON I/O.

use std::collections::BTreeMap;
use std::fmt;

/// JSON value type (recursive).
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    /// Create a null value.
    pub fn null() -> Self {
        JsonValue::Null
    }

    /// Create a boolean.
    pub fn bool(b: bool) -> Self {
        JsonValue::Bool(b)
    }

    /// Create a number.
    pub fn number(n: f64) -> Self {
        JsonValue::Number(n)
    }

    /// Create a string.
    pub fn string(s: impl Into<String>) -> Self {
        JsonValue::String(s.into())
    }

    /// Create an array.
    pub fn array(items: Vec<JsonValue>) -> Self {
        JsonValue::Array(items)
    }

    /// Create an object.
    pub fn object(map: BTreeMap<String, JsonValue>) -> Self {
        JsonValue::Object(map)
    }

    /// Convert to a JSON string.
    pub fn to_string(&self) -> String {
        match self {
            JsonValue::Null => "null".to_string(),
            JsonValue::Bool(b) => b.to_string(),
            JsonValue::Number(n) => {
                if n.is_finite() {
                    if n.fract() == 0.0 && n.abs() < 1e10 {
                        format!("{}", *n as i64)
                    } else {
                        format!("{}", n)
                    }
                } else {
                    "null".to_string()
                }
            }
            JsonValue::String(s) => {
                format!("\"{}\"", escape_string(s))
            }
            JsonValue::Array(items) => {
                let inner = items
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                format!("[{}]", inner)
            }
            JsonValue::Object(map) => {
                let inner = map
                    .iter()
                    .map(|(k, v)| format!("\"{}\":{}", escape_string(k), v.to_string()))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{{{}}}", inner)
            }
        }
    }

    /// Pretty-print JSON with indentation.
    pub fn pretty_print(&self, indent: usize) -> String {
        self.pretty_print_inner(indent, 0)
    }

    fn pretty_print_inner(&self, indent: usize, depth: usize) -> String {
        let current_indent = " ".repeat(depth * indent);
        let next_indent = " ".repeat((depth + 1) * indent);

        match self {
            JsonValue::Null => "null".to_string(),
            JsonValue::Bool(b) => b.to_string(),
            JsonValue::Number(n) => {
                if n.is_finite() {
                    if n.fract() == 0.0 && n.abs() < 1e10 {
                        format!("{}", *n as i64)
                    } else {
                        format!("{}", n)
                    }
                } else {
                    "null".to_string()
                }
            }
            JsonValue::String(s) => {
                format!("\"{}\"", escape_string(s))
            }
            JsonValue::Array(items) => {
                if items.is_empty() {
                    "[]".to_string()
                } else {
                    let inner = items
                        .iter()
                        .map(|v| {
                            format!(
                                "{}{}",
                                next_indent,
                                v.pretty_print_inner(indent, depth + 1)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",\n");
                    format!("[\n{}\n{}]", inner, current_indent)
                }
            }
            JsonValue::Object(map) => {
                if map.is_empty() {
                    "{}".to_string()
                } else {
                    let inner = map
                        .iter()
                        .map(|(k, v)| {
                            format!(
                                "{}\"{}\": {}",
                                next_indent,
                                escape_string(k),
                                v.pretty_print_inner(indent, depth + 1)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",\n");
                    format!("{{\n{}\n{}}}", inner, current_indent)
                }
            }
        }
    }

    /// Parse JSON from a string.
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut parser = Parser::new(s);
        parser.parse_value()
    }

    /// Get as a string (or None).
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s),
            _ => None,
        }
    }

    /// Get as a bool (or None).
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Get as a number (or None).
    pub fn as_number(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Get as an array (or None).
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Get as an object (or None).
    pub fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            JsonValue::Object(map) => Some(map),
            _ => None,
        }
    }

    /// Access a field in an object.
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// Mutable access to a field.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut JsonValue> {
        match self {
            JsonValue::Object(map) => map.get_mut(key),
            _ => None,
        }
    }

    /// Set a field in an object.
    pub fn set(&mut self, key: String, value: JsonValue) {
        if let JsonValue::Object(map) = self {
            map.insert(key, value);
        }
    }
}

impl fmt::Display for JsonValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_string())
    }
}

fn escape_string(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c.is_control() => {
                result.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => result.push(c),
        }
    }
    result
}

/// Parser for JSON strings.
struct Parser {
    input: Vec<char>,
    pos: usize,
}

impl Parser {
    fn new(s: &str) -> Self {
        Parser {
            input: s.chars().collect(),
            pos: 0,
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_whitespace();
        if self.pos >= self.input.len() {
            return Err("unexpected end of input".to_string());
        }

        match self.input[self.pos] {
            'n' => self.parse_null(),
            't' | 'f' => self.parse_bool(),
            '"' => self.parse_string(),
            '[' => self.parse_array(),
            '{' => self.parse_object(),
            '-' | '0'..='9' => self.parse_number(),
            c => Err(format!("unexpected character: {}", c)),
        }
    }

    fn parse_null(&mut self) -> Result<JsonValue, String> {
        if self.input[self.pos..].starts_with(&['n', 'u', 'l', 'l']) {
            self.pos += 4;
            Ok(JsonValue::Null)
        } else {
            Err("expected 'null'".to_string())
        }
    }

    fn parse_bool(&mut self) -> Result<JsonValue, String> {
        if self.input[self.pos..].starts_with(&['t', 'r', 'u', 'e']) {
            self.pos += 4;
            Ok(JsonValue::Bool(true))
        } else if self.input[self.pos..].starts_with(&['f', 'a', 'l', 's', 'e']) {
            self.pos += 5;
            Ok(JsonValue::Bool(false))
        } else {
            Err("expected 'true' or 'false'".to_string())
        }
    }

    fn parse_string(&mut self) -> Result<JsonValue, String> {
        if self.input[self.pos] != '"' {
            return Err("expected '\"'".to_string());
        }
        self.pos += 1;

        let mut result = String::new();
        while self.pos < self.input.len() && self.input[self.pos] != '"' {
            if self.input[self.pos] == '\\' {
                self.pos += 1;
                if self.pos >= self.input.len() {
                    return Err("unexpected end in string".to_string());
                }
                match self.input[self.pos] {
                    '"' => result.push('"'),
                    '\\' => result.push('\\'),
                    '/' => result.push('/'),
                    'b' => result.push('\x08'),
                    'f' => result.push('\x0c'),
                    'n' => result.push('\n'),
                    'r' => result.push('\r'),
                    't' => result.push('\t'),
                    'u' => {
                        self.pos += 1;
                        if self.pos + 3 >= self.input.len() {
                            return Err("unexpected end in unicode escape".to_string());
                        }
                        let hex: String = self.input[self.pos..self.pos + 4].iter().collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if (0xD800..0xDC00).contains(&code) {
                                // A high surrogate must be followed by `\uXXXX` holding
                                // the low half; together they are one non-BMP character
                                // (what every JSON encoder emits for an emoji).
                                let rest = &self.input[self.pos + 4..];
                                let low = if rest.len() >= 6 && rest[0] == '\\' && rest[1] == 'u' {
                                    let h: String = rest[2..6].iter().collect();
                                    u32::from_str_radix(&h, 16).ok().filter(|l| (0xDC00..0xE000).contains(l))
                                } else {
                                    None
                                };
                                match low {
                                    Some(low) => {
                                        let cp = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                        result.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                        self.pos += 3 + 6;
                                    }
                                    None => {
                                        result.push('\u{FFFD}');
                                        self.pos += 3;
                                    }
                                }
                            } else if let Some(c) = char::from_u32(code) {
                                result.push(c);
                                self.pos += 3;
                            } else {
                                // A lone low surrogate: not a character.
                                result.push('\u{FFFD}');
                                self.pos += 3;
                            }
                        } else {
                            return Err(format!("invalid hex in unicode escape: {}", hex));
                        }
                    }
                    c => return Err(format!("unexpected escape sequence: \\{}", c)),
                }
            } else {
                result.push(self.input[self.pos]);
            }
            self.pos += 1;
        }

        if self.pos >= self.input.len() {
            return Err("unterminated string".to_string());
        }
        self.pos += 1; // consume closing quote
        Ok(JsonValue::String(result))
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;

        if self.pos < self.input.len() && self.input[self.pos] == '-' {
            self.pos += 1;
        }

        if self.pos >= self.input.len() || !self.input[self.pos].is_ascii_digit() {
            return Err("invalid number".to_string());
        }

        while self.pos < self.input.len() && self.input[self.pos].is_ascii_digit() {
            self.pos += 1;
        }

        if self.pos < self.input.len() && self.input[self.pos] == '.' {
            self.pos += 1;
            if self.pos >= self.input.len() || !self.input[self.pos].is_ascii_digit() {
                return Err("invalid number".to_string());
            }
            while self.pos < self.input.len() && self.input[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }

        if self.pos < self.input.len() && (self.input[self.pos] == 'e' || self.input[self.pos] == 'E') {
            self.pos += 1;
            if self.pos < self.input.len() && (self.input[self.pos] == '+' || self.input[self.pos] == '-') {
                self.pos += 1;
            }
            if self.pos >= self.input.len() || !self.input[self.pos].is_ascii_digit() {
                return Err("invalid number exponent".to_string());
            }
            while self.pos < self.input.len() && self.input[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }

        let num_str: String = self.input[start..self.pos].iter().collect();
        match num_str.parse::<f64>() {
            Ok(n) => Ok(JsonValue::Number(n)),
            Err(_) => Err(format!("invalid number: {}", num_str)),
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        if self.input[self.pos] != '[' {
            return Err("expected '['".to_string());
        }
        self.pos += 1;
        self.skip_whitespace();

        let mut items = Vec::new();
        if self.pos < self.input.len() && self.input[self.pos] != ']' {
            loop {
                items.push(self.parse_value()?);
                self.skip_whitespace();
                if self.pos >= self.input.len() {
                    return Err("unterminated array".to_string());
                }
                if self.input[self.pos] == ']' {
                    break;
                } else if self.input[self.pos] == ',' {
                    self.pos += 1;
                    self.skip_whitespace();
                } else {
                    return Err("expected ',' or ']'".to_string());
                }
            }
        }
        self.pos += 1; // consume closing bracket
        Ok(JsonValue::Array(items))
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        if self.input[self.pos] != '{' {
            return Err("expected '{'".to_string());
        }
        self.pos += 1;
        self.skip_whitespace();

        let mut map = BTreeMap::new();
        if self.pos < self.input.len() && self.input[self.pos] != '}' {
            loop {
                self.skip_whitespace();
                if self.pos >= self.input.len() || self.input[self.pos] != '"' {
                    return Err("expected string key in object".to_string());
                }
                let key = match self.parse_string()? {
                    JsonValue::String(s) => s,
                    _ => unreachable!(),
                };
                self.skip_whitespace();
                if self.pos >= self.input.len() || self.input[self.pos] != ':' {
                    return Err("expected ':'".to_string());
                }
                self.pos += 1;
                let value = self.parse_value()?;
                map.insert(key, value);
                self.skip_whitespace();
                if self.pos >= self.input.len() {
                    return Err("unterminated object".to_string());
                }
                if self.input[self.pos] == '}' {
                    break;
                } else if self.input[self.pos] == ',' {
                    self.pos += 1;
                } else {
                    return Err("expected ',' or '}'".to_string());
                }
            }
        }
        self.pos += 1; // consume closing brace
        Ok(JsonValue::Object(map))
    }

    fn skip_whitespace(&mut self) {
        while self.pos < self.input.len() && self.input[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_null() {
        assert_eq!(JsonValue::parse("null").unwrap(), JsonValue::Null);
    }

    #[test]
    fn test_parse_bool() {
        assert_eq!(JsonValue::parse("true").unwrap(), JsonValue::Bool(true));
        assert_eq!(JsonValue::parse("false").unwrap(), JsonValue::Bool(false));
    }

    #[test]
    fn test_parse_number() {
        assert_eq!(JsonValue::parse("42").unwrap(), JsonValue::Number(42.0));
        assert_eq!(JsonValue::parse("-3.14").unwrap(), JsonValue::Number(-3.14));
    }

    #[test]
    fn test_parse_string() {
        assert_eq!(
            JsonValue::parse("\"hello\"").unwrap(),
            JsonValue::String("hello".to_string())
        );
    }

    #[test]
    fn test_to_string() {
        let val = JsonValue::String("test".to_string());
        assert_eq!(val.to_string(), "\"test\"");
    }
}
