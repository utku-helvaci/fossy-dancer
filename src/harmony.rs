//! Music theory for dancing. Finds the key of the music and the chord that is playing, from the
//! MIDI notes the plugin receives or, when no notes come in, from its audio. The chord's scale
//! degree in the key (I to vii) then picks the dance move, so the dance follows the chord
//! progression: whenever the song comes back to a chord, the dancer comes back to its move.
//!
//! - Chords are recognized by matching the sounding pitch classes against chord templates
//!   (triads, suspended and seventh chords), favoring the bass note as the root and chords that
//!   belong to the key.
//! - The key comes from how long each pitch class sounded over the last half minute or so,
//!   correlated with the Krumhansl–Kessler key profiles.
//! - From audio, the pitch classes come from the energy at each note's frequency between C3
//!   and B6, measured with Goertzel filters on a downsampled copy of the signal.
//!
//! Everything that runs on the audio thread works on fixed-size data and never allocates;
//! [`Analyzer::prepare`] allocates the audio buffers up front.

use std::f32::consts::TAU;

/// Weight per pitch class, C = 0.
pub type Profile = [f32; 12];

const NOTE_NAMES_SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const NOTE_NAMES_FLAT: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Major,
    Minor,
    Diminished,
    Augmented,
    Suspended,
    Dominant7,
    Major7,
    Minor7,
}

impl Quality {
    const ALL: [Quality; 8] = [
        Quality::Major,
        Quality::Minor,
        Quality::Diminished,
        Quality::Augmented,
        Quality::Suspended,
        Quality::Dominant7,
        Quality::Major7,
        Quality::Minor7,
    ];

    /// The chord's notes, in semitones above its root.
    fn intervals(self) -> &'static [usize] {
        match self {
            Quality::Major => &[0, 4, 7],
            Quality::Minor => &[0, 3, 7],
            Quality::Diminished => &[0, 3, 6],
            Quality::Augmented => &[0, 4, 8],
            Quality::Suspended => &[0, 5, 7],
            Quality::Dominant7 => &[0, 4, 7, 10],
            Quality::Major7 => &[0, 4, 7, 11],
            Quality::Minor7 => &[0, 3, 7, 10],
        }
    }

    /// Written after the root in a chord name, like the "m7" in "Am7".
    pub fn suffix(self) -> &'static str {
        match self {
            Quality::Major => "",
            Quality::Minor => "m",
            Quality::Diminished => "dim",
            Quality::Augmented => "aug",
            Quality::Suspended => "sus4",
            Quality::Dominant7 => "7",
            Quality::Major7 => "maj7",
            Quality::Minor7 => "m7",
        }
    }

    /// Whether the chord has a minor third, which makes its roman numeral lower case.
    fn minor_third(self) -> bool {
        matches!(self, Quality::Minor | Quality::Diminished | Quality::Minor7)
    }

    /// How the chord sounds, for the dancer's face.
    pub fn mood(self) -> Mood {
        match self {
            Quality::Minor | Quality::Minor7 => Mood::Dark,
            Quality::Diminished | Quality::Augmented => Mood::Tense,
            _ => Mood::Bright,
        }
    }

    fn index(self) -> u64 {
        Quality::ALL.iter().position(|&quality| quality == self).unwrap_or(0) as u64
    }
}

/// The overall feel of the chord that is playing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mood {
    #[default]
    Neutral,
    Bright,
    Dark,
    Tense,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// Pitch class of the root, C = 0.
    pub root: u8,
    pub quality: Quality,
}

impl Chord {
    /// The chord's pitch classes, C = 0.
    pub fn tones(self) -> impl Iterator<Item = usize> {
        let root = usize::from(self.root);
        self.quality.intervals().iter().map(move |interval| (root + interval) % 12)
    }

    /// Like "G7" or "F#m", spelled with flats in flat keys.
    pub fn name(self, key: Option<Key>) -> String {
        let names = if key.is_some_and(Key::uses_flats) { NOTE_NAMES_FLAT } else { NOTE_NAMES_SHARP };
        format!("{}{}", names[usize::from(self.root)], self.quality.suffix())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// Pitch class of the tonic, C = 0.
    pub tonic: u8,
    pub minor: bool,
}

impl Key {
    /// The scale, as semitones above the tonic. Minor keys include the raised seventh of the
    /// harmonic minor scale, which their dominant chords use.
    fn scale(self) -> &'static [usize] {
        if self.minor {
            &[0, 2, 3, 5, 7, 8, 10, 11]
        } else {
            &[0, 2, 4, 5, 7, 9, 11]
        }
    }

