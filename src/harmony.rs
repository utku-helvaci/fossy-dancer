//! Music theory for dancing. Finds the key of the music and the chord that is playing, from the
//! MIDI notes the plugin receives or, when no notes come in, from its audio. The chord's scale
//! degree in the key (I to vii) then picks the dance move, so the dance follows the chord
//! progression: whenever the song comes back to a chord, the dancer comes back to its move.
//!
//! - Chords are recognized by matching the sounding pitch classes against chord templates
//!   (triads, suspended and seventh chords), favoring the bass note as the root and chords that
//!   belong to the key. A new chord has to gather evidence before it takes over, so the moment
//!   between two chords and passing notes do not count as chords.
//! - The key comes from how long each pitch class sounded over the last half minute or so,
//!   correlated with the Krumhansl–Kessler key profiles.
//! - From audio, the pitch classes come from the energy at each note's frequency between C3
//!   and B6, measured with Goertzel filters on a downsampled copy of the signal.
//!
//! Everything that runs on the audio thread works on fixed-size data and never allocates;
//! [`Analyzer::prepare`] allocates the audio buffers up front.

use crate::language::tr;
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
        let tonic = names[usize::from(self.tonic)];
        if self.minor {
            tr!("{tonic} minor", tonic)
        } else {
            tr!("{tonic} major", tonic)
        }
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
/// The number of chords told apart: every quality on every root.
const CHORDS: usize = Quality::ALL.len() * 12;
/// How much worse than a plain major or minor triad the other chords are rated, in the order of
/// [`Quality::ALL`], so that a stray note does not turn a triad into something fancier: for MIDI
/// notes, and for audio, where melodies and overtones blur the picture.
const MIDI_RARITY: Rarity = [0.0, 0.0, 0.03, 0.08, 0.05, 0.03, 0.03, 0.03];
const AUDIO_RARITY: Rarity = [0.0, 0.0, 0.05, 0.15, 0.1, 0.02, 0.09, 0.06];
type Rarity = [f32; Quality::ALL.len()];
/// How much better a chord is rated when the bass plays its root, and when all of its notes
/// belong to the key.
const BASS_ROOT: f32 = 0.06;
const IN_KEY: f32 = 0.03;
/// The rating a first chord has to beat, and the lowest that still counts as a chord.
const FIRST_FIT: f32 = 0.5;

/// How well every chord explains some music, by [`chord_at`] index: 1 for exactly its notes and
/// no others.
type Fits = [f32; CHORDS];

fn chord_at(index: usize) -> Chord {
    Chord {
        root: (index % 12) as u8,
        quality: Quality::ALL[index / 12],
    }
}

/// How well each chord explains `profile`: the cosine of the angle between the two. `bass` says
/// how strongly the bass plays each pitch class, from 0 to 1.
fn fits(profile: &Profile, bass: &Profile, key: Option<Key>, rarity: &Rarity) -> Fits {
    let length = profile.iter().map(|weight| weight * weight).sum::<f32>().sqrt();
    if length <= 0.0 {
        return [0.0; CHORDS];
    }
    std::array::from_fn(|index| {
        let chord = chord_at(index);
        let (mut inside, mut notes, mut in_key) = (0.0, 0.0f32, true);
        for tone in chord.tones() {
            inside += profile[tone];
            notes += 1.0;
            in_key &= key.is_some_and(|key| key.contains(tone));
        }
        let mut fit = inside / (length * notes.sqrt()) - rarity[index / 12];
        fit += BASS_ROOT * bass[usize::from(chord.root)];
        if in_key {
            fit += IN_KEY;
        }
        fit
    })
}

/// A bass playing only `pitch_class`, if any.
fn bass_on(pitch_class: Option<u8>) -> Profile {
    let mut bass = [0.0; 12];
    if let Some(pitch_class) = pitch_class {
        bass[usize::from(pitch_class % 12)] = 1.0;
    }
    bass
}

/// How many pitch classes sound.
fn sounding(profile: &Profile) -> usize {
    let strongest = profile.iter().copied().fold(0.0f32, f32::max);
    profile.iter().filter(|&&weight| weight > 0.0 && weight >= PRESENT * strongest).count()
}

