// Binary I/O runtime for oxidized.
// Provides: read_bytes(path), write_bytes(path, bytes), hex_encode(bytes),
// hex_decode(hex_string), base64_encode(bytes), base64_decode(string)
// Bytes are represented as Lists of integers (0-255).

pub const RUNTIME: &str = r##"
// read_bytes(path) -> Result<List<Int>>
// Reads a file and returns its bytes as a list of integers (0-255).
fn read_bytes(path: String) -> Result {
    // This is a native function; see the implementation in Rust.
}

// write_bytes(path, bytes) -> Result<None>
// Atomically writes bytes (a List<Int> where each is 0..=255) to a file.
// Replaces the file if it exists. Returns Ok(None) on success, Err(message) on failure.
fn write_bytes(path: String, bytes: List) -> Result {
    // This is a native function; see the implementation in Rust.
}

// hex_encode(bytes: List) -> String
// Encodes a list of bytes as a hex string (lowercase).
fn hex_encode(bytes: List) -> String {
    // This is a native function; see the implementation in Rust.
}

// hex_decode(hex: String) -> Result
// Decodes a hex string (case-insensitive) to a list of bytes.
fn hex_decode(hex: String) -> Result {
    // This is a native function; see the implementation in Rust.
}

// base64_encode(bytes: List) -> String
// Encodes a list of bytes as a base64 string.
fn base64_encode(bytes: List) -> String {
    // This is a native function; see the implementation in Rust.
}

// base64_decode(s: String) -> Result
// Decodes a base64 string to a list of bytes.
fn base64_decode(s: String) -> Result {
    // This is a native function; see the implementation in Rust.
}
"##;
