// oxidized/src/stdlib.rs — the runtime source for the I/O and data standard
// library (files, env/exit, time, JSON, text helpers, http_get). It is plain
// Rust appended to `transpiler::runtime_header()`, so generated programs stay
// compilable with bare `rustc` (no external crates). Generated Rust is
// edition 2021: no let-chains here.
//
// Every fallible builtin returns the built-in `Result` enum (`Ok`/`Err` with a
// String message) instead of panicking. The arities are registered in
// `transpiler::cli_builtin_arity`; each is called as `__ox_<name>(..)`.

pub const STDLIB_RUNTIME: &str = r##"
fn __ox_map_from(pairs: Vec<(DynamicValue, DynamicValue)>) -> DynamicValue {
    let mut m = OxMap::new();
    for (k, v) in pairs {
        m.insert(k, v);
    }
    DynamicValue::Map(m)
}
// ---------------------------------------------------------------- stdlib
fn __ox_str_arg(v: &DynamicValue, who: &str) -> String {
    match v {
        DynamicValue::Str(s) => s.clone(),
        other => panic!("type error: {}() expects a String, got {:?}", who, other),
    }
}

fn __ox_io_result(r: std::io::Result<DynamicValue>, path: &str) -> DynamicValue {
    match r {
        Ok(v) => __ox_result_ok(v),
        Err(e) => __ox_result_err(format!("{}: {}", path, e)),
    }
}

pub fn __ox_read_file(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "read_file");
    __ox_io_result(std::fs::read_to_string(&p).map(DynamicValue::Str), &p)
}

pub fn __ox_write_file(path: DynamicValue, text: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "write_file");
    let t = __ox_str_arg(&text, "write_file");
    __ox_io_result(std::fs::write(&p, t).map(|_| DynamicValue::None), &p)
}

pub fn __ox_append_file(path: DynamicValue, text: DynamicValue) -> DynamicValue {
    use std::io::Write;
    let p = __ox_str_arg(&path, "append_file");
    let t = __ox_str_arg(&text, "append_file");
    let r = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .and_then(|mut f| f.write_all(t.as_bytes()));
    __ox_io_result(r.map(|_| DynamicValue::None), &p)
}

pub fn __ox_file_exists(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "file_exists");
    DynamicValue::Bool(std::path::Path::new(&p).exists())
}

pub fn __ox_list_dir(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "list_dir");
    let r = std::fs::read_dir(&p).and_then(|rd| {
        let mut names = Vec::new();
        for entry in rd {
            names.push(entry?.file_name().to_string_lossy().to_string());
        }
        names.sort();
        Ok(DynamicValue::list(names.into_iter().map(DynamicValue::Str).collect()))
    });
    __ox_io_result(r, &p)
}

pub fn __ox_remove_file(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "remove_file");
    __ox_io_result(std::fs::remove_file(&p).map(|_| DynamicValue::None), &p)
}

pub fn __ox_make_dir(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "make_dir");
    __ox_io_result(std::fs::create_dir_all(&p).map(|_| DynamicValue::None), &p)
}

pub fn __ox_env(name: DynamicValue) -> DynamicValue {
    let n = __ox_str_arg(&name, "env");
    if n.is_empty() || n.contains('=') || n.contains('\0') {
        return __ox_result_err(format!("invalid environment variable name `{}`", n));
    }
    match std::env::var(&n) {
        Ok(v) => __ox_result_ok(DynamicValue::Str(v)),
        Err(std::env::VarError::NotPresent) => __ox_result_err(format!("environment variable `{}` is not set", n)),
        Err(_) => __ox_result_err(format!("environment variable `{}` is not valid unicode", n)),
    }
}

pub fn __ox_exit(code: DynamicValue) -> DynamicValue {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(code.as_i64() as i32)
}

// Wall-clock milliseconds since the Unix epoch.
pub fn __ox_now_ms() -> DynamicValue {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    DynamicValue::Int(d.as_millis() as i64)
}

// Monotonic milliseconds since the program first asked (never goes backwards).
pub fn __ox_mono_ms() -> DynamicValue {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    DynamicValue::Int(start.elapsed().as_millis() as i64)
}

pub fn __ox_sleep_ms(ms: DynamicValue) -> DynamicValue {
    let n = ms.as_i64();
    if n > 0 {
        std::thread::sleep(std::time::Duration::from_millis(n as u64));
    }
    DynamicValue::None
}

