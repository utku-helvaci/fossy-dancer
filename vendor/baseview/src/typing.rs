//! Fossy Dancer: who gets the keyboard, the window or the host.

use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static WISH: Cell<Option<bool>> = Cell::new(None);
}

/// Says whether the user types in the window. Its handler calls this in each `on_frame`.
///
/// While they do, the window gets all keys, also the ones the host has shortcuts for. While they
/// do not, the host gets them. A window whose handler never calls this behaves as in upstream.
pub fn want_keyboard(wanted: bool) {
    WISH.with(|wish| wish.set(Some(wanted)));
}

/// What the handler asked for in the frame that has just ended.
pub(crate) fn take_wish() -> Option<bool> {
    WISH.with(|wish| wish.take())
}

/// Hosts and window managers may still move the keyboard themselves this long after a click.
const SETTLED: Duration = Duration::from_millis(500);

/// Which window has the keyboard.
pub(crate) enum Holder {
    This,
    /// Another one in the same top-level window.
    Near,
    Elsewhere,
}

/// Decides when a window that somebody types in takes the keyboard.
#[derive(Default)]
pub(crate) struct Turn {
    clicked: Cell<Option<Instant>>,
    was_elsewhere: Cell<bool>,
}

impl Turn {
    /// The user starts to type.
    pub fn start(&self) {
        self.was_elsewhere.set(true);
    }

    /// The user clicks in the window.
    pub fn click(&self) {
        self.clicked.set(Some(Instant::now()));
    }

    /// The user clicks on something else.
    #[cfg(target_os = "linux")]
    pub fn click_elsewhere(&self) {
        self.clicked.set(None);
    }

    /// Whether to take the keyboard from its holder, asked in each frame.
    ///
    /// The window takes it after a click, and when the user comes back from another program. It
    /// does not when they click on something else near it.
    pub fn has_come(&self, holder: Holder) -> bool {
        let (is_this, is_elsewhere) =
            (matches!(holder, Holder::This), matches!(holder, Holder::Elsewhere));
        let comes_back = self.was_elsewhere.replace(is_elsewhere) && !is_elsewhere;
        let has_settled = self.clicked.get().map_or(true, |time| time.elapsed() > SETTLED);
        !is_this && (comes_back || !has_settled)
    }
}

#[cfg(test)]
mod tests {
    use super::{Holder::*, Turn};

    #[test]
    fn takes_the_keyboard_when_it_is_its_turn() {
        let turn = Turn::default();
        turn.start();
        assert!(!turn.has_come(Elsewhere), "the user is in another program");
        assert!(turn.has_come(Near), "they come here");
        assert!(!turn.has_come(This));
        assert!(!turn.has_come(Near), "they click on something else in the host's window");
        assert!(!turn.has_come(Elsewhere), "they go to another program");
        assert!(turn.has_come(Near), "and come back");
        assert!(!turn.has_come(This));
        turn.click();
        assert!(turn.has_come(Near), "the host takes it after a click");
        assert!(turn.has_come(Elsewhere), "its window is only about to come to the front");
        assert!(!turn.has_come(This));
    }
}
