// oxidized/src/ext_crypto.rs — crypto builtins using Windows bcrypt.dll.

pub const RUNTIME: &str = r##"
// ================================================================ bcrypt.dll loading
#[cfg(windows)]
mod __ox_bcrypt {
    use std::ffi::{c_char, c_uint, c_void, CString};
    use std::sync::OnceLock;

    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub type NTSTATUS = i32;
    pub type BCRYPT_ALG_HANDLE = *mut c_void;

    type BCryptOpenAlgorithmProviderFn = unsafe extern "system" fn(
        *mut BCRYPT_ALG_HANDLE,
        *const u16,
        *const u16,
        c_uint,
    ) -> NTSTATUS;

    type BCryptCloseAlgorithmHandleFn = unsafe extern "system" fn(BCRYPT_ALG_HANDLE, c_uint) -> NTSTATUS;

    type BCryptDeriveKeyPBKDF2Fn = unsafe extern "system" fn(
        BCRYPT_ALG_HANDLE,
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
        BCRYPT_ALG_HANDLE,
        *mut u8,
        c_uint,
        c_uint,
    ) -> NTSTATUS;

    pub struct BcryptApi {
        #[allow(dead_code)]
        pub lib: *mut c_void,
        pub open: BCryptOpenAlgorithmProviderFn,
        pub close: BCryptCloseAlgorithmHandleFn,
        pub derive: BCryptDeriveKeyPBKDF2Fn,
        pub gen_random: BCryptGenRandomFn,
    }

    // SAFETY: BcryptApi contains only function pointers and a c_void pointer.
    // These are thread-safe as long as they're not dereference (we only call through them).
    unsafe impl Send for BcryptApi {}
    unsafe impl Sync for BcryptApi {}

    unsafe fn load_api(dll_path: &str) -> Result<BcryptApi, String> {
        let c = CString::new(dll_path).map_err(|_| "invalid DLL path".to_string())?;
        let lib = LoadLibraryA(c.as_ptr());
        if lib.is_null() {
            return Err("failed to load bcrypt.dll".to_string());
        }

        // Function names as byte literals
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

    pub fn hex_encode(data: &[u8]) -> String {
        data.iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>()
    }

    pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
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

    pub fn const_time_cmp(a: &[u8], b: &[u8]) -> bool {
        let mut diff = (a.len() ^ b.len()) as u8;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }
}

#[cfg(not(windows))]
mod __ox_bcrypt {
    pub fn get() -> Result<&'static (), String> {
        Err("bcrypt not available on non-Windows".to_string())
    }

    pub fn hex_encode(data: &[u8]) -> String {
        data.iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>()
    }

    pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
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

