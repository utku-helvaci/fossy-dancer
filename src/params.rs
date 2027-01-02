use crate::chords::ChordColors;
use crate::desktop::DesktopSettings;
use crate::shared::{SharedState, DEFAULT_MOVE};
use crate::wheel_camera::WheelCamera;
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, RwLock};

/// Set by the standalone app's `--desktop` option: new instances start out on the desktop.
static DESKTOP_AT_START: AtomicBool = AtomicBool::new(false);

pub fn show_on_desktop_at_start() {
    DESKTOP_AT_START.store(true, Ordering::Relaxed);
}

/// Range of the Move parameter and of the notes that select moves. A dancer with fewer moves
/// wraps around.
pub const MAX_MOVES: usize = 32;

/// Dancer id of the procedurally drawn dancer that ships with the plugin.
pub const BUILTIN_DANCER: &str = "@builtin";

/// All 16 MIDI channels, one bit each: channel 1 is the lowest bit.
pub const ALL_MIDI_CHANNELS: u16 = u16::MAX;

/// Whether `channels` (one bit per channel) includes `channel`, numbered from 0.
pub fn has_midi_channel(channels: u16, channel: u8) -> bool {
    channels & (1 << (channel & 15)) != 0
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    #[name = "1/4x"]
    Quarter,
    #[name = "1/2x"]
    Half,
    #[name = "1x"]
    Normal,
    #[name = "2x"]
    Double,
    #[name = "4x"]
    Quadruple,
}

impl Speed {
    pub fn multiplier(self) -> f64 {
        match self {
            Speed::Quarter => 0.25,
            Speed::Half => 0.5,
            Speed::Normal => 1.0,
            Speed::Double => 2.0,
            Speed::Quadruple => 4.0,
        }
    }
}

/// What the dancer does while the host transport is stopped.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoppedMode {
    /// Loop the first row, which Fruity Dance sheets use as the waiting animation.
    #[name = "Idle (first row)"]
    Idle,
    #[name = "Keep dancing"]
    Dance,
    #[name = "Freeze"]
    Freeze,
}

/// The input channels the beat and harmony analysis listens to.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioChannels {
    #[name = "Left + right"]
    Both,
    #[name = "Left"]
    Left,
    #[name = "Right"]
    Right,
    /// No audio: the beat comes from the host, and the chords from MIDI notes.
    #[name = "None"]
    Off,
}

impl AudioChannels {
    /// The channels of `input` to listen to. A mono input is the same on every side.
    pub fn pick<C>(self, input: &[C]) -> &[C] {
        match self {
            AudioChannels::Off => &input[..0],
            _ if input.len() < 2 => input,
            AudioChannels::Both => input,
            AudioChannels::Left => &input[..1],
            AudioChannels::Right => &input[1..2],
        }
    }
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    #[name = "Dark"]
    Dark,
    #[name = "Black"]
    Black,
    #[name = "White"]
    White,
    #[name = "Green screen"]
    Green,
    #[name = "Blue screen"]
    Blue,
    #[name = "Magenta screen"]
    Magenta,
}

