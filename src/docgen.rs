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

/// Generate markdown documentation: one section per top-level fn/struct/enum/
/// trait, with its signature line and any `///` comment lines directly above.
pub fn generate_markdown(program: &[Stmt], source: &str) -> String {
    let docs = extract_doc_from_source(source);
    let lines: Vec<&str> = source.lines().collect();
    let mut output = String::from("# Documentation

");
    // (kind, name, 1-based line) of everything to document, in source order.
    let mut entries: Vec<(&str, String, usize)> = Vec::new();
    for (i, stmt) in program.iter().enumerate() {
        match &stmt.kind {
            crate::ast::StmtKind::Fn(fd) => entries.push(("fn", fd.name.clone(), stmt.span.line)),
            crate::ast::StmtKind::StructDef(sd) => entries.push(("struct", sd.name.clone(), stmt.span.line)),
            crate::ast::StmtKind::EnumDef { name, .. } => entries.push(("enum", name.clone(), stmt.span.line)),
            crate::ast::StmtKind::TraitDef { name, .. } => entries.push(("trait", name.clone(), stmt.span.line)),
            crate::ast::StmtKind::ImplBlock { struct_name, methods }
            | crate::ast::StmtKind::ImplTraitFor { struct_name, methods, .. } => {
                // Methods carry no position of their own: find each `fn name(`
                // between the `impl` line and the next top-level item.
                let first = stmt.span.line;
                let last = program.get(i + 1).map_or(lines.len() + 1, |n| n.span.line);
                for m in methods {
                    let needle = format!("fn {}", m.name);
                    let found = (first..last).find(|&l| {
                        lines.get(l.wrapping_sub(1)).is_some_and(|text| {
                            let t = text.trim_start();
                            t.starts_with(&needle) && t[needle.len()..].trim_start().starts_with(['(', '<'])
                        })
                    });
                    if let Some(line) = found {
                        entries.push(("method", format!("{}.{}", struct_name, m.name), line));
                    }
                }
            }
            _ => {}
        }
    }
    for (kind, name, line) in entries {
        output.push_str(&format!("## {} {}

", kind, name));
        if let Some(l) = lines.get(line.wrapping_sub(1)) {
            let sig = l.trim().trim_end_matches('{').trim_end();
            output.push_str(&format!("```
{}
```

", sig));
        }
        if let Some(d) = docs.get(&line) {
            output.push_str(d);
            output.push_str("

");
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
