//! Finding, reading and slicing Fruity Dance-style sprite sheets.
//!
//! A sheet is an image eight cells wide with one row per animation, and every cell has the same
//! size. A text file with the same name lists one row name per line. A last row named "Held" is the
//! animation played while the dancer is held with the mouse; every other row is a dance move.

use crate::builtin;
use crate::params::BUILTIN_DANCER;
use image::{imageops, RgbaImage};
use nih_plug_egui::egui::ColorImage;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FRAMES_PER_ROW: usize = 8;

/// Larger cells are scaled down while loading, to bound memory use and texture uploads.
const MAX_CELL_SIDE: u32 = 512;
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];
/// How many levels of subfolders of a dancer folder are searched.
const MAX_SCAN_DEPTH: usize = 2;
/// Cell proportions of Fruity Dance's own sheets (110x128 and 220x256), used to guess the row
/// count of a sheet that comes without a text file.
const TYPICAL_CELL_ASPECT: f64 = 1.16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetEntry {
    /// What a project stores: the image's file name without extension, or [`BUILTIN_DANCER`].
    pub id: String,
    /// The image file, or `None` for the built-in dancer.
    pub path: Option<PathBuf>,
}

impl SheetEntry {
    pub fn builtin() -> Self {
        Self {
            id: BUILTIN_DANCER.to_owned(),
            path: None,
        }
    }

    pub fn label(&self) -> String {
        match self.path {
            None => builtin::NAME.to_owned(),
            Some(_) => self.id.replace('_', " "),
        }
    }
}

pub struct Row {
    pub name: String,
    pub frames: Vec<Arc<ColorImage>>,
}

pub struct DecodedSheet {
    pub id: String,
    pub rows: Vec<Row>,
    /// The row played while the dancer is held with the mouse.
    pub held_row: Option<usize>,
    /// The rows that are dance moves (all but the held row), in sheet order. Never empty.
    pub move_rows: Vec<usize>,
    /// Something worth telling the user about how the sheet was read.
    pub warning: Option<String>,
}

impl DecodedSheet {
    pub fn move_names(&self) -> Vec<String> {
        self.move_rows
            .iter()
            .map(|&row| self.rows[row].name.clone())
            .collect()
    }
}

/// The folder that `scripts/install.sh` copies dancers into:
/// `$XDG_DATA_HOME/fruity-dancer/dancers`, usually `~/.local/share/fruity-dancer/dancers`.
pub fn user_dancer_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir)
        .join("fruity-dancer")
        .join("dancers")
}

/// Folders searched for sprite sheets, in priority order: those listed in `$FRUITY_DANCER_PATH`
/// (separated by `:`), then [`user_dancer_dir`], then `fruity-dancer/dancers` in the system data
/// folders (`$XDG_DATA_DIRS`, by default `/usr/local/share` and `/usr/share`).
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("FRUITY_DANCER_PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default();
    dirs.push(user_dancer_dir());

    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        std::env::split_paths(&data_dirs)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("fruity-dancer").join("dancers")),
    );
    dirs
}

/// The built-in dancer followed by every sprite sheet in the search folders.
pub fn scan() -> Vec<SheetEntry> {
    scan_dirs(&search_dirs())
}

/// When two sheets have the same name, the one found first wins, so projects always pick the
/// same file.
fn scan_dirs(dirs: &[PathBuf]) -> Vec<SheetEntry> {
    let mut entries = vec![SheetEntry::builtin()];
    let mut seen = HashSet::new();
    for dir in dirs {
        let mut images = Vec::new();
        collect_images(dir, 0, &mut images);
        images.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());

        for path in images {
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if id != BUILTIN_DANCER && seen.insert(id.to_owned()) {
                entries.push(SheetEntry {
                    id: id.to_owned(),
                    path: Some(path),
                });
            }
        }
    }

    entries
}

