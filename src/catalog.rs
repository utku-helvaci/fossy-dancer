//! Finding dancers: the built-in dancer, sprite sheets, and VRM and MMD models in the dancer
//! folders; and motion files, which 3D dancers dance as extra moves.

use crate::builtin;
use crate::params::BUILTIN_DANCER;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];
/// VRM models, and MikuMikuDance's PMX and PMD.
const MODEL_EXTENSIONS: [&str; 3] = ["vrm", "pmx", "pmd"];
/// Motions: MikuMikuDance's, VRM animations, and BVH and FBX motion capture.
const MOTION_EXTENSIONS: [&str; 4] = ["vmd", "vrma", "bvh", "fbx"];
/// MMD models come with their textures in their folder; those are not sprite sheets.
const MMD_EXTENSIONS: [&str; 2] = ["pmx", "pmd"];
/// How many levels of subfolders of a dancer folder are searched.
const MAX_SCAN_DEPTH: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Builtin,
    Sheet,
    Model,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DancerEntry {
    /// What a project stores: [`BUILTIN_DANCER`], a sheet's file name without extension, or a
    /// model's file name with its extension, like `Name.vrm` (so `Name.png` and `Name.vrm` can
    /// coexist).
    pub id: String,
    /// The image or model file, or `None` for the built-in dancer.
    pub path: Option<PathBuf>,
}

impl DancerEntry {
    pub fn builtin() -> Self {
        Self {
            id: BUILTIN_DANCER.to_owned(),
            path: None,
        }
    }

    pub fn kind(&self) -> Kind {
        kind_of(&self.id)
    }

    pub fn label(&self) -> String {
        match self.kind() {
            Kind::Builtin => builtin::NAME.to_owned(),
            Kind::Sheet => self.id.replace('_', " "),
            Kind::Model => format!("{} (3D)", model_stem(&self.id).replace('_', " ")),
        }
    }
}

/// What kind of dancer an id names, without looking at the disk.
pub fn kind_of(id: &str) -> Kind {
    if id == BUILTIN_DANCER {
        Kind::Builtin
    } else if has_extension(Path::new(id), &MODEL_EXTENSIONS) {
        Kind::Model
    } else {
        Kind::Sheet
    }
}

/// A model id without its extension.
fn model_stem(id: &str) -> &str {
    Path::new(id)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(id)
}

/// Fossy Dancer's own folder for the current user: `$XDG_DATA_HOME/fossy-dancer` (usually
/// `~/.local/share/fossy-dancer`) on Linux, `%APPDATA%\Fossy Dancer` on Windows,
/// `~/Library/Application Support/Fossy Dancer` on macOS.
pub fn app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        absolute_env_dir("APPDATA")
            .or_else(|| absolute_env_dir("USERPROFILE").map(|home| home.join("AppData\\Roaming")))
            .unwrap_or_else(std::env::temp_dir)
            .join("Fossy Dancer")
    }
    #[cfg(target_os = "macos")]
    {
        absolute_env_dir("HOME")
            .map(|home| home.join("Library/Application Support"))
            .unwrap_or_else(std::env::temp_dir)
            .join("Fossy Dancer")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        absolute_env_dir("XDG_DATA_HOME")
            .or_else(|| absolute_env_dir("HOME").map(|home| home.join(".local/share")))
            .unwrap_or_else(std::env::temp_dir)
            .join("fossy-dancer")
    }
}

/// The folder that the install scripts copy dancers into, and that "Open dancer folder" opens:
/// `dancers` in [`app_data_dir`].
pub fn user_dancer_dir() -> PathBuf {
    app_data_dir().join("dancers")
}

