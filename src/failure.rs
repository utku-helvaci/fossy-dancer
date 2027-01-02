//! Saying what went wrong where there is no window of ours to say it in.
//!
//! The window library panics when it finds no working OpenGL, as on remote desktops, in virtual
//! machines and without the graphics card's driver. In a plugin, that panic would take the whole
//! host down with it.

use crate::desktop::supervisor::standalone;
use crate::language::tr;
use nih_plug::prelude::*;
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Once;

/// Opens the editor's window with `open`. If that panics, this tells the user why, and leaves the
/// window the host made for the editor empty. The app has nothing to show then, so it quits.
pub fn guard_window(open: impl FnOnce() -> Box<dyn Any + Send>) -> Box<dyn Any + Send> {
    catch_unwind(AssertUnwindSafe(open)).unwrap_or_else(|panic| {
        static TOLD: Once = Once::new();
        let problem = no_window(panic.as_ref());
        nih_error!("{problem}");
        TOLD.call_once(|| tell(&problem));
        if standalone() {
            std::process::exit(1);
        }
        Box::new(())
    })
}

/// What to tell the user when the window cannot be opened, going by the panic that stopped it.
fn no_window(panic: &(dyn Any + Send)) -> String {
    let advice = if cfg!(target_os = "macos") {
        tr!("Virtual machines often have none.")
    } else {
        tr!(
            "Install the latest driver from the graphics card's maker (NVIDIA, AMD or Intel). Remote \
             desktops and virtual machines often have no OpenGL."
        )
    };
    tr!(
        "Fossy Dancer could not open its window.\n\nIt draws with OpenGL 3.2, which this computer \
         does not seem to offer. {advice}\n\n({panic})",
        advice,
        panic = said(panic)
    )
}

/// What to tell the user when the app stopped because of `panic`.
pub fn no_start(panic: &(dyn Any + Send)) -> String {
    tr!(
        "Fossy Dancer had to stop.\n\nPlease report this at {address}\n\n({panic})",
        address = "https://github.com/utku-helvaci/fossy-dancer/issues",
        panic = said(panic)
    )
}

/// What the panic said.
fn said(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or(tr!("unknown error"))
}

/// Shows `text` in a message box of the system's own, without waiting for the answer: this may
/// be a host's main thread, or the app about to quit. On Linux, programs say such things in the
/// terminal, where the log goes already.
pub fn tell(text: &str) {
    // Tests have nobody to read it.
    if cfg!(test) {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::RemoteDesktop::{WTSSendMessageW, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION};
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK};
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        let (title, text) = (wide("Fossy Dancer"), wide(text));
        let mut answer = 0;
        // SAFETY: both strings outlive the call, which gets their lengths in bytes.
        unsafe {
            WTSSendMessageW(
                WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION,
                title.as_ptr(),
                (title.len() * 2) as u32,
                text.as_ptr(),
                (text.len() * 2) as u32,
                MB_OK | MB_ICONERROR,
                0,
                &mut answer,
                0,
            );
        }
    }
    #[cfg(target_os = "macos")]
    macos::tell(text);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = text;
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::ptr::null;

    const UTF8: u32 = 0x0800_0100;
    /// The most serious of the three kinds of alerts.
    const STOP: usize = 0;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithBytes(
            allocator: *const c_void,
            bytes: *const u8,
            length: isize,
            encoding: u32,
            external: u8,
        ) -> *const c_void;
        fn CFUserNotificationDisplayNotice(
            timeout: f64,
            kind: usize,
            icon: *const c_void,
            sound: *const c_void,
            localization: *const c_void,
            header: *const c_void,
            message: *const c_void,
            button: *const c_void,
        ) -> i32;
        fn CFRelease(object: *const c_void);
    }

    pub fn tell(text: &str) {
        // The first line is the headline.
        let (header, message) = text.split_once("\n\n").unwrap_or(("Fossy Dancer", text));
        // SAFETY: the strings are made from valid UTF-8 of the lengths given, and released after
        // the call, which copies what it needs. Everything left out may be null.
        unsafe {
            let string = |text: &str| CFStringCreateWithBytes(null(), text.as_ptr(), text.len() as isize, UTF8, 0);
            let (header, message) = (string(header), string(message));
            if !header.is_null() && !message.is_null() {
                CFUserNotificationDisplayNotice(0.0, STOP, null(), null(), null(), header, message, null());
            }
            for string in [header, message] {
                if !string.is_null() {
                    CFRelease(string);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_what_to_do() {
        let text = no_window(&String::from("Could not create OpenGL context: CreationFailed(())"));
        assert!(text.contains("OpenGL 3.2") && text.contains("(Could not create"), "{text}");
        assert!(no_start(&"boom").contains("(boom)"));
        assert!(no_start(&7u8).contains("issues"));
    }

    #[test]
    fn a_window_that_cannot_open_leaves_the_host_running() {
        assert!(guard_window(|| Box::new(7u8)).is::<u8>());
        assert!(guard_window(|| panic!("Could not create OpenGL context")).is::<()>());
    }
}
