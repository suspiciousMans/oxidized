/// Tests for the run cleanup on Windows job objects.
/// Tests that killing the wrapper also kills the child process.

#[test]
fn test_run_cleanup_wrapper_kill() {
    use std::path::Path;
    use std::process::Command;
    use std::thread;
    use std::time::{Duration, Instant};

    // Create a temporary HTTP server program.
    let scratch_dir = std::env::temp_dir().join("ox_run_cleanup_tests");
    std::fs::create_dir_all(&scratch_dir).ok();
    
    let ox_file = scratch_dir.join("http_server.ox");
    let rust_code = r#"
fn main() {
    let port = args()[1] as Int;
    match http_serve(port, handle) {
        Result::Ok(_) => {},
        Result::Err(e) => {
            print("Server failed: {e}");
            exit(1);
        }
    }
}

fn handle(req) {
    if req["path"] == "/quit" {
        exit(0);
    }
    return {
        "status": 200,
        "body": "ok"
    };
}
"#;
    std::fs::write(&ox_file, rust_code).expect("Failed to write test .ox file");

    // Find a random port in the 53000-53999 range
    let port = 53000 + (std::process::id() % 1000);

    // Spawn: `oxidized run http_server.ox <port>`
    let oxidized_exe = Path::new("target/release/oxidized.exe");
    if !oxidized_exe.exists() {
        eprintln!("Skipping test: oxidized.exe not found at {:?}", oxidized_exe);
        return;
    }

    let mut child_proc = Command::new(oxidized_exe)
        .arg("run")
        .arg(&ox_file)
        .arg(port.to_string())
        .spawn()
        .expect("Failed to spawn oxidized run");

    let wrapper_pid = child_proc.id();

    // Wait briefly for the server to start
    thread::sleep(Duration::from_millis(500));

    // Check that the port is accepting connections
    let port_active_before = is_port_open(port);
    println!("Port {} active before kill: {}", port, port_active_before);

    // Kill the wrapper process
    Command::new("taskkill")
        .arg("/F")
        .arg("/PID")
        .arg(wrapper_pid.to_string())
        .output()
        .expect("Failed to run taskkill");

    // Wait for the process to die
    let _ = child_proc.wait();

    // Give the OS a moment to clean up
    thread::sleep(Duration::from_millis(500));

    // Now check: port should NOT be accepting within 10 seconds
    let start = Instant::now();
    let mut port_still_open = is_port_open(port);
    while port_still_open && start.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(100));
        port_still_open = is_port_open(port);
    }

    println!("Port {} still open after kill: {}", port, port_still_open);
    assert!(!port_still_open, "Port should be closed after wrapper is killed");

    // Also check that no leftover _ox_bin_* process exists for this program
    let output = Command::new("tasklist")
        .output()
        .expect("Failed to run tasklist");
    let tasklist = String::from_utf8_lossy(&output.stdout);
    let has_leftover = tasklist.contains("_ox_bin_http_server");
    println!("Leftover _ox_bin_* process: {}", has_leftover);
    assert!(!has_leftover, "No leftover binary process should exist");
}

#[test]
fn test_run_exit_code_propagation() {
    use std::path::Path;
    use std::process::Command;

    let scratch_dir = std::env::temp_dir().join("ox_run_cleanup_tests");
    std::fs::create_dir_all(&scratch_dir).ok();

    let ox_file = scratch_dir.join("exit_code.ox");
    let rust_code = r#"
fn main() {
    exit(7)
}
"#;
    std::fs::write(&ox_file, rust_code).expect("Failed to write test .ox file");

    let oxidized_exe = Path::new("target/release/oxidized.exe");
    if !oxidized_exe.exists() {
        eprintln!("Skipping test: oxidized.exe not found at {:?}", oxidized_exe);
        return;
    }

    let output = Command::new(oxidized_exe)
        .arg("run")
        .arg(&ox_file)
        .output()
        .expect("Failed to spawn oxidized run");

    let exit_code = output.status.code().unwrap_or(-1);
    println!("Exit code: {}", exit_code);
    assert_eq!(exit_code, 7, "Child's exit code (7) should propagate");
}

#[test]
fn test_run_program_arguments() {
    use std::path::Path;
    use std::process::Command;

    let scratch_dir = std::env::temp_dir().join("ox_run_cleanup_tests");
    std::fs::create_dir_all(&scratch_dir).ok();

    let ox_file = scratch_dir.join("args.ox");
    let rust_code = r#"
fn main() {
    let a = args()
    print(len(a))
}
"#;
    std::fs::write(&ox_file, rust_code).expect("Failed to write test .ox file");

    let oxidized_exe = Path::new("target/release/oxidized.exe");
    if !oxidized_exe.exists() {
        eprintln!("Skipping test: oxidized.exe not found at {:?}", oxidized_exe);
        return;
    }

    let output = Command::new(oxidized_exe)
        .arg("run")
        .arg(&ox_file)
        .arg("arg1")
        .arg("arg2")
        .output()
        .expect("Failed to spawn oxidized run");

    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("Stdout: {}", stdout);
    // args() returns [program_name, "arg1", "arg2"], so length should be 3
    assert!(
        stdout.contains("3"),
        "Program should receive arguments; expected args length 3"
    );
}

#[test]
fn test_run_stdout_streaming() {
    use std::path::Path;
    use std::process::Command;

    let scratch_dir = std::env::temp_dir().join("ox_run_cleanup_tests");
    std::fs::create_dir_all(&scratch_dir).ok();

    let ox_file = scratch_dir.join("streaming.ox");
    let rust_code = r#"
fn main() {
    print("line1")
    print("line2")
    print("line3")
}
"#;
    std::fs::write(&ox_file, rust_code).expect("Failed to write test .ox file");

    let oxidized_exe = Path::new("target/release/oxidized.exe");
    if !oxidized_exe.exists() {
        eprintln!("Skipping test: oxidized.exe not found at {:?}", oxidized_exe);
        return;
    }

    let output = Command::new(oxidized_exe)
        .arg("run")
        .arg(&ox_file)
        .output()
        .expect("Failed to spawn oxidized run");

    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("Stdout:\n{}", stdout);
    assert!(stdout.contains("line1"), "Should contain 'line1'");
    assert!(stdout.contains("line2"), "Should contain 'line2'");
    assert!(stdout.contains("line3"), "Should contain 'line3'");
}

fn is_port_open(port: u32) -> bool {
    match std::net::TcpStream::connect(format!("127.0.0.1:{}", port)) {
        Ok(_) => true,
        Err(_) => false,
    }
}
