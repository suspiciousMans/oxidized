// Regression tests for two rough edges found in the October 2026 bug hunt:
// 1. a `{` meant literally in a string (JSON text, `"{\"a\": 1}"`) opened an
//    interpolation and failed with a bare "unterminated string";
// 2. `sum` of a list mixing Ints and Floats panicked in `+`.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn ox(cmd: &str, src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join("ox_brace_sum_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_brace_sum.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(cmd).arg(&path).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn runs_with(src: &str, want: &str) {
    let (ok, out, err) = ox("run", src);
    assert!(ok, "stderr: {}", err.chars().take(800).collect::<String>());
    assert_eq!(out, want);
}

fn rejected_with(src: &str, fragment: &str) {
    let (ok, _, err) = ox("check", src);
    assert!(!ok, "expected a compile error containing {fragment:?}");
    assert!(err.contains(fragment), "error was: {}", err.chars().take(800).collect::<String>());
}

#[test]
fn escaped_quote_inside_an_interpolation_names_the_brace() {
    rejected_with(
        "fn main() {\n    print(is_err(json_parse(\"{\\\"a\\\":}\")))\n}\n",
        "write `{{` and `}}` for literal braces",
    );
}

#[test]
fn unterminated_string_after_an_interpolation_names_the_brace() {
    rejected_with("fn main() {\n    print(\"{a} and more\n}\n", "write `{{` for a literal brace");
}

#[test]
fn plain_unterminated_string_is_unchanged() {
    let (ok, _, err) = ox("check", "fn main() {\n    print(\"abc\n}\n");
    assert!(!ok);
    assert!(err.contains("unterminated string") && !err.contains("interpolation"), "error was: {err}");
}

#[test]
fn doubled_braces_and_nested_strings_still_work() {
    runs_with(
        "fn main() {\n    let m = {\"k\": \"v\"}\n    print(unwrap(json_parse(\"{{\\\"a\\\": 1}}\"))[\"a\"], \"<{m[\"k\"]}>\")\n}\n",
        "1 <v>\n",
    );
}

#[test]
fn sum_mixes_ints_and_floats() {
    runs_with(
        "fn main() {\n    print(sum([1, 2.5]), sum([0.5, 1, 2]), sum([1, 2]), sum([]))\n}\n",
        "3.5 3.5 3 0\n",
    );
}

#[test]
fn sum_still_rejects_non_numbers_mixed_with_numbers() {
    let (ok, _, err) = ox("run", "fn main() {\n    print(sum([1, \"a\"]))\n}\n");
    assert!(!ok);
    assert!(err.contains("type error"), "error was: {}", err.chars().take(800).collect::<String>());
}
