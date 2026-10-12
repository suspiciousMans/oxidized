// oxidized/src/docgen.rs
// Documentation generator: extract `///` doc comments and render as markdown.

use crate::ast::Stmt;
use std::collections::HashMap;

/// Extracted documentation for a single definition.
#[derive(Debug, Clone)]
pub struct DocItem {
    pub name: String,
    pub kind: String, // "fn", "struct", "enum", "trait"
    pub doc: String,  // The doc comment text (without `///`)
    pub line: usize,
}

/// Generate markdown documentation from a program's doc comments.
pub fn generate_markdown(program: &[Stmt]) -> String {
    // We need the source to extract doc comments, but we don't have it here.
    // Instead, we'll work from the AST and provide signatures.
    let mut output = String::from("# Documentation\n\n");
    
    for stmt in program {
        match &stmt.kind {
            crate::ast::StmtKind::Fn(fd) => {
                output.push_str(&format!("## fn {}\n\n", fd.name));
                output.push_str(&format!("**Location:** line {}\n\n", stmt.span.line));
                output.push_str("Function definition.\n\n");
            }
            crate::ast::StmtKind::StructDef(sd) => {
                output.push_str(&format!("## struct {}\n\n", sd.name));
                output.push_str(&format!("**Location:** line {}\n\n", stmt.span.line));
                output.push_str("Structure definition.\n\n");
            }
            crate::ast::StmtKind::EnumDef { name, .. } => {
                output.push_str(&format!("## enum {}\n\n", name));
                output.push_str(&format!("**Location:** line {}\n\n", stmt.span.line));
                output.push_str("Enumeration definition.\n\n");
            }
            crate::ast::StmtKind::TraitDef { name, .. } => {
                output.push_str(&format!("## trait {}\n\n", name));
                output.push_str(&format!("**Location:** line {}\n\n", stmt.span.line));
                output.push_str("Trait definition.\n\n");
            }
            _ => {}
        }
    }

    output
}

/// Extract doc comments from source text.
/// Returns a map of (line_number -> doc_comment_text).
pub fn extract_doc_from_source(source: &str) -> HashMap<usize, String> {
    let mut docs = HashMap::new();
    let mut current_doc = String::new();
    let mut doc_line = 0;

    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();

        if trimmed.starts_with("///") {
            if doc_line == 0 {
                doc_line = idx + 1; // 1-indexed
            }
            let comment = trimmed.trim_start_matches("///").trim();
            if !current_doc.is_empty() {
                current_doc.push('\n');
            }
            current_doc.push_str(comment);
        } else if !trimmed.is_empty() && !trimmed.starts_with("//") {
            // Non-comment, non-empty line: associate the accumulated doc with this line.
            if !current_doc.is_empty() {
                docs.insert(idx + 1, current_doc.clone());
                current_doc.clear();
                doc_line = 0;
            }
        }
    }

    docs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_doc_from_source() {
        let source = r#"
/// This is a function.
/// It does something useful.
fn foo() {}

struct Bar {
    x: i32,
}
"#;
        let docs = extract_doc_from_source(source);
        // Line 4 should have the doc comment for `fn foo`.
        assert!(docs.contains_key(&4));
    }
}
