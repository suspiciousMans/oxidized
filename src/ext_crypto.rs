// oxidized/src/ext_crypto.rs — crypto builtins with Windows bcrypt.dll and Unix pure-Rust fallback.

pub const RUNTIME: &str = r##"
// ================================================================ shared utilities
fn __ox_hex_encode_internal(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>()
}

fn __ox_hex_decode_internal(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let mut result = Vec::new();
    for i in (0..s.len()).step_by(2) {
        let byte = u8::from_str_radix(&s[i..i + 2], 16).ok()?;
        result.push(byte);
    }
    Some(result)
}

fn __ox_const_time_cmp(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ================================================================ pure Rust SHA256 for PBKDF2 and random
fn __ox_sha256_bytes_pure(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3].wrapping_add(t1);
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = t1.wrapping_add(t2);
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

// HMAC-SHA256 helper: compute HMAC(key, message)
fn __ox_hmac_sha256_internal(key: &[u8], message: &[u8]) -> [u8; 32] {
    // If key is longer than 64 bytes, hash it first
    let mut k = key.to_vec();
    if k.len() > 64 {
        k = __ox_sha256_bytes_pure(&k).to_vec();
    }
    // Pad key to 64 bytes
    k.resize(64, 0);
    
    // XOR key with ipad (0x36) and opad (0x5c)
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    
    // Inner: SHA256(ipad || message)
    let mut inner_msg = ipad.to_vec();
    inner_msg.extend_from_slice(message);
    let inner_hash = __ox_sha256_bytes_pure(&inner_msg);
    
    // Outer: SHA256(opad || inner_hash)
    let mut outer_msg = opad.to_vec();
    outer_msg.extend_from_slice(&inner_hash);
    __ox_sha256_bytes_pure(&outer_msg)
}

// PBKDF2-HMAC-SHA256 in pure Rust (for Unix or as Windows fallback)
fn __ox_pbkdf2_hmac_sha256_pure(password: &[u8], salt: &[u8], iterations: u64, bytes: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes as usize);
    let mut i = 1u32;
    
    while (out.len() as u32) < bytes {
        // U_1 = HMAC-SHA256(password, salt || i)
        let mut salt_with_counter = salt.to_vec();
        salt_with_counter.extend_from_slice(&i.to_be_bytes());
        let mut u = __ox_hmac_sha256_internal(password, &salt_with_counter).to_vec();
        let mut t = u.clone();
        
        // U_j = HMAC-SHA256(password, U_(j-1)) for j = 2 to iterations
        for _ in 1..iterations {
            u = __ox_hmac_sha256_internal(password, &u).to_vec();
            
            // XOR into accumulator
            for j in 0..u.len() {
                t[j] ^= u[j];
            }
        }
        
        out.extend_from_slice(&t);
        i = i.wrapping_add(1);
    }
    
    out.truncate(bytes as usize);
    out
}

// ================================================================ Windows bcrypt (when available)
#[cfg(windows)]
mod __ox_bcrypt {
    use std::ffi::{c_char, c_uint, c_void, CString};
    use std::sync::OnceLock;

    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub type NTSTATUS = i32;
    pub type BcryptAlgHandle = *mut c_void;

    type BCryptOpenAlgorithmProviderFn = unsafe extern "system" fn(
        *mut BcryptAlgHandle,
        *const u16,
        *const u16,
        c_uint,
    ) -> NTSTATUS;

    type BCryptCloseAlgorithmProviderFn = unsafe extern "system" fn(BcryptAlgHandle, c_uint) -> NTSTATUS;

    type BCryptDeriveKeyPBKDF2Fn = unsafe extern "system" fn(
        BcryptAlgHandle,
        *const u8,
        c_uint,
        *const u8,
        c_uint,
        u64,
        *mut u8,
        c_uint,
        c_uint,
    ) -> NTSTATUS;

    type BCryptGenRandomFn = unsafe extern "system" fn(
        BcryptAlgHandle,
        *mut u8,
        c_uint,
        c_uint,
    ) -> NTSTATUS;

