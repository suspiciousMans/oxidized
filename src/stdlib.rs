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
    __ox_io_result(__ox_write_atomic(&p, t.as_bytes()).map(|_| DynamicValue::None), &p)
}

// Writes `data` to a temp file beside `path`, flushes it to disk, then renames
// it over `path`, so a crash mid-write leaves the old file intact rather than
// a truncated one. The temp file is removed if anything fails.
fn __ox_write_atomic(path: &str, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    // std::process::id() panics on wasm; there the counter alone is unique (single-threaded).
    let pid = if cfg!(target_family = "wasm") { 0 } else { std::process::id() };
    let tmp = format!("{}.oxtmp{}_{}", path, pid, SEQ.fetch_add(1, Ordering::SeqCst));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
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
    let want = __ox_uidx(width.as_i64().max(0));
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
    DynamicValue::Str(s.repeat(__ox_uidx(n.as_i64().max(0))))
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
// ------------------------------------------------------------ http_serve
// HTTP/1.1 server on 127.0.0.1 with keep-alive support. Each request is
// handed to the handler as a Map {method, path, query, headers, body}; the
// handler returns a String (sent as 200 text/plain) or a Map
// {status, body, headers}. Connections loop requests until Connection: close,
// HTTP/1.0, idle timeout (5s), or 100 requests per connection.
// Blocks while serving; returns Err only if binding fails.
// Err(status) is the HTTP status to answer with: 400 malformed, 408 stalled
// or timed out, 413 body too large, 431 headers too large.
fn __ox_http_read_request(stream: &mut std::net::TcpStream) -> Result<(String, String, Vec<(String, String)>, String, bool), i64> {
    use std::io::Read;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let started = std::time::Instant::now();
    let timed_out = |e: &std::io::Error| matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
    let head_end;
    loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            head_end = p;
            break;
        }
        if buf.len() > 65536 {
            return Err(431);
        }
        // Overall budget: a client dribbling one byte at a time can't hold a thread forever.
        if started.elapsed() > std::time::Duration::from_secs(15) {
            return Err(408);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(if timed_out(&e) { 408 } else { 400 }),
        }
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(400)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or(400)?.to_string();
    let target = parts.next().ok_or(400)?.to_string();
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if let Some(i) = line.find(':') {
            headers.push((line[..i].trim().to_lowercase(), line[i + 1..].trim().to_string()));
        }
    }
    let clen: usize = match headers.iter().find(|(k, _)| k.as_str() == "content-length") {
        Some((_, v)) => v.parse().map_err(|_| 400)?,
        None => 0,
    };
    if clen > 16 * 1024 * 1024 {
        return Err(413);
    }
    let mut body: Vec<u8> = buf[head_end + 4..].to_vec();
    while body.len() < clen {
        if started.elapsed() > std::time::Duration::from_secs(60) {
            return Err(408);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(if timed_out(&e) { 408 } else { 400 }),
        }
    }
    body.truncate(clen);
    
    // Determine if we should keep the connection alive.
    // Default: HTTP/1.1 keeps alive, HTTP/1.0 closes.
    let http_version = request_line.split_whitespace().nth(2).unwrap_or("HTTP/1.1");
    let mut keep_alive = http_version.contains("1.1");
    
    // Check Connection header: explicit "close" means no keep-alive.
    if let Some((_, conn_val)) = headers.iter().find(|(k, _)| k == "connection") {
        let conn_lower = conn_val.to_lowercase();
        if conn_lower.contains("close") {
            keep_alive = false;
        }
    }
    
    Ok((method, target, headers, String::from_utf8_lossy(&body).to_string(), keep_alive))
}

fn __ox_http_build_req(method: &str, target: &str, headers: &[(String, String)], body: &str) -> DynamicValue {
    let (path, query) = match target.find('?') {
        Some(i) => (&target[..i], &target[i + 1..]),
        None => (target, ""),
    };
    let hm = __ox_map_from(
        headers
            .iter()
            .map(|(k, v)| (DynamicValue::Str(k.clone()), DynamicValue::Str(v.clone())))
            .collect(),
    );
    __ox_map_from(vec![
        (DynamicValue::Str("method".to_string()), DynamicValue::Str(method.to_string())),
        (DynamicValue::Str("path".to_string()), DynamicValue::Str(path.to_string())),
        (DynamicValue::Str("query".to_string()), DynamicValue::Str(query.to_string())),
        (DynamicValue::Str("headers".to_string()), hm),
        (DynamicValue::Str("body".to_string()), DynamicValue::Str(body.to_string())),
    ])
}