#[derive(Params)]
pub struct DancerParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    /// File name (without extension) of the selected sprite sheet, or [`BUILTIN_DANCER`].
    #[persist = "dancer"]
    pub dancer: Arc<RwLock<String>>,
    /// Where the dancer stands, as an offset from the stage center in fractions of the stage size.
    #[persist = "offset"]
    pub offset: Arc<RwLock<(f32, f32)>>,
    #[persist = "show-controls"]
    pub show_controls: Arc<RwLock<bool>>,
    #[persist = "desktop"]
    pub desktop: Arc<RwLock<DesktopSettings>>,
    /// The MIDI channels whose notes the dancer follows, one bit each (channel 1 is the lowest).
    /// Notes on the others still pass through.
    #[persist = "midi-channels"]
    pub midi_channels: Arc<AtomicU16>,
    /// The color of each chord, by its place on the chord wheel.
    #[persist = "chord-colors"]
    pub chord_colors: Arc<RwLock<ChordColors>>,
    /// The podium the dancer stands on when it has one: [`crate::podium::BUILTIN_PODIUM`] or a
    /// podium file's id.
    #[persist = "podium"]
    pub podium: Arc<RwLock<String>>,
    /// How the chord wheels are looked at.
    #[persist = "wheel-camera"]
    pub wheel_camera: Arc<RwLock<WheelCamera>>,

    #[id = "move"]
    pub dance_move: IntParam,
    #[id = "speed"]
    pub speed: EnumParam<Speed>,
    #[id = "sync"]
    pub sync_changes: BoolParam,
    #[id = "mirror"]
    pub mirror: BoolParam,
    #[id = "blend"]
    pub blend: FloatParam,
    #[id = "reflect"]
    pub reflect: FloatParam,
    #[id = "size"]
    pub size: FloatParam,
    #[id = "stopped"]
    pub when_stopped: EnumParam<StoppedMode>,
    /// Without a playing transport, dance to the beat heard in the audio.
    #[id = "beat"]
    pub hear_beat: BoolParam,

    #[id = "notes"]
    pub notes_select_moves: BoolParam,
    /// Moves follow the chords: each scale degree has its own move.
    #[id = "harmony"]
    pub follow_harmony: BoolParam,
    #[id = "base_note"]
    pub base_note: IntParam,
    #[id = "midi_thru"]
    pub midi_thru: BoolParam,
    #[id = "audio_thru"]
    pub audio_thru: BoolParam,
    /// The input channels the beat and the harmony are heard in.
    #[id = "audio_in"]
    pub audio_channels: EnumParam<AudioChannels>,

    #[id = "background"]
    pub background: EnumParam<Background>,
    #[id = "pixel_art"]
    pub pixel_art: BoolParam,
    /// Chord wheels of the chords heard, the newest in front, over the stage.
    #[id = "wheel"]
    pub show_wheel: BoolParam,
    /// The notes heard over time, with the chords boxed in their colors.
    #[id = "spectrogram"]
    pub show_spectrogram: BoolParam,
    /// The chords' colors light the dancer.
    #[id = "spotlights"]
    pub spotlights: BoolParam,
    /// The dancer stands on a podium.
    #[id = "podium"]
    pub show_podium: BoolParam,
}