    pub struct BcryptApi {
        #[allow(dead_code)]
        pub lib: *mut c_void,
        pub open: BCryptOpenAlgorithmProviderFn,
        pub close: BCryptCloseAlgorithmProviderFn,
        pub derive: BCryptDeriveKeyPBKDF2Fn,
        pub gen_random: BCryptGenRandomFn,
    }

    unsafe impl Send for BcryptApi {}
    unsafe impl Sync for BcryptApi {}

    unsafe fn load_api(dll_path: &str) -> Result<BcryptApi, String> {
        let c = CString::new(dll_path).map_err(|_| "invalid DLL path".to_string())?;
        let lib = LoadLibraryA(c.as_ptr());
        if lib.is_null() {
            return Err("failed to load bcrypt.dll".to_string());
        }

        let open_bytes = b"BCryptOpenAlgorithmProvider\0";
        let close_bytes = b"BCryptCloseAlgorithmProvider\0";
        let derive_bytes = b"BCryptDeriveKeyPBKDF2\0";
        let gen_random_bytes = b"BCryptGenRandom\0";

        let open_ptr = GetProcAddress(lib, open_bytes.as_ptr() as *const c_char);
        let close_ptr = GetProcAddress(lib, close_bytes.as_ptr() as *const c_char);
        let derive_ptr = GetProcAddress(lib, derive_bytes.as_ptr() as *const c_char);
        let gen_random_ptr = GetProcAddress(lib, gen_random_bytes.as_ptr() as *const c_char);

        if open_ptr.is_null() || close_ptr.is_null() || derive_ptr.is_null() || gen_random_ptr.is_null() {
            return Err("failed to load bcrypt functions".to_string());
        }

        Ok(BcryptApi {
            lib,
            open: std::mem::transmute(open_ptr),
            close: std::mem::transmute(close_ptr),
            derive: std::mem::transmute(derive_ptr),
            gen_random: std::mem::transmute(gen_random_ptr),
        })
    }

    static BCRYPT: OnceLock<Result<BcryptApi, String>> = OnceLock::new();

    pub fn get() -> Result<&'static BcryptApi, String> {
        BCRYPT
            .get_or_init(|| unsafe {
                let dll_path = std::env::var("OXIDIZED_BCRYPT_DLL").unwrap_or_else(|_| "bcrypt.dll".to_string());
                load_api(&dll_path)
            })
            .as_ref()
            .map_err(|e| e.clone())
    }

    pub fn utf16_nul(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }
}

// ================================================================ Unix random bytes from /dev/urandom
#[cfg(unix)]
fn __ox_os_random_bytes(n: usize) -> Option<Vec<u8>> {
    if n == 0 {
        return Some(Vec::new());
    }
    // Read exactly n bytes from /dev/urandom using File::open + read_exact
    use std::io::Read;
    let mut file = match std::fs::File::open("/dev/urandom") {
        Ok(f) => f,
        Err(_) => return None,
    };
    let mut buf = vec![0u8; n];
    match file.read_exact(&mut buf) {
        Ok(_) => Some(buf),
        Err(_) => None,
    }
}

#[cfg(not(any(windows, unix)))]
fn __ox_os_random_bytes(_n: usize) -> Option<Vec<u8>> {
    None // no OS randomness available (e.g. wasm)
}

