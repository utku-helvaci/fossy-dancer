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
        Kind::Model => vrm::dance::move_names(),
    }
}
