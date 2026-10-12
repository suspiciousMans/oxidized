// oxidized/src/diagnostics.rs
// Machine-readable JSON diagnostic output: file, line, col, end col, severity, message.

use crate::json::JsonValue;
use std::collections::BTreeMap;

/// A single diagnostic (error, warning, or note).
#[derive(Debug, Clone)]
pub struct Diagnostic {
    /// The file path (or empty string for stdin/unknown).
    pub file: String,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub col: usize,
    /// End column (1-based); 0 if unknown.
    pub end_col: usize,
    /// "error", "warning", "note".
    pub severity: String,
    /// The diagnostic message.
    pub message: String,
}

/// A collection of diagnostics from a single check pass.
#[derive(Debug, Clone)]
pub struct DiagnosticReport {
    pub diagnostics: Vec<Diagnostic>,
}

impl DiagnosticReport {
    pub fn new() -> Self {
        DiagnosticReport {
            diagnostics: Vec::new(),
        }
    }

    pub fn add(&mut self, diag: Diagnostic) {
        self.diagnostics.push(diag);
    }

    pub fn to_json(&self) -> Result<String, String> {
        let mut diags_array = Vec::new();
        for d in &self.diagnostics {
            let mut diag_obj = BTreeMap::new();
            diag_obj.insert("file".to_string(), JsonValue::String(d.file.clone()));
            diag_obj.insert("line".to_string(), JsonValue::Number(d.line as f64));
            diag_obj.insert("col".to_string(), JsonValue::Number(d.col as f64));
            if d.end_col > 0 {
                diag_obj.insert("end_col".to_string(), JsonValue::Number(d.end_col as f64));
            }
            diag_obj.insert("severity".to_string(), JsonValue::String(d.severity.clone()));
            diag_obj.insert("message".to_string(), JsonValue::String(d.message.clone()));
            diags_array.push(JsonValue::Object(diag_obj));
        }

        let mut report_obj = BTreeMap::new();
        report_obj.insert("diagnostics".to_string(), JsonValue::Array(diags_array));
        let report_val = JsonValue::Object(report_obj);
        Ok(report_val.pretty_print(2))
    }
}

/// Parse an error string and extract diagnostics.
/// Errors from the compiler are typically formatted as:
///   "type error: ... at line X, col Y"
/// or
///   "parse error: ..."
/// This function does a best-effort extraction of structured info.
pub fn diagnostics_from_error(error: &str, file: &str) -> DiagnosticReport {
    let mut report = DiagnosticReport::new();

    // Each line in the error string might represent a diagnostic.
    for line in error.lines() {
        let (severity, rest) = if line.contains("type error:") {
            ("error", line.trim_start_matches("type error:").trim())
        } else if line.contains("parse error:") {
            ("error", line.trim_start_matches("parse error:").trim())
        } else if line.contains("lex error:") {
            ("error", line.trim_start_matches("lex error:").trim())
        } else {
            continue;
        };

        // Try to extract line/col from messages like "... at line 5, col 10"
        let (message, line_num, col_num) = extract_location(rest);

        report.add(Diagnostic {
            file: file.to_string(),
            line: line_num,
            col: col_num,
            end_col: 0,
            severity: severity.to_string(),
            message: message.to_string(),
        });
    }

    // If no diagnostics were extracted, create one generic error.
    if report.diagnostics.is_empty() {
        report.add(Diagnostic {
            file: file.to_string(),
            line: 1,
            col: 1,
            end_col: 0,
            severity: "error".to_string(),
            message: error.to_string(),
        });
    }

    report
}

/// Extract location info from error messages.
/// Patterns:
///   "message at line X, col Y" -> ("message", X, Y)
///   "... — in /path/to/file.ox" -> keep line/col from earlier
fn extract_location(msg: &str) -> (&str, usize, usize) {
    // Look for " at line N, col M" suffix
    if let Some(at_idx) = msg.rfind(" at line ") {
        let after_at = &msg[at_idx + 9..];
        if let Some(comma_idx) = after_at.find(", col ") {
            let line_str = &after_at[..comma_idx];
            let col_str = &after_at[comma_idx + 6..];

            if let (Ok(line), Ok(col)) = (line_str.parse::<usize>(), col_str.parse::<usize>()) {
                let before_at = &msg[..at_idx];
                return (before_at, line, col);
            }
        }
    }

    // No location found; default to 1,1.
    (msg, 1, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_location() {
        let (msg, line, col) = extract_location("undefined variable at line 5, col 10");
        assert_eq!(msg, "undefined variable");
        assert_eq!(line, 5);
        assert_eq!(col, 10);
    }

    #[test]
    fn test_diagnostics_from_error() {
        let error = "type error: undefined variable at line 3, col 7";
        let report = diagnostics_from_error(error, "test.ox");
        assert_eq!(report.diagnostics.len(), 1);
        let diag = &report.diagnostics[0];
        assert_eq!(diag.file, "test.ox");
        assert_eq!(diag.line, 3);
        assert_eq!(diag.col, 7);
        assert_eq!(diag.severity, "error");
    }
}
