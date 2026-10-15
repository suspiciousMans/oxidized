// oxidized/tests/stdlib_tests.rs — the I/O and data standard library
// (files, env/exit, time, JSON, text helpers, http_get), exercised through
// the real `oxidized` binary against real temp files and a real local
// socket. Everything here is offline.
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_stdlib_tests");
    fs::create_dir_all(&d).ok();
    d
}

/// A fresh, empty directory unique to this call.
fn fresh_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = work_dir().join(format!("{tag}_{}_{n}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    fs::create_dir_all(&d).unwrap();
    d
}

fn oxidized() -> Command {
    Command::new(env!("CARGO_BIN_EXE_oxidized"))
}

fn write_ox(tag: &str, src: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = work_dir().join(format!("{tag}_{}_{n}.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    path
}

fn run_with(src: &str, configure: impl FnOnce(&mut Command)) -> Output {
    let path = write_ox("prog", src);
    let mut cmd = oxidized();
    cmd.arg("run").arg(&path);
    configure(&mut cmd);
    cmd.output().unwrap()
}

/// Runs `src`, asserts success, and returns stdout (trailing newline trimmed).
fn run_ok(src: &str) -> String {
    let out = run_with(src, |_| {});
    assert!(out.status.success(), "stderr: {}\nstdout: {}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn check_err(src: &str) -> String {
    let path = write_ox("bad", src);
    let out = oxidized().arg("check").arg(&path).output().unwrap();
    assert!(!out.status.success(), "should be rejected: {src}");
    String::from_utf8_lossy(&out.stderr).to_string()
}

/// Ox string literal (quotes included) for arbitrary text: escapes `\\`, `"`,
/// newlines and the `{`/`}` interpolation braces.
fn ox(s: &str) -> String {
    let body = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
        .replace('{', "{{")
        .replace('}', "}}");
    format!("\"{body}\"")
}

/// Ox string literal for a path. Goes through `ox()` so Windows backslashes
/// (and any braces) are escaped instead of being read as string escapes.
fn lit(p: &std::path::Path) -> String {
    ox(&p.display().to_string())
}

/// Ox string literal for a path as seen by a WASI guest: forward slashes and no
/// drive letter (the runner preopens `/`, which is the current drive root on
/// Windows). Identical to a plain path on Unix.
fn wasi_lit(p: &std::path::Path) -> String {
    let s = p.display().to_string().replace('\\', "/");
    let b = s.as_bytes();
    let s = if b.len() > 2 && b[1] == b':' { s[2..].to_string() } else { s };
    ox(&s)
}

// ---------------------------------------------------------------- files

#[test]
fn files_write_read_append_exists_list_remove_roundtrip() {
    let dir = fresh_dir("files");
    let f = dir.join("a.txt");
    let g = dir.join("b.txt");
    let src = format!(
        r#"
fn main() {{
    let f = {f}
    print(file_exists(f))
    print(is_ok(write_file(f, "héllo\nworld\n")))
    print(file_exists(f))
    print(is_ok(append_file(f, "more\n")))
    print(unwrap(read_file(f)))
    print(is_ok(write_file({g}, "x")))
    print(unwrap(list_dir({d})))
    print(is_ok(remove_file(f)))
    print(file_exists(f))
    print(unwrap(list_dir({d})))
}}
"#,
        f = lit(&f),
        g = lit(&g),
        d = lit(&dir)
    );
    let out = run_ok(&src);
    assert_eq!(out, "false\ntrue\ntrue\ntrue\nhéllo\nworld\nmore\n\ntrue\n[a.txt, b.txt]\ntrue\nfalse\n[b.txt]");
    assert_eq!(fs::read_to_string(&g).unwrap(), "x");
    assert!(!f.exists());
}

#[test]
fn files_failures_are_err_results_not_panics() {
    let dir = fresh_dir("files_err");
    let missing = dir.join("nope.txt");
    let nodir = dir.join("no/such/dir/x.txt");
    let src = format!(
        r#"
fn describe(r) {{
    return match r {{
        Result::Ok(v) => "ok",
        Result::Err(e) => "err"
    }}
}}
fn main() {{
    print(describe(read_file({m})))
    print(describe(write_file({n}, "x")))
    print(describe(append_file({n}, "x")))
    print(describe(list_dir({m})))
    print(describe(remove_file({m})))
    print(describe(read_file({d})))
    print(is_err(read_file({m})))
    print(contains(match read_file({m}) {{ Result::Ok(v) => "", Result::Err(e) => e }}, "nope.txt"))
}}
"#,
        m = lit(&missing),
        n = lit(&nodir),
        d = lit(&dir)
    );
    assert_eq!(run_ok(&src), "err\nerr\nerr\nerr\nerr\nerr\ntrue\ntrue");
}

#[test]
fn make_dir_creates_nested_directories_and_remove_file_refuses_directories() {
    let dir = fresh_dir("mkdir");
    let nested = dir.join("x/y/z");
    let src = format!(
        r#"
fn main() {{
    print(is_ok(make_dir({n})))
    print(file_exists({n}))
    print(is_err(remove_file({n})))
}}
"#,
        n = lit(&nested)
    );
    assert_eq!(run_ok(&src), "true\ntrue\ntrue");
    assert!(nested.is_dir());
}

#[test]
fn wrong_type_to_file_builtin_is_a_clean_runtime_error_for_non_strings_only() {
    // write_file converts nothing implicitly: a non-String path is a type error.
    let out = run_with("fn main() { print(read_file(5)) }", |_| {});
    assert!(!out.status.success());
}

// ---------------------------------------------------------- env / process

#[test]
fn env_returns_ok_or_err() {
    let out = run_with(
        r#"
fn main() {
    print(unwrap(env("OX_STDLIB_TEST_VAR")))
    print(is_err(env("OX_STDLIB_TEST_SURELY_UNSET")))
    print(unwrap_or(env("OX_STDLIB_TEST_SURELY_UNSET"), "fallback"))
}
"#,
        |c| {
            c.env("OX_STDLIB_TEST_VAR", "hello env");
            c.env_remove("OX_STDLIB_TEST_SURELY_UNSET");
        },
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "hello env\ntrue\nfallback");
}

#[test]
fn exit_sets_the_exit_code_and_flushes_output() {
    let out = run_with("fn main() {\n    print(\"before\")\n    exit(3)\n    print(\"after\")\n}\n", |_| {});
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "before");
}

#[test]
fn exit_zero_succeeds() {
    let out = run_with("fn main() { exit(0) }", |_| {});
    assert_eq!(out.status.code(), Some(0));
}

// ------------------------------------------------------------------ time

#[test]
fn time_builtins_work_and_sleep_really_sleeps() {
    let out = run_ok(
        r#"
fn main() {
    let a = now_ms()
    let m0 = mono_ms()
    sleep_ms(60)
    let b = now_ms()
    print(b - a >= 55)
    print(mono_ms() - m0 >= 55)
    print(a > 1600000000000)
    sleep_ms(-5)
    print("done")
}
"#,
    );
    assert_eq!(out, "true\ntrue\ntrue\ndone");
}

// ------------------------------------------------------------------ JSON

#[test]
fn json_parse_builds_a_value_tree() {
    let text = r#"{"name": "ox", "n": 3, "pi": 3.5, "big": 1e3, "ok": true, "no": null, "xs": [1, [2], {}], "neg": -0}"#;
    let out = run_ok(&format!(
        r#"
fn main() {{
    let v = unwrap(json_parse({}))
    print(v["name"])
    print(v["n"] + 1)
    print(v["pi"] * 2.0)
    print(v["big"])
    print(v["ok"])
    print(v["no"] == None)
    print(v["xs"])
    print(len(v["xs"]))
    print(map_keys(v))
    print(v["neg"])
}}
"#,
        ox(text)
    ));
    assert_eq!(out, "ox\n4\n7.0\n1000.0\ntrue\ntrue\n[1, [2], {}]\n3\n[name, n, pi, big, ok, no, xs, neg]\n0");
}

#[test]
fn json_parse_decodes_escapes_and_unicode() {
    let text = r#""a\nb\t\"q\" \\ \/ \u00e9 \ud83d\ude00 é 😀""#;
    let out = run_ok(&format!("fn main() {{\n    let s = unwrap(json_parse({}))\n    print(s)\n    print(len(s))\n}}\n", ox(text)));
    assert_eq!(out, "a\nb\t\"q\" \\ / é 😀 é 😀\n19");
}

#[test]
fn json_parse_rejects_malformed_input_with_err() {
    let bad = [
        "",
        "{",
        "[1,]",
        "{\"a\":1,}",
        "{'a':1}",
        "[1 2]",
        "01",
        "1.",
        "-",
        "+1",
        ".5",
        "tru",
        "nul",
        "\"abc",
        "\"a\nb\"",
        "\"\\x\"",
        "\"\\ud800\"",
        "\"\\u12\"",
        "[1] x",
        "{\"a\" 1}",
        "{1: 2}",
        "NaN",
        "[",
    ];
    let mut lines = String::new();
    for b in bad {
        // Each case goes through a JSON-escaped ox string literal.
        lines.push_str(&format!("    print(describe(json_parse({})))\n", ox(b)));
    }
    let src = format!(
        "fn describe(r) {{\n    return match r {{\n        Result::Ok(v) => \"OK\",\n        Result::Err(e) => \"err\"\n    }}\n}}\nfn main() {{\n{lines}}}\n"
    );
    let out = run_ok(&src);
    assert_eq!(out.lines().count(), bad.len());
    assert!(out.lines().all(|l| l == "err"), "{out}");
}

#[test]
fn json_parse_error_message_names_the_position() {
    let out = run_ok(&format!(
        "fn main() {{\n    print(match json_parse({}) {{ Result::Ok(v) => \"ok\", Result::Err(e) => e }})\n}}\n",
        ox("{\n  \"a\": 1,\n  oops\n}")
    ));
    assert!(out.contains("line 3"), "{out}");
}

#[test]
fn json_parse_limits_nesting_depth_instead_of_overflowing() {
    let deep = "[".repeat(100000);
    let src = format!("fn main() {{\n    print(is_err(json_parse(\"{deep}\")))\n}}\n");
    assert_eq!(run_ok(&src), "true");
}

#[test]
fn json_stringify_compact_and_escaping() {
    let out = run_ok(
        r#"
fn main() {
    let m = map_set(map_new(), "k", [1, 2.5, "a\"b\\c\n\t", true, None])
    m = map_set(m, "u", "é😀" + chr(1))
    print(unwrap(json_stringify(m)))
    print(unwrap(json_stringify(1.0)))
    print(unwrap(json_stringify([])))
    print(unwrap(json_stringify(map_new())))
    print(unwrap(json_stringify("x")))
    print(unwrap(json_stringify(None)))
}
"#,
    );
    assert_eq!(
        out,
        "{\"k\":[1,2.5,\"a\\\"b\\\\c\\n\\t\",true,null],\"u\":\"é😀\\u0001\"}\n1.0\n[]\n{}\n\"x\"\nnull"
    );
}

#[test]
fn json_pretty_indents_with_two_spaces() {
    let out = run_ok(
        r#"
fn main() {
    let m = map_set(map_set(map_new(), "a", [1, 2]), "b", map_set(map_new(), "c", None))
    m = map_set(m, "e", [])
    print(unwrap(json_pretty(m)))
}
"#,
    );
    assert_eq!(out, "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {\n    \"c\": null\n  },\n  \"e\": []\n}");
}

#[test]
fn json_stringify_unrepresentable_values_are_errors() {
    let out = run_ok(
        r#"
fn main() {
    print(is_err(json_stringify(1.0 / 0.0)))
    print(is_err(json_stringify(fn(x) { return x })))
    print(is_err(json_stringify(map_set(map_new(), 1, 2))))
    print(is_err(json_stringify(Result::Ok(1))))
}
"#,
    );
    assert_eq!(out, "true\ntrue\ntrue\ntrue");
}

#[test]
fn json_stringify_structs_and_tuples() {
    let out = run_ok(
        r#"
struct P { x: Int, y: Int }
fn main() {
    let p = P(x: 1, y: 2)
    print(unwrap(json_stringify([p, (3, 4)])))
}
"#,
    );
    assert_eq!(out, "[{\"x\":1,\"y\":2},[3,4]]");
}

#[test]
fn json_roundtrip_is_stable() {
    let text = r#"{"a":[1,2.5,"s\n",{"b":null,"c":[true,false]}],"d":"é😀","e":-12,"f":1e-7,"g":12345678901234567890}"#;
    let out = run_ok(&format!(
        r#"
fn main() {{
    let text = {}
    let v = unwrap(json_parse(text))
    let once = unwrap(json_stringify(v))
    let twice = unwrap(json_stringify(unwrap(json_parse(once))))
    print(once)
    print(once == twice)
    print(unwrap(json_stringify(unwrap(json_parse(unwrap(json_pretty(v)))))) == once)
}}
"#,
        ox(text)
    ));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "{\"a\":[1,2.5,\"s\\n\",{\"b\":null,\"c\":[true,false]}],\"d\":\"é😀\",\"e\":-12,\"f\":1e-7,\"g\":1.2345678901234567e19}");
    assert_eq!(lines[1], "true");
    assert_eq!(lines[2], "true");
}

// ---------------------------------------------------------- text helpers

#[test]
fn text_helpers() {
    let out = run_ok(
        r#"
fn main() {
    print(split_lines("a\nb\r\n\nc\n"))
    print(len(split_lines("")))
    print(split_lines("one"))
    print(pad_left("7", 3, "0") + "|" + pad_right("ab", 5, ".") + "|" + pad_left("long", 2, " "))
    print(pad_left("é", 3, "*"))
    print(repeat("ab", 3) + "|" + repeat("x", 0) + "|" + repeat("x", -2) + "|")
    print(format_float(3.14159, 2))
    print(format_float(2, 3))
    print(format_float(2.5, 0))
    print(format_float(-0.004, 2))
    print(format_float(1234567.891, 1))
    print(trim_start("  a b  ") + "|" + trim_end("  a b  ") + "|")
}
"#,
    );
    assert_eq!(out, "[a, b, , c]\n0\n[one]\n007|ab...|long\n**é\nababab|||\n3.14\n2.000\n2\n-0.00\n1234567.9\na b  |  a b|");
}

// -------------------------------------------------- checker / shadowing

#[test]
fn builtin_arity_is_checked_for_every_new_builtin() {
    let cases: &[(&str, usize)] = &[
        ("read_file", 1), ("write_file", 2), ("append_file", 2), ("file_exists", 1), ("list_dir", 1),
        ("remove_file", 1), ("make_dir", 1), ("env", 1), ("exit", 1), ("now_ms", 0), ("mono_ms", 0),
        ("sleep_ms", 1), ("json_parse", 1), ("json_stringify", 1), ("json_pretty", 1),
        ("split_lines", 1), ("pad_left", 3), ("pad_right", 3), ("repeat", 2), ("format_float", 2),
        ("trim_start", 1), ("trim_end", 1), ("http_get", 1), ("http_serve", 2),
        ("route_match", 2), ("query_parse", 1),
        ("sort_by_key", 2), ("time_parts", 1), ("time_format", 2), ("time_parse_iso", 1),
        ("cookie_parse", 1), ("sha256", 1), ("hmac_sha256", 2), ("const_time_eq", 2), ("random_hex", 1),
        ("pbkdf2_sha256", 4), ("random_bytes_hex", 1), ("password_hash", 1), ("password_verify", 2),
        ("http_serve_pool", 3), ("with_lock", 2), ("shared_get", 1), ("shared_set", 2), ("shared_update", 2),
        ("assert_eq", 2), ("assert_ne", 2),
        ("db_open", 1), ("db_close", 1), ("db_exec", 3), ("db_query", 3), ("db_last_insert_id", 1),
    ];
    for (name, arity) in cases {
        for n in [*arity + 1, arity.saturating_sub(1)] {
            if n == *arity {
                continue;
            }
            let args = vec!["1"; n].join(", ");
            let err = check_err(&format!("fn main() {{ print({name}({args})) }}"));
            assert!(err.contains(&format!("builtin `{name}`")), "{name}/{n}: {err}");
            assert!(err.contains(&format!("expected {arity}")), "{name}/{n}: {err}");
        }
    }
}

#[test]
fn new_builtins_cannot_be_used_as_values() {
    let err = check_err("fn main() { let f = read_file\nprint(f(\"x\")) }");
    assert!(err.contains("cannot be used as a value"), "{err}");
}

#[test]
fn user_functions_and_variables_shadow_the_new_builtins() {
    let out = run_ok(
        r#"
fn repeat(s, n) { return "mine" }
fn env(k) { return "my env" }
fn exit(c) { return "my exit {c}" }
fn read_file(p) { return "fake" }
fn main() {
    print(repeat("a", 2))
    print(env("HOME"))
    print(exit(1))
    print(read_file("x"))
    let json_parse = fn(s) { return "local" }
    print(json_parse("{}"))
    let now_ms = 5
    print(now_ms)
    print(pad_left("1", 2, "0"))
}
"#,
    );
    assert_eq!(out, "mine\nmy env\nmy exit 1\nfake\nlocal\n5\n01");
}

// ------------------------------------------------------------ word count

#[test]
fn word_count_over_a_real_temp_file() {
    let dir = fresh_dir("wc");
    let f = dir.join("in.txt");
    fs::write(&f, "the cat\nand the hat\n\nand the bat  \n").unwrap();
    let src = format!(
        r#"
fn main() {{
    let counts = map_new()
    for line in split_lines(unwrap(read_file({f}))) {{
        for w in split(trim(line), " ") {{
            if w == "" {{ continue }}
            if map_has(counts, w) {{ counts[w] += 1 }} else {{ counts[w] = 1 }}
        }}
    }}
    for k in sort(map_keys(counts)) {{ print("{{k}}={{counts[k]}}") }}
}}
"#,
        f = lit(&f)
    );
    assert_eq!(run_ok(&src), "and=2\nbat=1\ncat=1\nhat=1\nthe=3");
}

// ------------------------------------------------------------- http_get

fn serve_once(response: &'static str) -> (u16, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut req = Vec::new();
        let mut buf = [0u8; 512];
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = s.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            req.extend_from_slice(&buf[..n]);
        }
        s.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&req).to_string()
    });
    (port, h)
}

