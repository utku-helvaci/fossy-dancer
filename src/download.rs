//! Downloading a podium from a link the user pastes: a model file, or a ZIP archive with one,
//! saved into the user's podium folder. The request carries nothing but the usual headers.

use crate::archive;
use crate::catalog::{self, PODIUM_EXTENSIONS};
use crate::language::tr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(300);
/// Refuse downloads larger than this.
const MAX_DOWNLOAD: u64 = 512 << 20;
/// Which model to pick from an archive with several, best first.
const PREFERRED: [&str; 6] = ["glb", "gltf", "vrm", "pmx", "pmd", "obj"];

/// A download running on a background thread.
pub struct Download {
    result: Arc<Mutex<Option<Result<String, String>>>>,
}

impl Download {
    /// Starts downloading `link` into the user's podium folder.
    pub fn start(link: &str) -> Self {
        let result = Arc::new(Mutex::new(None));
        let slot = result.clone();
        let owned = link.trim().to_owned();
        let spawned = std::thread::Builder::new()
            .name(String::from("fossy-dancer-download"))
            .spawn(move || {
                let outcome = fetch_into(&owned, &catalog::user_podium_dir());
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(outcome);
                }
            });
        if let Err(err) = spawned {
            if let Ok(mut slot) = result.lock() {
                *slot = Some(Err(tr!("Could not start the download: {err}", err)));
            }
        }
        Self { result }
    }

    /// Once done: the new podium's id, or what went wrong.
    pub fn finished(&self) -> Option<Result<String, String>> {
        self.result.lock().ok()?.take()
    }
}

fn fetch_into(link: &str, dir: &Path) -> Result<String, String> {
    if !(link.starts_with("https://") || link.starts_with("http://")) {
        return Err(tr!("Paste a link that starts with https://").to_owned());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("fossy-dancer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut response = agent.get(link).call().map_err(|err| tr!("Could not download it: {err}", err))?;
    let final_link = ureq::ResponseExt::get_uri(&response).to_string();
    let disposition = response
        .headers()
        .get("content-disposition")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .map_err(|err| tr!("Could not download it: {err}", err))?;
    save(&bytes, &file_name(disposition.as_deref(), &final_link), dir)
}

/// Saves downloaded bytes in `dir` as a podium, unpacking archives, and returns its id.
fn save(bytes: &[u8], name: &str, dir: &Path) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|err| tr!("Could not create {file}: {err}", file = dir.display(), err))?;
    let stem = Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| String::from("podium"));

    if archive::is_zip(bytes) {
        let folder = unused(dir, &stem, None);
        let written = archive::extract_zip(bytes, &folder)?;
        let mut models: Vec<&PathBuf> = written.iter().filter(|path| extension_of(path).is_some()).collect();
        models.sort_by_key(|path| {
            let rank = extension_of(path).and_then(|ext| PREFERRED.iter().position(|known| *known == ext));
            (rank, path.components().count(), path.to_string_lossy().to_lowercase())
        });
        let Some(model) = models.first() else {
            let _ = std::fs::remove_dir_all(&folder);
            return Err(tr!("The archive has no model in it: no .glb, .gltf, .vrm, .obj, .pmx or .pmd file").to_owned());
        };
        return Ok(id_in(dir, model));
    }

    let extension = extension_of(Path::new(name)).or_else(|| sniff(bytes)).ok_or_else(|| {
        tr!("This is not a model Fossy Dancer reads: give a .glb, .gltf, .vrm, .obj, .pmx or .pmd file, or a .zip with one").to_owned()
    })?;
    if extension == "gltf" && needs_other_files(bytes) {
        return Err(tr!(
            "This glTF file keeps its data in other files. Download the archive (.zip) with all of them instead."
        )
        .to_owned());
    }
    let path = unused(dir, &stem, Some(extension));
    std::fs::write(&path, bytes).map_err(|err| tr!("Could not save {file}: {err}", file = path.display(), err))?;
    Ok(id_in(dir, &path))
}

/// The podium extension of a path, in lower case, if it has one.
fn extension_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    PODIUM_EXTENSIONS.iter().copied().find(|known| *known == extension)
}

/// What kind of model the bytes are, for files whose name does not say.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"glTF") {
        return Some("glb");
    }
    if bytes.starts_with(b"PMX ") {
        return Some("pmx");
    }
    if bytes.starts_with(b"Pmd") {
        return Some("pmd");
    }
    let text = std::str::from_utf8(&bytes[..bytes.len().min(64 << 10)]).ok()?;
    if text.trim_start().starts_with('{') && text.contains("\"asset\"") {
        return Some("gltf");
    }
    let has = |start: &str| text.lines().any(|line| line.trim_start().starts_with(start));
    (has("v ") && has("f ")).then_some("obj")
}

/// Whether a glTF file refers to buffers or images in files of their own.
fn needs_other_files(bytes: &[u8]) -> bool {
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    ["buffers", "images"].iter().any(|list| {
        json[*list].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| item["uri"].as_str().is_some_and(|uri| !uri.starts_with("data:")))
        })
    })
}

