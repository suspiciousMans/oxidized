// tests/json_diagnostics_test.rs
// Test the `oxidized check --json` feature.

use std::process::Command;

#[test]
fn test_json_diagnostics_on_valid_file() {
    let mut cmd = Command::new("./target/release/oxidized");
    cmd.args(&["check", "hello.ox", "--json"]);
    let output = cmd.output().expect("failed to run oxidized");
    
    // Valid file should produce empty diagnostics list
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"diagnostics\""));
    assert!(stdout.contains("[]") || stdout.contains("\"diagnostics\": []"));
}

#[test]
fn test_json_output_structure() {
    // Create a test file with an error
    let test_code = "fn main() { let x = undefined; }";
    std::fs::write("test_invalid_check.ox", test_code)
        .expect("failed to write test file");
    
    let mut cmd = Command::new("./target/release/oxidized");
    cmd.args(&["check", "test_invalid_check.ox", "--json"]);
    let output = cmd.output().expect("failed to run oxidized");
    
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Should be valid JSON
    assert!(stdout.contains("{"));
    assert!(stdout.contains("\"file\":"));
    assert!(stdout.contains("\"severity\":"));
    
    // Cleanup
    std::fs::remove_file("test_invalid_check.ox").ok();
}
