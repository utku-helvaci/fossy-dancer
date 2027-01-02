//! Fossy Dancer: a character that dances in time with the host, drawn from Fruity Dance-style
//! sprite sheets or VRM models. Audio and MIDI pass straight through, so it can sit anywhere in
//! a chain. The dancer can also dance on the desktop, in a transparent window of its own.

use nih_plug::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

mod archive;
mod beat;
mod builtin;
mod catalog;
mod chord_view;
mod chords;
mod dancer;
mod desktop;
mod download;
mod editor;
mod failure;
mod guide;
mod harmony;
mod language;
mod lights;
mod mouse;
mod params;
mod podium;
#[cfg(test)]
mod screen;
mod sheet;
mod shared;
mod stage;
mod sysex;
mod updates;
mod vrm;
mod wheel_camera;

use beat::BeatTracker;
use desktop::supervisor::DesktopDancer;
use harmony::Analyzer;
pub use params::DancerParams;
use params::{has_midi_channel, AudioChannels, ALL_MIDI_CHANNELS, MAX_MOVES};
use shared::{BeatSource, SharedState, COLUMN_SECONDS, DEFAULT_TEMPO};
use sysex::RawSysEx;

/// Plugin instances alive in this process.
static INSTANCES: AtomicUsize = AtomicUsize::new(0);

pub struct FossyDancer {
    params: Arc<DancerParams>,
    shared: Arc<SharedState>,
    desktop: Arc<DesktopDancer>,
    sample_rate: f64,
    /// Beat position used when the host reports a tempo but no song position.
    free_beat: f64,
    harmony: Analyzer,
    /// The move the harmony last asked for.
    harmony_move: Option<usize>,
    beats: BeatTracker,
    /// Whether the beat tracker listened to the last block.
    listening: bool,
    /// The MIDI channels listened to in the last block.
    midi_channels: u16,
    /// Seconds since the last column of the spectrogram.
    column_time: f32,
}

