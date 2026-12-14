//! Lock-free state shared between the audio thread and the editor.

use crate::harmony::{Reading, NOTES};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// Tempo used until (or unless) the host reports one.
pub const DEFAULT_TEMPO: f64 = 120.0;

/// The move shown until the Move parameter, a note or the harmony picks another: the second,
/// because the first is the waiting animation of the built-in and 3D dancers.
pub const DEFAULT_MOVE: usize = 1;

/// Where the beat the dancer follows comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeatSource {
    /// The transport is stopped and no steady beat is heard.
    None,
    /// The host's transport, while it plays.
    Host,
    /// The beat heard in the audio.
    Heard,
}

/// The host transport as the audio thread last saw it.
#[derive(Debug, Clone, Copy)]
pub struct TransportSnapshot {
    /// Song position in quarter notes at the start of the last processed block.
    pub beat: f64,
    pub tempo: f64,
    pub playing: bool,
    /// Time since that block was processed, or `None` if nothing has been processed yet.
    pub age: Option<Duration>,
    /// Whether a note is held down.
    pub notes_held: bool,
    /// Time since a note last started or ended, or `None` if none has yet.
    pub note_age: Option<Duration>,
}

pub struct SharedState {
    epoch: Instant,
    beat: AtomicU64,
    tempo: AtomicU64,
    playing: AtomicBool,
    /// Nanoseconds between `epoch` and the last publish, plus one. Zero means never published.
    stamp: AtomicU64,
    /// The notes held down, one bit per note number.
    held_notes: [AtomicU64; 2],
    /// Like `stamp`, for the last note that started or ended.
    note_stamp: AtomicU64,
    /// A [`BeatSource`], as its index.
    beat_source: AtomicU8,

    /// The dance move to show (zero-based, wrapped by the number of moves the dancer has). Set by
    /// the Move parameter, by the editor, and by incoming MIDI notes, whichever came last.
    pub active_move: AtomicUsize,
    /// Number of MIDI events received so far. The editor watches it for an activity light.
    pub midi_events: AtomicU32,
    /// MIDI events received on each channel so far, for the channel lights.
    pub channel_events: [AtomicU32; 16],
    /// Whether the dancer listens to the channel of the last MIDI event.
    pub last_event_heard: AtomicBool,
    /// Channel of the last note-on, numbered from 0.
    pub last_note_channel: AtomicU8,
    /// Note number of the last note-on, or -1.
    pub last_note: AtomicI32,
    /// Move names of the selected dancer, used to label the Move parameter for the host. Never
    /// touched by the audio thread.
    pub move_names: RwLock<Vec<String>>,
    /// The move for each scale degree, I to vii, when moves follow the harmony.
    harmony_moves: [AtomicUsize; 7],
    /// What the harmony analysis hears, as a packed [`crate::harmony::Reading`].
    harmony: AtomicU64,
    /// The notes heard over time, for the spectrogram.
    pub spectrum: Spectrum,
    /// Set while the desktop dancer shows spotlights, which need the harmony analysis.
    pub desktop_lights: AtomicBool,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            beat: AtomicU64::new(0.0f64.to_bits()),
            tempo: AtomicU64::new(DEFAULT_TEMPO.to_bits()),
            playing: AtomicBool::new(false),
            stamp: AtomicU64::new(0),
            held_notes: [AtomicU64::new(0), AtomicU64::new(0)],
            note_stamp: AtomicU64::new(0),
            beat_source: AtomicU8::new(0),
            active_move: AtomicUsize::new(DEFAULT_MOVE),
            midi_events: AtomicU32::new(0),
            channel_events: std::array::from_fn(|_| AtomicU32::new(0)),
            last_event_heard: AtomicBool::new(true),
            last_note_channel: AtomicU8::new(0),
            last_note: AtomicI32::new(-1),
            move_names: RwLock::new(Vec::new()),
            harmony_moves: std::array::from_fn(|_| AtomicUsize::new(0)),
            harmony: AtomicU64::new(0),
            spectrum: Spectrum::default(),
            desktop_lights: AtomicBool::new(false),
        }
    }
}

