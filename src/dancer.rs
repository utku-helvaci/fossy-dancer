//! What every kind of dancer has in common: its moves.

use crate::catalog::{self, Kind};
use crate::sheet;
use crate::vrm;

/// The dance move names of a dancer, without decoding any images or models.
pub fn move_names(id: &str) -> Vec<String> {
    match catalog::kind_of(id) {
        Kind::Builtin => sheet::move_names(None),
        Kind::Sheet => catalog::find(id)
            .and_then(|entry| entry.path)
            .map(|path| sheet::move_names(Some(&path)))
            .unwrap_or_default(),
        Kind::Model => vrm::dance::move_names()
            .into_iter()
            .chain(catalog::motion_files().iter().map(|path| catalog::motion_name(path)))
            .collect(),
    }
}

/// Moves that suit each scale degree when moves follow the harmony, best first: the home chord
/// (I) gets a steady groove, the dominant (V) the biggest move, and so on.
const DEGREE_MOVES: [&[&str]; 7] = [
    &["Bounce", "Sway", "Clap"],
    &["Kick", "Clap", "Sway"],
    &["Sway", "Wave", "Clap"],
    &["Wave", "Sway", "Clap"],
    &["Raise the roof", "Spin", "Kick"],
    &["Clap", "Sway", "Wave"],
    &["Spin", "Raise the roof", "Kick"],
];

/// Degrees in the order moves of unknown names are handed out: the most common chords first.
const DEGREES_BY_USE: [usize; 7] = [1, 4, 5, 6, 2, 3, 7];

/// The move (an index into `names`) for each scale degree, I to vii, when moves follow the
/// harmony. Moves with known names go to the degrees they suit; for others, the first moves go
/// to the most common chords. The first move is left out if there are others, as sheets use it
/// for waiting.
pub fn harmony_moves(names: &[String]) -> [usize; 7] {
    let find = |name: &str| names.iter().position(|candidate| candidate.trim().eq_ignore_ascii_case(name));
    let skip = usize::from(names.len() > 1);
    let others = names.len().saturating_sub(skip).max(1);
    let mut moves = [0; 7];
    for (order, &degree) in DEGREES_BY_USE.iter().enumerate() {
        moves[degree - 1] = DEGREE_MOVES[degree - 1]
            .iter()
            .find_map(|name| find(name))
            .unwrap_or(skip + order % others);
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn degrees_get_fitting_moves() {
        // A model: every degree has its own move.
        let model = harmony_moves(&vrm::dance::move_names());
        let model_names = vrm::dance::move_names();
        let picked: Vec<_> = model.iter().map(|&index| model_names[index].as_str()).collect();
        assert_eq!(picked, ["Bounce", "Kick", "Sway", "Wave", "Raise the roof", "Clap", "Spin"]);

        // The built-in dancer: I, IV and V still differ.
        let builtin = names(&["Waiting", "Bounce", "Sway", "Raise the roof", "Kick"]);
        let moves = harmony_moves(&builtin);
        assert_eq!([moves[0], moves[3], moves[4]], [1, 2, 3]);

        // Unknown names: the first moves after the waiting row go to I, IV and V.
        let sheet = names(&["Idle", "One", "Two", "Three"]);
        let moves = harmony_moves(&sheet);
        assert_eq!([moves[0], moves[3], moves[4], moves[5]], [1, 2, 3, 1]);
        assert!(moves.iter().all(|&index| index < sheet.len()));

        assert_eq!(harmony_moves(&names(&["Only"])), [0; 7]);
        assert_eq!(harmony_moves(&[]), [0; 7]);
    }
}
