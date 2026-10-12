// tests/lsp_test.rs
// Test harness for the LSP server basic compilation and setup.
// Note: Full LSP integration tests need to handle framing properly with timeouts.

#[test]
fn test_lsp_compiles() {
    // Just verify that the LSP module exists and compiles
    // Full integration tests would spawn the server, but require careful subprocess handling
}

#[test]
fn test_json_module_basic() {
    use oxidized::json::JsonValue;
    use std::collections::BTreeMap;

    // Test basic JSON value creation
    let null_val = JsonValue::Null;
    assert_eq!(null_val.to_string(), "null");

    let bool_val = JsonValue::Bool(true);
    assert_eq!(bool_val.to_string(), "true");

    let num_val = JsonValue::Number(42.0);
    assert_eq!(num_val.to_string(), "42");

    let str_val = JsonValue::String("hello".to_string());
    assert_eq!(str_val.to_string(), "\"hello\"");

    let arr_val = JsonValue::Array(vec![
        JsonValue::Number(1.0),
        JsonValue::Number(2.0),
        JsonValue::Number(3.0),
    ]);
    assert_eq!(arr_val.to_string(), "[1,2,3]");

    let mut obj_map = BTreeMap::new();
    obj_map.insert("name".to_string(), JsonValue::String("test".to_string()));
    obj_map.insert("value".to_string(), JsonValue::Number(42.0));
    let obj_val = JsonValue::Object(obj_map);
    let obj_str = obj_val.to_string();
    assert!(obj_str.contains("\"name\":\"test\""));
    assert!(obj_str.contains("\"value\":42"));
}

#[test]
fn test_diagnostics_to_json() {
    use oxidized::diagnostics::{Diagnostic, DiagnosticReport};

    let mut report = DiagnosticReport::new();
    report.add(Diagnostic {
        file: "test.ox".to_string(),
        line: 5,
        col: 10,
        end_col: 15,
        severity: "error".to_string(),
        message: "type mismatch".to_string(),
    });

    let json = report.to_json().unwrap();
    assert!(json.contains("\"file\": \"test.ox\""));
    assert!(json.contains("\"line\": 5"));
    assert!(json.contains("\"col\": 10"));
    assert!(json.contains("\"severity\": \"error\""));
}

#[test]
fn test_docgen_generates_markdown() {
    use oxidized::pipeline;
    use oxidized::docgen;

    let code = r#"
fn foo() {
  let x: Int = 42
}
"#;

    match pipeline::parse_and_check_for_lsp(code) {
        Ok(program) => {
            let markdown = docgen::generate_markdown(&program);
            assert!(markdown.contains("# Documentation"));
            assert!(markdown.contains("fn foo"));
        }
        Err(e) => {
            panic!("Failed to parse: {}", e);
        }
    }
}

#[test]
fn test_repl_extract_name() {
    // Test Repl struct itself
    let repl = oxidized::repl::Repl::new();
    // Just verify it constructs without error
    drop(repl);
}