impl SharedState {
    /// Called from the audio thread once per block. Real-time safe.
    pub fn publish(&self, beat: f64, tempo: f64, playing: bool) {
        self.beat.store(beat.to_bits(), Ordering::Relaxed);
        self.tempo.store(tempo.to_bits(), Ordering::Relaxed);
        self.playing.store(playing, Ordering::Relaxed);
        self.stamp.store(self.now(), Ordering::Release);
    }

    /// Called from the audio thread once per block. Real-time safe.
    pub fn set_beat_source(&self, source: BeatSource) {
        let index = match source {
            BeatSource::None => 0,
            BeatSource::Host => 1,
            BeatSource::Heard => 2,
        };
        self.beat_source.store(index, Ordering::Relaxed);
    }

    pub fn beat_source(&self) -> BeatSource {
        match self.beat_source.load(Ordering::Relaxed) {
            1 => BeatSource::Host,
            2 => BeatSource::Heard,
            _ => BeatSource::None,
        }
    }

    /// Called from the audio thread when a note starts (`down`) or ends. Real-time safe.
    pub fn note(&self, note: u8, down: bool) {
        let bits = &self.held_notes[usize::from(note / 64) % 2];
        let bit = 1u64 << (note % 64);
        if down {
            bits.fetch_or(bit, Ordering::Relaxed);
        } else {
            bits.fetch_and(!bit, Ordering::Relaxed);
        }
        self.note_stamp.store(self.now(), Ordering::Relaxed);
    }

    /// Called from the audio thread when all notes stop at once. Real-time safe.
    pub fn all_notes_off(&self) {
        for bits in &self.held_notes {
            bits.store(0, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> TransportSnapshot {
        let since = |stamp: u64| {
            (stamp != 0).then(|| {
                self.epoch
                    .elapsed()
                    .saturating_sub(Duration::from_nanos(stamp - 1))
            })
        };

        TransportSnapshot {
            beat: f64::from_bits(self.beat.load(Ordering::Relaxed)),
            tempo: f64::from_bits(self.tempo.load(Ordering::Relaxed)),
            playing: self.playing.load(Ordering::Relaxed),
            age: since(self.stamp.load(Ordering::Acquire)),
            notes_held: self.held_notes.iter().any(|bits| bits.load(Ordering::Relaxed) != 0),
            note_age: since(self.note_stamp.load(Ordering::Relaxed)),
        }
    }

    /// Nanoseconds since `epoch`, plus one, so that zero can mean "never".
    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(u64::MAX - 1) + 1
    }

    pub fn set_move_names(&self, names: Vec<String>) {
        for (slot, index) in self.harmony_moves.iter().zip(crate::dancer::harmony_moves(&names)) {
            slot.store(index, Ordering::Relaxed);
        }
        if let Ok(mut current) = self.move_names.write() {
            *current = names;
        }
    }

    /// The move for scale degree `degree` (1 to 7) when moves follow the harmony.
    pub fn harmony_move(&self, degree: u8) -> usize {
        let index = usize::from(degree.clamp(1, 7)) - 1;
        self.harmony_moves[index].load(Ordering::Relaxed)
    }

    /// Called from the audio thread. Real-time safe.
    pub fn set_harmony(&self, reading: Reading) {
        self.harmony.store(reading.pack(), Ordering::Relaxed);
    }

    pub fn harmony(&self) -> Reading {
        Reading::unpack(self.harmony.load(Ordering::Relaxed))
    }
}

/// Columns of the spectrogram kept: about 25 seconds.
pub const SPECTRUM_COLUMNS: usize = 256;
/// Seconds between columns.
pub const COLUMN_SECONDS: f32 = 0.1;
/// The quietest level shown, in decibels below full scale.
const SPECTRUM_FLOOR_DB: f32 = 54.0;

/// One moment of the spectrogram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    /// How loud each note from C3 to B6 was, from 0 (silent) to 255 (full scale).
    pub levels: [u8; NOTES],
    /// The MIDI notes from C3 to B6 that sounded, one bit each from C3 up.
    pub notes: u64,
    pub reading: Reading,
}

/// The notes heard over time: written by the audio thread, a column at a time, and read by the
/// editor. Lock-free; a column read while it is being written may mix old and new values.
pub struct Spectrum {
    levels: Box<[AtomicU8]>,
    notes: Box<[AtomicU64]>,
    readings: Box<[AtomicU64]>,
    /// Columns written so far.
    written: AtomicU64,
}

impl Default for Spectrum {
    fn default() -> Self {
        Self {
            levels: (0..SPECTRUM_COLUMNS * NOTES).map(|_| AtomicU8::new(0)).collect(),
            notes: (0..SPECTRUM_COLUMNS).map(|_| AtomicU64::new(0)).collect(),
            readings: (0..SPECTRUM_COLUMNS).map(|_| AtomicU64::new(0)).collect(),
            written: AtomicU64::new(0),
        }
    }
}

impl Spectrum {
    /// Adds a column: each note's amplitude (1 is full scale), the MIDI notes that sound, and
    /// the harmony. Real-time safe.
    pub fn push(&self, levels: &[f32; NOTES], notes: u64, reading: Reading) {
        let written = self.written.load(Ordering::Relaxed);
        let column = (written % SPECTRUM_COLUMNS as u64) as usize;
        for (slot, &level) in self.levels[column * NOTES..(column + 1) * NOTES].iter().zip(levels) {
            let decibels = 20.0 * level.max(1e-6).log10();
            let scaled = ((decibels + SPECTRUM_FLOOR_DB) / SPECTRUM_FLOOR_DB).clamp(0.0, 1.0);
            slot.store((scaled * 255.0).round() as u8, Ordering::Relaxed);
        }
        self.notes[column].store(notes, Ordering::Relaxed);
        self.readings[column].store(reading.pack(), Ordering::Relaxed);
        self.written.store(written + 1, Ordering::Release);
    }

