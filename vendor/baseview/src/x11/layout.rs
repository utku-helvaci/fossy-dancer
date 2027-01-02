//! Fossy Dancer: the user's keyboard layout. Upstream takes every keyboard for a US one.

use std::os::raw::{c_uint, c_ulong};

use keyboard_types::Key;
use x11::xlib;
use x11rb::protocol::xproto::KeyButMask;
use xkeysym::Keysym;

// From X11/extensions/XKB.h.
const XKB_ALL_CLIENT_INFO_MASK: c_uint = 7;
const XKB_USE_CORE_KBD: c_uint = 0x100;
/// XkbNewKeyboardNotifyMask and XkbMapNotifyMask.
const XKB_CHANGES_MASK: c_ulong = 3;

pub(crate) struct Layout(xlib::XkbDescPtr);

/// Asks the display, which has to be open, to tell of changes of the layout. Returns the type of
/// the events that do.
pub(crate) unsafe fn watch(display: *mut xlib::Display) -> Option<u8> {
    let (mut opcode, mut event, mut error, mut major, mut minor) = (0, 0, 0, 1, 0);
    let exists = xlib::XkbQueryExtension(
        display,
        &mut opcode,
        &mut event,
        &mut error,
        &mut major,
        &mut minor,
    );
    if exists == xlib::False {
        return None;
    }
    xlib::XkbSelectEvents(display, XKB_USE_CORE_KBD, XKB_CHANGES_MASK, XKB_CHANGES_MASK);
    Some(event as u8)
}

impl Layout {
    /// `display` has to be open.
    pub unsafe fn load(display: *mut xlib::Display) -> Option<Self> {
        let map = xlib::XkbGetMap(display, XKB_ALL_CLIENT_INFO_MASK, XKB_USE_CORE_KBD);
        if map.is_null() {
            None
        } else {
            Some(Self(map))
        }
    }

    /// What the pressed key types, given what it would on a US keyboard.
    pub fn translate(&self, us_key: Key, keycode: u8, state: KeyButMask) -> Key {
        let types = matches!(us_key, Key::Character(_) | Key::Unidentified);
        // Shortcuts stay on the same keys in all layouts.
        if !types || state.contains(KeyButMask::CONTROL) {
            return us_key;
        }
        let state = u16::from(state).into();
        let (mut used, mut keysym) = (0, 0);
        unsafe { xlib::XkbTranslateKeyCode(self.0, keycode, state, &mut used, &mut keysym) };
        match Keysym::new(keysym as u32).key_char() {
            Some(character) if !character.is_control() => Key::Character(character.to_string()),
            // Such as an accent that waits for its letter.
            _ => Key::Unidentified,
        }
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        unsafe { xlib::XkbFreeKeyboard(self.0, 0, xlib::True) };
    }
}
