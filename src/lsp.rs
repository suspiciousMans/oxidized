// oxidized/src/lsp.rs
// Language Server Protocol implementation for oxidized.
// Speaks JSON-RPC 2.0 over stdio with Content-Length framing.
// Supports: initialize, textDocument/didOpen, textDocument/didChange (full and
// incremental), textDocument/didSave, textDocument/publishDiagnostics,
// textDocument/formatting, textDocument/documentSymbol, shutdown, exit.
//
// Positions follow the protocol: lines are 0-based and a `character` counts
// UTF-16 code units (the compiler's own columns count characters).

use crate::json::JsonValue;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, Read, Write};

/// A request body bigger than this is refused (and skipped) rather than
/// allocated: a bogus `Content-Length` must not abort the server.
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

// JSON-RPC / LSP error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const SERVER_NOT_INITIALIZED: i64 = -32002;

/// In-memory document store (URI -> source code).
struct Documents {
    docs: HashMap<String, String>,
}

impl Documents {
    fn new() -> Self {
        Documents { docs: HashMap::new() }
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
    /// Whether `shutdown` was requested (then only `exit` is meaningful).
    shutting_down: bool,
    /// In-memory document store.
    documents: Documents,
}

impl LanguageServer {
    pub fn new() -> Self {
        LanguageServer { initialized: false, shutting_down: false, documents: Documents::new() }
    }

    /// Main LSP loop: read framed JSON-RPC messages, process them, send responses.
    pub fn run(&mut self) -> io::Result<()> {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let mut stdout = io::stdout();

        loop {
            // Read the header block (everything up to the blank line).
            let mut content_length: Option<usize> = None;
            loop {
                let mut line = String::new();
                // End of input: the client is gone. Without this the loop
                // spun at 100% CPU forever after the editor closed the pipe.
                if reader.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                let line = line.trim_end_matches(['\r', '\n']);
                if line.is_empty() {
                    break; // End of headers
                }
                // Header names are case-insensitive.
                if let Some((name, value)) = line.split_once(':') {
                    if name.trim().eq_ignore_ascii_case("content-length") {
                        content_length = value.trim().parse().ok();
                    }
                }
            }

            let Some(content_length) = content_length.filter(|n| *n > 0) else {
                continue; // no usable length: nothing to read
            };

            if content_length > MAX_MESSAGE_BYTES {
                send(&mut stdout, &error_response(JsonValue::Null, INVALID_REQUEST, "message too large"))?;
                // Skip the body the client announced without holding it in memory.
                io::copy(&mut (&mut reader).take(content_length as u64), &mut io::sink())?;
                continue;
            }

            // Read the JSON body.
            let mut buf = vec![0u8; content_length];
            match reader.read_exact(&mut buf) {
                Ok(()) => {}
                // The client went away in the middle of a message.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(e) => return Err(e),
            }
            let message = String::from_utf8_lossy(&buf);
            let msg: JsonValue = match JsonValue::parse(&message) {
                Ok(v) => v,
                Err(_) => {
                    send(&mut stdout, &error_response(JsonValue::Null, PARSE_ERROR, "malformed JSON"))?;
                    continue;
                }
            };

            // Only send a response if one was generated.
            if let Some(resp) = self.handle_message(&msg) {
                send(&mut stdout, &resp)?;
                // `shutdown` only asks the server to stop doing work; the
                // client then sends `exit`, which ends the process. Leaving
                // the loop at `shutdown` made the client's `exit` write hit a
                // closed pipe (a flaky EPIPE in tests and editors).
            }
        }
    }

    /// Dispatch a message to the appropriate handler.
    fn handle_message(&mut self, msg: &JsonValue) -> Option<JsonValue> {
        // A message without a method is a response to us: nothing to do.
        let method = msg.get("method")?.as_str()?;
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(JsonValue::Null);

        if method == "exit" {
            // Success only after a `shutdown` request, per the protocol.
            std::process::exit(if self.shutting_down { 0 } else { 1 });
        }

        // A notification never gets a reply (not even an error), and unknown
        // ones are ignored. Before `initialize` they are dropped.
        let Some(id) = id else {
            if self.initialized && !self.shutting_down {
                match method {
                    "textDocument/didOpen" => self.handle_did_open(&params),
                    "textDocument/didChange" => self.handle_did_change(&params),
                    "textDocument/didSave" => self.handle_did_save(&params),
                    "textDocument/didClose" => self.handle_did_close(&params),
                    _ => {}
                }
            }
            return None;
        };

        if method != "initialize" && !self.initialized {
            return Some(error_response(id, SERVER_NOT_INITIALIZED, "server not initialized"));
        }
        if self.shutting_down {
            return Some(error_response(id, INVALID_REQUEST, "server is shutting down"));
        }

        let result = match method {
            "initialize" => self.handle_initialize(&params),
            "textDocument/formatting" => self.handle_formatting(&params),
            "textDocument/documentSymbol" => self.handle_document_symbol(&params),
            "shutdown" => {
                self.shutting_down = true;
                JsonValue::Null
            }
            other => return Some(error_response(id, METHOD_NOT_FOUND, &format!("method not found: {other}"))),
        };

        let mut resp = BTreeMap::new();
        resp.insert("jsonrpc".to_string(), JsonValue::String("2.0".to_string()));
        resp.insert("id".to_string(), id);
        resp.insert("result".to_string(), result);
        Some(JsonValue::Object(resp))
    }