/// The chord that best explains `profile`, if any does.
#[cfg(test)]
fn recognize(profile: &Profile, bass: Option<u8>, key: Option<Key>) -> Option<Chord> {
    if sounding(profile) < 2 {
        return None;
    }
    let fits = fits(profile, &bass_on(bass), key, &MIDI_RARITY);
    let best = (0..CHORDS).max_by(|&a, &b| fits[a].total_cmp(&fits[b]))?;
    (fits[best] >= 0.7).then(|| chord_at(best))
}

/// Evidence wears off with this time constant, in seconds.
const EVIDENCE_FADE: f32 = 1.0;
/// Chords that explain the music only this much better than the current one gather no evidence.
const EVIDENCE_MARGIN: f32 = 0.03;

/// Decides when the chord has changed. Each chord gathers evidence for as long as it explains
/// the music better than the current one does, and faster the more it does so; the first with
/// enough takes over. A clear change shows at once, while passing notes and the moment between
/// two chords, when notes of both sound, do not make a chord of their own.
#[derive(Debug, Clone)]
struct Judge {
    chord: Option<usize>,
    evidence: Fits,
}

impl Default for Judge {
    fn default() -> Self {
        Self {
            chord: None,
            evidence: [0.0; CHORDS],
        }
    }
}

impl Judge {
    fn chord(&self) -> Option<Chord> {
        self.chord.map(chord_at)
    }

    /// Weighs `dt` seconds of music. `needed` is the evidence a new chord needs: how much
    /// better it has to explain the music, times for how long. Returns whether the chord
    /// changed.
    fn weigh(&mut self, fits: &Fits, dt: f32, needed: f32) -> bool {
        let current = self.chord.map_or(FIRST_FIT, |chord| fits[chord]);
        let fade = (-dt / EVIDENCE_FADE).exp();
        let (mut best, mut strongest) = (0, 0.0f32);
        for (index, evidence) in self.evidence.iter_mut().enumerate() {
            *evidence = (*evidence * fade + (fits[index] - current - EVIDENCE_MARGIN) * dt).max(0.0);
            strongest = strongest.max(*evidence);
            if fits[index] > fits[best] {
                best = index;
            }
        }
        // The chord that fits now has to be one with the evidence, so that what is left of a
        // passing one does not win late.
        let changed = self.chord != Some(best)
            && fits[best] >= FIRST_FIT
            && self.evidence[best] >= needed
            && self.evidence[best] >= 0.8 * strongest;
        if changed {
            self.chord = Some(best);
            self.evidence = [0.0; CHORDS];
        }
        changed
    }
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
/// arpeggiated notes still count towards the chord. Notes the sustain pedal holds fade slower.
const NOTE_FADE: f32 = 0.8;
const PEDAL_FADE: f32 = 2.0;
/// Released notes count this much less than held ones.
const RELEASED_WEIGHT: f32 = 0.8;
/// The notes of a chord start within this many seconds of each other.
const CHORD_SPREAD: f32 = 0.12;
/// A note that joins a chord already held is melody at first and counts this much; within
/// [`MELODY_SECONDS`] it becomes part of the chord.
const MELODY_WEIGHT: f32 = 0.35;
const MELODY_SECONDS: f32 = 1.2;
/// A note this many semitones below the one before is a bass note, not the next of a run.
const BASS_LEAP: u8 = 7;

/// The notes sounding on the MIDI input.
#[derive(Debug, Clone)]
struct MidiNotes {
    /// How much each held note counts, by how hard it was played; 0 when it is not held.
    held: [f32; 128],
    /// How long each held note has been held, in seconds.
    age: [f32; 128],
    /// Held notes that came after a chord was complete: a melody over it.
    melody: [bool; 128],
    /// What is left of released notes, and which of them the sustain pedal holds.
    fading: [f32; 128],
    pedalled: [bool; 128],
    pedal: bool,
    /// For how long three pitch classes or more have been held.
    chord_held: f32,
    /// For how long the latest chord played over a held one has been on.
    since_chord: f32,
    /// The latest note, and the latest bass note.
    latest: Option<u8>,
    bass: Option<u8>,
    /// The bass note to follow once the current one, still held, is let go.
    next_bass: Option<u8>,
}

impl Default for MidiNotes {
    fn default() -> Self {
        Self {
            held: [0.0; 128],
            age: [0.0; 128],
            melody: [false; 128],
            fading: [0.0; 128],
            pedalled: [false; 128],
            pedal: false,
            chord_held: 0.0,
            since_chord: CHORD_SPREAD,
            latest: None,
            bass: None,
            next_bass: None,
        }
    }
}

impl MidiNotes {
    fn note_on(&mut self, note: u8, velocity: f32) {
        let index = usize::from(note);
        if index >= 128 {
            return;
        }
        // The bass moved on: what is left of the notes before belongs to the last chord.
        let leaps_down = self.latest.is_some_and(|latest| latest >= note.saturating_add(BASS_LEAP));
        let mut below = (0..note).filter(|&lower| self.held[usize::from(lower)] > 0.0);
        match below.next() {
            None if leaps_down || self.bass.map_or(true, |bass| note < bass) => {
                if self.bass.is_some_and(|bass| bass % 12 != note % 12) {
                    self.fading = [0.0; 128];
                }
                self.bass = Some(note);
                self.next_bass = None;
            }
            // Played legato: the last bass note is still held.
            Some(lower) if leaps_down && self.bass == Some(lower) && below.next().is_none() => {
                self.next_bass = Some(note);
            }
            _ => {}
        }
        self.latest = Some(note);

        // Soft notes still count.
        self.held[index] = 0.5 + 0.5 * velocity.clamp(0.0, 1.0);
        self.age[index] = 0.0;
        self.fading[index] = 0.0;
        self.melody[index] = self.chord_held > CHORD_SPREAD && self.since_chord >= CHORD_SPREAD;
        // Three notes together are the next chord, played while the last is still held.
        let together = |notes: &Self, index: usize| notes.melody[index] && notes.held[index] > 0.0 && notes.age[index] < CHORD_SPREAD;
        if (0..128).filter(|&index| together(self, index)).count() >= 3 {
            for index in 0..128 {
                if together(self, index) {
                    self.melody[index] = false;
                }
            }
            self.since_chord = 0.0;
        }
    }

