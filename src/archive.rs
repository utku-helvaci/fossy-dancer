//! Reading ZIP archives, which downloaded models often come in: stored and deflated files,
//! checked against their CRC-32, extracted only inside the folder meant for them.
//!
//! File names marked as UTF-8 are read as such; others are ASCII, or Shift-JIS when that is what
//! they decode as (archives of MMD models usually come from Japanese systems), or else CP437.

use crate::language::tr;
use std::path::{Path, PathBuf};

const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const DIRECTORY_ENTRY: u32 = 0x0201_4b50;
const LOCAL_HEADER: u32 = 0x0403_4b50;
/// Refuse archives that would unpack into more than this.
const MAX_TOTAL_SIZE: u64 = 1 << 30;
const MAX_ENTRIES: usize = 20_000;

/// A file in an archive.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its path in the archive, with `/` between folders.
    pub name: String,
    pub data: Vec<u8>,
}

/// Whether the bytes look like a ZIP archive.
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, String> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| tr!("The archive is truncated").to_owned())
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| tr!("The archive is truncated").to_owned())
}

/// The files in a ZIP archive (folders left out).
pub fn read_zip(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    // The directory's end record sits at the end, before a comment of up to 64 KiB.
    let search_from = bytes.len().saturating_sub(22 + 0xFFFF);
    let end = (search_from..bytes.len().saturating_sub(21))
        .rev()
        .find(|&at| u32_at(bytes, at) == Ok(END_OF_DIRECTORY))
        .ok_or_else(|| tr!("This is not a ZIP archive, or it is broken"))?;
    let count = usize::from(u16_at(bytes, end + 10)?);
    let directory = u32_at(bytes, end + 16)?;
    if count == 0xFFFF || directory == 0xFFFF_FFFF {
        return Err(tr!("ZIP64 archives are not supported").to_owned());
    }
    if count > MAX_ENTRIES {
        return Err(tr!("The archive has too many files").to_owned());
    }

    let mut entries = Vec::new();
    let mut total = 0u64;
    let mut at = directory as usize;
    for _ in 0..count {
        if u32_at(bytes, at)? != DIRECTORY_ENTRY {
            return Err(tr!("The archive's directory is broken").to_owned());
        }
        let flags = u16_at(bytes, at + 8)?;
        let method = u16_at(bytes, at + 10)?;
        let crc = u32_at(bytes, at + 16)?;
        let compressed = u32_at(bytes, at + 20)? as usize;
        let size = u64::from(u32_at(bytes, at + 24)?);
        let name_length = usize::from(u16_at(bytes, at + 28)?);
        let extra_length = usize::from(u16_at(bytes, at + 30)?);
        let comment_length = usize::from(u16_at(bytes, at + 32)?);
        let local = u32_at(bytes, at + 42)? as usize;
        let raw_name = bytes.get(at + 46..at + 46 + name_length).ok_or_else(|| tr!("The archive is truncated"))?;
        at += 46 + name_length + extra_length + comment_length;

        let name = decode_name(raw_name, flags & 0x800 != 0);
        if name.ends_with('/') || name.ends_with('\\') {
            continue;
        }
        if flags & 1 != 0 {
            return Err(tr!("{name} in the archive is encrypted", name));
        }
        total += size;
        if total > MAX_TOTAL_SIZE {
            return Err(tr!("The archive unpacks to more than 1 GiB").to_owned());
        }

        if u32_at(bytes, local)? != LOCAL_HEADER {
            return Err(tr!("{name} in the archive is broken", name));
        }
        let start = local + 30 + usize::from(u16_at(bytes, local + 26)?) + usize::from(u16_at(bytes, local + 28)?);
        let packed = start
            .checked_add(compressed)
            .and_then(|end| bytes.get(start..end))
            .ok_or_else(|| tr!("{name} in the archive is truncated", name))?;
        let data = match method {
            0 => packed.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, size as usize)
                .map_err(|_| tr!("{name} in the archive is broken", name))?,
            other => return Err(tr!("{name} in the archive is packed in a way not supported ({method})", name, method = other)),
        };
        if data.len() as u64 != size || crc32(&data) != crc {
            return Err(tr!("{name} in the archive is damaged", name));
        }
        entries.push(Entry { name, data });
    }
    Ok(entries)
}

fn decode_name(raw: &[u8], utf8: bool) -> String {
    if utf8 || raw.is_ascii() {
        return String::from_utf8_lossy(raw).into_owned();
    }
    let (text, _, broken) = encoding_rs::SHIFT_JIS.decode(raw);
    if !broken {
        return text.into_owned();
    }
    // CP437, the format's own: the upper half holds box drawing and accented letters.
    const UPPER: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
    let upper: Vec<char> = UPPER.chars().collect();
    raw.iter()
        .map(|&byte| if byte < 0x80 { char::from(byte) } else { upper[usize::from(byte - 0x80)] })
        .collect()
}

