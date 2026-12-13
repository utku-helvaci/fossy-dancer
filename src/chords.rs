//! Chords on the chord wheel: where each chord sits on the circle of fifths, and its color.
//!
//! The wheel has the twelve major chords around the circle of fifths, C at the top, the
//! relative minor chords on a ring inside them, and the diminished chords inside those. A chord's
//! color is the color of its place on the wheel, so a chord and its relative minor share a hue;
//! minor chords are a shade darker, diminished ones darker still. The twelve colors can be chosen.

use crate::harmony::{Chord, Key, Quality};
use serde::{Deserialize, Serialize};

/// The rings of the wheel, from the outside in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    Major,
    Minor,
    Diminished,
}

impl Ring {
    pub const ALL: [Ring; 3] = [Ring::Major, Ring::Minor, Ring::Diminished];

    /// How much darker chords on this ring are than their place's color.
    fn shade(self) -> f32 {
        match self {
            Ring::Major => 1.0,
            Ring::Minor => 0.74,
            Ring::Diminished => 0.52,
        }
    }

    /// The chord names on this ring, from the top clockwise.
    pub fn labels(self) -> &'static [&'static str; 12] {
        match self {
            Ring::Major => &["C", "G", "D", "A", "E", "B", "F#", "Db", "Ab", "Eb", "Bb", "F"],
            Ring::Minor => &["Am", "Em", "Bm", "F#m", "C#m", "G#m", "D#m", "Bbm", "Fm", "Cm", "Gm", "Dm"],
            Ring::Diminished => &["B°", "F#°", "C#°", "G#°", "D#°", "A#°", "E#°", "C°", "G°", "D°", "A°", "E°"],
        }
    }
}

/// How far around the circle of fifths a pitch class is from C: G is 1, D is 2, F is 11.
pub fn fifths(pitch_class: u8) -> usize {
    usize::from(pitch_class % 12) * 7 % 12
}

/// Where a chord sits on the wheel: its ring, and its place around it, counted in fifths from
/// C at the top. Minor chords sit with their relative major, diminished ones with the major
/// chord they lead to; seventh, suspended and augmented chords with the major chord of their
/// root, or minor sevenths with their minor chord.
pub fn place(chord: Chord) -> (Ring, usize) {
    match chord.quality {
        Quality::Minor | Quality::Minor7 => (Ring::Minor, fifths(chord.root + 3)),
        Quality::Diminished => (Ring::Diminished, fifths(chord.root + 1)),
        _ => (Ring::Major, fifths(chord.root)),
    }
}

/// The place of a key's tonic chord on the major ring: the key itself, or a minor key's
/// relative major.
pub fn key_place(key: Key) -> usize {
    fifths(if key.minor { key.tonic + 3 } else { key.tonic })
}

/// The roman numeral of the wheel's cell at `ring` and `place` in `key`, for the key's own
/// seven chords: the three around the key on the major and minor rings, and one diminished.
pub fn roman(key: Key, ring: Ring, place: usize) -> Option<&'static str> {
    let offset = (place + 12 - key_place(key) + 1) % 12;
    if offset > 2 {
        return None;
    }
    let table: [[&str; 3]; 3] = if key.minor {
        [["VI", "III", "VII"], ["iv", "i", "v"], ["", "ii°", ""]]
    } else {
        [["IV", "I", "V"], ["ii", "vi", "iii"], ["", "vii°", ""]]
    };
    let ring = Ring::ALL.iter().position(|&known| known == ring)?;
    Some(table[ring][offset]).filter(|numeral| !numeral.is_empty())
}

/// The colors of the twelve places on the wheel, in sRGB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChordColors {
    pub places: [[u8; 3]; 12],
}

impl Default for ChordColors {
    /// A rainbow around the wheel, from red at C.
    fn default() -> Self {
        Self {
            places: std::array::from_fn(|place| hsv(place as f32 / 12.0, 0.62, 0.96)),
        }
    }
}

impl ChordColors {
    /// The color of the cell at `ring` and `place`.
    pub fn cell(&self, ring: Ring, place: usize) -> [u8; 3] {
        self.places[place % 12].map(|channel| (f32::from(channel) * ring.shade()).round() as u8)
    }

    pub fn chord(&self, chord: Chord) -> [u8; 3] {
        let (ring, place) = place(chord);
        self.cell(ring, place)
    }

