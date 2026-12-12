use crate::desktop::DesktopSettings;
use crate::shared::{SharedState, DEFAULT_MOVE};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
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

    #[id = "background"]
    pub background: EnumParam<Background>,
    #[id = "pixel_art"]
    pub pixel_art: BoolParam,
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

            background: EnumParam::new("Background", Background::Dark).non_automatable(),
            pixel_art: BoolParam::new("Pixel art", false).non_automatable(),
        }
    }

    pub fn desktop_settings(&self) -> DesktopSettings {
        self.desktop
            .read()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    pub fn selected_dancer(&self) -> String {
        self.dancer
            .read()
            .map(|id| id.clone())
            .unwrap_or_else(|_| BUILTIN_DANCER.to_owned())
    }
}
