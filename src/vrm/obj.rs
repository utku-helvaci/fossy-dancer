//! Wavefront OBJ models with their MTL materials, as models that stand still (podiums).
//!
//! Faces are fanned into triangles, negative indices count from the end, and materials keep
//! their diffuse color and texture, emission and opacity. Texture files are looked for next to
//! the material file. OBJ has no notion of which side of a face is the front, so every face is
//! drawn from both sides.

use super::material::Material;
use super::model::{decode_image_bytes, DecodedImage, Meta, MeshInstance, Model, Node, Primitive, RestPose, TextureRef, VertexSet};
use super::humanoid::Humanoid;
use crate::language::tr;
use glam::{Mat4, Quat, Vec3};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Refuse absurdly large files instead of running out of memory.
const MAX_FILE_SIZE: u64 = 512 << 20;
const MAX_VERTICES: usize = 8_000_000;

/// One corner of a face: indices of its position, texture coordinate and normal.
type Corner = (usize, Option<usize>, Option<usize>);

#[derive(Default)]
struct ObjMaterial {
    name: String,
    diffuse: [f32; 3],
    opacity: f32,
    emissive: [f32; 3],
    texture: Option<PathBuf>,
}

pub fn load(path: &Path, id: &str) -> Result<Model, String> {
    let size = std::fs::metadata(path).map_err(|err| err.to_string())?.len();
    if size > MAX_FILE_SIZE {
        return Err(tr!("the file is too large").to_owned());
    }
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let folder = path.parent().unwrap_or(Path::new("."));
    let title = path.file_stem().map(|stem| stem.to_string_lossy().replace('_', " "));
    parse(&text, folder, id, title)
}

fn numbers<const N: usize>(words: &[&str]) -> Option<[f32; N]> {
    let mut values = [0.0; N];
    for (value, word) in values.iter_mut().zip(words) {
        *value = word.parse().ok().filter(|value: &f32| value.is_finite())?;
    }
    (words.len() >= N).then_some(values)
}

/// An OBJ index (1-based, or negative from the end) as a 0-based index into `count` items.
fn resolve(index: &str, count: usize) -> Option<usize> {
    let index: i64 = index.parse().ok()?;
    let resolved = if index < 0 { count as i64 + index } else { index - 1 };
    (0..count as i64).contains(&resolved).then_some(resolved as usize)
}