fn collect_images(dir: &Path, depth: usize, images: &mut Vec<PathBuf>) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in read_dir.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }

        let path = entry.path();
        if path.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                collect_images(&path, depth + 1, images);
            }
        } else if has_image_extension(&path) {
            images.push(path);
        }
    }
}

fn has_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// The dance move names of a dancer, from its text file alone (the image is not decoded).
pub fn move_names(id: &str) -> Vec<String> {
    let names = if id == BUILTIN_DANCER {
        builtin::ROW_NAMES.iter().map(|&name| name.to_owned()).collect()
    } else {
        scan()
            .into_iter()
            .find(|entry| entry.id == id)
            .and_then(|entry| entry.path)
            .and_then(|path| read_row_names(&path))
            .unwrap_or_default()
    };

    let (_, move_rows) = classify_rows(&names);
    move_rows.into_iter().map(|row| names[row].clone()).collect()
}

/// Decodes and slices a sheet. Slow for big images: call it off the GUI thread.
pub fn load(entry: &SheetEntry) -> Result<DecodedSheet, String> {
    match &entry.path {
        None => {
            let (image, names) = builtin::sheet();
            let layout = Layout::new(image.width(), image.height(), Some(names))?;
            Ok(slice(&entry.id, &image, layout))
        }
        Some(path) => {
            let image = image::open(path)
                .map_err(|err| format!("Could not read {}: {err}", path.display()))?
                .into_rgba8();
            let layout = Layout::new(image.width(), image.height(), read_row_names(path))?;
            Ok(slice(&entry.id, &image, layout))
        }
    }
}

/// The text file with the image's name, matched case-insensitively (`Dance.png` + `Dance.TXT`).
fn sidecar_path(image: &Path) -> Option<PathBuf> {
    let exact = image.with_extension("txt");
    if exact.is_file() {
        return Some(exact);
    }

    let stem = image.file_stem()?;
    std::fs::read_dir(image.parent()?)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_stem() == Some(stem)
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        })
}

fn read_row_names(image: &Path) -> Option<Vec<String>> {
    let bytes = std::fs::read(sidecar_path(image)?).ok()?;
    Some(parse_row_names(&bytes))
}

/// One name per non-empty line. Sheets made on Windows often use CRLF line endings, a byte order
/// mark or a legacy code page, so all of those are accepted.
fn parse_row_names(bytes: &[u8]) -> Vec<String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        // Latin-1: every byte is a code point.
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    };

    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Splits rows into the held row, if the last row is named like one, and the dance moves.
fn classify_rows(names: &[String]) -> (Option<usize>, Vec<usize>) {
    let held_row = names
        .len()
        .checked_sub(1)
        .filter(|&last| last > 0 && is_held_name(&names[last]));
    let move_rows = (0..names.len()).filter(|&row| Some(row) != held_row).collect();
    (held_row, move_rows)
}

fn is_held_name(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    name == "held" || name == "hold" || name.starts_with("held ")
}

#[derive(Debug)]
struct Layout {
    cell_width: u32,
    cell_height: u32,
    names: Vec<String>,
    warning: Option<String>,
}

impl Layout {
    fn new(width: u32, height: u32, names: Option<Vec<String>>) -> Result<Self, String> {
        let cell_width = width / FRAMES_PER_ROW as u32;
        if cell_width == 0 || height == 0 {
            return Err(format!(
                "The image is {width}x{height} pixels, too small for a sheet of {FRAMES_PER_ROW} \
                 columns"
            ));
        }

        let mut warnings = Vec::new();
        if width % FRAMES_PER_ROW as u32 != 0 {
            warnings.push(format!(
                "its width ({width}) is not a multiple of {FRAMES_PER_ROW}"
            ));
        }

        let names = match names {
            Some(names) if !names.is_empty() && names.len() as u32 <= height => names,
            names => {
                let rows = guess_rows(cell_width, height);
                warnings.push(match names {
                    None => format!("there is no .txt file with row names, so {rows} rows were assumed"),
                    Some(_) => format!("its .txt file has no usable row names, so {rows} rows were assumed"),
                });
                (1..=rows).map(|row| format!("Move {row}")).collect()
            }
        };

        let rows = names.len() as u32;
        if height % rows != 0 {
            warnings.push(format!(
                "its height ({height}) is not a multiple of its {rows} rows"
            ));
        }

        Ok(Self {
            cell_width,
            cell_height: height / rows,
            names,
            warning: (!warnings.is_empty()).then(|| format!("This sheet loaded, but {}.", warnings.join("; "))),
        })
    }
}

