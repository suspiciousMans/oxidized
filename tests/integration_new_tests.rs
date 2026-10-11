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

    // An untyped variable holding a literal is inferred, so this is caught at compile time too.
    let src = r#"
fn main() {
    let s = "not_a_number"
    let n: Int = s
    print(n)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("type mismatch"), "error was: {err}");

    // A value the checker can't see through (a call result) is only caught at runtime.
    let src = r#"
fn same(x) {
    return x
}

fn main() {
    let s = same("not_a_number")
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
// ====================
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

// ===========================
// Phase 3 #4: Traits / interfaces (static dispatch)
// ===========================

#[test]
fn e2e_trait_impl_methods_are_callable() {
    let src = r#"
trait Shape {
    fn area(self) -> Float
    fn name(self) -> String
}

struct Circle {
    r: Float
}

impl Shape for Circle {
    fn area(self) -> Float {
        return 3.0 * self.r * self.r
    }
    fn name(self) -> String {
        return "circle"
    }
}

fn main() {
    let c = Circle(r: 2.0)
    print(c.name())
    print(c.area())
}
"#;
    let rs = run_oxidized(src, "trait_basic.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "circle\n12.0");
}

#[test]
fn e2e_trait_impl_alongside_inherent_impl() {
    let src = r#"
trait Describable {
    fn describe(self) -> String
}

struct Point {
    x: Int,
    y: Int
}

impl Point {
    fn sum(self) -> Int {
        return self.x + self.y
    }
}

impl Describable for Point {
    fn describe(self) -> String {
        return "point"
    }
}

fn main() {
    let p = Point(x: 1, y: 2)
    print(p.describe())
    print(p.sum())
}
"#;
    let rs = run_oxidized(src, "trait_with_inherent.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "point\n3");
}

#[test]
fn e2e_two_structs_implement_same_trait() {
    let src = r#"
trait Greeter {
    fn greet(self) -> String
}

struct En {
    who: String
}

struct Fr {
    who: String
}

impl Greeter for En {
    fn greet(self) -> String {
        return "hello " + self.who
    }
}

impl Greeter for Fr {
    fn greet(self) -> String {
        return "bonjour " + self.who
    }
}

fn main() {
    let a = En(who: "world")
    let b = Fr(who: "monde")
    print(a.greet())
    print(b.greet())
}
"#;
    let rs = run_oxidized(src, "trait_two_impls.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "hello world\nbonjour monde");
}

#[test]
fn trait_impl_missing_method_is_rejected() {
    let src = r#"
trait Shape {
    fn area(self) -> Float
    fn name(self) -> String
}

struct Sq {
    s: Float
}

impl Shape for Sq {
    fn area(self) -> Float {
        return self.s * self.s
    }
}

fn main() {
    let q = Sq(s: 2.0)
    print(q.area())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("does not implement") && err.contains("name"),
        "error was: {err}"
    );
}

#[test]
fn trait_impl_signature_mismatch_is_rejected() {
    let src = r#"
trait Shape {
    fn scaled(self, k: Float) -> Float
}

struct Sq {
    s: Float
}

impl Shape for Sq {
    fn scaled(self) -> Float {
        return self.s
    }
}

fn main() {
    let q = Sq(s: 2.0)
    print(q.scaled())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("signature"), "error was: {err}");
}

#[test]
fn trait_impl_return_type_mismatch_is_rejected() {
    let src = r#"
trait Shape {
    fn label(self) -> String
}

struct Sq {
    s: Float
}

impl Shape for Sq {
    fn label(self) -> Float {
        return self.s
    }
}

fn main() {
    let q = Sq(s: 2.0)
    print(q.label())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("signature"), "error was: {err}");
}

#[test]
fn impl_of_undefined_trait_is_rejected() {
    let src = r#"
struct Sq {
    s: Float
}

impl Nope for Sq {
    fn area(self) -> Float {
        return self.s
    }
}

fn main() {
    let q = Sq(s: 2.0)
    print(q.area())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("undefined trait"), "error was: {err}");
}

#[test]
fn trait_impl_for_undefined_struct_is_rejected() {
    let src = r#"
trait Shape {
    fn area(self) -> Float
}

impl Shape for Ghost {
    fn area(self) -> Float {
        return 1.0
    }
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("undefined struct"), "error was: {err}");
}

#[test]
fn trait_impl_extra_method_is_rejected() {
    let src = r#"
trait Shape {
    fn area(self) -> Float
}

struct Sq {
    s: Float
}

impl Shape for Sq {
    fn area(self) -> Float {
        return self.s * self.s
    }
    fn extra(self) -> Float {
        return 0.0
    }
}

fn main() {
    let q = Sq(s: 2.0)
    print(q.area())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("is not a method of trait"), "error was: {err}");
}

#[test]
fn default_trait_method_calling_an_unknown_method_is_an_error_in_the_inheriting_impl() {
    let src = r#"
trait T {
    fn a(self) -> Int
    fn b(self) -> Int { return self.nope() }
}
struct S { x: Int }
impl T for S { fn a(self) -> Int { return 1 } }
fn main() { print(S(x: 1).b()) }
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("nope"), "error was: {err}");
}

#[test]
fn default_trait_method_may_be_overridden_but_not_with_another_signature() {
    let src = r#"
trait T {
    fn a(self) -> Int { return 1 }
}
struct S { x: Int }
impl T for S { fn a(self) -> String { return "no" } }
fn main() { print(S(x: 1).a()) }
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("signature"), "error was: {err}");
}

#[test]
fn default_trait_method_clashing_with_an_inherent_method_is_rejected() {
    let src = r#"
trait T {
    fn a(self) -> Int { return 1 }
}
struct S { x: Int }
impl T for S { }
impl S { fn a(self) -> Int { return 2 } }
fn main() { print(S(x: 1).a()) }
"#;
    assert!(pipeline::compile(src).is_err());
}

#[test]
fn e2e_trait_method_with_arguments() {
    let src = r#"
trait Scalable {
    fn scale(self, k: Int) -> Int
}

struct Box2 {
    w: Int
}

impl Scalable for Box2 {
    fn scale(self, k: Int) -> Int {
        return self.w * k
    }
}

fn main() {
    let b = Box2(w: 5)
    print(b.scale(3))
}
"#;
    let rs = run_oxidized(src, "trait_args.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "15");
}

#[test]
fn e2e_traits_example_file_compiles() {
    let src = fs::read_to_string("examples/traits.ox").expect("examples/traits.ox");
    let rs = run_oxidized(&src, "traits_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(!got.is_empty(), "output was empty");
}

// ===========================
// Phase 3 #1: Recursive data structures
// ===========================

#[test]
fn e2e_recursive_struct_linked_list() {
    let src = r#"
struct Node {
    val: Int,
    next: Box<Node>
}

fn main() {
    let c = Node(val: 3, next: None)
    let b = Node(val: 2, next: c)
    let a = Node(val: 1, next: b)

    let cur = a
    let total = 0
    while cur != None {
        total = total + cur.val
        cur = cur.next
    }
    print(total)
}
"#;
    let rs = run_oxidized(src, "recursive_list.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "6");
}

#[test]
fn e2e_recursive_struct_binary_tree() {
    let src = r#"
struct Tree {
    val: Int,
    left: Box<Tree>,
    right: Box<Tree>
}

fn sum(t) -> Int {
    if t == None {
        return 0
    }
    return t.val + sum(t.left) + sum(t.right)
}

fn main() {
    let l = Tree(val: 1, left: None, right: None)
    let r = Tree(val: 2, left: None, right: None)
    let root = Tree(val: 10, left: l, right: r)
    print(sum(root))
    print(root.left.val)
}
"#;
    let rs = run_oxidized(src, "recursive_tree.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "13\n1");
}

#[test]
fn e2e_boxed_type_in_fn_signature() {
    let src = r#"
struct Node {
    val: Int,
    next: Box<Node>
}

fn head_val(n: Box<Node>) -> Int {
    return n.val
}

fn main() {
    let n = Node(val: 7, next: None)
    print(head_val(n))
}
"#;
    let rs = run_oxidized(src, "boxed_param.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "7");
}

#[test]
fn self_recursive_struct_without_indirection_is_rejected() {
    let src = r#"
struct Node {
    val: Int,
    next: Node
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("infinitely recursive") && err.contains("Box<"),
        "error was: {err}"
    );
}

#[test]
fn mutually_recursive_structs_without_indirection_are_rejected() {
    let src = r#"
struct A {
    b: B
}

struct B {
    a: A
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("infinitely recursive") && err.contains("A -> B -> A"),
        "error was: {err}"
    );
}

#[test]
fn e2e_mutually_recursive_structs_with_indirection_are_accepted() {
    let src = r#"
struct A {
    tag: Int,
    b: Box<B>
}

struct B {
    tag: Int,
    a: Box<A>
}

fn main() {
    let leaf = B(tag: 2, a: None)
    let root = A(tag: 1, b: leaf)
    print(root.tag)
    print(root.b.tag)
}
"#;
    let rs = run_oxidized(src, "mutual_box.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "1\n2");
}

#[test]
fn struct_field_with_unknown_type_is_rejected() {
    let src = r#"
struct Holder {
    thing: Nope
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("unknown type `Nope`"), "error was: {err}");
}

#[test]
fn boxed_field_of_unknown_type_is_rejected() {
    let src = r#"
struct Holder {
    thing: Box<Nope>
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("unknown type `Nope`"), "error was: {err}");
}

// Two-pass resolution: a field may name a struct declared later in the file
// (or the struct being declared), which a single forward pass couldn't see.
#[test]
fn e2e_field_may_name_a_struct_declared_later() {
    let src = r#"
struct Outer {
    inner: Box<Inner>
}

struct Inner {
    v: Int
}

fn main() {
    let i = Inner(v: 5)
    let o = Outer(inner: i)
    print(o.inner.v)
}
"#;
    let rs = run_oxidized(src, "forward_field_type.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "5");
}

// A struct field holding a *list* of the same struct isn't a size cycle —
// the list is its own indirection.
#[test]
fn e2e_struct_holding_list_of_itself_is_accepted() {
    let src = r#"
struct NodeL {
    val: Int,
    kids: List
}

fn main() {
    let a = NodeL(val: 1, kids: [])
    let b = NodeL(val: 2, kids: [a])
    print(b.val)
    print(len(b.kids))
}
"#;
    let rs = run_oxidized(src, "list_of_self.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "2\n1");
}

#[test]
fn bare_box_without_type_argument_is_rejected() {
    let src = r#"
struct Node {
    next: Box
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("parse error"), "error was: {err}");
}

#[test]
fn e2e_recursive_example_file_compiles() {
    let src = fs::read_to_string("examples/recursive.ox").expect("examples/recursive.ox");
    let rs = run_oxidized(&src, "recursive_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(!got.is_empty(), "output was empty");
}

// ===========================
// Phase 3 #2: Operator overloading
// ===========================

const VEC2: &str = r#"
struct Vec2 {
    x: Int,
    y: Int
}

impl Vec2 {
    fn __add__(self, other: Vec2) -> Vec2 {
        return Vec2(x: self.x + other.x, y: self.y + other.y)
    }
    fn __sub__(self, other: Vec2) -> Vec2 {
        return Vec2(x: self.x - other.x, y: self.y - other.y)
    }
    fn __mul__(self, k: Int) -> Vec2 {
        return Vec2(x: self.x * k, y: self.y * k)
    }
    fn __div__(self, k: Int) -> Vec2 {
        return Vec2(x: self.x / k, y: self.y / k)
    }
    fn __neg__(self) -> Vec2 {
        return Vec2(x: 0 - self.x, y: 0 - self.y)
    }
}
"#;

#[test]
fn e2e_operator_overloading_arithmetic() {
    let src = format!(
        "{VEC2}
fn main() {{
    let a = Vec2(x: 1, y: 2)
    let b = Vec2(x: 10, y: 20)

    let sum = a + b
    print(sum.x)
    print(sum.y)

    let diff = b - a
    print(diff.x)

    let scaled = a * 3
    print(scaled.y)

    let halved = b / 2
    print(halved.x)

    let neg = -a
    print(neg.x)
    print(neg.y)
}}
"
    );
    let rs = run_oxidized(&src, "operators_basic.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "11\n22\n9\n6\n5\n-1\n-2");
}

#[test]
fn e2e_operator_overloading_chains() {
    let src = format!(
        "{VEC2}
fn main() {{
    let a = Vec2(x: 1, y: 1)
    let b = Vec2(x: 2, y: 2)
    let c = Vec2(x: 3, y: 3)
    let total = a + b + c
    print(total.x)
    print(total.y)
}}
"
    );
    let rs = run_oxidized(&src, "operators_chain.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "6\n6");
}

#[test]
fn e2e_operator_method_is_also_callable_directly() {
    let src = format!(
        "{VEC2}
fn main() {{
    let a = Vec2(x: 4, y: 5)
    let b = Vec2(x: 1, y: 1)
    let viaop = a + b
    let viamethod = a.__add__(b)
    print(viaop.x)
    print(viamethod.x)
}}
"
    );
    let rs = run_oxidized(&src, "operators_explicit.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "5\n5");
}

// An operator method may just as well arrive through a trait impl — it's
// the struct's method table that operator dispatch consults.
#[test]
fn e2e_operator_overload_from_trait_impl() {
    let src = r#"
trait Addable {
    fn __add__(self, other: Money) -> Money
}

struct Money {
    cents: Int
}

impl Addable for Money {
    fn __add__(self, other: Money) -> Money {
        return Money(cents: self.cents + other.cents)
    }
}

fn main() {
    let a = Money(cents: 150)
    let b = Money(cents: 275)
    let total = a + b
    print(total.cents)
}
"#;
    let rs = run_oxidized(src, "operators_trait.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "425");
}

#[test]
fn arithmetic_on_struct_without_operator_method_is_rejected() {
    let src = r#"
struct Point {
    x: Int
}

fn main() {
    let a = Point(x: 1)
    let b = Point(x: 2)
    print(a + b)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("does not define operator `+`") && err.contains("__add__"),
        "error was: {err}"
    );
}

#[test]
fn operator_method_with_wrong_arity_is_rejected() {
    let src = r#"
struct Point {
    x: Int
}

impl Point {
    fn __add__(self) -> Point {
        return self
    }
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("Point.__add__") && err.contains("exactly 2 parameter"),
        "error was: {err}"
    );
}

#[test]
fn unary_operator_method_with_wrong_arity_is_rejected() {
    let src = r#"
struct Point {
    x: Int
}

impl Point {
    fn __neg__(self, k: Int) -> Point {
        return self
    }
}

fn main() {
    print(1)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("Point.__neg__") && err.contains("exactly 1 parameter"),
        "error was: {err}"
    );
}

#[test]
fn operator_arg_type_mismatch_is_rejected() {
    let src = r#"
struct Scaled {
    x: Int
}

impl Scaled {
    fn __mul__(self, k: Int) -> Scaled {
        return Scaled(x: self.x * k)
    }
}

fn main() {
    let s = Scaled(x: 2)
    print(s * "three")
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("expects `i64`") || err.contains("expects `i32`"), "error was: {err}");
}

// Dispatch is on the left operand only, so a struct on the right of a
// primitive is rejected rather than silently panicking at runtime.
#[test]
fn struct_on_the_right_of_a_primitive_is_rejected() {
    let src = r#"
struct Vec1 {
    x: Int
}

impl Vec1 {
    fn __mul__(self, k: Int) -> Vec1 {
        return Vec1(x: self.x * k)
    }
}

fn main() {
    let v = Vec1(x: 2)
    let n: Int = 3
    print(n * v)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("left operand"), "error was: {err}");
}

#[test]
fn e2e_unary_minus_on_plain_numbers_is_unaffected() {
    let src = r#"
fn main() {
    let x = 5
    print(-x)
    print(-5.5)
    print(0 - 3)
}
"#;
    let rs = run_oxidized(src, "operators_plain_neg.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert_eq!(got, "-5\n-5.5\n-3");
}

#[test]
fn e2e_operators_example_file_compiles() {
    let src = fs::read_to_string("examples/operators.ox").expect("examples/operators.ox");
    let rs = run_oxidized(&src, "operators_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(!got.is_empty(), "output was empty");
}

// ===========================
// Phase 3 #3: Const evaluation
// ===========================

fn compiled_rust(src: &str, name: &str) -> String {
    let rs = run_oxidized(src, name);
    fs::read_to_string(&rs).unwrap()
}

#[test]
fn e2e_const_fn_call_is_folded_to_a_literal() {
    let src = r#"
const fn square(n: Int) -> Int {
    return n * n
}

fn main() {
    print(square(8))
}
"#;
    let rs = run_oxidized(src, "const_square.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("DynamicValue::Int(64)"), "not folded:\n{rust}");
    assert_eq!(
        rust.matches("square(").count(),
        1,
        "the only `square(` left should be its own declaration"
    );
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "64");
}

#[test]
fn e2e_const_fn_with_a_loop_folds() {
    let src = r#"
const fn fact(n: Int) -> Int {
    let acc = 1
    let i = 1
    while i <= n {
        acc = acc * i
        i = i + 1
    }
    return acc
}

fn main() {
    print(fact(10))
}
"#;
    let rs = run_oxidized(src, "const_fact.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("3628800"), "not folded:\n{rust}");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "3628800");
}

#[test]
fn e2e_const_fn_calling_another_const_fn_folds() {
    let src = r#"
const fn double(n: Int) -> Int {
    return n * 2
}

const fn quad(n: Int) -> Int {
    return double(double(n))
}

fn main() {
    print(quad(5))
}
"#;
    let rs = run_oxidized(src, "const_nested.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("DynamicValue::Int(20)"), "not folded:\n{rust}");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "20");
}

#[test]
fn e2e_const_fn_with_branches_and_recursion_folds() {
    let src = r#"
const fn fib(n: Int) -> Int {
    if n < 2 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

fn main() {
    print(fib(15))
}
"#;
    let rs = run_oxidized(src, "const_fib.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("DynamicValue::Int(610)"), "not folded:\n{rust}");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "610");
}

#[test]
fn e2e_const_fn_float_math_folds() {
    let src = r#"
const fn area(r: Float) -> Float {
    return 3.0 * r * r
}

fn main() {
    print(area(2.0))
}
"#;
    let rs = run_oxidized(src, "const_float.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("12f64"), "not folded:\n{rust}");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "12.0");
}

#[test]
fn e2e_const_fn_with_non_literal_argument_falls_back_to_runtime() {
    let src = r#"
const fn double(n: Int) -> Int {
    return n * 2
}

fn main() {
    let x = 21
    print(double(x))
}
"#;
    let rust = compiled_rust(src, "const_dynamic_arg.ox");
    assert_eq!(
        rust.matches("double(").count(),
        2,
        "a non-literal argument must stay a runtime call:\n{rust}"
    );
    let rs = run_oxidized(src, "const_dynamic_arg.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "42");
}

// Const evaluation that can't produce a value leaves the call alone rather
// than failing the build — the program still compiles and panics (or not)
// exactly as it would have. (Both const fns here are left untyped on
// purpose: a statically typed `n / 0` or literal overflow is rejected by
// `rustc`'s own deny-by-default lints on the *generated* code, with or
// without `const`, which would hide the fallback being tested.)
#[test]
fn const_fn_division_by_zero_falls_back_to_runtime() {
    let src = r#"
const fn bad(n) {
    return n / 0
}

fn main() {
    print(bad(1))
}
"#;
    let rs = run_oxidized(src, "const_div_zero.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert_eq!(rust.matches("bad(").count(), 2, "should not be folded:\n{rust}");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "division by zero should still panic at runtime");
}

#[test]
fn const_fn_overflow_falls_back_to_runtime() {
    let src = r#"
const fn big() {
    return 9223372036854775807 + 1
}

fn main() {
    print(big())
}
"#;
    let rs = run_oxidized(src, "const_overflow.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert_eq!(rust.matches("big(").count(), 2, "should not be folded:\n{rust}");
    let bin = rustc(&rs);
    let status = pipeline::run_streaming(&bin).expect("binary failed to run");
    assert!(!status.success(), "overflow should still panic at runtime");
}

#[test]
fn const_fn_that_never_terminates_falls_back_to_runtime() {
    let src = r#"
const fn spin() -> Int {
    while true {
        let x = 1
    }
    return 0
}

fn main() {
    print(spin())
}
"#;
    // Compiles (the evaluator gives up on its step budget) rather than
    // hanging the compiler; the generated program keeps the call.
    let rust = pipeline::compile(src).expect("should still compile");
    assert_eq!(rust.matches("spin(").count(), 2, "should not be folded");
}

#[test]
fn const_fn_doing_io_is_rejected() {
    let src = r#"
const fn noisy(n: Int) -> Int {
    print(n)
    return n
}

fn main() {
    print(noisy(1))
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("const fn `noisy`") && err.contains("print"), "error was: {err}");
}

#[test]
fn const_fn_calling_a_runtime_fn_is_rejected() {
    let src = r#"
fn helper(n: Int) -> Int {
    return n + 1
}

const fn wrapped(n: Int) -> Int {
    return helper(n)
}

fn main() {
    print(wrapped(1))
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(
        err.contains("const fn `wrapped`") && err.contains("helper"),
        "error was: {err}"
    );
}

#[test]
fn const_fn_building_a_struct_is_rejected() {
    let src = r#"
struct P {
    x: Int
}

const fn make(n: Int) -> P {
    return P(x: n)
}

fn main() {
    print(make(1).x)
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("const fn `make`"), "error was: {err}");
}

#[test]
fn const_fn_using_a_list_is_rejected() {
    let src = r#"
const fn first() -> Int {
    let xs = [1, 2, 3]
    return xs[0]
}

fn main() {
    print(first())
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("const fn `first`"), "error was: {err}");
}

#[test]
fn const_fn_reading_an_undeclared_name_is_rejected() {
    let src = r#"
const fn leaky(n: Int) -> Int {
    return n + outside
}

fn main() {
    print(leaky(1))
}
"#;
    let err = pipeline::compile(src).unwrap_err();
    assert!(err.contains("const fn `leaky`"), "error was: {err}");
}

#[test]
fn e2e_const_fn_in_a_typed_context_folds() {
    let src = r#"
const fn limit() -> Int {
    return 40 + 2
}

fn main() {
    let n: Int = limit()
    print(n)
}
"#;
    let rs = run_oxidized(src, "const_typed_ctx.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("42i64"), "not folded into the typed context:\n{rust}");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "42");
}

#[test]
fn e2e_const_eval_example_file_compiles() {
    let src = fs::read_to_string("examples/const_eval.ox").expect("examples/const_eval.ox");
    let rs = run_oxidized(&src, "const_eval_example.ox");
    let bin = rustc(&rs);
    let got = run_bin(&bin);
    assert!(!got.is_empty(), "output was empty");
}

// ===========================
// Regressions from the bug-testing pass: comparisons as values, runtime
// operator dispatch, and operand struct mismatches.
// ===========================

#[test]
fn e2e_comparison_as_value_in_return_let_and_print() {
    let src = r#"
fn lt(a: Int, b: Int) -> Bool { return a < b }
fn same(a: String) -> Bool { return a == "x" }
const fn is_three(n: Int) -> Bool { return n == 3 }

fn main() {
    print(lt(1, 2))
    print(same("y"))
    print(is_three(3))
    let b = 2 < 3
    let c = b && 1 > 2
    print(!b)
    print(c)
    print(1 == 1 || false)
}
"#;
    let rs = run_oxidized(src, "cmp_as_value.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "true\nfalse\ntrue\nfalse\nfalse\ntrue");
}

const OP_V: &str = r#"
struct V { x: Int }
impl V {
    fn __add__(self, o: V) -> V { return V(x: self.x + o.x) }
}
"#;

#[test]
fn e2e_operator_on_field_index_and_call_result_operands() {
    let src = format!(
        "{OP_V}
struct W {{ v: V }}
fn mk(n: Int) -> V {{ return V(x: n) }}
fn main() {{
    let w = W(v: V(x: 1))
    print((w.v + w.v).x)
    let l = [V(x: 1), V(x: 2)]
    print((l[0] + l[1]).x)
    print((mk(1) + mk(2)).x)
}}"
    );
    let rs = run_oxidized(&src, "op_dynamic_dispatch.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "2\n3\n3");
}

#[test]
fn operator_with_wrong_struct_operand_is_a_type_error() {
    let src = format!(
        "{OP_V}
struct U {{ y: Int }}
fn main() {{
    let a = V(x: 1)
    let u = U(y: 2)
    print((a + u).x)
}}"
    );
    let err = pipeline::compile(&src).expect_err("should be rejected");
    assert!(format!("{err:?}").contains("expects a `V` operand"), "got: {err:?}");
}

#[test]
fn e2e_assert_without_message_compiles() {
    let src = "fn main() {\n    assert(1 == 1)\n    print(\"ok\")\n}";
    let rs = run_oxidized(src, "assert_no_msg.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "ok");
}

#[test]
fn e2e_push_in_a_loop_appends_in_place() {
    let src = r#"
fn main() {
    let xs = [0]
    let i = 0
    while i < 5 {
        xs = push(xs, len(xs) * 10)
        i = i + 1
    }
    print(xs)
    print(len(xs))
}
"#;
    let rs = run_oxidized(src, "push_in_place.ox");
    let rust = fs::read_to_string(&rs).unwrap();
    assert!(rust.contains("items.push(__ox_item)"), "expected in-place push:\n{rust}");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "[0, 10, 20, 30, 40, 50]\n6");
}

#[test]
fn operator_chain_through_a_primitive_returning_overload_is_a_type_error() {
    let src = r#"
struct V { x: Int }
impl V { fn __add__(self, o: V) -> Int { return self.x + o.x } }
fn main() { let a = V(x: 1); print(a + a + a) }
"#;
    let err = pipeline::compile(src).expect_err("Int + V should be rejected");
    assert!(format!("{err:?}").contains("right operand"), "got: {err:?}");
}

#[test]
fn ordering_an_int_against_a_range_is_a_type_error() {
    let err = pipeline::compile("fn main() { let a: Int = 1; print(a < 1..3) }").expect_err("rejected");
    assert!(format!("{err:?}").contains("cannot order"), "got: {err:?}");
}

// ===========================
// String interpolation and tuples (roadmap phase 2)
// ===========================

#[test]
fn e2e_string_interpolation() {
    let src = r#"
struct P { x: Int }
fn f(n: Int) -> Int { return n * 2 }
fn main() {
    let name = "bob"
    let n = 3
    let p = P(x: 4)
    let xs = [1, 2, 3]
    print("hello {name}, n+1={n + 1}")
    print("p.x={p.x} f={f(3)} len={len(xs)} first={xs[0]}")
    print("{n}{n}")
    print("literal {{braces}} and {} stay")
    print("{n > 2}")
}
"#;
    let rs = run_oxidized(src, "interpolation.ox");
    let bin = rustc(&rs);
    assert_eq!(
        run_bin(&bin),
        "hello bob, n+1=4\np.x=4 f=6 len=3 first=1\n33\nliteral {braces} and {} stay\ntrue"
    );
}

#[test]
fn bad_string_interpolation_is_a_parse_error() {
    for (src, want) in [
        ("fn main() { print(\"oops {a\") }", "unclosed `{`"),
        ("fn main() { print(\"bad {1 +}\") }", "bad string interpolation"),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: {err:?}");
    }
}

#[test]
fn e2e_tuples_construct_index_destructure_and_match() {
    let src = r#"
fn pair() -> (Int, String) { return (1, "a") }
fn swap(p: (Int, Int)) -> (Int, Int) {
    let (a, b) = p
    return (b, a)
}
fn main() {
    let p = pair()
    print(p)
    print(p.0)
    print(p[1])
    let n = ((1, 2), 3)
    print(n.0.1)
    let ((a, b), c) = n
    print(a + b + c)
    let (_, z) = swap((5, 6))
    print(z)
    print((7,))
    print((1, 2) == (1, 2))
    let r = match (2, 3) { (0, _) => "zero", (x, y) => "{x}-{y}" }
    print(r)
}
"#;
    let rs = run_oxidized(src, "tuples.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "(1, a)\n1\na\n2\n6\n5\n(7,)\ntrue\n2-3");
}

#[test]
fn malformed_tuples_are_rejected() {
    for (src, want) in [
        ("fn main() { let (a, b) = (1, 2, 3) }", "tuple pattern has 2 element(s) but the value has 3"),
        ("fn main() { let t: (Int, Int) = (1, 2, 3) }", "2-element tuple type"),
        ("fn main() { match (1, 2) { (1, 2, 3) => print(1), _ => print(2) } }", "tuple pattern has 3 element(s)"),
        ("fn main() { let t = (1, 2); match t { (1, 2) => print(1), (a, b, c) => print(2) } }", "same size"),
        ("fn main() { match (1, 2) { (a, a) => print(a) } }", "bound more than once"),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}

#[test]
fn e2e_tuple_destructure_of_wrong_size_value_panics_at_runtime() {
    let src = "fn f() -> (Int, Int, Int) { return (1, 2, 3) }\nfn main() { let (a, b) = f()\n print(a) }";
    let rs = run_oxidized(src, "tuple_arity.ox");
    let bin = rustc(&rs);
    let out = pipeline::run_captured(&bin).expect("ran");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("expected a tuple of 2"));
}

#[test]
fn e2e_new_examples_run() {
    for (file, name, first) in [
        ("examples/interpolation.ox", "ex_interp.ox", "hello world!"),
        ("examples/tuples.ox", "ex_tuples.ox", "17 / 5 = 3 remainder 2"),
    ] {
        let src = fs::read_to_string(file).unwrap();
        let rs = run_oxidized(&src, name);
        let bin = rustc(&rs);
        assert!(run_bin(&bin).starts_with(first), "{file}");
    }
}

#[test]
fn generated_rust_for_the_examples_compiles_without_warnings() {
    let files = ["examples", "tests/programs"]
        .iter()
        .flat_map(|d| std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()))
        .collect::<Vec<_>>();
    for file in files {
        if file.extension().and_then(|e| e.to_str()) != Some("ox") {
            continue;
        }
        let src = fs::read_to_string(&file).unwrap();
        let name = format!("warn_{}", file.file_name().unwrap().to_str().unwrap());
        let rs = run_oxidized(&src, &name);
        let out = std::process::Command::new("rustc")
            .args(["--edition", "2021", "--crate-type", "bin", "-o"])
            .arg(rs.with_extension("bin"))
            .arg(&rs)
            .output()
            .expect("rustc");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{file:?}: {stderr}");
        assert!(!stderr.contains("warning"), "{file:?} produced warnings:\n{stderr}");
    }
}

#[test]
fn impl_method_without_self_is_a_type_error_not_a_panic() {
    let src = "struct R { w: Int }\nimpl R {\n    fn p() -> Int { return 1 }\n}\nfn main() { let r = R(w: 1)\n print(r.p()) }";
    let err = pipeline::compile(src).expect_err("rejected");
    assert!(format!("{err:?}").contains("must take `self`"), "{err:?}");
}

#[test]
fn checker_catches_programs_rustc_would_reject() {
    for (src, want) in [
        ("fn f(a: Int) -> Int { if a > 0 { return } return 1 }\nfn main() { print(f(1)) }", "bare `return`"),
        ("fn f(a) { if a > 0 { return } return 1 }\nfn main() { print(f(1)) }", "bare `return`"),
        ("fn d(n: IntInt) -> Int { return 10 / n }\nfn main() { print(d(1)) }", "unknown type `IntInt`"),
        ("fn f(n: Int) -> Int { return n(1, 2) }\nfn main() { print(f(3)) }", "cannot call `n`"),
        ("fn main() { print(print(1) == [1]) }", "produces no value"),
        ("fn main() { let x = print(1) }", "produces no value"),
        ("fn main() { let t: Foo = 1 }", "unknown type `Foo`"),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}

#[test]
fn running_a_program_without_main_is_a_clear_error() {
    let dir = std::env::temp_dir().join(format!("ox_nomain_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("nomain.ox");
    fs::write(&f, "fn helper() -> Int { return 1 }\n").unwrap();
    let err = pipeline::compile_and_run_file(&f, &dir).expect_err("no main");
    assert!(err.contains("no `fn main()`"), "{err}");
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn unit_values_are_rejected_wherever_a_value_is_needed() {
    for (src, want) in [
        ("fn lt(a, b) { a < b }\nfn main() { print(lt(1, 2)) }", "produces no value"),
        ("fn show(x) { print(x) }\nfn main() { let y = show(1) }", "produces no value"),
        ("fn main() { print().0 }", "produces no value"),
        ("fn main() { let t = (1, 2); match t { (1, 2) => (\"x\"), _ => print(\"y\") } }", "arms of this `match` disagree"),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}

#[test]
fn unit_functions_still_work_as_statements_and_values() {
    let src = r#"
fn show(x) { print(x) }
fn apply(f, x) { f(x) }
fn main() {
    show(1)
    apply(show, 2)
    let g = show
    g(3)
    match 1 { 1 => print("one"), _ => print("other") }
}
"#;
    let rs = run_oxidized(src, "unit_fns.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "1\n2\n3\none");
}

#[test]
fn returning_the_wrong_kind_of_value_is_a_type_error() {
    for src in [
        "fn f(a: String) -> String { return a == \"x\" }\nfn main() { print(f(\"x\")) }",
        "fn f(a: Int) -> Int { if a > 0 { return \"pos\" } return 1 }\nfn main() { print(f(1)) }",
        "fn f(a: Int) -> Bool { return [a] }\nfn main() { print(f(1)) }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("this `return` gives"), "{src}: {err:?}");
    }
    // Int <-> Float returns are converted, not rejected.
    assert!(pipeline::compile("fn f() -> Float { return 1 }\nfn main() { print(f()) }").is_ok());
}

#[test]
fn names_bound_inside_a_block_do_not_outlive_it() {
    for src in [
        "fn main() { let c = true\n if c { let y = 1 }\n print(y) }",
        "fn main() { for i in 0..2 { print(i) }\n print(i) }",
        "fn main() { let n = 0\n while n < 1 { let z = 5\n n = n + 1 }\n print(z) }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("undefined variable"), "{src}: {err:?}");
    }
    // ...and a later `let` of the same name is a fresh declaration.
    let src = "fn main() {\n    let c = true\n    if c { let y = 1\n print(y) }\n    let y = 2\n    print(y)\n    for i in 0..2 { print(i) }\n    let i = 9\n    print(i)\n}";
    let rs = run_oxidized(src, "block_scope.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "1\n2\n0\n1\n9");
}

#[test]
fn builtins_called_with_the_wrong_argument_count_are_type_errors() {
    for src in [
        "fn main() { print(len()) }",
        "fn main() { print(push([1])) }",
        "fn main() { print(abs(1, 2)) }",
        "fn main() { print() }",
        "fn main() { assert() }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("argument(s)"), "{src}: {err:?}");
    }
    assert!(pipeline::compile("fn main() { print(1, 2) }").is_ok());
    assert!(pipeline::compile("fn main() { assert(1 == 1, \"m\") }").is_ok());
}

#[test]
fn negating_a_non_number_is_a_type_error() {
    for src in ["fn main() { let x: Int = -\"hello\" }", "fn main() { print(-true) }", "fn main() { print(-[1]) }"] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("cannot negate"), "{src}: {err:?}");
    }
}

#[test]
fn names_reserved_by_the_generated_rust_are_rejected() {
    for src in [
        "fn main() { let loop = 1 }",
        "fn f(type) { return type }\nfn main() { print(f(1)) }",
        "fn main() { for ref in 0..2 { print(ref) } }",
        "fn main() { let Some = 3 }",
        "fn main() { let f = fn(where) { return where }\n print(f(1)) }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("reserved by the generated Rust"), "{src}: {err:?}");
    }
}

#[test]
fn user_functions_may_reuse_runtime_function_names() {
    let src = r#"
fn max(a, b) { if a > b { return a } return b }
fn len(x) { return 99 }
fn abs(x: Int) -> Int { if x < 0 { return 0 - x } return x }
fn main() {
    print(max(1, 2))
    print(len([1]))
    let f = max
    print(f(5, 3))
    print(abs(-4))
    print(min(3, 2))
}
"#;
    let rs = run_oxidized(src, "shadow_runtime_fns.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "2\n99\n5\n4\n2");
}

/// Every `tests/programs/NAME.ox` must compile, run, and print exactly
/// `tests/programs/NAME.expected`. Realistic multi-feature programs are the
/// best defence against codegen bugs the feature-sized tests miss (e.g.
/// moves of values read inside loops).
#[test]
fn e2e_program_corpus() {
    let mut names: Vec<_> = fs::read_dir("tests/programs")
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("ox"))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let mut failures = Vec::new();
    for path in names {
        let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
        let expected = fs::read_to_string(path.with_extension("expected")).unwrap();
        let src = fs::read_to_string(&path).unwrap();
        let rust = match pipeline::compile(&src) {
            Ok(r) => r,
            Err(e) => {
                failures.push(format!("{stem}: does not compile: {e}"));
                continue;
            }
        };
        let rs = work_dir().join(format!("corpus_{stem}.rs"));
        fs::write(&rs, rust).unwrap();
        let bin = work_dir().join(format!("_ox_bin_corpus_{stem}"));
        match pipeline::rustc_compile(&rs, &bin) {
            Ok(s) if s.success() => {}
            _ => {
                failures.push(format!("{stem}: rustc rejected the generated code"));
                continue;
            }
        }
        let out = pipeline::run_captured(&bin).expect("run");
        let got = String::from_utf8_lossy(&out.stdout);
        // Normalize line endings: checkouts with autocrlf store `.expected` as CRLF.
        if got.replace("\r\n", "\n").trim() != expected.replace("\r\n", "\n").trim() {
            failures.push(format!("{stem}: output differs\n--- got ---\n{got}\n--- expected ---\n{expected}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn e2e_interpolation_may_contain_string_literals() {
    let src = r#"
fn main() {
    let m = map_set(map_new(), "k", 7)
    print("v={map_get(m, "k")} s={upper("a{1}")}!")
    print("{{}} {len("héllo")}")
}
"#;
    let rs = run_oxidized(src, "interp_nested_strings.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "v=7 s=A1!\n{} 5");
}

#[test]
fn more_programs_rustc_would_reject_are_caught_by_the_checker() {
    for (src, want) in [
        ("fn main() { return(1) }", "`main` can't return a value"),
        ("fn f(xs) { return 1 / (1, 2)(xs) }\nfn main() { print(f(3)) }", "arithmetic operator"),
        (
            "struct C { n: Int }\nimpl C { fn tick(self) { self.n = self.n + 1 } }\nfn main() { let a = C(n: 1)\n let b = C(n: 2)\n print(a.tick() - b.tick()) }",
            "produces no value",
        ),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}

#[test]
fn e2e_bare_return_inside_a_closure_yields_none() {
    let src = r#"
fn main() {
    let f = fn(x) { if x > 1 { return } return x }
    print(f(5))
    print(f(0))
}
"#;
    let rs = run_oxidized(src, "closure_bare_return.ox");
    let bin = rustc(&rs);
    assert_eq!(run_bin(&bin), "None\n0");
}

#[test]
fn none_where_a_concrete_type_is_declared_is_a_type_error() {
    for src in [
        "fn f(a: Int) -> Int { return a }\nfn main() { print(f(None)) }",
        "fn main() { let x: Int = None }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("None"), "{src}: {err:?}");
    }
    // Struct-typed (and unannotated) slots may still hold None.
    assert!(pipeline::compile("struct N { v: Int }\nfn f(n: N) { print(1) }\nfn main() { f(None) }").is_ok());
}

#[test]
fn method_calls_on_receivers_of_unknown_type_are_checked() {
    for (src, want) in [
        ("struct C { n: Int }\nimpl C { fn tick(self) { self.n = self.n + 1 } }\nfn main() { let cs = [C(n: 1)]\n cs[0].tick() }", "can only be called through a variable"),
        ("struct C { n: Int }\nimpl C { fn add(self, k: Int) -> Int { return self.n + k } }\nfn f(x) { return x.add(1, 2) }\nfn main() { print(f(C(n: 1))) }", "expected 1"),
        ("fn f(x) { return x.nope() }\nfn main() { print(1) }", "no struct defines a method `nope`"),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}

#[test]
fn calling_a_missing_method_on_a_runtime_struct_panics_clearly() {
    let src = "struct A { n: Int }\nstruct B { n: Int }\nimpl A { fn hi(self) -> Int { return 1 } }\nfn call(x) { return x.hi() }\nfn main() { print(call(B(n: 1))) }";
    let rs = run_oxidized(src, "dyn_missing_method.ox");
    let bin = rustc(&rs);
    let out = pipeline::run_captured(&bin).expect("ran");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("struct `B` has no method `hi`"));
}

#[test]
fn bool_and_string_operands_are_rejected_in_arithmetic() {
    for src in [
        "fn f(x: Float) -> Float { return x * !x }\nfn main() { print(f(1.0)) }",
        "fn main() { print(1 + true) }",
        "fn main() { print(\"a\" * 2) }",
        "fn main() { print(5 - \"b\") }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("arithmetic operator"), "{src}: {err:?}");
    }
    assert!(pipeline::compile("fn main() { print(\"a\" + \"b\") }").is_ok());
}

#[test]
fn composite_values_where_a_primitive_is_declared_are_type_errors() {
    for src in [
        "struct V { x: Int }\nfn f() -> Int { return V(x: 1) }\nfn main() { print(f()) }",
        "struct V { x: Int }\nfn main() { let a: Int = V(x: 1) }",
        "struct V { x: Int }\nfn f(n: Int) -> Int { return n }\nfn main() { print(f(V(x: 1))) }",
        "fn f(n: Int) -> Int { return n }\nfn main() { print(f((1, 2))) }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("struct, enum or tuple"), "{src}: {err:?}");
    }
}

#[test]
fn match_arm_blocks_are_type_checked() {
    for (src, want) in [
        ("fn main() { let x = match 1 { 1 => { print(\"a\") }, _ => \"b\" }\n print(x) }", "disagree"),
        ("fn main() { match 1 { 1 => { let y = 2 }, _ => { print(y) } } }", "undefined variable `y`"),
        ("fn main() { match 1 { 1 => { zzz = 1 }, _ => { print(1) } } }", "undeclared variable"),
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains(want), "{src}: wanted {want:?}, got {err:?}");
    }
}

#[test]
fn assigning_a_value_of_the_wrong_kind_to_a_typed_variable_is_an_error() {
    for src in [
        "fn f(n: Int) -> Int { n = 3 || n + 1\n return n }\nfn main() { print(f(1)) }",
        "fn main() { let n: Int = 1\n n = \"s\" }",
        "fn main() { let s: String = \"a\"\n s = 5 }",
        "fn main() { let n: Int = 1\n n = None }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("cannot assign this value"), "{src}: {err:?}");
    }
    // Int -> Float widening stays legal.
    assert!(pipeline::compile("fn main() { let x: Float = 1.5\n x = 2\n print(x) }").is_ok());
}

#[test]
fn no_value_expressions_are_rejected_in_every_value_position() {
    for src in [
        "fn g(x) { print(x) }\nfn main() { let a = 1\n a = g(1) }",
        "fn g(x) { print(x) }\nfn f() { return g(1) }\nfn main() { f() }",
        "fn g(x) { print(x) }\nfn main() { if g(1) { print(2) } }",
        "fn g(x) { print(x) }\nfn main() { while g(1) { print(2) } }",
        "fn g(x) { print(x) }\nstruct S { v: Int }\nfn main() { let s = S(v: g(1)) }",
    ] {
        let err = pipeline::compile(src).expect_err(src);
        assert!(format!("{err:?}").contains("produces no value"), "{src}: {err:?}");
    }
}

#[test]
fn e2e_unbounded_recursion_is_a_readable_panic() {
    let src = r#"
fn is_even(n) {
    return is_odd(n + 1)
}

fn is_odd(n) {
    return is_even(n + 1)
}

fn main() {
    print(is_even(0))
}
"#;
    let rs = run_oxidized(src, "unbounded_recursion.ox");
    let bin = rustc(&rs);
    let out = std::process::Command::new(&bin).output().expect("binary failed to run");
    assert_eq!(out.status.code(), Some(101), "should exit via a panic, not an abort");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("recursion limit exceeded"), "stderr: {stderr}");
}

#[test]
fn e2e_deep_method_recursion_works() {
    let src = r#"
struct Counter { n: Int }

impl Counter {
    fn down(self, k) {
        if k == 0 {
            return self.n
        }
        return self.down(k - 1)
    }
}

fn main() {
    let c = Counter(n: 7)
    print(c.down(20000))
}
"#;
    let rs = run_oxidized(src, "deep_method.ox");
    let bin = rustc(&rs);
    let out = std::process::Command::new(&bin).output().expect("binary failed to run");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7");
}

#[test]
fn e2e_int_float_equality_agrees_with_ordering() {
    let src = r#"
fn main() {
    let xs = [1, 2.0]
    print(xs[0] == 1.0)
    print(xs[1] == 2)
    print(xs[0] == 2.0)
    print(xs[0] < 1.5)
}
"#;
    let rs = run_oxidized(src, "int_float_eq.ox");
    let bin = rustc(&rs);
    let out = std::process::Command::new(&bin).output().expect("binary failed to run");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "true\ntrue\nfalse\ntrue");
}

#[test]
fn call_results_keep_their_declared_category_in_arithmetic() {
    // Method and function call results were `Unknown` to the checker, so
    // these reached rustc instead of being rejected.
    let method = "struct S { x: Int }\nimpl S { fn a(self) -> Int { return 1 } }\nfn main() { let s = S(x: 1)\n print(s.a() + \"x\") }";
    let err = pipeline::compile(method).unwrap_err();
    assert!(err.contains("type error"), "error was: {err}");
    let func = "fn f() -> Float { return 1.5 }\nfn main() { print(\"n=\" + f()) }";
    let err = pipeline::compile(func).unwrap_err();
    assert!(err.contains("type error"), "error was: {err}");
    // An unannotated return type says nothing, so no false positive.
    let ok = "fn f() { return \"a\" }\nfn main() { print(f() + \"b\") }";
    assert!(pipeline::compile(ok).is_ok());
}

#[test]
fn comparison_methods_must_return_bool_not_mutate_and_take_their_own_struct() {
    let wrap = |method: &str| {
        format!("struct S {{ n: Int }}\nstruct T {{ n: Int }}\nimpl S {{ {method} }}\nfn main() {{ print(S(n: 1) == S(n: 1)) }}")
    };
    let cases = [
        ("fn __eq__(self, other: S) { return true }", "-> Bool"),
        ("fn __lt__(self, other: S) -> Int { return 1 }", "-> Bool"),
        ("fn __eq__(self, other: T) -> Bool { return true }", "must be `S`"),
        ("fn __lt__(self, other: S) -> Bool { self.n = 2 return true }", "can't change `self`"),
        ("fn __eq__(self) -> Bool { return true }", "exactly 2"),
    ];
    for (method, want) in cases {
        let err = pipeline::compile(&wrap(method)).unwrap_err();
        assert!(err.contains(want), "{method}: error was: {err}");
    }
    assert!(pipeline::compile(&wrap("fn __eq__(self, other: S) -> Bool { return self.n == other.n }")).is_ok());
    assert!(pipeline::compile(&wrap("fn __lt__(self, other) -> Bool { return self.n < other.n }")).is_ok());
}

#[test]
fn int_and_float_order_by_value() {
    let src = "fn main() { print(1 < 0.5) print(0.5 < 1) print(3 > 2.5) print(2 <= 2.0) }";
    let rs = run_oxidized(src, "int_float_order.ox");
    let got = run_bin(&rustc(&rs));
    assert_eq!(got, "false\ntrue\ntrue\ntrue");
}

#[test]
fn trait_bounds_are_enforced_at_calls_and_in_bodies() {
    let prelude = "trait Shape { fn area(self) -> Float }\ntrait Named { fn name(self) -> String }\n\
                   struct Sq { s: Float }\nstruct Tri { b: Float }\n\
                   impl Shape for Sq { fn area(self) -> Float { return self.s * self.s } }\n\
                   impl Named for Tri { fn name(self) -> String { return \"tri\" } }\n";
    let cases = [
        // (program tail, expected error fragment — or "" for success)
        ("fn f<T: Shape>(x: T) -> Float { return x.area() }\nfn main() { print(f(Tri(b: 1.0))) }", "doesn't implement trait `Shape`"),
        ("fn f<T: Shape>(x: T) -> Float { return x.area() }\nfn main() { print(f(3)) }", "can't implement a trait"),
        ("fn f<T: Shape>(x: T) -> Float { return x.area() }\nfn main() { print(f(Sq(s: 2.0))) }", ""),
        ("fn f<T: Shape>(x: T) -> String { return x.name() }\nfn main() { print(f(Sq(s: 2.0))) }", "none of them declares a method `name`"),
        ("fn f<T: Shape + Named>(x: T) -> String { return x.name() }\nfn main() { print(\"ok\") }", ""),
        ("fn f<T: Shape>(x: T) -> Float { return x.area(1) }\nfn main() { print(\"ok\") }", "trait declares 0"),
        ("fn f<T: Nope>(x: T) { print(1) }\nfn main() { print(\"ok\") }", "undefined trait `Nope`"),
        ("fn g<U: Named>(x: U) -> String { return x.name() }\nfn f<T: Shape>(x: T) -> String { return g(x) }\nfn main() { print(\"ok\") }", "not `Named`"),
        ("fn f<T: Shape>(x: T) -> Float { let x = Tri(b: 1.0)\n return x.b }\nfn main() { print(\"ok\") }", ""),
        ("struct W<T: Shape> { v: T }\nfn main() { print(\"ok\") }", ""),
        ("impl Sq { fn m<T: Shape>(self, x: T) -> Float { return 1.0 } }\nfn main() { print(\"ok\") }", ""),
        // An argument of unknown type is not rejected at the call.
        ("fn f<T: Shape>(x: T) -> Float { return x.area() }\nfn g(y) { return f(y) }\nfn main() { print(g(Sq(s: 2.0))) }", ""),
    ];
    for (tail, want) in cases {
        let result = pipeline::check_only(&format!("{prelude}{tail}"));
        if want.is_empty() {
            assert!(result.is_ok(), "{tail}\nunexpected error: {result:?}");
        } else {
            let err = result.expect_err(tail);
            assert!(err.contains(want), "{tail}\nerror was: {err}");
        }
    }
}

#[test]
fn generic_function_calls_methods_on_a_type_parameter_value() {
    // `x: T` is not a struct named `T`: the method is found at runtime.
    let src = "trait Shape { fn area(self) -> Float }\nstruct Sq { s: Float }\n\
               impl Shape for Sq { fn area(self) -> Float { return self.s * self.s } }\n\
               fn f<T>(x: T) { return x.area() }\nfn main() { print(f(Sq(s: 3.0))) }";
    let rs = run_oxidized(src, "generic_method_call.ox");
    assert_eq!(run_bin(&rustc(&rs)), "9.0");
}
