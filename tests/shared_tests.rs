// Shared in-memory state across parallel handlers (shared_get / shared_set /
// shared_update) and closure handlers for http_serve_pool. Real binary, real
// sockets. The negative control proves the race window exists, so the atomic
// test cannot pass by luck.
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn write_ox(src: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_shared_tests");
    fs::create_dir_all(&d).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let p = d.join(format!("{}_{n}_s.ox", std::process::id()));
    fs::write(&p, src).unwrap();
    p
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn run(src: &str) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(write_ox(src)).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

struct Server {
    port: u16,
    child: std::process::Child,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = TcpStream::connect(("127.0.0.1", self.port))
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
    for _ in 0..240 {
        if TcpStream::connect(("127.0.0.1", port))
            // a connect to a free local port can reach itself (TCP self-connect)
            .is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok()) {
            return s;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("server never started on {port}");
}

/// (status code, body)
fn get(port: u16, path: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let _ = write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    let status = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn fire(port: u16, path: &'static str, n: usize) -> Vec<(u16, String)> {
    let ths: Vec<_> = (0..n).map(|_| std::thread::spawn(move || get(port, path))).collect();
    ths.into_iter().map(|h| h.join().unwrap()).collect()
}

#[test]
fn shared_cells_get_set_update_semantics() {
    let src = "fn main() {\n  print(shared_get(\"k\"))\n  shared_set(\"k\", 5)\n  print(shared_get(\"k\"))\n  print(shared_update(\"k\", fn(v) { return v + 1 }))\n  print(shared_get(\"k\"))\n  print(shared_update(\"fresh\", fn(v) { if v == None { return 100 } return v + 1 }))\n  print(shared_update(\"fresh\", fn(v) { if v == None { return 100 } return v + 1 }))\n  shared_set(\"list\", [1, 2])\n  print(len(shared_get(\"list\")))\n}\n";
    let (ok, out, err) = run(src);
    assert!(ok, "{err}");
    assert_eq!(out, "None\n5\n6\n6\n100\n101\n2");
}

#[test]
fn closure_handler_shares_captured_data_across_workers() {
    let port = free_port();
    let src = format!(
        "fn main() {{\n  let greeting = \"hello\"\n  let table = {{\"a\": 41}}\n  unwrap(http_serve_pool({port}, 4, fn(req) {{\n    if req[\"path\"] == \"/quit\" {{ exit(0) }}\n    return greeting + \" \" + str(table[\"a\"] + 1)\n  }}))\n}}\n"
    );
    let _srv = start(&src, port);
    for r in fire(port, "/x", 12) {
        assert_eq!(r, (200, "hello 42".to_string()));
    }
}

fn counter_server(port: u16) -> String {
    format!(
        "fn main() {{\n  unwrap(http_serve_pool({port}, 8, fn(req) {{\n    let p = req[\"path\"]\n    if p == \"/quit\" {{ exit(0) }}\n    if p == \"/inc\" {{\n      shared_update(\"n\", fn(v) {{\n        sleep_ms(5)\n        if v == None {{ return 1 }}\n        return v + 1\n      }})\n      return \"ok\"\n    }}\n    if p == \"/racy\" {{\n      let v = shared_get(\"r\")\n      sleep_ms(5)\n      if v == None {{ shared_set(\"r\", 1) }} else {{ shared_set(\"r\", v + 1) }}\n      return \"ok\"\n    }}\n    if p == \"/boom\" {{\n      shared_update(\"n\", fn(v) {{ return unwrap(parse_int(\"x\")) }})\n      return \"unreachable\"\n    }}\n    if p == \"/get\" {{ return str(shared_get(\"n\")) }}\n    if p == \"/getr\" {{ return str(shared_get(\"r\")) }}\n    return \"?\"\n  }}))\n}}\n"
    )
}

#[test]
fn shared_update_is_atomic_across_eight_workers() {
    let port = free_port();
    let _srv = start(&counter_server(port), port);
    let replies = fire(port, "/inc", 64);
    assert!(replies.iter().all(|r| r.0 == 200), "{replies:?}");
    // 64 increments, each holding the cell lock for 5 ms, must all land.
    assert_eq!(get(port, "/get"), (200, "64".to_string()));
}

#[test]
fn control_unlocked_read_then_write_loses_updates() {
    let port = free_port();
    let _srv = start(&counter_server(port), port);
    let replies = fire(port, "/racy", 64);
    assert!(replies.iter().all(|r| r.0 == 200), "{replies:?}");
    let (status, body) = get(port, "/getr");
    assert_eq!(status, 200);
    let n: i64 = body.parse().unwrap();
    println!("racy control: {n} of 64 increments survived without the lock");
    assert!(n < 64, "expected lost updates without the lock, got {n}: the atomic test would prove nothing");
}

#[test]
fn a_panic_inside_update_gives_500_and_keeps_the_old_value() {
    let port = free_port();
    let _srv = start(&counter_server(port), port);
    fire(port, "/inc", 3);
    assert_eq!(get(port, "/get"), (200, "3".to_string()));
    let (status, _) = get(port, "/boom");
    assert_eq!(status, 500);
    assert_eq!(get(port, "/get"), (200, "3".to_string()));
    // and the cell is still usable afterwards
    fire(port, "/inc", 2);
    assert_eq!(get(port, "/get"), (200, "5".to_string()));
}
