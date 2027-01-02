//! Fossy Dancer: takes the keyboard from the host while the user types in the window, see
//! [`crate::want_keyboard`].

use std::cell::{Cell, RefCell};
use std::error::Error;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConnectionExt, EventMask, InputFocus, KeyButMask, Window,
};
use x11rb::{CURRENT_TIME, NONE};

use super::layout::{self, Layout};
use super::XcbConnection;
use crate::typing::{take_wish, Holder, Turn};

pub(crate) struct Typing {
    window: Window,
    turn: Turn,
    /// Whether the mouse button held down was pressed in this window.
    is_press_ours: Cell<bool>,
    wanted: Cell<bool>,
    /// Whether the window selects the keys.
    gets_keys: Cell<bool>,
    /// The window that had the keyboard before this one took it.
    before: Cell<Option<Window>>,
    /// The other window that had the keyboard last, and whether it is in the same top-level one.
    last: Cell<(Window, bool)>,
    /// The keyboard's layout, known while the user types.
    pub layout: RefCell<Option<Layout>>,
    /// The type of the events that tell of changes of the layout.
    layout_event: Option<u8>,
}

/// What the window wants to hear of.
pub(super) fn event_mask(keys: bool) -> EventMask {
    let mask = EventMask::EXPOSURE
        | EventMask::POINTER_MOTION
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE
        | EventMask::STRUCTURE_NOTIFY
        | EventMask::ENTER_WINDOW
        | EventMask::LEAVE_WINDOW;
    if keys {
        mask | EventMask::KEY_PRESS | EventMask::KEY_RELEASE
    } else {
        mask
    }
}

/// The outermost parent of a window.
fn outermost(conn: &impl Connection, mut window: Window) -> Window {
    while let Some(tree) = conn.query_tree(window).ok().and_then(|cookie| cookie.reply().ok()) {
        if tree.parent == tree.root || tree.parent == NONE {
            break;
        }
        window = tree.parent;
    }
    window
}

impl Typing {
    /// For a window that selects the keys.
    pub fn new(window: Window, connection: &XcbConnection) -> Self {
        Self {
            window,
            turn: Turn::default(),
            is_press_ours: Cell::new(false),
            wanted: Cell::new(false),
            gets_keys: Cell::new(true),
            before: Cell::new(None),
            last: Cell::new((window, true)),
            layout: RefCell::new(None),
            layout_event: unsafe { layout::watch(connection.dpy) },
        }
    }

    /// The user presses a mouse button in the window.
    pub fn click(&self) {
        self.turn.click();
        self.is_press_ours.set(true);
    }

    /// Called for events of X extensions.
    pub fn extension_event(&self, event: &[u8], connection: &XcbConnection) {
        if self.wanted.get() && event.first() == self.layout_event.as_ref() {
            self.layout.replace(unsafe { Layout::load(connection.dpy) });
        }
    }

    /// Called after each frame.
    pub fn update(&self, connection: &XcbConnection) -> Result<(), Box<dyn Error>> {
        let conn = &connection.conn;
        let wanted = match take_wish() {
            Some(wanted) => wanted,
            None => return Ok(()),
        };
        // Keys pressed over a window that does not select them go to its parents, so to the host.
        if self.gets_keys.replace(wanted) != wanted {
            let attributes = ChangeWindowAttributesAux::new().event_mask(event_mask(wanted));
            conn.change_window_attributes(self.window, &attributes)?;
            conn.flush()?;
        }
        let was_wanted = self.wanted.replace(wanted);
        if !wanted {
            self.layout.replace(None);
            return if was_wanted { self.give_back(conn) } else { Ok(()) };
        }
        if !was_wanted {
            self.turn.start();
            self.before.set(None);
            self.layout.replace(unsafe { Layout::load(connection.dpy) });
        }

        let focus = conn.get_input_focus()?.reply()?.focus;
        let (last, mut is_near) = self.last.get();
        if focus != last {
            is_near = outermost(conn, focus) == outermost(conn, self.window);
            self.last.set((focus, is_near));
        }
        // The host does not ask for the keyboard then, as it does not know that it has lost it.
        if self.clicks_elsewhere(conn)? {
            self.turn.click_elsewhere();
            return self.give_back(conn);
        }
        let holder = match focus {
            _ if focus == self.window => Holder::This,
            _ if is_near => Holder::Near,
            _ => Holder::Elsewhere,
        };
        if self.turn.has_come(holder) {
            if is_near {
                self.before.set(Some(focus));
            }
            conn.set_input_focus(InputFocus::PARENT, self.window, CURRENT_TIME)?;
            conn.flush()?;
        }
        Ok(())
    }

    /// Whether the user holds a mouse button down that was not pressed in this window.
    fn clicks_elsewhere(&self, conn: &impl Connection) -> Result<bool, Box<dyn Error>> {
        let buttons = KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3;
        let is_held = conn.query_pointer(self.window)?.reply()?.mask.intersects(buttons);
        if !is_held {
            self.is_press_ours.set(false);
        }
        Ok(is_held && !self.is_press_ours.get())
    }

    /// Gives the keyboard back, unless it has gone elsewhere already.
    fn give_back(&self, conn: &impl Connection) -> Result<(), Box<dyn Error>> {
        if conn.get_input_focus()?.reply()?.focus != self.window {
            return Ok(());
        }
        if let Some(before) = self.before.take() {
            let request = conn.set_input_focus(InputFocus::PARENT, before, CURRENT_TIME)?;
            if request.check().is_ok() {
                return Ok(());
            }
        }
        let parent = conn.query_tree(self.window)?.reply()?.parent;
        conn.set_input_focus(InputFocus::PARENT, parent, CURRENT_TIME)?;
        conn.flush()?;
        Ok(())
    }
}
