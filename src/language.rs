//! The languages Fossy Dancer speaks.
//!
//! English is written where it is used, in [`tr!`] or passed to [`translated`]; the other languages have
//! a table with their words for it. What goes into logs and what hosts keep with a project, such
//! as the names of parameters, stays English.
//!
//! Until someone picks a language, it is the system's: the first of the user's languages we
//! speak, and English if there is none or the system does not say. The pick is kept in
//! `language.json` in [`catalog::app_data_dir`], for every plugin instance and the app.

mod turkish;

use crate::catalog;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "tr")]
    Turkish,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Turkish];

    /// What its speakers call it.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Turkish => "Türkçe",
        }
    }

    /// Its words for the English texts, where it has its own.
    fn words(self) -> Option<&'static HashMap<&'static str, &'static str>> {
        static TURKISH: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
        match self {
            Language::English => None,
            Language::Turkish => Some(TURKISH.get_or_init(|| turkish::TEXTS.iter().copied().collect())),
        }
    }

    /// The language that a locale such as `tr-TR` or `en_US.UTF-8` asks for, if we speak it.
    fn of_locale(locale: &str) -> Option<Self> {
        let language = locale.split(['-', '_', '.', '@']).next()?;
        match language.to_ascii_lowercase().as_str() {
            "tr" | "tur" => Some(Language::Turkish),
            // "C" and "POSIX" ask for texts as they were written.
            "en" | "eng" | "c" | "posix" => Some(Language::English),
            _ => None,
        }
    }

    /// The first of the user's languages that we speak.
    fn of_locales(locales: impl IntoIterator<Item = String>) -> Self {
        locales
            .into_iter()
            .find_map(|locale| Self::of_locale(&locale))
            .unwrap_or(Language::English)
    }

    /// The system's language, looked up once.
    pub fn of_system() -> Self {
        static SYSTEM: OnceLock<Language> = OnceLock::new();
        *SYSTEM.get_or_init(|| Self::of_locales(sys_locale::get_locales()))
    }
}

/// What the user picked, where `Some(None)` follows the system and `None` is not looked up yet.
static PICKED: RwLock<Option<Option<Language>>> = RwLock::new(None);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    language: Option<Language>,
}

fn file() -> PathBuf {
    catalog::app_data_dir().join("language.json")
}

/// The language the user picked, or `None` to follow the system.
pub fn picked() -> Option<Language> {
    if let Some(picked) = PICKED.read().map_or(Some(None), |picked| *picked) {
        return picked;
    }
    // Tests leave alone what the user picked.
    let saved = if cfg!(test) { None } else { picked_in(&file()) };
    use_language(saved);
    saved
}

/// Picks a language, here and for every window that opens from now on.
pub fn pick(language: Option<Language>) {
    use_language(language);
    if !cfg!(test) {
        let _ = save_in(&file(), language);
    }
}

/// Speaks `language` from now on, or the system's, without remembering it.
pub fn use_language(language: Option<Language>) {
    if let Ok(mut picked) = PICKED.write() {
        *picked = Some(language);
    }
}

/// The language to speak.
pub fn current() -> Language {
    // Tests read English, whatever the system speaks, unless they ask for another.
    #[cfg(test)]
    return tests::SPOKEN.get();
    #[cfg(not(test))]
    picked().unwrap_or_else(Language::of_system)
}

fn picked_in(path: &Path) -> Option<Language> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Saved>(&text).ok()?.language
}

