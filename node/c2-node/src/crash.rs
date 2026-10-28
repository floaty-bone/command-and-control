//! What a native crash says before the process dies. Windows ends a process on an access
//! violation without a word, so on one this prints the faulting module and offset, the address it
//! touched, the thread, and a backtrace, then lets the crash go on as before.

/// Installs the handler. Does nothing off Windows, where a crash already says something.
pub fn install() {
    #[cfg(windows)]
    windows::install();
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, HMODULE, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_POINTERS,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };

    const HEAP_CORRUPTION: NTSTATUS = 0xC000_0374_u32 as NTSTATUS;
    const CONTINUE_SEARCH: i32 = 0;

    pub fn install() {
        // First in line, so it runs before anything that might swallow the crash.
        unsafe { AddVectoredExceptionHandler(1, Some(handler)) };
    }

    /// The module holding `addr` and the offset into it, as `zenoh.dll+0x1a2b`.
    fn module_of(addr: *const c_void) -> String {
        let mut module: HMODULE = std::ptr::null_mut();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if unsafe { GetModuleHandleExW(flags, addr as *const u16, &mut module) } == 0 {
            return format!("{addr:?} (no module)");
        }
        let mut name = [0u16; 260];
        let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) };
        let path = String::from_utf16_lossy(&name[..n as usize]);
        let file = path.rsplit('\\').next().unwrap_or(&path);
        format!("{file}+{:#x}", addr as usize - module as usize)
    }

    unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
        let record = unsafe { &*(*info).ExceptionRecord };
        let code = record.ExceptionCode;
        if code != EXCEPTION_ACCESS_VIOLATION && code != HEAP_CORRUPTION {
            return CONTINUE_SEARCH;
        }
        let at = module_of(record.ExceptionAddress);
        let touched = match (code, record.NumberParameters) {
            (EXCEPTION_ACCESS_VIOLATION, 2..) => {
                let how = match record.ExceptionInformation[0] {
                    0 => "reading",
                    1 => "writing",
                    _ => "executing",
                };
                format!(", {how} {:#x}", record.ExceptionInformation[1])
            }
            _ => String::new(),
        };
        let thread = std::thread::current();
        eprintln!(
            "CRASH {:#010x} at {at}{touched} on thread {}\n{}{}",
            code as u32,
            thread.name().unwrap_or("(unnamed)"),
            std::backtrace::Backtrace::force_capture(),
            stack_code(info)
        );
        CONTINUE_SEARCH
    }

    /// The words near the top of the faulting stack that point into a module: the return addresses
    /// left there, which still say who called when a jump into data leaves nothing to unwind.
    #[cfg(target_arch = "x86_64")]
    fn stack_code(info: *mut EXCEPTION_POINTERS) -> String {
        let rsp = unsafe { (*(*info).ContextRecord).Rsp } as *const usize;
        let mut out = String::from("stack:\n");
        for i in 0..256 {
            let word = unsafe { std::ptr::read_volatile(rsp.add(i)) };
            let at = module_of(word as *const c_void);
            if !at.ends_with("(no module)") {
                out.push_str(&format!("  rsp+{:#05x} {at}\n", i * 8));
            }
        }
        out
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn stack_code(_: *mut EXCEPTION_POINTERS) -> String {
        String::new()
    }
}
