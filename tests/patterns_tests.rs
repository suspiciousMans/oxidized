// Nested patterns, struct-style enum variants, match guards and the
// coverage checker built on them (src/patterns.rs).

use std::fs;
use std::path::PathBuf;

use oxidized::pipeline;

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_patterns");
    fs::create_dir_all(&d).ok();
    d
}

/// Compiles and runs `src`, returning its trimmed stdout.
fn run(name: &str, src: &str) -> String {
    let rs = pipeline::compile(src).unwrap_or_else(|e| panic!("{name}: compile failed: {e}"));
    let dir = work_dir();
    let path = dir.join(format!("{name}.rs"));
    fs::write(&path, rs).unwrap();
    let bin = dir.join(format!("_bin_{name}"));
    assert!(pipeline::rustc_compile(&path, &bin).unwrap().success(), "{name}: rustc failed");
    let out = pipeline::run_captured(&bin).unwrap();
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn err(src: &str) -> String {
    pipeline::check_only(src).expect_err("expected a diagnostic")
}

fn ok(src: &str) {
    if let Err(e) = pipeline::check_only(src) {
        panic!("expected program to check, got: {e}");
    }
}

const SHAPES: &str = "
struct Point { x: Int, y: Int }
enum Shape { Circle(Int), Rect(Point, Int), Empty }
enum Opt { Some(Pair), Nothing }
enum Pair { One(Int), Two(Int, Int) }
";

#[test]
fn struct_pattern_inside_variant() {
    let src = format!(
        "{SHAPES}
fn f(s: Shape) {{
    return match s {{
        Shape::Rect(Point(x, y), w) => x + y + w,
        Shape::Circle(r) => r,
        Shape::Empty() => 0
    }}
}}
fn main() {{
    print(f(Shape::Rect(Point(x: 1, y: 2), 10)))
    print(f(Shape::Circle(4)))
    print(f(Shape::Empty()))
}}"
    );
    assert_eq!(run("struct_in_variant", &src), "13\n4\n0");
}

#[test]
fn struct_pattern_by_field_name_and_rest() {
    let src = format!(
        "{SHAPES}
fn main() {{
    let p = Point(x: 3, y: 9)
    let a = match p {{ Point {{ y, .. }} => y }}
    let b = match p {{ Point {{ x: 3, y }} => y + 1, Point {{ x, y }} => x }}
    print(a)
    print(b)
}}"
    );
    assert_eq!(run("struct_by_name", &src), "9\n10");
}

#[test]
fn nested_variant_in_variant() {
    let src = format!(
        "{SHAPES}
fn f(o: Opt) {{
    return match o {{
        Opt::Some(Pair::Two(a, b)) => a * 10 + b,
        Opt::Some(Pair::One(a)) => a,
        Opt::Nothing() => 0 - 1
    }}
}}
fn main() {{
    print(f(Opt::Some(Pair::Two(4, 2))))
    print(f(Opt::Some(Pair::One(7))))
    print(f(Opt::Nothing()))
}}"
    );
    assert_eq!(run("nested_variant", &src), "42\n7\n-1");
}

#[test]
fn literal_wildcard_and_tuple_subpatterns() {
    let src = "
enum Msg { Move(Int, Int), Say(String), Pt((Int, Int), Bool) }
fn f(m: Msg) {
    return match m {
        Msg::Move(0, _) => \"vertical-zero\",
        Msg::Move(_, 0) => \"horizontal-zero\",
        Msg::Move(_, _) => \"move\",
        Msg::Say(\"hi\") => \"greeting\",
        Msg::Say(_) => \"say\",
        Msg::Pt((a, 0), true) => \"axis {a}\",
        Msg::Pt(_, _) => \"pt\"
    }
}
fn main() {
    print(f(Msg::Move(0, 5)))
    print(f(Msg::Move(3, 0)))
    print(f(Msg::Move(3, 4)))
    print(f(Msg::Say(\"hi\")))
    print(f(Msg::Say(\"yo\")))
    print(f(Msg::Pt((8, 0), true)))
    print(f(Msg::Pt((8, 1), true)))
}";
    assert_eq!(
        run("literal_sub", src),
        "vertical-zero\nhorizontal-zero\nmove\ngreeting\nsay\naxis 8\npt"
    );
}

#[test]
fn tuple_scrutinee_with_variant_patterns() {
    let src = "
enum Pair { One(Int), Two(Int, Int) }
fn main() {
    let t = (Pair::Two(1, 2), 0)
    let r = match t {
        (Pair::One(a), _) => a,
        (Pair::Two(a, b), 0) => a + b,
        (Pair::Two(_, _), _) => 99
    }
    print(r)
}";
    assert_eq!(run("tuple_variant", src), "3");
}

#[test]
fn negative_literal_patterns() {
    let src = "
fn sign(n) { return match n { -1 => \"minus one\", 0 => \"zero\", _ => \"other\" } }
fn main() { print(sign(-1)) print(sign(0)) print(sign(5)) }";
    assert_eq!(run("neg_lit", src), "minus one\nzero\nother");
}

#[test]
fn struct_style_variants_construct_and_match() {
    let src = "
enum Ev { Click { x: Int, y: Int }, Key { code: Int, shift: Bool }, Quit }
fn describe(e: Ev) {
    return match e {
        Ev::Click { x, y: 0 } => \"click on the axis at {x}\",
        Ev::Click { x, y } => \"click {x},{y}\",
        Ev::Key { code, shift: true } => \"SHIFT {code}\",
        Ev::Key { code, .. } => \"key {code}\",
        Ev::Quit() => \"quit\"
    }
}
fn main() {
    print(describe(Ev::Click(y: 0, x: 5)))
    print(describe(Ev::Click(x: 1, y: 2)))
    print(describe(Ev::Key(code: 65, shift: true)))
    print(describe(Ev::Key(code: 66, shift: false)))
    print(describe(Ev::Quit()))
    print(Ev::Click(x: 1, y: 2))
}";
    assert_eq!(
        run("struct_variants", src),
        "click on the axis at 5\nclick 1,2\nSHIFT 65\nkey 66\nquit\nClick(1, 2)"
    );
}

#[test]
fn guards_fall_through_to_later_arms() {
    let src = "
enum T { A(Int), B }
fn f(t: T) {
    return match t {
        T::A(n) if n > 10 => \"big\",
        T::A(n) if n > 5 => \"medium\",
        T::A(_) => \"small\",
        T::B() => \"b\"
    }
}
fn g(n: Int) {
    let limit = 3
    return match n { x if x > limit => x, _ => 0 }
}
fn main() {
    print(f(T::A(11)))
    print(f(T::A(6)))
    print(f(T::A(1)))
    print(f(T::B()))
    print(g(9))
    print(g(2))
}";
    assert_eq!(run("guards", src), "big\nmedium\nsmall\nb\n9\n0");
}

#[test]
fn guard_may_reference_captured_names_in_a_lambda() {
    let src = "
fn main() {
    let lim = 2
    let f = fn(n) { return match n { k if k > lim => \"over\", _ => \"under\" } }
    print(f(5))
    print(f(1))
}";
    assert_eq!(run("guard_lambda", src), "over\nunder");
}

#[test]
fn expression_tree_corpus_program_checks() {
    let src = fs::read_to_string("tests/programs/patterns_expr_tree.ox").unwrap();
    ok(&src);
}

// ---------------------------------------------------------------- errors

#[test]
fn same_name_bound_twice_is_an_error() {
    let e = err(&format!(
        "{SHAPES}fn main() {{ let s = Shape::Rect(Point(x: 1, y: 2), 3)
 print(match s {{ Shape::Rect(Point(a, a), _) => a, _ => 0 }}) }}"
    ));
    assert!(e.contains("`a` is bound more than once"), "{e}");
    let e = err("fn main() { print(match (1, 2) { (a, a) => a }) }");
    assert!(e.contains("`a` is bound more than once"), "{e}");
}

#[test]
fn underscore_may_repeat() {
    ok(&format!(
        "{SHAPES}fn f(p: Pair) {{ return match p {{ Pair::Two(_, _) => 1, Pair::One(_) => 2 }} }} fn main() {{ print(f(Pair::One(1))) }}"
    ));
}

#[test]
fn nested_arity_and_variant_errors() {
    let e = err(&format!(
        "{SHAPES}fn f(o: Opt) {{ return match o {{ Opt::Some(Pair::Two(a)) => a, Opt::Some(_) => 1, Opt::Nothing() => 0 }} }} fn main() {{ print(1) }}"
    ));
    assert!(e.contains("`Two` has 1 sub-pattern(s), but the variant has 2"), "{e}");
    let e = err(&format!(
        "{SHAPES}fn f(o: Opt) {{ return match o {{ Opt::Some(Pair::Three(a)) => a, _ => 0 }} }} fn main() {{ print(1) }}"
    ));
    assert!(e.contains("enum `Pair` has no variant `Three`"), "{e}");
}

#[test]
fn literal_pattern_of_wrong_type_is_an_error() {
    let e = err("enum M { Say(String) } fn f(m: M) { return match m { M::Say(3) => 1, M::Say(_) => 2 } } fn main() { print(1) }");
    assert!(e.contains("can never match a value of type `String`"), "{e}");
}

#[test]
fn nested_exhaustiveness_reports_the_missing_case() {
    let e = err(&format!(
        "{SHAPES}fn f(o: Opt) {{ return match o {{ Opt::Some(Pair::One(a)) => a, Opt::Nothing() => 0 }} }} fn main() {{ print(1) }}"
    ));
    assert!(e.contains("not exhaustive"), "{e}");
    assert!(e.contains("Opt::Some(Pair::Two(_, _))"), "{e}");
}

#[test]
fn nested_literals_need_a_fallback() {
    let e = err("enum P { Two(Int, Int) } fn f(p: P) { return match p { P::Two(0, b) => b } } fn main() { print(1) }");
    assert!(e.contains("not exhaustive"), "{e}");
    ok("enum P { Two(Int, Int) } fn f(p: P) { return match p { P::Two(0, b) => b, P::Two(a, _) => a } } fn main() { print(1) }");
}

#[test]
fn guarded_arms_do_not_count_towards_exhaustiveness() {
    let e = err("enum T { A(Int), B } fn f(t: T) { return match t { T::A(n) if n > 1 => 1, T::B() => 0 } } fn main() { print(1) }");
    assert!(e.contains("not exhaustive") && e.contains("T::A(_)"), "{e}");
}

#[test]
fn flat_exhaustiveness_message_is_unchanged() {
    let e = err("enum T { A(Int), B, C } fn f(t: T) { return match t { T::A(n) => n } } fn main() { print(1) }");
    assert!(e.contains("missing variant(s): B, C"), "{e}");
}

#[test]
fn exhaustive_nested_without_wildcard_is_accepted() {
    ok(&format!(
        "{SHAPES}fn f(o: Opt) {{ return match o {{ Opt::Some(Pair::One(a)) => a, Opt::Some(Pair::Two(a, b)) => a + b, Opt::Nothing() => 0 }} }} fn main() {{ print(1) }}"
    ));
    // Bool literals inside a payload are a finite domain.
    ok("enum F { Flag(Bool) } fn f(x: F) { return match x { F::Flag(true) => 1, F::Flag(false) => 0 } } fn main() { print(1) }");
}

#[test]
fn unreachable_and_duplicate_arms_are_reported() {
    let e = err("enum T { A(Int), B } fn f(t: T) { return match t { T::A(a) => a, T::A(b) => b, T::B() => 0 } } fn main() { print(1) }");
    assert!(e.contains("match arm 2 is unreachable") && e.contains("repeats an earlier arm"), "{e}");
    let e = err("fn main() { print(match 3 { _ => 1, 3 => 2 }) }");
    assert!(e.contains("match arm 2 is unreachable"), "{e}");
}

#[test]
fn struct_variant_construction_errors() {
    let base = "enum Ev { Click { x: Int, y: Int }, Pos(Int) } ";
    let e = err(&format!("{base}fn main() {{ print(Ev::Click(x: 1)) }}"));
    assert!(e.contains("missing field `y`"), "{e}");
    let e = err(&format!("{base}fn main() {{ print(Ev::Click(x: 1, y: 2, z: 3)) }}"));
    assert!(e.contains("no field `z`"), "{e}");
    let e = err(&format!("{base}fn main() {{ print(Ev::Click(x: 1, x: 2, y: 3)) }}"));
    assert!(e.contains("given twice"), "{e}");
    let e = err(&format!("{base}fn main() {{ print(Ev::Click(1, 2)) }}"));
    assert!(e.contains("has named fields"), "{e}");
    let e = err(&format!("{base}fn main() {{ print(Ev::Pos(v: 1)) }}"));
    assert!(e.contains("positional payload"), "{e}");
}

#[test]
fn struct_variant_pattern_errors() {
    let base = "enum Ev { Click { x: Int, y: Int }, Pos(Int) } ";
    let e = err(&format!("{base}fn f(e: Ev) {{ return match e {{ Ev::Click {{ x }} => x, _ => 0 }} }} fn main() {{ print(1) }}"));
    assert!(e.contains("missing field `y`") && e.contains("`..`"), "{e}");
    let e = err(&format!("{base}fn f(e: Ev) {{ return match e {{ Ev::Click {{ x, q, .. }} => x, _ => 0 }} }} fn main() {{ print(1) }}"));
    assert!(e.contains("no field `q`"), "{e}");
    let e = err(&format!("{base}fn f(e: Ev) {{ return match e {{ Ev::Pos {{ v }} => v, _ => 0 }} }} fn main() {{ print(1) }}"));
    assert!(e.contains("positional payload"), "{e}");
    let e = err(&format!("{base}fn f(e: Ev) {{ return match e {{ Ev::Nope {{ v }} => v, _ => 0 }} }} fn main() {{ print(1) }}"));
    assert!(e.contains("no variant `Nope`"), "{e}");
}

#[test]
fn malformed_syntax_has_its_own_diagnostics() {
    let e = err("enum Ev { Click { } } fn main() { print(1) }");
    assert!(e.contains("needs at least one field"), "{e}");
    let e = err("enum Ev { Click { x: Int, x: Int } } fn main() { print(1) }");
    assert!(e.contains("declares field `x` twice"), "{e}");
    let e = err("enum E { A { x: Int } } fn main() { print(match E::A(x: 1) { E::A { x, x } => 1 }) }");
    assert!(e.contains("appears twice"), "{e}");
    let e = err("fn main() { print(match 1 { - => 1, _ => 2 }) }");
    assert!(e.contains("expected a number after `-`"), "{e}");
}

#[test]
fn guard_must_be_boolean() {
    let e = err("fn main() { print(match 1 { n if 3 => n, _ => 0 }) }");
    assert!(e.contains("guard") && e.contains("Bool"), "{e}");
}

#[test]
fn unknown_scrutinee_type_is_never_flagged() {
    // No wildcard, but nothing is known statically: still accepted, as before.
    ok("enum T { A(Int), B } fn f(t) { return match t { T::A(n) => n, T::B() => 0 } } fn main() { print(f(T::B())) }");
}
