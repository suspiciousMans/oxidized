// oxidized/tests/routing_tests.rs — route_match, query_parse and the atomic
// write_file, exercised through the real `oxidized` binary.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_routing_tests");
    fs::create_dir_all(&d).unwrap();
    d
}

fn run_src(src: &str) -> (bool, String, String) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir().join(format!("r_{}_{n}.ox", std::process::id()));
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

/// `route_match(pattern, path)` rendered as `-` (no match) or the params as JSON.
fn rm(pattern: &str, path: &str) -> String {
    ok(&format!(
        "fn main() {{\n    let r = route_match(\"{pattern}\", \"{path}\")\n    if is_ok(r) {{\n        print(unwrap(json_stringify(unwrap(r))))\n    }} else {{\n        print(\"-\")\n    }}\n}}\n"
    ))
}

#[test]
fn route_match_binds_named_segments() {
    assert_eq!(rm("/api/items/:id", "/api/items/7"), "{\"id\":\"7\"}");
    assert_eq!(rm("/u/:user/p/:post", "/u/ann/p/42"), "{\"user\":\"ann\",\"post\":\"42\"}");
    assert_eq!(rm("/api/items", "/api/items"), "{}");
    assert_eq!(rm("/", "/"), "{}");
}

#[test]
fn route_match_rejects_wrong_shape() {
    assert_eq!(rm("/api/items/:id", "/api/items"), "-");
    assert_eq!(rm("/api/items/:id", "/api/items/7/toggle"), "-");
    assert_eq!(rm("/api/items/:id", "/api/other/7"), "-");
    assert_eq!(rm("/api/items", "/api/items/7"), "-");
}

#[test]
fn route_match_ignores_extra_slashes() {
    assert_eq!(rm("/a/:x", "/a/1/"), "{\"x\":\"1\"}");
    assert_eq!(rm("/a/:x", "//a//1"), "{\"x\":\"1\"}");
}

#[test]
fn route_match_wildcard_takes_the_rest() {
    assert_eq!(rm("/static/*", "/static/css/site.css"), "{\"*\":\"css/site.css\"}");
    assert_eq!(rm("/static/*", "/static"), "{\"*\":\"\"}");
    assert_eq!(rm("/static/*", "/other/x"), "-");
}

#[test]
fn route_match_percent_decodes_segments() {
    assert_eq!(rm("/f/:name", "/f/a%20b%2Fc"), "{\"name\":\"a b/c\"}");
    // `+` is not a space in a path, and a malformed escape stays literal.
    assert_eq!(rm("/f/:name", "/f/a+b%zz%4"), "{\"name\":\"a+b%zz%4\"}");
}

#[test]
fn query_parse_decodes_and_keeps_last_duplicate() {
    let out = ok(r#"fn main() {
    let q = query_parse("a=1&b=x%20y&c=hello+world&flag&a=2&=skip")
    print(q["a"])
    print(q["b"])
    print(q["c"])
    print(q["flag"])
    print(len(q))
    print(len(query_parse("")))
}"#);
    assert_eq!(out, "2\nx y\nhello world\n\n5\n0");
}

#[test]
fn route_match_drives_a_handler() {
    let out = ok(r#"fn handle(path) {
    let r = route_match("/api/items/:id/toggle", path)
    if is_ok(r) {
        return "toggle " + unwrap(r)["id"]
    }
    return "404"
}
fn main() {
    print(handle("/api/items/9/toggle"))
    print(handle("/api/items/9"))
}"#);
    assert_eq!(out, "toggle 9\n404");
}

#[test]
fn write_file_replaces_atomically_and_leaves_no_temp_files() {
    let d = dir().join(format!("atomic_{}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    fs::create_dir_all(&d).unwrap();
    let target = d.join("data.json");
    let lit = format!("\"{}\"", target.display().to_string().replace('\\', "\\\\"));
    let src = format!(
        "fn main() {{\n    let i = 0\n    while i < 20 {{\n        unwrap(write_file({lit}, str(i)))\n        i = i + 1\n    }}\n    print(unwrap(read_file({lit})))\n    print(is_err(write_file(\"{}/no_such_dir/x.txt\", \"x\")))\n}}\n",
        d.display().to_string().replace('\\', "/")
    );
    assert_eq!(ok(&src), "19\ntrue");
    let names: Vec<String> = fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names, vec!["data.json".to_string()], "leftover files: {names:?}");
}

#[test]
fn write_file_onto_a_directory_fails_and_cleans_up() {
    let d = dir().join(format!("atomic_dir_{}", std::process::id()));
    fs::remove_dir_all(&d).ok();
    fs::create_dir_all(d.join("sub")).unwrap();
    let sub = d.join("sub").display().to_string().replace('\\', "/");
    let out = ok(&format!("fn main() {{\n    print(is_err(write_file(\"{sub}\", \"x\")))\n}}\n"));
    assert_eq!(out, "true");
    let names: Vec<String> = fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names, vec!["sub".to_string()], "leftover files: {names:?}");
}
