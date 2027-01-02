//! Fossy Dancer: takes the keyboard from the host while the user types in the window, see
//! [`crate::want_keyboard`].

use std::cell::Cell;
use std::ptr::null_mut;

use winapi::shared::minwindef::{LPARAM, LRESULT, WPARAM};
use winapi::shared::windef::{HHOOK, HWND};
use winapi::um::processthreadsapi::GetCurrentThreadId;
use winapi::um::winuser::{
    CallNextHookEx, DispatchMessageW, GetAncestor, GetFocus, GetParent, SetFocus,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, GA_ROOT, HC_ACTION, MSG, PM_REMOVE,
    WH_GETMESSAGE, WM_KEYFIRST, WM_KEYLAST, WM_NULL,
};

use crate::typing::{take_wish, Holder, Turn};

thread_local! {
    /// The window of this thread that the user types in.
    static TYPED_IN: Cell<HWND> = Cell::new(null_mut());
}

pub(super) struct Typing {
    window: HWND,
    wanted: Cell<bool>,
    pub turn: Turn,
    /// The window that had the keyboard before.
    before: Cell<HWND>,
    hook: Cell<HHOOK>,
}

impl Typing {
    pub fn new(window: HWND) -> Self {
        Self {
            window,
            wanted: Cell::new(false),
            turn: Turn::default(),
            before: Cell::new(null_mut()),
            hook: Cell::new(null_mut()),
        }
    }

    /// Called after each frame. Nothing may borrow the window's handler at that time, because
    /// moving the keyboard sends messages at once.
    pub unsafe fn update(&self) {
        match take_wish() {
            Some(true) => (),
            Some(false) => return self.stop(),
            None => return,
        }
        if !self.wanted.replace(true) {
            self.turn.start();
            self.before.set(null_mut());
            let thread = GetCurrentThreadId();
            self.hook.set(SetWindowsHookExW(WH_GETMESSAGE, Some(take_keys), null_mut(), thread));
        }

        let focus = GetFocus();
        let is_near = GetAncestor(focus, GA_ROOT) == GetAncestor(self.window, GA_ROOT);
        let holder = match focus {
            _ if focus == self.window => Holder::This,
            _ if is_near => Holder::Near,
            _ => Holder::Elsewhere,
        };
        if self.turn.has_come(holder) {
            // Going back to another top-level window would bring it to the front.
            if is_near {
                self.before.set(focus);
            }
            SetFocus(self.window);
        }
        if GetFocus() == self.window {
            TYPED_IN.with(|window| window.set(self.window));
        }
    }

    /// Gives the keyboard back, if it was wanted.
    pub unsafe fn stop(&self) {
        if !self.wanted.replace(false) {
            return;
        }
        self.unhook();
        if GetFocus() == self.window {
            let before = self.before.get();
            if before.is_null() || SetFocus(before).is_null() {
                SetFocus(GetParent(self.window));
            }
        }
    }

    fn unhook(&self) {
        let hook = self.hook.replace(null_mut());
        if !hook.is_null() {
            unsafe { UnhookWindowsHookEx(hook) };
        }
        TYPED_IN.with(|window| {
            if window.get() == self.window {
                window.set(null_mut());
            }
        });
    }
}

impl Drop for Typing {
    fn drop(&mut self) {
        self.unhook();
    }
}

/// Hands the window its keys before the host looks for shortcuts in them.
unsafe extern "system" fn take_keys(code: i32, removed: WPARAM, message: LPARAM) -> LRESULT {
    if code == HC_ACTION && removed == PM_REMOVE as WPARAM {
        let message = &mut *(message as *mut MSG);
        let is_key = (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message);
        if is_key && message.hwnd == TYPED_IN.with(|window| window.get()) {
            TranslateMessage(message);
            DispatchMessageW(message);
            message.message = WM_NULL;
        }
    }
    CallNextHookEx(null_mut(), code, removed, message)
}
