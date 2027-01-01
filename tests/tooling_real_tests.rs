// Behavioural tests for repl, doc, and lsp. Each asserts exact output.
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

static N: AtomicUsize = AtomicUsize::new(0);
const EXE: &str = env!("CARGO_BIN_EXE_oxidized");

fn tmp(ext: &str, body: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_tooling_real");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("t_{}_{}.{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst), ext));
    std::fs::write(&p, body).unwrap();
    p
}

fn repl(input: &str) -> (String, String) {
    let mut child = Command::new(EXE)
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn repl_evaluates_expressions_and_multiline_functions() {
    let (out, err) = repl("1 + 2\nfn sq(x: Int) -> Int {\n  return x * x\n}\nsq(5)\nexit\n");
    assert_eq!(out, "3\n25\n", "stderr: {err}");
}

#[test]
fn repl_keeps_lets_and_survives_errors() {
    let (out, err) = repl("let z = 10\nlet y: Int = \"s\"\nz + 1\nz +\nz * 2\n");
    assert_eq!(out, "11\n20\n");
    assert!(err.contains("type mismatch"), "{err}");
    assert!(err.contains("parse error") || err.contains("error"), "{err}");
}

#[test]
fn doc_extracts_comments_and_signatures() {
    let p = tmp(
        "ox",
        "/// Adds two numbers.\n/// Returns the sum.\nfn add(a: Int, b: Int) -> Int { return a + b }\n\nstruct P { x: Int }\nfn main() { print(add(1, 2)) }\n",
    );
    let out = Command::new(EXE).arg("doc").arg(&p).output().unwrap();
    let md = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(md.contains("## fn add\n\n```\nfn add(a: Int, b: Int) -> Int { return a + b }\n```\n\nAdds two numbers.\nReturns the sum.\n"), "{md}");
    assert!(md.contains("## struct P"), "{md}");
    // An undocumented item must not inherit a neighbour's comment.
    let after_p = md.split("## struct P").nth(1).unwrap();
    assert!(!after_p.contains("Adds two numbers"), "{md}");
    assert!(!md.contains("TODO"), "{md}");
}

fn frame(v: &str) -> Vec<u8> {
    let mut b = format!("Content-Length: {}\r\n\r\n", v.len()).into_bytes();
    b.extend_from_slice(v.as_bytes());
    b
}

fn json_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

#[test]
fn lsp_session_reports_clears_and_lists_symbols() {
    let mut child = Command::new(EXE)
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = match stdout.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            buf.extend_from_slice(&chunk[..n]);
            loop {
                let text = String::from_utf8_lossy(&buf).to_string();
                let Some(h) = text.find("\r\n\r\n") else { break };
                let len: usize = text[..h]
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length:"))
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                if buf.len() < h + 4 + len {
                    break;
                }
                let body = String::from_utf8_lossy(&buf[h + 4..h + 4 + len]).to_string();
                buf.drain(..h + 4 + len);
                if tx.send(body).is_err() {
                    return;
                }
            }
        }
    });
    let next = |what: &str| -> String {
        rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("timed out waiting for {what}"))
    };
    let uri = "file:///C:/t/a.ox";
    let bad = "fn main() {\n  let x: Int = \"hi\"\n}\n";
    let good = "fn main() {\n  let x: Int = 1\n  print(x)\n}\n";

    stdin.write_all(&frame(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#)).unwrap();
    let init = next("initialize");
    assert!(init.contains("\"capabilities\""), "{init}");

    let open = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","languageId":"ox","version":1,"text":"{}"}}}}}}"#,
        json_str(bad)
    );
    stdin.write_all(&frame(&open)).unwrap();
    let diag = next("diagnostics for broken file");
    assert!(diag.contains("publishDiagnostics"), "{diag}");
    assert!(diag.contains("type mismatch"), "{diag}");
    assert!(diag.contains("\"line\": 1") || diag.contains("\"line\":1"), "{diag}");

    let change = format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}","version":2}},"contentChanges":[{{"text":"{}"}}]}}}}"#,
        json_str(good)
    );
    stdin.write_all(&frame(&change)).unwrap();
    let cleared = next("cleared diagnostics");
    assert!(cleared.contains("publishDiagnostics"), "{cleared}");
    assert!(cleared.contains("\"diagnostics\": []") || cleared.contains("\"diagnostics\":[]"), "{cleared}");

    let sym = format!(r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/documentSymbol","params":{{"textDocument":{{"uri":"{uri}"}}}}}}"#);
    stdin.write_all(&frame(&sym)).unwrap();
    let syms = next("symbols");
    assert!(syms.contains("\"name\": \"main\"") || syms.contains("\"name\":\"main\""), "{syms}");
    assert!(syms.contains(uri), "symbol location must carry the document uri: {syms}");

    stdin.write_all(&frame(r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#)).unwrap();
    let _ = next("shutdown reply");
    stdin.write_all(&frame(r#"{"jsonrpc":"2.0","method":"exit"}"#)).unwrap();
    drop(stdin);
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "lsp did not exit");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{status:?}");
}
