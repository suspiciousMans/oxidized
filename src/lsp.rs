// oxidized/src/lsp.rs
// Language Server Protocol implementation for oxidized.
// Speaks JSON-RPC 2.0 over stdio with Content-Length framing.
// Supports: initialize, textDocument/didOpen, textDocument/didChange, textDocument/didSave,
// textDocument/publishDiagnostics, textDocument/formatting, textDocument/documentSymbol,
// shutdown, exit.

use crate::json::JsonValue;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, Read, Write};

/// In-memory document store (URI -> source code).
struct Documents {
    docs: HashMap<String, String>,
}

impl Documents {
    fn new() -> Self {
        Documents {
            docs: HashMap::new(),
        }
    }

    fn insert(&mut self, uri: String, text: String) {
        self.docs.insert(uri, text);
    }

    fn get(&self, uri: &str) -> Option<&str> {
        self.docs.get(uri).map(|s| s.as_str())
    }
}

/// LSP server state machine.
pub struct LanguageServer {
    /// Whether the server has been initialized.
    initialized: bool,
    /// In-memory document store.
    documents: Documents,
}

impl LanguageServer {
    pub fn new() -> Self {
        LanguageServer {
            initialized: false,
            documents: Documents::new(),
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
                // End of input: the client is gone. Without this the loop
                // spun at 100% CPU forever after the editor closed the pipe.
                if reader.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                if line == "\r\n" {
                    break; // End of headers
                }
                headers.push_str(&line);
            }

            let content_length: usize = headers
                .lines()
                .find_map(|h| {
                    if h.starts_with("Content-Length:") {
                        h.trim_start_matches("Content-Length:")
                            .trim()
                            .parse()
                            .ok()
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
            let msg: JsonValue = match JsonValue::parse(&message) {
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
                // `shutdown` only asks the server to stop doing work; the
                // client then sends `exit`, which ends the process. Leaving
                // the loop at `shutdown` made the client's `exit` write hit a
                // closed pipe (a flaky EPIPE in tests and editors).
            }
        }
    }

    /// Dispatch a message to the appropriate handler.
    fn handle_message(&mut self, msg: &JsonValue) -> Option<JsonValue> {
        let method = msg.get("method")?.as_str()?;
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(JsonValue::Null);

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
            "shutdown" => Some(JsonValue::Null),
            "exit" => {
                std::process::exit(0);
            }
            _ => Some(JsonValue::Null), // Unknown method
        };

        result.map(|res| {
            let mut resp = BTreeMap::new();
            resp.insert("jsonrpc".to_string(), JsonValue::String("2.0".to_string()));
            if let Some(id_val) = id {
                resp.insert("id".to_string(), id_val);
                resp.insert("result".to_string(), res);
            } else {
                resp.insert("method".to_string(), JsonValue::String(method.to_string()));
                resp.insert("params".to_string(), params);
            }
            JsonValue::Object(resp)
        })
    }

    /// Initialize the server.
    fn handle_initialize(&mut self, _params: &JsonValue) -> JsonValue {
        self.initialized = true;
        let mut capabilities = BTreeMap::new();
        capabilities.insert("textDocumentSync".to_string(), JsonValue::Number(2.0)); // Full document sync
        capabilities.insert("documentFormattingProvider".to_string(), JsonValue::Bool(true));
        capabilities.insert("documentSymbolProvider".to_string(), JsonValue::Bool(true));

        let mut result = BTreeMap::new();
        result.insert("capabilities".to_string(), JsonValue::Object(capabilities));
        JsonValue::Object(result)
    }

    /// Store an opened document.
    fn handle_did_open(&mut self, params: &JsonValue) {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(text) = text_doc.get("text").and_then(|t| t.as_str()) {
                    self.documents.insert(uri.to_string(), text.to_string());
                    // Immediately publish diagnostics for this document.
                    self.publish_diagnostics(uri, text);
                }
            }
        }
    }

    /// Update an opened document.
    fn handle_did_change(&mut self, params: &JsonValue) {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(changes) = params.get("contentChanges").and_then(|c| c.as_array()) {
                    if let Some(change) = changes.last() {
                        if let Some(text) = change.get("text").and_then(|t| t.as_str()) {
                            self.documents.insert(uri.to_string(), text.to_string());
                            self.publish_diagnostics(uri, text);
                        }
                    }
                }
            }
        }
    }

    /// Triggered on save; re-check the document.
    fn handle_did_save(&self, params: &JsonValue) {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(text) = self.documents.get(uri) {
                    self.publish_diagnostics(uri, text);
                }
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
                        let mut range = BTreeMap::new();
                        let mut start = BTreeMap::new();
                        start.insert("line".to_string(), JsonValue::Number((d.line.saturating_sub(1)) as f64));
                        start.insert("character".to_string(), JsonValue::Number((d.col.saturating_sub(1)) as f64));
                        range.insert("start".to_string(), JsonValue::Object(start));

                        let mut end = BTreeMap::new();
                        end.insert("line".to_string(), JsonValue::Number((d.line.saturating_sub(1)) as f64));
                        let end_char = if d.end_col > d.col { d.end_col } else { d.col + 1 };
                        end.insert("character".to_string(), JsonValue::Number(end_char as f64));
                        range.insert("end".to_string(), JsonValue::Object(end));

                        let mut diag_obj = BTreeMap::new();
                        diag_obj.insert("range".to_string(), JsonValue::Object(range));
                        diag_obj.insert(
                            "severity".to_string(),
                            JsonValue::Number(if d.severity == "error" { 1.0 } else { 2.0 }),
                        );
                        diag_obj.insert("message".to_string(), JsonValue::String(d.message));
                        JsonValue::Object(diag_obj)
                    })
                    .collect()
            }
        };

        // Send the publishDiagnostics notification to the client.
        let mut params = BTreeMap::new();
        params.insert("uri".to_string(), JsonValue::String(uri.to_string()));
        params.insert("diagnostics".to_string(), JsonValue::Array(diags));

        let mut notification = BTreeMap::new();
        notification.insert("jsonrpc".to_string(), JsonValue::String("2.0".to_string()));
        notification.insert("method".to_string(), JsonValue::String("textDocument/publishDiagnostics".to_string()));
        notification.insert("params".to_string(), JsonValue::Object(params));

        let notif = JsonValue::Object(notification);
        let notif_str = notif.to_string();
        let notif_bytes = notif_str.as_bytes();
        let header = format!("Content-Length: {}\r\n\r\n", notif_bytes.len());
        let mut stdout = io::stdout();
        stdout.write_all(header.as_bytes()).ok();
        stdout.write_all(notif_bytes).ok();
        stdout.flush().ok();
    }

    /// Format a document.
    fn handle_formatting(&self, params: &JsonValue) -> JsonValue {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(text) = self.documents.get(uri) {
                    if let Ok(formatted) = crate::fmt::format_source(text) {
                        if formatted != text {
                            // Return a single TextEdit that replaces the entire document.
                            let mut range = BTreeMap::new();
                            let mut start = BTreeMap::new();
                            start.insert("line".to_string(), JsonValue::Number(0.0));
                            start.insert("character".to_string(), JsonValue::Number(0.0));
                            range.insert("start".to_string(), JsonValue::Object(start));

                            let mut end = BTreeMap::new();
                            end.insert("line".to_string(), JsonValue::Number(999999.0));
                            end.insert("character".to_string(), JsonValue::Number(0.0));
                            range.insert("end".to_string(), JsonValue::Object(end));

                            let mut edit = BTreeMap::new();
                            edit.insert("range".to_string(), JsonValue::Object(range));
                            edit.insert("newText".to_string(), JsonValue::String(formatted));

                            return JsonValue::Array(vec![JsonValue::Object(edit)]);
                        }
                    }
                }
            }
        }
        JsonValue::Array(vec![])
    }

    /// Extract document symbols (function and struct definitions).
    fn handle_document_symbol(&self, params: &JsonValue) -> JsonValue {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(text) = self.documents.get(uri) {
                    // Try to parse and extract symbols.
                    if let Ok(program) = crate::pipeline::parse_and_check_for_lsp(text) {
                        let symbols = extract_symbols(&program, uri);
                        return JsonValue::Array(symbols);
                    }
                }
            }
        }
        JsonValue::Array(vec![])
    }
}

