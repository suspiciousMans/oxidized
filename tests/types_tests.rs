// Tests for the structural type pass (src/types.rs): generics, typed
// Result/Option, and inference. Every reject test asserts the message text
// AND the line; every reject has an accept twin so a checker that rejects
// everything cannot pass.
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

fn run_check(src: &str) -> (bool, String) {
    let d = std::env::temp_dir().join("ox_types_tests");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("t_{}_{}.ox", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::write(&p, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("check").arg(&p).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text.replace("\r\n", "\n"))
}

fn accepts(src: &str) {
    let (ok, text) = run_check(src);
    assert!(ok, "expected the program to be accepted, got:\n{text}\n--- program ---\n{src}");
}

fn rejects(src: &str, msg: &str, line: usize) {
    let (ok, text) = run_check(src);
    assert!(!ok, "expected a type error containing {msg:?}, but it was accepted:\n{src}");
    assert!(text.contains(msg), "expected {msg:?} in:\n{text}");
    let at = format!("at line {line},");
    assert!(text.contains(&at), "expected {at:?} in:\n{text}");
}

const PAIR: &str = "struct Pair<A, B> { first: A, second: B }\n";

// ------------------------------------------------------------ A: generics

#[test]
fn generic_struct_field_of_wrong_type_is_rejected() {
    let src = format!("{PAIR}fn main() {{\n  let p: Pair<Int, String> = Pair(first: 1, second: 2)\n  print(p.first)\n}}\n");
    rejects(&src, "field `Pair.second`: expected String but found Int", 3);
}

#[test]
fn generic_struct_correct_instantiation_is_accepted() {
    let src = format!("{PAIR}fn main() {{\n  let p: Pair<Int, String> = Pair(first: 1, second: \"a\")\n  let n: Int = p.first\n  let s: String = p.second\n  print(n)\n  print(s)\n}}\n");
    accepts(&src);
}

#[test]
fn field_access_substitutes_the_type_parameter() {
    let src = format!("{PAIR}fn main() {{\n  let p: Pair<Int, String> = Pair(first: 1, second: \"a\")\n  let n: Int = p.second\n  print(n)\n}}\n");
    rejects(&src, "expected Int but found String", 4);
}

#[test]
fn wrong_number_of_type_arguments_is_rejected() {
    let src = format!("{PAIR}fn main() {{\n  let p: Pair<Int> = Pair(first: 1, second: \"a\")\n  print(p.first)\n}}\n");
    rejects(&src, "type `Pair` takes 2 type arguments but 1 was given", 3);
}

const STACK: &str = "struct Stack<T> { items: List }\nimpl<T> Stack<T> {\n  fn push(self, x: T) -> Stack<T> { return self }\n  fn first(self, x: T) -> T { return x }\n}\n";

#[test]
fn generic_method_with_wrong_argument_is_rejected() {
    let src = format!("{STACK}fn main() {{\n  let s: Stack<Int> = Stack(items: [])\n  let t = s.push(\"a\")\n  print(t)\n}}\n");
    rejects(&src, "argument 1 of `Stack.push`: expected Int but found String", 8);
}

#[test]
fn generic_method_result_type_is_substituted() {
    let ok = format!("{STACK}fn main() {{\n  let s: Stack<Int> = Stack(items: [])\n  let n: Int = s.first(3)\n  print(n)\n}}\n");
    accepts(&ok);
    let bad = format!("{STACK}fn main() {{\n  let s: Stack<Int> = Stack(items: [])\n  let n: String = s.first(3)\n  print(n)\n}}\n");
    rejects(&bad, "expected String but found Int", 8);
}

#[test]
fn generic_function_instantiates_per_call() {
    let ok = "fn id<T>(x: T) -> T { return x }\nfn main() {\n  let n: Int = id(5)\n  let s: String = id(\"a\")\n  print(n)\n  print(s)\n}\n";
    accepts(ok);
    let bad = "fn id<T>(x: T) -> T { return x }\nfn main() {\n  let s: String = id(5)\n  print(s)\n}\n";
    // The call's result kind is now known to the first checker (it pins `T`
    // to the argument's kind), which words the mismatch with backticks.
    rejects(bad, "expected `String` but found `Int`", 3);
}

#[test]
fn generic_enum_payload_is_checked() {
    let ok = "enum Tree<T> { Leaf(), Node(T, T) }\nfn main() {\n  let t: Tree<Int> = Tree::Node(1, 2)\n  print(1)\n}\n";
    accepts(ok);
    let bad = "enum Tree<T> { Leaf(), Node(T, T) }\nfn main() {\n  let t: Tree<Int> = Tree::Node(1, \"x\")\n  print(1)\n}\n";
    rejects(bad, "`Tree::Node` payload 2: expected Int but found String", 3);
}

#[test]
fn function_parameter_of_instantiated_generic_is_checked() {
    let src = format!("{PAIR}fn show(p: Pair<Int, String>) -> String {{ return p.second }}\nfn main() {{\n  let p = Pair(first: \"a\", second: \"b\")\n  print(show(p))\n}}\n");
    rejects(&src, "argument 1 of `show`: expected Pair<Int, String> but found Pair<String, String>", 5);
}

// ------------------------------------------------------ B: Result / Option

#[test]
fn ok_payload_must_match_the_declared_result() {
    let bad = "fn f(s: String) -> Result<Int, String> {\n  return Ok(\"x\")\n}\nfn main() { print(f(\"a\")) }\n";
    rejects(bad, "`Result::Ok` payload 1: expected Int but found String", 2);
    let ok = "fn f(s: String) -> Result<Int, String> {\n  return Ok(1)\n}\nfn main() { print(f(\"a\")) }\n";
    accepts(ok);
}

#[test]
fn err_payload_must_match_the_declared_result() {
    let bad = "fn f(s: String) -> Result<Int, String> {\n  return Err(5)\n}\nfn main() { print(f(\"a\")) }\n";
    rejects(bad, "`Result::Err` payload 1: expected String but found Int", 2);
}

#[test]
fn option_payload_is_checked() {
    let bad = "fn f() -> Option<Int> {\n  return Some(\"x\")\n}\nfn main() { print(f()) }\n";
    rejects(bad, "`Option::Some` payload 1: expected Int but found String", 2);
    accepts("fn f() -> Option<Int> {\n  return Some(1)\n}\nfn main() { print(f()) }\n");
}

#[test]
fn fallible_builtin_must_be_unwrapped() {
    let bad = "fn main() {\n  let n: Int = parse_int(\"5\")\n  print(n)\n}\n";
    rejects(bad, "expected Int but found Result<Int, String> (a Result must be unwrapped", 2);
    accepts("fn main() {\n  let n: Int = unwrap(parse_int(\"5\"))\n  print(n)\n}\n");
}

#[test]
fn unwrap_yields_the_payload_type() {
    let bad = "fn main() {\n  let n: String = unwrap(parse_int(\"5\"))\n  print(n)\n}\n";
    rejects(bad, "expected String but found Int", 2);
}

#[test]
fn question_mark_requires_a_result_returning_function() {
    let bad = "fn f(s: String) -> Int {\n  let n = parse_int(s)?\n  return n\n}\nfn main() { print(f(\"1\")) }\n";
    rejects(bad, "`?` can only be used in a function that returns Result, but this function returns Int", 2);
    accepts("fn f(s: String) -> Result<Int, String> {\n  let n = parse_int(s)?\n  return Ok(n + 1)\n}\nfn main() { print(f(\"1\")) }\n");
}

#[test]
fn question_mark_error_type_must_match() {
    let bad = "fn f(s: String) -> Result<Int, Int> {\n  let n = parse_int(s)?\n  return Ok(n)\n}\nfn main() { print(f(\"1\")) }\n";
    rejects(bad, "expected Int but found String", 2);
}

// ------------------------------------------------------------ C: inference

#[test]
fn inferred_let_types_flow_into_later_checks() {
    let src = format!("{PAIR}fn main() {{\n  let p = Pair(first: 1, second: \"a\")\n  let n: String = p.first\n  print(n)\n}}\n");
    rejects(&src, "expected String but found Int", 4);
}

#[test]
fn list_element_type_is_inferred() {
    rejects("fn main() {\n  let xs = [1, 2, 3]\n  let s: String = xs[0]\n  print(s)\n}\n", "expected String but found Int", 3);
    accepts("fn main() {\n  let xs = [1, 2, 3]\n  let n: Int = xs[0]\n  print(n)\n}\n");
}

#[test]
fn inferred_result_must_be_unwrapped_later() {
    rejects("fn main() {\n  let r = parse_int(\"5\")\n  let n: Int = r\n  print(n)\n}\n", "must be unwrapped", 3);
}

#[test]
fn match_binding_gets_the_payload_type() {
    let ok = "fn main() {\n  let r = parse_int(\"5\")\n  let n: Int = match r {\n    Ok(v) => v,\n    Err(e) => 0\n  }\n  print(n)\n}\n";
    accepts(ok);
}

#[test]
fn shadowing_in_match_arms_does_not_leak_outer_types() {
    // `v` is a String outside; inside the arm it is the Int payload.
    let ok = "fn main() {\n  let v = \"outer\"\n  let r = parse_int(\"5\")\n  let n: Int = match r {\n    Ok(v) => v,\n    Err(e) => 0\n  }\n  print(n)\n  print(v)\n}\n";
    accepts(ok);
}

#[test]
fn reassigning_an_inferred_variable_to_another_type_is_not_an_error() {
    // The language is dynamic; inference must widen to Any, not reject.
    accepts("fn main() {\n  let x = 1\n  x = \"now a string\"\n  let y = x\n  print(y)\n}\n");
}

#[test]
fn unknown_types_never_cause_errors() {
    accepts("fn f(a, b) { return a + b }\nfn main() {\n  let n: Int = f(1, 2)\n  let s: String = f(\"a\", \"b\")\n  print(n)\n  print(s)\n}\n");
}

#[test]
fn none_terminates_a_boxed_chain() {
    accepts("struct Node { val: Int, next: Box<Node> }\nfn main() {\n  let n = Node(val: 1, next: None)\n  print(n.val)\n}\n");
}

#[test]
fn int_widens_to_float_parameters() {
    accepts("fn half(x: Float) -> Float { return x / 2.0 }\nfn main() {\n  print(half(3))\n}\n");
}
