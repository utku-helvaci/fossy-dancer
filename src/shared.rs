//! Lock-free state shared between the audio thread and the editor.

use crate::harmony::Reading;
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