/// Folders shared by all users: `fossy-dancer/dancers` in each folder of `$XDG_DATA_DIRS` (by
/// default `/usr/local/share` and `/usr/share`) on Linux, `%PROGRAMDATA%\Fossy Dancer\dancers` on
/// Windows, `/Library/Application Support/Fossy Dancer/dancers` on macOS.
fn system_dancer_dirs() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        absolute_env_dir("PROGRAMDATA")
            .map(|dir| dir.join("Fossy Dancer").join("dancers"))
            .into_iter()
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from("/Library/Application Support/Fossy Dancer/dancers")]
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let data_dirs = std::env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        std::env::split_paths(&data_dirs)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("fossy-dancer").join("dancers"))
            .collect()
    }
}

fn absolute_env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Folders searched for dancers, in priority order: those listed in `$FOSSY_DANCER_PATH`
/// (separated by `:`, or `;` on Windows), then [`user_dancer_dir`], then the shared folders.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("FOSSY_DANCER_PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default();
    dirs.push(user_dancer_dir());
    dirs.extend(system_dancer_dirs());
    dirs
}

/// The built-in dancer followed by every sprite sheet and model in the search folders.
pub fn scan() -> Vec<DancerEntry> {
    scan_dirs(&search_dirs())
}

/// The entry with this id, if the dancer folders have it.
pub fn find(id: &str) -> Option<DancerEntry> {
    if id == BUILTIN_DANCER {
        return Some(DancerEntry::builtin());
    }
    scan().into_iter().find(|entry| entry.id == id)
}

/// When two dancers have the same id, the one found first wins, so projects always pick the
/// same file.
pub fn scan_dirs(dirs: &[PathBuf]) -> Vec<DancerEntry> {
    let mut entries = vec![DancerEntry::builtin()];
    let mut seen = HashSet::new();
    for dir in dirs {
        let mut files = Vec::new();
        collect_dancers(dir, 0, &mut files);
        files.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());

        for path in files {
            let Some(id) = id_for(&path) else {
                continue;
            };
            if id != BUILTIN_DANCER && seen.insert(id.clone()) {
                entries.push(DancerEntry {
                    id,
                    path: Some(path),
                });
            }
        }
    }

    entries
}

fn id_for(path: &Path) -> Option<String> {
    if has_extension(path, &MODEL_EXTENSIONS) {
        let stem = path.file_stem()?.to_str()?;
        let extension = path.extension()?.to_str()?.to_lowercase();
        Some(format!("{stem}.{extension}"))
    } else {
        Some(path.file_stem()?.to_str()?.to_owned())
    }
}

fn collect_dancers(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let entries: Vec<PathBuf> = read_dir
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .collect();

    // A folder with an MMD model holds its textures, not sprite sheets.
    let models_only = entries
        .iter()
        .any(|path| path.is_file() && has_extension(path, &MMD_EXTENSIONS));
    for path in entries {
        if path.is_dir() {
            if depth < MAX_SCAN_DEPTH && !models_only {
                collect_dancers(&path, depth + 1, files);
            }
        } else if has_extension(&path, &MODEL_EXTENSIONS) || (!models_only && has_extension(&path, &IMAGE_EXTENSIONS)) {
            files.push(path);
        }
    }
}

/// Motion files in the dancer folders, sorted by name. Of two with the same name, the one found
/// first wins.
pub fn motion_files() -> Vec<PathBuf> {
    motion_files_in(&search_dirs())
}

fn motion_files_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut seen = HashSet::new();
    for dir in dirs {
        let mut files = Vec::new();
        collect_motions(dir, 0, &mut files);
        files.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
        for path in files {
            let name = path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase());
            if name.is_some_and(|name| seen.insert(name)) {
                found.push(path);
            }
        }
    }
    found.sort_by_cached_key(|path| path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()));
    found
}

/// The move name of a motion file: its name without the extension.
pub fn motion_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().replace('_', " "))
        .unwrap_or_default()
}

fn collect_motions(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                collect_motions(&path, depth + 1, files);
            }
        } else if has_extension(&path, &MOTION_EXTENSIONS) {
            files.push(path);
        }
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| extensions.iter().any(|known| ext.eq_ignore_ascii_case(known)))
}

