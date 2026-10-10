// Tests for the hash-indexed Map.
use std::fs;
use std::time::Instant;

use oxidized::pipeline;

fn build(src: &str, name: &str) -> std::path::PathBuf {
    build_with(src, name, false)
}

fn build_with(src: &str, name: &str, optimize: bool) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("ox_hashmap_tests");
    fs::create_dir_all(&dir).unwrap();
    let rust = pipeline::compile(src).unwrap();
    let rs = dir.join(format!("{name}.rs"));
    fs::write(&rs, &rust).unwrap();
    let bin = dir.join(format!("_ox_bin_{name}"));
    let ok = if optimize {
        std::process::Command::new("rustc").arg("-O").arg(&rs).arg("-o").arg(&bin).status().unwrap().success()
    } else {
        pipeline::rustc_compile(&rs, &bin).unwrap().success()
    };
    assert!(ok);
    bin
}

fn run(src: &str, name: &str) -> String {
    let bin = build(src, name);
    let out = pipeline::run_captured(&bin).unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn hashmap_insertion_order_survives_remove_and_reinsert() {
    let out = run(
        r#"
fn main() {
    let m = map_new()
    m = map_set(m, "a", 1)
    m = map_set(m, "b", 2)
    m = map_set(m, "c", 3)
    m = map_remove(m, "a")
    m = map_set(m, "a", 9)
    m = map_set(m, "b", 7)
    print(map_keys(m))
    print(map_values(m))
    print(m)
    print(len(m))
}
"#,
        "order",
    );
    assert_eq!(out, "[b, c, a]\n[7, 3, 9]\n{b: 7, c: 3, a: 9}\n3");
}

#[test]
fn hashmap_value_semantics_and_copy_on_write() {
    let out = run(
        r#"
fn bump(m) {
    m["x"] = 100
    return m
}
fn main() {
    let a = map_set(map_new(), "x", 1)
    let b = a
    b["x"] = 2
    let c = bump(a)
    a = map_set(a, "y", 5)
    print(a, b, c)
    print(a == map_set(map_set(map_new(), "x", 1), "y", 5))
}
"#,
        "cow",
    );
    assert_eq!(out, "{x: 1, y: 5} {x: 2} {x: 100}\ntrue");
}

#[test]
fn hashmap_key_kinds() {
    let out = run(
        r#"
enum Color { Red, Rgb(Int, Int, Int) }
struct P { x: Int, y: Int }
fn main() {
    let m = map_new()
    m[1] = "int"
    m["1"] = "str"
    m[true] = "bool"
    m[(1, 2)] = "tuple"
    m[[1, 2]] = "list"
    m[Color::Rgb(1, 2, 3)] = "enum"
    m[Color::Red()] = "red"
    let p = P(x: 1, y: 2)
    m[p] = "struct"
    m[2.5] = "float"
    m[3.0] = "three"
    print(m[1], m["1"], m[true], m[(1, 2)], m[[1, 2]])
    print(m[Color::Rgb(1, 2, 3)], m[Color::Red()], m[p])
    print(m[2.5], m[3], m[3.0], map_has(m, 2.6), map_has(m, (2, 1)))
    print(len(m))
}
"#,
        "kinds",
    );
    assert_eq!(out, "int str bool tuple list\nenum red struct\nfloat three three false false\n10");
}

#[test]
fn hashmap_nan_key_panics() {
    let bin = build("fn main() {\n    let m = map_new()\n    m[0.0 / 0.0] = 1\n}\n", "nan");
    let out = pipeline::run_captured(&bin).unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("NaN"));
}

#[test]
fn hashmap_missing_key_still_panics_and_try_get_works() {
    let out = run(
        "fn main() {\n    let m = map_set(map_new(), 1, 2)\n    print(map_try_get(m, 1))\n    print(is_err(map_try_get(m, 5)))\n}\n",
        "missing",
    );
    assert_eq!(out, "Ok(2)\ntrue");
}

// Regression for the linear association list: 100k distinct keys took
// minutes (O(n^2)); with the hash index it is milliseconds.
#[test]
fn hashmap_is_not_quadratic() {
    let bin = build_with(
        r#"
fn main() {
    let m = map_new()
    let i = 0
    while i < 100000 {
        m = map_set(m, i * 7, i)
        i = i + 1
    }
    let hits = 0
    i = 0
    while i < 100000 {
        if map_has(m, i * 7) { hits = hits + 1 }
        i = i + 1
    }
    let c = map_new()
    i = 0
    while i < 100000 {
        let k = i % 5000
        if map_has(c, k) { c[k] += 1 } else { c[k] = 1 }
        i = i + 1
    }
    print(len(m), hits, len(c), c[0])
}
"#,
        "perf",
        true,
    );
    let start = Instant::now();
    let out = pipeline::run_captured(&bin).unwrap();
    let secs = start.elapsed().as_secs_f64();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "100000 100000 5000 20");
    assert!(secs < 2.0, "map operations took {secs}s: lookups are not O(1)");
}