/// Picks the row count that divides the height into cells closest to Fruity Dance's proportions.
fn guess_rows(cell_width: u32, height: u32) -> u32 {
    let mismatch = |rows: u32| {
        let aspect = f64::from(height / rows) / f64::from(cell_width);
        (aspect / TYPICAL_CELL_ASPECT).ln().abs()
    };

    (1..=height.min(64))
        .filter(|rows| height % rows == 0)
        .min_by(|&a, &b| mismatch(a).total_cmp(&mismatch(b)))
        .unwrap_or(1)
}

fn slice(id: &str, image: &RgbaImage, layout: Layout) -> DecodedSheet {
    let Layout {
        cell_width,
        cell_height,
        names,
        warning,
    } = layout;

    let scale = (f64::from(MAX_CELL_SIDE) / f64::from(cell_width.max(cell_height))).min(1.0);
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    let (out_width, out_height) = (scaled(cell_width), scaled(cell_height));

    let (held_row, move_rows) = classify_rows(&names);
    let rows = names
        .into_iter()
        .enumerate()
        .map(|(row, name)| {
            let frames = (0..FRAMES_PER_ROW as u32)
                .map(|column| {
                    let mut cell = imageops::crop_imm(
                        image,
                        column * cell_width,
                        row as u32 * cell_height,
                        cell_width,
                        cell_height,
                    )
                    .to_image();
                    if scale < 1.0 {
                        cell = imageops::resize(
                            &cell,
                            out_width,
                            out_height,
                            imageops::FilterType::Triangle,
                        );
                    }

                    Arc::new(ColorImage::from_rgba_unmultiplied(
                        [cell.width() as usize, cell.height() as usize],
                        cell.as_raw(),
                    ))
                })
                .collect();

            Row { name, frames }
        })
        .collect();

    DecodedSheet {
        id: id.to_owned(),
        rows,
        held_row,
        move_rows,
        warning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn parses_windows_text_files() {
        let text = b"\xef\xbb\xbfWaiting\r\nStepping\r\n\r\n  Held  ";
        assert_eq!(parse_row_names(text), names(&["Waiting", "Stepping", "Held"]));

        let latin1 = b"Caf\xe9\nHeld\n";
        assert_eq!(parse_row_names(latin1), names(&["Caf\u{e9}", "Held"]));
    }

    #[test]
    fn only_a_last_row_named_held_is_the_held_row() {
        assert_eq!(
            classify_rows(&names(&["Spin", "HELD"])),
            (Some(1), vec![0])
        );
        assert_eq!(
            classify_rows(&names(&["Held", "Spin"])),
            (None, vec![0, 1])
        );
        assert_eq!(classify_rows(&names(&["Wave", "hold"])), (Some(1), vec![0]));
        // A sheet whose only row is the held row still needs a move to show.
        assert_eq!(classify_rows(&names(&["Held"])), (None, vec![0]));
        assert_eq!(classify_rows(&[]), (None, vec![]));
    }

    #[test]
    fn row_names_decide_the_cell_height() {
        let layout = Layout::new(800, 1200, Some(names(&["A", "B", "C", "D", "E", "F", "G", "Held"])))
            .unwrap();
        assert_eq!((layout.cell_width, layout.cell_height), (100, 150));
        assert!(layout.warning.is_none());
    }

    #[test]
    fn guesses_rows_without_a_text_file() {
        // FL Chan HD: 220x256 cells in 10 rows.
        assert_eq!(guess_rows(220, 2560), 10);
        // Square 100x100 cells in 4 rows.
        assert_eq!(guess_rows(100, 400), 4);

        let layout = Layout::new(1760, 2560, None).unwrap();
        assert_eq!(layout.names.len(), 10);
        assert!(layout.warning.is_some());
    }

    #[test]
    fn rejects_images_narrower_than_eight_pixels() {
        assert!(Layout::new(7, 100, None).is_err());
    }

    #[test]
    fn slices_cells_in_reading_order() {
        let (cell_width, cell_height) = (4, 5);
        let image = RgbaImage::from_fn(cell_width * 8, cell_height * 3, |x, y| {
            image::Rgba([(x / cell_width) as u8, (y / cell_height) as u8, 0, 255])
        });
        let layout = Layout::new(image.width(), image.height(), Some(names(&["A", "B", "Held"])))
            .unwrap();
        let sheet = slice("test", &image, layout);

        assert_eq!(sheet.rows.len(), 3);
        assert_eq!(sheet.held_row, Some(2));
        assert_eq!(sheet.move_rows, vec![0, 1]);
        let cell = &sheet.rows[1].frames[6];
        assert_eq!(cell.size, [4, 5]);
        assert_eq!(cell.pixels[0].r(), 6);
        assert_eq!(cell.pixels[0].g(), 1);
    }

    #[test]
    fn scales_down_huge_cells() {
        let image = RgbaImage::new(8 * 1024, 2048);
        let layout = Layout::new(image.width(), image.height(), Some(names(&["Big"]))).unwrap();
        let sheet = slice("big", &image, layout);
        assert_eq!(sheet.rows[0].frames[0].size, [256, 512]);
    }

    #[test]
    fn the_builtin_dancer_loads() {
        let sheet = load(&SheetEntry::builtin()).unwrap();
        assert_eq!(sheet.rows.len(), builtin::ROW_NAMES.len());
        assert_eq!(sheet.held_row, Some(builtin::ROW_NAMES.len() - 1));
        assert!(sheet.warning.is_none());
        assert_eq!(move_names(BUILTIN_DANCER), sheet.move_names());
    }

    /// Checks whatever `scripts/fetch-assets.sh` downloaded. Passes trivially on a fresh clone.
    #[test]
    fn loads_downloaded_sheets() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/dancers");
        for entry in scan_dirs(&[assets]).into_iter().skip(1) {
            let sheet = load(&entry).unwrap_or_else(|err| panic!("{}: {err}", entry.id));
            assert!(sheet.warning.is_none(), "{}: {:?}", entry.id, sheet.warning);
            assert!(!sheet.move_rows.is_empty(), "{}", entry.id);
            assert!(sheet.rows.iter().all(|row| row.frames.len() == FRAMES_PER_ROW));
            let names = sheet.move_names().join(", ");
            eprintln!("{}: {:?} cells, moves: {names}, held: {:?}", entry.id, sheet.rows[0].frames[0].size, sheet.held_row);
        }
    }

    #[test]
    fn scans_nested_folders_and_pairs_text_files() {
        let root = std::env::temp_dir().join(format!("fruity-dancer-test-{}", std::process::id()));
        let nested = root.join("SpinBird");
        std::fs::create_dir_all(&nested).unwrap();
        RgbaImage::new(16, 2).save(nested.join("SpinBird.png")).unwrap();
        std::fs::write(nested.join("SpinBird.TXT"), "Spin\r\nHeld").unwrap();
        RgbaImage::new(16, 1).save(root.join("Other.png")).unwrap();
        std::fs::write(root.join("notes.md"), "not a sheet").unwrap();

        let entries = scan_dirs(&[root.clone(), root.clone()]);
        let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, vec![BUILTIN_DANCER, "Other", "SpinBird"]);

        let spin_bird = load(&entries[2]).unwrap();
        assert_eq!(spin_bird.move_names(), names(&["Spin"]));
        assert_eq!(spin_bird.held_row, Some(1));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
