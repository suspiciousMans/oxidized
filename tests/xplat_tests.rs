// Cross-platform crypto and random tests for PBKDF2, random_bytes, password_hash, and unix implementation

use std::env;
use std::process::Command;

fn run_oxidized_test(program: &str) -> (bool, String) {
    let test_name = format!("xplat_test_{}", uuid::Uuid::new_v4().to_string().replace("-", ""));
    let test_file = format!("C:/Users/james/AppData/Local/hermes/profiles/rei/cache/scratch/{}.ox", test_name);
    std::fs::write(&test_file, program).expect("Failed to write test file");
    
    let output = Command::new("C:/Users/james/oxidized_repo/target/release/oxidized.exe")
        .arg("run")
        .arg(&test_file)
        .output()
        .expect("Failed to run oxidized");
    
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let success = output.status.success();
    
    let output = if success { stdout } else { stderr };
    let _ = std::fs::remove_file(&test_file);
    
    (success, output)
}

#[test]
fn test_pbkdf2_pure_backend_single_iteration() {
    // Force pure Rust backend by pointing to nonexistent DLL
    let program = r#"
fn main() {
    let result = pbkdf2_sha256("password", "salt", 1, 32);
    match result {
        Ok(hash) => println!("{}", hash),
        Err(e) => println!("ERROR: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "PBKDF2 test failed: {}", output);
    // Expected from Python: hashlib.pbkdf2_hmac('sha256', b'password', b'salt', 1, 32).hex()
    let expected = "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b";
    assert!(output.trim().contains(expected), 
        "PBKDF2(1 iter) mismatch: got {}, expected {}", output.trim(), expected);
}

#[test]
fn test_pbkdf2_pure_backend_high_iterations() {
    // Test with 4096 iterations (standard for PBKDF2)
    let program = r#"
fn main() {
    let result = pbkdf2_sha256("password", "salt", 4096, 32);
    match result {
        Ok(hash) => println!("{}", hash),
        Err(e) => println!("ERROR: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "PBKDF2 test failed: {}", output);
    // Expected from Python: hashlib.pbkdf2_hmac('sha256', b'password', b'salt', 4096, 32).hex()
    let expected = "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a";
    assert!(output.trim().contains(expected),
        "PBKDF2(4096 iter) mismatch: got {}, expected {}", output.trim(), expected);
}

#[test]
fn test_pbkdf2_multiblock_case() {
    // Test with long password and salt (multi-block case)
    let program = r#"
fn main() {
    let result = pbkdf2_sha256("passwordPASSWORDpassword", "saltSALTsaltSALTsaltSALTsaltSALTsalt", 4096, 32);
    match result {
        Ok(hash) => println!("{}", hash),
        Err(e) => println!("ERROR: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "PBKDF2 multiblock test failed: {}", output);
    // Expected from Python: hashlib.pbkdf2_hmac('sha256', b'passwordPASSWORDpassword', 
    //                                            b'saltSALTsaltSALTsaltSALTsaltSALTsalt', 4096, 32).hex()
    let expected = "348c89dbcbd32b2f32d814b8116e84cf2b17347ebc1800181c4e2a1fb8dd53e1";
    assert!(output.trim().contains(expected),
        "PBKDF2(multiblock) mismatch: got {}, expected {}", output.trim(), expected);
}

#[test]
fn test_pbkdf2_10000_iterations() {
    // Test with 10000 iterations
    let program = r#"
fn main() {
    let result = pbkdf2_sha256("password", "salt", 10000, 32);
    match result {
        Ok(hash) => println!("{}", hash),
        Err(e) => println!("ERROR: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "PBKDF2 test failed: {}", output);
    // Expected from Python: hashlib.pbkdf2_hmac('sha256', b'password', b'salt', 10000, 32).hex()
    let expected = "5ec02b91a4b59c6f59dd5fbe4ca649ece4fa8568cdb8ba36cf41426e8805522b";
    assert!(output.trim().contains(expected),
        "PBKDF2(10000 iter) mismatch: got {}, expected {}", output.trim(), expected);
}

#[test]
fn test_random_bytes_hex_with_fallback() {
    // Test random_bytes_hex with pure Rust backend
    let program = r#"
fn main() {
    let result = random_bytes_hex(16);
    match result {
        Ok(hex) => {
            if len(hex) == 32 {
                println!("OK: got 32 hex chars for 16 bytes")
            } else {
                println!("ERROR: expected 32 hex chars, got {}", len(hex))
            }
        },
        Err(e) => println!("ERROR: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "random_bytes_hex test failed: {}", output);
    assert!(output.contains("OK: got 32 hex chars"), "random_bytes_hex output mismatch: {}", output);
}

#[test]
fn test_random_bytes_randomness() {
    // Test that two calls to random_bytes_hex return different values
    let program = r#"
fn main() {
    let result1 = random_bytes_hex(16);
    let result2 = random_bytes_hex(16);
    match (result1, result2) {
        (Ok(h1), Ok(h2)) => {
            if h1 == h2 {
                println!("ERROR: two random calls returned the same value")
            } else {
                println!("OK: two random calls differ")
            }
        },
        _ => println!("ERROR: random_bytes_hex failed"),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "random_bytes randomness test failed: {}", output);
    assert!(output.contains("OK: two random calls differ"), 
        "random bytes should differ between calls: {}", output);
}

#[test]
fn test_password_hash_roundtrip_with_fallback() {
    // Test password_hash and password_verify with pure Rust backend
    let program = r#"
fn main() {
    let password = "my_secret_password";
    let hash_result = password_hash(password);
    match hash_result {
        Ok(hash) => {
            let verified = password_verify(password, hash);
            if verified {
                println!("OK: password verified")
            } else {
                println!("ERROR: password verification failed")
            }
        },
        Err(e) => println!("ERROR: password_hash failed: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "password_hash test failed: {}", output);
    assert!(output.contains("OK: password verified"), "password roundtrip failed: {}", output);
}

#[test]
fn test_password_hash_wrong_password_fails() {
    // Test that verifying with wrong password fails
    let program = r#"
fn main() {
    let password = "my_secret_password";
    let wrong_password = "different_password";
    let hash_result = password_hash(password);
    match hash_result {
        Ok(hash) => {
            let verified = password_verify(wrong_password, hash);
            if verified {
                println!("ERROR: wrong password verified!")
            } else {
                println!("OK: wrong password correctly rejected")
            }
        },
        Err(e) => println!("ERROR: password_hash failed: {}", e),
    }
}
"#;
    
    env::set_var("OXIDIZED_BCRYPT_DLL", "C:/nope.dll");
    let (success, output) = run_oxidized_test(program);
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    
    assert!(success, "password verify test failed: {}", output);
    assert!(output.contains("OK: wrong password correctly rejected"), 
        "wrong password should fail verification: {}", output);
}

#[test]
fn test_pbkdf2_default_backend() {
    // Test PBKDF2 with default backend (bcrypt.dll if available on Windows)
    // This will use bcrypt if available, pure Rust as fallback
    let program = r#"
fn main() {
    let result = pbkdf2_sha256("password", "salt", 4096, 32);
    match result {
        Ok(hash) => println!("{}", hash),
        Err(e) => println!("ERROR: {}", e),
    }
}
"#;
    
    // Remove the forced fallback env var to use default backend
    env::remove_var("OXIDIZED_BCRYPT_DLL");
    let (success, output) = run_oxidized_test(program);
    
    assert!(success, "PBKDF2 default backend test failed: {}", output);
    // Should get the correct result regardless of which backend is used
    let expected = "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a";
    assert!(output.trim().contains(expected),
        "PBKDF2(default backend) mismatch: got {}, expected {}", output.trim(), expected);
}
