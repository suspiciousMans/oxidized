// oxidized/tests/run_cleanup_tests.rs — `oxidized run` must not leave the program it
// started running when the wrapper is killed, and must keep forwarding exit codes,
// arguments and output. Real binary, real sockets, real processes.
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn write_ox(src: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_run_cleanup_tests");
    fs::create_dir_all(&d).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let p = d.join(format!("{}_{n}_prog.ox", std::process::id()));
    fs::write(&p, src).unwrap();
    p
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn accepts(port: u16) -> bool {
    TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_millis(300)).is_ok()
}

fn http_get(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let _ = write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

#[test]
#[cfg(windows)] // needs the Windows-only sqlite DLL loader / taskkill
fn killing_the_wrapper_also_stops_the_server_it_started() {
    let port = free_port();
    let src = format!(
        "fn handle(req) {{\n    if req[\"path\"] == \"/quit\" {{\n        exit(0)\n    }}\n    return \"alive\"\n}}\nfn main() {{\n    unwrap(http_serve({port}, handle))\n}}\n"
    );
    let mut wrapper = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox(&src))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // The server must really be up first: this is what makes the test meaningful.
    let started = Instant::now();
    while !accepts(port) {
        assert!(started.elapsed() < Duration::from_secs(120), "the server never started");
        std::thread::sleep(Duration::from_millis(200));
    }
    let reply = http_get(port, "/");
    assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with("alive"), "server not serving: {reply}");

    // Hard-kill ONLY the wrapper (no /T: the child must die because of the Job Object, not the kill).
    let out = Command::new("taskkill").args(["/F", "/PID", &wrapper.id().to_string()]).output().unwrap();
    assert!(out.status.success(), "taskkill failed: {}", String::from_utf8_lossy(&out.stdout));
    let _ = wrapper.wait();

    let t = Instant::now();
    while accepts(port) {
        if t.elapsed() > Duration::from_secs(10) {
            let _ = http_get(port, "/quit"); // do not leak the orphan out of the test
            panic!("the server was still accepting connections 10 s after its wrapper was killed (orphaned)");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_exit_code_of_the_program_is_the_exit_code_of_run() {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox("fn main() {\n    exit(7)\n}\n"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn program_arguments_still_reach_args() {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox("fn main() {\n    print(args()[1])\n    print(args()[2])\n    print(len(args()))\n}\n"))
        .args(["hello", "world"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end(), "hello\nworld\n3");
}

#[test]
fn output_is_still_streamed_and_a_failing_program_still_fails() {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized"))
        .arg("run")
        .arg(write_ox("fn main() {\n    print(\"line one\")\n    print(unwrap(parse_int(\"zz\")))\n}\n"))
        .output()
        .unwrap();
    assert!(!out.status.success(), "a panicking program must make `run` fail");
    assert!(String::from_utf8_lossy(&out.stdout).contains("line one"));
}
