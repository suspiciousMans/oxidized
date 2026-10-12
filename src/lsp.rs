// oxidized/src/lsp.rs
// Language Server Protocol implementation for oxidized.
// Speaks JSON-RPC 2.0 over stdio with Content-Length framing.
// Supports: initialize, textDocument/didOpen, textDocument/didChange, textDocument/didSave,
// textDocument/publishDiagnostics, textDocument/formatting, textDocument/documentSymbol,
// shutdown, exit.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use std::sync::Mutex;

/// In-memory document store (URI -> source code).
lazy_static::lazy_static! {
    static ref DOCUMENTS: Mutex<HashMap<String, String>> = Mutex::new(HashMap::new());
}

/// LSP server state machine.
pub struct LanguageServer {
    /// Whether the server has been initialized.
    initialized: bool,
}

impl LanguageServer {
    pub fn new() -> Self {
        LanguageServer {
            initialized: false,
        }
    }

    /// Main LSP loop: read framed JSON-RPC messages, process them, send responses.
    pub fn run(&mut self) -> io::Result<()> {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let mut stdout = io::stdout();

        loop {
            // Read Content-Length header.
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line)?;
                if line == "\r\n" {
                    break; // End of headers
                }
                headers.push_str(&line);
            }

            let content_length: usize = headers
                .lines()
                .find_map(|h| {
                    if h.starts_with("Content-Length:") {
                        h.trim_start_matches("Content-Length:").trim().parse().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);

            if content_length == 0 {
                continue; // Malformed; skip
            }

            // Read the JSON body.
            let mut buf = vec![0u8; content_length];
            reader.read_exact(&mut buf)?;
            let message = String::from_utf8_lossy(&buf);
            let msg: Value = match serde_json::from_str(&message) {
                Ok(v) => v,
                Err(_) => {
                    eprintln!("LSP: malformed JSON");
                    continue;
                }
            };

            let response = self.handle_message(&msg);

            // Only send a response if one was generated.
            if let Some(resp) = response {
                let resp_str = resp.to_string();
                let resp_bytes = resp_str.as_bytes();
                let header = format!("Content-Length: {}\r\n\r\n", resp_bytes.len());
                stdout.write_all(header.as_bytes())?;
                stdout.write_all(resp_bytes)?;
                stdout.flush()?;

                // Check for shutdown.
                if msg.get("method").and_then(|m| m.as_str()) == Some("shutdown") {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Dispatch a message to the appropriate handler.
    fn handle_message(&mut self, msg: &Value) -> Option<Value> {
        let method = msg.get("method")?.as_str()?;
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        let result = match method {
            "initialize" => Some(self.handle_initialize(&params)),
            "textDocument/didOpen" => {
                self.handle_did_open(&params);
                None
            }
            "textDocument/didChange" => {
                self.handle_did_change(&params);
                None
            }
            "textDocument/didSave" => {
                self.handle_did_save(&params);
                None
            }
            "textDocument/formatting" => Some(self.handle_formatting(&params)),
            "textDocument/documentSymbol" => Some(self.handle_document_symbol(&params)),
            "shutdown" => Some(json!(null)),
            "exit" => {
                std::process::exit(0);
            }
            _ => Some(json!(null)), // Unknown method
        };

        result.map(|res| {
            if let Some(id) = id {
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": res
                })
            } else {
                // A notification; no response needed.
                json!({
                    "jsonrpc": "2.0",
                    "method": method,
                    "params": params
                })
            }
        })
    }

    /// Initialize the server.
    fn handle_initialize(&mut self, _params: &Value) -> Value {
        self.initialized = true;
        json!({
            "capabilities": {
                "textDocumentSync": 2, // Full document sync
                "documentFormattingProvider": true,
                "documentSymbolProvider": true,
            }
        })
    }

    /// Store an opened document.
    fn handle_did_open(&self, params: &Value) {
        if let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        {
            if let Some(text) = params
                .get("textDocument")
                .and_then(|td| td.get("text"))
                .and_then(|t| t.as_str())
            {
                let mut docs = DOCUMENTS.lock().unwrap();
                docs.insert(uri.to_string(), text.to_string());

                // Immediately publish diagnostics for this document.
                self.publish_diagnostics(uri, text);
            }
        }
    }

    /// Update an opened document.
    fn handle_did_change(&self, params: &Value) {
        if let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        {
            if let Some(changes) = params.get("contentChanges").and_then(|c| c.as_array()) {
                if let Some(change) = changes.last() {
                    if let Some(text) = change.get("text").and_then(|t| t.as_str()) {
                        let mut docs = DOCUMENTS.lock().unwrap();
                        docs.insert(uri.to_string(), text.to_string());
                        self.publish_diagnostics(uri, text);
                    }
                }
            }
        }
    }

    /// Triggered on save; re-check the document.
    fn handle_did_save(&self, params: &Value) {
        if let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        {
            let docs = DOCUMENTS.lock().unwrap();
            if let Some(text) = docs.get(uri) {
                self.publish_diagnostics(uri, text);
            }
        }
    }

    /// Publish diagnostics for a document (as a notification).
    fn publish_diagnostics(&self, uri: &str, source: &str) {
        // Use the pipeline to check the source.
        let diags = match crate::pipeline::check_only(source) {
            Ok(()) => Vec::new(),
            Err(e) => {
                let report = crate::diagnostics::diagnostics_from_error(&e, uri);
                report
                    .diagnostics
                    .into_iter()
                    .map(|d| {
                        json!({
                            "range": {
                                "start": { "line": d.line.saturating_sub(1), "character": d.col.saturating_sub(1) },
                                "end": { "line": d.line.saturating_sub(1), "character": d.col }
                            },
                            "severity": if d.severity == "error" { 1 } else { 2 },
                            "message": d.message,
                        })
                    })
                    .collect()
            }
        };

        // Send the publishDiagnostics notification to the client.
        let notification = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": diags
            }
        });