fn __ox_http_reply(v: DynamicValue) -> (i64, Vec<(String, String)>, String) {
    match v {
        DynamicValue::Str(s) => (200, Vec::new(), s),
        DynamicValue::Struct(ref name, ref fields) if name == "Response" => {
            let status = fields
                .iter()
                .find(|(n, _)| n == "status")
                .and_then(|(_, v)| {
                    if let DynamicValue::Int(i) = v {
                        Some(*i)
                    } else {
                        None
                    }
                })
                .unwrap_or(200);
            let body = fields
                .iter()
                .find(|(n, _)| n == "body")
                .and_then(|(_, v)| {
                    if let DynamicValue::Str(s) = v {
                        Some(s.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            let mut hdrs: Vec<(String, String)> = Vec::new();
            if let Some((_, DynamicValue::Map(hm))) = fields.iter().find(|(n, _)| n == "headers") {
                for (k, v) in hm.iter() {
                    if let DynamicValue::Str(k) = k {
                        match v {
                            DynamicValue::Str(v) => hdrs.push((k.clone(), v.clone())),
                            DynamicValue::List(items) => {
                                for it in items.iter() {
                                    if let DynamicValue::Str(s) = it {
                                        hdrs.push((k.clone(), s.clone()));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            (status, hdrs, body)
        }
        DynamicValue::Map(m) => {
            let status = match m.get(&DynamicValue::Str("status".to_string())) {
                Some(DynamicValue::Int(i)) => *i,
                _ => 200,
            };
            let body = match m.get(&DynamicValue::Str("body".to_string())) {
                Some(DynamicValue::Str(s)) => s.clone(),
                _ => String::new(),
            };
            let mut hdrs: Vec<(String, String)> = Vec::new();
            if let Some(DynamicValue::Map(hm)) = m.get(&DynamicValue::Str("headers".to_string())) {
                for (k, v) in hm.iter() {
                    if let DynamicValue::Str(k) = k {
                        match v {
                            DynamicValue::Str(v) => hdrs.push((k.clone(), v.clone())),
                            DynamicValue::List(items) => {
                                for it in items.iter() {
                                    if let DynamicValue::Str(s) = it {
                                        hdrs.push((k.clone(), s.clone()));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            (status, hdrs, body)
        }
        _ => (500, Vec::new(), "handler must return a String, Response struct, or a Map".to_string()),
    }
}

fn __ox_http_write_response(stream: &mut std::net::TcpStream, status: i64, headers: Vec<(String, String)>, body: &str, keep_alive: bool) {
    use std::io::Write;
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    };
    let mut out = format!("HTTP/1.1 {} {}\r\n", status, reason);
    let mut has_ct = false;
    for (k, v) in &headers {
        if k.to_lowercase() == "content-type" {
            has_ct = true;
        }
        let k: String = k.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        let v: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        out.push_str(&format!("{}: {}\r\n", k, v));
    }
    if !has_ct {
        out.push_str("Content-Type: text/plain; charset=utf-8\r\n");
    }
    out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    if keep_alive {
        out.push_str("Connection: keep-alive\r\n");
    } else {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    out.push_str(body);
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

type __OxReply = (i64, Vec<(String, String)>, String);
type __OxJob = (String, String, Vec<(String, String)>, String, std::sync::mpsc::Sender<__OxReply>);

// Concurrency model: one thread per connection does the socket I/O (read,
// parse, write), so a slow or stalled client never blocks anyone else. The
// handler itself always runs on the calling thread, one request at a time,
// because the value model (Rc) is not thread-safe. A panic inside the handler
// becomes a 500 and the server keeps running.
pub fn __ox_http_serve(port: DynamicValue, handler: DynamicValue) -> DynamicValue {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    if cfg!(target_family = "wasm") {
        return __ox_result_err("http_serve is not supported under wasm (no sockets)".to_string());
    }
    let port_n: u16 = match port {
        DynamicValue::Int(n) if (0..=65535).contains(&n) => n as u16,
        _ => return __ox_result_err("http_serve: port must be an Int in 0..=65535".to_string()),
    };
    let f = match handler {
        DynamicValue::Function(f) => f,
        _ => return __ox_result_err("http_serve: handler must be a function".to_string()),
    };
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port_n)) {
        Ok(l) => l,
        Err(e) => return __ox_result_err(format!("http_serve: cannot bind 127.0.0.1:{}: {}", port_n, e)),
    };
    eprintln!("http_serve: listening on http://127.0.0.1:{}", port_n);
    let (tx, rx) = mpsc::channel::<__OxJob>();
    let active = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let mut stream = match conn {
                Ok(s) => s,
                Err(_) => continue,
            };
            if active.load(Ordering::SeqCst) >= 256 {
                __ox_http_write_response(&mut stream, 503, Vec::new(), "server busy", false);
                continue;
            }
            active.fetch_add(1, Ordering::SeqCst);
            let tx = tx.clone();
            let active = active.clone();
            std::thread::spawn(move || {
                // Keep-alive loop: max 100 requests per connection, 5s idle timeout between requests.
                let mut req_count = 0;
                loop {
                    // Set timeout for reading requests: 5s idle between requests.
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    match __ox_http_read_request(&mut stream) {
                        Ok((method, target, headers, body, keep_alive_req)) => {
                            req_count += 1;
                            let (rtx, rrx) = mpsc::channel::<__OxReply>();
                            if tx.send((method, target, headers, body, rtx)).is_ok() {
                                match rrx.recv() {
                                    Ok((status, hdrs, text)) => {
                                        // Send response, respecting keep_alive flag and max requests.
                                        let should_close = !keep_alive_req || req_count >= 100;
                                        __ox_http_write_response(&mut stream, status, hdrs, &text, !should_close);
                                        if should_close {
                                            break;
                                        }
                                        // Continue loop to read next request (with 5s timeout).
                                    }
                                    Err(_) => {
                                        __ox_http_write_response(&mut stream, 500, Vec::new(), "internal error", false);
                                        break;
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                        Err(code) => {
                            // Read error: if it's a timeout (408) after a request, silently close.
                            // If it's a real protocol error, send an error response.
                            if code != 408 || req_count == 0 {
                                __ox_http_write_response(&mut stream, code, Vec::new(), "request rejected", false);
                            }
                            break;
                        }
                    }
                }
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    for (method, target, headers, body, rtx) in rx {
        let t0 = std::time::Instant::now();
        let req = __ox_http_build_req(&method, &target, &headers, &body);
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f.call(vec![req])));
        let reply = match out {
            Ok(v) => __ox_http_reply(v),
            Err(_) => (500, Vec::new(), "internal server error".to_string()),
        };
        eprintln!("{} {} -> {} ({} ms)", method, target, reply.0, t0.elapsed().as_millis());
        let _ = rtx.send(reply);
    }
    __ox_result_ok(DynamicValue::None)
}
// ----------------------------------------------------------------- routing
// Percent-decodes `s` (`+` becomes a space only when `plus` is set, i.e. in
// query strings). Malformed escapes are kept literally.
fn __ox_pct_decode(s: &str, plus: bool) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if c == b'+' && plus {
            out.push(b' ');
        } else {
            out.push(c);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

// route_match("/api/items/:id", "/api/items/7") -> Ok({"id": "7"}); a
// non-matching path is Err("no match"). `:name` binds one segment (decoded),
// a final `*` binds the rest of the path under the key "*". Empty segments
// (leading, trailing or doubled slashes) are ignored, so "/a/" matches "/a".
pub fn __ox_route_match(pattern: DynamicValue, path: DynamicValue) -> DynamicValue {
    let pat = __ox_str_arg(&pattern, "route_match");
    let pth = __ox_str_arg(&path, "route_match");
    let psegs: Vec<&str> = pat.split('/').filter(|s| !s.is_empty()).collect();
    let tsegs: Vec<&str> = pth.split('/').filter(|s| !s.is_empty()).collect();
    let mut params: Vec<(DynamicValue, DynamicValue)> = Vec::new();
    for (i, ps) in psegs.iter().enumerate() {
        if *ps == "*" && i == psegs.len() - 1 {
            let rest = if i <= tsegs.len() { tsegs[i..].join("/") } else { String::new() };
            params.push((DynamicValue::Str("*".to_string()), DynamicValue::Str(__ox_pct_decode(&rest, false))));
            return __ox_result_ok(__ox_map_from(params));
        }
        if i >= tsegs.len() {
            return __ox_result_err("no match".to_string());
        }
        if let Some(name) = ps.strip_prefix(':') {
            params.push((DynamicValue::Str(name.to_string()), DynamicValue::Str(__ox_pct_decode(tsegs[i], false))));
        } else if *ps != tsegs[i] {
            return __ox_result_err("no match".to_string());
        }
    }
    if tsegs.len() != psegs.len() {
        return __ox_result_err("no match".to_string());
    }
    __ox_result_ok(__ox_map_from(params))
}

// query_parse("a=1&b=x%20y") -> {"a": "1", "b": "x y"}. Values are Strings;
// a key without `=` maps to ""; a repeated key keeps the last value.
pub fn __ox_query_parse(query: DynamicValue) -> DynamicValue {
    let q = __ox_str_arg(&query, "query_parse");
    let mut pairs: Vec<(DynamicValue, DynamicValue)> = Vec::new();
    for part in q.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = match part.find('=') {
            Some(i) => (&part[..i], &part[i + 1..]),
            None => (part, ""),
        };
        pairs.push((DynamicValue::Str(__ox_pct_decode(k, true)), DynamicValue::Str(__ox_pct_decode(v, true))));
    }
    __ox_map_from(pairs)
}
// ---------------------------------------------------------- cookies / crypto
// cookie_parse("a=1; b=x%20y") -> {"a": "1", "b": "x y"}. Values are decoded
// Strings; pairs without `=` are skipped; the first duplicate wins.
pub fn __ox_cookie_parse(header: DynamicValue) -> DynamicValue {
    let h = __ox_str_arg(&header, "cookie_parse");
    let mut pairs: Vec<(DynamicValue, DynamicValue)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for part in h.split(';') {
        let part = part.trim();
        if let Some(i) = part.find('=') {
            let k = part[..i].trim().to_string();
            if k.is_empty() || seen.contains(&k) {
                continue;
            }
            seen.push(k.clone());
            pairs.push((DynamicValue::Str(k), DynamicValue::Str(__ox_pct_decode(part[i + 1..].trim(), false))));
        }
    }
    __ox_map_from(pairs)
}

fn __ox_sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3].wrapping_add(t1);
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = t1.wrapping_add(t2);
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

fn __ox_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

// sha256("abc") -> 64-char lowercase hex digest of the UTF-8 bytes.
pub fn __ox_sha256(s: DynamicValue) -> DynamicValue {
    let t = __ox_str_arg(&s, "sha256");
    DynamicValue::Str(__ox_hex(&__ox_sha256_bytes(t.as_bytes())))
}

// hmac_sha256(key, message) -> hex MAC (RFC 2104). Sign cookies with it and
// compare with const_time_eq.
pub fn __ox_hmac_sha256(key: DynamicValue, msg: DynamicValue) -> DynamicValue {
    let k = __ox_str_arg(&key, "hmac_sha256");
    let m = __ox_str_arg(&msg, "hmac_sha256");
    let mut kb = k.into_bytes();
    if kb.len() > 64 {
        kb = __ox_sha256_bytes(&kb).to_vec();
    }
    kb.resize(64, 0);
    let mut inner: Vec<u8> = kb.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(m.as_bytes());
    let ih = __ox_sha256_bytes(&inner);
    let mut outer: Vec<u8> = kb.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&ih);
    DynamicValue::Str(__ox_hex(&__ox_sha256_bytes(&outer)))
}

// const_time_eq(a, b) -> Bool; does not stop at the first differing byte.
pub fn __ox_const_time_eq(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    let x = __ox_str_arg(&a, "const_time_eq");
    let y = __ox_str_arg(&b, "const_time_eq");
    let mut diff = (x.len() ^ y.len()) as u8;
    for (p, q) in x.bytes().zip(y.bytes()) {
        diff |= p ^ q;
    }
    DynamicValue::Bool(diff == 0)
}

// random_hex(n) -> 2n hex chars. Each 8 bytes come from SHA-256 over fresh
// OS-seeded std RandomState output, the clock and a counter. Fine for session
// ids and CSRF tokens; not a replacement for a vetted CSPRNG for key material.
pub fn __ox_random_hex(n: DynamicValue) -> DynamicValue {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTR: AtomicU64 = AtomicU64::new(0);
    let want = match n {
        DynamicValue::Int(i) if (0..=4096).contains(&i) => i as usize,
        _ => panic!("random_hex() expects an Int in 0..=4096"),
    };
    if let Some(bytes) = __ox_os_random(want) {
        return DynamicValue::Str(__ox_hex(&bytes));
    }
    let mut out: Vec<u8> = Vec::with_capacity(want + 32);
    while out.len() < want {
        let mut seed: Vec<u8> = Vec::new();
        for _ in 0..4 {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(CTR.fetch_add(1, Ordering::SeqCst));
            seed.extend_from_slice(&h.finish().to_le_bytes());
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        seed.extend_from_slice(&nanos.to_le_bytes());
        out.extend_from_slice(&__ox_sha256_bytes(&seed));
    }
    out.truncate(want);
    DynamicValue::Str(__ox_hex(&out))
}
// ----------------------------------------------------------- http_serve_pool
// http_serve_pool(port, workers, handler): like http_serve, but N worker
// threads run the handler in parallel. `handler` is any function value (a
// named fn or a closure); the same function is shared by every worker, so
// values it captures are shared too (read-only captures are free; for
// mutable state use shared_get/shared_set/shared_update or with_lock).
type __OxPoolReply = (i64, Vec<(String, String)>, String);
type __OxPoolJob = (String, String, Vec<(String, String)>, String, std::sync::mpsc::Sender<__OxPoolReply>);

pub fn __ox_http_serve_pool(port: DynamicValue, workers: DynamicValue, handler: DynamicValue) -> DynamicValue {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    let handler = match handler {
        DynamicValue::Function(f) => f,
        other => return __ox_result_err(format!("http_serve_pool: the handler must be a function, got {:?}", other)),
    };
    if cfg!(target_family = "wasm") {
        return __ox_result_err("http_serve_pool is not supported under wasm (no sockets)".to_string());
    }
    let port_n: u16 = match port {
        DynamicValue::Int(n) if (0..=65535).contains(&n) => n as u16,
        _ => return __ox_result_err("http_serve_pool: port must be an Int in 0..=65535".to_string()),
    };
    let n_workers: usize = match workers {
        DynamicValue::Int(n) if (1..=64).contains(&n) => n as usize,
        _ => return __ox_result_err("http_serve_pool: workers must be an Int in 1..=64".to_string()),
    };
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port_n)) {
        Ok(l) => l,
        Err(e) => return __ox_result_err(format!("http_serve_pool: cannot bind 127.0.0.1:{}: {}", port_n, e)),
    };
    eprintln!("http_serve_pool: listening on http://127.0.0.1:{} with {} workers", port_n, n_workers);
    let (tx, rx) = mpsc::channel::<__OxPoolJob>();
    let rx = Arc::new(Mutex::new(rx));
    for id in 0..n_workers {
        let rx = Arc::clone(&rx);
        let handler = handler.clone();
        let spawned = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
            __ox_set_stack_base();
            loop {
                // Hold the queue lock only while waiting for a job, never while running one.
                let job = match rx.lock() {
                    Ok(guard) => guard.recv(),
                    Err(_) => return,
                };
                let (method, target, headers, body, rtx) = match job {
                    Ok(j) => j,
                    Err(_) => return,
                };
                let t0 = std::time::Instant::now();
                let req = __ox_http_build_req(&method, &target, &headers, &body);
                let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler.call(vec![req])));
                let reply = match out {
                    Ok(v) => __ox_http_reply(v),
                    Err(_) => (500, Vec::new(), "internal server error".to_string()),
                };
                eprintln!("{} {} -> {} ({} ms) [w{}]", method, target, reply.0, t0.elapsed().as_millis(), id);
                let _ = rtx.send(reply);
            }
        });
        if let Err(e) = spawned {
            return __ox_result_err(format!("http_serve_pool: cannot start worker {}: {}", id, e));
        }
    }
    let active = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let mut stream = match conn {
            Ok(s) => s,
            Err(_) => continue,
        };
        if active.load(Ordering::SeqCst) >= 256 {
            __ox_http_write_response(&mut stream, 503, Vec::new(), "server busy", false);
            continue;
        }
        active.fetch_add(1, Ordering::SeqCst);
        let tx = tx.clone();
        let active = Arc::clone(&active);
        std::thread::spawn(move || {
            // Keep-alive loop: max 100 requests per connection, 5s idle timeout between requests.
            let mut req_count = 0;
            loop {
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                match __ox_http_read_request(&mut stream) {
                    Ok((method, target, headers, body, keep_alive_req)) => {
                        req_count += 1;
                        let (rtx, rrx) = mpsc::channel::<__OxPoolReply>();
                        if tx.send((method, target, headers, body, rtx)).is_ok() {
                            match rrx.recv() {
                                Ok((status, hdrs, text)) => {
                                    let should_close = !keep_alive_req || req_count >= 100;
                                    __ox_http_write_response(&mut stream, status, hdrs, &text, !should_close);
                                    if should_close {
                                        break;
                                    }
                                }
                                Err(_) => {
                                    __ox_http_write_response(&mut stream, 500, Vec::new(), "internal error", false);
                                    break;
                                }
                            }
                        } else {
                            break;
                        }
                    }
                    Err(code) => {
                        if code != 408 || req_count == 0 {
                            __ox_http_write_response(&mut stream, code, Vec::new(), "request rejected", false);
                        }
                        break;
                    }
                }
            }
            active.fetch_sub(1, Ordering::SeqCst);
        });
    }
    __ox_result_ok(DynamicValue::None)
}

// with_lock(name, f): runs `f()` while holding the process-wide lock called
// `name`, and returns its result. Use it around read-modify-write sections
// (e.g. load items.json, change, save) when several workers share state.
// The lock is released even if `f` panics. It is NOT re-entrant: calling
// with_lock with the same name from inside `f` deadlocks.
pub fn __ox_with_lock(name: DynamicValue, f: DynamicValue) -> DynamicValue {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = __ox_str_arg(&name, "with_lock");
    let func = match f {
        DynamicValue::Function(func) => func,
        other => panic!("type error: with_lock() expects a function, got {:?}", other),
    };
    let lock = {
        let mut table = LOCKS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(table.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
    };
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    func.call(Vec::new())
}

// assert_eq(a, b) / assert_ne(a, b): panic with both values when the check fails.
pub fn __ox_assert_eq(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    if a != b {
        let (l, r) = (a.to_string(), b.to_string());
        if l == r {
            // Same text, different kinds (`1` and `"1"`): say which is which.
            let kind = |v: &DynamicValue| match v {
                DynamicValue::Int(_) => "Int",
                DynamicValue::Float(_) => "Float",
                DynamicValue::Str(_) => "String",
                DynamicValue::Bool(_) => "Bool",
                DynamicValue::List(_) => "List",
                DynamicValue::Tuple(_) => "Tuple",
                DynamicValue::Map(_) => "Map",
                DynamicValue::Struct(..) => "Struct",
                DynamicValue::Enum(..) => "Enum",
                DynamicValue::Function(_) => "Function",
                DynamicValue::None => "None",
            };
            panic!("assert_eq failed: left={} ({}), right={} ({})", l, kind(&a), r, kind(&b));
        }
        panic!("assert_eq failed: left={}, right={}", l, r);
    }
    DynamicValue::None
}

pub fn __ox_assert_ne(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    if a == b {
        panic!("assert_ne failed: both sides are {}", a.to_string());
    }
    DynamicValue::None
}

// ------------------------------------------------------------------ SQLite
// Databases through the system SQLite library, loaded at RUNTIME with
// LoadLibraryA/GetProcAddress (hand-declared, no crates, nothing to link), so a
// program that never calls db_* needs nothing and a missing library is an
// ordinary `Err` from db_open. Values always travel as bound parameters,
// never spliced into SQL text. Windows only in this build.
#[allow(dead_code)]
mod __ox_sqlite {
    pub enum Val {
        Null,
        Int(i64),
        Float(f64),
        Text(String),
    }
    pub type Row = Vec<(String, Val)>;

    #[cfg(windows)]
    mod imp {
        use super::{Row, Val};
        use std::ffi::{c_char, c_int, c_void, CStr, CString};
        use std::sync::{Mutex, OnceLock};

        extern "system" {
            fn LoadLibraryA(name: *const c_char) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        }

        type Db = *mut c_void;
        type Stmt = *mut c_void;
        struct Api {
            initialize: unsafe extern "C" fn() -> c_int,
            open_v2: unsafe extern "C" fn(*const c_char, *mut Db, c_int, *const c_char) -> c_int,
            close_v2: unsafe extern "C" fn(Db) -> c_int,
            prepare_v2: unsafe extern "C" fn(Db, *const c_char, c_int, *mut Stmt, *mut *const c_char) -> c_int,
            step: unsafe extern "C" fn(Stmt) -> c_int,
            finalize: unsafe extern "C" fn(Stmt) -> c_int,
            errmsg: unsafe extern "C" fn(Db) -> *const c_char,
            bind_param_count: unsafe extern "C" fn(Stmt) -> c_int,
            bind_int64: unsafe extern "C" fn(Stmt, c_int, i64) -> c_int,
            bind_double: unsafe extern "C" fn(Stmt, c_int, f64) -> c_int,
            bind_text: unsafe extern "C" fn(Stmt, c_int, *const c_char, c_int, isize) -> c_int,
            bind_null: unsafe extern "C" fn(Stmt, c_int) -> c_int,
            column_count: unsafe extern "C" fn(Stmt) -> c_int,
            column_name: unsafe extern "C" fn(Stmt, c_int) -> *const c_char,
            column_type: unsafe extern "C" fn(Stmt, c_int) -> c_int,
            column_int64: unsafe extern "C" fn(Stmt, c_int) -> i64,
            column_double: unsafe extern "C" fn(Stmt, c_int) -> f64,
            column_text: unsafe extern "C" fn(Stmt, c_int) -> *const u8,
            column_blob: unsafe extern "C" fn(Stmt, c_int) -> *const u8,
            column_bytes: unsafe extern "C" fn(Stmt, c_int) -> c_int,
            total_changes: unsafe extern "C" fn(Db) -> c_int,
            last_insert_rowid: unsafe extern "C" fn(Db) -> i64,
            busy_timeout: unsafe extern "C" fn(Db, c_int) -> c_int,
        }

        unsafe fn load_api(path: &str) -> Result<Api, String> {
            let c = CString::new(path).map_err(|_| "path contains a NUL byte".to_string())?;
            let h = LoadLibraryA(c.as_ptr());
            if h.is_null() {
                return Err(format!("cannot load `{}`", path));
            }
            macro_rules! sym {
                ($name:literal) => {{
                    let p = GetProcAddress(h, concat!($name, "\0").as_ptr() as *const c_char);
                    if p.is_null() {
                        return Err(format!("`{}` has no function {} (is it a real SQLite 3?)", path, $name));
                    }
                    std::mem::transmute(p)
                }};
            }
            let api = Api {
                initialize: sym!("sqlite3_initialize"),
                open_v2: sym!("sqlite3_open_v2"),
                close_v2: sym!("sqlite3_close_v2"),
                prepare_v2: sym!("sqlite3_prepare_v2"),
                step: sym!("sqlite3_step"),
                finalize: sym!("sqlite3_finalize"),
                errmsg: sym!("sqlite3_errmsg"),
                bind_param_count: sym!("sqlite3_bind_parameter_count"),
                bind_int64: sym!("sqlite3_bind_int64"),
                bind_double: sym!("sqlite3_bind_double"),
                bind_text: sym!("sqlite3_bind_text"),
                bind_null: sym!("sqlite3_bind_null"),
                column_count: sym!("sqlite3_column_count"),
                column_name: sym!("sqlite3_column_name"),
                column_type: sym!("sqlite3_column_type"),
                column_int64: sym!("sqlite3_column_int64"),
                column_double: sym!("sqlite3_column_double"),
                column_text: sym!("sqlite3_column_text"),
                column_blob: sym!("sqlite3_column_blob"),
                column_bytes: sym!("sqlite3_column_bytes"),
                total_changes: sym!("sqlite3_total_changes"),
                last_insert_rowid: sym!("sqlite3_last_insert_rowid"),
                busy_timeout: sym!("sqlite3_busy_timeout"),
            };
            // Some builds (e.g. Python's) omit auto-initialization: calling anything else first crashes.
            let rc = (api.initialize)();
            if rc != 0 {
                return Err(format!("`{}`: sqlite3_initialize failed with code {}", path, rc));
            }
            Ok(api)
        }

        // Where to look: OXIDIZED_SQLITE_DLL (exclusively, if set), then the normal DLL search
        // path (app dir, system dirs, PATH), then any Python 3 install's DLLs folder.
        fn find_api() -> Result<Api, String> {
            if let Ok(p) = std::env::var("OXIDIZED_SQLITE_DLL") {
                return unsafe { load_api(&p) }.map_err(|e| format!("OXIDIZED_SQLITE_DLL: {}", e));
            }
            let mut tried: Vec<String> = vec!["sqlite3.dll".to_string()];
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                let root = std::path::Path::new(&local).join("Programs").join("Python");
                if let Ok(rd) = std::fs::read_dir(&root) {
                    let mut dirs: Vec<_> = rd.flatten().map(|e| e.path()).collect();
                    dirs.sort();
                    dirs.reverse();
                    for d in dirs {
                        let dll = d.join("DLLs").join("sqlite3.dll");
                        if dll.exists() {
                            tried.push(dll.display().to_string());
                        }
                    }
                }
            }
            for t in &tried {
                if let Ok(api) = unsafe { load_api(t) } {
                    return Ok(api);
                }
            }
            Err(format!(
                "SQLite library not found (tried: {}). Install a 64-bit sqlite3.dll on PATH or set OXIDIZED_SQLITE_DLL to its full path",
                tried.join(", ")
            ))
        }

        fn api() -> Result<&'static Api, String> {
            static API: OnceLock<Result<Api, String>> = OnceLock::new();
            API.get_or_init(find_api).as_ref().map_err(|e| e.clone())
        }

        // Open connections, by handle (index + 1). 0 marks a closed slot.
        static DBS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

        fn lookup(handle: i64) -> Result<Db, String> {
            let table = DBS.lock().unwrap_or_else(|e| e.into_inner());
            if handle >= 1 {
                if let Some(&p) = table.get(handle as usize - 1) {
                    if p != 0 {
                        return Ok(p as Db);
                    }
                }
            }
            Err(format!("invalid or closed database handle {}", handle))
        }

        unsafe fn msg(a: &Api, db: Db) -> String {
            let p = (a.errmsg)(db);
            if p.is_null() { "unknown SQLite error".to_string() } else { CStr::from_ptr(p).to_string_lossy().to_string() }
        }

        pub fn open(path: &str) -> Result<i64, String> {
            let a = api()?;
            let c = CString::new(path).map_err(|_| "path contains a NUL byte".to_string())?;
            unsafe {
                let mut db: Db = std::ptr::null_mut();
                // READWRITE | CREATE | FULLMUTEX
                let rc = (a.open_v2)(c.as_ptr(), &mut db, 0x2 | 0x4 | 0x10000, std::ptr::null());
                if rc != 0 {
                    let m = if db.is_null() { format!("SQLite error code {}", rc) } else { msg(a, db) };
                    if !db.is_null() {
                        (a.close_v2)(db);
                    }
                    return Err(format!("cannot open `{}`: {}", path, m));
                }
                (a.busy_timeout)(db, 5000);
                let mut table = DBS.lock().unwrap_or_else(|e| e.into_inner());
                table.push(db as usize);
                Ok(table.len() as i64)
            }
        }

        pub fn close(handle: i64) -> Result<(), String> {
            let a = api()?;
            let db = lookup(handle)?;
            unsafe {
                (a.close_v2)(db);
            }
            DBS.lock().unwrap_or_else(|e| e.into_inner())[handle as usize - 1] = 0;
            Ok(())
        }

        pub fn last_insert_id(handle: i64) -> Result<i64, String> {
            let a = api()?;
            let db = lookup(handle)?;
            Ok(unsafe { (a.last_insert_rowid)(db) })
        }

        unsafe fn bind_all(a: &Api, db: Db, stmt: Stmt, params: &[Val]) -> Result<(), String> {
            let want = (a.bind_param_count)(stmt) as usize;
            if want != params.len() {
                return Err(format!("the SQL has {} parameter(s) but {} value(s) were given", want, params.len()));
            }
            for (i, p) in params.iter().enumerate() {
                let idx = (i + 1) as c_int;
                let rc = match p {
                    Val::Null => (a.bind_null)(stmt, idx),
                    Val::Int(n) => (a.bind_int64)(stmt, idx, *n),
                    Val::Float(f) => (a.bind_double)(stmt, idx, *f),
                    // SQLITE_TRANSIENT (-1): SQLite copies the text before bind returns.
                    Val::Text(s) => (a.bind_text)(stmt, idx, s.as_ptr() as *const c_char, s.len() as c_int, -1),
                };
                if rc != 0 {
                    return Err(msg(a, db));
                }
            }
            Ok(())
        }

        unsafe fn read_row(a: &Api, stmt: Stmt) -> Row {
            let n = (a.column_count)(stmt);
            let mut row: Row = Vec::with_capacity(n as usize);
            for i in 0..n {
                let name = CStr::from_ptr((a.column_name)(stmt, i)).to_string_lossy().to_string();
                let v = match (a.column_type)(stmt, i) {
                    1 => Val::Int((a.column_int64)(stmt, i)),
                    2 => Val::Float((a.column_double)(stmt, i)),
                    3 => {
                        let p = (a.column_text)(stmt, i);
                        let len = (a.column_bytes)(stmt, i) as usize;
                        Val::Text(String::from_utf8_lossy(std::slice::from_raw_parts(p, len)).to_string())
                    }
                    4 => {
                        // BLOBs come back as lowercase hex text.
                        let len = (a.column_bytes)(stmt, i) as usize;
                        let p = (a.column_blob)(stmt, i);
                        let bytes: &[u8] = if len == 0 || p.is_null() { &[] } else { std::slice::from_raw_parts(p, len) };
                        Val::Text(bytes.iter().map(|b| format!("{:02x}", b)).collect())
                    }
                    _ => Val::Null,
                };
                row.push((name, v));
            }
            row
        }

        /// Runs `sql`. `collect` = a query: exactly one statement, rows returned.
        /// Otherwise any number of statements (params only with a single one).
        fn run(handle: i64, sql: &str, params: &[Val], collect: bool) -> Result<(i64, Vec<Row>), String> {
            let a = api()?;
            let db = lookup(handle)?;
            let csql = CString::new(sql).map_err(|_| "SQL contains a NUL byte".to_string())?;
            unsafe {
                let end = csql.as_ptr().add(csql.as_bytes().len());
                let mut cur = csql.as_ptr();
                let before = (a.total_changes)(db);
                let mut rows: Vec<Row> = Vec::new();
                let mut count = 0usize;
                loop {
                    let mut stmt: Stmt = std::ptr::null_mut();
                    let mut tail: *const c_char = cur;
                    let rc = (a.prepare_v2)(db, cur, (end as usize - cur as usize) as c_int, &mut stmt, &mut tail);
                    if rc != 0 {
                        return Err(msg(a, db));
                    }
                    let consumed = tail as usize > cur as usize;
                    if !stmt.is_null() {
                        count += 1;
                        let rest = std::slice::from_raw_parts(tail as *const u8, end as usize - tail as usize);
                        let more = rest.iter().any(|b| !b.is_ascii_whitespace() && *b != b';');
                        if (collect || !params.is_empty()) && (count > 1 || more) {
                            (a.finalize)(stmt);
                            return Err(if collect {
                                "db_query takes exactly one statement".to_string()
                            } else {
                                "parameters can only be used with a single statement".to_string()
                            });
                        }
                        let bound = if count == 1 && !params.is_empty() {
                            bind_all(a, db, stmt, params)
                        } else if (a.bind_param_count)(stmt) != 0 {
                            Err(format!("the SQL has {} parameter(s) but none were given", (a.bind_param_count)(stmt)))
                        } else {
                            Ok(())
                        };
                        if let Err(e) = bound {
                            (a.finalize)(stmt);
                            return Err(e);
                        }
                        loop {
                            match (a.step)(stmt) {
                                100 => {
                                    if collect {
                                        rows.push(read_row(a, stmt));
                                    }
                                }
                                101 => break,
                                _ => {
                                    let m = msg(a, db);
                                    (a.finalize)(stmt);
                                    return Err(m);
                                }
                            }
                        }
                        (a.finalize)(stmt);
                    }
                    if !consumed || tail as usize >= end as usize {
                        break;
                    }
                    cur = tail;
                }
                if collect && count == 0 {
                    return Err("db_query needs a statement".to_string());
                }
                Ok((((a.total_changes)(db) - before) as i64, rows))
            }
        }

        pub fn exec(handle: i64, sql: &str, params: &[Val]) -> Result<i64, String> {
            run(handle, sql, params, false).map(|(n, _)| n)
        }
        pub fn query(handle: i64, sql: &str, params: &[Val]) -> Result<Vec<Row>, String> {
            run(handle, sql, params, true).map(|(_, r)| r)
        }
    }

    #[cfg(not(windows))]
    mod imp {
        use super::{Row, Val};
        const NO: &str = "databases are only supported by Windows builds of oxidized";
        pub fn open(_: &str) -> Result<i64, String> { Err(NO.to_string()) }
        pub fn close(_: i64) -> Result<(), String> { Err(NO.to_string()) }
        pub fn last_insert_id(_: i64) -> Result<i64, String> { Err(NO.to_string()) }
        pub fn exec(_: i64, _: &str, _: &[Val]) -> Result<i64, String> { Err(NO.to_string()) }
        pub fn query(_: i64, _: &str, _: &[Val]) -> Result<Vec<Row>, String> { Err(NO.to_string()) }
    }

    pub use self::imp::{close, exec, last_insert_id, open, query};
}

fn __ox_db_params(v: &DynamicValue, who: &str) -> Result<Vec<__ox_sqlite::Val>, String> {
    use self::__ox_sqlite::Val;
    let items = match v {
        DynamicValue::List(items) => items,
        other => return Err(format!("{}: the parameters must be a List, got {:?}", who, other)),
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, it) in items.iter().enumerate() {
        out.push(match it {
            DynamicValue::Int(n) => Val::Int(*n),
            DynamicValue::Float(f) => Val::Float(*f),
            DynamicValue::Str(s) => Val::Text(s.clone()),
            DynamicValue::Bool(b) => Val::Int(*b as i64),
            DynamicValue::None => Val::Null,
            other => return Err(format!("{}: parameter {} has an unsupported type ({:?}); use Int, Float, String, Bool or None", who, i + 1, other)),
        });
    }
    Ok(out)
}

fn __ox_db_handle(v: &DynamicValue, who: &str) -> Result<i64, String> {
    match v {
        DynamicValue::Int(n) => Ok(*n),
        other => Err(format!("{}: the database handle must be an Int, got {:?}", who, other)),
    }
}

// db_open(path) -> Ok(handle); ":memory:" gives a private in-memory database.
pub fn __ox_db_open(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "db_open");
    match __ox_sqlite::open(&p) {
        Ok(h) => __ox_result_ok(DynamicValue::Int(h)),
        Err(e) => __ox_result_err(format!("db_open: {}", e)),
    }
}

pub fn __ox_db_close(db: DynamicValue) -> DynamicValue {
    match __ox_db_handle(&db, "db_close").and_then(__ox_sqlite::close) {
        Ok(()) => __ox_result_ok(DynamicValue::None),
        Err(e) => __ox_result_err(format!("db_close: {}", e)),
    }
}

// db_exec(db, sql, params) -> Ok(rows changed). `?` placeholders bind `params`.
pub fn __ox_db_exec(db: DynamicValue, sql: DynamicValue, params: DynamicValue) -> DynamicValue {
    let r = (|| {
        let h = __ox_db_handle(&db, "db_exec")?;
        let s = __ox_str_arg(&sql, "db_exec");
        let p = __ox_db_params(&params, "db_exec")?;
        __ox_sqlite::exec(h, &s, &p)
    })();
    match r {
        Ok(n) => __ox_result_ok(DynamicValue::Int(n)),
        Err(e) => __ox_result_err(format!("db_exec: {}", e)),
    }
}

// db_query(db, sql, params) -> Ok(List of Maps column -> value).
pub fn __ox_db_query(db: DynamicValue, sql: DynamicValue, params: DynamicValue) -> DynamicValue {
    use self::__ox_sqlite::Val;
    let r = (|| {
        let h = __ox_db_handle(&db, "db_query")?;
        let s = __ox_str_arg(&sql, "db_query");
        let p = __ox_db_params(&params, "db_query")?;
        __ox_sqlite::query(h, &s, &p)
    })();
    match r {
        Ok(rows) => {
            let list: Vec<DynamicValue> = rows
                .into_iter()
                .map(|row| {
                    __ox_map_from(
                        row.into_iter()
                            .map(|(k, v)| {
                                (
                                    DynamicValue::Str(k),
                                    match v {
                                        Val::Null => DynamicValue::None,
                                        Val::Int(n) => DynamicValue::Int(n),
                                        Val::Float(f) => DynamicValue::Float(f),
                                        Val::Text(t) => DynamicValue::Str(t),
                                    },
                                )
                            })
                            .collect(),
                    )
                })
                .collect();
            __ox_result_ok(DynamicValue::List(list.into()))
        }
        Err(e) => __ox_result_err(format!("db_query: {}", e)),
    }
}

pub fn __ox_db_last_insert_id(db: DynamicValue) -> DynamicValue {
    match __ox_db_handle(&db, "db_last_insert_id").and_then(__ox_sqlite::last_insert_id) {
        Ok(n) => __ox_result_ok(DynamicValue::Int(n)),
        Err(e) => __ox_result_err(format!("db_last_insert_id: {}", e)),
    }
}

// ---------------------------------------------------------- binary I/O
// read_bytes(path) -> Result<List<Int>> reads a file and returns its bytes as a list of integers.
pub fn __ox_read_bytes(path: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "read_bytes");
    match std::fs::read(&p) {
        Ok(data) => {
            let bytes: Vec<DynamicValue> = data.iter().map(|&b| DynamicValue::Int(b as i64)).collect();
            __ox_result_ok(DynamicValue::List(bytes.into()))
        }
        Err(e) => __ox_result_err(format!("read_bytes: cannot read '{}': {}", p, e)),
    }
}

// write_bytes(path, bytes) -> Result<None> atomically writes bytes to a file.
pub fn __ox_write_bytes(path: DynamicValue, bytes: DynamicValue) -> DynamicValue {
    let p = __ox_str_arg(&path, "write_bytes");
    let byte_list = match bytes {
        DynamicValue::List(items) => {
            let vec_ref = &items.0;
            let mut out = Vec::new();
            for item in vec_ref.iter() {
                match item {
                    DynamicValue::Int(n) if (0..=255).contains(n) => out.push(*n as u8),
                    _ => return __ox_result_err("write_bytes: list must contain integers in 0..=255".to_string()),
                }
            }
            out
        }
        _ => return __ox_result_err("write_bytes: bytes must be a List".to_string()),
    };
    
    match __ox_write_atomic(&p, &byte_list) {
        Ok(()) => __ox_result_ok(DynamicValue::None),
        Err(e) => __ox_result_err(format!("write_bytes: cannot write '{}': {}", p, e)),
    }
}

// hex_encode(bytes) -> String encodes a list of bytes as a hex string.
pub fn __ox_hex_encode(bytes: DynamicValue) -> DynamicValue {
    match bytes {
        DynamicValue::List(items) => {
            let vec_ref = &items.0;
            let mut hex = String::new();
            for item in vec_ref.iter() {
                match item {
                    DynamicValue::Int(n) if (0..=255).contains(n) => {
                        hex.push_str(&format!("{:02x}", n));
                    }
                    _ => return DynamicValue::Str("hex_encode: list must contain integers in 0..=255".to_string()),
                }
            }
            DynamicValue::Str(hex)
        }
        _ => DynamicValue::Str("hex_encode: input must be a List".to_string()),
    }
}

// hex_decode(hex) -> Result<List<Int>> decodes a hex string to a list of bytes.
pub fn __ox_hex_decode(hex: DynamicValue) -> DynamicValue {
    let h = __ox_str_arg(&hex, "hex_decode");
    if h.len() % 2 != 0 {
        return __ox_result_err("hex_decode: input length must be even".to_string());
    }
    let mut bytes = Vec::new();
    for i in (0..h.len()).step_by(2) {
        let hex_pair = &h[i..i+2];
        match u8::from_str_radix(hex_pair, 16) {
            Ok(b) => bytes.push(DynamicValue::Int(b as i64)),
            Err(_) => return __ox_result_err(format!("hex_decode: invalid hex at position {}", i)),
        }
    }
    __ox_result_ok(DynamicValue::List(bytes.into()))
}

// base64_encode(bytes) -> String encodes a list of bytes as base64.
pub fn __ox_base64_encode(bytes: DynamicValue) -> DynamicValue {
    match bytes {
        DynamicValue::List(items) => {
            let vec_ref = &items.0;
            let mut byte_vec = Vec::new();
            for item in vec_ref.iter() {
                match item {
                    DynamicValue::Int(n) if (0..=255).contains(n) => byte_vec.push(*n as u8),
                    _ => return DynamicValue::Str("base64_encode: list must contain integers in 0..=255".to_string()),
                }
            }
            const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut result = String::new();
            for chunk in byte_vec.chunks(3) {
                let b0 = chunk[0];
                let b1 = chunk.get(1).copied().unwrap_or(0);
                let b2 = chunk.get(2).copied().unwrap_or(0);
                let c0 = (b0 >> 2) as usize;
                let c1 = (((b0 & 0x03) << 4) | (b1 >> 4)) as usize;
                let c2 = (((b1 & 0x0f) << 2) | (b2 >> 6)) as usize;
                let c3 = (b2 & 0x3f) as usize;
                result.push(ALPHABET[c0] as char);
                result.push(ALPHABET[c1] as char);
                result.push(if chunk.len() > 1 { ALPHABET[c2] as char } else { '=' });
                result.push(if chunk.len() > 2 { ALPHABET[c3] as char } else { '=' });
            }
            DynamicValue::Str(result)
        }
        _ => DynamicValue::Str("base64_encode: input must be a List".to_string()),
    }
}

// base64_decode(s) -> Result<List<Int>> decodes a base64 string to a list of bytes.
pub fn __ox_base64_decode(s: DynamicValue) -> DynamicValue {
    let s_str = __ox_str_arg(&s, "base64_decode");
    if s_str.len() % 4 != 0 {
        return __ox_result_err("base64_decode: input length must be multiple of 4".to_string());
    }
    let mut result = Vec::new();
    let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in s_str.as_bytes().chunks(4) {
        let decode_char = |c: u8| -> Result<u8, &'static str> {
            match c {
                b'=' => Ok(0),
                _ => {
                    if let Some(pos) = alphabet.find(c as char) {
                        Ok(pos as u8)
                    } else {
                        Err("invalid base64 character")
                    }
                }
            }
        };
        let c0 = match decode_char(chunk[0]) {
            Ok(v) => v,
            Err(_) => return __ox_result_err("base64_decode: invalid character".to_string()),
        };
        let c1 = match decode_char(chunk[1]) {
            Ok(v) => v,
            Err(_) => return __ox_result_err("base64_decode: invalid character".to_string()),
        };
        let c2 = match decode_char(chunk[2]) {
            Ok(v) => v,
            Err(_) => return __ox_result_err("base64_decode: invalid character".to_string()),
        };
        let c3 = match decode_char(chunk[3]) {
            Ok(v) => v,
            Err(_) => return __ox_result_err("base64_decode: invalid character".to_string()),
        };
        let b0 = (c0 << 2) | (c1 >> 4);
        result.push(DynamicValue::Int(b0 as i64));
        if chunk[2] != b'=' {
            let b1 = ((c1 & 0x0f) << 4) | (c2 >> 2);
            result.push(DynamicValue::Int(b1 as i64));
        }
        if chunk[3] != b'=' {
            let b2 = ((c2 & 0x03) << 6) | c3;
            result.push(DynamicValue::Int(b2 as i64));
        }
    }
    __ox_result_ok(DynamicValue::List(result.into()))
}
"##;
