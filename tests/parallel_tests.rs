// oxidized/tests/parallel_tests.rs — http_serve_pool (parallel handlers) and
// with_lock, exercised through the real `oxidized` binary and real sockets.
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_parallel_tests");
    fs::create_dir_all(&d).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    d.join(format!("{}_{n}_{}", std::process::id(), name))
}

fn write_ox(src: &str) -> std::path::PathBuf {
    let p = tmp("p.ox");
    fs::write(&p, src).unwrap();
    p
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn oxidized(sub: &str, src: &str) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(sub).arg(write_ox(src)).output().unwrap();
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

/// Starts `src` (which must serve on `port` and exit(0) on /quit) and waits until it accepts.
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

fn get(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let _ = write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn pool_program(port: u16, workers: i64) -> String {
    format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    if req[\"path\"] == \"/slow\" {{\n        sleep_ms(500)\n        return \"slow done\"\n    }}\n    if req[\"path\"] == \"/panic\" {{\n        return unwrap(parse_int(\"x\"))\n    }}\n    return \"fast\"\n}}\nfn main() {{\n    unwrap(http_serve_pool({port}, {workers}, handle))\n}}\n"
    )
}

#[test]
fn handlers_run_in_parallel() {
    let port = free_port();
    let _srv = start(&pool_program(port, 8), port);
    let t = Instant::now();
    let ths: Vec<_> = (0..8).map(|_| std::thread::spawn(move || get(port, "/slow"))).collect();
    let replies: Vec<String> = ths.into_iter().map(|h| h.join().unwrap()).collect();
    let dt = t.elapsed();
    assert!(replies.iter().all(|r| r.starts_with("HTTP/1.1 200") && r.ends_with("slow done")), "{replies:?}");
    // Serial would take 8 x 500 ms = 4 s. Allow generous scheduling slack but still prove overlap.
    assert!(dt < Duration::from_millis(2000), "8 x 500ms took {dt:?}: handlers did not overlap");
}

#[test]
fn a_panicking_handler_gives_500_and_the_pool_survives() {
    let port = free_port();
    let _srv = start(&pool_program(port, 4), port);
    for _ in 0..6 {
        let r = get(port, "/panic");
        assert!(r.starts_with("HTTP/1.1 500"), "{r}");
    }
    // 6 panics > 4 workers: every worker survived at least one.
    let ok = get(port, "/");
    assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with("fast"), "{ok}");
}

#[test]
fn a_stalled_client_does_not_block_the_pool() {
    let port = free_port();
    let _srv = start(&pool_program(port, 2), port);
    let mut stalled = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stalled.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n").unwrap();
    let t = Instant::now();
    let ok = get(port, "/");
    assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn one_worker_is_serial_but_correct() {
    let port = free_port();
    let _srv = start(&pool_program(port, 1), port);
    let t = Instant::now();
    let ths: Vec<_> = (0..3).map(|_| std::thread::spawn(move || get(port, "/slow"))).collect();
    let replies: Vec<String> = ths.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(replies.iter().all(|r| r.starts_with("HTTP/1.1 200")), "{replies:?}");
    assert!(t.elapsed() >= Duration::from_millis(1400), "1 worker should serialize 3 x 500ms, took {:?}", t.elapsed());
}

#[test]
fn bad_worker_counts_and_ports_are_errs() {
    let (ok, out, err) = oxidized(
        "run",
        "fn handle(req) {\n    return \"x\"\n}\nfn main() {\n    print(is_err(http_serve_pool(0, 0, handle)))\n    print(is_err(http_serve_pool(0, 65, handle)))\n    print(is_err(http_serve_pool(0, -3, handle)))\n    print(is_err(http_serve_pool(99999, 2, handle)))\n}\n",
    );
    assert!(ok, "{err}");
    assert_eq!(out, "true\ntrue\ntrue\ntrue");
}

#[test]
fn wrong_arity_handler_is_rejected_and_closures_are_accepted() {
    let two = "fn two(a, b) {\n    return \"x\"\n}\nfn main() {\n    unwrap(http_serve_pool(0, 2, two))\n}\n";
    let (ok, _, err) = oxidized("check", two);
    assert!(!ok, "a two-parameter handler should be rejected");
    assert!(err.contains("http_serve_pool") && err.contains("exactly one parameter"), "{err}");
    // Closures used to be rejected (each worker needed its own copy); values are
    // thread-safe now, so a closure is a legal handler.
    for good in [
        "fn main() {\n    unwrap(http_serve_pool(0, 2, fn(r) { return \"x\" }))\n}\n",
        "fn main() {\n    let h = fn(r) { return \"x\" }\n    unwrap(http_serve_pool(0, 2, h))\n}\n",
    ] {
        let (ok, _, err) = oxidized("check", good);
        assert!(ok, "closure handler should be accepted: {good}\n{err}");
    }
}

#[test]
fn with_lock_returns_the_value_and_can_be_reused() {
    let (ok, out, err) = oxidized(
        "run",
        "fn main() {\n    print(with_lock(\"a\", fn() { return 5 }))\n    print(with_lock(\"a\", fn() { return \"again\" }))\n    print(with_lock(\"b\", fn() { return with_lock(\"c\", fn() { return 7 }) }))\n}\n",
    );
    assert!(ok, "{err}");
    assert_eq!(out, "5\nagain\n7");
}

#[test]
fn with_lock_prevents_lost_updates_across_workers() {
    let file = tmp("counter.txt");
    fs::write(&file, "0").unwrap();
    let path = file.display().to_string().replace('\\', "/");
    let port = free_port();
    let src = format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    if req[\"path\"] == \"/inc\" {{\n        with_lock(\"counter\", fn() {{\n            let n = unwrap(parse_int(unwrap(read_file(\"{path}\"))))\n            sleep_ms(5)\n            unwrap(write_file(\"{path}\", str(n + 1)))\n            return n\n        }})\n        return \"ok\"\n    }}\n    return unwrap(read_file(\"{path}\"))\n}}\nfn main() {{\n    unwrap(http_serve_pool({port}, 8, handle))\n}}\n"
    );
    let _srv = start(&src, port);
    // 60 concurrent read-modify-write requests across 8 workers. The 5ms sleep inside the
    // critical section makes lost updates certain without the lock.
    let ths: Vec<_> = (0..60).map(|_| std::thread::spawn(move || get(port, "/inc"))).collect();
    for h in ths {
        let r = h.join().unwrap();
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    }
    let r = get(port, "/count");
    assert!(r.ends_with("60"), "lost updates under the lock: {r}");
}