    fn note_off(&mut self, note: u8) {
        let note = usize::from(note);
        if note < 128 && self.held[note] > 0.0 {
            // A melody note is gone when it ends.
            self.fading[note] = if self.melody[note] { MELODY_WEIGHT * self.held[note] } else { self.held[note] };
            self.pedalled[note] = self.pedal;
            self.held[note] = 0.0;
            if self.bass == Some(note as u8) {
                if let Some(next) = self.next_bass.take().filter(|&next| self.held[usize::from(next)] > 0.0) {
                    self.fading = [0.0; 128];
                    self.bass = Some(next);
                }
            }
        }
    }

    /// The sustain pedal goes down or up.
    fn pedal(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            self.pedalled = [false; 128];
        }
    }

    fn all_off(&mut self) {
        *self = Self::default();
    }

    fn advance(&mut self, dt: f32) {
        let (fade, pedal_fade) = ((-dt / NOTE_FADE).exp(), (-dt / PEDAL_FADE).exp());
        for note in 0..128 {
            if self.held[note] > 0.0 {
                self.age[note] += dt;
            }
            let left = self.fading[note] * if self.pedalled[note] { pedal_fade } else { fade };
            self.fading[note] = if left < 0.02 { 0.0 } else { left };
        }
        self.since_chord += dt;
        self.chord_held = if sounding(&self.held_profile()) >= 3 { self.chord_held + dt } else { 0.0 };
    }

    fn weight(&self, note: usize) -> f32 {
        let released = if self.pedalled[note] { 1.0 } else { RELEASED_WEIGHT };
        self.held[note].max(released * self.fading[note])
    }

    fn sounding(&self) -> bool {
        (0..128).any(|note| self.weight(note) > 0.0)
    }

    /// The pitch classes of the held notes, a melody over a chord counting less.
    fn held_profile(&self) -> Profile {
        let mut profile = [0.0f32; 12];
        for note in 0..128 {
            let part = if self.melody[note] {
                MELODY_WEIGHT + (1.0 - MELODY_WEIGHT) * (self.age[note] / MELODY_SECONDS).min(1.0).powi(2)
            } else {
                1.0
            };
            profile[note % 12] = profile[note % 12].max(self.held[note] * part);
        }
        profile
    }