// ------------------------------------------------------------------ text
pub fn __ox_split_lines(s: DynamicValue) -> DynamicValue {
    let s = __ox_str_arg(&s, "split_lines");
    DynamicValue::list(s.lines().map(|l| DynamicValue::Str(l.to_string())).collect())
}

fn __ox_pad(s: DynamicValue, width: DynamicValue, pad: DynamicValue, left: bool) -> DynamicValue {
    let who = if left { "pad_left" } else { "pad_right" };
    let s = __ox_str_arg(&s, who);
    let pad: Vec<char> = __ox_str_arg(&pad, who).chars().collect();
    let have = s.chars().count();
    let want = width.as_i64().max(0) as usize;
    if have >= want || pad.is_empty() {
        return DynamicValue::Str(s);
    }
    let fill: String = (0..want - have).map(|i| pad[i % pad.len()]).collect();
    DynamicValue::Str(if left { fill + &s } else { s + &fill })
}

pub fn __ox_pad_left(s: DynamicValue, width: DynamicValue, pad: DynamicValue) -> DynamicValue {
    __ox_pad(s, width, pad, true)
}

pub fn __ox_pad_right(s: DynamicValue, width: DynamicValue, pad: DynamicValue) -> DynamicValue {
    __ox_pad(s, width, pad, false)
}

pub fn __ox_repeat(s: DynamicValue, n: DynamicValue) -> DynamicValue {
    let s = __ox_str_arg(&s, "repeat");
    DynamicValue::Str(s.repeat(n.as_i64().max(0) as usize))
}

pub fn __ox_format_float(x: DynamicValue, digits: DynamicValue) -> DynamicValue {
    let d = digits.as_i64().clamp(0, 100) as usize;
    DynamicValue::Str(format!("{:.*}", d, x.as_f64()))
}

pub fn __ox_trim_start(s: DynamicValue) -> DynamicValue {
    DynamicValue::Str(__ox_str_arg(&s, "trim_start").trim_start().to_string())
}

pub fn __ox_trim_end(s: DynamicValue) -> DynamicValue {
    DynamicValue::Str(__ox_str_arg(&s, "trim_end").trim_end().to_string())
}

// ------------------------------------------------------------------ JSON
const __OX_JSON_MAX_DEPTH: usize = 200;

struct __OxJsonParser<'a> {
    src: &'a str,
    b: &'a [u8],
    i: usize,
}

impl<'a> __OxJsonParser<'a> {
    fn err<T>(&self, msg: &str) -> Result<T, String> {
        let upto = &self.b[..self.i.min(self.b.len())];
        let line = upto.iter().filter(|&&c| c == b'\n').count() + 1;
        let col = match upto.iter().rposition(|&c| c == b'\n') {
            Some(p) => self.src[p + 1..self.i.min(self.b.len())].chars().count() + 1,
            None => self.src[..self.i.min(self.b.len())].chars().count() + 1,
        };
        Err(format!("invalid JSON: {} at line {} column {}", msg, line, col))
    }

    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<DynamicValue, String> {
        self.ws();
        if self.i >= self.b.len() {
            return self.err("unexpected end of input");
        }
        match self.b[self.i] {
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' => Ok(DynamicValue::Str(self.string()?)),
            b't' => self.literal("true", DynamicValue::Bool(true)),
            b'f' => self.literal("false", DynamicValue::Bool(false)),
            b'n' => self.literal("null", DynamicValue::None),
            b'-' | b'0'..=b'9' => self.number(),
            _ => self.err("unexpected character"),
        }
    }

