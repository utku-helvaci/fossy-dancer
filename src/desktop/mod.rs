//! The desktop dancer: the dancer in a window of its own, with a transparent background and no
//! frame, so it dances right on the desktop.
//!
//! The window runs in a helper process (the standalone app started with [`HELPER_FLAG`]), not in
//! the plugin. Opening top-level windows from inside a DAW would change process-wide state the
//! host relies on (the X11 error handler, for one), and the windowing library can only run once
//! per process. The plugin, or the standalone app, starts the helper and sends it everything it
//! needs about 60 times a second over its standard input, one JSON line at a time. The helper
//! reports back on its standard output, and quits as soon as its input closes.

mod outline;
pub mod supervisor;
pub mod window;

use crate::language::Language;
use crate::shared::TransportSnapshot;
use crate::stage::ViewSettings;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The first argument that starts the standalone app as the desktop dancer helper.
pub const HELPER_FLAG: &str = "--desktop-helper";
/// The version of the messages below. The helper refuses to run with another version.
pub const PROTOCOL: u32 = 1;

pub const DEFAULT_SIZE: (u32, u32) = (300, 400);
pub const MIN_SIDE: u32 = 120;
pub const MAX_SIDE: u32 = 2000;

/// The desktop dancer's settings, saved with the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    pub shown: bool,
    pub always_on_top: bool,
    /// Clicks go through the window to whatever is below.
    pub click_through: bool,
    /// The window's top-left corner on the desktop, in physical pixels, once it was moved.
    pub position: Option<(i32, i32)>,
    /// The window's size in logical pixels.
    pub size: (u32, u32),
    /// The dancer stands on the podium chosen in the editor.
    pub podium: bool,
    /// Spotlights in the colors of the chords heard shine on the dancer.
    pub spotlights: bool,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            shown: false,
            always_on_top: true,
            click_through: false,
            position: None,
            size: DEFAULT_SIZE,
            podium: false,
            spotlights: false,
        }
    }
}

/// The host transport, as sent to the helper.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WireTransport {
    pub beat: f64,
    pub tempo: f64,
    pub playing: bool,
    /// Milliseconds since the plugin processed audio, or `None` if it never has.
    pub age_ms: Option<f64>,
    pub notes_held: bool,
    /// Milliseconds since a note started or ended, or `None` if none has.
    pub note_age_ms: Option<f64>,
}

impl From<TransportSnapshot> for WireTransport {
    fn from(snapshot: TransportSnapshot) -> Self {
        let millis = |age: Duration| age.as_secs_f64() * 1000.0;
        Self {
            beat: snapshot.beat,
            tempo: snapshot.tempo,
            playing: snapshot.playing,
            age_ms: snapshot.age.map(millis),
            notes_held: snapshot.notes_held,
            note_age_ms: snapshot.note_age.map(millis),
        }
    }
}

impl WireTransport {
    /// The snapshot as it is `since` after it was received.
    pub fn snapshot(&self, since: Duration) -> TransportSnapshot {
        let age = |millis: Option<f64>| {
            millis
                .and_then(|millis| Duration::try_from_secs_f64(millis / 1000.0).ok())
                .map(|age| age.saturating_add(since))
        };
        TransportSnapshot {
            beat: self.beat,
            tempo: if self.tempo.is_finite() && self.tempo > 0.0 { self.tempo } else { 120.0 },
            playing: self.playing,
            age: age(self.age_ms),
            notes_held: self.notes_held,
            note_age: age(self.note_age_ms),
        }
    }
}

/// What the plugin sends the helper.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Update {
    pub view: ViewSettings,
    pub transport: WireTransport,
    pub always_on_top: bool,
    pub click_through: bool,
    /// The language the plugin speaks.
    pub language: Option<Language>,
}

/// What the helper tells the plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    /// The user moved the window; its top-left corner in physical pixels.
    Moved { x: i32, y: i32 },
    /// The user resized the window; its size in logical pixels.
    Resized { width: u32, height: u32 },
    AlwaysOnTop(bool),
    ClickThrough(bool),
    /// The user turned the podium on or off.
    Podium(bool),
    /// The user turned the spotlights on or off.
    Spotlights(bool),
    /// The user closed the window.
    Closed,
    /// Something to show the user, such as a dancer that did not load. Empty clears it.
    Status(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_a_round_trip_and_tolerate_missing_fields() {
        let update = Update {
            view: ViewSettings {
                dancer: String::from("Seed-san.vrm"),
                active_move: 3,
                podium: Some(String::from("Neon stage/scene.gltf")),
                lights: Some(vec![crate::lights::ChordLight {
                    color: [255, 90, 170],
                    age: 1.5,
                }]),
                ..ViewSettings::default()
            },
            transport: WireTransport {
                beat: 12.5,
                tempo: 128.0,
                playing: true,
                age_ms: Some(4.0),
                notes_held: true,
                note_age_ms: Some(250.0),
            },
            always_on_top: true,
            click_through: false,
            language: Some(Language::Turkish),
        };
        let line = serde_json::to_string(&update).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Update>(&line).unwrap(), update);

        // An older or newer plugin may leave fields out.
        let partial: Update = serde_json::from_str(r#"{"view": {"dancer": "x"}}"#).unwrap();
        assert_eq!(partial.view.dancer, "x");
        assert_eq!(partial.language, None);
        assert_eq!(partial.view.size, ViewSettings::default().size);

        // A desktop dancer from before podiums stays as it was.
        assert_eq!(partial.view.podium, None);
        assert_eq!(partial.view.lights, None);

        for report in [Report::Moved { x: -5, y: 20 }, Report::Closed, Report::Status(String::from("hi")), Report::Podium(true), Report::Spotlights(false)] {
            let line = serde_json::to_string(&report).unwrap();
            assert_eq!(serde_json::from_str::<Report>(&line).unwrap(), report);
        }
    }

    #[test]
    fn transport_ages_while_in_flight() {
        let wire = WireTransport {
            beat: 1.0,
            tempo: 0.0,
            playing: true,
            age_ms: Some(10.0),
            notes_held: false,
            note_age_ms: Some(-1.0),
        };
        let snapshot = wire.snapshot(Duration::from_millis(5));
        assert_eq!(snapshot.age, Some(Duration::from_millis(15)));
        assert_eq!(snapshot.tempo, 120.0);
        assert_eq!(snapshot.note_age, None);

        // A helper from before notes were sent along still understands the rest.
        let old: WireTransport = serde_json::from_str(r#"{"beat": 2.0, "tempo": 90.0, "playing": false, "age_ms": 1.0}"#).unwrap();
        assert_eq!(old.beat, 2.0);
        assert!(!old.notes_held);
        assert_eq!(old.note_age_ms, None);
    }
}