#[test]
fn http_get_reads_a_response_with_content_length() {
    let (port, h) = serve_once("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
    let out = run_ok(&format!(
        "fn main() {{\n    let r = unwrap(http_get(\"http://127.0.0.1:{port}/a/b?q=1\"))\n    print(r[\"status\"])\n    print(r[\"body\"])\n    print(r[\"headers\"][\"content-type\"])\n}}\n"
    ));
    assert_eq!(out, "200\nhello\ntext/plain");
    let req = h.join().unwrap();
    assert!(req.starts_with("GET /a/b?q=1 HTTP/1.1\r\n"), "{req}");
    assert!(req.contains(&format!("Host: 127.0.0.1:{port}\r\n")), "{req}");
}

#[test]
fn http_get_handles_chunked_and_non_200_statuses() {
    let (port, h) = serve_once("HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n");
    let out = run_ok(&format!(
        "fn main() {{\n    let r = unwrap(http_get(\"http://127.0.0.1:{port}\"))\n    print(r[\"status\"])\n    print(r[\"body\"])\n}}\n"
    ));
    assert_eq!(out, "404\nhello world");
    assert!(h.join().unwrap().starts_with("GET / HTTP/1.1\r\n"));
}

#[test]
fn http_get_reads_until_close_without_length() {
    let (port, h) = serve_once("HTTP/1.0 200 OK\r\n\r\nraw body é");
    let out = run_ok(&format!("fn main() {{\n    print(unwrap(http_get(\"http://127.0.0.1:{port}/\"))[\"body\"])\n}}\n"));
    assert_eq!(out, "raw body é");
    h.join().unwrap();
}

#[test]
fn http_get_errors_are_results() {
    // Nothing listens on a just-closed port; https is unsupported; junk urls fail.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let out = run_ok(&format!(
        r#"
fn msg(r) {{
    return match r {{
        Result::Ok(v) => "ok",
        Result::Err(e) => e
    }}
}}
fn main() {{
    print(is_err(http_get("http://127.0.0.1:{port}/")))
    print(msg(http_get("https://example.com/")))
    print(is_err(http_get("not a url")))
    print(is_err(http_get("ftp://x/")))
    print(is_err(http_get("http://127.0.0.1:99999/")))
}}
"#
    ));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "true");
    assert!(lines[1].contains("https") && lines[1].contains("TLS"), "{}", lines[1]);
    assert_eq!(&lines[2..], ["true", "true", "true"]);
}

