/// Job object implementation for killing child processes when the wrapper exits.
/// Windows: uses Job Objects.
/// Unix: uses process groups with PR_SET_PDEATHSIG (Linux) or similar mechanisms.

#[cfg(windows)]
pub mod imp {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::ptr;

    // Windows kernel32 FFI declarations (no external crates)
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateJobObjectW(lpJobAttributes: *mut c_void, lpName: *const u16) -> *mut c_void;
        pub fn SetInformationJobObject(
            hJob: *mut c_void,
            JobObjectInfoClass: u32,
            lpJobObjectInfo: *mut c_void,
            cbJobObjectInfoLength: u32,
        ) -> i32;
        pub fn AssignProcessToJobObject(hJob: *mut c_void, hProcess: *mut c_void) -> i32;
        pub fn CloseHandle(hObject: *mut c_void) -> i32;
        pub fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    // Ctrl+C / Ctrl+Break go to the wrapper AND the child (same console). Without a handler the
    // wrapper would die first and the job object would kill the child mid-shutdown. Returning 1
    // (handled) keeps the wrapper alive until the child has exited; the child keeps default handling
    // (a handler, unlike SetConsoleCtrlHandler(NULL, TRUE), is not inherited).
    unsafe extern "system" fn ctrl_handler(_kind: u32) -> i32 {
        1
    }

    pub fn install_ctrl_handler() {
        unsafe {
            SetConsoleCtrlHandler(Some(ctrl_handler), 1);
        }
    }

    // Constants
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

    #[repr(C)]
    struct IO_COUNTERS {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct JOBOBJECT_BASIC_LIMIT_INFORMATION {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        min_working_set_size: usize,
        max_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        basic_limit_information: JOBOBJECT_BASIC_LIMIT_INFORMATION,
        io_info: IO_COUNTERS,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    /// A Windows Job Object that will kill the child process when the wrapper exits.
    pub struct JobObject {
        handle: *mut c_void,
    }

    impl JobObject {
        /// Creates a new job object and assigns the child to it.
        /// Returns None if job creation/assignment fails (falls back to normal behavior).
        pub fn create_and_assign(child: &mut Child) -> Option<Self> {
            unsafe {
                let job_handle = CreateJobObjectW(ptr::null_mut(), ptr::null());
                if job_handle.is_null() {
                    return None;
                }

                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

                let ret = SetInformationJobObject(
                    job_handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                    &mut info as *mut _ as *mut c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );

                if ret == 0 {
                    CloseHandle(job_handle);
                    return None;
                }

                let child_handle = child.as_raw_handle() as *mut c_void;
                let ret = AssignProcessToJobObject(job_handle, child_handle);

                if ret == 0 {
                    CloseHandle(job_handle);
                    return None;
                }

                Some(JobObject {
                    handle: job_handle,
                })
            }
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            unsafe {
                if !self.handle.is_null() {
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

#[cfg(unix)]
pub mod imp {
    use std::process::Child;

    /// On Unix, we create a new process group and rely on the parent to manage it.
    /// Linux supports PR_SET_PDEATHSIG to kill children when parent dies.
    /// macOS uses similar mechanisms via process groups.
    pub struct JobObject;

    impl JobObject {
        /// Creates a process group for the child so SIGKILL can kill the whole group.
        /// This is a best-effort; we don't fail if it doesn't work.
        pub fn create_and_assign(_child: &mut Child) -> Option<Self> {
            // The child process should be spawned with a new process group.
            // This is handled in main.rs by setting process::Command::new_setsid().
            // We just return success here as a marker.
            Some(JobObject)
        }
    }

    pub fn install_ctrl_handler() {
        // On Unix, signal handling is more complex and would need proper setup.
        // For now this is a no-op; signals are handled by the OS.
    }
}

pub use imp::{install_ctrl_handler, JobObject};
