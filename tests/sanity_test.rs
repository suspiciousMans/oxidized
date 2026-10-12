use std::io::{Read, Write};
use std::net::TcpListener;

fn test_simple() {
    println!("Starting simple keep-alive test");
    let port = 19999u16;
    
    // Simple listener to accept and respond
    std::thread::spawn(move || {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("Bind failed");
        println!("Listener bound to port {}", port);
        if let Ok((mut stream, _)) = listener.accept() {
            println!("Accepted connection");
            let mut buf = vec![0u8; 1024];
            match stream.read(&mut buf) {
                Ok(n) => {
                    println!("Read {} bytes", n);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    println!("Request: {}", req);
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
                }
                Err(e) => println!("Read error: {}", e),
            }
        }
    });
    
    // Give server time to start
    std::thread::sleep(std::time::Duration::from_millis(500));
    
    // Connect and send request
    match std::net::TcpStream::connect(("127.0.0.1", port)) {
        Ok(mut stream) => {
            println!("Connected");
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
            let _ = stream.write_all(b"GET / HTTP/1.1\r\nHost: test\r\n\r\n");
            println!("Sent request");
            
            let mut buf = vec![0u8; 1024];
            match stream.read(&mut buf) {
                Ok(n) => {
                    println!("Got response: {} bytes", n);
                    println!("{}", String::from_utf8_lossy(&buf[..n]));
                }
                Err(e) => println!("Read error: {}", e),
            }
        }
        Err(e) => println!("Connect error: {}", e),
    }
    
    println!("Test complete");
}

#[test]
fn test_sanity() {
    test_simple();
}