impl DancerParams {
    pub fn new(shared: Arc<SharedState>) -> Self {
        let move_target = shared.clone();
        let move_labels = shared;

        Self {
            editor_state: EguiState::from_size(440, 600),
            dancer: Arc::new(RwLock::new(BUILTIN_DANCER.to_owned())),
            offset: Arc::new(RwLock::new((0.0, 0.0))),
            show_controls: Arc::new(RwLock::new(true)),
            desktop: Arc::new(RwLock::new(DesktopSettings {
                shown: DESKTOP_AT_START.load(Ordering::Relaxed),
                ..DesktopSettings::default()
            })),
            midi_channels: Arc::new(AtomicU16::new(ALL_MIDI_CHANNELS)),
            chord_colors: Arc::new(RwLock::new(ChordColors::default())),
            podium: Arc::new(RwLock::new(crate::podium::BUILTIN_PODIUM.to_owned())),
            wheel_camera: Arc::new(RwLock::new(WheelCamera::default())),

            dance_move: IntParam::new(
                "Move",
                DEFAULT_MOVE as i32 + 1,
                IntRange::Linear {
                    min: 1,
                    max: MAX_MOVES as i32,
                },
            )
            .with_callback(Arc::new(move |value| {
                move_target
                    .active_move
                    .store((value - 1).max(0) as usize, Ordering::Relaxed)
            }))
            .with_value_to_string(Arc::new(move |value| {
                let index = (value - 1).max(0) as usize;
                match move_labels.move_names.try_read() {
                    Ok(names) if !names.is_empty() => {
                        format!("{value}: {}", names[index % names.len()])
                    }
                    _ => value.to_string(),
                }
            }))
            .with_string_to_value(Arc::new(|string| {
                string.split(':').next()?.trim().parse().ok()
            })),
            speed: EnumParam::new("Speed", Speed::Normal),
            sync_changes: BoolParam::new("Sync changes", true),
            mirror: BoolParam::new("Mirror", false),
            blend: FloatParam::new("Blend", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            reflect: FloatParam::new("Reflect", 0.25, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            size: FloatParam::new("Size", 0.9, FloatRange::Linear { min: 0.1, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            when_stopped: EnumParam::new("When stopped", StoppedMode::Idle),
            hear_beat: BoolParam::new("Hear the beat", true),

            notes_select_moves: BoolParam::new("Notes select moves", true),
            follow_harmony: BoolParam::new("Follow harmony", false),
            base_note: IntParam::new("Base note", 60, IntRange::Linear { min: 0, max: 127 })
                .with_value_to_string(formatters::v2s_i32_note_formatter())
                .with_string_to_value(formatters::s2v_i32_note_formatter()),
            midi_thru: BoolParam::new("MIDI thru", true),
            audio_thru: BoolParam::new("Audio thru", true),
            audio_channels: EnumParam::new("Audio channels", AudioChannels::Both).non_automatable(),

            background: EnumParam::new("Background", Background::Dark).non_automatable(),
            pixel_art: BoolParam::new("Pixel art", false).non_automatable(),
            show_wheel: BoolParam::new("Chord wheel", false).non_automatable(),
            show_spectrogram: BoolParam::new("Spectrogram", false).non_automatable(),
            spotlights: BoolParam::new("Spotlights", false),
            show_podium: BoolParam::new("Podium", false).non_automatable(),
        }
    }

    pub fn desktop_settings(&self) -> DesktopSettings {
        self.desktop
            .read()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    /// Whether anything needs the harmony analysis: following it, or showing it.
    pub fn harmony_wanted(&self) -> bool {
        self.follow_harmony.value()
            || self.show_wheel.value()
            || self.show_spectrogram.value()
            || self.spotlights.value()
    }

    pub fn chord_colors(&self) -> ChordColors {
        self.chord_colors.read().map(|colors| colors.clone()).unwrap_or_default()
    }

    pub fn wheel_camera(&self) -> WheelCamera {
        self.wheel_camera.read().map(|camera| *camera).unwrap_or_default()
    }

    /// The podium chosen, whether or not one is shown.
    pub fn selected_podium(&self) -> String {
        self.podium
            .read()
            .map(|id| id.clone())
            .unwrap_or_else(|_| crate::podium::BUILTIN_PODIUM.to_owned())
    }

    pub fn selected_dancer(&self) -> String {
        self.dancer
            .read()
            .map(|id| id.clone())
            .unwrap_or_else(|_| BUILTIN_DANCER.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_midi_channels_are_saved_with_the_project() {
        let params = DancerParams::new(Arc::new(SharedState::default()));
        assert_eq!(params.midi_channels.load(Ordering::Relaxed), ALL_MIDI_CHANNELS);
        params.midi_channels.store(1 << 9, Ordering::Relaxed);
        let saved = params.serialize_fields();

        let reloaded = DancerParams::new(Arc::new(SharedState::default()));
        reloaded.deserialize_fields(&saved);
        assert_eq!(reloaded.midi_channels.load(Ordering::Relaxed), 1 << 9);
        assert!(has_midi_channel(1 << 9, 9) && !has_midi_channel(1 << 9, 0));
    }

    #[test]
    fn the_podium_is_saved_with_the_project() {
        let params = DancerParams::new(Arc::new(SharedState::default()));
        assert_eq!(params.selected_podium(), crate::podium::BUILTIN_PODIUM);
        *params.podium.write().unwrap() = String::from("Neon stage/scene.gltf");
        params.desktop.write().unwrap().podium = true;
        let saved = params.serialize_fields();

        let reloaded = DancerParams::new(Arc::new(SharedState::default()));
        reloaded.deserialize_fields(&saved);
        assert_eq!(reloaded.selected_podium(), "Neon stage/scene.gltf");
        assert!(reloaded.desktop_settings().podium);
        assert!(!reloaded.desktop_settings().spotlights);
    }

    #[test]
    fn the_wheel_camera_is_saved_with_the_project() {
        let params = DancerParams::new(Arc::new(SharedState::default()));
        let camera = WheelCamera {
            place: [0.4, 0.1],
            view: [-0.7, 0.2],
            tilt: [0.0, 0.9],
        };
        *params.wheel_camera.write().unwrap() = camera;
        let mut saved = params.serialize_fields();

        let reloaded = DancerParams::new(Arc::new(SharedState::default()));
        assert_eq!(reloaded.wheel_camera(), WheelCamera::default());
        reloaded.deserialize_fields(&saved);
        assert_eq!(reloaded.wheel_camera(), camera);
        // Projects from before there was a camera open with the usual one.
        saved.remove("wheel-camera").expect("the camera is saved");
        let older = DancerParams::new(Arc::new(SharedState::default()));
        older.deserialize_fields(&saved);
        assert_eq!(older.wheel_camera(), WheelCamera::default());
    }

    #[test]
    fn the_chord_colors_are_saved_with_the_project() {
        let params = DancerParams::new(Arc::new(SharedState::default()));
        let mut colors = ChordColors::default();
        colors.places[3] = [1, 2, 3];
        *params.chord_colors.write().unwrap() = colors.clone();
        let saved = params.serialize_fields();

        let reloaded = DancerParams::new(Arc::new(SharedState::default()));
        assert_eq!(reloaded.chord_colors(), ChordColors::default());
        reloaded.deserialize_fields(&saved);
        assert_eq!(reloaded.chord_colors(), colors);
    }
}
