// tests/edges_tests.rs — the "rough edges" stream: qualified names across aliased
// imports, trait bounds on structs/methods, generic impl blocks, default-method
// checking, immediately-invoked lambdas.

use std::fs;
use std::path::PathBuf;

use oxidized::pipeline;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("ox_edges").join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Compiles a single-source program, runs it, returns trimmed stdout.
fn run_src(src: &str, name: &str) -> String {
    let d = dir(name);
    let rust = pipeline::compile(src).unwrap_or_else(|e| panic!("does not compile: {e}"));
    build_and_run(&d, &rust, name)
}

fn build_and_run(d: &PathBuf, rust: &str, name: &str) -> String {
    let rs = d.join(format!("{name}.rs"));
    fs::write(&rs, rust).unwrap();
    let bin = d.join(format!("_ox_bin_{name}"));
    let status = pipeline::rustc_compile(&rs, &bin).expect("rustc");
    assert!(status.success(), "rustc rejected the generated code");
    let out = pipeline::run_captured(&bin).expect("run");
    assert!(out.status.success(), "program failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Multi-file program: `files` are written into a fresh dir, `main.ox` is compiled.
fn run_files(files: &[(&str, &str)], name: &str) -> String {
    let d = dir(name);
    for (f, src) in files {
        fs::write(d.join(f), src).unwrap();
    }
    let rust = pipeline::compile_file(&d.join("main.ox")).unwrap_or_else(|e| panic!("does not compile: {e}"));
    build_and_run(&d, &rust, name)
}

fn files_err(files: &[(&str, &str)], name: &str) -> String {
    let d = dir(name);
    for (f, src) in files {
        fs::write(d.join(f), src).unwrap();
    }
    pipeline::compile_file(&d.join("main.ox")).expect_err("should be rejected")
}

fn src_err(src: &str) -> String {
    pipeline::compile(src).expect_err("should be rejected")
}

// ---------------------------------------------------------------------------
// (a) qualified trait / struct names in impl headers, bounds and annotations
// ---------------------------------------------------------------------------

const GREET_LIB: &str = r#"
trait Greeter {
    fn greet(self) -> String
    fn twice(self) -> String { return self.greet() + self.greet() }
}
struct Pt { x: Int }
fn mk(x: Int) -> Pt { return Pt(x: x) }
fn show<T: Greeter>(t: T) -> String { return t.greet() }
impl Greeter for Pt {
    fn greet(self) -> String { return "pt" + str(self.x) }
}
"#;

#[test]
fn a_impl_of_an_aliased_trait_for_a_local_struct() {
    let main = r#"
import "lib.ox" as g
struct P { n: Int }
impl g::Greeter for P {
    fn greet(self) -> String { return "hi" + str(self.n) }
}
fn main() {
    let p = P(n: 1)
    print(p.greet())
    print(p.twice())
}
"#;
    assert_eq!(run_files(&[("lib.ox", GREET_LIB), ("main.ox", main)], "a_impl"), "hi1\nhi1hi1");
}

#[test]
fn a_qualified_struct_use_keeps_working_and_aliased_impls_in_the_lib() {
    let main = r#"
import "lib.ox" as g
fn main() {
    let q = g::Pt(x: 3)
    print(q.greet())
    print(g::mk(4).greet())
    print(g::show(q))
}
"#;
    assert_eq!(run_files(&[("lib.ox", GREET_LIB), ("main.ox", main)], "a_use"), "pt3\npt4\npt3");
}

#[test]
fn a_qualified_names_in_annotations_and_bounds() {
    let main = r#"
import "lib.ox" as g
struct P { n: Int }
impl g::Greeter for P {
    fn greet(self) -> String { return "p" + str(self.n) }
}
fn loud<T: g::Greeter>(t: T) -> String { return upper(t.greet()) }
fn ident(p: g::Pt) -> g::Pt { return p }
fn main() {
    let q: g::Pt = g::mk(2)
    print(ident(q).greet())
    print(loud(P(n: 7)))
    print(loud(q))
    print(g::show(P(n: 8)))
}
"#;
    assert_eq!(run_files(&[("lib.ox", GREET_LIB), ("main.ox", main)], "a_ann"), "pt2\nP7\nPT2\np8");
}

#[test]
fn a_unknown_aliased_trait_is_a_clear_error() {
    let main = r#"
import "lib.ox" as g
struct P { n: Int }
impl g::Nope for P {
    fn greet(self) -> String { return "x" }
}
fn main() { print(P(n: 1).greet()) }
"#;
    let e = files_err(&[("lib.ox", GREET_LIB), ("main.ox", main)], "a_unknown");
    assert!(e.contains("g::Nope"), "{e}");
}

#[test]
fn a_bound_with_an_aliased_trait_rejects_a_non_implementor() {
    let main = r#"
import "lib.ox" as g
struct Q { n: Int }
fn loud<T: g::Greeter>(t: T) -> String { return t.greet() }
fn main() { print(loud(Q(n: 1))) }
"#;
    let e = files_err(&[("lib.ox", GREET_LIB), ("main.ox", main)], "a_nonimpl");
    assert!(e.contains("Greeter"), "{e}");
}

#[test]
fn a_bounds_inside_the_aliased_file_are_qualified_with_it() {
    // lib.ox's own `show<T: Greeter>` must keep resolving `Greeter` after the
    // alias renames the trait.
    let main = r#"
import "lib.ox" as g
fn main() { print(g::show(g::mk(9))) }
"#;
    assert_eq!(run_files(&[("lib.ox", GREET_LIB), ("main.ox", main)], "a_libbound"), "pt9");
}

// ---------------------------------------------------------------------------
// (b) trait bounds on struct type parameters and on methods' own type parameters
// ---------------------------------------------------------------------------

const SHAPES: &str = r#"
trait Shape { fn area(self) -> Float }
struct Sq { s: Float }
struct Tri { b: Float }
impl Shape for Sq { fn area(self) -> Float { return self.s * self.s } }
"#;

#[test]
fn b_bounded_struct_accepts_an_implementor_and_runs() {
    let src = format!("{SHAPES}
struct Wrapper<T: Shape> {{ v: T, tag: String }}
fn main() {{
    let w = Wrapper(v: Sq(s: 3.0), tag: \"a\")
    print(w.tag)
    print(w.v.area())
}}
");
    assert_eq!(run_src(&src, "b_struct_ok"), "a\n9.0");
}

#[test]
fn b_bounded_struct_rejects_a_non_implementor() {
    let src = format!("{SHAPES}
struct Wrapper<T: Shape> {{ v: T }}
fn main() {{ let w = Wrapper(v: Tri(b: 1.0))\n print(\"x\") }}
");
    let e = src_err(&src);
    assert!(e.contains("Wrapper") && e.contains("doesn't implement trait `Shape`"), "{e}");
}

#[test]
fn b_bounded_struct_rejects_a_primitive() {
    let src = format!("{SHAPES}
struct Wrapper<T: Shape> {{ v: T }}
fn main() {{ let w = Wrapper(v: 3)\n print(\"x\") }}
");
    let e = src_err(&src);
    assert!(e.contains("can't implement a trait"), "{e}");
}

#[test]
fn b_bounded_struct_with_undefined_trait_is_an_error() {
    let e = src_err("struct W<T: Nope> { v: T }\nfn main() { print(1) }");
    assert!(e.contains("undefined trait `Nope`"), "{e}");
}

#[test]
fn b_bounded_method_type_parameter_is_enforced() {
    let ok = format!("{SHAPES}
struct Acc {{ total: Float }}
impl Acc {{
    fn add<T: Shape>(self, x: T) -> Float {{ return self.total + x.area() }}
}}
fn main() {{ let a = Acc(total: 1.0)\n print(a.add(Sq(s: 2.0))) }}
");
    assert_eq!(run_src(&ok, "b_method_ok"), "5.0");
    let bad = format!("{SHAPES}
struct Acc {{ total: Float }}
impl Acc {{
    fn add<T: Shape>(self, x: T) -> Float {{ return self.total + x.area() }}
}}
fn main() {{ let a = Acc(total: 1.0)\n print(a.add(Tri(b: 2.0))) }}
");
    let e = src_err(&bad);
    assert!(e.contains("doesn't implement trait `Shape`") && e.contains("add"), "{e}");
}

#[test]
fn b_bounded_method_body_only_sees_the_bound_methods() {
    let bad = format!("{SHAPES}
struct Acc {{ total: Float }}
impl Acc {{
    fn add<T: Shape>(self, x: T) -> Float {{ return x.nope() }}
}}
fn main() {{ print(1) }}
");
    let e = src_err(&bad);
    assert!(e.contains("none of them declares a method `nope`"), "{e}");
}

#[test]
fn b_method_bound_on_undefined_trait_is_an_error() {
    let e = src_err("struct A { n: Int }\nimpl A { fn m<T: Nope>(self, x: T) -> Int { return 1 } }\nfn main() { print(1) }");
    assert!(e.contains("undefined trait `Nope`"), "{e}");
}

// ---------------------------------------------------------------------------
// (c) generic impl blocks and methods with their own type parameters
// ---------------------------------------------------------------------------

#[test]
fn c_generic_impl_block_and_method_type_params_run() {
    let src = r#"
struct Wrapper<T> { v: T }
impl Wrapper<T> {
    fn get(self) -> T { return self.v }
    fn or_else(self, other: T) -> T { return other }
    fn pair<U>(self, u: U) -> U { return u }
}
fn main() {
    let w = Wrapper(v: 5)
    print(w.get())
    print(w.or_else(9))
    print(w.pair("s"))
    let s = Wrapper(v: "str")
    print(s.get())
}
"#;
    assert_eq!(run_src(src, "c_run"), "5\n9\ns\nstr");
}

#[test]
fn c_generic_impl_trait_for() {
    let src = r#"
trait Show { fn show(self) -> String }
struct Box2<T> { v: T }
impl Show for Box2<T> {
    fn show(self) -> String { return "<" + str(self.v) + ">" }
}
fn main() { print(Box2(v: 4).show()) }
"#;
    assert_eq!(run_src(src, "c_trait"), "<4>");
}

#[test]
fn c_impl_generic_param_is_consistency_checked_per_call() {
    let src = r#"
struct Wrapper<T> { v: T }
impl Wrapper<T> {
    fn both(self, a: T, b: T) -> T { return a }
}
fn main() { let w = Wrapper(v: 1)
 print(w.both(1, "x")) }
"#;
    let e = src_err(src);
    assert!(e.contains("both"), "{e}");
}

#[test]
fn c_method_generic_param_must_be_declared_somewhere() {
    let src = r#"
struct Wrapper<T> { v: T }
impl Wrapper<T> {
    fn get(self) -> Q { return self.v }
}
fn main() { print(1) }
"#;
    let e = src_err(src);
    assert!(e.contains("Q"), "{e}");
}

#[test]
fn c_impl_header_bounds_are_enforced_at_calls() {
    let src = format!("{SHAPES}
struct Holder<T> {{ v: T }}
impl Holder<T: Shape> {{
    fn put(self, x: T) -> Float {{ return x.area() }}
}}
fn main() {{ let h = Holder(v: 1)\n print(h.put(Tri(b: 1.0))) }}
");
    let e = src_err(&src);
    assert!(e.contains("doesn't implement trait `Shape`"), "{e}");
}

// ---------------------------------------------------------------------------
// (d) default-method bodies are checked once, against the trait alone
// ---------------------------------------------------------------------------

#[test]
fn d_uninherited_default_body_is_still_checked() {
    // The only impl overrides `twice`, so no copy of the default ever exists.
    let src = r#"
trait T {
    fn base(self) -> Int
    fn twice(self) -> Int { return undefined_name + self.base() }
}
struct S { n: Int }
impl T for S {
    fn base(self) -> Int { return self.n }
    fn twice(self) -> Int { return 2 }
}
fn main() { print(S(n: 1).twice()) }
"#;
    let e = src_err(src);
    assert!(e.contains("undefined_name"), "{e}");
}

#[test]
fn d_trait_with_no_impls_has_its_default_checked() {
    let src = r#"
trait T {
    fn base(self) -> Int
    fn twice(self) -> Int { return self.missing() }
}
fn main() { print(1) }
"#;
    let e = src_err(src);
    assert!(e.contains("missing"), "{e}");
}

#[test]
fn d_error_in_inherited_default_is_reported_once_for_many_impls() {
    let src = r#"
trait T {
    fn base(self) -> Int
    fn twice(self) -> Int { return undefined_name }
}
struct A { n: Int }
struct B { n: Int }
struct C { n: Int }
impl T for A { fn base(self) -> Int { return 1 } }
impl T for B { fn base(self) -> Int { return 2 } }
impl T for C { fn base(self) -> Int { return 3 } }
fn main() { print(A(n: 1).twice()) }
"#;
    let e = src_err(src);
    assert_eq!(e.matches("undefined variable").count(), 1, "{e}");
}

#[test]
fn d_default_may_call_declared_and_other_default_methods() {
    let src = r#"
trait T {
    fn base(self) -> Int
    fn twice(self) -> Int { return self.base() * 2 }
    fn quad(self) -> Int { return self.twice() * 2 }
}
struct A { n: Int }
impl T for A { fn base(self) -> Int { return self.n } }
fn main() { print(A(n: 3).quad()) }
"#;
    assert_eq!(run_src(src, "d_ok"), "12");
}

#[test]
fn d_default_calling_a_method_the_trait_does_not_declare_is_rejected() {
    let src = r#"
trait T {
    fn base(self) -> Int
    fn twice(self) -> Int { return self.extra() }
}
struct A { n: Int }
impl T for A {
    fn base(self) -> Int { return self.n }
}
impl A { fn extra(self) -> Int { return 1 } }
fn main() { print(A(n: 3).twice()) }
"#;
    let e = src_err(src);
    assert!(e.contains("extra"), "{e}");
}

// ---------------------------------------------------------------------------
// (f) immediately-invoked lambdas
// ---------------------------------------------------------------------------

#[test]
fn f_immediately_invoked_lambda() {
    let src = r#"
fn main() {
    let a = (fn(x) { return x + 1 })(5)
    print(a)
    let k = 10
    print((fn(x, y) { return x * y + k })(3, 4))
    print((fn() { return "hi" })())
}
"#;
    assert_eq!(run_src(src, "f_iil"), "6\n22\nhi");
}

#[test]
fn g_empty_branch_of_a_value_if_is_rejected() {
    let e = src_err("fn main() {\n let x = 5\n print((if x > 3 { x } else { }) * 2)\n}\n");
    assert!(e.contains("else` block, but it is empty"), "{e}");
    let e = src_err("fn main() {\n let x = 5\n print((if x > 3 { } else { 1 }) * 2)\n}\n");
    assert!(e.contains("`then` block, but it is empty"), "{e}");
}