/// Extract function and struct symbols from a program.
fn extract_symbols(program: &[crate::ast::Stmt], uri: &str) -> Vec<JsonValue> {
    let mut symbols = Vec::new();
    for stmt in program {
        match &stmt.kind {
            crate::ast::StmtKind::Fn(fd) => {
                let mut location = BTreeMap::new();
                location.insert("uri".to_string(), JsonValue::String(uri.to_string()));

                let mut range = BTreeMap::new();
                let mut start = BTreeMap::new();
                start.insert("line".to_string(), JsonValue::Number((stmt.span.line.saturating_sub(1)) as f64));
                start.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("start".to_string(), JsonValue::Object(start));

                let mut end = BTreeMap::new();
                end.insert("line".to_string(), JsonValue::Number(stmt.span.line as f64));
                end.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("end".to_string(), JsonValue::Object(end));

                location.insert("range".to_string(), JsonValue::Object(range));

                let mut symbol = BTreeMap::new();
                symbol.insert("name".to_string(), JsonValue::String(fd.name.clone()));
                symbol.insert("kind".to_string(), JsonValue::Number(12.0)); // SymbolKind.Function
                symbol.insert("location".to_string(), JsonValue::Object(location));
                symbols.push(JsonValue::Object(symbol));
            }
            crate::ast::StmtKind::StructDef(sd) => {
                let mut location = BTreeMap::new();
                location.insert("uri".to_string(), JsonValue::String(uri.to_string()));

                let mut range = BTreeMap::new();
                let mut start = BTreeMap::new();
                start.insert("line".to_string(), JsonValue::Number((stmt.span.line.saturating_sub(1)) as f64));
                start.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("start".to_string(), JsonValue::Object(start));

                let mut end = BTreeMap::new();
                end.insert("line".to_string(), JsonValue::Number(stmt.span.line as f64));
                end.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("end".to_string(), JsonValue::Object(end));

                location.insert("range".to_string(), JsonValue::Object(range));

                let mut symbol = BTreeMap::new();
                symbol.insert("name".to_string(), JsonValue::String(sd.name.clone()));
                symbol.insert("kind".to_string(), JsonValue::Number(5.0)); // SymbolKind.Struct
                symbol.insert("location".to_string(), JsonValue::Object(location));
                symbols.push(JsonValue::Object(symbol));
            }
            crate::ast::StmtKind::EnumDef { name, .. } => {
                let mut location = BTreeMap::new();
                location.insert("uri".to_string(), JsonValue::String(uri.to_string()));

                let mut range = BTreeMap::new();
                let mut start = BTreeMap::new();
                start.insert("line".to_string(), JsonValue::Number((stmt.span.line.saturating_sub(1)) as f64));
                start.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("start".to_string(), JsonValue::Object(start));

                let mut end = BTreeMap::new();
                end.insert("line".to_string(), JsonValue::Number(stmt.span.line as f64));
                end.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("end".to_string(), JsonValue::Object(end));

                location.insert("range".to_string(), JsonValue::Object(range));

                let mut symbol = BTreeMap::new();
                symbol.insert("name".to_string(), JsonValue::String(name.clone()));
                symbol.insert("kind".to_string(), JsonValue::Number(10.0)); // SymbolKind.Enum
                symbol.insert("location".to_string(), JsonValue::Object(location));
                symbols.push(JsonValue::Object(symbol));
            }
            crate::ast::StmtKind::TraitDef { name, .. } => {
                let mut location = BTreeMap::new();
                location.insert("uri".to_string(), JsonValue::String(uri.to_string()));

                let mut range = BTreeMap::new();
                let mut start = BTreeMap::new();
                start.insert("line".to_string(), JsonValue::Number((stmt.span.line.saturating_sub(1)) as f64));
                start.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("start".to_string(), JsonValue::Object(start));

                let mut end = BTreeMap::new();
                end.insert("line".to_string(), JsonValue::Number(stmt.span.line as f64));
                end.insert("character".to_string(), JsonValue::Number(0.0));
                range.insert("end".to_string(), JsonValue::Object(end));

                location.insert("range".to_string(), JsonValue::Object(range));

                let mut symbol = BTreeMap::new();
                symbol.insert("name".to_string(), JsonValue::String(name.clone()));
                symbol.insert("kind".to_string(), JsonValue::Number(11.0)); // SymbolKind.Trait
                symbol.insert("location".to_string(), JsonValue::Object(location));
                symbols.push(JsonValue::Object(symbol));
            }
            _ => {}
        }
    }
    symbols
}