/// A file name for a download: from the server's Content-Disposition header if it gives one,
/// else from the link, made safe to use as a file name.
fn file_name(disposition: Option<&str>, link: &str) -> String {
    let from_header = disposition.and_then(|header| {
        let parts: Vec<&str> = header.split(';').map(str::trim).collect();
        let extended = parts.iter().find_map(|part| part.strip_prefix("filename*=")).and_then(|value| {
            let (_, encoded) = value.split_once("''")?;
            Some(percent_decode(encoded.trim_matches('"')))
        });
        extended.or_else(|| {
            parts
                .iter()
                .find_map(|part| part.strip_prefix("filename="))
                .map(|value| value.trim_matches('"').to_owned())
        })
    });
    let from_link = || {
        let path = link.split(['?', '#']).next().unwrap_or_default();
        let path = path.split_once("://").map_or(path, |(_, rest)| rest.split_once('/').map_or("", |(_, path)| path));
        percent_decode(path.rsplit('/').next().unwrap_or_default())
    };
    let name = from_header.unwrap_or_else(from_link);
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = name
        .chars()
        .map(|character| if character.is_control() || "<>:\"|?*".contains(character) { '_' } else { character })
        .take(100)
        .collect();
    let cleaned = cleaned.trim_matches(|character: char| character == '.' || character.is_whitespace());
    if cleaned.is_empty() {
        String::from("podium")
    } else {
        cleaned.to_owned()
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Some(value) = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(if bytes[index] == b'+' { b' ' } else { bytes[index] });
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A path in `dir` for `stem` (with `extension`) that nothing uses yet.
fn unused(dir: &Path, stem: &str, extension: Option<&str>) -> PathBuf {
    let name = |number: usize| {
        let stem = if number == 1 { stem.to_owned() } else { format!("{stem} {number}") };
        match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => stem,
        }
    };
    (1..)
        .map(|number| dir.join(name(number)))
        .find(|path| !path.exists())
        .expect("some number is free")
}

/// The podium id of a file in a podium folder.
fn id_in(dir: &Path, path: &Path) -> String {
    path.strip_prefix(dir)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_header_or_the_link_and_are_safe() {
        assert_eq!(file_name(None, "https://example.com/files/Neon%20Stage.zip?raw=1"), "Neon Stage.zip");
        assert_eq!(file_name(Some("attachment; filename=\"stage.glb\""), "https://example.com/download/42"), "stage.glb");
        assert_eq!(
            file_name(Some("attachment; filename=\"x.glb\"; filename*=UTF-8''%E3%81%8A%E7%AB%8B%E3%81%A1%E5%8F%B0.zip"), "https://example.com/d"),
            "お立ち台.zip"
        );
        assert_eq!(file_name(Some("attachment; filename=\"../../evil.glb\""), "https://example.com/"), "evil.glb");
        assert_eq!(file_name(None, "https://example.com/"), "podium");
        assert_eq!(file_name(None, "https://example.com/a/b:c?.glb"), "b_c");
    }

    #[test]
    fn files_and_archives_become_podiums() {
        let dir = std::env::temp_dir().join(format!("fossy-download-{}", std::process::id()));
        let glb = include_bytes!("../resources/podium.glb").to_vec();

        // A model file, named by the link or recognized by its content, never overwriting.
        assert_eq!(save(&glb, "Round.glb", &dir).unwrap(), "Round.glb");
        assert_eq!(save(&glb, "Round.glb", &dir).unwrap(), "Round 2.glb");
        assert_eq!(save(&glb, "download", &dir).unwrap(), "download.glb");
        assert!(save(b"<html>not found</html>", "page.html", &dir).is_err());
        let split = br#"{"asset": {"version": "2.0"}, "buffers": [{"uri": "scene.bin", "byteLength": 4}]}"#;
        assert!(save(split, "scene.gltf", &dir).unwrap_err().contains("archive"));

        // An archive unpacks into a folder of its own; its best model is the podium.
        let archive = crate::archive::tests::zip(
            &[("Neon/textures/floor.png", b"png"), ("Neon/scene.gltf", b"{}"), ("Neon/extra/preview.obj", b"v 0 0 0")],
            true,
        );
        assert_eq!(save(&archive, "Neon Stage.zip", &dir).unwrap(), "Neon Stage/Neon/scene.gltf");
        assert!(dir.join("Neon Stage").join("Neon").join("textures").join("floor.png").is_file());
        let empty = crate::archive::tests::zip(&[("readme.txt", b"hi")], false);
        assert!(save(&empty, "nothing.zip", &dir).is_err());
        assert!(!dir.join("nothing").exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Downloads `FOSSY_DOWNLOAD_URL` into a scratch folder and loads it as a podium. Run it with
    /// `FOSSY_DOWNLOAD_URL=https://… cargo test --lib downloads_a_link -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn downloads_a_link() {
        let link = std::env::var("FOSSY_DOWNLOAD_URL").expect("set FOSSY_DOWNLOAD_URL");
        let dir = std::env::temp_dir().join(format!("fossy-download-web-{}", std::process::id()));
        let id = fetch_into(&link, &dir).unwrap();
        let model = crate::vrm::Model::load_prop(&dir.join(&id), &id).unwrap();
        let podium = crate::podium::Podium::new(&id, model).unwrap();
        eprintln!("{link} became {id}, {:?} on the stage", podium.bounds);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_web_links_are_followed() {
        let dir = std::env::temp_dir();
        assert!(fetch_into("file:///etc/passwd", &dir).is_err());
        assert!(fetch_into("ftp://example.com/x.glb", &dir).is_err());
    }
}
