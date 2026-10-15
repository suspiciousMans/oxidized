// oxidized/tests/auth_tests.rs — cookie_parse, sha256, hmac_sha256,
// const_time_eq, random_hex, and http_serve request limits / Set-Cookie lists.
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn write_ox(src: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_auth_tests");
    fs::create_dir_all(&d).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let p = d.join(format!("a_{}_{n}.ox", std::process::id()));
    fs::write(&p, src).unwrap();
    p
}

fn ok(src: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(write_ox(src)).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end().to_string()
}

#[test]
fn sha256_matches_published_vectors() {
    let out = ok(r#"fn main() {
    print(sha256(""))
    print(sha256("abc"))
    print(sha256("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"))
    print(sha256(repeat("a", 1000)))
}"#);
    assert_eq!(
        out,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n\
         ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n\
         248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1\n\
         41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
    );
}

#[test]
fn hmac_sha256_matches_rfc4231() {
    let out = ok(r#"fn main() {
    print(hmac_sha256("Jefe", "what do ya want for nothing?"))
    print(len(hmac_sha256(repeat("k", 100), "long key is hashed first")))
}"#);
    assert_eq!(out, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843\n64");
}

#[test]
fn const_time_eq_and_random_hex() {
    let out = ok(r#"fn main() {
    print(const_time_eq("abc", "abc"))
    print(const_time_eq("abc", "abd"))
    print(const_time_eq("abc", "abcd"))
    print(len(random_hex(16)))
    print(random_hex(16) == random_hex(16))
    print(len(random_hex(0)))
    print(len(random_hex(100)))
}"#);
    assert_eq!(out, "true\nfalse\nfalse\n32\nfalse\n0\n200");
}

#[test]
fn cookie_parse_decodes_and_ignores_junk() {
    let out = ok(r#"fn main() {
    let c = cookie_parse("sid=abc123; theme=dark%20mode;  junk ; sid=second; =x")
    print(c["sid"])
    print(c["theme"])
    print(len(c))
    print(len(cookie_parse("")))
}"#);
    assert_eq!(out, "abc123\ndark mode\n2\n0");
}

struct Server {
    port: u16,
    child: std::process::Child,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = TcpStream::connect(("127.0.0.1", self.port)).and_then(|mut s| s.write_all(b"GET /quit HTTP/1.1\r\nHost: x\r\n\r\n"));
        for _ in 0..20 {
            if self.child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = self.child.kill();
    }
}

fn start() -> Server {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let src = format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    if req[\"path\"] == \"/cookies\" {{\n        return {{\"status\": 200, \"body\": \"c\", \"headers\": {{\"Set-Cookie\": [\"a=1; Path=/\", \"b=2; HttpOnly\"]}}}}\n    }}\n    return \"len=\" + str(len(req[\"body\"]))\n}}\nfn main() {{\n    unwrap(http_serve({port}, handle))\n}}\n"
    );
    let child = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox(&src))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Server { port, child };
    for _ in 0..120 {
        if TcpStream::connect(("127.0.0.1", port))
            // a connect to a free local port can reach itself (TCP self-connect)
            .is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok()) {
            return s;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("server never started");
}

fn raw(port: u16, request: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let _ = s.write_all(request);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).to_string()
}

#[test]
fn http_serve_enforces_limits_and_sends_multiple_cookies() {
    let srv = start();
    let p = srv.port;

    let r = raw(p, b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 99999999\r\n\r\n");
    assert!(r.starts_with("HTTP/1.1 413 Payload Too Large"), "got: {r}");

    let r = raw(p, b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: banana\r\n\r\n");
    assert!(r.starts_with("HTTP/1.1 400"), "got: {r}");

    let mut big = b"GET / HTTP/1.1\r\nHost: x\r\nX-Pad: ".to_vec();
    big.extend(std::iter::repeat(b'a').take(70_000));
    big.extend_from_slice(b"\r\n\r\n");
    let r = raw(p, &big);
    assert!(r.starts_with("HTTP/1.1 431"), "got: {r}");

    let r = raw(p, b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello");
    assert!(r.starts_with("HTTP/1.1 200") && r.ends_with("len=5"), "got: {r}");

    let r = raw(p, b"GET /cookies HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(r.contains("Set-Cookie: a=1; Path=/\r\n") && r.contains("Set-Cookie: b=2; HttpOnly\r\n"), "got: {r}");

    // A client that stalls mid-headers is answered 408 instead of hanging forever.
    let r = raw(p, b"GET / HTTP/1.1\r\nHost: x\r\n");
    assert!(r.starts_with("HTTP/1.1 408"), "got: {r}");
}
