//! Win32 Unicode clipboard writer with RAII handle/lock/window cleanup.

use super::wide;
use std::thread;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
        },
    },
    core::{PCWSTR, w},
};

pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    struct ClipboardOwner(HWND);
    impl Drop for ClipboardOwner {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    struct ClipboardMemory(HGLOBAL);
    impl Drop for ClipboardMemory {
        fn drop(&mut self) {
            unsafe {
                let _ = GlobalFree(Some(self.0));
            }
        }
    }

    let result = (|| -> windows::core::Result<()> {
        let text = wide(text);
        // With a null owner, EmptyClipboard leaves no owner and SetClipboardData fails.
        let owner = ClipboardOwner(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )?
        });
        let memory = ClipboardMemory(unsafe {
            GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(text.as_slice()))?
        });
        let buffer = unsafe { GlobalLock(memory.0) }.cast::<u16>();
        if buffer.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
            // The final unlock returns FALSE with ERROR_SUCCESS.
            if let Err(error) = GlobalUnlock(memory.0)
                && error.code().is_err()
            {
                return Err(error);
            }
        }

        let mut attempt = 1;
        let _clipboard = loop {
            match unsafe { OpenClipboard(Some(owner.0)) } {
                Ok(()) => break ClipboardGuard,
                Err(error) if attempt == 5 => return Err(error),
                Err(_) => {
                    attempt += 1;
                    thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        };
        unsafe {
            EmptyClipboard()?;
            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0.0)))?;
        }
        std::mem::forget(memory);
        Ok(())
    })();
    result.map_err(|error| error.to_string())
}