    pub fn const_time_cmp(a: &[u8], b: &[u8]) -> bool {
        let mut diff = (a.len() ^ b.len()) as u8;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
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

    #[cfg(windows)]
    {
        let api = match __ox_bcrypt::get() {
            Ok(api) => api,
            Err(e) => return __ox_result_err(format!("pbkdf2_sha256: {}", e)),
        };

        unsafe {
            let mut alg_handle: __ox_bcrypt::BCRYPT_ALG_HANDLE = std::ptr::null_mut();
            let alg_id = __ox_bcrypt::utf16_nul("SHA256");

            let status = (api.open)(
                &mut alg_handle,
                alg_id.as_ptr(),
                std::ptr::null(),
                0x8,
            );

            if status != 0 {
                return __ox_result_err("pbkdf2_sha256: BCryptOpenAlgorithmProvider failed".to_string());
            }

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

            if status != 0 {
                return __ox_result_err("pbkdf2_sha256: BCryptDeriveKeyPBKDF2 failed".to_string());
            }

            __ox_result_ok(DynamicValue::Str(__ox_bcrypt::hex_encode(&derived_key)))
        }
    }

    #[cfg(not(windows))]
    {
        __ox_result_err("pbkdf2_sha256: not supported on this platform".to_string())
    }
}

// ================================================================ random_bytes_hex
pub fn __ox_random_bytes_hex(n: DynamicValue) -> DynamicValue {
    let n = match n {
        DynamicValue::Int(i) if (0..=4096).contains(&i) => i as usize,
        _ => return __ox_result_err("random_bytes_hex: n must be in 0..=4096".to_string()),
    };

    #[cfg(windows)]
    {
        let api = match __ox_bcrypt::get() {
            Ok(api) => api,
            Err(e) => return __ox_result_err(format!("random_bytes_hex: {}", e)),
        };

        unsafe {
            let mut buf = vec![0u8; n];
            let status = (api.gen_random)(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                n as u32,
                0x2,
            );

            if status != 0 {
                return __ox_result_err("random_bytes_hex: BCryptGenRandom failed".to_string());
            }

            __ox_result_ok(DynamicValue::Str(__ox_bcrypt::hex_encode(&buf)))
        }
    }

    #[cfg(not(windows))]
    {
        __ox_result_err("random_bytes_hex: not supported on this platform".to_string())
    }
}

// ================================================================ password_hash
pub fn __ox_password_hash(password: DynamicValue) -> DynamicValue {
    let password = __ox_str_arg(&password, "password_hash");

    #[cfg(windows)]
    {
        let api = match __ox_bcrypt::get() {
            Ok(api) => api,
            Err(e) => panic!("password_hash: bcrypt unavailable ({}); refusing to return a fake hash", e),
        };

        let mut salt_bytes = vec![0u8; 16];
        unsafe {
            let status = (api.gen_random)(
                std::ptr::null_mut(),
                salt_bytes.as_mut_ptr(),
                16,
                0x2,
            );

            if status != 0 {
                panic!("password_hash: the operating system call failed (status {:#x})", status as u32);
            }
        }

        let salt_hex = __ox_bcrypt::hex_encode(&salt_bytes);
        let iterations = 120000u64;
        let bytes = 32u32;

        unsafe {
            let mut alg_handle: __ox_bcrypt::BCRYPT_ALG_HANDLE = std::ptr::null_mut();
            let alg_id = __ox_bcrypt::utf16_nul("SHA256");

            let status = (api.open)(
                &mut alg_handle,
                alg_id.as_ptr(),
                std::ptr::null(),
                0x8,
            );

            if status != 0 {
                panic!("password_hash: the operating system call failed (status {:#x})", status as u32);
            }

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

            if status != 0 {
                panic!("password_hash: the operating system call failed (status {:#x})", status as u32);
            }

            let hash_hex = __ox_bcrypt::hex_encode(&derived_key);
            DynamicValue::Str(format!(
                "pbkdf2-sha256${}${}${}",
                iterations, salt_hex, hash_hex
            ))
        }
    }

    #[cfg(not(windows))]
    {
        panic!("password_hash: not supported on this platform")
    }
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

    let salt_bytes = match __ox_bcrypt::hex_decode(salt_hex) {
        Some(b) => b,
        None => return DynamicValue::Bool(false),
    };

    let stored_hash = match __ox_bcrypt::hex_decode(stored_hash_hex) {
        Some(h) => h,
        None => return DynamicValue::Bool(false),
    };

    let bytes = stored_hash.len() as u32;
    if bytes == 0 || bytes > 1024 {
        return DynamicValue::Bool(false);
    }

    #[cfg(windows)]
    {
        let api = match __ox_bcrypt::get() {
            Ok(api) => api,
            Err(_) => return DynamicValue::Bool(false),
        };

        unsafe {
            let mut alg_handle: __ox_bcrypt::BCRYPT_ALG_HANDLE = std::ptr::null_mut();
            let alg_id = __ox_bcrypt::utf16_nul("SHA256");

            let status = (api.open)(
                &mut alg_handle,
                alg_id.as_ptr(),
                std::ptr::null(),
                0x8,
            );

            if status != 0 {
                return DynamicValue::Bool(false);
            }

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

            if status != 0 {
                return DynamicValue::Bool(false);
            }

            DynamicValue::Bool(__ox_bcrypt::const_time_cmp(&derived_key, &stored_hash))
        }
    }

    #[cfg(not(windows))]
    {
        DynamicValue::Bool(false)
    }
}
// OS random bytes for random_hex(); None when unavailable so the caller can fall back.
pub fn __ox_os_random(n: usize) -> Option<Vec<u8>> {
    if n == 0 {
        return Some(Vec::new());
    }
    #[cfg(windows)]
    {
        let api = __ox_bcrypt::get().ok()?;
        let mut buf = vec![0u8; n];
        let status = unsafe { (api.gen_random)(std::ptr::null_mut(), buf.as_mut_ptr(), n as u32, 0x2) };
        if status == 0 { Some(buf) } else { None }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

"##;

