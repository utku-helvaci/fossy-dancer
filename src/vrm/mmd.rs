//! MikuMikuDance models (PMX and PMD) as [`Model`]s: their bones become nodes, with a humanoid
//! rig found by MMD's standard bone names; their materials become toon materials; their facial
//! morphs become expressions; and the hair and cloth that MMD's physics moves become spring
//! bones.
//!
//! MMD works in left-handed coordinates in units of about 8 cm, with the model facing -Z. Turning
//! Z around makes it right-handed and facing +Z, like a VRM 1.0 model.

use super::humanoid::{Bone, Humanoid};
use super::material::{srgb_to_linear, AlphaMode, Material, OutlineMode, TextureSlot};
use super::mmd_format::{self as format, MmdModel, MorphKind, Shape, SphereMode, Toon};
use super::model::{
    decode_image_bytes, hierarchy_order, world_matrices, BlinkOverride, Collider, DecodedImage, Expression,
    MeshInstance, Meta, Model, MorphBind, MorphTarget, Node, Preset, Primitive, RestPose, SpringPair,
    SpringSettings, Tail, TextureRef, VertexSet,
};
use crate::language::tr;
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The length of one MMD unit.
pub const METERS_PER_UNIT: f32 = 0.08;
/// Refuse absurdly large models instead of running out of memory.
const MAX_FILE_SIZE: u64 = 1 << 30;
/// How far past the end of a swinging chain its virtual tail sits, in meters.
const TAIL_LENGTH: f32 = 0.05;
/// Outline width per unit of MMD edge size, as a fraction of the screen height.
const EDGE_WIDTH: f32 = 0.0016;
/// MMD lights models with a gray of this brightness by default.
const LIGHT: f32 = 0.6;
/// How much darker the shaded side gets with one of MMD's own toon textures, which models do not
/// ship.
const SHARED_TOON_SHADE: f32 = 0.82;
/// How a model may be used, which its files only say in words.
pub const TERMS: &str = "MMD model: see the terms in its readme";

/// A position in MMD's coordinates, in meters in the model's.
pub fn position(mmd: Vec3) -> Vec3 {
    Vec3::new(mmd.x, mmd.y, -mmd.z) * METERS_PER_UNIT
}

/// A direction in MMD's coordinates, in the model's.
pub fn direction(mmd: Vec3) -> Vec3 {
    Vec3::new(mmd.x, mmd.y, -mmd.z)
}

/// A rotation in MMD's coordinates, in the model's: mirroring Z flips the X and Y axes'
/// rotations.
pub fn rotation(mmd: Quat) -> Quat {
    Quat::from_xyzw(-mmd.x, -mmd.y, mmd.z, mmd.w)
}