    /// Columns written so far.
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// The latest columns, oldest first, into `columns`.
    pub fn read(&self, columns: &mut Vec<Column>) {
        columns.clear();
        let written = self.written();
        let count = written.min(SPECTRUM_COLUMNS as u64);
        for age in (0..count).rev() {
            let column = ((written - 1 - age) % SPECTRUM_COLUMNS as u64) as usize;
            let mut levels = [0u8; NOTES];
            for (level, slot) in levels.iter_mut().zip(&self.levels[column * NOTES..(column + 1) * NOTES]) {
                *level = slot.load(Ordering::Relaxed);
            }
            columns.push(Column {
                levels,
                notes: self.notes[column].load(Ordering::Relaxed),
                reading: Reading::unpack(self.readings[column].load(Ordering::Relaxed)),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmony::{Chord, Quality};

    #[test]
    fn the_spectrogram_keeps_its_latest_columns() {
        let spectrum = Spectrum::default();
        let mut columns = Vec::new();
        spectrum.read(&mut columns);
        assert!(columns.is_empty());

        let mut levels = [0.0f32; NOTES];
        levels[0] = 1.0;
        levels[1] = 0.001;
        let reading = Reading {
            key: None,
            chord: Some(Chord { root: 7, quality: Quality::Major }),
            source: None,
        };
        for index in 0..SPECTRUM_COLUMNS + 10 {
            spectrum.push(&levels, index as u64, reading);
        }
        spectrum.read(&mut columns);
        assert_eq!(columns.len(), SPECTRUM_COLUMNS);
        // Oldest first: the first ten columns have been written over.
        assert_eq!(columns[0].notes, 10);
        assert_eq!(columns.last().unwrap().notes, (SPECTRUM_COLUMNS + 9) as u64);
        assert_eq!(columns[0].reading, reading);
        // Full scale is loudest, -60 dB below the floor, and silence nothing.
        assert_eq!(columns[0].levels[0], 255);
        assert_eq!(columns[0].levels[1], 0);
        let quiet = [0.1f32; NOTES];
        spectrum.push(&quiet, 0, reading);
        spectrum.read(&mut columns);
        let expected = ((SPECTRUM_FLOOR_DB - 20.0) / SPECTRUM_FLOOR_DB * 255.0).round() as u8;
        assert_eq!(columns.last().unwrap().levels[0], expected);
        assert_eq!(columns[0].levels[2], 0);
    }
}