/// A name from an archive as a relative path that stays inside the folder it is extracted to,
/// or `None` for names that would leave it.
pub fn safe_path(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            // Drive letters and other prefixes Windows would honour.
            _ if part.contains(':') => return None,
            _ => path.push(part),
        }
    }
    (!path.as_os_str().is_empty() && !name.starts_with(['/', '\\'])).then_some(path)
}

/// Extracts the files of a ZIP archive into `dir`, and returns the paths written. Files whose
/// names would land outside `dir` are left out.
pub fn extract_zip(bytes: &[u8], dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    for entry in read_zip(bytes)? {
        let Some(relative) = safe_path(&entry.name) else {
            continue;
        };
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| tr!("Could not create {file}: {err}", file = parent.display(), err))?;
        }
        std::fs::write(&path, &entry.data).map_err(|err| tr!("Could not write {file}: {err}", file = path.display(), err))?;
        written.push(path);
    }
    Ok(written)
}

/// The CRC-32 that ZIP archives use.
fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|index| {
            (0..8).fold(index as u32, |crc, _| if crc & 1 != 0 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 })
        })
    });
    !data
        .iter()
        .fold(!0u32, |crc, &byte| table[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a ZIP archive of the files, deflated or stored.
    pub fn zip(files: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for (name, data) in files {
            let packed = if deflate { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
            let offset = out.len() as u32;
            let header = |signature: u32, central: bool| {
                let mut header = Vec::new();
                header.extend_from_slice(&signature.to_le_bytes());
                if central {
                    header.extend_from_slice(&20u16.to_le_bytes());
                }
                header.extend_from_slice(&20u16.to_le_bytes());
                header.extend_from_slice(&0x800u16.to_le_bytes());
                header.extend_from_slice(&(if deflate { 8u16 } else { 0 }).to_le_bytes());
                header.extend_from_slice(&[0; 4]);
                header.extend_from_slice(&crc32(data).to_le_bytes());
                header.extend_from_slice(&(packed.len() as u32).to_le_bytes());
                header.extend_from_slice(&(data.len() as u32).to_le_bytes());
                header.extend_from_slice(&(name.len() as u16).to_le_bytes());
                header.extend_from_slice(&0u16.to_le_bytes());
                if central {
                    // Comment length, disk, internal and external attributes.
                    header.extend_from_slice(&[0; 10]);
                    header.extend_from_slice(&offset.to_le_bytes());
                }
                header.extend_from_slice(name.as_bytes());
                header
            };
            out.extend(header(LOCAL_HEADER, false));
            out.extend(&packed);
            directory.extend(header(DIRECTORY_ENTRY, true));
        }
        let start = out.len() as u32;
        out.extend(&directory);
        out.extend_from_slice(&END_OF_DIRECTORY.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn reads_stored_and_deflated_files() {
        for deflate in [false, true] {
            let archive = zip(&[("stage/scene.gltf", b"{\"asset\": {}}"), ("stage/textures/floor.png", &[7; 300])], deflate);
            assert!(is_zip(&archive));
            let entries = read_zip(&archive).unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].name, "stage/scene.gltf");
            assert_eq!(entries[1].data, vec![7; 300]);
        }
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn damaged_archives_are_refused() {
        let mut archive = zip(&[("a.obj", b"v 0 0 0")], false);
        let at = archive.windows(7).position(|window| window == b"v 0 0 0").unwrap();
        archive[at] = b'w';
        assert!(read_zip(&archive).unwrap_err().contains("damaged"));
        assert!(read_zip(b"PK\x03\x04 and nothing else").is_err());
        assert!(read_zip(&[]).is_err());
    }

    #[test]
    fn names_that_would_leave_the_folder_are_skipped() {
        assert_eq!(safe_path("stage/scene.gltf"), Some(PathBuf::from("stage").join("scene.gltf")));
        assert_eq!(safe_path("./a\\b.png"), Some(PathBuf::from("a").join("b.png")));
        for bad in ["../evil.glb", "stage/../../evil.glb", "/etc/passwd", "\\\\server\\share", "C:\\Windows\\x.dll", ""] {
            assert_eq!(safe_path(bad), None, "{bad}");
        }

        let dir = std::env::temp_dir().join(format!("fossy-zip-{}", std::process::id()));
        let archive = zip(&[("ok/model.pmx", b"PMX "), ("../escaped.txt", b"no")], true);
        let written = extract_zip(&archive, &dir).unwrap();
        assert_eq!(written, vec![dir.join("ok").join("model.pmx")]);
        assert!(!dir.parent().unwrap().join("escaped.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn japanese_names_are_read() {
        let (shift_jis, _, _) = encoding_rs::SHIFT_JIS.encode("お立ち台/お立ち台.pmx");
        assert_eq!(decode_name(&shift_jis, false), "お立ち台/お立ち台.pmx");
        assert_eq!(decode_name("ステージ.pmx".as_bytes(), true), "ステージ.pmx");
        assert_eq!(decode_name(&[0x82, b'.', b'x'], false), "é.x");
    }
}