/// Full-width letters and digits as their ASCII counterparts, as MMD's bone names mix both.
pub fn normalize_name(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| match c {
            '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// MMD's standard bone names for a humanoid bone, first choice first. Some models have "D" bones
/// for the legs that follow the leg bones and carry the skin; those are preferred.
fn mmd_names(bone: Bone) -> &'static [&'static str] {
    use Bone::*;
    match bone {
        Spine => &["上半身", "upper body"],
        Chest => &["上半身2", "upper body2", "upper body 2"],
        UpperChest => &["上半身3", "upper body3"],
        Neck => &["首", "neck"],
        Head => &["頭", "head"],
        LeftEye => &["左目", "eye_L"],
        RightEye => &["右目", "eye_R"],
        LeftShoulder => &["左肩", "shoulder_L"],
        RightShoulder => &["右肩", "shoulder_R"],
        LeftUpperArm => &["左腕", "arm_L"],
        RightUpperArm => &["右腕", "arm_R"],
        LeftLowerArm => &["左ひじ", "左肘", "elbow_L"],
        RightLowerArm => &["右ひじ", "右肘", "elbow_R"],
        LeftHand => &["左手首", "wrist_L"],
        RightHand => &["右手首", "wrist_R"],
        LeftUpperLeg => &["左足D", "左足", "leg_L"],
        RightUpperLeg => &["右足D", "右足", "leg_R"],
        LeftLowerLeg => &["左ひざD", "左ひざ", "左膝", "knee_L"],
        RightLowerLeg => &["右ひざD", "右ひざ", "右膝", "knee_R"],
        LeftFoot => &["左足首D", "左足首", "ankle_L"],
        RightFoot => &["右足首D", "右足首", "ankle_R"],
        LeftToes => &["左足先EX", "toe_L"],
        RightToes => &["右足先EX", "toe_R"],
        LeftThumbMetacarpal => &["左親指0", "thumb0_L"],
        LeftThumbProximal => &["左親指1", "thumb1_L"],
        LeftThumbDistal => &["左親指2", "thumb2_L"],
        LeftIndexProximal => &["左人指1", "左人差指1", "fore1_L"],
        LeftIndexIntermediate => &["左人指2", "左人差指2", "fore2_L"],
        LeftIndexDistal => &["左人指3", "左人差指3", "fore3_L"],
        LeftMiddleProximal => &["左中指1", "middle1_L"],
        LeftMiddleIntermediate => &["左中指2", "middle2_L"],
        LeftMiddleDistal => &["左中指3", "middle3_L"],
        LeftRingProximal => &["左薬指1", "third1_L"],
        LeftRingIntermediate => &["左薬指2", "third2_L"],
        LeftRingDistal => &["左薬指3", "third3_L"],
        LeftLittleProximal => &["左小指1", "little1_L"],
        LeftLittleIntermediate => &["左小指2", "little2_L"],
        LeftLittleDistal => &["左小指3", "little3_L"],
        RightThumbMetacarpal => &["右親指0", "thumb0_R"],
        RightThumbProximal => &["右親指1", "thumb1_R"],
        RightThumbDistal => &["右親指2", "thumb2_R"],
        RightIndexProximal => &["右人指1", "右人差指1", "fore1_R"],
        RightIndexIntermediate => &["右人指2", "右人差指2", "fore2_R"],
        RightIndexDistal => &["右人指3", "右人差指3", "fore3_R"],
        RightMiddleProximal => &["右中指1", "middle1_R"],
        RightMiddleIntermediate => &["右中指2", "middle2_R"],
        RightMiddleDistal => &["右中指3", "middle3_R"],
        RightRingProximal => &["右薬指1", "third1_R"],
        RightRingIntermediate => &["右薬指2", "third2_R"],
        RightRingDistal => &["右薬指3", "third3_R"],
        RightLittleProximal => &["右小指1", "little1_R"],
        RightLittleIntermediate => &["右小指2", "little2_R"],
        RightLittleDistal => &["右小指3", "little3_R"],
        Hips | Jaw => &[],
    }
}

/// Finds bones by name, Japanese or English, whatever the width of their letters.
struct Names {
    by_name: HashMap<String, usize>,
}

impl Names {
    fn new(model: &MmdModel) -> Self {
        let mut by_name = HashMap::new();
        for (index, bone) in model.bones.iter().enumerate().rev() {
            by_name.insert(normalize_name(&bone.name), index);
            if !bone.english.trim().is_empty() {
                by_name.insert(normalize_name(&bone.english).to_lowercase(), index);
            }
        }
        Self { by_name }
    }

    fn find(&self, names: &[&str]) -> Option<usize> {
        names.iter().find_map(|name| {
            let name = normalize_name(name);
            self.by_name
                .get(&name)
                .or_else(|| self.by_name.get(&name.to_lowercase()))
                .copied()
        })
    }
}

pub fn load(path: &Path, id: &str) -> Result<Model, String> {
    let size = std::fs::metadata(path)
        .map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?
        .len();
    if size > MAX_FILE_SIZE {
        return Err(tr!("{file} is too large to load", file = path.display()));
    }
    let bytes = std::fs::read(path).map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?;
    let mmd = format::parse(&bytes).map_err(|err| tr!("Could not load {file}: {err}", file = path.display(), err))?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let fallback_title = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    to_model(&mmd, folder, id, &fallback_title).map_err(|err| tr!("Could not load {file}: {err}", file = path.display(), err))
}

/// Loads an MMD model that stands still in the scene, such as a stage or a podium: it needs no
/// humanoid bones.
pub fn load_prop(path: &Path, id: &str) -> Result<Model, String> {
    let size = std::fs::metadata(path)
        .map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?
        .len();
    if size > MAX_FILE_SIZE {
        return Err(tr!("{file} is too large to load", file = path.display()));
    }
    let bytes = std::fs::read(path).map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?;
    let failed = |err: String| tr!("Could not load {file}: {err}", file = path.display(), err);
    let mmd = format::parse(&bytes).map_err(failed)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let fallback_title = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    build(&mmd, folder, id, &fallback_title, false).map_err(failed)
}

/// Builds the model, reading its textures from `folder`.
pub fn to_model(mmd: &MmdModel, folder: &Path, id: &str, fallback_title: &str) -> Result<Model, String> {
    build(mmd, folder, id, fallback_title, true)
}

/// Builds a dancer, which needs MMD's standard humanoid bones, or a model that stands still.
fn build(mmd: &MmdModel, folder: &Path, id: &str, fallback_title: &str, dancer: bool) -> Result<Model, String> {
    let mut warnings = Vec::new();
    let names = Names::new(mmd);
    let bone_count = mmd.bones.len();
    if bone_count == 0 {
        return Err(tr!("The model has no bones").to_owned());
    }

    // Nodes, one per bone, at rest without rotation.
    let parent_of = |bone: usize| mmd.bones[bone].parent.filter(|&parent| parent < bone_count && parent != bone);
    let mut positions: Vec<Vec3> = mmd.bones.iter().map(|bone| position(bone.position)).collect();
    let mut parents: Vec<Option<usize>> = (0..bone_count).map(parent_of).collect();

    // MMD hangs the upper and the lower body side by side from the center bone. The humanoid
    // rig wants one hips bone above both, so add one where the lower body starts.
    let upper = names.find(mmd_names(Bone::Spine)).filter(|_| dancer);
    let lower = names.find(&["下半身", "lower body"]).filter(|_| dancer);
    let hips = match (upper, lower) {
        _ if !dancer => 0,
        (Some(upper), Some(lower)) if is_below(&parents, upper, lower) => lower,
        (Some(upper), Some(lower)) => {
            let hips = positions.len();
            positions.push(positions[lower]);
            parents.push(parents[lower]);
            parents[upper] = Some(hips);
            parents[lower] = Some(hips);
            hips
        }
        (Some(upper), None) => parents[upper].unwrap_or(upper),
        (None, _) => return Err(tr!("The model has no upper body bone (上半身), so it cannot dance").to_owned()),
    };

    let mut nodes: Vec<Node> = (0..positions.len())
        .map(|node| Node {
            parent: parents[node],
            children: Vec::new(),
            translation: positions[node] - parents[node].map_or(Vec3::ZERO, |parent| positions[parent]),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        })
        .collect();
    for node in 0..nodes.len() {
        if let Some(parent) = nodes[node].parent {
            nodes[parent].children.push(node);
        }
    }
    let order = hierarchy_order(&nodes);
    let rest_world = world_matrices(&nodes, &order, Quat::IDENTITY, |node| nodes[node].local_matrix());

    let mut humanoid = Humanoid::default();
    if dancer {
        humanoid.set(Bone::Hips, hips);
        for &bone in Bone::ALL {
            if let Some(index) = names.find(mmd_names(bone)) {
                humanoid.set(bone, index);
            }
        }
        let missing = humanoid.missing_required();
        if !missing.is_empty() {
            return Err(tr!(
                "The model lacks MMD's standard bones for {bones}, so it cannot dance",
                bones = format!("{missing:?}")
            ));
        }
    }

    let (vertex_set, primitives, materials_used) = mesh(mmd, &mut warnings);
    let textures: Vec<TextureRef> = (0..mmd.textures.len())
        .map(|image| TextureRef {
            image: Some(image),
            sampler: Default::default(),
        })
        .collect();
    let images = read_textures(mmd, folder, &materials_used, &mut warnings);
    let materials: Vec<Material> = mmd
        .materials
        .iter()
        .enumerate()
        .map(|(index, material)| convert_material(material, index, &images))
        .collect();

    let humanoid_nodes: HashSet<usize> = Bone::ALL.iter().filter_map(|&bone| humanoid.node(bone)).collect();
    let (expressions, targets) = expressions(mmd);
    let target_count = targets.len();
    let mut vertex_set = vertex_set;
    vertex_set.targets = targets;
    let joints: Vec<usize> = (0..bone_count).collect();
    let inverse_bind: Vec<Mat4> = joints.iter().map(|&joint| rest_world[joint].inverse()).collect();
    let instance = MeshInstance {
        node: hips,
        primitives: (0..primitives.len()).collect(),
        joints,
        inverse_bind,
        default_weights: vec![0.0; target_count],
    };
    let (springs, colliders) = if dancer { springs(mmd, &nodes, &humanoid_nodes) } else { (Vec::new(), Vec::new()) };

    let title = [&mmd.name, &mmd.english_name, &fallback_title.to_owned()]
        .into_iter()
        .find(|name| !name.trim().is_empty())
        .cloned();
    let mut model = Model {
        id: id.to_owned(),
        meta: Meta {
            title,
            license: Some(TERMS.to_owned()),
            ..Meta::default()
        },
        nodes,
        order,
        root_rotation: Quat::IDENTITY,
        rest_world,
        rest_pose: RestPose::Mmd,
        humanoid,
        vertex_sets: vec![vertex_set],
        primitives,
        instances: vec![instance],
        materials,
        textures,
        images,
        expressions,
        springs,
        colliders,
        constraints: Vec::new(),
        bounds: (Vec3::ZERO, Vec3::ZERO),
        warning: None,
    };
    model.bounds = model.rest_bounds().ok_or_else(|| tr!("The model has no visible meshes"))?;
    if !warnings.is_empty() {
        model.warning = Some(tr!("This model loaded, but {problems}.", problems = warnings.join("; ")));
    }
    Ok(model)
}

/// Whether `node` is `ancestor` or below it.
fn is_below(parents: &[Option<usize>], mut node: usize, ancestor: usize) -> bool {
    for _ in 0..parents.len() {
        if node == ancestor {
            return true;
        }
        match parents[node] {
            Some(parent) => node = parent,
            None => return false,
        }
    }
    false
}

/// The vertices, one primitive per material, and which materials have triangles.
fn mesh(mmd: &MmdModel, warnings: &mut Vec<String>) -> (VertexSet, Vec<Primitive>, Vec<bool>) {
    let vertex_count = mmd.vertices.len();
    let bone_count = mmd.bones.len();
    let mut set = VertexSet::default();
    for vertex in &mmd.vertices {
        set.positions.push(position(vertex.position).to_array());
        set.normals.push(direction(vertex.normal).try_normalize().unwrap_or(Vec3::Z).to_array());
        set.uvs.push(vertex.uv.to_array());
        let mut joints = [0u16; 4];
        let mut weights = [0.0f32; 4];
        for slot in 0..4 {
            if vertex.weights[slot] > 0.0 && vertex.bones[slot] < bone_count {
                joints[slot] = vertex.bones[slot] as u16;
                weights[slot] = vertex.weights[slot];
            }
        }
        let total: f32 = weights.iter().sum();
        if total > 0.0 {
            weights = weights.map(|weight| weight / total);
        }
        set.joints.push(joints);
        set.weights.push(weights);
    }

    let mut primitives = Vec::new();
    let mut used = vec![false; mmd.materials.len()];
    let mut start = 0usize;
    let mut dropped = false;
    for (material, info) in mmd.materials.iter().enumerate() {
        let end = start.saturating_add(info.index_count).min(mmd.indices.len());
        let mut indices = Vec::with_capacity(end.saturating_sub(start));
        for triangle in mmd.indices.get(start..end).unwrap_or_default().chunks_exact(3) {
            if triangle.iter().all(|&index| (index as usize) < vertex_count) {
                // Mirroring Z turns the triangles inside out; swapping two corners turns them back.
                indices.extend_from_slice(&[triangle[0], triangle[2], triangle[1]]);
            } else {
                dropped = true;
            }
        }
        start = end;
        if !indices.is_empty() && info.diffuse.w > 0.0 {
            used[material] = true;
            primitives.push(Primitive {
                vertex_set: 0,
                indices,
                material,
            });
        }
    }
    if dropped {
        warnings.push(tr!("some of its triangles point at vertices it does not have").to_owned());
    }
    (set, primitives, used)
}

/// Decodes the textures that the drawn materials use, from files next to the model.
fn read_textures(mmd: &MmdModel, folder: &Path, used: &[bool], warnings: &mut Vec<String>) -> Vec<Option<DecodedImage>> {
    let mut needed = HashSet::new();
    for (material, &used) in mmd.materials.iter().zip(used) {
        if !used {
            continue;
        }
        needed.extend(material.texture);
        if material.sphere_mode == SphereMode::Add {
            needed.extend(material.sphere);
        }
        if let Toon::Texture(toon) = material.toon {
            needed.insert(toon);
        }
    }
    let mut needed: Vec<usize> = needed.into_iter().filter(|&texture| texture < mmd.textures.len()).collect();
    needed.sort_unstable();

    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
    let chunk = needed.len().div_ceil(threads).max(1);
    let decoded: Vec<(usize, Result<DecodedImage, String>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = needed
            .chunks(chunk)
            .map(|textures| {
                scope.spawn(move || {
                    textures
                        .iter()
                        .map(|&texture| {
                            let result = find_file(folder, &mmd.textures[texture])
                                .ok_or_else(|| String::from("missing"))
                                .and_then(|path| std::fs::read(path).map_err(|err| err.to_string()))
                                .and_then(|bytes| decode_image_bytes(&bytes));
                            (texture, result)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    });

    let mut images: Vec<Option<DecodedImage>> = (0..mmd.textures.len()).map(|_| None).collect();
    let mut failed = Vec::new();
    for (texture, result) in decoded {
        match result {
            Ok(image) => images[texture] = Some(image),
            Err(_) => failed.push(mmd.textures[texture].clone()),
        }
    }
    if !failed.is_empty() {
        failed.sort();
        warnings.push(tr!("these textures could not be read: {files}", files = failed.join(", ")));
    }
    images
}

/// A file named in a model, found whatever its letter case: models made on Windows often name
/// their textures in a different case than the files have.
fn find_file(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = folder.to_path_buf();
    for part in relative.split(['\\', '/']).filter(|part| !part.is_empty() && *part != ".") {
        if part == ".." {
            path.pop();
            continue;
        }
        let exact = path.join(part);
        if exact.exists() {
            path = exact;
            continue;
        }
        let lower = part.to_lowercase();
        let found = std::fs::read_dir(&path)
            .ok()?
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == lower)?;
        path = found.path();
    }
    path.is_file().then_some(path)
}

fn convert_material(mmd: &format::Material, index: usize, images: &[Option<DecodedImage>]) -> Material {
    let lit = (mmd.diffuse.truncate() * LIGHT + mmd.ambient).clamp(Vec3::ZERO, Vec3::ONE);
    let [r, g, b, _] = srgb_to_linear([lit.x, lit.y, lit.z, 1.0]);
    let alpha = mmd.diffuse.w.clamp(0.0, 1.0);

    // The toon texture's darkest corner tints the shaded side.
    let shade = match mmd.toon {
        Toon::Texture(toon) => images
            .get(toon)
            .and_then(Option::as_ref)
            .and_then(|image| {
                let pixel = (image.height as usize - 1) * image.width as usize * 4;
                let rgba = image.pixels.get(pixel..pixel + 4)?;
                let [r, g, b, _] = srgb_to_linear([rgba[0], rgba[1], rgba[2], 255].map(|c| f32::from(c) / 255.0));
                Some([r, g, b])
            })
            .unwrap_or([SHARED_TOON_SHADE; 3]),
        Toon::Shared(_) | Toon::None => [SHARED_TOON_SHADE; 3],
    };

    let texture = mmd.texture.filter(|&texture| images.get(texture).is_some_and(Option::is_some));
    let alpha_mode = if alpha < 0.999 {
        AlphaMode::Blend
    } else {
        match texture.and_then(|texture| images[texture].as_ref()).map(alpha_kind) {
            Some(AlphaKind::Cutout) => AlphaMode::Mask,
            Some(AlphaKind::Smooth) => AlphaMode::Blend,
            _ => AlphaMode::Opaque,
        }
    };
    let matcap = mmd
        .sphere
        .filter(|&sphere| mmd.sphere_mode == SphereMode::Add && images.get(sphere).is_some_and(Option::is_some));
    let edge = mmd.edge && mmd.edge_size > 0.0 && mmd.edge_color.w > 0.0;
    let [edge_r, edge_g, edge_b, _] = srgb_to_linear(mmd.edge_color.to_array());

    Material {
        base_color: [r, g, b, alpha],
        base_texture: texture.map(|texture| TextureSlot { texture }),
        alpha_mode,
        alpha_cutoff: 0.5,
        double_sided: mmd.double_sided,
        shade_color: [r * shade[0], g * shade[1], b * shade[2]],
        shade_range: [-0.1, 0.1],
        matcap_color: [1.0; 3],
        matcap_texture: matcap.map(|texture| TextureSlot { texture }),
        outline_mode: if edge { OutlineMode::Screen } else { OutlineMode::None },
        outline_width: if edge { EDGE_WIDTH * mmd.edge_size } else { 0.0 },
        outline_color: [edge_r, edge_g, edge_b],
        outline_lighting_mix: 0.0,
        // MMD draws its materials in order, writing depth as it goes.
        render_order: index as i32,
        z_write: true,
        ..Material::default()
    }
}

enum AlphaKind {
    Opaque,
    /// Fully transparent or fully opaque, like eyelashes and hair tips.
    Cutout,
    /// Partly transparent.
    Smooth,
}

fn alpha_kind(image: &DecodedImage) -> AlphaKind {
    let mut transparent = 0usize;
    let mut partial = 0usize;
    for alpha in image.pixels.iter().skip(3).step_by(4) {
        match alpha {
            0..=15 => transparent += 1,
            240..=255 => {}
            _ => partial += 1,
        }
    }
    let pixels = image.pixels.len() / 4;
    if transparent + partial == 0 {
        AlphaKind::Opaque
    } else if partial * 20 < pixels.max(1) {
        AlphaKind::Cutout
    } else {
        AlphaKind::Smooth
    }
}

/// MMD's standard face morphs for each expression, with how much of each.
fn expression_morphs(preset: Preset) -> &'static [(&'static [&'static str], f32)] {
    match preset {
        Preset::Blink => &[(&["まばたき", "blink"], 1.0)],
        Preset::Happy => &[(&["笑い", "smile"], 1.0), (&["にこり", "cheerful"], 1.0)],
        Preset::Relaxed => &[(&["なごみ", "calm"], 1.0)],
        Preset::Surprised => &[(&["びっくり", "surprised"], 1.0), (&["上", "upper"], 0.5)],
        Preset::Sad => &[(&["困る", "sadness"], 1.0)],
        Preset::Aa => &[(&["あ", "a"], 1.0)],
        Preset::Oh => &[(&["お", "o"], 1.0)],
    }
}

/// The expressions, and the morph targets of the vertex morphs they use.
fn expressions(mmd: &MmdModel) -> (HashMap<Preset, Expression>, Vec<MorphTarget>) {
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (index, morph) in mmd.morphs.iter().enumerate().rev() {
        by_name.insert(normalize_name(&morph.name), index);
        if !morph.english.trim().is_empty() {
            by_name.insert(normalize_name(&morph.english).to_lowercase(), index);
        }
    }
    let find = |names: &[&str]| {
        names.iter().find_map(|name| {
            let name = normalize_name(name);
            by_name.get(&name).or_else(|| by_name.get(&name.to_lowercase())).copied()
        })
    };

    let mut targets = Vec::new();
    let mut target_of_morph: HashMap<usize, usize> = HashMap::new();
    let mut expressions = HashMap::new();
    for preset in [
        Preset::Blink,
        Preset::Happy,
        Preset::Relaxed,
        Preset::Surprised,
        Preset::Sad,
        Preset::Aa,
        Preset::Oh,
    ] {
        let mut binds = Vec::new();
        for &(names, weight) in expression_morphs(preset) {
            if let Some(morph) = find(names) {
                vertex_morphs(mmd, morph, weight, 0, &mut |morph, weight| {
                    let target = *target_of_morph.entry(morph).or_insert_with(|| {
                        targets.push(morph_target(mmd, morph));
                        targets.len() - 1
                    });
                    binds.push(MorphBind {
                        instance: 0,
                        target,
                        weight,
                    });
                });
            }
        }
        if !binds.is_empty() {
            let override_blink = match preset {
                Preset::Happy | Preset::Relaxed => BlinkOverride::Blend,
                _ => BlinkOverride::None,
            };
            expressions.insert(
                preset,
                Expression {
                    binds,
                    binary: false,
                    override_blink,
                },
            );
        }
    }
    (expressions, targets)
}

/// Calls `found` with each vertex morph that `morph` moves, with its weight, looking into
/// groups of morphs.
fn vertex_morphs(mmd: &MmdModel, morph: usize, weight: f32, depth: usize, found: &mut dyn FnMut(usize, f32)) {
    match mmd.morphs.get(morph).map(|morph| &morph.kind) {
        Some(MorphKind::Vertex(_)) => found(morph, weight),
        Some(MorphKind::Group(members)) if depth < 4 => {
            for &(member, share) in members {
                vertex_morphs(mmd, member, weight * share, depth + 1, found);
            }
        }
        _ => {}
    }
}

fn morph_target(mmd: &MmdModel, morph: usize) -> MorphTarget {
    let mut target = MorphTarget::default();
    if let MorphKind::Vertex(offsets) = &mmd.morphs[morph].kind {
        for &(vertex, offset) in offsets {
            if vertex < mmd.vertices.len() {
                target.indices.push(vertex as u32);
                target.positions.push(position(offset).to_array());
                target.normals.push([0.0; 3]);
            }
        }
    }
    target
}

/// Spring bones for the bones that MMD's physics moves, and colliders for the bodies that follow
/// the dancing bones.
fn springs(mmd: &MmdModel, nodes: &[Node], humanoid: &HashSet<usize>) -> (Vec<SpringPair>, Vec<Collider>) {
    let bone_count = mmd.bones.len();
    let mut colliders = Vec::new();
    let mut collider_groups = Vec::new();
    for body in &mmd.bodies {
        let Some(bone) = body.bone.filter(|&bone| bone < bone_count) else {
            continue;
        };
        if body.dynamic {
            continue;
        }
        let center = position(body.position) - position(mmd.bones[bone].position);
        let size = body.size * METERS_PER_UNIT;
        let (offset, tail, radius) = match body.shape {
            Shape::Sphere => (center, None, size.x),
            Shape::Box => (center, None, size.x.min(size.y).min(size.z)),
            Shape::Capsule => {
                let turn = rotation(Quat::from_euler(EulerRot::YXZ, body.rotation.y, body.rotation.x, body.rotation.z));
                let half = turn * Vec3::Y * (size.y / 2.0);
                (center - half, Some(center + half), size.x)
            }
        };
        if radius > 0.0 {
            colliders.push(Collider {
                node: bone,
                offset,
                tail,
                radius,
            });
            collider_groups.push(body.group);
        }
    }

    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    for body in mmd.bodies.iter().filter(|body| body.dynamic) {
        let Some(bone) = body.bone.filter(|&bone| bone < bone_count) else {
            continue;
        };
        if humanoid.contains(&bone) || !seen.insert(bone) {
            continue;
        }
        let tail = match nodes[bone].children.first() {
            Some(&child) => Tail::Node(child),
            None => {
                let from = nodes[bone].translation.try_normalize().unwrap_or(Vec3::NEG_Y);
                Tail::Offset(from * TAIL_LENGTH)
            }
        };
        let radius = match body.shape {
            Shape::Box => body.size.x.min(body.size.y).min(body.size.z),
            _ => body.size.x,
        } * METERS_PER_UNIT;
        let settings = SpringSettings {
            hit_radius: radius.clamp(0.005, 0.1),
            stiffness: 0.8,
            gravity_power: 0.4,
            gravity_dir: Vec3::NEG_Y,
            drag_force: (0.4 + 0.5 * body.angular_damping).clamp(0.3, 0.9),
        };
        let colliders = collider_groups
            .iter()
            .enumerate()
            .filter(|&(_, &group)| body.no_collision & (1 << group) == 0)
            .map(|(collider, _)| collider)
            .collect();
        pairs.push(SpringPair {
            head: bone,
            tail,
            settings,
            colliders,
        });
    }
    pairs.sort_by_key(|pair| depth(nodes, pair.head));
    (pairs, colliders)
}

fn depth(nodes: &[Node], mut node: usize) -> usize {
    let mut depth = 0;
    while let Some(parent) = nodes[node].parent {
        node = parent;
        depth += 1;
        if depth > nodes.len() {
            break;
        }
    }
    depth
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm::mmd_format::tests::tiny_pmx;

    #[test]
    fn names_are_compared_in_half_width() {
        assert_eq!(normalize_name("左足ＩＫ"), "左足IK");
        assert_eq!(normalize_name(" 上半身２ "), "上半身2");
    }

    #[test]
    fn converts_coordinates() {
        assert_eq!(position(Vec3::new(1.0, 2.0, 3.0)), Vec3::new(0.08, 0.16, -0.24));
        // A turn about Y in MMD turns the other way once Z points the other way.
        let mmd = Quat::from_rotation_y(0.5);
        let turned = rotation(mmd) * Vec3::X;
        let expected = direction(mmd * Vec3::X);
        assert!(turned.abs_diff_eq(expected, 1e-6), "{turned} != {expected}");
    }

    #[test]
    fn a_model_without_arms_and_legs_cannot_dance() {
        let mmd = format::parse(&tiny_pmx()).unwrap();
        let error = to_model(&mmd, Path::new("."), "tiny.pmx", "tiny").err().unwrap();
        assert!(error.contains("standard bones"), "{error}");
    }

    /// Loads every MMD model in `assets/mmd/` (see `scripts/fetch-assets.sh`).
    #[test]
    fn loads_the_sample_models() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mmd");
        let mut found = Vec::new();
        for entry in walk(&root) {
            let extension = entry.extension().map(|e| e.to_string_lossy().to_lowercase());
            if matches!(extension.as_deref(), Some("pmx" | "pmd")) {
                found.push(entry);
            }
        }
        if found.is_empty() {
            eprintln!("No MMD models in {}; skipped", root.display());
            return;
        }
        for path in found {
            let model = load(&path, "sample").unwrap_or_else(|err| panic!("{err}"));
            assert!(model.humanoid.missing_required().is_empty());
            assert!(model.expressions.contains_key(&Preset::Blink), "{}: no blink", path.display());
            let height = model.bounds.1.y - model.bounds.0.y;
            assert!((1.0..2.2).contains(&height), "{}: {height} m tall", path.display());
            eprintln!(
                "{}: {} bones, {} springs, {} colliders, warning: {:?}",
                path.display(),
                model.nodes.len(),
                model.springs.len(),
                model.colliders.len(),
                model.warning
            );
        }
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(walk(&path));
            } else {
                files.push(path);
            }
        }
        files
    }
}
