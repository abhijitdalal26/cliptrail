//! Linux-only adapter for the two operations libappindicator-sys uses.
//! All loading, lifetime tracking and symbol resolution belong to dlopen2.
#![cfg(target_os = "linux")]

use dlopen2::symbor::{Library as Native, Symbol};
use std::ffi::CStr;
use std::fmt;

pub struct Library(Native);

impl fmt::Debug for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tray library")
    }
}

impl Library {
    /// # Safety
    /// The caller must trust initialization and termination code in the library.
    pub unsafe fn new(name: &str) -> Result<Self, dlopen2::Error> {
        Native::open(name).map(Self)
    }

    /// # Safety
    /// T must match the exported function signature including its calling convention.
    pub unsafe fn get<T>(&self, name: &[u8]) -> Result<Symbol<'_, T>, String> {
        let name = CStr::from_bytes_with_nul(name).map_err(|e| e.to_string())?;
        // SAFETY: the caller supplies the ABI. The borrow keeps the handle alive.
        unsafe { self.0.symbol_cstr(name) }.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_library_and_symbol_lifetime() {
        fn shared<T: Send + Sync>() {}
        shared::<Library>();
        // SAFETY: glibc getpid takes no arguments and returns pid_t on Linux.
        unsafe {
            let lib = Library::new("libc.so.6").unwrap();
            type GetPid = unsafe extern "C" fn() -> i32;
            let pid = lib.get::<GetPid>(b"getpid\0").unwrap();
            assert_eq!(pid() as u32, std::process::id());
            assert!(lib.get::<GetPid>(b"getpid").is_err());
            assert!(lib.get::<GetPid>(b"cliptrail_missing_symbol\0").is_err());
        }
    }
}
