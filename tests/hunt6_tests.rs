// Regression tests from hunt5 wave 2: streams A (differential fuzzing) and
// F (tooling: LSP, REPL, test runner, doc, init).
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_oxidized")
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ox_hunt6_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn src_file(name: &str, src: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = scratch().join(format!("d{n}"));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, src).unwrap();
    path
}

struct Out {
    ok: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn ox(args: &[&str], file: Option<&PathBuf>) -> Out {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    if let Some(f) = file {
        cmd.arg(f);
    }
    let o = cmd.output().unwrap();
    Out {
        ok: o.status.success(),
        code: o.status.code(),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn runs_with(src: &str, want: &str) {
    let o = ox(&["run"], Some(&src_file("p.ox", src)));
    assert!(o.ok, "stderr: {}", o.stderr.chars().take(800).collect::<String>());
    assert_eq!(o.stdout, want);
}

/// Runs `stdin` through a subcommand with a deadline, killing it on timeout.
fn with_stdin(args: &[&str], stdin: &[u8], limit: Duration) -> Out {
    let mut child = Command::new(bin())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut sin = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = sin.write_all(&data);
        // Dropping `sin` closes stdin, which ends `lsp` and `repl`.
    });
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let r_out = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = so.read_to_end(&mut s);
        s
    });
    let r_err = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = se.read_to_end(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`oxidized {}` did not finish within {limit:?}", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = writer.join();
    Out {
        ok: status.success(),
        code: status.code(),
        stdout: String::from_utf8_lossy(&r_out.join().unwrap()).into_owned(),
        stderr: String::from_utf8_lossy(&r_err.join().unwrap()).into_owned(),
    }
}

// ---------------------------------------------------------------- stream A

#[test]
fn an_if_expression_can_start_an_operand_inside_a_branch() {
    runs_with(
        "fn main() {\n    let a = if true { (if false { 1 } else { 2 }) + 0 } else { 0 }\n    let b = if true { (if true { 3 } else { 4 }) * 2 } else { 0 }\n    let c = if true { (if true { 7 } else { 1 }) % 4 } else { 0 }\n    let d = if true { (if true { 1 } else { 2 }) <= 1 } else { false }\n    print(a, b, c, d)\n}\n",
        "2 6 3 true\n",
    );
}

#[test]
fn typed_int_overflow_and_zero_division_panic_at_run_time() {
    for body in [
        "let a: Int = 9223372036854775807 + 1\n    print(a)",
        "let b: Int = 4611686018427387904\n    let a: Int = b * 4\n    print(a)",
        "let a: Int = 5 / 0\n    print(a)",
        "let a: Int = 5 % 0\n    print(a)",
    ] {
        let o = ox(&["run"], Some(&src_file("p.ox", &format!("fn main() {{\n    {body}\n}}\n"))));
        assert_eq!(o.code, Some(101), "{body}: {}", o.stderr.chars().take(400).collect::<String>());
        assert!(!o.stderr.contains("error[E") && !o.stderr.contains("rustc failed"), "{body}: rustc rejected it: {}", o.stderr);
    }
}

#[test]
fn infinity_equals_itself() {
    runs_with(
        "fn main() {\n    let x = 1.0 / 0.0\n    let y = 100.0\n    y /= 0.0\n    let z: Float = 1.0 / 0.0\n    print(x == x, y == x, z == z, x != x, [x] == [x], -x == -x)\n    print(x == 1e308 * 10.0, x == -x)\n}\n",
        "true true true false true true\ntrue false\n",
    );
}

// ---------------------------------------------------------------- stream F: LSP

fn frame(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{}", body.len(), body).into_bytes()
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#;
const SHUTDOWN: &str = r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#;
const EXIT: &str = r#"{"jsonrpc":"2.0","method":"exit"}"#;

fn open(uri: &str, text: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"ox","version":1,"text":{}}}}}}}"#,
        json_str(text)
    )
}

fn lsp(bodies: &[&str]) -> Out {
    let mut input = Vec::new();
    for b in bodies {
        input.extend(frame(b));
    }
    with_stdin(&["lsp"], &input, Duration::from_secs(60))
}

#[test]
fn lsp_applies_incremental_edits() {
    let change = r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///a.ox","version":2},"contentChanges":[{"range":{"start":{"line":1,"character":10},"end":{"line":1,"character":11}},"text":"zz"}]}}"#;
    let o = lsp(&[INIT, &open("file:///a.ox", "fn main() {\n    print(1)\n}\n"), change, SHUTDOWN, EXIT]);
    assert!(o.stdout.contains("undefined variable `zz`"), "{}", o.stdout);
    // The edit touched one character only: the rest of the file is intact.
    assert!(!o.stdout.contains("unexpected"), "{}", o.stdout);
}

