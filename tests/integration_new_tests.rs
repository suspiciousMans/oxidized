// ===========================
// NEW TESTS — bug-testing pass (tasks 1-9 + 12)
// ===========================

use std::fs;
use std::path::PathBuf;

use oxidized::pipeline;

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_integration");
    fs::create_dir_all(&d).ok();
    d
}

fn rustc(rs: &PathBuf) -> PathBuf {
    let stem = rs.file_stem().unwrap().to_str().unwrap();
    let bin = rs.with_file_name(format!("_ox_bin_{stem}"));
    let status = pipeline::rustc_compile(rs, &bin).expect("rustc failed");
    assert!(status.success(), "rustc returned non-zero for {:?}", rs);
    bin
}

fn run_bin(bin: &PathBuf) -> String {
    let out = pipeline::run_captured(bin).expect("binary failed to run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.is_empty(), "binary printed to stderr: {stderr}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn run_oxidized(src: &str, name: &str) -> PathBuf {
    let dir = work_dir();
    let ox = dir.join(name);
    fs::write(&ox, src).unwrap();
    let src = fs::read_to_string(&ox).unwrap();
    let rust = pipeline::compile(&src).unwrap();
    let rs_name = name.strip_suffix(".ox").unwrap_or("program");
    let rs = dir.join(format!("{rs_name}.rs"));
    fs::write(&rs, &rust).unwrap();
    rs
}

// Task 1: verify integer arithmetic edge cases

// Integer overflow panics (like division by zero) rather than silently
// wrapping around.
#[test]
fn e2e_i64_overflow_panics_on_add() {
    let src = r#"
fn main() {
    let a = 9223372036854775807
    let b = a + 1
    print(b)
}
"#;
    let rs = run_oxidized(src, "overflow.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "integer overflow should panic");
}

#[test]
fn e2e_division_by_zero_panics_at_runtime() {
    let src = r#"
fn main() {
    print(1 / 0)
}
"#;
    let rs = run_oxidized(src, "div_zero.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "division by zero should panic");
}

// Task 2: verify float precision and edge cases

#[test]
fn e2e_float_precision_roundtrip() {
    let src = r#"
fn main() {
    print(3.141592653589793)
    print(0.1 + 0.2)
    print(1e20)
}
"#;
    let rs = run_oxidized(src, "float_precision.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(got.contains("3.141592653589793") || got.contains("3.14159265358979"));
    assert!(got.contains("0.3")); // 0.1+0.2 ≈ 0.3
    assert!(got.contains("100000000000000000000") || got.contains("1e20"));
}

#[test]
fn e2e_float_negative_zero() {
    let src = r#"
fn main() {
    let x: f64 = -0.0
    print(x)
}
"#;
    let rs = run_oxidized(src, "neg_zero.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    // IEEE negative zero keeps its sign when printed.
    assert_eq!(got, "-0.0");
}

// Task 3: verify string indexing and slicing

#[test]
fn e2e_string_index_out_of_bounds_panics() {
    let src = r#"
fn main() {
    let s = "hello"
    print(s[10])
}
"#;
    let rs = run_oxidized(src, "string_oob.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "string index out of bounds should panic");
}

#[test]
fn e2e_string_slice_bounds() {
    let src = r#"
fn main() {
    let s = "hello world"
    print(slice(s, 0, 5))
    print(slice(s, 6, 11))
    print(slice(s, 0, 100))
}
"#;
    let rs = run_oxidized(src, "string_slice.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "hello\nworld\nhello world");
}

// Task 4: verify struct field access and mutation

#[test]
fn e2e_struct_field_mutation_via_method() {
    let src = r#"
struct Counter {
    n: Int
}

impl Counter {
    fn inc(self) {
        self.n = self.n + 1
    }
}

fn main() {
    let c = Counter(n: 0)
    c.inc()
    c.inc()
    print(c.n)
}
"#;
    let rs = run_oxidized(src, "field_mutation_method.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    // A method assigning to `self`'s fields updates the caller's variable.
    assert_eq!(got, "2");
}

#[test]
fn e2e_struct_construction_missing_field_is_error() {
    let src = r#"
struct Point {
    x: Int,
    y: Int
}

fn main() {
    let p = Point(x: 3)
    print(p.x)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("missing field"), "error was: {err}");
}

// Task 5: verify enum match exhaustiveness

#[test]
fn e2e_non_exhaustive_match_is_typecheck_error() {
    let src = r#"
enum Color {
    Red,
    Green,
    Blue
}

fn main() {
    let c = Color::Red()
    match c {
        Color::Red() => print("r")
    }
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("exhaustive") || err.contains("missing"), "error was: {err}");
}

#[test]
fn e2e_exhaustive_match_compiles_and_runs() {
    let src = r#"
enum Color {
    Red,
    Green,
    Blue
}

fn main() {
    let c = Color::Green()
    match c {
        Color::Red() => print("r"),
        Color::Green() => print("g"),
        Color::Blue() => print("b")
    }
}
"#;
    let rs = run_oxidized(src, "exhaustive_match.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "g");
}

// Task 6: verify closure captures

#[test]
fn e2e_closure_captures_by_value() {
    let src = r#"
fn main() {
    let x = 10
    let f = fn() {
        return x
    }
    x = 20
    print(f())
}
"#;
    let rs = run_oxidized(src, "closure_by_value.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "10");
}

#[test]
fn e2e_closure_captures_multiple_variables() {
    let src = r#"
fn main() {
    let a = 3
    let b = 7
    let f = fn() {
        return a + b
    }
    print(f())
    a = 10
    print(f())
}
"#;
    let rs = run_oxidized(src, "closure_multi_capture.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "10\n10");
}

#[test]
fn e2e_closure_can_be_returned() {
    let src = r#"
fn make_adder(n) {
    return fn(x) {
        return x + n
    }
}

fn main() {
    let add5 = make_adder(5)
    print(add5(10))
}
"#;
    let rs = run_oxidized(src, "closure_returned.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "15");
}

// Task 7: verify type coercion and casting

// Mixing typed Int and Float in arithmetic needs an explicit cast.
#[test]
fn e2e_int_float_mix_needs_cast() {
    let bad = r#"
fn main() {
    let x: Int = 5
    let y: Float = 2.0
    print(x + y)
}
"#;
    let err = pipeline::compile(bad).unwrap_err();
    assert!(err.contains("Int vs Float"), "error was: {err}");
    let src = r#"
fn main() {
    let x: Int = 5
    let y: Float = 2.0
    print(x as Float + y)
}
"#;
    let rs = run_oxidized(src, "int_float_add.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "7.0");
}

// A literal of the wrong type is a compile error; an untyped (dynamic)
// variable holding one is only caught when converted at runtime.
#[test]
fn e2e_string_to_int_cast_error() {
    let src = r#"
fn main() {
    let n: Int = "not_a_number"
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("type mismatch"), "error was: {err}");

    let src = r#"
fn main() {
    let s = "not_a_number"
    let n: Int = s
    print(n)
}
"#;
    let rs = run_oxidized(src, "str_to_int_dynamic.ox");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "converting a dynamic String to Int should panic");
}

#[test]
fn e2e_float_to_int_truncation() {
    let src = r#"
fn main() {
    let f: Float = 3.7
    let i: Int = f as Int
    print(i)
}
"#;
    let rs = run_oxidized(src, "float_to_int.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "3");
}

// Task 8: verify error messages and diagnostics

#[test]
fn e2e_parse_error_reports_line_and_col() {
    let src = r#"
fn main() {
    let x = 
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("line") && err.contains("col"), "error was: {err}");
    // Reported at the `}` on line 4, where an expression was expected.
    assert!(err.contains("line 4"), "error was: {err}");
}

#[test]
fn e2e_type_error_reports_line_and_col() {
    let src = r#"
fn main() {
    let x: Int = "hello"
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("line") && err.contains("col"), "error was: {err}");
    assert!(err.contains("3"), "error was: {err}");
}

#[test]
fn e2e_undefined_variable_is_compile_error() {
    let src = r#"
fn main() {
    print(undefined_var)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("undefined") || err.contains("undeclared"), "error was: {err}");
}

#[test]
fn e2e_duplicate_function_is_compile_error() {
    let src = r#"
fn foo() { return 1 }
fn foo() { return 2 }

fn main() {
    print(foo())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("duplicate") || err.contains("already"), "error was: {err}");
}

// Task 9: verify imports and modules

#[test]
fn e2e_import_resolves_relative_to_importer() {
    let dir = work_dir().join("import_relative");
    fs::create_dir_all(&dir).unwrap();
    
    fs::write(dir.join("utils.ox"), "fn greet(name) { print(\"Hello, \" + name) }").unwrap();
    fs::write(dir.join("main.ox"), r#"
import "utils.ox"

fn main() {
    greet("World")
}
"#).unwrap();
    
    let rs = dir.join("main.rs");
    let rust = pipeline::compile_file(&dir.join("main.ox")).unwrap();
    fs::write(&rs, &rust).unwrap();
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "Hello, World");
}

#[test]
fn e2e_import_with_alias() {
    let dir = work_dir().join("import_alias");
    fs::create_dir_all(&dir).unwrap();
    
    fs::write(dir.join("math.ox"), "fn add(a: Int, b: Int) -> Int { return a + b }").unwrap();
    fs::write(dir.join("main.ox"), r#"
import "math.ox" as m

fn main() {
    print(m::add(3, 4))
}
"#).unwrap();
    
    let rs = dir.join("main.rs");
    let rust = pipeline::compile_file(&dir.join("main.ox")).unwrap();
    fs::write(&rs, &rust).unwrap();
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "7");
}

#[test]
fn e2e_import_duplicate_name_collision() {
    let dir = work_dir().join("import_collision");
    fs::create_dir_all(&dir).unwrap();
    
    fs::write(dir.join("a.ox"), "fn conflict() { return 1 }").unwrap();
    fs::write(dir.join("b.ox"), "fn conflict() { return 2 }").unwrap();
    fs::write(dir.join("main.ox"), r#"
import "a.ox"
import "b.ox"

fn main() {
    print(conflict())
}
"#).unwrap();
    
    let err = pipeline::compile_file(&dir.join("main.ox")).unwrap_err();
    assert!(err.contains("duplicate") || err.contains("conflict"), "error was: {err}");
}

// Task 12: run the built-in example programs

#[test]
fn e2e_hello_example_runs() {
    let src = fs::read_to_string("hello.ox").unwrap_or_else(|_| {
        // Fallback if hello.ox isn't at workspace root
        r#"
fn greet(name) {
    print("Hello, " + name + "!")
}

fn main() {
    greet("Oxidized")
}
"#.to_string()
    });
    let rs = run_oxidized(&src, "hello_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(got.contains("Hello"), "error was: {got}");
}

#[test]
fn e2e_fizzbuzz_example_runs() {
    let src = fs::read_to_string("examples/fizzbuzz.ox").unwrap_or_else(|_| {
        r#"
fn main() {
    for i in range(1, 4) {
        if i % 3 == 0 {
            print("Fizz")
        } else {
            print(i)
        }
    }
}
"#
        .to_string()
    });
    let rs = run_oxidized(&src, "fizzbuzz_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(got.contains("Fizz") || got.contains("1"), "error was: {got}");
}

#[test]
fn e2e_structs_example_runs() {
    let src = r#"
struct Point {
    x: Int,
    y: Int
}

fn dist(p: Point) -> Float {
    return sqrt((p.x * p.x + p.y * p.y) as Float)
}

fn main() {
    let p = Point(x: 3, y: 4)
    print(dist(p))
}
"#;
    let rs = run_oxidized(src, "structs_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    // 3-4-5 triangle: sqrt(9+16) = 5.0
    assert_eq!(got, "5.0");
}

#[test]
fn e2e_higher_order_example_runs() {
    let src = r#"
fn apply(f, x) {
    return f(x)
}

fn double(n) {
    return n * 2
}

fn main() {
    print(apply(double, 21))
}
"#;
    let rs = run_oxidized(src, "higher_order_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "42");
}

// ===========================
// `fn native` — host (Rust) FFI
// ===========================
//
// A `fn native name(...);` declaration introduces a function implemented by
// the embedder rather than in oxidized. These tests cover the two halves of
// that contract separately, because they fail for different reasons:
//
//  * the typecheck/transpile half — a native's signature is registered so
//    call sites resolve, and no Rust definition is emitted for it (an
//    emitted one would be a duplicate symbol against the host's);
//  * the linking half — a program using natives only compiles when the
//    host actually provides them, which is what makes the feature a real
//    two-way boundary rather than a silent no-op.

/// Typechecks: a native declaration is a valid declaration, and calls to it
/// resolve (previously `call to undefined function`).
#[test]
fn e2e_native_decl_and_call_typechecks() {
    let src = r#"
fn native engine_spawn(x: Float, y: Float);

fn main() {
    engine_spawn(1.0, 2.0)
}
"#;
    let dir = work_dir();
    let ox = dir.join("native_ok.ox");
    fs::write(&ox, src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(&ox)
        .output()
        .expect("failed to run oxidized");
    assert!(
        out.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A native returning a concrete type must NOT trip the "not every path
/// returns a value" check — it has no body to return from.
#[test]
fn e2e_native_with_return_type_typechecks() {
    let src = r#"
fn native world_seed() -> Int;

fn main() {
    print(world_seed())
}
"#;
    let dir = work_dir();
    let ox = dir.join("native_ret.ox");
    fs::write(&ox, src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(&ox)
        .output()
        .expect("failed to run oxidized");
    assert!(
        out.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The transpiler must NOT emit a Rust `fn` for a native declaration —
/// that would collide with the host's own definition at link time. The
/// call site, on the other hand, must name the function directly.
#[test]
fn e2e_native_emits_no_definition_but_calls_directly() {
    let src = r#"
fn native monster_think(hp: Float) -> Int;

fn main() {
    print(monster_think(0.5))
}
"#;
    let rs = run_oxidized(src, "native_emit.ox");
    let code = fs::read_to_string(&rs).unwrap();
    assert!(
        !code.contains("fn monster_think"),
        "native declaration must not be emitted as a Rust fn:\n{code}"
    );
    assert!(
        code.contains("monster_think(0.5f64)"),
        "call site should be a direct Rust call:\n{code}"
    );
    assert!(
        code.contains("use crate::__oxidized_natives::*;"),
        "generated file should import the host's natives:\n{code}"
    );
}

/// Arity is still checked against the declared signature.
#[test]
fn e2e_native_wrong_arity_is_a_type_error() {
    let src = r#"
fn native spawn(x: Float, y: Float);

fn main() {
    spawn(1.0)
}
"#;
    let dir = work_dir();
    let ox = dir.join("native_arity.ox");
    fs::write(&ox, src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(&ox)
        .output()
        .expect("failed to run oxidized");
    assert!(!out.status.success(), "wrong arity should be rejected");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("argument"),
        "expected an arity diagnostic, got: {stderr}"
    );
}

/// The real thing: an oxidized program and a Rust host, each calling into
/// the other, compiled and executed together.
#[test]
fn e2e_native_two_way_ffi_runs() {
    let src = r#"
fn native engine_add(a: Float, b: Float) -> Float;
fn native engine_choose(n: Int) -> Int;

fn ox_double(n: Int) -> Int {
    return engine_choose(n) * 2
}

fn main() {
    print(engine_add(1.5, 2.25))
    print(ox_double(4))
}
"#;
    let rs = run_oxidized(src, "native_two_way.ox");
    let dir = work_dir();

    // Expose the generated program as a module the host can call back into.
    let generated = fs::read_to_string(&rs).unwrap();
    let mod_rs = dir.join("native_two_way_mod.rs");
    // Expose every private generated fn, and rename `main` (which a module
    // can't have) so the host can invoke the oxidized entry point.
    let body = generated
        .replace("\nfn main(", "\npub fn ox_main(")
        .replace("\nfn ", "\npub fn ");
    fs::write(&mod_rs, body).unwrap();

    let host = dir.join("native_host.rs");
    fs::write(
        &host,
        r#"
pub fn engine_add(a: f64, b: f64) -> f64 { a + b }
pub fn engine_choose(n: i64) -> i64 { n + 1 }

pub mod __oxidized_natives {
    pub use super::{engine_add, engine_choose};
}

pub mod ox { include!("native_two_way_mod.rs"); }

fn main() {
    println!("{}", ox::ox_double(10));
    ox::ox_main();
}
"#,
    )
    .unwrap();

    let bin = dir.join("_ox_bin_native_host");
    let status = pipeline::rustc_compile(&host, &bin).expect("rustc failed to spawn");
    if !status.success() {
        panic!("host compile failed:\n{}", fs::read_to_string(&host).unwrap());
    }
    let out = pipeline::run_captured(&bin).expect("binary failed to run");
    let got = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = got.trim().lines().collect();
    // host -> oxidized, then oxidized -> host twice
    assert_eq!(lines, vec!["22", "3.75", "10"], "unexpected output: {got}");
}

#[test]
fn e2e_arithmetic_precedence_survives_paren_elision() {
    let src = r#"
fn main() {
    let a = 7
    let b = 3
    let c = 2
    print((a + b) * c)
    print(a - (b - c))
    print(a / (b * c))
    print(-(a + b))
    print(100 / (a - 2) % 7)
    let k = a - (b - 1)
    print(k)
    let x: Float = 1.5
    let y: Float = 2.0
    print(x - (y - 1.0))
}
"#;
    let rs = run_oxidized(src, "paren_precedence.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "20\n6\n1\n-10\n6\n5\n0.5");
}

#[test]
fn e2e_user_function_shadows_cli_builtin_names() {
    let src = r#"
fn int(x) { return x + 1 }
fn args() { return 5 }
fn main() {
    print(int(1))
    print(args())
}
"#;
    let rs = run_oxidized(src, "shadow_cli_builtins.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "2\n5");
}

#[test]
fn e2e_cast_builtins_in_typed_contexts() {
    let src = r#"
fn main() {
    let n: Int = int("7")
    let s: String = str(n)
    let f: Float = float(n)
    print(n + 1)
    print(s + "!")
    print(f / 2.0)
}
"#;
    let rs = run_oxidized(src, "cast_typed_ctx.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "8\n7!\n3.5");
}

#[test]
fn cli_builtin_wrong_arity_is_a_type_error_not_a_panic() {
    for (call, name) in [("int(1, 2)", "int"), ("int()", "int"), ("args(1)", "args"), ("read_line(1)", "read_line")] {
        let src = format!("fn main() {{ print({call}) }}");
        let err = pipeline::compile(&src).expect_err("should be rejected");
        assert!(format!("{err:?}").contains(&format!("builtin `{name}`")), "{call}: {err:?}");
    }
}

#[test]
fn malformed_ranges_and_natives_are_rejected_cleanly() {
    let cases = [
        ("fn main() { for i in 0..2..4 { print(i) } }", "can't be chained"),
        ("fn main() { for i in 0.5..3 { print(i) } }", "range bounds must be Int"),
        ("fn native f() -> Int { return 1 }\nfn main() { print(f()) }", "can't have a body"),
        ("fn main() { let f = int; print(f(\"3\")) }", "cannot be used as a value"),
        ("fn main() { let x: Int = \"s\"; print(x) }", "expected `Int` but found `String`"),
    ];
    for (src, want) in cases {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}
