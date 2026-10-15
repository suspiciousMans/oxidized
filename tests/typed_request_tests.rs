// oxidized/tests/typed_request_tests.rs — Request and Response structs
// for http_serve with compile-time field checking.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn write_ox(src: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_typed_request_tests");
    fs::create_dir_all(&d).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let p = d.join(format!("tr_{}_{n}.ox", std::process::id()));
    fs::write(&p, src).unwrap();
    p
}

fn check_err(src: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(write_ox(src))
        .output()
        .unwrap();
    assert!(!out.status.success(), "expected check to fail");
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn check_ok(src: &str) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("check")
        .arg(write_ox(src))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Server {
    port: u16,
    child: std::process::Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port))
            .and_then(|mut s| s.write_all(b"GET /quit HTTP/1.1\r\nHost: x\r\n\r\n"));
        for _ in 0..20 {
            if self.child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = self.child.kill();
    }
}

fn start(src: &str, port: u16) -> Server {
    let child = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox(src))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Server { port, child };
    for _ in 0..120 {
        if std::net::TcpStream::connect(("127.0.0.1", port))
            // a connect to a free local port can reach itself (TCP self-connect)
            .is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok()) {
            return s;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("server never started");
}

fn raw(port: u16, request: &[u8]) -> String {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let _ = s.write_all(request);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).to_string()
}

#[test]
fn typed_request_rejects_typo_at_check() {
    let err = check_err(
        r#"
fn handle(req: Request) -> Response {
    return Response(status: 200, body: req.metod, headers: {})
}
fn main() { print("ok") }
"#,
    );
    assert!(err.contains("has no field `metod`"), "got: {err}");
}

#[test]
fn typed_response_rejects_typo_at_check() {
    let err = check_err(
        r#"
fn handle(req: Request) -> Response {
    return Response(status: 200, boddy: "hi", headers: {})
}
fn main() { print("ok") }
"#,
    );
    assert!(err.contains("boddy"), "got: {err}");
}

#[test]
fn typed_handler_runs_against_server() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let src = format!(
        r#"
fn handle(req: Request) -> Response {{
    if req.path == "/quit" {{ exit(0) }}
    if req.path == "/hello" {{ return Response(status: 200, body: "world", headers: {{}}) }}
    return Response(status: 404, body: "not found", headers: {{}})
}}
fn main() {{
    unwrap(http_serve({port}, handle))
}}
"#,
        port = port
    );

    let srv = start(&src, port);
    let r = raw(srv.port, b"GET /hello HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(r.contains("200 OK"), "got: {r}");
    assert!(r.contains("world"), "got: {r}");

    let r = raw(srv.port, b"GET /notfound HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(r.contains("404"), "got: {r}");
}

#[test]
fn untyped_map_handler_still_works() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let src = format!(
        r#"
fn handle(req) {{
    if req["path"] == "/quit" {{ exit(0) }}
    if req["path"] == "/test" {{
        return {{"status": 200, "body": "ok"}}
    }}
    return {{"status": 404}}
}}
fn main() {{
    unwrap(http_serve({port}, handle))
}}
"#,
        port = port
    );

    let srv = start(&src, port);
    let r = raw(srv.port, b"GET /test HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(r.contains("200 OK"), "got: {r}");
    assert!(r.contains("ok"), "got: {r}");
}

#[test]
fn user_defined_request_struct_not_clobbered() {
    check_ok(
        r#"
struct Request {
    custom: Int
}
fn handle(req: Request) {
    print(req.custom)
}
fn main() {
    let r = Request(custom: 42)
    handle(r)
}
"#,
    );
}

#[test]
fn typed_request_field_access() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let src = format!(
        r#"
fn handle(req: Request) -> Response {{
    if req.path == "/quit" {{ exit(0) }}
    let reply = "m=" + req.method + ",p=" + req.path
    return Response(status: 200, body: reply, headers: {{}})
}}
fn main() {{
    unwrap(http_serve({port}, handle))
}}
"#,
        port = port
    );

    let srv = start(&src, port);
    let r = raw(srv.port, b"POST /test HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n");
    assert!(r.contains("200 OK"), "got: {r}");
    assert!(r.contains("m=POST"), "got: {r}");
    assert!(r.contains("p=/test"), "got: {r}");
}

#[test]
fn dot_access_on_a_plain_map_reads_the_key() {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox("fn main() {
    let m = {\"a\": 1, \"b\": \"two\"}
    print(m.a)
    print(m.b)
}
"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).replace("
", "
").trim_end(), "1
two");

    let bad = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox("fn main() {
    let m = {\"a\": 1}
    print(m.zzz)
}
"))
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("no key `zzz` in map"));
}