// ------------------------------------------------------------------ wasm

#[test]
fn wasm_file_and_json_builtins_work_and_http_reports_unsupported() {
    let dir = fresh_dir("wasm");
    let f = dir.join("w.txt");
    let src = format!(
        r#"
fn main() {{
    print(is_ok(write_file({f}, "wasm text")))
    print(unwrap(read_file({f})))
    print(unwrap(json_stringify([1, "a"])))
    print(is_err(env("OX_SURELY_UNSET_VAR")))
    print(msg(http_get("http://127.0.0.1:1/")))
}}
fn msg(r) {{
    return match r {{
        Result::Ok(v) => "ok",
        Result::Err(e) => e
    }}
}}
"#,
        f = wasi_lit(&f)
    );
    let out = run_with(&src, |c| {
        c.arg("--wasm");
    });
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(&lines[..4], ["true", "wasm text", "[1,\"a\"]", "true"]);
    assert!(lines[4].contains("wasm"), "{}", lines[4]);
    assert_eq!(fs::read_to_string(&f).unwrap(), "wasm text");
}

// ------------------------------------------------------------ http_serve

fn raw_get(port: u16, path: &str) -> String {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).ok();
    out
}

#[test]
fn http_serve_survives_stalled_clients_and_handler_panics() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let src = format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/panic\" {{\n        return unwrap(parse_int(\"nope\"))\n    }}\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    return \"fast\"\n}}\nfn main() {{\n    unwrap(http_serve({port}, handle))\n}}\n"
    );
    let path = write_ox("serve", &src);
    let mut child = oxidized()
        .arg("run")
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    // Wait for the server (the first run includes a rustc compile).
    let mut up = false;
    for _ in 0..120 {
        if std::net::TcpStream::connect(("127.0.0.1", port))
            // a connect to a free local port can reach itself (TCP self-connect)
            .is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok()) {
            up = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    assert!(up, "server never started on port {port}");

    // A client that sends half a request and stalls must not block others.
    let mut stalled = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stalled.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n").unwrap();
    let ok = raw_get(port, "/");
    assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with("fast"), "got: {ok}");

    // A panicking handler yields a 500 and the server keeps serving.
    let bad = raw_get(port, "/panic");
    assert!(bad.starts_with("HTTP/1.1 500"), "got: {bad}");
    let again = raw_get(port, "/");
    assert!(again.starts_with("HTTP/1.1 200"), "server died after a panic: {again}");

    // Clean shutdown through exit(0) in the handler.
    raw_get(port, "/quit");
    for _ in 0..40 {
        if child.try_wait().unwrap().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    child.kill().ok();
    panic!("server did not exit after /quit");
}
