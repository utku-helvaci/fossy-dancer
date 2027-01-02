//! A small reader for glTF files: binary `.glb` files, the container VRM models use, and JSON
//! `.gltf` files with their buffers and images in files beside them or in `data:` URIs.
//!
//! Only the parts a model needs are read: nodes, meshes, skins, accessors (including sparse
//! ones), materials, textures and images. Everything is bounds checked, so a broken or hostile
//! file produces an error instead of a panic, and files are only read from the model's own
//! folder.

use crate::language::tr;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

const GLB_MAGIC: &[u8; 4] = b"glTF";
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;
/// Refuse absurdly large buffers and images in files of their own.
const MAX_RESOURCE_SIZE: u64 = 512 << 20;

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Document {
    pub accessors: Vec<Accessor>,
    pub buffers: Vec<Buffer>,
    pub buffer_views: Vec<BufferView>,
    pub images: Vec<Image>,
    pub textures: Vec<Texture>,
    pub samplers: Vec<Sampler>,
    pub materials: Vec<Value>,
    pub meshes: Vec<Mesh>,
    pub nodes: Vec<Node>,
    pub skins: Vec<Skin>,
    pub scene: Option<usize>,
    pub scenes: Vec<Scene>,
    pub extensions: Option<Value>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Accessor {
    pub buffer_view: Option<usize>,
    pub byte_offset: usize,
    pub component_type: u32,
    pub normalized: bool,
    pub count: usize,
    #[serde(rename = "type")]
    pub kind: String,
    pub sparse: Option<Sparse>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Sparse {
    pub count: usize,
    pub indices: SparseIndices,
    pub values: SparseValues,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SparseIndices {
    pub buffer_view: usize,
    pub byte_offset: usize,
    pub component_type: u32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SparseValues {
    pub buffer_view: usize,
    pub byte_offset: usize,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Buffer {
    pub uri: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BufferView {
    pub buffer: usize,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub byte_stride: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Image {
    pub buffer_view: Option<usize>,
    pub mime_type: Option<String>,
    pub uri: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Texture {
    pub sampler: Option<usize>,
    pub source: Option<usize>,
}

#[derive(Debug, Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "camelCase", default)]
pub struct Sampler {
    pub mag_filter: Option<u32>,
    pub min_filter: Option<u32>,
    pub wrap_s: Option<u32>,
    pub wrap_t: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
    pub weights: Vec<f32>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Primitive {
    pub attributes: std::collections::BTreeMap<String, usize>,
    pub indices: Option<usize>,
    pub material: Option<usize>,
    pub mode: Option<u32>,
    pub targets: Vec<std::collections::BTreeMap<String, usize>>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Node {
    pub name: Option<String>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub matrix: Option<[f32; 16]>,
    pub translation: Option<[f32; 3]>,
    pub rotation: Option<[f32; 4]>,
    pub scale: Option<[f32; 3]>,
    pub weights: Option<Vec<f32>>,
    pub extensions: Option<Value>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Skin {
    pub inverse_bind_matrices: Option<usize>,
    pub joints: Vec<usize>,
    pub skeleton: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Scene {
    pub nodes: Vec<usize>,
}

/// A parsed glTF file: the JSON document and the binary data it refers to.
pub struct Glb {
    pub doc: Document,
    /// The whole JSON, for the VRM extensions that [`Document`] does not model.
    pub json: Value,
    /// The first buffer: a `.glb` file's binary chunk.
    pub bin: Vec<u8>,
    /// The buffers after the first, read by [`Glb::load_external`].
    pub more_buffers: Vec<Vec<u8>>,
    /// The images outside the buffers, by image, read by [`Glb::load_external`].
    pub external_images: Vec<Option<Vec<u8>>>,
}

impl Glb {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 20 || &bytes[..4] != GLB_MAGIC {
            return Err(tr!("This is not a binary glTF (.glb/.vrm) file").to_owned());
        }
        let version = read_u32(bytes, 4)?;
        if version != 2 {
            return Err(tr!("glTF version {version} is not supported, only version 2", version));
        }
        let total = (read_u32(bytes, 8)? as usize).min(bytes.len());

        let mut json = None;
        let mut bin = Vec::new();
        let mut offset = 12;
        while offset + 8 <= total {
            let length = read_u32(bytes, offset)? as usize;
            let kind = read_u32(bytes, offset + 4)?;
            let start = offset + 8;
            let end = start
                .checked_add(length)
                .filter(|&end| end <= total)
                .ok_or_else(|| tr!("The file is truncated"))?;
            match kind {
                CHUNK_JSON if json.is_none() => json = Some(&bytes[start..end]),
                CHUNK_BIN if bin.is_empty() => bin = bytes[start..end].to_vec(),
                _ => {}
            }
            // Chunks are padded to four bytes.
            offset = end + (4 - end % 4) % 4;
        }

        let json: Value = serde_json::from_slice(json.ok_or_else(|| tr!("The file has no JSON chunk"))?)
            .map_err(|err| tr!("The file's JSON is broken: {err}", err))?;
        let doc = Document::deserialize(&json)
            .map_err(|err| tr!("The file's glTF structure is broken: {err}", err))?;
        Ok(Self {
            doc,
            json,
            bin,
            more_buffers: Vec::new(),
            external_images: Vec::new(),
        })
    }

    /// Parses a JSON `.gltf` file and reads its buffers and images from `folder`, the file's own
    /// folder, or from `data:` URIs.
    pub fn parse_gltf(bytes: &[u8], folder: &Path) -> Result<(Self, Vec<String>), String> {
        let json: Value =
            serde_json::from_slice(bytes).map_err(|err| tr!("The file's JSON is broken: {err}", err))?;
        if json.pointer("/asset/version").and_then(Value::as_str).is_some_and(|version| !version.starts_with('2')) {
            return Err(tr!("Only glTF 2.0 files are supported").to_owned());
        }
        let doc = Document::deserialize(&json)
            .map_err(|err| tr!("The file's glTF structure is broken: {err}", err))?;
        let mut glb = Self {
            doc,
            json,
            bin: Vec::new(),
            more_buffers: Vec::new(),
            external_images: Vec::new(),
        };
        let problems = glb.load_external(Some(folder))?;
        Ok((glb, problems))
    }

    /// Reads the buffers and images that are not inside a `.glb` file: from `data:` URIs, and,
    /// given the model's folder, from files in it. A missing buffer is an error; images that
    /// cannot be read are returned as problems.
    pub fn load_external(&mut self, folder: Option<&Path>) -> Result<Vec<String>, String> {
        let mut buffers = Vec::new();
        for (index, buffer) in self.doc.buffers.iter().enumerate() {
            let data = match &buffer.uri {
                Some(uri) => read_uri(uri, folder).map_err(|err| tr!("Buffer {index}: {err}", index, err))?,
                None if index == 0 => std::mem::take(&mut self.bin),
                None => return Err(tr!("Buffer {index} has no data", index)),
            };
            buffers.push(data);
        }
        if !buffers.is_empty() {
            self.bin = buffers.remove(0);
        }
        self.more_buffers = buffers;

        let mut problems = Vec::new();
        self.external_images = self
            .doc
            .images
            .iter()
            .map(|image| {
                let uri = image.uri.as_ref().filter(|_| image.buffer_view.is_none())?;
                match read_uri(uri, folder) {
                    Ok(bytes) => Some(bytes),
                    Err(err) => {
                        problems.push(err);
                        None
                    }
                }
            })
            .collect();
        Ok(problems)
    }

    /// The bytes of a buffer view in the binary chunk.
    pub fn view(&self, index: usize) -> Result<(&[u8], Option<usize>), String> {
        let view = self
            .doc
            .buffer_views
            .get(index)
            .ok_or_else(|| tr!("Buffer view {index} does not exist", index))?;
        let buffer = match view.buffer {
            0 => &self.bin,
            other => self
                .more_buffers
                .get(other - 1)
                .ok_or_else(|| tr!("Buffer view {index} uses buffer {other}, which was not read", index, other))?,
        };
        let end = view
            .byte_offset
            .checked_add(view.byte_length)
            .filter(|&end| end <= buffer.len())
            .ok_or_else(|| tr!("Buffer view {index} lies outside the file", index))?;
        Ok((&buffer[view.byte_offset..end], view.byte_stride))
    }

    /// Reads an accessor as floats, `components` per element (normalized integers become 0..1 or
    /// -1..1). Returns `count * components` values.
    pub fn read_floats(&self, index: usize, components: usize) -> Result<Vec<f32>, String> {
        self.read(index, components, |bytes, component_type, normalized| {
            component_as_f32(bytes, component_type, normalized)
        })
    }

    /// Reads an accessor of integers (indices or joint numbers) as `u32`.
    pub fn read_ints(&self, index: usize, components: usize) -> Result<Vec<u32>, String> {
        self.read(index, components, |bytes, component_type, _| {
            component_as_u32(bytes, component_type)
        })
    }

    fn read<T: Copy + Default>(
        &self,
        index: usize,
        components: usize,
        convert: impl Fn(&[u8], u32, bool) -> Option<T>,
    ) -> Result<Vec<T>, String> {
        let accessor = self
            .doc
            .accessors
            .get(index)
            .ok_or_else(|| tr!("Accessor {index} does not exist", index))?;
        let available = type_components(&accessor.kind)
            .ok_or_else(|| tr!("Accessor {index} has an unknown type {kind}", index, kind = accessor.kind))?;
        if available != components {
            return Err(tr!(
                "Accessor {index} has {available} components where {components} were expected",
                index,
                available,
                components
            ));
        }
        let value_size = component_size(accessor.component_type)
            .ok_or_else(|| tr!("Accessor {index} has an unknown component type", index))?;
        let element_size = value_size * components;
        let total = accessor
            .count
            .checked_mul(components)
            .filter(|&total| total <= 64 << 20)
            .ok_or_else(|| tr!("Accessor {index} is too large", index))?;

        let mut values = vec![T::default(); total];
        if let Some(view_index) = accessor.buffer_view {
            let (view, stride) = self.view(view_index)?;
            let stride = stride.filter(|&stride| stride >= element_size).unwrap_or(element_size);
            read_elements(
                view,
                accessor.byte_offset,
                stride,
                accessor.count,
                components,
                value_size,
                |bytes| convert(bytes, accessor.component_type, accessor.normalized),
                &mut values,
            )
            .ok_or_else(|| tr!("Accessor {index} reads outside its buffer view", index))?;
        }

        if let Some(sparse) = &accessor.sparse {
            let (index_view, _) = self.view(sparse.indices.buffer_view)?;
            let index_size = component_size(sparse.indices.component_type)
                .ok_or_else(|| tr!("Accessor {index} has unknown sparse index types", index))?;
            let mut targets = vec![0u32; sparse.count];
            read_elements(
                index_view,
                sparse.indices.byte_offset,
                index_size,
                sparse.count,
                1,
                index_size,
                |bytes| component_as_u32(bytes, sparse.indices.component_type),
                &mut targets,
            )
            .ok_or_else(|| tr!("Accessor {index} has broken sparse indices", index))?;

            let (value_view, _) = self.view(sparse.values.buffer_view)?;
            let mut replacements = vec![T::default(); sparse.count * components];
            read_elements(
                value_view,
                sparse.values.byte_offset,
                element_size,
                sparse.count,
                components,
                value_size,
                |bytes| convert(bytes, accessor.component_type, accessor.normalized),
                &mut replacements,
            )
            .ok_or_else(|| tr!("Accessor {index} has broken sparse values", index))?;

            for (slot, target) in targets.into_iter().enumerate() {
                let target = target as usize;
                if target >= accessor.count {
                    return Err(tr!("Accessor {index} has a sparse index out of range", index));
                }
                values[target * components..(target + 1) * components]
                    .copy_from_slice(&replacements[slot * components..(slot + 1) * components]);
            }
        }

        Ok(values)
    }

    /// The encoded bytes of an image stored in the binary chunk.
    pub fn image_bytes(&self, index: usize) -> Result<&[u8], String> {
        let image = self
            .doc
            .images
            .get(index)
            .ok_or_else(|| tr!("Image {index} does not exist", index))?;
        match image.buffer_view {
            Some(view) => Ok(self.view(view)?.0),
            None => self
                .external_images
                .get(index)
                .and_then(Option::as_deref)
                .ok_or_else(|| tr!("Image {index} is not stored inside the file", index)),
        }
    }
}

/// The bytes a URI in a glTF file points to: a `data:` URI's, or a file's in `folder`. Only
/// relative paths that stay inside the folder are followed.
fn read_uri(uri: &str, folder: Option<&Path>) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (header, payload) = data.split_once(',').ok_or_else(|| tr!("A data URI has no data"))?;
        return if header.ends_with(";base64") {
            decode_base64(payload).ok_or_else(|| tr!("A data URI is not valid base64").to_owned())
        } else {
            Ok(percent_decode(payload).into_bytes())
        };
    }
    let folder = folder.ok_or_else(|| tr!("{uri} is not inside the file", uri))?;
    let path = relative_path(uri).ok_or_else(|| tr!("{uri} is not a file next to the model", uri))?;
    let path = folder.join(path);
    let size = std::fs::metadata(&path).map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?.len();
    if size > MAX_RESOURCE_SIZE {
        return Err(tr!("{file} is too large to load", file = path.display()));
    }
    std::fs::read(&path).map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))
}

/// A URI reference as a relative path, if it is one that stays inside its folder: no scheme, no
/// root, no `..`.
fn relative_path(uri: &str) -> Option<PathBuf> {
    let uri = uri.split(['?', '#']).next().unwrap_or_default();
    if uri.is_empty() || uri.contains(':') || uri.starts_with('/') || uri.starts_with('\\') {
        return None;
    }
    let decoded = percent_decode(uri);
    let path = PathBuf::from(decoded.replace('\\', "/"));
    path.components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
        .then_some(path)
}

/// Decodes `%XX` escapes; anything malformed is kept as it is.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(value) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decodes standard base64, ignoring whitespace. `None` if it is not valid.
pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0;
    let mut padding = 0;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        buffer = buffer << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    (padding <= 2).then_some(out)
}

#[allow(clippy::too_many_arguments)]
fn read_elements<T>(
    view: &[u8],
    offset: usize,
    stride: usize,
    count: usize,
    components: usize,
    component_size: usize,
    convert: impl Fn(&[u8]) -> Option<T>,
    out: &mut [T],
) -> Option<()> {
    for element in 0..count {
        let start = offset.checked_add(element.checked_mul(stride)?)?;
        for component in 0..components {
            let at = start + component * component_size;
            let bytes = view.get(at..at + component_size)?;
            *out.get_mut(element * components + component)? = convert(bytes)?;
        }
    }
    Some(())
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| tr!("The file is truncated").to_owned())
}

fn type_components(kind: &str) -> Option<usize> {
    Some(match kind {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => return None,
    })
}

fn component_size(component_type: u32) -> Option<usize> {
    Some(match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return None,
    })
}

fn component_as_f32(bytes: &[u8], component_type: u32, normalized: bool) -> Option<f32> {
    Some(match (component_type, bytes) {
        (5126, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
        (5121, &[a]) if normalized => f32::from(a) / 255.0,
        (5121, &[a]) => f32::from(a),
        (5120, &[a]) if normalized => (f32::from(a as i8) / 127.0).max(-1.0),
        (5120, &[a]) => f32::from(a as i8),
        (5123, &[a, b]) if normalized => f32::from(u16::from_le_bytes([a, b])) / 65535.0,
        (5123, &[a, b]) => f32::from(u16::from_le_bytes([a, b])),
        (5122, &[a, b]) if normalized => (f32::from(i16::from_le_bytes([a, b])) / 32767.0).max(-1.0),
        (5122, &[a, b]) => f32::from(i16::from_le_bytes([a, b])),
        (5125, &[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]) as f32,
        _ => return None,
    })
}

fn component_as_u32(bytes: &[u8], component_type: u32) -> Option<u32> {
    Some(match (component_type, bytes) {
        (5121, &[a]) => u32::from(a),
        (5123, &[a, b]) => u32::from(u16::from_le_bytes([a, b])),
        (5125, &[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]),
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a `.glb` from a JSON document and a binary chunk.
    pub fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
        let mut json = serde_json::to_vec(json).unwrap();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut bin = bin.to_vec();
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let total = 12 + 8 + json.len() + 8 + bin.len();
        let mut out = Vec::new();
        out.extend_from_slice(GLB_MAGIC);
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&json);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    #[test]
    fn reads_strided_normalized_and_sparse_accessors() {
        let mut bin = Vec::new();
        // View 0: three u8 pairs with a stride of 4.
        bin.extend_from_slice(&[0, 255, 9, 9, 51, 102, 9, 9, 255, 0, 9, 9]);
        // View 1: sparse index 1 (u16), padded.
        bin.extend_from_slice(&[1, 0, 0, 0]);
        // View 2: the replacement value.
        bin.extend_from_slice(&[255, 255]);
        let json = serde_json::json!({
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 12, "byteStride": 4},
                {"buffer": 0, "byteOffset": 12, "byteLength": 4},
                {"buffer": 0, "byteOffset": 16, "byteLength": 2}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC2",
                 "sparse": {"count": 1,
                            "indices": {"bufferView": 1, "componentType": 5123},
                            "values": {"bufferView": 2}}},
                {"bufferView": 0, "componentType": 5121, "count": 2, "type": "SCALAR"}
            ]
        });
        let glb = Glb::parse(&glb(&json, &bin)).unwrap();

        let floats = glb.read_floats(0, 2).unwrap();
        assert_eq!(floats, vec![0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
        assert_eq!(glb.read_ints(1, 1).unwrap(), vec![0, 51]);
        assert!(glb.read_floats(0, 3).is_err());
    }

    #[test]
    fn rejects_broken_files_without_panicking() {
        assert!(Glb::parse(b"not a glb at all").is_err());
        let json = serde_json::json!({
            "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 1000}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 2, "type": "VEC3"},
                          {"bufferView": 7, "componentType": 5126, "count": 2, "type": "VEC3"}]
        });
        let glb = Glb::parse(&glb(&json, &[0; 8])).unwrap();
        assert!(glb.read_floats(0, 3).is_err());
        assert!(glb.read_floats(1, 3).is_err());
        assert!(glb.read_floats(9, 3).is_err());

        let mut truncated = super::tests::glb(&json, &[0; 8]);
        truncated.truncate(30);
        assert!(Glb::parse(&truncated).is_err());
    }
}