    /// Initialize the server.
    fn handle_initialize(&mut self, _params: &JsonValue) -> JsonValue {
        self.initialized = true;
        let mut capabilities = BTreeMap::new();
        capabilities.insert("textDocumentSync".to_string(), JsonValue::Number(2.0)); // Incremental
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

    /// Apply every content change, in order: a change with a `range` edits
    /// that span (incremental sync), one without replaces the whole text.
    fn handle_did_change(&mut self, params: &JsonValue) {
        let Some(uri) = params.get("textDocument").and_then(|d| d.get("uri")).and_then(|u| u.as_str()) else {
            return;
        };
        let Some(changes) = params.get("contentChanges").and_then(|c| c.as_array()) else {
            return;
        };
        let mut text = self.documents.get(uri).unwrap_or("").to_string();
        for change in changes {
            let Some(new_text) = change.get("text").and_then(|t| t.as_str()) else { continue };
            match change.get("range").and_then(range_of) {
                Some(((sl, sc), (el, ec))) => {
                    let start = byte_offset(&text, sl, sc);
                    let end = byte_offset(&text, el, ec).max(start);
                    text.replace_range(start..end, new_text);
                }
                None => text = new_text.to_string(),
            }
        }
        self.documents.insert(uri.to_string(), text.clone());
        self.publish_diagnostics(uri, &text);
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

    /// Forget a closed document.
    fn handle_did_close(&mut self, params: &JsonValue) {
        if let Some(uri) = params.get("textDocument").and_then(|d| d.get("uri")).and_then(|u| u.as_str()) {
            self.documents.docs.remove(uri);
        }
    }

    /// Publish diagnostics for a document (as a notification).
    fn publish_diagnostics(&self, uri: &str, source: &str) {
        let lines: Vec<&str> = source.split('\n').collect();
        let last_line = lines.len() - 1;
        let position = |line1: usize, col1: usize| -> JsonValue {
            // The compiler's positions are 1-based and count characters; a
            // diagnostic with no location (line 0) sits at the end of the file.
            let (line, col) = if line1 == 0 {
                (last_line, lines[last_line].chars().count())
            } else {
                let line = (line1 - 1).min(last_line);
                (line, col1.saturating_sub(1))
            };
            let text = lines[line].trim_end_matches('\r');
            let character: usize = text.chars().take(col).map(char::len_utf16).sum();
            pos_json(line, character)
        };

        let mut checked = match crate::pipeline::check_only(source) {
            Ok(()) => crate::diagnostics::DiagnosticReport::new(),
            Err(e) => crate::diagnostics::diagnostics_from_error(&e, uri),
        };
        // Verdigris lint warnings ride along with the checker's errors.
        checked.diagnostics.extend(crate::verdigris::lint_source(source, uri).diagnostics);
        let diags: Vec<JsonValue> = {
            {
                let report = checked;
                report
                    .diagnostics
                    .into_iter()
                    .map(|d| {
                        let end_col = if d.end_col > d.col { d.end_col } else { d.col + 1 };
                        let mut range = BTreeMap::new();
                        range.insert("start".to_string(), position(d.line, d.col));
                        range.insert("end".to_string(), position(d.line, end_col));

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

        let _ = send(&mut io::stdout(), &JsonValue::Object(notification));
    }

    /// Format a document.
    fn handle_formatting(&self, params: &JsonValue) -> JsonValue {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(text) = self.documents.get(uri) {
                    if let Ok(formatted) = crate::fmt::format_source(text) {
                        if formatted != text {
                            // One TextEdit replacing the entire document: from
                            // the start to the end of its last line.
                            let lines: Vec<&str> = text.split('\n').collect();
                            let last = lines.len() - 1;
                            let end_char: usize = lines[last].chars().map(char::len_utf16).sum();

                            let mut range = BTreeMap::new();
                            range.insert("start".to_string(), pos_json(0, 0));
                            range.insert("end".to_string(), pos_json(last, end_char));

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

    /// Extract document symbols (functions, structs, enums, traits, methods).
    fn handle_document_symbol(&self, params: &JsonValue) -> JsonValue {
        if let Some(text_doc) = params.get("textDocument") {
            if let Some(uri) = text_doc.get("uri").and_then(|u| u.as_str()) {
                if let Some(text) = self.documents.get(uri) {
                    // Symbols only need a parse: a file with a type error still
                    // has an outline.
                    if let Ok(program) = crate::pipeline::parse_for_outline(text) {
                        let total_lines = text.lines().count();
                        return JsonValue::Array(extract_symbols(&program, uri, total_lines));
                    }
                }
            }
        }
        JsonValue::Array(vec![])
    }
}

/// Writes one framed message.
fn send(out: &mut impl Write, msg: &JsonValue) -> io::Result<()> {
    let body = msg.to_string();
    out.write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())?;
    out.write_all(body.as_bytes())?;
    out.flush()
}

fn error_response(id: JsonValue, code: i64, message: &str) -> JsonValue {
    let mut error = BTreeMap::new();
    error.insert("code".to_string(), JsonValue::Number(code as f64));
    error.insert("message".to_string(), JsonValue::String(message.to_string()));
    let mut resp = BTreeMap::new();
    resp.insert("jsonrpc".to_string(), JsonValue::String("2.0".to_string()));
    resp.insert("id".to_string(), id);
    resp.insert("error".to_string(), JsonValue::Object(error));
    JsonValue::Object(resp)
}

fn pos_json(line: usize, character: usize) -> JsonValue {
    let mut p = BTreeMap::new();
    p.insert("line".to_string(), JsonValue::Number(line as f64));
    p.insert("character".to_string(), JsonValue::Number(character as f64));
    JsonValue::Object(p)
}

/// `((start line, start char), (end line, end char))` of an LSP `Range`.
fn range_of(range: &JsonValue) -> Option<((usize, usize), (usize, usize))> {
    let pos = |p: &JsonValue| -> Option<(usize, usize)> {
        let line = p.get("line")?.as_number()?;
        let ch = p.get("character")?.as_number()?;
        Some((line.max(0.0) as usize, ch.max(0.0) as usize))
    };
    Some((pos(range.get("start")?)?, pos(range.get("end")?)?))
}

/// The byte offset in `text` of a (0-based line, UTF-16 character) position.
/// A position past the end of its line clamps to the line's end; a line past
/// the end of the text clamps to the text's end.
fn byte_offset(text: &str, line: usize, character: usize) -> usize {
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let line_end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let mut units = 0;
    for (i, c) in text[start..line_end].char_indices() {
        if units >= character {
            return start + i;
        }
        units += c.len_utf16();
    }
    line_end
}

/// Document symbols for the top-level items (and `impl` methods) of a program.
/// An item's range runs from its first line to the line before the next item.
fn extract_symbols(program: &[crate::ast::Stmt], uri: &str, total_lines: usize) -> Vec<JsonValue> {
    use crate::ast::StmtKind;
    let mut symbols = Vec::new();
    for (i, stmt) in program.iter().enumerate() {
        let start = stmt.span.line.saturating_sub(1);
        let end = program.get(i + 1).map_or(total_lines, |n| n.span.line.saturating_sub(1)).max(start + 1);
        let mut add = |name: &str, kind: u32, container: Option<&str>| {
            let mut range = BTreeMap::new();
            range.insert("start".to_string(), pos_json(start, 0));
            range.insert("end".to_string(), pos_json(end, 0));
            let mut location = BTreeMap::new();
            location.insert("uri".to_string(), JsonValue::String(uri.to_string()));
            location.insert("range".to_string(), JsonValue::Object(range));
            let mut symbol = BTreeMap::new();
            symbol.insert("name".to_string(), JsonValue::String(name.to_string()));
            symbol.insert("kind".to_string(), JsonValue::Number(kind as f64));
            if let Some(c) = container {
                symbol.insert("containerName".to_string(), JsonValue::String(c.to_string()));
            }
            symbol.insert("location".to_string(), JsonValue::Object(location));
            symbols.push(JsonValue::Object(symbol));
        };
        match &stmt.kind {
            StmtKind::Fn(fd) => add(&fd.name, 12, None),         // Function
            StmtKind::StructDef(sd) => add(&sd.name, 5, None),   // Struct
            StmtKind::EnumDef { name, .. } => add(name, 10, None), // Enum
            StmtKind::TraitDef { name, .. } => add(name, 11, None), // Interface
            StmtKind::ImplBlock { struct_name, methods }
            | StmtKind::ImplTraitFor { struct_name, methods, .. } => {
                // Methods carry no span of their own: they take the block's.
                for m in methods {
                    add(&m.name, 6, Some(struct_name)); // Method
                }
            }
            _ => {}
        }
    }
    symbols
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_offsets_count_utf16_units() {
        let t = "ab\n😀x\nlast";
        assert_eq!(byte_offset(t, 0, 1), 1);
        assert_eq!(byte_offset(t, 1, 0), 3);
        // The emoji is two UTF-16 units and four bytes.
        assert_eq!(byte_offset(t, 1, 2), 7);
        assert_eq!(byte_offset(t, 1, 3), 8);
        assert_eq!(byte_offset(t, 1, 99), 8); // clamps to the line end
        assert_eq!(byte_offset(t, 9, 0), t.len()); // clamps to the text end
    }
}