#[cfg(windows)]
fn __ox_os_random_bytes(n: usize) -> Option<Vec<u8>> {
    if n == 0 {
        return Some(Vec::new());
    }
    
    // Try bcrypt first
    if let Some(api) = __ox_bcrypt::get().ok() {
        let mut buf = vec![0u8; n];
        let status = unsafe { (api.gen_random)(std::ptr::null_mut(), buf.as_mut_ptr(), n as u32, 0x2) };
        if status == 0 {
            return Some(buf);
        }
    }
    
    // Fallback to SystemFunction036 (RtlGenRandom) from advapi32
    unsafe {
        use std::ffi::{c_char, c_void};
        
        extern "system" {
            fn LoadLibraryA(name: *const c_char) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        
        let advapi32_name = b"advapi32.dll\0";
        let lib = LoadLibraryA(advapi32_name.as_ptr() as *const c_char);
        if lib.is_null() {
            return None;
        }
        
        let fn_name = b"SystemFunction036\0";
        let sys_fn = GetProcAddress(lib, fn_name.as_ptr() as *const c_char);
        if sys_fn.is_null() {
            return None;
        }
        
        let mut buf = vec![0u8; n];
        let system_fn: extern "system" fn(*mut u8, u32) -> u32 = std::mem::transmute(sys_fn);
        let status = system_fn(buf.as_mut_ptr(), n as u32);
        
        if status != 0 {
            Some(buf)
        } else {
            None
        }
    }
}

// ================================================================ pbkdf2_sha256
pub fn __ox_pbkdf2_sha256(
    password: DynamicValue,
    salt: DynamicValue,
    iterations: DynamicValue,
    bytes: DynamicValue,
) -> DynamicValue {
    let password = __ox_str_arg(&password, "pbkdf2_sha256");
    let salt = __ox_str_arg(&salt, "pbkdf2_sha256");

    let iterations = match iterations {
        DynamicValue::Int(i) if (1..=10_000_000).contains(&i) => i as u64,
        _ => return __ox_result_err("pbkdf2_sha256: iterations must be in 1..=10_000_000".to_string()),
    };

    let bytes = match bytes {
        DynamicValue::Int(b) if (1..=1024).contains(&b) => b as u32,
        _ => return __ox_result_err("pbkdf2_sha256: bytes must be in 1..=1024".to_string()),
    };

    // On Windows, try bcrypt.dll first (faster); fall back to pure Rust.
    #[cfg(windows)]
    {
        if let Ok(api) = __ox_bcrypt::get() {
            unsafe {
                let mut alg_handle: __ox_bcrypt::BcryptAlgHandle = std::ptr::null_mut();
                let alg_id = __ox_bcrypt::utf16_nul("SHA256");

                let status = (api.open)(
                    &mut alg_handle,
                    alg_id.as_ptr(),
                    std::ptr::null(),
                    0x8,
                );

                if status == 0 {
                    let mut derived_key = vec![0u8; bytes as usize];
                    let password_bytes = password.as_bytes();
                    let salt_bytes = salt.as_bytes();

                    let status = (api.derive)(
                        alg_handle,
                        password_bytes.as_ptr() as *mut u8,
                        password_bytes.len() as u32,
                        salt_bytes.as_ptr() as *mut u8,
                        salt_bytes.len() as u32,
                        iterations,
                        derived_key.as_mut_ptr(),
                        bytes,
                        0,
                    );

                    let _ = (api.close)(alg_handle, 0);

                    if status == 0 {
                        return __ox_result_ok(DynamicValue::Str(__ox_hex_encode_internal(&derived_key)));
                    }
                }
            }
        }
    }

    // Pure Rust fallback (Unix or Windows DLL missing)
    let derived = __ox_pbkdf2_hmac_sha256_pure(password.as_bytes(), salt.as_bytes(), iterations, bytes);
    __ox_result_ok(DynamicValue::Str(__ox_hex_encode_internal(&derived)))
}

// ================================================================ random_bytes_hex
pub fn __ox_random_bytes_hex(n: DynamicValue) -> DynamicValue {
    let n = match n {
        DynamicValue::Int(i) if (0..=4096).contains(&i) => i as usize,
        _ => return __ox_result_err("random_bytes_hex: n must be in 0..=4096".to_string()),
    };

    if let Some(buf) = __ox_os_random_bytes(n) {
        __ox_result_ok(DynamicValue::Str(__ox_hex_encode_internal(&buf)))
    } else {
        __ox_result_err("random_bytes_hex: OS random generation failed".to_string())
    }
}

// ================================================================ password_hash
pub fn __ox_password_hash(password: DynamicValue) -> DynamicValue {
    let password = __ox_str_arg(&password, "password_hash");

    let salt_bytes = match __ox_os_random_bytes(16) {
        Some(b) => b,
        None => panic!("password_hash: operating system random bytes failed; refusing to return a fake hash"),
    };

    let salt_hex = __ox_hex_encode_internal(&salt_bytes);
    let iterations = 120000u64;
    let bytes = 32u32;

    // Try bcrypt.dll on Windows, fall back to pure Rust
    #[cfg(windows)]
    {
        if let Ok(api) = __ox_bcrypt::get() {
            unsafe {
                let mut alg_handle: __ox_bcrypt::BcryptAlgHandle = std::ptr::null_mut();
                let alg_id = __ox_bcrypt::utf16_nul("SHA256");

                let status = (api.open)(
                    &mut alg_handle,
                    alg_id.as_ptr(),
                    std::ptr::null(),
                    0x8,
                );

                if status == 0 {
                    let mut derived_key = vec![0u8; bytes as usize];
                    let password_bytes = password.as_bytes();

                    let status = (api.derive)(
                        alg_handle,
                        password_bytes.as_ptr() as *mut u8,
                        password_bytes.len() as u32,
                        salt_bytes.as_ptr() as *mut u8,
                        salt_bytes.len() as u32,
                        iterations,
                        derived_key.as_mut_ptr(),
                        bytes,
                        0,
                    );

                    let _ = (api.close)(alg_handle, 0);

                    if status == 0 {
                        let hash_hex = __ox_hex_encode_internal(&derived_key);
                        return DynamicValue::Str(format!(
                            "pbkdf2-sha256${}${}${}",
                            iterations, salt_hex, hash_hex
                        ));
                    }
                }
            }
        }
    }

    // Pure Rust fallback
    let derived = __ox_pbkdf2_hmac_sha256_pure(password.as_bytes(), &salt_bytes, iterations, bytes);
    let hash_hex = __ox_hex_encode_internal(&derived);
    DynamicValue::Str(format!(
        "pbkdf2-sha256${}${}${}",
        iterations, salt_hex, hash_hex
    ))
}

// ================================================================ password_verify
pub fn __ox_password_verify(password: DynamicValue, stored: DynamicValue) -> DynamicValue {
    let password = __ox_str_arg(&password, "password_verify");
    let stored = __ox_str_arg(&stored, "password_verify");

    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2-sha256" {
        return DynamicValue::Bool(false);
    }

    let iterations = match parts[1].parse::<u64>() {
        Ok(i) if i > 0 && i <= 10_000_000 => i,
        _ => return DynamicValue::Bool(false),
    };

    let salt_hex = parts[2];
    let stored_hash_hex = parts[3];

    let salt_bytes = match __ox_hex_decode_internal(salt_hex) {
        Some(b) => b,
        None => return DynamicValue::Bool(false),
    };

    let stored_hash = match __ox_hex_decode_internal(stored_hash_hex) {
        Some(h) => h,
        None => return DynamicValue::Bool(false),
    };

    let bytes = stored_hash.len() as u32;
    if bytes == 0 || bytes > 1024 {
        return DynamicValue::Bool(false);
    }

    // Try bcrypt.dll on Windows
    #[cfg(windows)]
    {
        if let Ok(api) = __ox_bcrypt::get() {
            unsafe {
                let mut alg_handle: __ox_bcrypt::BcryptAlgHandle = std::ptr::null_mut();
                let alg_id = __ox_bcrypt::utf16_nul("SHA256");

                let status = (api.open)(
                    &mut alg_handle,
                    alg_id.as_ptr(),
                    std::ptr::null(),
                    0x8,
                );

                if status == 0 {
                    let mut derived_key = vec![0u8; bytes as usize];
                    let password_bytes = password.as_bytes();

                    let status = (api.derive)(
                        alg_handle,
                        password_bytes.as_ptr() as *mut u8,
                        password_bytes.len() as u32,
                        salt_bytes.as_ptr() as *mut u8,
                        salt_bytes.len() as u32,
                        iterations,
                        derived_key.as_mut_ptr(),
                        bytes,
                        0,
                    );

                    let _ = (api.close)(alg_handle, 0);

                    if status == 0 {
                        return DynamicValue::Bool(__ox_const_time_cmp(&derived_key, &stored_hash));
                    }
                }
            }
        }
    }

    // Pure Rust fallback
    let derived = __ox_pbkdf2_hmac_sha256_pure(password.as_bytes(), &salt_bytes, iterations, bytes);
    DynamicValue::Bool(__ox_const_time_cmp(&derived, &stored_hash))
}

// OS random bytes for random_hex(); None when unavailable so the caller can fall back.
pub fn __ox_os_random(n: usize) -> Option<Vec<u8>> {
    __ox_os_random_bytes(n)
}
"##;