/// Builds the model from the text of an OBJ file whose material files are in `folder`.
pub(super) fn parse(text: &str, folder: &Path, id: &str, title: Option<String>) -> Result<Model, String> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut materials: Vec<ObjMaterial> = Vec::new();
    let mut material_names: HashMap<String, usize> = HashMap::new();
    // Triangles by material (None: no material given).
    let mut groups: Vec<(Option<usize>, Vec<[Corner; 3]>)> = Vec::new();
    let mut current: Option<usize> = None;
    let mut pending_name: Option<String> = None;

    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else {
            continue;
        };
        let rest: Vec<&str> = words.collect();
        match keyword {
            "v" => positions.push(numbers::<3>(&rest).ok_or_else(|| tr!("a vertex position is broken"))?),
            "vt" => {
                let [u, v] = numbers::<2>(&rest).unwrap_or([0.0, 0.0]);
                uvs.push([u, 1.0 - v]);
            }
            "vn" => normals.push(numbers::<3>(&rest).ok_or_else(|| tr!("a vertex normal is broken"))?),
            "f" => {
                let corners: Vec<Corner> = rest
                    .iter()
                    .map(|corner| {
                        let mut parts = corner.split('/');
                        let position = resolve(parts.next().unwrap_or_default(), positions.len())?;
                        let uv = parts.next().filter(|part| !part.is_empty()).and_then(|part| resolve(part, uvs.len()));
                        let normal = parts.next().filter(|part| !part.is_empty()).and_then(|part| resolve(part, normals.len()));
                        Some((position, uv, normal))
                    })
                    .collect::<Option<_>>()
                    .ok_or_else(|| tr!("a face points at a vertex that does not exist"))?;
                if corners.len() < 3 {
                    continue;
                }
                let material = match pending_name.take() {
                    Some(name) => {
                        current = material_names.get(&name).copied();
                        current
                    }
                    None => current,
                };
                if groups.last().map_or(true, |(group, _)| *group != material) {
                    groups.push((material, Vec::new()));
                }
                let triangles = &mut groups.last_mut().expect("pushed above").1;
                for index in 1..corners.len() - 1 {
                    triangles.push([corners[0], corners[index], corners[index + 1]]);
                }
            }
            "mtllib" => {
                let name = line["mtllib".len()..].trim();
                if let Some(text) = find_file(folder, name).and_then(|path| std::fs::read(path).ok()) {
                    for material in parse_mtl(&String::from_utf8_lossy(&text), folder) {
                        material_names.insert(material.name.clone(), materials.len());
                        materials.push(material);
                    }
                }
            }
            // Materials may be defined after they are used, so they are looked up at the face.
            "usemtl" => pending_name = Some(line["usemtl".len()..].trim().to_owned()),
            _ => {}
        }
        if positions.len() > MAX_VERTICES {
            return Err(tr!("the model has too many vertices").to_owned());
        }
    }

    // One vertex per distinct corner; faces without normals get their own, flat ones.
    let mut set = VertexSet::default();
    let mut corners_seen: HashMap<Corner, u32> = HashMap::new();
    let mut primitives = Vec::new();
    let mut used_materials: Vec<Option<usize>> = Vec::new();
    for (material, triangles) in &groups {
        let mut indices = Vec::with_capacity(triangles.len() * 3);
        for triangle in triangles {
            let points = triangle.map(|(position, _, _)| Vec3::from(positions[position]));
            let flat = (points[1] - points[0]).cross(points[2] - points[0]).normalize_or_zero().to_array();
            for corner in triangle {
                let index = match (corner.2, corners_seen.get(corner)) {
                    (Some(_), Some(&index)) => index,
                    _ => {
                        let index = set.positions.len() as u32;
                        set.positions.push(positions[corner.0]);
                        set.normals.push(corner.2.map_or(flat, |normal| normals[normal]));
                        set.uvs.push(corner.1.map_or([0.0, 0.0], |uv| uvs[uv]));
                        set.joints.push([0; 4]);
                        set.weights.push([1.0, 0.0, 0.0, 0.0]);
                        if corner.2.is_some() {
                            corners_seen.insert(*corner, index);
                        }
                        index
                    }
                };
                indices.push(index);
            }
            if set.positions.len() > MAX_VERTICES {
                return Err(tr!("the model has too many vertices").to_owned());
            }
        }
        let slot = match used_materials.iter().position(|used| used == material) {
            Some(slot) => slot,
            None => {
                used_materials.push(*material);
                used_materials.len() - 1
            }
        };
        primitives.push(Primitive {
            vertex_set: 0,
            indices,
            material: slot,
        });
    }
    if primitives.iter().all(|primitive| primitive.indices.is_empty()) {
        return Err(tr!("the file has no faces").to_owned());
    }

    // Materials as glTF ones, so they look like any other model's; textures decoded once each.
    let mut textures = Vec::new();
    let mut images: Vec<Option<DecodedImage>> = Vec::new();
    let mut texture_of: HashMap<PathBuf, usize> = HashMap::new();
    let mut missing = 0;
    let model_materials: Vec<Material> = used_materials
        .iter()
        .map(|material| {
            // Without a material, the light grey MTL files start from.
            let Some(material) = material.map(|index| &materials[index]) else {
                let grey = 0.8f32.powf(2.2);
                return Material::parse(&json!({"pbrMetallicRoughness": {"baseColorFactor": [grey, grey, grey, 1.0]}, "doubleSided": true}), None);
            };
            let texture = material.texture.as_ref().and_then(|path| {
                if let Some(&texture) = texture_of.get(path) {
                    return Some(texture);
                }
                let image = std::fs::read(path).ok().and_then(|bytes| decode_image_bytes(&bytes).ok());
                if image.is_none() {
                    missing += 1;
                    return None;
                }
                images.push(image);
                textures.push(TextureRef {
                    image: Some(images.len() - 1),
                    sampler: Default::default(),
                });
                texture_of.insert(path.clone(), textures.len() - 1);
                Some(textures.len() - 1)
            });
            let linear = material.diffuse.map(|channel| channel.clamp(0.0, 1.0).powf(2.2));
            let mut description = json!({
                "pbrMetallicRoughness": {"baseColorFactor": [linear[0], linear[1], linear[2], material.opacity]},
                "emissiveFactor": material.emissive,
                "alphaMode": if material.opacity < 0.99 { "BLEND" } else { "OPAQUE" },
                "doubleSided": true,
            });
            if let Some(texture) = texture {
                description["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture});
            }
            let mut parsed = Material::parse(&description, None);
            parsed.glow = parsed.is_light_strip(&material.name);
            parsed
        })
        .collect();

    let instance = MeshInstance {
        node: 0,
        primitives: (0..primitives.len()).collect(),
        joints: vec![0],
        inverse_bind: vec![Mat4::IDENTITY],
        default_weights: Vec::new(),
    };
    let mut model = Model {
        id: id.to_owned(),
        meta: Meta {
            title,
            ..Meta::default()
        },
        nodes: vec![Node {
            parent: None,
            children: Vec::new(),
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }],
        order: vec![0],
        root_rotation: Quat::IDENTITY,
        rest_world: vec![Mat4::IDENTITY],
        rest_pose: RestPose::TPose,
        humanoid: Humanoid::default(),
        vertex_sets: vec![set],
        primitives,
        instances: vec![instance],
        materials: model_materials,
        textures,
        images,
        expressions: HashMap::new(),
        springs: Vec::new(),
        colliders: Vec::new(),
        constraints: Vec::new(),
        bounds: (Vec3::ZERO, Vec3::ZERO),
        warning: None,
    };
    model.bounds = model.rest_bounds().ok_or_else(|| tr!("the model has no visible faces"))?;
    if missing > 0 {
        model.warning = Some(tr!(
            "This model loaded, but {problems}.",
            problems = tr!("{count} of its textures could not be read", count = missing)
        ));
    }
    Ok(model)
}