    fn contains(self, pitch_class: usize) -> bool {
        self.scale().contains(&((pitch_class + 12 - usize::from(self.tonic)) % 12))
    }

    /// Whether its signature has flats (F major, D minor and the keys with more flats).
    fn uses_flats(self) -> bool {
        let major_tonic = if self.minor { (self.tonic + 3) % 12 } else { self.tonic };
        matches!(major_tonic, 1 | 3 | 5 | 6 | 8 | 10)
    }

    /// Like "C major" or "F# minor".
    pub fn name(self) -> String {
        let names = if self.uses_flats() { NOTE_NAMES_FLAT } else { NOTE_NAMES_SHARP };
        let mode = if self.minor { "minor" } else { "major" };
        format!("{} {mode}", names[usize::from(self.tonic)])
    }

    /// The scale step (1 to 7) a chord on `root` stands on. Chords on notes outside the scale
    /// count as the nearest step: in C major, B♭ is on step 7 and A♭ on step 6.
    pub fn degree(self, root: u8) -> u8 {
        const STEPS: [u8; 12] = [1, 2, 2, 3, 3, 4, 4, 5, 6, 6, 7, 7];
        STEPS[usize::from((root + 12 - self.tonic) % 12)]
    }

    /// The chord's roman numeral, like "V7", "ii", "vii°" or "♭VII".
    pub fn roman(self, chord: Chord) -> String {
        const NUMERALS: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
        let offset = usize::from((chord.root + 12 - self.tonic) % 12);
        // The step and accidental of each offset from the tonic.
        let (step, accidental) = if self.minor {
            [(1, ""), (2, "♭"), (2, ""), (3, ""), (3, "♯"), (4, ""), (4, "♯"), (5, ""), (6, ""), (6, "♯"), (7, ""), (7, "")]
                [offset]
        } else {
            [(1, ""), (2, "♭"), (2, ""), (3, "♭"), (3, ""), (4, ""), (4, "♯"), (5, ""), (6, "♭"), (6, ""), (7, "♭"), (7, "")]
                [offset]
        };
        let numeral = NUMERALS[step - 1];
        let numeral = if chord.quality.minor_third() { numeral.to_lowercase() } else { numeral.to_owned() };
        let suffix = match chord.quality {
            Quality::Diminished => "°",
            Quality::Augmented => "+",
            Quality::Suspended => "sus4",
            Quality::Dominant7 | Quality::Minor7 => "7",
            Quality::Major7 => "maj7",
            Quality::Major | Quality::Minor => "",
        };
        format!("{accidental}{numeral}{suffix}")
    }
}

/// Below this share of the strongest pitch class, a note does not count as sounding.
const PRESENT: f32 = 0.2;
/// Score lost for each chord note that does not sound.
const MISSING: f32 = 0.5;
/// Score lost per unit of weight on notes outside the chord.
const EXTRA: f32 = 0.6;
/// Score gained when the bass note is the root.
const BASS_ROOT: f32 = 0.4;
/// Score gained when every chord note belongs to the key.
const IN_KEY: f32 = 0.3;
/// The lowest score that still counts as a chord.
const MIN_SCORE: f32 = 1.2;

/// The chord that best explains `profile`, if any does. `bass` is the pitch class of the
/// lowest note, when known.
pub fn recognize(profile: &Profile, bass: Option<u8>, key: Option<Key>) -> Option<Chord> {
    let strongest = profile.iter().copied().fold(0.0f32, f32::max);
    if strongest <= 0.0 {
        return None;
    }
    let weights = profile.map(|weight| weight / strongest);
    if weights.iter().filter(|&&weight| weight >= PRESENT).count() < 2 {
        return None;
    }
    let total: f32 = weights.iter().sum();

    let mut best: Option<(f32, Chord)> = None;
    for quality in Quality::ALL {
        for root in 0..12u8 {
            let chord = Chord { root, quality };
            let mut inside = 0.0;
            let mut score = 0.0;
            let mut in_key = true;
            for tone in chord.tones() {
                inside += weights[tone];
                score += weights[tone];
                if weights[tone] < PRESENT {
                    score -= MISSING;
                }
                in_key &= key.is_some_and(|key| key.contains(tone));
            }
            score -= EXTRA * (total - inside);
            if bass == Some(root) {
                score += BASS_ROOT;
            }
            if in_key {
                score += IN_KEY;
            }
            if score >= MIN_SCORE && best.map_or(true, |(best, _)| score > best) {
                best = Some((score, chord));
            }
        }
    }
    best.map(|(_, chord)| chord)
}