    /// The pitch classes that make the chord (octave doublings count once), the pitch class of
    /// the bass, and whether the held notes make a chord by themselves. If they do, only they
    /// count, together with a bass note just let go; otherwise the notes fading out help.
    fn profile(&self) -> (Profile, Option<u8>, bool) {
        let mut profile = self.held_profile();
        let complete = sounding(&profile) >= 3;
        let lowest_held = (0..128).find(|&note| self.held[note] > 0.0);
        let bass = self
            .bass
            .map(usize::from)
            .filter(|&bass| self.weight(bass) >= 0.15 && lowest_held.map_or(true, |lowest| bass <= lowest));
        if complete {
            if let Some(bass) = bass {
                profile[bass % 12] = profile[bass % 12].max(self.weight(bass));
            }
        } else {
            for note in 0..128 {
                profile[note % 12] = profile[note % 12].max(self.weight(note));
            }
        }
        let bass = bass.or(lowest_held).or_else(|| (0..128).find(|&note| self.weight(note) >= 0.25));
        (profile, bass.map(|note| (note % 12) as u8), complete)
    }
}

/// The audio is analyzed at about this sample rate, which still holds the notes up to B6.
const ANALYSIS_RATE: f32 = 11_025.0;
/// Samples per analysis, about 0.19 s: long enough to tell neighboring notes apart from C3 up.
const WINDOW: usize = 2048;
/// Samples between analyses, about 0.09 s.
const HOP: usize = 1024;
/// The notes chords are heard in: C3 to B6. The spectrogram shows them too.
pub const LOWEST_NOTE: usize = 48;
pub const NOTES: usize = 48;
/// The notes measured: an octave more below, for the bass.
const LOWEST_MEASURED: usize = 36;
const MEASURED: usize = LOWEST_NOTE + NOTES - LOWEST_MEASURED;
/// The bass plays below this note, C4.
const BASS_BELOW: usize = 60;
/// From this note up, C6, melodies and overtones prevail, so notes count less.
const TREBLE_FROM: usize = 84;
const TREBLE_WEIGHT: f32 = 0.3;
/// How much of a note's level shows up again as its overtones, this many semitones above it, in
/// other pitch classes: the third harmonic, a twelfth up, and the fifth, two octaves and a third
/// up. They are taken off the notes there.
const OVERTONES: [(usize, f32); 2] = [(19, 0.2), (28, 0.1)];
/// Loudness counts on a logarithmic scale, so soft inner voices matter next to a loud melody:
/// notes this many times softer than the loudest just begin to count.
const LOUDNESS_RANGE: f32 = 100.0;
/// This share of the average pitch class is taken for noise and drums.
const NOISE: f32 = 0.6;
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
    /// `2 cos ω` for each note measured, for the Goertzel filters.
    coefficients: [f32; MEASURED],
    /// How loud each note was in the latest analysis, as the amplitude of a sine (1 is full
    /// scale).
    levels: [f32; MEASURED],
    /// The latest pitch classes and how strongly the bass plays each, or `None` while it is
    /// quiet.
    profile: Option<(Profile, Profile)>,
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
                let frequency = 440.0 * 2f32.powf((LOWEST_MEASURED + i) as f32 / 12.0 - 69.0 / 12.0);
                2.0 * (TAU * frequency / rate).cos()
            }),
            levels: [0.0; MEASURED],
            profile: None,
        }
    }

    /// Forgets what was heard, while no audio comes in.
    fn quiet(&mut self) {
        self.levels = [0.0; MEASURED];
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

        for (level, coefficient) in self.levels.iter_mut().zip(&self.coefficients) {
            let (mut previous, mut before) = (0.0f32, 0.0f32);
            for &sample in &self.scratch {
                let current = sample + coefficient * previous - before;
                before = previous;
                previous = current;
            }
            let magnitude = (previous * previous + before * before - coefficient * previous * before).max(0.0).sqrt();
            // A Hann-windowed sine of amplitude 1 measures a quarter of the window.
            *level = magnitude * 4.0 / WINDOW as f32;
        }
        self.profile = ((power / WINDOW as f32).sqrt() >= SILENCE).then(|| pitch_classes(&self.levels));
    }
}