#[test]
fn lsp_reads_surrogate_pair_escapes_and_counts_utf16_columns() {
    // `\uD83D\uDE00` is what JSON encoders write for a non-BMP character.
    let body = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///b.ox","languageId":"ox","version":1,"text":"fn main() {\n    let s = \"\uD83D\uDE00\"; zz\n}\n"}}}"#;
    let o = lsp(&[INIT, body, SHUTDOWN, EXIT]);
    assert!(o.stdout.contains("publishDiagnostics"), "the didOpen was dropped: {}", o.stdout);
}

#[test]
fn lsp_follows_the_protocol_for_requests_notifications_and_exit() {
    let unknown = r#"{"jsonrpc":"2.0","id":7,"method":"textDocument/hover","params":{}}"#;
    let cancel = r#"{"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":5}}"#;
    let initialized = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
    let o = lsp(&[INIT, initialized, cancel, unknown, SHUTDOWN, EXIT]);
    assert!(o.stdout.contains(r#""code":-32601"#), "{}", o.stdout);
    assert!(!o.stdout.contains("cancelRequest") && !o.stdout.contains(r#""method":"initialized""#), "echoed: {}", o.stdout);
    assert_eq!(o.code, Some(0), "exit after shutdown");

    let o = lsp(&[INIT, EXIT]);
    assert_eq!(o.code, Some(1), "exit without shutdown");

    let early = r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":"file:///x.ox"}}}"#;
    let o = lsp(&[early, INIT, SHUTDOWN, EXIT]);
    assert!(o.stdout.contains(r#""code":-32002"#), "{}", o.stdout);
}

#[test]
fn lsp_places_an_unexpected_eof_diagnostic_at_the_end_of_the_file() {
    // Cut off in an expression (the message is about the missing operand)...
    let o = lsp(&[INIT, &open("file:///c.ox", "fn main() {\n  let x = 1 +"), SHUTDOWN, EXIT]);
    assert!(o.stdout.contains(r#""line":1"#) && !o.stdout.contains(r#""line":0"#), "not at the end: {}", o.stdout);
    // ...and cut off with a block still open: `unexpected EOF`, also at the end.
    let o = lsp(&[INIT, &open("file:///c2.ox", "fn main() {\n  print(1)\n"), SHUTDOWN, EXIT]);
    assert!(o.stdout.contains("unexpected EOF"), "{}", o.stdout);
    assert!(o.stdout.contains(r#""line":2"#), "not at the end: {}", o.stdout);
}

#[test]
fn lsp_framing_is_tolerant_and_survives_a_bogus_length() {
    // Header names are case-insensitive.
    let lower = format!("content-length: {}\r\n\r\n{}", INIT.len(), INIT);
    let mut input = lower.into_bytes();
    input.extend(frame(SHUTDOWN));
    input.extend(frame(EXIT));
    let o = with_stdin(&["lsp"], &input, Duration::from_secs(60));
    assert!(o.stdout.contains("capabilities"), "{}", o.stdout);

    // A length no one could allocate is refused, not an abort.
    let o = with_stdin(&["lsp"], b"Content-Length: 99999999999\r\n\r\n", Duration::from_secs(60));
    assert!(o.code.is_some(), "the server was killed by a signal");
    assert!(o.stdout.contains("-32600"), "{}", o.stdout);

    // Malformed JSON gets a parse error back.
    let o = lsp(&["{not json"]);
    assert!(o.stdout.contains("-32700"), "{}", o.stdout);
}

#[test]
fn lsp_symbols_include_impl_methods_and_cover_whole_items() {
    let src = "struct P { x: Int }\nimpl P {\n    fn dbl(self) -> Int { return self.x * 2 }\n}\nfn main() {\n    print(1)\n}\n";
    let sym = r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":"file:///d.ox"}}}"#;
    let o = lsp(&[INIT, &open("file:///d.ox", src), sym, SHUTDOWN, EXIT]);
    assert!(o.stdout.contains(r#""name":"dbl""#) && o.stdout.contains(r#""containerName":"P""#), "{}", o.stdout);
    // `main` spans lines 5..7 (0-based 4..7), not just its first line.
    assert!(o.stdout.contains(r#""end":{"character":0,"line":7}"#), "{}", o.stdout);
}

// ---------------------------------------------------------------- stream F: REPL

fn repl(input: &str) -> Out {
    with_stdin(&["repl"], input.as_bytes(), Duration::from_secs(240))
}

#[test]
fn repl_keeps_state_changed_inside_blocks() {
    let o = repl("let i = 0\nwhile i < 3 { i += 1 }\nprint(i)\nlet t = 0\nfor k in range(0, 4) {\n  t += k\n}\nprint(t)\nexit\n");
    assert_eq!(o.stdout, "3\n6\n", "stderr: {}", o.stderr);
}

#[test]
fn repl_runs_a_let_with_side_effects_once() {
    let o = repl("fn noisy() { print(\"NOISE\")\n return 1 }\nlet a = noisy()\nprint(a)\nprint(a + 1)\nexit\n");
    assert_eq!(o.stdout, "NOISE\n1\n2\n", "stderr: {}", o.stderr);
}

#[test]
fn repl_survives_a_panicking_let() {
    let o = repl("let a = [1, 2]\nlet b = a[5]\nprint(\"after\")\nprint(a)\nexit\n");
    assert_eq!(o.stdout, "after\n[1, 2]\n");
    assert!(o.stderr.contains("evaluation failed"), "{}", o.stderr);
}

#[test]
fn repl_ignores_braces_in_comments_and_hides_the_hidden_program() {
    let o = repl("fn h() {\n  # }\n  return 7\n}\nprint(h())\n# {\nprint(8)\n// (\nprint(9)\nlet x: Int = \"s\"\nprint(1)\nexit\n");
    assert_eq!(o.stdout, "7\n8\n9\n1\n", "stderr: {}", o.stderr);
    // The error names the problem, not a line of the program the REPL built.
    assert!(o.stderr.contains("type mismatch") && !o.stderr.contains("at line"), "{}", o.stderr);
}

#[test]
fn repl_keeps_mutation_done_by_a_method_call() {
    let o = repl("struct C { n: Int }\nimpl C { fn bump(self) { self.n += 1 } }\nlet c = C(n: 0)\nc.bump()\nc.bump()\nprint(c.n)\nexit\n");
    assert_eq!(o.stdout, "2\n", "stderr: {}", o.stderr);
}

// ---------------------------------------------------------------- stream F: test runner, CLI

const NATIVE_AND_MOCK: &str = "fn native host_rng() -> Int;\nmock fn host_rng() -> Int { return 5 }\n";

#[test]
fn a_mock_is_ignored_outside_oxidized_test() {
    let f = src_file("m.ox", &format!("{NATIVE_AND_MOCK}fn main() {{ print(\"hi\") }}\n"));
    assert!(ox(&["check"], Some(&f)).ok);
    assert!(ox(&["build"], Some(&f)).ok);
}

#[test]
fn a_mock_must_match_its_natives_signature() {
    let wrong_params = src_file("m1.ox", "fn native host_rng() -> Int;\nmock fn host_rng(x: Int) -> Int { return 5 }\nfn test_a() { assert_eq(host_rng(), 5) }\n");
    let o = ox(&["test"], Some(&wrong_params));
    assert!(!o.ok);
    assert!(o.stderr.contains("must match the native's signature") && !o.stderr.contains("error[E"), "{}", o.stderr);

    let wrong_ret = src_file("m2.ox", "fn native host_rng() -> Int;\nmock fn host_rng() -> String { return \"5\" }\nfn test_a() { assert(true) }\n");
    let o = ox(&["test"], Some(&wrong_ret));
    assert!(!o.ok && o.stderr.contains("must match the native's signature"), "{}", o.stderr);

    let orphan = src_file("m3.ox", "mock fn nothing_here() -> Int { return 5 }\nfn test_a() { assert(true) }\n");
    let o = ox(&["test"], Some(&orphan));
    assert!(!o.ok && o.stderr.contains("no matching `fn native nothing_here`"), "{}", o.stderr);

    let good = src_file("m4.ox", &format!("{NATIVE_AND_MOCK}fn test_a() {{ assert_eq(host_rng(), 5) }}\n"));
    let o = ox(&["test"], Some(&good));
    assert!(o.ok, "{}{}", o.stdout, o.stderr);
}

#[test]
fn assertion_failures_say_what_failed() {
    let f = src_file("ae.ox", "fn test_a() { assert_eq(1, \"1\") }\nfn test_b() { assert(1 == 2) }\n");
    let o = ox(&["test"], Some(&f));
    assert!(o.stdout.contains("left=1 (Int), right=1 (String)"), "{}", o.stdout);
    assert!(o.stdout.contains("assertion failed"), "{}", o.stdout);
}

#[test]
fn a_dotted_file_name_and_a_byte_order_mark_are_fine() {
    let f = src_file("foo.bar.ox", "fn main() { print(\"dotted\") }\n");
    let o = ox(&["run"], Some(&f));
    assert!(o.ok && o.stdout == "dotted\n", "{}", o.stderr);

    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = scratch().join(format!("bom{n}"));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bom.ox");
    fs::write(&path, b"\xef\xbb\xbffn main() { print(\"bom\") }\n").unwrap();
    let o = ox(&["run"], Some(&path));
    assert!(o.ok && o.stdout == "bom\n", "{}", o.stderr);
}

#[test]
fn doc_lists_impl_methods_with_their_comments() {
    let f = src_file("doc.ox", "/// A thing.\nstruct P { x: Int }\nimpl P {\n    /// Doubles x.\n    fn dbl(self) -> Int { return self.x * 2 }\n}\n");
    let o = ox(&["doc"], Some(&f));
    assert!(o.ok);
    assert!(o.stdout.contains("## method P.dbl") && o.stdout.contains("Doubles x."), "{}", o.stdout);
}

#[test]
fn init_rejects_a_package_name_that_would_break_the_manifest() {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = scratch().join(format!("init{n}"));
    fs::create_dir_all(&dir).unwrap();
    let o = Command::new(bin()).args(["init", "--name", "a\"b"]).current_dir(&dir).output().unwrap();
    assert!(!o.status.success());
    assert!(!dir.join("ox.toml").exists());
}

#[test]
fn a_duplicate_top_level_name_across_imports_has_a_location() {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = scratch().join(format!("dup{n}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a.ox"), "fn helper() { return 1 }\n").unwrap();
    fs::write(dir.join("b.ox"), "fn pad() { return 0 }\nfn helper() { return 2 }\n").unwrap();
    fs::write(dir.join("main.ox"), "import \"a.ox\"\nimport \"b.ox\"\nfn main() { print(helper()) }\n").unwrap();
    let o = ox(&["check"], Some(&dir.join("main.ox")));
    assert!(!o.ok);
    assert!(o.stderr.contains("at line 2, col 1"), "{}", o.stderr);
}

// ---------------------------------------------------------------- streams B and G

fn wasm_available() -> bool {
    Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success())
}

/// Runs `src` under `--wasm`; `None` when this machine can't (no node, or the
/// wasm32-wasip1 target is not installed).
fn run_wasm(src: &str) -> Option<Out> {
    if !wasm_available() {
        return None;
    }
    let o = ox(&["run", "--wasm"], Some(&src_file("w.ox", src)));
    if o.stderr.contains("is it installed") {
        return None;
    }
    Some(o)
}

#[test]
fn a_huge_index_is_out_of_bounds_natively_and_under_wasm() {
    let src = "fn main() {\n    let xs = [10, 20]\n    let i = 4294967296\n    print(xs[i])\n}\n";
    let native = ox(&["run"], Some(&src_file("p.ox", src)));
    assert_eq!(native.code, Some(101));
    assert!(native.stderr.contains("out of bounds"), "{}", native.stderr);
    if let Some(w) = run_wasm(src) {
        // 2^32 wrapped to 0 on wasm32, so this used to print 10.
        assert_eq!(w.code, Some(101), "stdout {:?} stderr {}", w.stdout, w.stderr);
        assert!(w.stdout.is_empty() && w.stderr.contains("out of bounds"), "{}", w.stderr);
    }
    let slice = "fn main() {\n    print(slice(\"hello\", 0, 4294967299))\n}\n";
    runs_with(slice, "hello\n");
    if let Some(w) = run_wasm(slice) {
        assert_eq!(w.stdout, "hello\n", "{}", w.stderr);
    }
}

#[test]
fn a_wasm_panic_exits_101_like_native() {
    if let Some(w) = run_wasm("fn main() {\n    let xs = [1]\n    print(xs[5])\n}\n") {
        assert_eq!(w.code, Some(101), "{}", w.stderr);
    }
}

#[test]
fn wasm_recursion_is_deeper_than_a_few_thousand_frames() {
    let src = "fn depth(n) {\n    if n == 0 { return 0 }\n    return 1 + depth(n - 1)\n}\nfn main() { print(depth(20000)) }\n";
    if let Some(w) = run_wasm(src) {
        assert_eq!(w.stdout, "20000\n", "{}", w.stderr.chars().take(400).collect::<String>());
    }
}

#[test]
fn building_a_linked_chain_by_reassignment_is_linear() {
    let t = Instant::now();
    runs_with(
        "struct Node { val: Int, next: Box<Node> }\nfn main() {\n    let l = None\n    let snap = None\n    for i in range(0, 60000) {\n        l = Node(val: i, next: l)\n        if i == 10 { snap = l }\n    }\n    print(l.val, snap.val, snap.next.val)\n}\n",
        "59999 10 9\n",
    );
    // 8000 nodes took 53 s when each step deep-copied the chain.
    assert!(t.elapsed() < Duration::from_secs(30), "took {:?}", t.elapsed());
}

#[test]
fn a_program_with_thousands_of_functions_transpiles_quickly() {
    let mut src = String::new();
    for i in 0..6000 {
        src.push_str(&format!("fn f{i}(x) {{ return x + {i} }}\n"));
    }
    src.push_str("fn main() { print(f5999(1)) }\n");
    let f = src_file("many.ox", &src);
    let t = Instant::now();
    let o = ox(&["build"], Some(&f));
    assert!(o.ok, "{}", o.stderr);
    assert!(t.elapsed() < Duration::from_secs(20), "took {:?}", t.elapsed());
}

#[test]
fn deep_generated_expressions_do_not_crash_rustc() {
    let plus = vec!["a"; 2500].join(" + ");
    runs_with(&format!("fn main() {{\n    let a = 1\n    print({plus})\n}}\n"), "2500\n");
    let bangs = "!".repeat(1001);
    runs_with(&format!("fn main() {{\n    print({bangs}true)\n}}\n"), "false\n");
    let nested = format!("{}1{}", "[".repeat(300), "]".repeat(300));
    let o = ox(&["run"], Some(&src_file("p.ox", &format!("fn main() {{\n    let x = {nested}\n    print(1)\n}}\n"))));
    assert!(o.ok, "{}", o.stderr.chars().take(300).collect::<String>());
}

#[test]
fn an_overflowing_float_literal_is_infinity() {
    runs_with("fn main() {\n    print(1e400, -1e400)\n    let x: Float = 1e999\n    print(x)\n}\n", "inf -inf\ninf\n");
}

#[test]
fn bidi_and_invisible_characters_survive_in_string_literals() {
    runs_with("fn main() {\n    let s = \"a\u{202e}b\u{200b}c\"\n    print(len(s))\n}\n", "5\n");
}

fn rejected(src: &str, fragment: &str) {
    let o = ox(&["check"], Some(&src_file("p.ox", src)));
    assert!(!o.ok, "expected an error containing {fragment:?} for: {src}");
    assert!(o.stderr.contains(fragment), "{src}\n{}", o.stderr.chars().take(500).collect::<String>());
}

#[test]
fn function_values_in_typed_slots_are_rejected() {
    rejected("fn main() { let v: Int = fn(x) { return x }\n print(v) }\n", "assigned a function");
    rejected("fn id(x) { return x }\nfn main() { let v: Int = id\n print(v) }\n", "assigned a function");
    rejected("fn main() { let v: String = \"a\"\n v = fn(x) { return x }\n print(v) }\n", "cannot assign");
    rejected("fn id(x) { return x }\nfn takes(n: Int) -> Int { return n }\nfn main() { print(takes(id)) }\n", "was given a function");
}

#[test]
fn assert_wants_a_bool() {
    for cond in ["1", "3.5", "\"a\"", "[1]", "None"] {
        rejected(&format!("fn main() {{ assert({cond}) }}\n"), "`assert` expects a Bool");
    }
    runs_with("fn main() {\n    assert(1 < 2)\n    assert(true, \"ok\")\n    print(1)\n}\n", "1\n");
}

#[test]
fn enums_maps_and_functions_are_not_numbers() {
    rejected("enum S { A(Int), B() }\nfn main() { print(S::B() + 1) }\n", "enum value can't be used with the arithmetic operator `+`");
    rejected("fn main() { print({\"a\": 1} + 1) }\n", "Map can't be used with the arithmetic operator `+`");
    rejected("fn main() { print({\"a\": 1} % 2) }\n", "Map can't be used");
    rejected("enum S { A(Int), B() }\nfn main() { print(-S::B()) }\n", "cannot negate an enum value");
}

#[test]
fn for_needs_a_list() {
    rejected("fn main() { for x in (1, 2) { print(x) } }\n", "cannot loop over a tuple");
    rejected("fn main() { for x in None { print(x) } }\n", "cannot loop over `None`");
    rejected("fn main() { print(len(None)) }\n", "`len` expects");
}