/// Key profiles by Krumhansl and Kessler: how well each pitch class fits a major or minor key,
/// from the tonic up.
const MAJOR_PROFILE: Profile = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: Profile = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
/// How long notes keep counting towards the key, in seconds (they fade out exponentially).
const KEY_MEMORY: f32 = 30.0;
/// Seconds of music needed before the key is trusted over the first chord's guess.
const KEY_EVIDENCE: f32 = 3.0;
/// How much better another key has to fit before the key changes.
const KEY_MARGIN: f32 = 0.08;

/// Follows the key of the music.
#[derive(Debug, Clone, Default)]
pub struct KeyTracker {
    histogram: Profile,
    evidence: f32,
    key: Option<Key>,
    /// The key is only a guess from the first chord.
    guessed: bool,
}

impl KeyTracker {
    pub fn key(&self) -> Option<Key> {
        self.key
    }

    /// Adds `dt` seconds of music with the pitch classes of `profile`.
    pub fn add(&mut self, profile: &Profile, dt: f32) {
        let fade = (-dt / KEY_MEMORY).exp();
        let total: f32 = profile.iter().sum();
        for (weight, add) in self.histogram.iter_mut().zip(profile) {
            *weight = *weight * fade + add * dt;
        }
        self.evidence = self.evidence * fade + if total > 0.0 { dt } else { 0.0 };
    }

    /// Without enough music to go by, takes the tonic of the first chord for the key: songs
    /// tend to start at home.
    pub fn guess(&mut self, chord: Chord) {
        if self.key.is_none() {
            self.key = Some(Key {
                tonic: chord.root,
                minor: chord.quality.minor_third(),
            });
            self.guessed = true;
        }
    }

    /// Updates the key from the music so far.
    pub fn update(&mut self) {
        if self.evidence < KEY_EVIDENCE {
            return;
        }
        let fit = |key: Key| {
            let profile = if key.minor { &MINOR_PROFILE } else { &MAJOR_PROFILE };
            let rotated: Profile = std::array::from_fn(|pc| profile[(pc + 12 - usize::from(key.tonic)) % 12]);
            correlation(&self.histogram, &rotated)
        };
        let mut best: Option<(f32, Key)> = None;
        for minor in [false, true] {
            for tonic in 0..12 {
                let key = Key { tonic, minor };
                let score = fit(key);
                if best.map_or(true, |(best, _)| score > best) {
                    best = Some((score, key));
                }
            }
        }
        let Some((score, key)) = best else {
            return;
        };
        let switch = match self.key {
            Some(current) if !self.guessed => current != key && score > fit(current) + KEY_MARGIN,
            _ => true,
        };
        if switch {
            self.key = Some(key);
            self.guessed = false;
        }
    }
}

fn correlation(a: &Profile, b: &Profile) -> f32 {
    let mean = |values: &Profile| values.iter().sum::<f32>() / 12.0;
    let (mean_a, mean_b) = (mean(a), mean(b));
    let (mut both, mut only_a, mut only_b) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - mean_a, y - mean_b);
        both += x * y;
        only_a += x * x;
        only_b += y * y;
    }
    if only_a <= 0.0 || only_b <= 0.0 {
        0.0
    } else {
        both / (only_a * only_b).sqrt()
    }
}

/// After their note-off, notes fade out with this time constant in seconds, so short and
/// arpeggiated notes still count towards the chord.
const NOTE_FADE: f32 = 0.4;
/// Released notes count this much less than held ones.
const RELEASED_WEIGHT: f32 = 0.6;

/// The notes sounding on the MIDI input.
#[derive(Debug, Clone)]
struct MidiNotes {
    held: [f32; 128],
    fading: [f32; 128],
}

impl Default for MidiNotes {
    fn default() -> Self {
        Self {
            held: [0.0; 128],
            fading: [0.0; 128],
        }
    }
}

