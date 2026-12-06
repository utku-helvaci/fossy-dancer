//! Looks for a newer release on GitHub: at most once a day, and only when the plugin window
//! opens. The request goes to GitHub's public API for this repository's latest release and
//! carries nothing but the usual request headers. It can be turned off in the plugin window.
//!
//! The setting and the last answer are kept in `updates.json` in [`catalog::app_data_dir`], so
//! every plugin instance and the standalone app share them.

use crate::catalog;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LATEST_RELEASE: &str = "https://api.github.com/repos/utku-helvaci/fossy-dancer/releases/latest";
/// Release pages the notice may link to.
const RELEASE_PAGES: &str = "https://github.com/utku-helvaci/fossy-dancer/releases/";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(8);

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Like `0.3.0`.
    pub version: String,
    /// The release's page on GitHub.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    enabled: bool,
    /// Seconds since the Unix epoch of the last check that got an answer.
    checked_at: Option<u64>,
    latest: Option<Release>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            enabled: true,
            checked_at: None,
            latest: None,
        }
    }
}

struct State {
    /// Read from the file on first use.
    saved: Option<Saved>,
    /// Whether this process has already started (or skipped) its check.
    started: bool,
    worker: Option<JoinHandle<()>>,
}

static STATE: Mutex<State> = Mutex::new(State {
    saved: None,
    started: false,
    worker: None,
});

fn with_state<T>(f: impl FnOnce(&mut State, &mut Saved) -> T) -> T {
    let mut state = STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut saved = state.saved.take().unwrap_or_else(load);
    let result = f(&mut state, &mut saved);
    state.saved = Some(saved);
    result
}

fn file() -> PathBuf {
    catalog::app_data_dir().join("updates.json")
}

fn load() -> Saved {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn store(saved: &Saved) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(saved) {
        let _ = std::fs::write(path, text);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Whether the plugin may look for updates. On unless the user turned it off.
pub fn enabled() -> bool {
    with_state(|_, saved| saved.enabled)
}

pub fn set_enabled(enabled: bool) {
    with_state(|_, saved| {
        saved.enabled = enabled;
        store(saved);
    });
    if enabled {
        start();
    }
}

/// Starts a check in the background, unless checks are off, this process already ran one, or
/// the last one was less than a day ago.
pub fn start() {
    with_state(|state, saved| {
        if !saved.enabled || state.started {
            return;
        }
        state.started = true;
        let recent = saved
            .checked_at
            .is_some_and(|at| now().saturating_sub(at) < CHECK_INTERVAL.as_secs());
        if recent {
            return;
        }
        state.worker = std::thread::Builder::new()
            .name(String::from("fossy-dancer-update-check"))
            .spawn(|| {
                // Without an answer (offline, say), the next session tries again.
                if let Some(latest) = fetch_latest() {
                    with_state(|_, saved| {
                        saved.checked_at = Some(now());
                        saved.latest = Some(latest);
                        store(saved);
                    });
                }
            })
            .ok();
    });
}

/// The newest release, if the last check found one newer than this build and checks are on.
pub fn newer_release() -> Option<Release> {
    with_state(|_, saved| {
        saved
            .latest
            .clone()
            .filter(|latest| saved.enabled && is_newer(&latest.version, env!("CARGO_PKG_VERSION")))
    })
}

/// Waits for a running check to end. Call it before the plugin's code may be unloaded.
pub fn finish() {
    let worker = with_state(|state, _| state.worker.take());
    if let Some(worker) = worker {
        let _ = worker.join();
    }
}

fn fetch_latest() -> Option<Release> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("fossy-dancer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let body = agent
        .get(LATEST_RELEASE)
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    parse_release(&body)
}

/// Reads GitHub's answer about the latest release.
fn parse_release(body: &str) -> Option<Release> {
    let release: serde_json::Value = serde_json::from_str(body).ok()?;
    if release["draft"].as_bool() == Some(true) || release["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let version = release["tag_name"].as_str()?.trim().trim_start_matches('v');
    let url = release["html_url"].as_str()?;
    (version_number(version).is_some() && url.starts_with(RELEASE_PAGES)).then(|| Release {
        version: version.to_owned(),
        url: url.to_owned(),
    })
}

/// `major.minor.patch`, ignoring any pre-release or build suffix.
fn version_number(version: &str) -> Option<(u64, u64, u64)> {
    let core = version.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut next = || parts.next().map_or(Some(0), |part| part.parse().ok());
    let number = (next()?, next()?, next()?);
    parts.next().is_none().then_some(number)
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (version_number(candidate), version_number(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.3.0", "0.2.0"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(is_newer("0.2.10", "0.2.9"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
        assert!(!is_newer("nonsense", "0.2.0"));
        assert!(!is_newer("1.2.3.4", "0.2.0"));
        assert_eq!(version_number("1.2.3-beta.1"), Some((1, 2, 3)));
    }

    #[test]
    fn reads_the_latest_release() {
        let body = r#"{"tag_name": "v0.3.0", "draft": false, "prerelease": false,
            "html_url": "https://github.com/utku-helvaci/fossy-dancer/releases/tag/v0.3.0"}"#;
        assert_eq!(
            parse_release(body),
            Some(Release {
                version: String::from("0.3.0"),
                url: String::from("https://github.com/utku-helvaci/fossy-dancer/releases/tag/v0.3.0"),
            })
        );
        // Only links to this project's release pages are shown.
        assert_eq!(parse_release(&body.replace("github.com/utku-helvaci", "example.com/x")), None);
        assert_eq!(parse_release(&body.replace("\"prerelease\": false", "\"prerelease\": true")), None);
        assert_eq!(parse_release("not json"), None);
    }

    #[test]
    fn saved_state_tolerates_missing_fields() {
        let saved: Saved = serde_json::from_str("{}").unwrap();
        assert_eq!(saved, Saved::default());
        assert!(saved.enabled);
    }

    /// Asks GitHub for real: `cargo test --lib asks_github -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn asks_github() {
        let release = fetch_latest().expect("an answer from GitHub");
        eprintln!("latest release: {release:?}");
        assert!(version_number(&release.version).is_some());
    }
}
