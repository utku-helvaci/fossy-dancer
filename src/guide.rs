//! The guide: a few steps that walk someone through Fossy Dancer the first time its window
//! opens. Whether it has been seen is kept in `guide.json` in [`catalog::app_data_dir`], so it
//! shows once, whichever plugin instance or app opens first.

use crate::catalog;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    seen: bool,
}

fn file() -> PathBuf {
    catalog::app_data_dir().join("guide.json")
}

/// Whether the guide has been finished or skipped before.
pub fn seen() -> bool {
    seen_in(&file())
}

/// Remembers that the guide has been finished or skipped.
pub fn set_seen() {
    let _ = save_in(&file());
}

fn seen_in(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Saved>(&text).ok())
        .is_some_and(|saved| saved.seen)
}

fn save_in(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(&Saved { seen: true }).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_remembered_once_seen() {
        let dir = std::env::temp_dir().join(format!("fossy-dancer-guide-test-{}", std::process::id()));
        let path = dir.join("guide.json");
        assert!(!seen_in(&path));
        save_in(&path).unwrap();
        assert!(seen_in(&path));
        // A damaged file shows the guide again rather than failing.
        std::fs::write(&path, "{ not json").unwrap();
        assert!(!seen_in(&path));
        let _ = std::fs::remove_dir_all(dir);
    }
}
