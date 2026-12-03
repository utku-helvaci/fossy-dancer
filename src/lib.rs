//! Fossy Dancer: a character that dances in time with the host, drawn from Fruity Dance-style
//! sprite sheets or VRM models. Audio and MIDI pass straight through, so it can sit anywhere in
//! a chain. The dancer can also dance on the desktop, in a transparent window of its own.

use nih_plug::prelude::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

mod builtin;
mod catalog;
mod dancer;
mod desktop;
mod editor;
mod params;
mod sheet;
mod shared;
mod stage;
mod sysex;
mod vrm;

use desktop::supervisor::DesktopDancer;
pub use params::DancerParams;
use params::MAX_MOVES;
use shared::{SharedState, DEFAULT_TEMPO};
use sysex::RawSysEx;

pub struct FossyDancer {
    params: Arc<DancerParams>,
    shared: Arc<SharedState>,
    desktop: Arc<DesktopDancer>,
    sample_rate: f64,
    /// Beat position used when the host reports a tempo but no song position.
    free_beat: f64,
}

impl Default for FossyDancer {
    fn default() -> Self {
        let shared = Arc::new(SharedState::default());
        let params = Arc::new(DancerParams::new(shared.clone()));
        Self {
            desktop: Arc::new(DesktopDancer::new(params.clone(), shared.clone())),
            params,
            shared,
            sample_rate: 44_100.0,
            free_beat: 0.0,
        }
    }
}

impl Plugin for FossyDancer {
    const NAME: &'static str = "Fossy Dancer";
    const VENDOR: &'static str = "Fossy Dancer";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    // `MidiCCs` (rather than `Basic`) so CCs, pitch bend, pressure and program changes pass
    // through as well.
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs;

    type SysExMessage = RawSysEx;
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone(), self.desktop.clone())
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sample_rate = f64::from(buffer_config.sample_rate);
        // Lets the host show move names for the Move parameter even if the editor never opens.
        // This only reads the small text file next to the sprite sheet.
        self.shared
            .set_move_names(dancer::move_names(&self.params.selected_dancer()));
        // Projects saved with the dancer on the desktop bring it back.
        self.desktop.sync();
        true
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let transport = context.transport();
        let tempo = transport
            .tempo
            .filter(|tempo| tempo.is_finite() && *tempo > 0.0)
            .unwrap_or(DEFAULT_TEMPO);
        let beat = transport
            .pos_beats()
            .filter(|beat| beat.is_finite())
            .unwrap_or(self.free_beat);
        let playing = transport.playing;
        self.free_beat = beat + buffer.samples() as f64 / self.sample_rate * tempo / 60.0;
        self.shared.publish(beat, tempo, playing);

        let routing = MidiRouting {
            thru: self.params.midi_thru.value(),
            notes_select_moves: self.params.notes_select_moves.value(),
            base_note: self.params.base_note.value(),
        };
        while let Some(event) = context.next_event() {
            if let Some(event) = routing.route(event, &self.shared) {
                context.send_event(event);
            }
        }

        // The buffer already holds the input, so leaving it alone passes the audio through.
        if !self.params.audio_thru.value() {
            for channel in buffer.as_slice() {
                channel.fill(0.0);
            }
        }

        // Keep receiving blocks during silence so the dancer keeps following the transport.
        ProcessStatus::KeepAlive
    }
}

impl Drop for FossyDancer {
    fn drop(&mut self) {
        self.desktop.stop();
    }
}

/// Entry points for the standalone app in `src/main.rs`.
pub mod app {
    /// The first argument that makes the app the desktop dancer's helper process.
    pub use crate::desktop::HELPER_FLAG;

    /// Runs the desktop dancer window. `args` are the arguments after [`HELPER_FLAG`].
    pub fn run_desktop_helper(args: &[String]) -> i32 {
        crate::desktop::window::run(args)
    }