fn save_in(path: &Path, language: Option<Language>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(&Saved { language }).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

/// An English text in the language spoken. Texts without a translation stay as they are.
pub fn translated(text: &str) -> &str {
    current().words().and_then(|words| words.get(text).copied()).unwrap_or(text)
}

/// A text in the language spoken, with its `{names}` filled in. Use it through [`tr!`].
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let text = translated(text);
    let mut filled = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find('}').map_or(rest.len(), |end| end + 1);
        let name = rest[..end].trim_matches(['{', '}']);
        match values.iter().find(|(given, _)| *given == name) {
            Some((_, value)) => {
                let _ = write!(filled, "{value}");
            }
            None => filled.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    filled.push_str(rest);
    filled
}

/// A text in the language spoken: `tr!("Hide")`, or with values, each given by the name it has
/// in the text, `tr!("Could not read {file}: {err}", file = path.display(), err)`.
macro_rules! tr {
    ($text:literal) => {
        $crate::language::translated($text)
    };
    ($text:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::language::fill($text, &[$((stringify!($name), &$crate::language::tr!(@ $name $(= $value)?) as &dyn std::fmt::Display)),+])
    };
    (@ $name:ident) => {
        $name
    };
    (@ $name:ident = $value:expr) => {
        $value
    };
}
pub(crate) use tr;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::builtin;
    use crate::params::{AudioChannels, Background, DancerParams, Speed, StoppedMode};
    use crate::screen::Screen;
    use crate::shared::SharedState;
    use crate::vrm::{dance, mmd, model};
    use nih_plug::prelude::{Enum, Param, ParamPtr, Params};
    use nih_plug_egui::egui::{vec2, FontId};
    use std::cell::Cell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    thread_local! {
        /// What [`current`] says in this thread.
        pub static SPOKEN: Cell<Language> = const { Cell::new(Language::English) };
    }

    /// Does something in another language.
    pub fn speaking<T>(language: Language, act: impl FnOnce() -> T) -> T {
        let before = SPOKEN.replace(language);
        let result = act();
        SPOKEN.set(before);
        result
    }

    fn of(locales: &[&str]) -> Language {
        Language::of_locales(locales.iter().map(|&locale| locale.to_owned()))
    }

    #[test]
    fn follows_the_systems_locale() {
        for turkish in ["tr", "tr-TR", "tr_TR", "tr_TR.UTF-8", "TR-tr", "tr-Latn-TR", "tr_CY@euro", "tur"] {
            assert_eq!(of(&[turkish]), Language::Turkish, "{turkish}");
        }
        for english in ["en", "en-US", "en_AG.UTF-8", "eng", "C", "C.UTF-8", "POSIX"] {
            assert_eq!(of(&[english]), Language::English, "{english}");
        }
        // The first language we speak, in the order the user has them.
        assert_eq!(of(&["de-DE", "tr-TR", "en-US"]), Language::Turkish);
        assert_eq!(of(&["de-DE", "en-US", "tr-TR"]), Language::English);
    }

    #[test]
    fn speaks_english_when_the_system_does_not_say() {
        assert_eq!(of(&[]), Language::English);
        for other in ["", "-", "de-DE", "ja_JP.UTF-8", "trv-TW", "?"] {
            assert_eq!(of(&[other]), Language::English, "{other}");
        }
        // Whatever the system this runs on answers, there is a language.
        assert!(Language::ALL.contains(&Language::of_system()));
    }

    #[test]
    fn remembers_the_pick() {
        let dir = std::env::temp_dir().join(format!("fossy-language-{}", std::process::id()));
        let path = dir.join("settings").join("language.json");
        assert_eq!(picked_in(&path), None);
        for language in [Some(Language::Turkish), Some(Language::English), None] {
            save_in(&path, language).unwrap();
            assert_eq!(picked_in(&path), language);
        }
        for damaged in ["", "{", "[]", "{\"language\": \"xx\"}", "{\"language\": 3}", "{}"] {
            std::fs::write(&path, damaged).unwrap();
            assert_eq!(picked_in(&path), None, "{damaged}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fills_in_values() {
        let (file, err) = ("a{err}.png", "not found");
        assert_eq!(tr!("Could not read {file}: {err}", file, err), "Could not read a{err}.png: not found");
        speaking(Language::Turkish, || {
            assert_eq!(tr!("Could not read {file}: {err}", file, err), "a{err}.png okunamadı: not found");
            assert_eq!(tr!("{count} dancers found", count = 3), "3 dansçı bulundu");
            assert_eq!(tr!("Hide"), "Gizle");
            assert_eq!(translated("A dancer of someone's own"), "A dancer of someone's own");
        });
        assert_eq!(tr!("Hide"), "Hide");
        assert_eq!(fill("{a} {b} {a} {", &[("a", &1)]), "1 {b} 1 {");
    }

    #[test]
    fn the_window_has_every_letter() {
        let screen = Screen::new(vec2(100.0, 100.0));
        let names = Language::ALL.map(Language::name);
        for text in names.into_iter().chain(turkish::TEXTS.iter().map(|&(_, text)| text)) {
            // What MMD calls the bone is for those who can read it.
            let letters: String = text.chars().filter(|letter| !"上半身\n".contains(*letter)).collect();
            assert!(screen.ctx.fonts(|fonts| fonts.has_glyphs(&FontId::default(), &letters)), "{text}");
        }
    }

    /// A `tr!` in the sources: where it is, its text, and the names of the values it is given.
    struct Call {
        place: String,
        text: String,
        given: BTreeSet<String>,
    }

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }

    /// The Rust string that starts at the beginning of `source`, and what comes after it.
    fn string(source: &str) -> (String, &str) {
        let mut text = String::new();
        let mut rest = source.strip_prefix('"').expect("a string").chars();
        loop {
            match rest.next().expect("the string ends") {
                '"' => return (text, rest.as_str()),
                '\\' => match rest.next().expect("an escape") {
                    'n' => text.push('\n'),
                    '\n' => rest = rest.as_str().trim_start().chars(),
                    escaped @ ('"' | '\\') => text.push(escaped),
                    other => panic!("\\{other} in {text}"),
                },
                plain => text.push(plain),
            }
        }
    }

    /// The names before the values after the text of a `tr!`, up to its closing bracket.
    fn given(mut source: &str) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let mut depth = 0;
        let mut expects_name = false;
        while let Some(next) = source.chars().next() {
            match next {
                '"' => {
                    source = string(source).1;
                    continue;
                }
                ')' | ']' | '}' if depth == 0 => break,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => expects_name = true,
                _ if expects_name && next.is_alphabetic() => {
                    let end = source.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap();
                    names.insert(source[..end].to_owned());
                    source = &source[end..];
                    expects_name = false;
                    continue;
                }
                _ => {}
            }
            source = &source[next.len_utf8()..];
        }
        names
    }

    fn calls() -> Vec<Call> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        sources(&root, &mut paths);
        let mut calls = Vec::new();
        for path in paths {
            // This file's are examples.
            if path.ends_with("language.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            for (start, call) in source.match_indices("tr!(") {
                let (text, rest) = string(source[start + call.len()..].trim_start());
                let line = source[..start].matches('\n').count() + 1;
                calls.push(Call {
                    place: format!("{}:{line}", path.strip_prefix(&root).unwrap().display()),
                    text,
                    given: given(rest),
                });
            }
        }
        calls
    }

    /// The `{names}` in a text.
    fn named(text: &str) -> BTreeSet<String> {
        text.split('{')
            .skip(1)
            .map(|rest| rest.split_once('}').expect("a closing bracket").0.to_owned())
            .collect()
    }

    /// What is looked up under a name it also has elsewhere: with hosts, or in files.
    fn names() -> Vec<String> {
        let params = DancerParams::new(Arc::new(SharedState::default()));
        let toggles = params.param_map().into_iter().filter_map(|(_, param, _)| match param {
            // SAFETY: the parameters live until the end of this function.
            ParamPtr::BoolParam(param) => Some(unsafe { (*param).name() }.to_owned()),
            _ => None,
        });
        let choices = [
            Speed::variants(),
            StoppedMode::variants(),
            AudioChannels::variants(),
            Background::variants(),
        ];
        toggles
            .chain(choices.concat().into_iter().filter(|name| !name.ends_with('x')).map(str::to_owned))
            .chain([builtin::NAME.to_owned()])
            .chain(builtin::ROW_NAMES.iter().filter(|&&name| name != "Held").map(|&name| name.to_owned()))
            .chain(dance::move_names())
            .chain(model::tests::terms())
            .chain([mmd::TERMS.to_owned()])
            .collect()
    }

    #[test]
    fn every_text_has_its_turkish() {
        let calls = calls();
        assert!(calls.len() > 200, "{} texts found", calls.len());
        let mut turkish = BTreeMap::new();
        for &(english, text) in turkish::TEXTS {
            assert!(turkish.insert(english, text).is_none(), "twice: {english:?}");
        }

        let mut problems = Vec::new();
        for call in &calls {
            if call.given != named(&call.text) {
                problems.push(format!("{}: {:?} is given {:?}", call.place, call.text, call.given));
            }
            if !turkish.contains_key(call.text.as_str()) {
                problems.push(format!("{}: no Turkish for {:?}", call.place, call.text));
            }
        }
        let names = names();
        for name in &names {
            if !turkish.contains_key(name.as_str()) {
                problems.push(format!("no Turkish for the name {name:?}"));
            }
        }
        for (english, text) in turkish {
            if !calls.iter().any(|call| call.text == english) && !names.iter().any(|name| name == english) {
                problems.push(format!("not used any more: {english:?}"));
            }
            if named(english) != named(text) {
                problems.push(format!("{text:?} names other values than {english:?}"));
            }
            if text.trim() != text || text.contains("  ") || text.contains("\n ") || text.contains(" \n") {
                problems.push(format!("stray spaces: {text:?}"));
            }
            let end = english.chars().last().filter(|end| ".…:)".contains(*end));
            if end.is_some_and(|end| !text.ends_with(end)) {
                problems.push(format!("{text:?} ends unlike {english:?}"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