    fn literal(&mut self, word: &str, v: DynamicValue) -> Result<DynamicValue, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            self.err(&format!("expected `{}`", word))
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.i;
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        self.i - start
    }

    fn number(&mut self) -> Result<DynamicValue, String> {
        let start = self.i;
        if self.b[self.i] == b'-' {
            self.i += 1;
        }
        if self.i < self.b.len() && self.b[self.i] == b'0' {
            self.i += 1;
            if self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                return self.err("leading zeros are not allowed");
            }
        } else if self.digits() == 0 {
            return self.err("expected a digit");
        }
        let mut is_float = false;
        if self.i < self.b.len() && self.b[self.i] == b'.' {
            is_float = true;
            self.i += 1;
            if self.digits() == 0 {
                return self.err("expected a digit after `.`");
            }
        }
        if self.i < self.b.len() && (self.b[self.i] == b'e' || self.b[self.i] == b'E') {
            is_float = true;
            self.i += 1;
            if self.i < self.b.len() && (self.b[self.i] == b'+' || self.b[self.i] == b'-') {
                self.i += 1;
            }
            if self.digits() == 0 {
                return self.err("expected a digit in the exponent");
            }
        }
        let text = &self.src[start..self.i];
        if !is_float {
            if let Ok(n) = text.parse::<i64>() {
                return Ok(DynamicValue::Int(n));
            }
        }
        match text.parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(DynamicValue::Float(f)),
            _ => self.err("number out of range"),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        if self.i + 4 > self.b.len() {
            return self.err("truncated \\u escape");
        }
        let mut n = 0u32;
        for k in 0..4 {
            match (self.b[self.i + k] as char).to_digit(16) {
                Some(d) => n = n * 16 + d,
                None => return self.err("invalid \\u escape"),
            }
        }
        self.i += 4;
        Ok(n)
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1; // opening quote
        let mut out = String::new();
        loop {
            if self.i >= self.b.len() {
                return self.err("unterminated string");
            }
            let c = self.b[self.i];
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.i += 1;
                    if self.i >= self.b.len() {
                        return self.err("unterminated string");
                    }
                    let e = self.b[self.i];
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                if self.b[self.i..].starts_with(b"\\u") {
                                    self.i += 2;
                                    let lo = self.hex4()?;
                                    if !(0xDC00..0xE000).contains(&lo) {
                                        return self.err("invalid low surrogate");
                                    }
                                    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                                } else {
                                    return self.err("lone high surrogate");
                                }
                            } else if (0xDC00..0xE000).contains(&hi) {
                                return self.err("lone low surrogate");
                            } else {
                                hi
                            };
                            match char::from_u32(cp) {
                                Some(ch) => out.push(ch),
                                None => return self.err("invalid code point"),
                            }
                        }
                        _ => {
                            self.i -= 1;
                            return self.err("invalid escape");
                        }
                    }
                }
                0..=0x1f => return self.err("control character in string"),
                _ => {
                    // copy a whole UTF-8 character (the source is a valid &str)
                    let ch = self.src[self.i..].chars().next().unwrap();
                    out.push(ch);
                    self.i += ch.len_utf8();
                }
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<DynamicValue, String> {
        if depth >= __OX_JSON_MAX_DEPTH {
            return self.err("nesting is too deep");
        }
        self.i += 1;
        let mut items = Vec::new();
        self.ws();
        if self.i < self.b.len() && self.b[self.i] == b']' {
            self.i += 1;
            return Ok(DynamicValue::list(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.ws();
            if self.i >= self.b.len() {
                return self.err("unterminated array");
            }
            match self.b[self.i] {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Ok(DynamicValue::list(items));
                }
                _ => return self.err("expected `,` or `]`"),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<DynamicValue, String> {
        if depth >= __OX_JSON_MAX_DEPTH {
            return self.err("nesting is too deep");
        }
        self.i += 1;
        let mut entries: Vec<(DynamicValue, DynamicValue)> = Vec::new();
        let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        self.ws();
        if self.i < self.b.len() && self.b[self.i] == b'}' {
            self.i += 1;
            return Ok(__ox_map_from(entries));
        }
        loop {
            self.ws();
            if self.i >= self.b.len() || self.b[self.i] != b'"' {
                return self.err("expected a string key");
            }
            let key = self.string()?;
            self.ws();
            if self.i >= self.b.len() || self.b[self.i] != b':' {
                return self.err("expected `:`");
            }
            self.i += 1;
            let v = self.value(depth + 1)?;
            match index.get(&key) {
                Some(&at) => entries[at].1 = v,
                None => {
                    index.insert(key.clone(), entries.len());
                    entries.push((DynamicValue::Str(key), v));
                }
            }
            self.ws();
            if self.i >= self.b.len() {
                return self.err("unterminated object");
            }
            match self.b[self.i] {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Ok(__ox_map_from(entries));
                }
                _ => return self.err("expected `,` or `}`"),
            }
        }
    }
}

// json_parse(text) -> Result: objects -> Map, arrays -> List, integers -> Int,
// other numbers -> Float, strings, bools, null -> None.
pub fn __ox_json_parse(text: DynamicValue) -> DynamicValue {
    let text = __ox_str_arg(&text, "json_parse");
    let mut p = __OxJsonParser { src: &text, b: text.as_bytes(), i: 0 };
    let result = p.value(0).and_then(|v| {
        p.ws();
        if p.i < p.b.len() {
            p.err("unexpected trailing characters")
        } else {
            Ok(v)
        }
    });
    match result {
        Ok(v) => __ox_result_ok(v),
        Err(m) => __ox_result_err(m),
    }
}

fn __ox_json_escape(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn __ox_json_write(v: &DynamicValue, pretty: bool, level: usize, out: &mut String) -> Result<(), String> {
    if level > __OX_JSON_MAX_DEPTH * 2 {
        return Err("value is nested too deeply to serialize".to_string());
    }
    let nl = |out: &mut String, lvl: usize| {
        if pretty {
            out.push('\n');
            for _ in 0..lvl {
                out.push_str("  ");
            }
        }
    };
    match v {
        DynamicValue::None => out.push_str("null"),
        DynamicValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        DynamicValue::Int(n) => out.push_str(&n.to_string()),
        DynamicValue::Float(f) => {
            if !f.is_finite() {
                return Err("cannot serialize a non-finite Float (NaN or infinity) as JSON".to_string());
            }
            out.push_str(&format!("{:?}", f));
        }
        DynamicValue::Str(s) => __ox_json_escape(s, out),
        DynamicValue::List(items) | DynamicValue::Tuple(items) => {
            if items.is_empty() {
                out.push_str("[]");
            } else {
                out.push('[');
                for (k, item) in items.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    nl(out, level + 1);
                    __ox_json_write(item, pretty, level + 1, out)?;
                }
                nl(out, level);
                out.push(']');
            }
        }
        DynamicValue::Map(entries) => {
            if entries.len() == 0 {
                out.push_str("{}");
            } else {
                out.push('{');
                for (k, (key, val)) in entries.iter().enumerate() {
                    let key = match key {
                        DynamicValue::Str(s) => s,
                        other => return Err(format!("JSON object keys must be Strings, got {:?}", other)),
                    };
                    if k > 0 {
                        out.push(',');
                    }
                    nl(out, level + 1);
                    __ox_json_escape(key, out);
                    out.push(':');
                    if pretty {
                        out.push(' ');
                    }
                    __ox_json_write(val, pretty, level + 1, out)?;
                }
                nl(out, level);
                out.push('}');
            }
        }
        DynamicValue::Struct(_, fields) => {
            if fields.is_empty() {
                out.push_str("{}");
            } else {
                out.push('{');
                for (k, (name, val)) in fields.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    nl(out, level + 1);
                    __ox_json_escape(name, out);
                    out.push(':');
                    if pretty {
                        out.push(' ');
                    }
                    __ox_json_write(val, pretty, level + 1, out)?;
                }
                nl(out, level);
                out.push('}');
            }
        }
        DynamicValue::Enum(name, variant, _) => {
            return Err(format!("cannot serialize the enum value {}::{} as JSON", name, variant));
        }
        DynamicValue::Function(_) => return Err("cannot serialize a function as JSON".to_string()),
    }
    Ok(())
}

fn __ox_json_emit(v: DynamicValue, pretty: bool) -> DynamicValue {
    let mut out = String::new();
    match __ox_json_write(&v, pretty, 0, &mut out) {
        Ok(()) => __ox_result_ok(DynamicValue::Str(out)),
        Err(m) => __ox_result_err(m),
    }
}

pub fn __ox_json_stringify(v: DynamicValue) -> DynamicValue {
    __ox_json_emit(v, false)
}

pub fn __ox_json_pretty(v: DynamicValue) -> DynamicValue {
    __ox_json_emit(v, true)
}

// ------------------------------------------------------------------ HTTP
// Minimal blocking HTTP/1.1 GET over std::net::TcpStream. Plain http only:
// there is no TLS, redirects are not followed, and it is unavailable on wasm.
fn __ox_http_fetch(url: &str) -> Result<DynamicValue, String> {
    use std::io::{Read, Write};
    use std::net::ToSocketAddrs;
    if cfg!(target_family = "wasm") {
        return Err("http_get is not supported under wasm (no sockets)".to_string());
    }
    let rest = match url.strip_prefix("http://") {
        Some(r) => r,
        None => {
            return Err(if url.starts_with("https://") {
                "https is not supported: http_get speaks plain http only (no TLS)".to_string()
            } else {
                format!("unsupported or malformed url `{}` (expected http://host[:port]/path)", url)
            });
        }
    };
    let (authority, path) = match rest.find(|c| c == '/' || c == '?') {
        Some(p) if rest.as_bytes()[p] == b'/' => (&rest[..p], rest[p..].to_string()),
        Some(p) => (&rest[..p], format!("/{}", &rest[p..])),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() || authority.contains(char::is_whitespace) || authority.contains('@') {
        return Err(format!("malformed url `{}`", url));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => match p.parse::<u16>() {
            Ok(n) => (h, n),
            Err(_) => return Err(format!("invalid port `{}` in url `{}`", p, url)),
        },
        None => (authority, 80u16),
    };
    if host.is_empty() || path.contains(char::is_whitespace) {
        return Err(format!("malformed url `{}`", url));
    }
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {}: {}", host, e))?
        .next()
        .ok_or_else(|| format!("cannot resolve {}", host))?;
    let timeout = std::time::Duration::from_secs(20);
    let mut stream = std::net::TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("cannot connect to {}:{}: {}", host, port, e))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let host_header = if port == 80 { host.to_string() } else { format!("{}:{}", host, port) };
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: oxidized\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        path, host_header
    );
    stream.write_all(request.as_bytes()).map_err(|e| format!("request failed: {}", e))?;
    let mut raw = Vec::new();
    let mut limited = (&mut stream).take(64 * 1024 * 1024);
    if let Err(e) = limited.read_to_end(&mut raw) {
        if raw.is_empty() {
            return Err(format!("read failed: {}", e));
        }
    }
    let split = match raw.windows(4).position(|w| w == b"\r\n\r\n") {
        Some(p) => p,
        None => return Err("malformed response: no end of headers".to_string()),
    };
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let body_raw = &raw[split + 4..];
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let version_ok = parts.next().map_or(false, |v| v.starts_with("HTTP/"));
    let status = match (version_ok, parts.next().and_then(|s| s.parse::<i64>().ok())) {
        (true, Some(n)) => n,
        _ => return Err(format!("malformed status line `{}`", status_line)),
    };
    let mut headers: Vec<(DynamicValue, DynamicValue)> = Vec::new();
    let mut chunked = false;
    let mut length: Option<usize> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_lowercase();
            let v = v.trim().to_string();
            if k == "transfer-encoding" && v.to_lowercase().contains("chunked") {
                chunked = true;
            }
            if k == "content-length" {
                length = v.parse::<usize>().ok();
            }
            match headers.iter_mut().find(|(hk, _)| matches!(hk, DynamicValue::Str(s) if *s == k)) {
                Some((_, hv)) => {
                    let joined = format!("{}, {}", hv.to_string(), v);
                    *hv = DynamicValue::Str(joined);
                }
                None => headers.push((DynamicValue::Str(k), DynamicValue::Str(v))),
            }
        }
    }
    let body_bytes: Vec<u8> = if chunked {
        let mut out = Vec::new();
        let mut pos = 0usize;
        loop {
            let eol = match body_raw[pos..].windows(2).position(|w| w == b"\r\n") {
                Some(p) => pos + p,
                None => return Err("malformed chunked body".to_string()),
            };
            let size_text = String::from_utf8_lossy(&body_raw[pos..eol]).to_string();
            let size_text = size_text.split(';').next().unwrap_or("").trim().to_string();
            let size = usize::from_str_radix(&size_text, 16).map_err(|_| "malformed chunk size".to_string())?;
            pos = eol + 2;
            if size == 0 {
                break;
            }
            if pos + size > body_raw.len() {
                return Err("truncated chunked body".to_string());
            }
            out.extend_from_slice(&body_raw[pos..pos + size]);
            pos += size + 2;
            if pos > body_raw.len() {
                return Err("truncated chunked body".to_string());
            }
        }
        out
    } else if let Some(n) = length {
        body_raw[..n.min(body_raw.len())].to_vec()
    } else {
        body_raw.to_vec()
    };
    let body = String::from_utf8_lossy(&body_bytes).to_string();
    Ok(__ox_map_from(vec![
        (DynamicValue::Str("status".to_string()), DynamicValue::Int(status)),
        (DynamicValue::Str("headers".to_string()), __ox_map_from(headers)),
        (DynamicValue::Str("body".to_string()), DynamicValue::Str(body)),
    ]))
}

pub fn __ox_http_get(url: DynamicValue) -> DynamicValue {
    let u = __ox_str_arg(&url, "http_get");
    match __ox_http_fetch(&u) {
        Ok(v) => __ox_result_ok(v),
        Err(m) => __ox_result_err(m),
    }
}
"##;