impl Default for FossyDancer {
    fn default() -> Self {
        INSTANCES.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(SharedState::default());
        let params = Arc::new(DancerParams::new(shared.clone()));
        Self {
            desktop: Arc::new(DesktopDancer::new(params.clone(), shared.clone())),
            params,
            shared,
            sample_rate: 44_100.0,
            free_beat: 0.0,
            harmony: Analyzer::default(),
            harmony_move: None,
            beats: BeatTracker::default(),
            listening: false,
            midi_channels: ALL_MIDI_CHANNELS,
            column_time: 0.0,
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
        self.harmony.prepare(buffer_config.sample_rate);
        self.beats.prepare(buffer_config.sample_rate);
        // Lets the host show move names for the Move parameter even if the editor never opens.
        // This only reads the small text file next to the sprite sheet.
        self.shared
            .set_move_names(dancer::move_names(&self.params.selected_dancer()));
        // Projects saved with the dancer on the desktop bring it back.
        self.desktop.sync();
        true
    }

    fn reset(&mut self) {
        self.harmony.all_notes_off();
        self.shared.all_notes_off();
        self.beats.forget();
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

        // Without a playing transport, the beat heard in the audio leads. In the standalone app
        // it always does: its transport is a clock that runs at a fixed tempo, or JACK's, which
        // hardly anyone starts.
        let audio_channels = self.params.audio_channels.value();
        let listening = self.params.hear_beat.value()
            && audio_channels != AudioChannels::Off
            && (!playing || desktop::supervisor::standalone());
        let heard = if listening {
            self.beats.process(audio_channels.pick(buffer.as_slice_immutable()))
        } else {
            if self.listening {
                self.beats.forget();
            }
            None
        };
        self.listening = listening;
        match heard {
            Some(heard) => {
                self.shared.publish(heard.position, heard.tempo, true);
                self.shared.set_beat_source(BeatSource::Heard);
            }
            None => {
                self.shared.publish(beat, tempo, playing);
                self.shared
                    .set_beat_source(if playing { BeatSource::Host } else { BeatSource::None });
            }
        }

        let follow_harmony = self.params.follow_harmony.value();
        let midi_channels = self.params.midi_channels.load(Ordering::Relaxed);
        if midi_channels != self.midi_channels {
            // Notes held on a channel no longer listened to would never end.
            self.shared.all_notes_off();
            self.harmony.all_notes_off();
            self.midi_channels = midi_channels;
        }
        let routing = MidiRouting {
            thru: self.params.midi_thru.value(),
            // While moves follow the harmony, notes are chords to listen to.
            notes_select_moves: self.params.notes_select_moves.value() && !follow_harmony,
            base_note: self.params.base_note.value(),
            channels: midi_channels,
        };
        while let Some(event) = context.next_event() {
            if let Some(event) = routing.route(event, &self.shared, &mut self.harmony) {
                context.send_event(event);
            }
        }

        // Listen before the audio may be muted below.
        let seconds = (buffer.samples() as f64 / self.sample_rate) as f32;
        let harmony_wanted = self.params.harmony_wanted() || self.shared.desktop_lights.load(Ordering::Relaxed);
        self.listen(audio_channels.pick(buffer.as_slice_immutable()), seconds, follow_harmony, harmony_wanted);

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

impl FossyDancer {
    /// Listens to the harmony of this block's notes and audio while it is `wanted`, for the
    /// editor's chord views, and adds the spectrogram's columns. When `follow` is on, it also
    /// switches to the move of each new chord's scale degree. Real-time safe.
    fn listen<C: AsRef<[f32]>>(&mut self, channels: &[C], seconds: f32, follow: bool, wanted: bool) {
        if !wanted {
            self.harmony.idle(seconds);
            self.shared.set_harmony(harmony::Reading::default());
            self.harmony_move = None;
            self.column_time = 0.0;
            return;
        }
        let reading = self.harmony.process(channels, seconds);
        self.shared.set_harmony(reading);

        self.column_time += seconds;
        if self.column_time >= COLUMN_SECONDS {
            // After a long block, one column stands for it.
            self.column_time = (self.column_time - COLUMN_SECONDS).min(COLUMN_SECONDS);
            self.shared
                .spectrum
                .push(&self.harmony.levels(), self.harmony.midi_notes(), reading);
        }

        if !follow {
            self.harmony_move = None;
            return;
        }
        if let Some(degree) = reading.degree() {
            let wanted = self.shared.harmony_move(degree);
            // Only on a change, so a move picked by hand stays until the next chord.
            if self.harmony_move != Some(wanted) {
                self.shared.active_move.store(wanted, Ordering::Relaxed);
                self.harmony_move = Some(wanted);
            }
        }
    }
}

impl Drop for FossyDancer {
    fn drop(&mut self) {
        self.desktop.stop();
        // The host may unload the plugin once the last instance is gone, so no thread of ours
        // may still be running then.
        if INSTANCES.fetch_sub(1, Ordering::Relaxed) == 1 {
            updates::finish();
        }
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

    /// Our own options, for `--help`.
    pub fn options_help() -> String {
        use crate::language::tr;
        format!("{}\n  --desktop  {}", tr!("Fossy Dancer options:"), tr!("Show the dancer on the desktop from the start"))
    }

    /// Starts with the dancer on the desktop.
    pub fn show_on_desktop_at_start() {
        crate::params::show_on_desktop_at_start();
    }

    /// Whether there is anything to hear or play on Windows: on a device named in the app's
    /// options, or through JACK.
    #[cfg(windows)]
    pub fn uses_sound(args: &[String]) -> bool {
        names_sound(args) || jack::Client::new("fossy_dancer", jack::ClientOptions::NO_START_SERVER).is_ok()
    }

    /// Whether the app's options name an audio backend or a sound or MIDI device.
    #[cfg(any(windows, test))]
    pub(crate) fn names_sound(args: &[String]) -> bool {
        const DEVICES: [&str; 4] = ["--input-device", "--output-device", "--midi-input", "--midi-output"];
        args.iter().skip(1).any(|arg| {
            let name = arg.split('=').next().unwrap_or(arg);
            name == "--backend" || DEVICES.contains(&name) || (arg.starts_with("-b") && !arg.starts_with("--"))
        })
    }

    /// Tells the user that the app stopped because of `panic`. Started from its icon, it has no
    /// terminal to say so in.
    pub fn tell_failure(panic: &(dyn std::any::Any + Send)) {
        crate::failure::tell(&crate::failure::no_start(panic));
    }

    /// How much larger than usual the system draws things on a high-resolution screen, such as
    /// 1.5 for 150%, if it says so.
    #[cfg(not(target_os = "macos"))]
    pub fn system_scale() -> Option<f32> {
        #[cfg(target_os = "linux")]
        let dpi: f32 = {
            // Desktops tell X11 programs through this resource, under Wayland too.
            let (connection, _) = x11rb::connect(None).ok()?;
            let resources = x11rb::resource_manager::new_from_default(&connection).ok()?;
            resources.get_string("Xft.dpi", "")?.trim().parse().ok()?
        };
        #[cfg(windows)]
        let dpi = {
            use windows_sys::Win32::UI::HiDpi::{
                GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
            };
            // SAFETY: neither has preconditions. A process that did not declare itself aware is
            // told 96; the window does the same later on.
            unsafe {
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
                GetDpiForSystem() as f32
            }
        };
        #[cfg(not(any(target_os = "linux", windows)))]
        let dpi = 96.0f32;
        let scale = dpi / 96.0;
        (scale.is_finite() && scale > 1.0).then_some(scale.min(4.0))
    }
}

/// What happens to each incoming MIDI event.
struct MidiRouting {
    thru: bool,
    notes_select_moves: bool,
    base_note: i32,
    /// The channels whose notes count, one bit each.
    channels: u16,
}

impl MidiRouting {
    /// Lets note-ons pick the dance move, tells the harmony analysis which notes sound and the
    /// dancer which are held, and returns the event if it should go to the MIDI output. Notes
    /// on channels not listened to only pass through. Real-time safe.
    fn route<S>(&self, event: NoteEvent<S>, shared: &SharedState, harmony: &mut Analyzer) -> Option<NoteEvent<S>> {
        shared.midi_events.fetch_add(1, Ordering::Relaxed);
        let channel = event.channel();
        let heard = channel.map_or(true, |channel| has_midi_channel(self.channels, channel));
        if let Some(channel) = channel {
            shared.channel_events[usize::from(channel & 15)].fetch_add(1, Ordering::Relaxed);
            shared.last_event_heard.store(heard, Ordering::Relaxed);
        }

        match event {
            NoteEvent::NoteOn { note, velocity, channel, .. } if velocity > 0.0 => {
                shared.last_note.store(i32::from(note), Ordering::Relaxed);
                shared.last_note_channel.store(channel & 15, Ordering::Relaxed);
                if heard {
                    shared.note(note, true);
                    harmony.note_on(note, velocity);

                    let index = i32::from(note) - self.base_note;
                    if self.notes_select_moves && (0..MAX_MOVES as i32).contains(&index) {
                        shared.active_move.store(index as usize, Ordering::Relaxed);
                    }
                }
            }
            NoteEvent::NoteOn { note, .. } | NoteEvent::NoteOff { note, .. } | NoteEvent::Choke { note, .. } if heard => {
                shared.note(note, false);
                harmony.note_off(note);
            }
            // The sustain pedal.
            NoteEvent::MidiCC { cc: 64, value, .. } if heard => harmony.pedal(value >= 0.5),
            // All sound off and all notes off.
            NoteEvent::MidiCC { cc: 120 | 123, .. } => {
                shared.all_notes_off();
                harmony.all_notes_off();
            }
            _ => {}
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

    #[test]
    fn knows_when_options_name_a_sound_device() {
        let names_sound = |options: &str| {
            let args: Vec<String> = std::iter::once("fossy-dancer").chain(options.split_whitespace()).map(String::from).collect();
            app::names_sound(&args)
        };
        for options in ["--backend jack", "--backend=wasapi", "-b jack", "-bjack", "--midi-input Keys", "--input-device=Mic"] {
            assert!(names_sound(options), "{options}");
        }
        for options in ["", "--tempo 90", "--desktop --dpi-scale=1.5", "--period-size 256"] {
            assert!(!names_sound(options), "{options}");
        }
    }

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
        channels: ALL_MIDI_CHANNELS,
    };

    #[test]
    fn notes_on_other_channels_only_pass_through() {
        let shared = SharedState::default();
        let mut harmony = Analyzer::default();
        // Channels 1 and 10 (numbered from 0: 0 and 9); the test notes come on channel 4.
        let routing = MidiRouting {
            channels: 1 | 1 << 9,
            ..ROUTING
        };
        let passed = routing.route(note_on(63, 0.8), &shared, &mut harmony);
        assert!(passed.is_some());
        assert_eq!(shared.active_move.load(Ordering::Relaxed), shared::DEFAULT_MOVE);
        assert!(!shared.snapshot().notes_held);
        assert!(!shared.last_event_heard.load(Ordering::Relaxed));
        assert_eq!(shared.channel_events[3].load(Ordering::Relaxed), 1);
        assert_eq!(shared.last_note_channel.load(Ordering::Relaxed), 3);

        // On channel 10 the note counts.
        let on_ten = NoteEvent::<RawSysEx>::NoteOn {
            timing: 0,
            voice_id: None,
            channel: 9,
            note: 63,
            velocity: 0.8,
        };
        routing.route(on_ten, &shared, &mut harmony);
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 3);
        assert!(shared.snapshot().notes_held);
        assert!(shared.last_event_heard.load(Ordering::Relaxed));

        // All notes off ends notes whatever its channel.
        let all_notes_off = NoteEvent::<RawSysEx>::MidiCC {
            timing: 0,
            channel: 3,
            cc: 123,
            value: 0.0,
        };
        routing.route(all_notes_off, &shared, &mut harmony);
        assert!(!shared.snapshot().notes_held);
    }

    #[test]
    fn listens_to_the_chosen_audio_channels() {
        let stereo = [[1.0f32; 4], [2.0; 4]];
        assert_eq!(AudioChannels::Both.pick(&stereo).len(), 2);
        assert_eq!(AudioChannels::Left.pick(&stereo), &stereo[..1]);
        assert_eq!(AudioChannels::Right.pick(&stereo), &stereo[1..]);
        let mono = [[1.0f32; 4]];
        assert_eq!(AudioChannels::Right.pick(&mono), &mono[..]);
        assert!(AudioChannels::Off.pick(&stereo).is_empty());
    }

    #[test]
    fn notes_from_the_base_note_up_select_moves() {
        let shared = SharedState::default();
        ROUTING.route(note_on(62, 0.8), &shared, &mut Analyzer::default());
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 2);
        assert_eq!(shared.last_note.load(Ordering::Relaxed), 62);

        // Below the base note, above the move range, or a zero-velocity note-on: no change.
        ROUTING.route(note_on(59, 0.8), &shared, &mut Analyzer::default());
        ROUTING.route(note_on(60 + MAX_MOVES as u8, 0.8), &shared, &mut Analyzer::default());
        ROUTING.route(note_on(60, 0.0), &shared, &mut Analyzer::default());
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 2);
        assert_eq!(shared.midi_events.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn chords_pick_moves() {
        let mut plugin = FossyDancer::default();
        plugin.harmony.prepare(44_100.0);
        plugin.shared.set_move_names(vrm::dance::move_names());
        let names = vrm::dance::move_names();
        let silence = [[0.0f32; 441]];
        let mut play = |notes: &[u8]| {
            for &note in notes {
                plugin.harmony.note_on(note, 0.8);
            }
            for _ in 0..100 {
                plugin.listen(&silence, 0.01, true, true);
            }
            for &note in notes {
                plugin.harmony.note_off(note);
            }
            names[plugin.shared.active_move.load(Ordering::Relaxed)].clone()
        };
        // I, V, vi and IV in C major.
        assert_eq!(play(&[48, 64, 67]), "Bounce");
        assert_eq!(play(&[43, 62, 67, 71]), "Raise the roof");
        assert_eq!(play(&[45, 64, 69, 72]), "Clap");
        assert_eq!(play(&[41, 65, 69, 72]), "Wave");
        assert_eq!(play(&[48, 64, 67]), "Bounce");
    }

    #[test]
    fn the_views_hear_the_chords_without_changing_moves() {
        let mut plugin = FossyDancer::default();
        let sample_rate = 44_100.0;
        plugin.harmony.prepare(sample_rate);
        // An A minor chord, with overtones, for two seconds; only the views listen.
        let mut time = 0.0f32;
        let mut block = [0.0f32; 441];
        for _ in 0..200 {
            for sample in &mut block {
                *sample = [57u8, 60, 64, 69, 72, 76]
                    .iter()
                    .map(|&note| {
                        let frequency = 440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0);
                        (1..=3).map(|harmonic| (std::f32::consts::TAU * frequency * harmonic as f32 * time).sin() / harmonic as f32).sum::<f32>()
                    })
                    .sum::<f32>()
                    * 0.05;
                time += 1.0 / sample_rate;
            }
            plugin.listen(&[&block[..]], 0.01, false, true);
        }
        let mut columns = Vec::new();
        plugin.shared.spectrum.read(&mut columns);
        assert!((19..=21).contains(&columns.len()), "{} columns", columns.len());
        let last = columns.last().unwrap();
        assert_eq!(last.reading.chord.map(|chord| (chord.root, chord.quality)), Some((9, harmony::Quality::Minor)));
        // The chord's notes are the loudest.
        let a3 = 57 - harmony::LOWEST_NOTE;
        assert!(last.levels[a3] > last.levels[a3 + 1] && last.levels[a3] > 100, "{:?}", &last.levels[..24]);
        assert_eq!(plugin.shared.active_move.load(Ordering::Relaxed), shared::DEFAULT_MOVE);

        // Nothing listens: the harmony and the spectrogram stop.
        plugin.listen(&[&block[..]], 0.5, false, false);
        assert_eq!(plugin.shared.harmony(), harmony::Reading::default());
        assert_eq!(plugin.shared.spectrum.written(), columns.len() as u64);
    }

    #[test]
    fn notes_can_be_kept_from_changing_moves() {
        let shared = SharedState::default();
        let routing = MidiRouting {
            notes_select_moves: false,
            ..ROUTING
        };
        routing.route(note_on(65, 1.0), &shared, &mut Analyzer::default());
        assert_eq!(shared.active_move.load(Ordering::Relaxed), shared::DEFAULT_MOVE);
    }

    #[test]
    fn the_dancer_knows_which_notes_are_held() {
        let shared = SharedState::default();
        let mut harmony = Analyzer::default();
        assert!(!shared.snapshot().notes_held);
        assert_eq!(shared.snapshot().note_age, None);

        ROUTING.route(note_on(60, 0.8), &shared, &mut harmony);
        ROUTING.route(note_on(127, 0.8), &shared, &mut harmony);
        let snapshot = shared.snapshot();
        assert!(snapshot.notes_held);
        assert!(snapshot.note_age.is_some());

        let note_off = |note| NoteEvent::<RawSysEx>::NoteOff {
            timing: 0,
            voice_id: None,
            channel: 3,
            note,
            velocity: 0.0,
        };
        ROUTING.route(note_off(60), &shared, &mut harmony);
        assert!(shared.snapshot().notes_held);
        // A note-on without velocity ends a note too.
        ROUTING.route(note_on(127, 0.0), &shared, &mut harmony);
        assert!(!shared.snapshot().notes_held);

        // All notes off.
        ROUTING.route(note_on(64, 0.8), &shared, &mut harmony);
        let all_notes_off = NoteEvent::<RawSysEx>::MidiCC {
            timing: 0,
            channel: 3,
            cc: 123,
            value: 0.0,
        };
        ROUTING.route(all_notes_off, &shared, &mut harmony);
        assert!(!shared.snapshot().notes_held);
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
            assert_eq!(ROUTING.route(event, &shared, &mut Analyzer::default()), Some(event));
        }

        let blocked = MidiRouting {
            thru: false,
            ..ROUTING
        };
        assert_eq!(blocked.route(note_on(64, 0.5), &shared, &mut Analyzer::default()), None);
        // Even when not passed on, notes still select moves.
        assert_eq!(shared.active_move.load(Ordering::Relaxed), 4);
    }
}