/// The path with the home folder shortened to `~` (on Windows, the full path).
pub fn display_path(path: &Path) -> String {
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if let Some(relative) = home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
            return format!("~/{}", relative.display());
        }
    }
    path.display().to_string()
}

/// Shows a folder in the system's file manager, creating it first if needed.
pub fn open_folder(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("Could not create {}: {err}", dir.display()))?;

    #[cfg(windows)]
    let opener = "explorer";
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(not(any(windows, target_os = "macos")))]
    let opener = "xdg-open";

    match std::process::Command::new(opener).arg(dir).spawn() {
        // Reap the child so it does not linger as a zombie.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            Ok(())
        }
        Err(err) => Err(format!("Could not open {}: {err}", dir.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;

    #[test]
    fn scans_nested_folders_and_tells_sheets_from_models() {
        let root = std::env::temp_dir().join(format!("fossy-dancer-catalog-{}", std::process::id()));
        let nested = root.join("SpinBird");
        std::fs::create_dir_all(&nested).unwrap();
        RgbaImage::new(16, 2).save(nested.join("SpinBird.png")).unwrap();
        std::fs::write(nested.join("SpinBird.TXT"), "Spin\r\nHeld").unwrap();
        RgbaImage::new(16, 1).save(root.join("Other.png")).unwrap();
        std::fs::write(root.join("Other.VRM"), "not really a model").unwrap();
        std::fs::write(root.join("notes.md"), "not a dancer").unwrap();

        let entries = scan_dirs(&[root.clone(), root.clone()]);
        let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, vec![BUILTIN_DANCER, "Other", "Other.vrm", "SpinBird"]);
        let kinds: Vec<Kind> = entries.iter().map(DancerEntry::kind).collect();
        assert_eq!(kinds, vec![Kind::Builtin, Kind::Sheet, Kind::Model, Kind::Sheet]);
        assert_eq!(entries[2].label(), "Other (3D)");

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn ids_tell_their_kind() {
        assert_eq!(kind_of(BUILTIN_DANCER), Kind::Builtin);
        assert_eq!(kind_of("FL Chan HD"), Kind::Sheet);
        assert_eq!(kind_of("Seed-san.vrm"), Kind::Model);
        assert_eq!(kind_of("Shouty.VRM"), Kind::Model);
        assert_eq!(kind_of("Gene.pmx"), Kind::Model);
        assert_eq!(kind_of("miku_v2.PMD"), Kind::Model);
    }

    #[test]
    fn mmd_folders_give_their_model_and_motions_but_not_their_textures() {
        let root = std::env::temp_dir().join(format!("fossy-dancer-mmd-{}", std::process::id()));
        let folder = root.join("Gene");
        std::fs::create_dir_all(folder.join("tex")).unwrap();
        std::fs::create_dir_all(root.join("motions")).unwrap();
        std::fs::write(folder.join("Gene.PMX"), "PMX ").unwrap();
        RgbaImage::new(4, 4).save(folder.join("face.png")).unwrap();
        RgbaImage::new(4, 4).save(folder.join("tex").join("hair.png")).unwrap();
        std::fs::write(folder.join("tex").join("wave.vmd"), "").unwrap();
        std::fs::write(root.join("motions").join("Shuffle_128bpm.vmd"), "").unwrap();
        std::fs::write(root.join("motions").join("camera.VMD"), "").unwrap();

        let ids: Vec<String> = scan_dirs(&[root.clone()]).into_iter().map(|entry| entry.id).collect();
        assert_eq!(ids, [BUILTIN_DANCER, "Gene.pmx"]);
        let names: Vec<String> = motion_files_in(&[root.clone()]).iter().map(|path| motion_name(path)).collect();
        assert_eq!(names, ["camera", "Shuffle 128bpm", "wave"]);

        std::fs::remove_dir_all(&root).unwrap();
    }
}