        let notif_str = notification.to_string();
        let notif_bytes = notif_str.as_bytes();
        let header = format!("Content-Length: {}\r\n\r\n", notif_bytes.len());
        let mut stdout = io::stdout();
        stdout.write_all(header.as_bytes()).ok();
        stdout.write_all(notif_bytes).ok();
        stdout.flush().ok();
    }

    /// Format a document.
    fn handle_formatting(&self, params: &Value) -> Value {
        if let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        {
            let docs = DOCUMENTS.lock().unwrap();
            if let Some(text) = docs.get(uri) {
                match crate::fmt::format_source(text) {
                    Ok(formatted) => {
                        if &formatted != text {
                            // Return a single TextEdit that replaces the entire document.
                            return json!([
                                {
                                    "range": {
                                        "start": { "line": 0, "character": 0 },
                                        "end": { "line": 999999, "character": 0 }
                                    },
                                    "newText": formatted
                                }
                            ]);
                        }
                    }
                    Err(_) => {} // Format error; no edits
                }
            }
        }
        json!([])
    }

    /// Extract document symbols (function and struct definitions).
    fn handle_document_symbol(&self, params: &Value) -> Value {
        if let Some(uri) = params
            .get("textDocument")
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        {
            let docs = DOCUMENTS.lock().unwrap();
            if let Some(text) = docs.get(uri) {
                // Try to parse and extract symbols.
                match crate::pipeline::parse_and_check_for_lsp(text) {
                    Ok(program) => {
                        let symbols = extract_symbols(&program);
                        return json!(symbols);
                    }
                    Err(_) => {} // Parse error; no symbols
                }
            }
        }
        json!([])
    }
}

/// Extract function and struct symbols from a program.
fn extract_symbols(program: &[crate::ast::Stmt]) -> Vec<Value> {
    let mut symbols = Vec::new();
    for stmt in program {
        match &stmt.kind {
            crate::ast::StmtKind::Fn(fd) => {
                symbols.push(json!({
                    "name": fd.name,
                    "kind": 12, // SymbolKind.Function
                    "location": {
                        "uri": "",
                        "range": {
                            "start": { "line": stmt.span.line.saturating_sub(1), "character": 0 },
                            "end": { "line": stmt.span.line, "character": 0 }
                        }
                    }
                }));
            }
            crate::ast::StmtKind::StructDef(sd) => {
                symbols.push(json!({
                    "name": sd.name,
                    "kind": 5, // SymbolKind.Struct
                    "location": {
                        "uri": "",
                        "range": {
                            "start": { "line": stmt.span.line.saturating_sub(1), "character": 0 },
                            "end": { "line": stmt.span.line, "character": 0 }
                        }
                    }
                }));
            }
            crate::ast::StmtKind::EnumDef { name, .. } => {
                symbols.push(json!({
                    "name": name,
                    "kind": 10, // SymbolKind.Enum
                    "location": {
                        "uri": "",
                        "range": {
                            "start": { "line": stmt.span.line.saturating_sub(1), "character": 0 },
                            "end": { "line": stmt.span.line, "character": 0 }
                        }
                    }
                }));
            }
            crate::ast::StmtKind::TraitDef { name, .. } => {
                symbols.push(json!({
                    "name": name,
                    "kind": 11, // SymbolKind.Trait
                    "location": {
                        "uri": "",
                        "range": {
                            "start": { "line": stmt.span.line.saturating_sub(1), "character": 0 },
                            "end": { "line": stmt.span.line, "character": 0 }
                        }
                    }
                }));
            }
            _ => {}
        }
    }
    symbols
}
