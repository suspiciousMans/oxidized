// tests/json_diagnostics_test.rs
// Test the `oxidized check --json` feature.
//
// These drive the binary cargo just built (`CARGO_BIN_EXE_oxidized`) on files
// in a private temp directory: they used to run `./target/release/oxidized`
// on a `hello.ox` in the working directory, which only worked when the tests
// were started from the repo root after a release build.

use std::path::PathBuf;
use std::process::Command;

fn check_json(name: &str, source: &str) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("ox_json_diag_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("failed to create temp dir");
    let file = dir.join(name);
    std::fs::write(&file, source).expect("failed to write test file");
    let output = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(&file)
        .arg("--json")
        .output()
        .expect("failed to run oxidized");
    std::fs::remove_file(&file).ok();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn test_json_diagnostics_on_valid_file() {
    let stdout = check_json("valid_check.ox", "fn main() { print(\"hello\") }\n");
    // Valid file should produce empty diagnostics list
    assert!(stdout.contains("\"diagnostics\""), "{stdout}");
    assert!(stdout.contains("[]") || stdout.contains("\"diagnostics\": []"), "{stdout}");
}

#[test]
fn test_json_output_structure() {
    let stdout = check_json("invalid_check.ox", "fn main() { let x = undefined; }");
    // Should be valid JSON
    assert!(stdout.contains("{"), "{stdout}");
    assert!(stdout.contains("\"file\":"), "{stdout}");
    assert!(stdout.contains("\"severity\":"), "{stdout}");
}