    /// The chord's color at full strength, for light: minor and diminished chords shine as
    /// brightly as major ones.
    pub fn light(&self, chord: Chord) -> [u8; 3] {
        self.places[place(chord).1]
    }
}

/// A color from hue (0 to 1, from red), saturation and value.
fn hsv(hue: f32, saturation: f32, value: f32) -> [u8; 3] {
    let sector = (hue.rem_euclid(1.0) * 6.0).min(5.999);
    let fraction = sector.fract();
    let (p, q, t) = (
        value * (1.0 - saturation),
        value * (1.0 - saturation * fraction),
        value * (1.0 - saturation * (1.0 - fraction)),
    );
    let [r, g, b] = match sector as usize {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    };
    [r, g, b].map(|channel| (channel * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(root: u8, quality: Quality) -> Chord {
        Chord { root, quality }
    }

    #[test]
    fn chords_sit_on_the_circle_of_fifths() {
        assert_eq!((0..12).map(fifths).collect::<Vec<_>>(), [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5]);
        assert_eq!(place(chord(7, Quality::Major)), (Ring::Major, 1));
        assert_eq!(place(chord(7, Quality::Dominant7)), (Ring::Major, 1));
        // A minor sits with C, B diminished too, and F# minor with A.
        assert_eq!(place(chord(9, Quality::Minor)), (Ring::Minor, 0));
        assert_eq!(place(chord(11, Quality::Diminished)), (Ring::Diminished, 0));
        assert_eq!(place(chord(6, Quality::Minor7)), (Ring::Minor, 3));
        // The labels agree with the places.
        for root in 0..12u8 {
            for (quality, suffix) in [(Quality::Major, ""), (Quality::Minor, "m")] {
                let chord = chord(root, quality);
                let (ring, place) = place(chord);
                let name = chord.name(None);
                let label = ring.labels()[place];
                let same = label == name || enharmonic(label) == enharmonic(&name);
                assert!(same, "{name} sits at {label}");
                assert!(label.ends_with(suffix));
            }
        }
    }

    /// Names with sharps written as flats.
    fn enharmonic(name: &str) -> String {
        for (sharp, flat) in [("C#", "Db"), ("D#", "Eb"), ("F#", "Gb"), ("G#", "Ab"), ("A#", "Bb")] {
            if let Some(rest) = name.strip_prefix(sharp) {
                return format!("{flat}{rest}");
            }
        }
        name.to_owned()
    }

    #[test]
    fn keys_number_their_own_chords() {
        let c_major = Key { tonic: 0, minor: false };
        assert_eq!(roman(c_major, Ring::Major, 0), Some("I"));
        assert_eq!(roman(c_major, Ring::Major, 11), Some("IV"));
        assert_eq!(roman(c_major, Ring::Major, 1), Some("V"));
        assert_eq!(roman(c_major, Ring::Minor, 0), Some("vi"));
        assert_eq!(roman(c_major, Ring::Minor, 11), Some("ii"));
        assert_eq!(roman(c_major, Ring::Diminished, 0), Some("vii°"));
        assert_eq!(roman(c_major, Ring::Diminished, 1), None);
        assert_eq!(roman(c_major, Ring::Major, 6), None);
        // A minor shares C major's chords, counted from A.
        let a_minor = Key { tonic: 9, minor: true };
        assert_eq!(roman(a_minor, Ring::Minor, 0), Some("i"));
        assert_eq!(roman(a_minor, Ring::Major, 1), Some("VII"));
        assert_eq!(roman(a_minor, Ring::Diminished, 0), Some("ii°"));
    }

    #[test]
    fn relatives_share_a_hue_and_minor_chords_are_darker() {
        let colors = ChordColors::default();
        let c = colors.chord(chord(0, Quality::Major));
        let a_minor = colors.chord(chord(9, Quality::Minor));
        let b_diminished = colors.chord(chord(11, Quality::Diminished));
        let brightness = |[r, g, b]: [u8; 3]| u32::from(r) + u32::from(g) + u32::from(b);
        assert!(brightness(c) > brightness(a_minor) && brightness(a_minor) > brightness(b_diminished));
        assert_eq!(colors.light(chord(9, Quality::Minor)), c);
        // Every place has a color of its own.
        for (index, place) in colors.places.iter().enumerate() {
            assert!(colors.places[..index].iter().all(|other| other != place));
        }
        let json = serde_json::to_string(&colors).unwrap();
        assert_eq!(serde_json::from_str::<ChordColors>(&json).unwrap(), colors);
    }
}
