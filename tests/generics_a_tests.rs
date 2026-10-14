// Tests for STEP A: Generics on structs/enums/methods
// Using the same pattern as other integration tests

#[test]
fn generic_struct_with_type_annotation() {
    check_success(
        r#"
struct Pair<A, B> {
    first: A,
    second: B,
}

fn main() {
    let p: Pair<Int, String> = Pair(first: 1, second: "hello")
}
"#,
        "generics_a1",
    );
}

#[test]
fn generic_enum_definition() {
    check_success(
        r#"
enum Tree<T> {
    Leaf,
    Node(T, Box<Tree<T>>),
}

fn main() {
    let t = Tree::Leaf()
}
"#,
        "generics_a2",
    );
}

#[test]
fn generic_method_return() {
    check_success(
        r#"
struct Pair<A, B> {
    first: A,
    second: B,
}

impl<A, B> Pair<A, B> {
    fn swap(self) -> Pair<B, A> {
        return Pair(first: self.second, second: self.first)
    }
}

fn main() {
    let p = Pair(first: 1, second: "hello")
    let q = p.swap()
}
"#,
        "generics_a3",
    );
}

fn check_success(src: &str, name: &str) {
    let temp_file = format!("{}/{}.ox", std::env::temp_dir().display(), name);
    std::fs::write(&temp_file, src).expect("write temp");
    // The built binary itself, not whatever `oxidized` is on PATH (CI has none).
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(&temp_file)
        .output()
        .expect("run oxidized");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let _ = std::fs::remove_file(&temp_file);
    assert!(
        stderr.is_empty() || !stderr.contains("error"),
        "Expected success but got: {}",
        stderr
    );
}