/// Reads the materials of an MTL file whose textures are in `folder`.
fn parse_mtl(text: &str, folder: &Path) -> Vec<ObjMaterial> {
    let mut materials: Vec<ObjMaterial> = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else {
            continue;
        };
        let rest: Vec<&str> = words.collect();
        if keyword == "newmtl" {
            materials.push(ObjMaterial {
                name: line["newmtl".len()..].trim().to_owned(),
                diffuse: [0.8; 3],
                opacity: 1.0,
                ..ObjMaterial::default()
            });
            continue;
        }
        let Some(material) = materials.last_mut() else {
            continue;
        };
        match keyword {
            "Kd" => material.diffuse = numbers::<3>(&rest).unwrap_or(material.diffuse),
            "Ke" => material.emissive = numbers::<3>(&rest).unwrap_or_default(),
            "d" => material.opacity = numbers::<1>(&rest).map_or(1.0, |[value]| value.clamp(0.0, 1.0)),
            "Tr" => material.opacity = numbers::<1>(&rest).map_or(1.0, |[value]| 1.0 - value.clamp(0.0, 1.0)),
            // The file name comes last, after any options.
            "map_Kd" => material.texture = rest.last().and_then(|name| find_file(folder, name)),
            _ => {}
        }
    }
    materials
}

/// A file named in a model, looked for in its folder: as written if that stays inside the
/// folder, or else by its name alone (models often name files where their author kept them).
fn find_file(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim().trim_matches('"');
    let normalized = name.replace('\\', "/");
    let relative = PathBuf::from(&normalized);
    if relative.components().all(|component| matches!(component, Component::Normal(_) | Component::CurDir)) {
        let path = folder.join(&relative);
        if path.is_file() {
            return Some(path);
        }
    }
    let file_name = normalized.rsplit('/').next().filter(|file_name| !file_name.is_empty())?;
    let path = folder.join(file_name);
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_faces_materials_and_negative_indices() {
        let dir = std::env::temp_dir().join(format!("fossy-obj-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("stage.mtl"),
            "newmtl Floor\nKd 0.5 0.5 0.5\nnewmtl LED strip\nKd 1 1 1\nKe 1 1 1\nd 0.5\n",
        )
        .unwrap();
        let obj = "mtllib stage.mtl\n\
                   v 0 0 0\nv 1 0 0\nv 1 0 1\nv 0 0 1\nv 0 1 0\n\
                   vn 0 1 0\n\
                   usemtl Floor\nf 1//1 2//1 3//1 4//1\n\
                   usemtl LED strip\nf -5 -4 -1\n";
        let model = parse(obj, &dir, "stage.obj", None).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        // The quad became two triangles sharing their corners; the triangle got flat normals.
        assert_eq!(model.primitives.len(), 2);
        assert_eq!(model.primitives[0].indices.len(), 6);
        assert_eq!(model.primitives[1].indices.len(), 3);
        assert_eq!(model.vertex_sets[0].positions.len(), 4 + 3);
        assert!(model.materials[1].glow);
        assert!(!model.materials[0].glow);
        assert!(model.materials.iter().all(|material| material.double_sided));
        assert_eq!(model.bounds, (Vec3::ZERO, Vec3::ONE));
    }

    #[test]
    fn rejects_broken_files() {
        let dir = Path::new(".");
        assert!(parse("v 0 0 0\nf 1 2 3\n", dir, "x", None).is_err());
        assert!(parse("v 0 zero 0\n", dir, "x", None).is_err());
        assert!(parse("# nothing\n", dir, "x", None).is_err());
        // A file named outside the folder is looked for inside it instead.
        assert_eq!(find_file(Path::new("/nonexistent"), "../../etc/passwd"), None);
    }
}