impl MidiNotes {
    fn note_on(&mut self, note: u8, velocity: f32) {
        if let Some(held) = self.held.get_mut(usize::from(note)) {
            // Soft notes still count.
            *held = 0.5 + 0.5 * velocity.clamp(0.0, 1.0);
        }
    }

    fn note_off(&mut self, note: u8) {
        let note = usize::from(note);
        if note < 128 {
            self.fading[note] = self.fading[note].max(self.held[note]);
            self.held[note] = 0.0;
        }
    }

    fn all_off(&mut self) {
        *self = Self::default();
    }

    fn advance(&mut self, dt: f32) {
        let fade = (-dt / NOTE_FADE).exp();
        for weight in &mut self.fading {
            *weight = if *weight * fade < 0.02 { 0.0 } else { *weight * fade };
        }
    }

    fn weight(&self, note: usize) -> f32 {
        self.held[note].max(RELEASED_WEIGHT * self.fading[note])
    }

    fn sounding(&self) -> bool {
        (0..128).any(|note| self.weight(note) > 0.0)
    }

    /// The pitch classes sounding (octave doublings count once), and the pitch class of the
    /// bass: the lowest held note, or without one the lowest note still fading out.
    fn profile(&self) -> (Profile, Option<u8>) {
        let mut profile = [0.0f32; 12];
        for note in 0..128 {
            profile[note % 12] = profile[note % 12].max(self.weight(note));
        }
        let bass = (0..128)
            .find(|&note| self.held[note] > 0.0)
            .or_else(|| (0..128).find(|&note| self.weight(note) >= 0.25))
            .map(|note| (note % 12) as u8);
        (profile, bass)
    }
}

/// The audio is analyzed at about this sample rate, which still holds the notes up to B6.
const ANALYSIS_RATE: f32 = 11_025.0;
/// Samples per analysis, about 0.19 s: long enough to tell neighboring notes apart from C3 up.
const WINDOW: usize = 2048;
/// Samples between analyses, about 0.09 s.
const HOP: usize = 1024;
/// The notes measured: C3 to B6. The spectrogram shows them too.
pub const LOWEST_NOTE: usize = 48;
pub const NOTES: usize = 48;
/// Quieter audio (RMS, full scale = 1) is not analyzed.
const SILENCE: f32 = 0.003;

/// A second-order low-pass filter.
#[derive(Debug, Clone, Copy, Default)]
struct LowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl LowPass {
    /// Butterworth response with its cutoff at `cutoff` Hz.
    fn new(cutoff: f32, sample_rate: f32) -> Self {
        let omega = TAU * cutoff / sample_rate;
        let alpha = omega.sin() / std::f32::consts::SQRT_2;
        let cos = omega.cos();
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.b0 * input + self.z1;
        self.z1 = self.b1 * input - self.a1 * output + self.z2;
        self.z2 = self.b2 * input - self.a2 * output;
        output
    }
}

/// Pitch classes from audio.
#[derive(Debug, Clone)]
struct AudioChroma {
    decimation: usize,
    counter: usize,
    filters: [LowPass; 2],
    ring: Vec<f32>,
    write: usize,
    since_analysis: usize,
    window: Vec<f32>,
    scratch: Vec<f32>,
    /// `2 cos ω` for each note, for the Goertzel filters.
    coefficients: [f32; NOTES],
    /// How loud each note was in the latest analysis, as the amplitude of a sine (1 is full
    /// scale).
    levels: [f32; NOTES],
    /// The latest pitch classes, or `None` while it is quiet.
    profile: Option<Profile>,
}

impl AudioChroma {
    fn new(sample_rate: f32) -> Self {
        let decimation = (sample_rate / ANALYSIS_RATE).round().max(1.0) as usize;
        let rate = sample_rate / decimation as f32;
        let cutoff = (0.4 * rate).min(4_500.0);
        Self {
            decimation,
            counter: 0,
            filters: [LowPass::new(cutoff, sample_rate); 2],
            ring: vec![0.0; WINDOW],
            write: 0,
            since_analysis: 0,
            window: (0..WINDOW)
                .map(|i| 0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos())
                .collect(),
            scratch: vec![0.0; WINDOW],
            coefficients: std::array::from_fn(|i| {
                let frequency = 440.0 * 2f32.powf((LOWEST_NOTE + i) as f32 / 12.0 - 69.0 / 12.0);
                2.0 * (TAU * frequency / rate).cos()
            }),
            levels: [0.0; NOTES],
            profile: None,
        }
    }

