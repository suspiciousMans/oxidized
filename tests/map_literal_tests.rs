// oxidized/tests/map_literal_tests.rs — `{key: value, ...}` map literals,
// exercised through the real `oxidized` binary.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn run_src(src: &str) -> (bool, String, String) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join("ox_maplit_tests");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("m_{}_{n}.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(&path).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn ok(src: &str) -> String {
    let (success, out, err) = run_src(src);
    assert!(success, "stderr: {err}");
    out
}

#[test]
fn literal_reads_back_and_keeps_order() {
    let out = ok(r#"fn main() {
    let m = {"a": 1, "b": "two", "c": true}
    print(m["a"])
    print(m["b"])
    print(m["c"])
    print(len(m))
    print(map_keys(m))
}"#);
    assert_eq!(out, "1\ntwo\ntrue\n3\n[a, b, c]");
}

#[test]
fn empty_literal_and_trailing_comma() {
    let out = ok(r#"fn main() {
    let e = {}
    print(len(e))
    let t = {
        "x": 1,
        "y": 2,
    }
    print(len(t))
    print(t["y"])
}"#);
    assert_eq!(out, "0\n2\n2");
}

#[test]
fn nested_literals_and_computed_keys_and_values() {
    let out = ok(r#"fn key() { return "k" + str(1) }
fn main() {
    let n = 5
    let m = {key(): n * 2, "inner": {"deep": [1, 2, 3]}}
    print(m["k1"])
    print(m["inner"]["deep"][2])
    print(json_stringify(m))
}"#);
    assert_eq!(out, "10\n3\nOk({\"k1\":10,\"inner\":{\"deep\":[1,2,3]}})");
}

#[test]
fn literal_as_argument_and_return_value() {
    let out = ok(r#"fn reply(status, body) {
    return {"status": status, "body": body, "headers": {}}
}
fn show(m) { print(m["status"]) }
fn main() {
    show(reply(201, "x"))
    show({"status": 404})
}"#);
    assert_eq!(out, "201\n404");
}

#[test]
fn blocks_after_conditions_are_not_mistaken_for_maps() {
    let out = ok(r#"fn main() {
    let x = 3
    if x > 2 {
        print("big")
    } else {
        print("small")
    }
    let i = 0
    while i < 2 {
        i = i + 1
    }
    print(i)
    for v in [1, 2] {
        print(v)
    }
}"#);
    assert_eq!(out, "big\n2\n1\n2");
}

#[test]
fn missing_colon_is_a_located_parse_error() {
    let (success, _, err) = run_src("fn main() {\n    let m = {\"a\" 1}\n}\n");
    assert!(!success);
    assert!(err.contains("parse error") && err.contains("line 2"), "{err}");
}
