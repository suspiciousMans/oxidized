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
    let mut output = String::from("# Documentation\n\n");
    let items = extract_doc_comments(program);

    for item in items {
        output.push_str(&format!("## {}\n\n", item.name));
        output.push_str(&format!("**Kind:** {}\n\n", item.kind));
        output.push_str(&format!("{}\n\n", item.doc));
    }

    output
}

/// Extract doc comments from function/struct/enum/trait definitions.
fn extract_doc_comments(program: &[Stmt]) -> Vec<DocItem> {
    let mut items = Vec::new();

    // Build a map of doc comments from the source.
    // NOTE: The real implementation would parse the source text to find
    // `///` comments and associate them with the following definition.
    // For now, we'll generate from AST names alone.

    for stmt in program {
        match &stmt.kind {
            crate::ast::StmtKind::Fn(fd) => {
                items.push(DocItem {
                    name: fd.name.clone(),
                    kind: "function".to_string(),
                    doc: "TODO: extract doc comments from source".to_string(),
                    line: stmt.span.line,
                });
            }
            crate::ast::StmtKind::StructDef(sd) => {
                items.push(DocItem {
                    name: sd.name.clone(),
                    kind: "struct".to_string(),
                    doc: "TODO: extract doc comments from source".to_string(),
                    line: stmt.span.line,
                });
            }
            crate::ast::StmtKind::EnumDef { name, .. } => {
                items.push(DocItem {
                    name: name.clone(),
                    kind: "enum".to_string(),
                    doc: "TODO: extract doc comments from source".to_string(),
                    line: stmt.span.line,
                });
            }
            crate::ast::StmtKind::TraitDef { name, .. } => {
                items.push(DocItem {
                    name: name.clone(),
                    kind: "trait".to_string(),
                    doc: "TODO: extract doc comments from source".to_string(),
                    line: stmt.span.line,
                });
            }
            _ => {}
        }
    }

    items
}

/// Extract doc comments directly from source text.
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
