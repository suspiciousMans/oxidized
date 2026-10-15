// oxidized/tests/keepalive_tests.rs — HTTP/1.1 keep-alive support.
// Tests multiple requests on a single connection.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("ox_keepalive_tests");
    fs::create_dir_all(&d).ok();
    d
}

fn oxidized() -> Command {
    Command::new(env!("CARGO_BIN_EXE_oxidized"))
}

fn write_ox(tag: &str, src: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = work_dir().join(format!("{tag}_{}_{n}.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    path
}

/// Test that HTTP keep-alive works: two requests on a single connection.
#[test]
fn http_keep_alive_loops_requests() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let src = format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    return \"path=\" + req[\"path\"]\n}}\nfn main() {{\n    unwrap(http_serve({port}, handle))\n}}\n"
    );
    let path = write_ox("keepalive", &src);
    let mut child = oxidized()
        .arg("run")
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    // Wait for the server to start.
    let mut up = false;
    for _ in 0..120 {
        if std::net::TcpStream::connect(("127.0.0.1", port))
            // a connect to a free local port can reach itself (TCP self-connect)
            .is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok()) {
            up = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    assert!(up, "server never started on port {port}");

    // Single connection: send two requests and read two responses.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))
        .expect("failed to connect");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();

    // First request.
    stream
        .write_all(b"GET /first HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n")
        .unwrap();

    // Read first response.
    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).unwrap();
    let resp1 = String::from_utf8_lossy(&buf[..n]);
    assert!(
        resp1.contains("200") && resp1.contains("path=/first"),
        "first request failed: {resp1}"
    );
    assert!(
        resp1.contains("Connection: keep-alive"),
        "first response missing keep-alive header: {resp1}"
    );

    // Second request on the same connection.
    stream
        .write_all(b"GET /second HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n")
        .unwrap();

    // Read second response.
    let n = stream.read(&mut buf).unwrap();
    let resp2 = String::from_utf8_lossy(&buf[..n]);
    assert!(
        resp2.contains("200") && resp2.contains("path=/second"),
        "second request failed: {resp2}"
    );
    assert!(
        resp2.contains("Connection: keep-alive"),
        "second response missing keep-alive header: {resp2}"
    );

    // Clean shutdown.
    stream.write_all(b"GET /quit HTTP/1.1\r\nHost: x\r\n\r\n").ok();
    for _ in 0..40 {
        if child.try_wait().unwrap().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    child.kill().ok();
    panic!("server did not exit after /quit");
}

/// Test that HTTP/1.0 or Connection: close closes the connection.
#[test]
fn http_connection_close_ends_keepalive() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let src = format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    return \"ok\"\n}}\nfn main() {{\n    unwrap(http_serve({port}, handle))\n}}\n"
    );
    let path = write_ox("closetest", &src);
    let mut child = oxidized()
        .arg("run")
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    // Wait for the server to start.
    let mut up = false;
    for _ in 0..120 {
        if std::net::TcpStream::connect(("127.0.0.1", port))
            // a connect to a free local port can reach itself (TCP self-connect)
            .is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok()) {
            up = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    assert!(up, "server never started on port {port}");

    // Test 1: Connection: close should close after response.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))
        .expect("failed to connect");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();

    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .unwrap();

    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).unwrap();
    let resp = String::from_utf8_lossy(&buf[..n]);
    assert!(resp.contains("200"), "request failed: {resp}");
    assert!(
        resp.contains("Connection: close"),
        "response should have Connection: close: {resp}"
    );

    // Try to read again; should get 0 (EOF) since connection closed.
    let n = stream.read(&mut buf).unwrap_or(0);
    assert_eq!(n, 0, "connection should be closed, but received {n} bytes");

    // Clean shutdown.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok();
    if let Some(ref mut s) = stream {
        let _ = s.write_all(b"GET /quit HTTP/1.1\r\nHost: x\r\n\r\n");
    }
    for _ in 0..40 {
        if child.try_wait().unwrap().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    child.kill().ok();
    panic!("server did not exit after /quit");
}
