# Oxidized Tooling Features

This document describes the four major tooling features added to the oxidized compiler.

## 1. JSON Diagnostics (`oxidized check --json`)

**Command:** `oxidized check <file.ox> --json`

**Purpose:** Output machine-readable diagnostics (errors, warnings) in JSON format for integration with editor plugins and CI/CD systems.

**Output Format:**
```json
{
  "diagnostics": [
    {
      "file": "example.ox",
      "line": 3,
      "col": 7,
      "end_col": 0,
      "severity": "error",
      "message": "undefined variable 'foo'"
    }
  ]
}
```

**Fields:**
- `file`: Path to the source file
- `line`: 1-based line number
- `col`: 1-based column number
- `end_col`: End column (optional, 0 if unknown)
- `severity`: "error", "warning", or "note"
- `message`: The diagnostic message

**Implementation:** `src/diagnostics.rs` provides the `DiagnosticReport` and `Diagnostic` structs. The `check` command routes `--json` flag to output JSON instead of human-readable text.

---

## 2. Language Server Protocol (`oxidized lsp`)

**Command:** `oxidized lsp`

**Purpose:** Provide real-time diagnostics, code formatting, and symbol navigation to editors supporting the LSP standard (VS Code, vim, Emacs, etc).

**Features:**
- **Diagnostics:** Real-time type checking on document open/change/save
- **Formatting:** `textDocument/formatting` support using the built-in formatter
- **Document Symbols:** `textDocument/documentSymbol` lists functions, structs, enums, traits
- **Content-Length framing:** Speaks standard LSP JSON-RPC over stdin/stdout

**Protocol Details:**
- Implements LSP 3.x initialization, document synchronization (full-text updates), and notification publishing
- Maintains an in-memory document store indexed by URI
- Publishes `publishDiagnostics` notifications after each document change

**Implementation:** `src/lsp.rs` contains the full server. Main methods:
- `initialize()`: Announce capabilities
- `handle_did_open/did_change/did_save()`: Track document state
- `publish_diagnostics()`: Send diagnostics to the client
- `handle_formatting()`: Return TextEdit replacements
- `handle_document_symbol()`: Extract and list symbols

---

## 3. Package Manifest and Dependencies (`ox.toml`, `pkg:` imports, `oxidized init`)

**Manifest Format:** `ox.toml`
```toml
[package]
name = "mylib"
version = "0.1.0"

[dependencies]
foo = { path = "../foo" }
bar = { path = "../../bar" }
```

**Package Imports:** Use `import "pkg:name/file.ox"` to reference files in dependencies.
```rust
import "pkg:foo/lib.ox" as foo
import "pkg:bar/utils.ox"
```

**Scaffolding:** `oxidized init [--name <pkg>]` creates a new project structure:
```
myproject/
  ox.toml
  src/
    lib.ox
```

**Implementation:**
- `src/manifest.rs`: Hand-written TOML parser (no external crate) that parses `[package]` and `[dependencies]` sections
- `src/pipeline.rs`: Enhanced `parse_file_with_imports()` to resolve `pkg:` imports via `resolve_package_import()`
- Looks for `ox.toml` in the current directory and parent directories
- `cmd_init()` in `src/main.rs` scaffolds new projects

**Error Handling:** Missing package dependencies report a clear error message.

---

## 4. REPL and Documentation Generator

### REPL: `oxidized repl`

**Command:** `oxidized repl`

**Purpose:** Interactive command-line environment for quick testing and exploration.

**Features:**
- Accumulate definitions: `fn`, `struct`, `enum`, `trait`, `let`
- Evaluate expressions: type-check and transpile each input
- Exit with `exit` or `quit`

**Example Session:**
```
> fn add(x: i32, y: i32) -> i32 { x + y }
 => definition added
> add(3, 5)
 => 8
```

**Implementation:** `src/repl.rs` provides the `Repl` struct:
- Maintains `definitions` (accumulated statements) and `seen_names` (declared identifiers)
- `process_input()` heuristically detects definitions vs. expressions
- `eval_expression()` wraps the expression in a temporary `fn main()` and transpiles/runs it

### Doc Generator: `oxidized doc <file.ox>`

**Command:** `oxidized doc <file.ox>`

**Purpose:** Extract and render `///` doc comments as markdown documentation.

**Output:** Markdown with sections for each function, struct, enum, and trait.

**Example:**
```
# Documentation

## greet
**Kind:** function
... (doc comment here)

## Point
**Kind:** struct
... (doc comment here)
```

**Implementation:** `src/docgen.rs` provides:
- `extract_doc_from_source()`: Scans source for `///` lines and maps them to definitions
- `generate_markdown()`: Produces formatted markdown output
- `extract_doc_comments()`: Uses the parsed AST to identify definitions

**Note:** Currently extracts definitions and generates a stub; full doc comment association with sources will be enhanced in future iterations.

---

## Testing

Each feature has corresponding test files:
- `tests/json_diagnostics_test.rs`: Tests `--json` output structure
- `tests/manifest_test.rs`: Tests ox.toml parsing
- `tests/repl_test.rs`: Tests REPL initialization
- `tests/lsp_test.rs`: LSP protocol harness (placeholder for full integration tests)

Run tests with:
```bash
cargo test --lib
cargo test --test json_diagnostics_test
cargo test --test manifest_test
cargo test --test repl_test
```

---

## Integration Notes

- **No external crates added for core functionality:** Manifest parser is hand-written; LSP/diagnostics use only serde/serde_json (already in use)
- **File handling:** Paths use forward slashes for ox.toml imports; native tools receive C:/-style paths on Windows
- **CRLF handling:** Source files are CRLF; git tracks warnings but functionality is unaffected
- **Error messages:** All new features produce clear, actionable error messages aligned with existing compiler style

---

## Future Enhancements

- Full doc comment extraction associating `///` with specific parameters/return types
- REPL with actual execution (not just transpilation)
- Hover information in LSP (type annotations, signatures)
- Go-to-definition, find-references in LSP
- Recursive dependency resolution
- Lock file support (ox.lock) for reproducible builds