/// The pitch classes in the measured notes, and how strongly the bass plays each, from 0 to 1.
fn pitch_classes(levels: &[f32; MEASURED]) -> (Profile, Profile) {
    let loudest = levels[LOWEST_NOTE - LOWEST_MEASURED..].iter().copied().fold(1e-5f32, f32::max);
    let (mut profile, mut bass) = ([0.0f32; 12], [0.0f32; 12]);
    for (index, level) in levels.iter().enumerate() {
        let mut level = *level;
        for (above, amount) in OVERTONES {
            if let Some(below) = index.checked_sub(above) {
                level -= amount * levels[below];
            }
        }
        let loudness = (LOUDNESS_RANGE * level.max(0.0) / loudest).ln_1p();
        let note = LOWEST_MEASURED + index;
        if note >= LOWEST_NOTE {
            profile[note % 12] += loudness * if note >= TREBLE_FROM { TREBLE_WEIGHT } else { 1.0 };
        }
        if note < BASS_BELOW {
            bass[note % 12] += loudness;
        }
    }
    // Drums and noise lift every pitch class alike: keep what stands out.
    let above = |values: Profile, share: f32| {
        let mean = values.iter().sum::<f32>() / 12.0;
        let values = values.map(|value| (value - share * mean).max(0.0));
        let strongest = values.iter().copied().fold(1e-9f32, f32::max);
        values.map(|value| value / strongest)
    };
    (above(profile, NOISE), above(bass, 1.0))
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
/// The evidence a new chord needs (see [`Judge`]): little when all of its notes are held, more
/// when it is pieced together from notes one after another.
const HELD_EVIDENCE: f32 = 0.045;
const BROKEN_EVIDENCE: f32 = 0.17;
const AUDIO_EVIDENCE: f32 = 0.14;

/// Follows the harmony of the music. Lives on the audio thread.
#[derive(Debug, Clone, Default)]
pub struct Analyzer {
    midi: MidiNotes,
    audio: Option<AudioChroma>,
    key: KeyTracker,
    judge: Judge,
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

    /// The sustain pedal: while it is down, released notes keep sounding.
    pub fn pedal(&mut self, down: bool) {
        self.midi.pedal(down);
    }

    pub fn all_notes_off(&mut self) {
        self.midi.all_off();
    }

    /// How loud each note from C3 to B6 was in the latest analysis of the audio, as the
    /// amplitude of a sine (1 is full scale).
    pub fn levels(&self) -> [f32; NOTES] {
        self.audio.as_ref().map_or([0.0; NOTES], |audio| {
            std::array::from_fn(|note| audio.levels[LOWEST_NOTE - LOWEST_MEASURED + note])
        })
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
        let heard = if midi {
            let (profile, bass, complete) = self.midi.profile();
            self.source = Some(Source::Midi);
            let needed = if complete { HELD_EVIDENCE } else { BROKEN_EVIDENCE };
            Some((profile, bass_on(bass), &MIDI_RARITY, needed))
        } else {
            audio_profile.map(|(profile, bass)| {
                self.source = Some(Source::Audio);
                (profile, bass, &AUDIO_RARITY, AUDIO_EVIDENCE)
            })
        };
        self.midi.advance(dt);

        if let Some((profile, bass, rarity, needed)) = heard {
            self.key.add(&profile, dt);
            self.key.update();
            // Without a chord, the last one holds: melodies and pauses do not reset the dance.
            if sounding(&profile) >= 2 && self.judge.weigh(&fits(&profile, &bass, self.key.key(), rarity), dt, needed) {
                if let Some(chord) = self.judge.chord() {
                    self.key.guess(chord);
                }
            }
        }

        Reading {
            key: self.key.key(),
            chord: self.judge.chord(),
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

    /// How chords are played.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Touch {
        /// All notes at once, let go just before the next chord.
        Block,
        /// Let go just after the next chord starts.
        Legato,
        /// One note after another within a tenth of a second.
        Strummed,
        /// Short stabs on every beat.
        Staccato,
        /// One note at a time, up and down.
        Arpeggio,
        /// The bass on the beat, the rest on the off-beat.
        BassFirst,
        /// Held chords under a melody that passes through other notes.
        Melody,
    }

    /// The notes of `chords`, each `seconds` long, as (time, note, on) events in order.
    fn perform(chords: &[&[u8]], seconds: f32, touch: Touch) -> Vec<(f32, u8, bool)> {
        let mut events = Vec::new();
        let mut add = |from: f32, to: f32, note: u8| events.extend([(from, note, true), (to, note, false)]);
        for (index, notes) in chords.iter().enumerate() {
            let start = index as f32 * seconds;
            let end = start + seconds;
            match touch {
                Touch::Block => notes.iter().for_each(|&note| add(start, end - 0.03, note)),
                Touch::Legato => {
                    let next = chords.get(index + 1).copied().unwrap_or_default();
                    notes.iter().for_each(|&note| add(start, if next.contains(&note) { end - 0.02 } else { end + 0.04 }, note));
                }
                Touch::Strummed => {
                    for (voice, &note) in notes.iter().enumerate() {
                        add(start + 0.025 * voice as f32, end - 0.02 + 0.01 * voice as f32, note);
                    }
                }
                Touch::Staccato => {
                    for beat in 0..(seconds / 0.5).round() as usize {
                        let at = start + 0.5 * beat as f32;
                        notes.iter().for_each(|&note| add(at, at + 0.12, note));
                    }
                }
                Touch::Arpeggio => {
                    let round: Vec<u8> = notes.iter().chain(notes[1..notes.len() - 1].iter().rev()).copied().collect();
                    for step in 0..(seconds / 0.2).round() as usize {
                        let at = start + 0.2 * step as f32;
                        add(at, at + 0.19, round[step % round.len()]);
                    }
                }
                Touch::BassFirst => {
                    for beat in 0..(seconds / 1.0).round() as usize {
                        let at = start + beat as f32;
                        add(at, at + 0.45, notes[0]);
                        notes[1..].iter().for_each(|&note| add(at + 0.5, at + 0.95, note));
                    }
                }
                Touch::Melody => {
                    notes.iter().for_each(|&note| add(start, end - 0.03, note));
                    // Up from the top note and back, through the notes between the chord's.
                    let top = notes[notes.len() - 1];
                    for (step, offset) in [12, 14, 12, 11].into_iter().enumerate() {
                        let at = start + seconds / 4.0 * step as f32;
                        add(at, at + seconds / 4.0 - 0.02, top + offset);
                    }
                }
            }
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        events
    }

    /// Every chord the analyzer passes on, one after another, while it hears `events`.
    fn chords_heard(events: &[(f32, u8, bool)], seconds: f32) -> Vec<Chord> {
        let mut analyzer = Analyzer::default();
        let silence: [&[f32]; 0] = [];
        let dt = 512.0 / 48_000.0;
        let mut heard: Vec<Chord> = Vec::new();
        let mut next = 0;
        for block in 0..(seconds / dt) as usize {
            let now = block as f32 * dt;
            while let Some(&(at, note, on)) = events.get(next).filter(|event| event.0 <= now) {
                let _ = at;
                if on {
                    analyzer.note_on(note, 0.7);
                } else {
                    analyzer.note_off(note);
                }
                next += 1;
            }
            if let Some(chord) = analyzer.process(&silence, dt).chord {
                if heard.last() != Some(&chord) {
                    heard.push(chord);
                }
            }
        }
        heard
    }

    /// A progression's name, its chords as notes from the bass up, and what they are.
    type Progression = (&'static str, Vec<&'static [u8]>, Vec<Chord>);

    fn progressions() -> Vec<Progression> {
        use Quality::*;
        let named = |chords: &[(u8, Quality)]| chords.iter().map(|&(root, quality)| Chord { root, quality }).collect::<Vec<_>>();
        vec![
            (
                "Dm7 G7 C Esus4",
                vec![&[50, 57, 60, 65], &[43, 59, 62, 65], &[48, 55, 60, 64], &[52, 59, 64, 69]],
                named(&[(2, Minor7), (7, Dominant7), (0, Major), (4, Suspended)]),
            ),
            (
                "C G Am F",
                vec![&[48, 60, 64, 67], &[43, 59, 62, 67], &[45, 60, 64, 69], &[41, 60, 65, 69]],
                named(&[(0, Major), (7, Major), (9, Minor), (5, Major)]),
            ),
            (
                "Gm7 C7 Fmaj7 Dm7",
                vec![&[43, 58, 62, 65], &[48, 58, 64, 67], &[41, 57, 60, 64], &[50, 57, 60, 65]],
                named(&[(7, Minor7), (0, Dominant7), (5, Major7), (2, Minor7)]),
            ),
            (
                "D A Bm F#m G D G A",
                vec![
                    &[38, 57, 62, 66], &[45, 57, 61, 64], &[47, 59, 62, 66], &[42, 57, 61, 66],
                    &[43, 59, 62, 67], &[38, 57, 62, 66], &[43, 59, 62, 67], &[45, 57, 61, 64],
                ],
                named(&[(2, Major), (9, Major), (11, Minor), (6, Minor), (7, Major), (2, Major), (7, Major), (9, Major)]),
            ),
            (
                "Am Dm E Am",
                vec![&[45, 60, 64, 69], &[50, 57, 62, 65], &[40, 59, 64, 68], &[45, 60, 64, 69]],
                named(&[(9, Minor), (2, Minor), (4, Major), (9, Minor)]),
            ),
        ]
    }

    /// The chords in `heard` that match `expected` in order, the ones too many and the ones
    /// missing.
    fn compare(heard: &[Chord], expected: &[Chord]) -> (usize, usize, usize) {
        // The longest run of the expected chords found in order.
        let mut table = vec![vec![0usize; expected.len() + 1]; heard.len() + 1];
        for (i, a) in heard.iter().enumerate() {
            for (j, b) in expected.iter().enumerate() {
                table[i + 1][j + 1] = if a == b { table[i][j] + 1 } else { table[i][j + 1].max(table[i + 1][j]) };
            }
        }
        let found = table[heard.len()][expected.len()];
        (found, heard.len() - found, expected.len() - found)
    }

    /// Between two chords, notes of both sound for a moment. That must not count as a chord of
    /// its own, however the chords are played: it would push the ones played out of the
    /// spotlights and the chord wheels.
    #[test]
    fn hears_every_chord_played_and_no_others() {
        for touch in [Touch::Block, Touch::Legato, Touch::Strummed, Touch::Staccato, Touch::Arpeggio, Touch::BassFirst, Touch::Melody] {
            let (mut extra, mut missed) = (0, 0);
            let mut report = String::new();
            for seconds in [1.0, 2.0] {
                for (name, notes, expected) in progressions() {
                    let heard = chords_heard(&perform(&notes, seconds, touch), seconds * notes.len() as f32 + 0.5);
                    let (_, too_many, too_few) = compare(&heard, &expected);
                    extra += too_many;
                    missed += too_few;
                    if too_many + too_few > 0 {
                        let names: Vec<String> = heard.iter().map(|chord| chord.name(None)).collect();
                        report += &format!("{name} for {seconds} s each: heard {}\n", names.join(" "));
                    }
                }
            }
            // Out of 48. A chord broken into single notes is ambiguous until enough have come.
            let (most_extra, most_missed) = match touch {
                Touch::Arpeggio => (4, 6),
                _ => (0, 0),
            };
            assert!(extra <= most_extra && missed <= most_missed, "{touch:?}: {extra} too many, {missed} missed\n{report}");
        }
    }

    #[test]
    fn the_sustain_pedal_keeps_released_notes() {
        let mut analyzer = Analyzer::default();
        analyzer.prepare(48_000.0);
        let silence: [&[f32]; 1] = [&[0.0; 480]];
        // Two notes tapped, then a third a second and a half later: a chord only while the
        // pedal holds the first two.
        let play = |analyzer: &mut Analyzer, pedal: bool| {
            analyzer.pedal(pedal);
            for note in [48, 52] {
                analyzer.note_on(note, 0.8);
                analyzer.process(&silence, 0.05);
                analyzer.note_off(note);
            }
            for _ in 0..150 {
                analyzer.process(&silence, 0.01);
            }
            let fading = analyzer.midi.profile().0;
            (fading[0], fading[4])
        };
        let (c, e) = play(&mut analyzer.clone(), false);
        assert!(c < 0.2 && e < 0.2, "{c} {e}");
        let (c, e) = play(&mut analyzer, true);
        assert!(c > 0.3 && e > 0.3, "{c} {e}");
        analyzer.pedal(false);
        for _ in 0..300 {
            analyzer.process(&silence, 0.01);
        }
        assert!(!analyzer.midi.sounding());
    }

    /// A chord by its name, like `F#m7`.
    fn named(name: &str) -> Chord {
        let split = 1 + usize::from(name[1..].starts_with(['#', 'b']));
        let root = NOTE_NAMES_SHARP.iter().chain(&NOTE_NAMES_FLAT).position(|note| *note == &name[..split]).unwrap() % 12;
        let quality = match &name[split..] {
            "" => Quality::Major,
            "m" => Quality::Minor,
            "dim" => Quality::Diminished,
            "sus4" => Quality::Suspended,
            "7" => Quality::Dominant7,
            "maj7" => Quality::Major7,
            "m7" => Quality::Minor7,
            other => panic!("{other}"),
        };
        Chord { root: root as u8, quality }
    }

    /// Plays the WAV files in `CHORD_SONGS` whose chords are known (`NAME.txt` beside
    /// `NAME.wav`: a start in seconds and a chord per line) and says how well the chords heard
    /// match. Run it with
    /// `CHORD_SONGS=folder cargo test --release --lib hears_the_chords_of_songs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn hears_the_chords_of_songs() {
        let folder = std::env::var("CHORD_SONGS").expect("set CHORD_SONGS to a folder");
        let filter = std::env::var("CHORD_SONG").unwrap_or_default();
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()).collect();
        files.retain(|path| path.extension().is_some_and(|ext| ext == "wav") && path.to_string_lossy().contains(&filter));
        files.sort_by_key(|path| path.file_stem().unwrap().to_string_lossy().split('-').next_back().unwrap().to_owned());
        // By style: moments checked, lamps right by chord and by color, phantom and missed chords,
        // and the time until each chord was heard.
        let mut totals: std::collections::BTreeMap<String, [f32; 7]> = Default::default();
        for path in files {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let truth: Vec<(f32, Chord)> = std::fs::read_to_string(path.with_extension("txt"))
                .unwrap()
                .lines()
                .map(|line| line.split_once(' ').map(|(at, chord)| (at.parse().unwrap(), named(chord))).unwrap())
                .collect();
            let (rate, samples) = crate::beat::wav_check::read_wav(&path);
            let mut analyzer = Analyzer::default();
            analyzer.prepare(rate);
            let mut heard: Vec<(f32, Chord)> = Vec::new();
            for (index, chunk) in samples.chunks(512).enumerate() {
                let reading = analyzer.process(&[chunk], chunk.len() as f32 / rate);
                if let Some(chord) = reading.chord.filter(|&chord| heard.last().map_or(true, |last| last.1 != chord)) {
                    heard.push((index as f32 * 512.0 / rate, chord));
                }
            }
            let style = totals.entry(name.split('-').next_back().unwrap().to_owned()).or_default();
            let color = |chord: Chord| crate::chords::place(chord).1;
            for (index, &(at, chord)) in truth.iter().enumerate() {
                let end = truth.get(index + 1).map_or(at + 1.5, |next| next.0);
                let last: Vec<Chord> = heard.iter().filter(|heard| heard.0 <= end).map(|heard| heard.1).collect();
                let played: Vec<Chord> = truth[..=index].iter().map(|played| played.1).collect();
                let lamps = |chords: &[Chord]| chords.iter().rev().take(4).copied().collect::<Vec<_>>();
                let colors = |chords: &[Chord]| chords.iter().rev().take(4).map(|&chord| color(chord)).collect::<Vec<_>>();
                style[0] += 1.0;
                style[1] += f32::from(u8::from(lamps(&last) == lamps(&played)));
                style[2] += f32::from(u8::from(colors(&last) == colors(&played)));
                let on_time = heard.iter().find(|heard| heard.0 >= at && heard.0 <= end && heard.1 == chord);
                match on_time {
                    Some(found) => {
                        style[5] += found.0 - at;
                        style[6] += 1.0;
                    }
                    None => style[4] += 1.0,
                }
            }
            style[3] += heard.len() as f32 - truth.len() as f32;
            let names: Vec<String> = heard.iter().map(|heard| heard.1.name(None)).collect();
            println!("{name}: {}", names.join(" "));
        }
        for (style, [count, chords, colors, extra, missed, delay, found]) in totals {
            println!(
                "{style:8} lamps right {:3.0}% (colors {:3.0}%), {extra:+} chords too many, {missed} of {count} missed, heard after {:.2} s",
                100.0 * chords / count,
                100.0 * colors / count,
                delay / found.max(1.0)
            );
        }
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
        // Gone by the time the MIDI input stops being the source.
        for _ in 0..(MIDI_TIMEOUT / 0.01) as usize {
            notes.advance(0.01);
        }
        assert!(!notes.sounding());
    }
}
