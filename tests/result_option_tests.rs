// Tests for STEP B: Typed Result<T, E> and Option<T>

#[test]
fn result_type_annotation() {
    check_success(
        r#"
fn safe_divide(a: Int, b: Int) -> Result<Int, String> {
    if b == 0 {
        return Err("division by zero")
    }
    return Ok(a / b)
}

fn main() {
    let r = safe_divide(10, 2)
}
"#,
        "result_annotation",
    );
}

#[test]
fn result_match_exhaustive() {
    check_success(
        r#"
fn main() {
    let r: Result<Int, String> = Ok(42)
    let v = match r {
        Ok(x) => x,
        Err(e) => 0,
    }
    print(v)
}
"#,
        "result_exhaustive",
    );
}

#[test]
fn option_type_annotation() {
    check_success(
        r#"
fn find_first(items: List) -> Option<Int> {
    if len(items) > 0 {
        return Some(items[0])
    }
    return None()
}

fn main() {
    let opt = find_first([1, 2, 3])
}
"#,
        "option_annotation",
    );
}

#[test]
fn option_match_exhaustive() {
    check_success(
        r#"
fn main() {
    let opt: Option<Int> = Some(42)
    let v = match opt {
        Some(x) => x,
        None() => 0,
    }
    print(v)
}
"#,
        "option_exhaustive",
    );
}

fn check_success(src: &str, name: &str) {
    let temp_file = format!("{}/{}.ox", std::env::temp_dir().display(), name);
    std::fs::write(&temp_file, src).expect("write temp");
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
