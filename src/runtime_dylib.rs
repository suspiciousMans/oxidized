/// Cross-platform dynamic library loading abstraction.
/// On Windows: uses LoadLibraryA / GetProcAddress.
/// On Unix: uses dlopen / dlsym.
/// 
/// This allows crypto (bcrypt.dll / bcrypt functions, or pure Rust fallback)
/// and sqlite (sqlite3.dll / libsqlite3.so.0 / libsqlite3.dylib) to load
/// at runtime without linking, so programs that don't use them have no
/// dependency and missing libraries are Err, not link failures.

#[cfg(windows)]
mod imp {
    use std::ffi::{c_char, c_void, CString};

    unsafe extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    /// A loaded dynamic library.
    pub struct DyLib {
        handle: *mut c_void,
    }

    impl DyLib {
        /// Load a library by name or full path.
        pub fn open(name: &str) -> Result<Self, String> {
            let c = CString::new(name).map_err(|_| "library name contains a NUL byte".to_string())?;
            let handle = unsafe { LoadLibraryA(c.as_ptr()) };
            if handle.is_null() {
                return Err(format!("failed to load library '{}'", name));
            }
            Ok(DyLib { handle })
        }

        /// Get a function pointer from the library.
        pub fn get_fn(&self, name: &str) -> Result<*mut c_void, String> {
            let c = CString::new(name).map_err(|_| "function name contains a NUL byte".to_string())?;
            let addr = unsafe { GetProcAddress(self.handle, c.as_ptr()) };
            if addr.is_null() {
                return Err(format!("function '{}' not found in library", name));
            }
            Ok(addr)
        }
    }

    impl Drop for DyLib {
        fn drop(&mut self) {
            // On Windows, we don't explicitly unload (reference counting handles this).
            // The handle will be cleaned up by the OS on process exit.
        }
    }

    /// Try multiple paths in order.
    pub fn open_any(paths: &[&str]) -> Result<DyLib, Vec<String>> {
        let mut errors = Vec::new();
        for path in paths {
            match DyLib::open(path) {
                Ok(lib) => return Ok(lib),
                Err(e) => errors.push(e),
            }
        }
        Err(errors)
    }
}

#[cfg(unix)]
mod imp {
    use std::ffi::{c_char, c_void, CString};
    use std::os::raw::c_int;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
        fn dlerror() -> *const c_char;
    }

    const RTLD_LAZY: c_int = 0x1;

    /// A loaded dynamic library.
    pub struct DyLib {
        handle: *mut c_void,
    }

    impl DyLib {
        /// Load a library by name or full path.
        pub fn open(name: &str) -> Result<Self, String> {
            let c = CString::new(name).map_err(|_| "library name contains a NUL byte".to_string())?;
            let handle = unsafe { dlopen(c.as_ptr(), RTLD_LAZY) };
            if handle.is_null() {
                let err_msg = unsafe {
                    let p = dlerror();
                    if p.is_null() {
                        "unknown error".to_string()
                    } else {
                        std::ffi::CStr::from_ptr(p).to_string_lossy().to_string()
                    }
                };
                return Err(err_msg);
            }
            Ok(DyLib { handle })
        }

        /// Get a function pointer from the library.
        pub fn get_fn(&self, name: &str) -> Result<*mut c_void, String> {
            let c = CString::new(name).map_err(|_| "function name contains a NUL byte".to_string())?;
            let addr = unsafe { dlsym(self.handle, c.as_ptr()) };
            if addr.is_null() {
                let err_msg = unsafe {
                    let p = dlerror();
                    if p.is_null() {
                        format!("function '{}' not found", name)
                    } else {
                        std::ffi::CStr::from_ptr(p).to_string_lossy().to_string()
                    }
                };
                return Err(err_msg);
            }
            Ok(addr)
        }
    }

    impl Drop for DyLib {
        fn drop(&mut self) {
            // Unload the library when dropped.
            unsafe {
                let _ = dlclose(self.handle);
            }
        }
    }

    /// Try multiple paths in order.
    pub fn open_any(paths: &[&str]) -> Result<DyLib, Vec<String>> {
        let mut errors = Vec::new();
        for path in paths {
            match DyLib::open(path) {
                Ok(lib) => return Ok(lib),
                Err(e) => errors.push(e),
            }
        }
        Err(errors)
    }
}

pub use imp::{open_any, DyLib};