    /// Tells the plugin code it runs in the standalone app, which is its own helper.
    pub fn set_standalone_executable(executable: std::path::PathBuf) {
        crate::desktop::supervisor::set_standalone_executable(executable);
    }

    /// Starts with the dancer on the desktop.
    pub fn show_on_desktop_at_start() {
        crate::params::show_on_desktop_at_start();
    }
}

/// What happens to each incoming MIDI event.
struct MidiRouting {
    thru: bool,
    notes_select_moves: bool,
    base_note: i32,
}

impl MidiRouting {
    /// Lets note-ons pick the dance move, and returns the event if it should go to the MIDI
    /// output. Real-time safe.
    fn route<S>(&self, event: NoteEvent<S>, shared: &SharedState) -> Option<NoteEvent<S>> {
        shared.midi_events.fetch_add(1, Ordering::Relaxed);

        if let NoteEvent::NoteOn { note, velocity, .. } = event {
            if velocity > 0.0 {
                shared.last_note.store(i32::from(note), Ordering::Relaxed);

                let index = i32::from(note) - self.base_note;
                if self.notes_select_moves && (0..MAX_MOVES as i32).contains(&index) {
                    shared.active_move.store(index as usize, Ordering::Relaxed);
                }
            }
        }

        self.thru.then_some(event)
    }
}

impl ClapPlugin for FossyDancer {
    const CLAP_ID: &'static str = "org.fossy-dancer.fossy-dancer";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("A tempo-synced dancer that plays Fruity Dance-style sprite sheets");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::NoteEffect,
        ClapFeature::Utility,
    ];
}

impl Vst3Plugin for FossyDancer {
    const VST3_CLASS_ID: [u8; 16] = *b"FossyDancer-NiHP";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Tools];
}

nih_export_clap!(FossyDancer);
nih_export_vst3!(FossyDancer);

#[cfg(test)]
mod tests {
    use super::*;

    fn note_on(note: u8, velocity: f32) -> NoteEvent<RawSysEx> {
        NoteEvent::NoteOn {
            timing: 7,
            voice_id: None,
            channel: 3,
            note,
            velocity,
        }
    }

    const ROUTING: MidiRouting = MidiRouting {
        thru: true,
        notes_select_moves: true,
        base_note: 60,
    };

    #[test]
    fn notes_from_the_base_note_up_select_moves() {
        let shared = SharedState::default();
        ROUTING.route(note_on(62, 0.8), &shared);
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 2);
        assert_eq!(shared.last_note.load(Ordering::Relaxed), 62);

        // Below the base note, above the move range, or a zero-velocity note-on: no change.
        ROUTING.route(note_on(59, 0.8), &shared);
        ROUTING.route(note_on(60 + MAX_MOVES as u8, 0.8), &shared);
        ROUTING.route(note_on(60, 0.0), &shared);
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 2);
        assert_eq!(shared.midi_events.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn notes_can_be_kept_from_changing_moves() {
        let shared = SharedState::default();
        let routing = MidiRouting {
            notes_select_moves: false,
            ..ROUTING
        };
        routing.route(note_on(65, 1.0), &shared);
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn midi_thru_forwards_events_unchanged() {
        let shared = SharedState::default();
        let events = [
            note_on(64, 0.5),
            NoteEvent::MidiCC {
                timing: 3,
                channel: 1,
                cc: 74,
                value: 0.25,
            },
            NoteEvent::MidiSysEx {
                timing: 0,
                message: RawSysEx::from_buffer(&[0xf0, 0x7d, 0x01, 0xf7]).unwrap(),
            },
        ];
        for event in events {
            assert_eq!(ROUTING.route(event, &shared), Some(event));
        }

        let blocked = MidiRouting {
            thru: false,
            ..ROUTING
        };
        assert_eq!(blocked.route(note_on(64, 0.5), &shared), None);
        // Even when not passed on, notes still select moves.
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 4);
    }
}