    /// Forgets what was heard, while no audio comes in.
    fn quiet(&mut self) {
        self.levels = [0.0; NOTES];
        self.profile = None;
    }

    fn push(&mut self, sample: f32) {
        let [first, second] = &mut self.filters;
        let filtered = second.process(first.process(sample));
        self.counter += 1;
        if self.counter < self.decimation {
            return;
        }
        self.counter = 0;
        self.ring[self.write] = filtered;
        self.write = (self.write + 1) % WINDOW;
        self.since_analysis += 1;
        if self.since_analysis >= HOP {
            self.since_analysis = 0;
            self.analyze();
        }
    }

    fn analyze(&mut self) {
        let mut power = 0.0;
        for (i, (sample, window)) in self.scratch.iter_mut().zip(&self.window).enumerate() {
            let value = self.ring[(self.write + i) % WINDOW];
            power += value * value;
            *sample = value * window;
        }

        let mut chroma = [0.0f32; 12];
        for (note, coefficient) in self.coefficients.iter().enumerate() {
            let (mut previous, mut before) = (0.0f32, 0.0f32);
            for &sample in &self.scratch {
                let current = sample + coefficient * previous - before;
                before = previous;
                previous = current;
            }
            let magnitude = (previous * previous + before * before - coefficient * previous * before).max(0.0).sqrt();
            // A Hann-windowed sine of amplitude 1 measures a quarter of the window.
            self.levels[note] = magnitude * 4.0 / WINDOW as f32;
            chroma[(LOWEST_NOTE + note) % 12] += magnitude;
        }
        if (power / WINDOW as f32).sqrt() < SILENCE {
            self.profile = None;
            return;
        }
        // Drums and noise lift every pitch class alike: keep what stands out, and sharpen it.
        let mean = chroma.iter().sum::<f32>() / 12.0;
        let chroma = chroma.map(|value| (value - mean).max(0.0));
        let strongest = chroma.iter().copied().fold(0.0f32, f32::max);
        self.profile = (strongest > 0.0).then(|| chroma.map(|value| (value / strongest).powi(2)));
    }
}

/// Where the harmony comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Midi,
    Audio,
}

/// What the analyzer hears.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    pub key: Option<Key>,
    pub chord: Option<Chord>,
    pub source: Option<Source>,
}

impl Reading {
    /// The chord's scale degree in the key, 1 to 7.
    pub fn degree(&self) -> Option<u8> {
        Some(self.key?.degree(self.chord?.root))
    }

    /// Packs the reading into one number, for an atomic.
    pub fn pack(&self) -> u64 {
        let mut packed = 0;
        if let Some(chord) = self.chord {
            packed |= 1 | u64::from(chord.root) << 1 | chord.quality.index() << 5;
        }
        if let Some(key) = self.key {
            packed |= 1 << 9 | u64::from(key.tonic) << 10 | u64::from(key.minor) << 14;
        }
        packed |= match self.source {
            None => 0,
            Some(Source::Midi) => 1,
            Some(Source::Audio) => 2,
        } << 15;
        packed
    }

    pub fn unpack(packed: u64) -> Self {
        let chord = (packed & 1 != 0).then(|| Chord {
            root: ((packed >> 1) & 15) as u8 % 12,
            quality: Quality::ALL[((packed >> 5) & 15) as usize % Quality::ALL.len()],
        });
        let key = (packed & 1 << 9 != 0).then_some(Key {
            tonic: ((packed >> 10) & 15) as u8 % 12,
            minor: packed & 1 << 14 != 0,
        });
        let source = match (packed >> 15) & 3 {
            1 => Some(Source::Midi),
            2 => Some(Source::Audio),
            _ => None,
        };
        Self { key, chord, source }
    }

    /// Like "C major · G7 (V7)".
    pub fn describe(&self) -> Option<String> {
        let key = self.key?;
        Some(match self.chord {
            Some(chord) => format!("{} · {} ({})", key.name(), chord.name(Some(key)), key.roman(chord)),
            None => key.name(),
        })
    }
}

/// MIDI notes count as the source for this long after the last one, in seconds.
const MIDI_TIMEOUT: f32 = 4.0;
/// A new chord has to last this long before the dancer follows it, in seconds.
const MIDI_SETTLE: f32 = 0.1;
const AUDIO_SETTLE: f32 = 0.3;

/// Follows the harmony of the music. Lives on the audio thread.
#[derive(Debug, Clone, Default)]
pub struct Analyzer {
    midi: MidiNotes,
    audio: Option<AudioChroma>,
    key: KeyTracker,
    chord: Option<Chord>,
    candidate: Option<Chord>,
    candidate_age: f32,
    since_note: f32,
    source: Option<Source>,
}

impl Analyzer {
    /// Allocates what the audio analysis needs. Call it before processing, off the audio thread.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.audio = Some(AudioChroma::new(sample_rate));
        self.since_note = MIDI_TIMEOUT;
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.midi.note_on(note, velocity);
        self.since_note = 0.0;
    }

    pub fn note_off(&mut self, note: u8) {
        self.midi.note_off(note);
    }

    pub fn all_notes_off(&mut self) {
        self.midi.all_off();
    }

    /// How loud each note from C3 to B6 was in the latest analysis of the audio, as the
    /// amplitude of a sine (1 is full scale).
    pub fn levels(&self) -> [f32; NOTES] {
        self.audio.as_ref().map_or([0.0; NOTES], |audio| audio.levels)
    }

    /// The MIDI notes from C3 to B6 that sound, one bit each from C3 up.
    pub fn midi_notes(&self) -> u64 {
        (0..NOTES)
            .filter(|&note| self.midi.weight(LOWEST_NOTE + note) > 0.0)
            .fold(0, |bits, note| bits | 1 << note)
    }

    /// Lets MIDI notes fade while the analysis is off, so they do not hang on.
    pub fn idle(&mut self, dt: f32) {
        self.midi.advance(dt);
        self.since_note += dt;
    }

    /// Analyzes one block of audio, `dt` seconds long, together with the notes received
    /// during it. Real-time safe.
    pub fn process<C: AsRef<[f32]>>(&mut self, channels: &[C], dt: f32) -> Reading {
        self.since_note += dt;
        let midi = self.midi.sounding() || self.since_note < MIDI_TIMEOUT;

        // The audio always goes through the note filters, for the spectrogram. Its pitch
        // classes count when no notes come in.
        if let Some(audio) = &mut self.audio {
            if channels.is_empty() {
                audio.quiet();
            }
            let samples = channels.first().map_or(0, |channel| channel.as_ref().len());
            let scale = 1.0 / channels.len().max(1) as f32;
            for i in 0..samples {
                let sum: f32 = channels.iter().map(|channel| channel.as_ref()[i]).sum();
                audio.push(sum * scale);
            }
        }
        let audio_profile = self.audio.as_ref().and_then(|audio| audio.profile);
        let (profile, bass, settle) = if midi {
            let (profile, bass) = self.midi.profile();
            self.source = Some(Source::Midi);
            (Some(profile), bass, MIDI_SETTLE)
        } else if audio_profile.is_some() {
            self.source = Some(Source::Audio);
            (audio_profile, None, AUDIO_SETTLE)
        } else {
            (None, None, AUDIO_SETTLE)
        };
        self.midi.advance(dt);

        if let Some(profile) = profile {
            self.key.add(&profile, dt);
            self.key.update();
            // Without a chord, the last one holds: melodies and pauses do not reset the dance.
            if let Some(chord) = recognize(&profile, bass, self.key.key()) {
                if self.candidate == Some(chord) {
                    self.candidate_age += dt;
                } else {
                    self.candidate = Some(chord);
                    self.candidate_age = 0.0;
                }
                if self.candidate_age >= settle && self.chord != Some(chord) {
                    self.chord = Some(chord);
                    self.key.guess(chord);
                }
            }
        }

        Reading {
            key: self.key.key(),
            chord: self.chord,
            source: self.source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(notes: &[usize]) -> Profile {
        let mut profile = [0.0; 12];
        for &note in notes {
            profile[note % 12] += 1.0;
        }
        profile
    }

    fn chord(root: u8, quality: Quality) -> Option<Chord> {
        Some(Chord { root, quality })
    }

    const C: usize = 0;
    const E: usize = 4;
    const G: usize = 7;
    const A: usize = 9;
    const B: usize = 11;
    const D: usize = 2;
    const F: usize = 5;

    #[test]
    fn recognizes_chords() {
        let c_major = Some(Key { tonic: 0, minor: false });
        assert_eq!(recognize(&profile(&[C, E, G]), None, None), chord(0, Quality::Major));
        assert_eq!(recognize(&profile(&[A, C, E]), None, None), chord(9, Quality::Minor));
        assert_eq!(recognize(&profile(&[G, B, D, F]), None, None), chord(7, Quality::Dominant7));
        assert_eq!(recognize(&profile(&[B, D, F]), None, None), chord(11, Quality::Diminished));
        assert_eq!(recognize(&profile(&[C, E, G, B]), None, None), chord(0, Quality::Major7));
        assert_eq!(recognize(&profile(&[A, C, E, G]), None, None), chord(9, Quality::Minor7));
        assert_eq!(recognize(&profile(&[C, F, G]), None, None), chord(0, Quality::Suspended));
        // Inversions keep their root.
        assert_eq!(recognize(&profile(&[E, G, C]), Some(4), c_major), chord(0, Quality::Major));
        // Two notes: the bass and the key decide.
        assert_eq!(recognize(&profile(&[C, E]), Some(0), c_major), chord(0, Quality::Major));
        assert_eq!(recognize(&profile(&[A, E]), Some(9), c_major), chord(9, Quality::Minor));
        // One note is no chord.
        assert_eq!(recognize(&profile(&[C]), None, None), None);
        assert_eq!(recognize(&[0.0; 12], None, None), None);
    }

    #[test]
    fn names_chords_and_degrees() {
        let c_major = Key { tonic: 0, minor: false };
        let a_minor = Key { tonic: 9, minor: true };
        let f_major = Key { tonic: 5, minor: false };
        let g7 = Chord { root: 7, quality: Quality::Dominant7 };
        assert_eq!(c_major.roman(g7), "V7");
        assert_eq!(c_major.degree(7), 5);
        assert_eq!(c_major.roman(Chord { root: 11, quality: Quality::Diminished }), "vii°");
        assert_eq!(c_major.roman(Chord { root: 10, quality: Quality::Major }), "♭VII");
        assert_eq!(c_major.degree(10), 7);
        assert_eq!(a_minor.roman(Chord { root: 4, quality: Quality::Major }), "V");
        assert_eq!(a_minor.roman(Chord { root: 0, quality: Quality::Major }), "III");
        assert_eq!(a_minor.degree(9), 1);
        assert_eq!(Chord { root: 10, quality: Quality::Major }.name(Some(f_major)), "Bb");
        assert_eq!(Chord { root: 6, quality: Quality::Minor }.name(Some(c_major)), "F#m");
        assert_eq!(Key { tonic: 2, minor: true }.name(), "D minor");
    }

    #[test]
    fn readings_survive_packing() {
        for reading in [
            Reading::default(),
            Reading {
                key: Some(Key { tonic: 11, minor: true }),
                chord: Some(Chord { root: 6, quality: Quality::Minor7 }),
                source: Some(Source::Audio),
            },
            Reading {
                key: None,
                chord: Some(Chord { root: 0, quality: Quality::Major }),
                source: Some(Source::Midi),
            },
        ] {
            assert_eq!(Reading::unpack(reading.pack()), reading);
        }
    }

    /// Plays `chords` (MIDI notes) for `seconds` each in blocks of 10 ms and returns the chords
    /// and degrees the analyzer followed.
    fn play_midi(analyzer: &mut Analyzer, chords: &[&[u8]], seconds: f32) -> Vec<(Option<String>, Option<u8>)> {
        let silence: [&[f32]; 1] = [&[0.0; 441]];
        let mut followed = Vec::new();
        for notes in chords {
            for &note in *notes {
                analyzer.note_on(note, 0.8);
            }
            let mut reading = Reading::default();
            for _ in 0..(seconds / 0.01) as usize {
                reading = analyzer.process(&silence, 0.01);
            }
            for &note in *notes {
                analyzer.note_off(note);
            }
            followed.push((reading.chord.map(|chord| chord.name(reading.key)), reading.degree()));
        }
        followed
    }

    #[test]
    fn follows_a_progression_from_midi() {
        let mut analyzer = Analyzer::default();
        analyzer.prepare(44_100.0);
        // I–V–vi–IV in C major, twice.
        let progression: [&[u8]; 4] = [&[48, 64, 67, 72], &[43, 62, 67, 71], &[45, 64, 69, 72], &[41, 65, 69, 72]];
        let mut played = progression.to_vec();
        played.extend(progression);
        let followed = play_midi(&mut analyzer, &played, 1.0);
        let names: Vec<_> = followed.iter().map(|(name, _)| name.as_deref()).collect();
        assert_eq!(names, [Some("C"), Some("G"), Some("Am"), Some("F"), Some("C"), Some("G"), Some("Am"), Some("F")]);
        let degrees: Vec<_> = followed.iter().map(|(_, degree)| *degree).collect();
        assert_eq!(degrees[4..], [Some(1), Some(5), Some(6), Some(4)]);
        assert_eq!(analyzer.key.key(), Some(Key { tonic: 0, minor: false }));
    }

    #[test]
    fn hears_chords_in_audio() {
        let sample_rate = 44_100.0;
        let mut analyzer = Analyzer::default();
        analyzer.prepare(sample_rate);
        // Sawtooth-ish tones (with overtones) for A minor, then F major, in two octaves.
        let mut time = 0.0f32;
        let mut play = |analyzer: &mut Analyzer, notes: &[u8]| {
            let mut reading = Reading::default();
            let mut block = [0.0f32; 512];
            for _ in 0..(1.5 * sample_rate / 512.0) as usize {
                for sample in &mut block {
                    *sample = notes
                        .iter()
                        .map(|&note| {
                            let frequency = 440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0);
                            (1..=4)
                                .map(|harmonic| (TAU * frequency * harmonic as f32 * time).sin() / harmonic as f32)
                                .sum::<f32>()
                        })
                        .sum::<f32>()
                        * 0.05;
                    time += 1.0 / sample_rate;
                }
                reading = analyzer.process(&[&block[..]], 512.0 / sample_rate);
            }
            reading
        };
        let reading = play(&mut analyzer, &[57, 60, 64, 69, 72, 76]);
        assert_eq!(reading.source, Some(Source::Audio));
        assert_eq!(reading.chord, chord(9, Quality::Minor));
        let reading = play(&mut analyzer, &[53, 57, 60, 65, 69, 72]);
        assert_eq!(reading.chord, chord(5, Quality::Major));
    }

    #[test]
    fn measures_each_note_and_forgets_the_audio_when_it_stops() {
        let sample_rate = 44_100.0;
        let mut analyzer = Analyzer::default();
        analyzer.prepare(sample_rate);
        // A4 (440 Hz) at half scale for a second.
        let mut block = [0.0f32; 512];
        let mut time = 0.0f32;
        let mut reading = Reading::default();
        for _ in 0..(sample_rate / 512.0) as usize {
            for sample in &mut block {
                *sample = 0.5 * (TAU * 440.0 * time).sin();
                time += 1.0 / sample_rate;
            }
            reading = analyzer.process(&[&block[..]], 512.0 / sample_rate);
        }
        let levels = analyzer.levels();
        let a4 = 69 - LOWEST_NOTE;
        assert!((levels[a4] - 0.5).abs() < 0.1, "{}", levels[a4]);
        assert!(levels.iter().enumerate().all(|(note, &level)| note == a4 || level < 0.6 * levels[a4]));
        assert_eq!(reading.source, Some(Source::Audio));

        // No audio channels: what was heard is gone, and holds no chord.
        analyzer.process::<&[f32]>(&[], 0.01);
        assert!(analyzer.levels().iter().all(|&level| level == 0.0));
        assert!(analyzer.audio.as_ref().unwrap().profile.is_none());

        // MIDI notes from C3 up, one bit each; notes outside are left out.
        analyzer.note_on(48, 1.0);
        analyzer.note_on(64, 1.0);
        analyzer.note_on(100, 1.0);
        assert_eq!(analyzer.midi_notes(), 1 | 1 << 16);
    }

    #[test]
    fn released_notes_fade_out() {
        let mut notes = MidiNotes::default();
        notes.note_on(60, 1.0);
        notes.note_off(60);
        assert!(notes.sounding());
        for _ in 0..300 {
            notes.advance(0.01);
        }
        assert!(!notes.sounding());
    }
}
