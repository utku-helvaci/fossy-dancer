//! Loading a VRM model (0.x or 1.0) into plain data that the animation and the renderer use.

use super::constraint::{self, Constraint};
use super::gltf::{Glb, Sampler};
use super::humanoid::{Bone, Humanoid};
use super::material::Material;
use crate::language::{tr, translated};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Larger textures are scaled down while loading.
const MAX_TEXTURE_SIDE: u32 = 2048;
/// How far past a VRM 0.x spring bone's last node its virtual tail sits, in meters.
const VRM0_TAIL_LENGTH: f32 = 0.07;
/// Refuse absurdly large models instead of running out of memory.
const MAX_FILE_SIZE: u64 = 1 << 30;

/// The pose a model's skeleton rests in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestPose {
    /// A T-pose, as VRM requires.
    TPose,
    /// An MMD model's pose: arms down at an angle, and every bone without rotation.
    Mmd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    Vrm0,
    Vrm1,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Node {
    pub fn local_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// Vertex data, shared by the primitives that use the same accessors.
#[derive(Debug, Default)]
pub struct VertexSet {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub targets: Vec<MorphTarget>,
}

/// A morph target (blend shape), with only the vertices it moves.
#[derive(Debug, Default)]
pub struct MorphTarget {
    pub indices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

#[derive(Debug)]
pub struct Primitive {
    pub vertex_set: usize,
    pub indices: Vec<u32>,
    pub material: usize,
}

/// A node that draws a mesh.
#[derive(Debug)]
pub struct MeshInstance {
    pub node: usize,
    pub primitives: Vec<usize>,
    /// The nodes whose transforms move the vertices. A mesh without a skin has its own node as
    /// its only joint.
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
    /// Morph target weights when no expression is active.
    pub default_weights: Vec<f32>,
}

pub struct TextureRef {
    pub image: Option<usize>,
    pub sampler: Sampler,
}

pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// RGBA, 8 bits per channel, not premultiplied.
    pub pixels: Vec<u8>,
}

/// Facial expressions the dances use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Preset {
    Happy,
    Relaxed,
    Surprised,
    Sad,
    Aa,
    Oh,
    Blink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlinkOverride {
    None,
    /// The expression closes the eyes itself, so blinking stops while it shows.
    Block,
    /// Blinking fades out as the expression fades in.
    Blend,
}

#[derive(Debug, Clone)]
pub struct Expression {
    pub binds: Vec<MorphBind>,
    pub binary: bool,
    pub override_blink: BlinkOverride,
}

#[derive(Debug, Clone, Copy)]
pub struct MorphBind {
    pub instance: usize,
    pub target: usize,
    pub weight: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct SpringSettings {
    pub hit_radius: f32,
    pub stiffness: f32,
    pub gravity_power: f32,
    /// In the model's (corrected) space.
    pub gravity_dir: Vec3,
    pub drag_force: f32,
}

#[derive(Debug, Clone, Copy)]
pub enum Tail {
    Node(usize),
    /// A point in the head node's local space.
    Offset(Vec3),
}

/// One swinging section: the head node rotates so that it points at its tail.
#[derive(Debug, Clone)]
pub struct SpringPair {
    pub head: usize,
    pub tail: Tail,
    pub settings: SpringSettings,
    pub colliders: Vec<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct Collider {
    pub node: usize,
    pub offset: Vec3,
    /// The other end of a capsule.
    pub tail: Option<Vec3>,
    pub radius: f32,
}

/// Who made the model and how it may be used, from its VRM metadata.
#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub title: Option<String>,
    pub authors: Option<String>,
    pub license: Option<String>,
    pub avatar_use: Option<String>,
    pub commercial_use: Option<String>,
    pub credit_required: bool,
}

impl Meta {
    /// One line for the user: what the model is, who made it and its license.
    pub fn summary(&self) -> String {
        let title = self.title.as_deref().unwrap_or(tr!("Untitled model"));
        let mut text = match &self.authors {
            Some(authors) => tr!("{title} by {authors}", title, authors),
            None => title.to_owned(),
        };
        let mut terms = Vec::new();
        if let Some(license) = &self.license {
            terms.push(translated(license).to_owned());
        }
        if let Some(avatar_use) = &self.avatar_use {
            terms.push(tr!("avatar use: {who}", who = translated(avatar_use)));
        }
        if let Some(commercial_use) = &self.commercial_use {
            terms.push(tr!("commercial use: {how}", how = translated(commercial_use)));
        }
        if self.credit_required {
            terms.push(tr!("credit required").to_owned());
        }
        if !terms.is_empty() {
            text.push_str(&format!(" ({})", terms.join(", ")));
        }
        text
    }
}

pub struct Model {
    pub id: String,
    pub meta: Meta,
    pub nodes: Vec<Node>,
    /// Node indices with parents before children. Nodes unreachable from a root are left out.
    pub order: Vec<usize>,
    /// Rotation applied above the root nodes so that every model faces +Z. VRM 0.x models face
    /// -Z, so they are turned around.
    pub root_rotation: Quat,
    /// World transforms in the rest pose, with `root_rotation` applied.
    pub rest_world: Vec<Mat4>,
    pub rest_pose: RestPose,
    pub humanoid: Humanoid,
    pub vertex_sets: Vec<VertexSet>,
    pub primitives: Vec<Primitive>,
    pub instances: Vec<MeshInstance>,
    pub materials: Vec<Material>,
    pub textures: Vec<TextureRef>,
    pub images: Vec<Option<DecodedImage>>,
    pub expressions: HashMap<Preset, Expression>,
    pub springs: Vec<SpringPair>,
    pub colliders: Vec<Collider>,
    /// Helper bones that follow other bones, parents first.
    pub constraints: Vec<Constraint>,
    /// Corners of the box around the model in the rest pose.
    pub bounds: (Vec3, Vec3),
    /// Something worth telling the user about how the model was read.
    pub warning: Option<String>,
}

impl Model {
    /// Loads a VRM model, or an MMD model (PMX or PMD).
    pub fn load(path: &Path, id: &str) -> Result<Model, String> {
        let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
        if matches!(extension.as_deref(), Some("pmx" | "pmd")) {
            return super::mmd::load(path, id);
        }
        let size = std::fs::metadata(path)
            .map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?
            .len();
        if size > MAX_FILE_SIZE {
            return Err(tr!("{file} is too large to load", file = path.display()));
        }
        let bytes = std::fs::read(path).map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?;
        Model::from_glb(&bytes, id).map_err(|err| tr!("Could not load {file}: {err}", file = path.display(), err))
    }

    pub fn from_glb(bytes: &[u8], id: &str) -> Result<Model, String> {
        let glb = Glb::parse(bytes)?;
        let extensions = glb.doc.extensions.clone().unwrap_or(Value::Null);
        let (version, vrm) = if let Some(vrm) = extensions.get("VRMC_vrm") {
            (Version::Vrm1, vrm)
        } else if let Some(vrm) = extensions.get("VRM") {
            (Version::Vrm0, vrm)
        } else {
            return Err(tr!("This glTF file is not a VRM model (it has no VRM extension)").to_owned());
        };
        let vrm0 = version == Version::Vrm0;
        let mut warnings = Vec::new();

        let nodes = read_nodes(&glb)?;
        let order = hierarchy_order(&nodes);
        let root_rotation = if vrm0 {
            Quat::from_rotation_y(std::f32::consts::PI)
        } else {
            Quat::IDENTITY
        };
        let rest_world = world_matrices(&nodes, &order, root_rotation, |node| nodes[node].local_matrix());

        let humanoid = read_humanoid(&vrm["humanoid"]["humanBones"], vrm0, nodes.len());
        let missing = humanoid.missing_required();
        if !missing.is_empty() {
            return Err(tr!("The model's humanoid rig is missing bones: {bones}", bones = format!("{missing:?}")));
        }

        let mut materials: Vec<Material> = glb
            .doc
            .materials
            .iter()
            .enumerate()
            .map(|(index, json)| {
                let properties = vrm0
                    .then(|| vrm["materialProperties"].get(index))
                    .flatten();
                Material::parse(json, properties)
            })
            .collect();
        let default_material = materials.len();
        materials.push(Material::default());

        let meshes = read_meshes(&glb, &nodes, default_material, &mut warnings)?;
        let textures = read_textures(&glb, &mut materials);
        let images = decode_images(&glb, &materials, &textures, &mut warnings);

        let expressions = if vrm0 {
            read_vrm0_expressions(&vrm["blendShapeMaster"], &meshes.instances, &meshes.mesh_of_instance)
        } else {
            read_vrm1_expressions(&vrm["expressions"], &meshes.instances, &meshes.vertex_sets, &meshes.primitives)
        };

        let (springs, colliders) = if vrm0 {
            read_vrm0_springs(&vrm["secondaryAnimation"], &nodes, &rest_world, root_rotation)
        } else {
            read_vrm1_springs(extensions.get("VRMC_springBone").unwrap_or(&Value::Null), &nodes)
        };

        let constraints = match glb.json["nodes"].as_array() {
            Some(json_nodes) if !vrm0 => constraint::read(json_nodes, &nodes),
            _ => Vec::new(),
        };

        let meta = if vrm0 {
            read_vrm0_meta(&vrm["meta"])
        } else {
            read_vrm1_meta(&vrm["meta"])
        };

        let mut model = Model {
            id: id.to_owned(),
            meta,
            nodes,
            order,
            root_rotation,
            rest_world,
            rest_pose: RestPose::TPose,
            humanoid,
            vertex_sets: meshes.vertex_sets,
            primitives: meshes.primitives,
            instances: meshes.instances,
            materials,
            textures,
            images,
            expressions,
            springs,
            colliders,
            constraints,
            bounds: (Vec3::ZERO, Vec3::ZERO),
            warning: None,
        };
        model.bounds = model
            .rest_bounds()
            .ok_or_else(|| tr!("The model has no visible meshes"))?;
        if !warnings.is_empty() {
            model.warning = Some(tr!("This model loaded, but {problems}.", problems = warnings.join("; ")));
        }
        Ok(model)
    }

    /// The box around every vertex in the rest pose.
    pub(super) fn rest_bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for instance in &self.instances {
            let joints: Vec<Mat4> = instance
                .joints
                .iter()
                .zip(&instance.inverse_bind)
                .map(|(&joint, inverse_bind)| self.rest_world[joint] * *inverse_bind)
                .collect();
            let sets: HashSet<usize> = instance
                .primitives
                .iter()
                .map(|&primitive| self.primitives[primitive].vertex_set)
                .collect();
            for set in sets {
                let set = &self.vertex_sets[set];
                for ((position, joint), weight) in set.positions.iter().zip(&set.joints).zip(&set.weights) {
                    let position = Vec3::from(*position);
                    let mut skinned = Vec3::ZERO;
                    for (&joint, &weight) in joint.iter().zip(weight) {
                        if weight > 0.0 {
                            if let Some(matrix) = joints.get(usize::from(joint)) {
                                skinned += matrix.transform_point3(position) * weight;
                            }
                        }
                    }
                    min = min.min(skinned);
                    max = max.max(skinned);
                }
            }
        }
        (min.x <= max.x && min.is_finite() && max.is_finite()).then_some((min, max))
    }
}

/// The glTF textures, and every material texture slot that points at a missing texture
/// pointed nowhere.
fn read_textures(glb: &Glb, materials: &mut [Material]) -> Vec<TextureRef> {
    let textures = glb
        .doc
        .textures
        .iter()
        .map(|texture| TextureRef {
            image: texture.source.filter(|&image| image < glb.doc.images.len()),
            sampler: texture
                .sampler
                .and_then(|sampler| glb.doc.samplers.get(sampler).copied())
                .unwrap_or_default(),
        })
        .collect::<Vec<_>>();
    for material in materials {
        for slot in [
            &mut material.base_texture,
            &mut material.shade_texture,
            &mut material.emissive_texture,
            &mut material.rim_texture,
            &mut material.matcap_texture,
            &mut material.outline_width_texture,
        ] {
            if slot.is_some_and(|slot| slot.texture >= textures.len()) {
                *slot = None;
            }
        }
        if material.shade_shift_texture.is_some_and(|(slot, _)| slot.texture >= textures.len()) {
            material.shade_shift_texture = None;
        }
    }
    textures
}

impl Model {
    /// Loads a model that stands still in the scene, such as a podium: any glTF scene (`.glb`,
    /// `.gltf` or `.vrm`), an OBJ file, or an MMD model (PMX or PMD), in its rest pose.
    pub fn load_prop(path: &Path, id: &str) -> Result<Model, String> {
        let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
        let title = path.file_stem().map(|stem| stem.to_string_lossy().replace('_', " "));
        let failed = |err: String| tr!("Could not load {file}: {err}", file = path.display(), err);
        match extension.as_deref() {
            Some("pmx" | "pmd") => return super::mmd::load_prop(path, id),
            Some("obj") => return super::obj::load(path, id).map_err(failed),
            _ => {}
        }
        let size = std::fs::metadata(path)
            .map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?
            .len();
        if size > MAX_FILE_SIZE {
            return Err(tr!("{file} is too large to load", file = path.display()));
        }
        let bytes = std::fs::read(path).map_err(|err| tr!("Could not read {file}: {err}", file = path.display(), err))?;
        let folder = path.parent().unwrap_or(Path::new("."));
        let (glb, problems) = if extension.as_deref() == Some("gltf") {
            Glb::parse_gltf(&bytes, folder).map_err(failed)?
        } else {
            let mut glb = Glb::parse(&bytes).map_err(failed)?;
            let problems = glb.load_external(Some(folder)).map_err(failed)?;
            (glb, problems)
        };
        let warnings = if problems.is_empty() { Vec::new() } else { vec![tr!("{count} of its images could not be read", count = problems.len())] };
        Model::prop_from_glb(&glb, id, title, warnings).map_err(failed)
    }

    /// A `.glb` file with everything inside it, as a model that stands still.
    pub fn prop_from_glb_bytes(bytes: &[u8], id: &str, title: Option<String>) -> Result<Model, String> {
        Model::prop_from_glb(&Glb::parse(bytes)?, id, title, Vec::new())
    }

    /// A glTF scene as a model that stands still: no humanoid, springs or expressions.
    pub(super) fn prop_from_glb(glb: &Glb, id: &str, title: Option<String>, mut warnings: Vec<String>) -> Result<Model, String> {
        let nodes = read_nodes(glb)?;
        let order = hierarchy_order(&nodes);
        let rest_world = world_matrices(&nodes, &order, Quat::IDENTITY, |node| nodes[node].local_matrix());
        let mut materials: Vec<Material> = glb
            .doc
            .materials
            .iter()
            .map(|json| {
                let mut material = Material::parse(json, None);
                material.glow = material.is_light_strip(json["name"].as_str().unwrap_or_default());
                material
            })
            .collect();
        let default_material = materials.len();
        materials.push(Material::default());
        let meshes = read_meshes(glb, &nodes, default_material, &mut warnings)?;
        let textures = read_textures(glb, &mut materials);
        let images = decode_images(glb, &materials, &textures, &mut warnings);
        let mut model = Model {
            id: id.to_owned(),
            meta: Meta {
                title,
                ..Meta::default()
            },
            nodes,
            order,
            root_rotation: Quat::IDENTITY,
            rest_world,
            rest_pose: RestPose::TPose,
            humanoid: Humanoid::default(),
            vertex_sets: meshes.vertex_sets,
            primitives: meshes.primitives,
            instances: meshes.instances,
            materials,
            textures,
            images,
            expressions: HashMap::new(),
            springs: Vec::new(),
            colliders: Vec::new(),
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

    /// The skinning matrices of the rest pose, each after `transform`, as a frame to draw.
    pub fn rest_frame(&self, transform: Mat4) -> super::performer::Frame {
        super::performer::Frame {
            joints: self
                .instances
                .iter()
                .map(|instance| {
                    instance
                        .joints
                        .iter()
                        .zip(&instance.inverse_bind)
                        .map(|(&joint, inverse_bind)| transform * self.rest_world[joint] * *inverse_bind)
                        .collect()
                })
                .collect(),
            weights: self.instances.iter().map(|instance| instance.default_weights.clone()).collect(),
            marks: None,
        }
    }

    /// Every triangle of the rest pose, in model space.
    pub fn rest_triangles(&self) -> Vec<[Vec3; 3]> {
        let mut triangles = Vec::new();
        for instance in &self.instances {
            let joints: Vec<Mat4> = instance
                .joints
                .iter()
                .zip(&instance.inverse_bind)
                .map(|(&joint, inverse_bind)| self.rest_world[joint] * *inverse_bind)
                .collect();
            for &primitive in &instance.primitives {
                let primitive = &self.primitives[primitive];
                let set = &self.vertex_sets[primitive.vertex_set];
                let skinned = |index: u32| {
                    let index = index as usize;
                    let position = Vec3::from(set.positions[index]);
                    let mut point = Vec3::ZERO;
                    for (&joint, &weight) in set.joints[index].iter().zip(&set.weights[index]) {
                        if let Some(matrix) = joints.get(usize::from(joint)).filter(|_| weight > 0.0) {
                            point += matrix.transform_point3(position) * weight;
                        }
                    }
                    point
                };
                for triangle in primitive.indices.chunks_exact(3) {
                    triangles.push([skinned(triangle[0]), skinned(triangle[1]), skinned(triangle[2])]);
                }
            }
        }
        triangles
    }
}

pub(super) fn read_nodes(glb: &Glb) -> Result<Vec<Node>, String> {
    let count = glb.doc.nodes.len();
    let mut nodes: Vec<Node> = glb
        .doc
        .nodes
        .iter()
        .map(|node| {
            let (scale, rotation, translation) = match node.matrix {
                Some(matrix) => Mat4::from_cols_array(&matrix).to_scale_rotation_translation(),
                None => (
                    node.scale.map_or(Vec3::ONE, Vec3::from),
                    node.rotation.map_or(Quat::IDENTITY, |r| Quat::from_array(r).normalize()),
                    node.translation.map_or(Vec3::ZERO, Vec3::from),
                ),
            };
            let finite = scale.is_finite() && rotation.is_finite() && translation.is_finite();
            Node {
                parent: None,
                children: node.children.iter().copied().filter(|&child| child < count).collect(),
                translation: if finite { translation } else { Vec3::ZERO },
                rotation: if finite { rotation } else { Quat::IDENTITY },
                scale: if finite { scale } else { Vec3::ONE },
            }
        })
        .collect();

    for parent in 0..count {
        for child in nodes[parent].children.clone() {
            if nodes[child].parent.is_some() || child == parent {
                return Err(tr!("Node {child} has more than one parent", child));
            }
            nodes[child].parent = Some(parent);
        }
    }
    Ok(nodes)
}

/// Parents before children, starting from every node without a parent. Nodes in a cycle are
/// never reached, so they are left out.
pub(super) fn hierarchy_order(nodes: &[Node]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..nodes.len())
        .filter(|&node| nodes[node].parent.is_none())
        .collect();
    let mut next = 0;
    while next < order.len() {
        let node = order[next];
        order.extend_from_slice(&nodes[node].children);
        next += 1;
    }
    order
}

/// World matrices for the given local matrices, with `root_rotation` above the roots.
pub fn world_matrices(
    nodes: &[Node],
    order: &[usize],
    root_rotation: Quat,
    local: impl Fn(usize) -> Mat4,
) -> Vec<Mat4> {
    let root = Mat4::from_quat(root_rotation);
    let mut world = vec![Mat4::IDENTITY; nodes.len()];
    for &node in order {
        let parent = nodes[node].parent.map_or(root, |parent| world[parent]);
        world[node] = parent * local(node);
    }
    world
}

/// The world matrix above a node: its parent's, or the root rotation for a root.
pub fn parent_world(model: &Model, world: &[Mat4], node: usize) -> Mat4 {
    model.nodes[node]
        .parent
        .map_or_else(|| Mat4::from_quat(model.root_rotation), |parent| world[parent])
}

/// Recomputes the world matrices of a node and everything below it from local transforms
/// (translation, rotation, scale).
pub fn update_subtree(model: &Model, locals: &[(Vec3, Quat, Vec3)], world: &mut [Mat4], node: usize) {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        let (translation, rotation, scale) = locals[node];
        world[node] = parent_world(model, world, node)
            * Mat4::from_scale_rotation_translation(scale, rotation, translation);
        stack.extend_from_slice(&model.nodes[node].children);
    }
}

fn read_humanoid(bones: &Value, vrm0: bool, node_count: usize) -> Humanoid {
    let mut humanoid = Humanoid::default();
    let mut add = |name: &str, node: &Value| {
        let bone = Bone::from_name(name, vrm0);
        let node = node.as_u64().map(|node| node as usize).filter(|&node| node < node_count);
        if let (Some(bone), Some(node)) = (bone, node) {
            humanoid.set(bone, node);
        }
    };
    if vrm0 {
        for bone in bones.as_array().into_iter().flatten() {
            add(bone["bone"].as_str().unwrap_or_default(), &bone["node"]);
        }
    } else {
        for (name, bone) in bones.as_object().into_iter().flatten() {
            add(name, &bone["node"]);
        }
    }
    humanoid
}

struct Meshes {
    vertex_sets: Vec<VertexSet>,
    primitives: Vec<Primitive>,
    instances: Vec<MeshInstance>,
    /// The glTF mesh each instance draws.
    mesh_of_instance: Vec<usize>,
}

#[derive(Hash, PartialEq, Eq)]
struct VertexKey {
    attributes: Vec<Option<usize>>,
    targets: Vec<(Option<usize>, Option<usize>)>,
    skinned: bool,
}

fn read_meshes(
    glb: &Glb,
    nodes: &[Node],
    default_material: usize,
    warnings: &mut Vec<String>,
) -> Result<Meshes, String> {
    let mut meshes = Meshes {
        vertex_sets: Vec::new(),
        primitives: Vec::new(),
        instances: Vec::new(),
        mesh_of_instance: Vec::new(),
    };
    let mut sets_by_key: HashMap<VertexKey, usize> = HashMap::new();
    let mut skipped_primitives = 0;

    for (node_index, node) in glb.doc.nodes.iter().enumerate() {
        let Some(mesh_index) = node.mesh else {
            continue;
        };
        let Some(mesh) = glb.doc.meshes.get(mesh_index) else {
            continue;
        };

        let skin = node.skin.and_then(|skin| glb.doc.skins.get(skin));
        let (joints, inverse_bind) = match skin {
            Some(skin) => {
                let joints: Vec<usize> = skin
                    .joints
                    .iter()
                    .map(|&joint| joint.min(nodes.len().saturating_sub(1)))
                    .collect();
                let inverse_bind = match skin.inverse_bind_matrices {
                    Some(accessor) => glb
                        .read_floats(accessor, 16)?
                        .chunks_exact(16)
                        .map(Mat4::from_cols_slice)
                        .collect(),
                    None => vec![Mat4::IDENTITY; joints.len()],
                };
                if inverse_bind.len() < joints.len() || joints.len() > u16::MAX as usize {
                    return Err(tr!("A skin has fewer inverse bind matrices than joints").to_owned());
                }
                (joints, inverse_bind)
            }
            None => (vec![node_index], vec![Mat4::IDENTITY]),
        };

        let mut primitive_indices = Vec::new();
        for primitive in &mesh.primitives {
            if primitive.mode.unwrap_or(4) != 4 {
                skipped_primitives += 1;
                continue;
            }
            let Some(&position) = primitive.attributes.get("POSITION") else {
                skipped_primitives += 1;
                continue;
            };
            let attribute = |name: &str| primitive.attributes.get(name).copied();
            let key = VertexKey {
                attributes: vec![
                    Some(position),
                    attribute("NORMAL"),
                    attribute("TEXCOORD_0"),
                    attribute("JOINTS_0"),
                    attribute("WEIGHTS_0"),
                ],
                targets: primitive
                    .targets
                    .iter()
                    .map(|target| (target.get("POSITION").copied(), target.get("NORMAL").copied()))
                    .collect(),
                skinned: skin.is_some(),
            };

            let set_index = match sets_by_key.get(&key) {
                Some(&set) => set,
                None => {
                    let set = read_vertex_set(glb, &key, primitive.indices, joints.len())?;
                    meshes.vertex_sets.push(set);
                    let index = meshes.vertex_sets.len() - 1;
                    sets_by_key.insert(key, index);
                    index
                }
            };

            let vertex_count = meshes.vertex_sets[set_index].positions.len() as u32;
            let mut indices = match primitive.indices {
                Some(accessor) => glb.read_ints(accessor, 1)?,
                None => (0..vertex_count).collect(),
            };
            indices.truncate(indices.len() / 3 * 3);
            // Drop triangles that point past the vertices.
            let mut valid = Vec::with_capacity(indices.len());
            for triangle in indices.chunks_exact(3) {
                if triangle.iter().all(|&index| index < vertex_count) {
                    valid.extend_from_slice(triangle);
                }
            }
            meshes.primitives.push(Primitive {
                vertex_set: set_index,
                indices: valid,
                material: primitive
                    .material
                    .filter(|&material| material < default_material)
                    .unwrap_or(default_material),
            });
            primitive_indices.push(meshes.primitives.len() - 1);
        }

        let target_count = mesh
            .primitives
            .iter()
            .map(|primitive| primitive.targets.len())
            .max()
            .unwrap_or(0);
        let mut default_weights = node
            .weights
            .clone()
            .unwrap_or_else(|| mesh.weights.clone());
        default_weights.resize(target_count, 0.0);

        meshes.instances.push(MeshInstance {
            node: node_index,
            primitives: primitive_indices,
            joints,
            inverse_bind,
            default_weights,
        });
        meshes.mesh_of_instance.push(mesh_index);
    }

    if skipped_primitives > 0 {
        warnings.push(tr!("{count} parts that are not triangle meshes were skipped", count = skipped_primitives));
    }
    Ok(meshes)
}

fn read_vertex_set(
    glb: &Glb,
    key: &VertexKey,
    indices: Option<usize>,
    joint_count: usize,
) -> Result<VertexSet, String> {
    let [position, normal, uv, joints, weights] = key.attributes[..] else {
        unreachable!("vertex keys have five attributes");
    };
    let positions = as_vec3(&glb.read_floats(position.unwrap_or_default(), 3)?);
    let count = positions.len();
    let fill = |values: Vec<[f32; 3]>| (values.len() == count).then_some(values);

    let normals = match normal {
        Some(accessor) => fill(as_vec3(&glb.read_floats(accessor, 3)?)),
        None => None,
    };
    let normals = match normals {
        Some(normals) => normals,
        None => {
            let indices = match indices {
                Some(accessor) => glb.read_ints(accessor, 1)?,
                None => (0..count as u32).collect(),
            };
            smooth_normals(&positions, &indices)
        }
    };

    let uvs = match uv {
        Some(accessor) => glb
            .read_floats(accessor, 2)?
            .chunks_exact(2)
            .map(|uv| [uv[0], uv[1]])
            .collect(),
        None => vec![[0.0; 2]; count],
    };

    let (joint_values, weight_values) = match (key.skinned, joints, weights) {
        (true, Some(joints), Some(weights)) => {
            let joints = glb.read_ints(joints, 4)?;
            let weights = glb.read_floats(weights, 4)?;
            let mut joint_values = Vec::with_capacity(count);
            let mut weight_values = Vec::with_capacity(count);
            for (joint, weight) in joints.chunks_exact(4).zip(weights.chunks_exact(4)) {
                let mut j = [0u16; 4];
                let mut w = [0.0f32; 4];
                for slot in 0..4 {
                    let valid = (joint[slot] as usize) < joint_count && weight[slot].is_finite();
                    j[slot] = if valid { joint[slot] as u16 } else { 0 };
                    w[slot] = if valid { weight[slot].max(0.0) } else { 0.0 };
                }
                let sum: f32 = w.iter().sum();
                if sum > 1e-6 {
                    w.iter_mut().for_each(|weight| *weight /= sum);
                } else {
                    w = [1.0, 0.0, 0.0, 0.0];
                }
                joint_values.push(j);
                weight_values.push(w);
            }
            (joint_values, weight_values)
        }
        _ => (vec![[0; 4]; count], vec![[1.0, 0.0, 0.0, 0.0]; count]),
    };

    let mut targets = Vec::new();
    for &(target_position, target_normal) in &key.targets {
        let read = |accessor: Option<usize>| -> Result<Vec<[f32; 3]>, String> {
            Ok(match accessor {
                Some(accessor) => fill(as_vec3(&glb.read_floats(accessor, 3)?)).unwrap_or_default(),
                None => Vec::new(),
            })
        };
        let delta_positions = read(target_position)?;
        let delta_normals = read(target_normal)?;
        let mut target = MorphTarget::default();
        for vertex in 0..count {
            let position = delta_positions.get(vertex).copied().unwrap_or_default();
            let normal = delta_normals.get(vertex).copied().unwrap_or_default();
            if position != [0.0; 3] || normal != [0.0; 3] {
                target.indices.push(vertex as u32);
                target.positions.push(position);
                target.normals.push(normal);
            }
        }
        targets.push(target);
    }

    if uvs.len() != count || joint_values.len() != count || weight_values.len() != count {
        return Err(tr!("A mesh's vertex attributes have different lengths").to_owned());
    }
    Ok(VertexSet {
        positions,
        normals,
        uvs,
        joints: joint_values,
        weights: weight_values,
        targets,
    })
}

fn as_vec3(values: &[f32]) -> Vec<[f32; 3]> {
    values.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect()
}

fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for triangle in indices.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|i| i as usize);
        if a >= positions.len() || b >= positions.len() || c >= positions.len() {
            continue;
        }
        let [pa, pb, pc] = [a, b, c].map(|i| Vec3::from(positions[i]));
        let normal = (pb - pa).cross(pc - pa);
        for vertex in [a, b, c] {
            normals[vertex] += normal;
        }
    }
    normals
        .into_iter()
        .map(|normal| normal.try_normalize().unwrap_or(Vec3::Y).to_array())
        .collect()
}

fn decode_images(
    glb: &Glb,
    materials: &[Material],
    textures: &[TextureRef],
    warnings: &mut Vec<String>,
) -> Vec<Option<DecodedImage>> {
    let needed: HashSet<usize> = materials
        .iter()
        .flat_map(Material::textures)
        .filter_map(|(texture, _)| textures.get(texture)?.image)
        .collect();
    let mut needed: Vec<usize> = needed.into_iter().collect();
    needed.sort_unstable();

    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
    let chunk = needed.len().div_ceil(threads).max(1);
    let decoded: Vec<(usize, Result<DecodedImage, String>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = needed
            .chunks(chunk)
            .map(|images| {
                scope.spawn(move || {
                    images
                        .iter()
                        .map(|&image| (image, decode_image(glb, image)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    });

    let mut images: Vec<Option<DecodedImage>> = (0..glb.doc.images.len()).map(|_| None).collect();
    let mut failed = 0;
    for (index, result) in decoded {
        match result {
            Ok(image) => images[index] = Some(image),
            Err(_) => failed += 1,
        }
    }
    if failed > 0 {
        warnings.push(tr!("{count} of its textures could not be read", count = failed));
    }
    images
}

fn decode_image(glb: &Glb, index: usize) -> Result<DecodedImage, String> {
    decode_image_bytes(glb.image_bytes(index)?)
}

/// Decodes an image file's bytes (PNG, JPEG, BMP, TGA, DDS or GIF), scaling large ones down.
pub(super) fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    let mut image = image::load_from_memory(bytes)
        .map_err(|err| err.to_string())?
        .into_rgba8();
    if image.width() > MAX_TEXTURE_SIDE || image.height() > MAX_TEXTURE_SIDE {
        let scale = f64::from(MAX_TEXTURE_SIDE) / f64::from(image.width().max(image.height()));
        let width = ((f64::from(image.width()) * scale).round() as u32).max(1);
        let height = ((f64::from(image.height()) * scale).round() as u32).max(1);
        image = image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle);
    }
    Ok(DecodedImage {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

fn preset_vrm1(name: &str) -> Option<Preset> {
    Some(match name {
        "happy" => Preset::Happy,
        "relaxed" => Preset::Relaxed,
        "surprised" => Preset::Surprised,
        "sad" => Preset::Sad,
        "aa" => Preset::Aa,
        "oh" => Preset::Oh,
        "blink" => Preset::Blink,
        _ => return None,
    })
}

fn preset_vrm0(name: &str) -> Option<Preset> {
    Some(match name {
        "joy" => Preset::Happy,
        "fun" => Preset::Relaxed,
        "sorrow" => Preset::Sad,
        "a" => Preset::Aa,
        "o" => Preset::Oh,
        "blink" => Preset::Blink,
        _ => return None,
    })
}

fn read_vrm1_expressions(
    expressions: &Value,
    instances: &[MeshInstance],
    vertex_sets: &[VertexSet],
    primitives: &[Primitive],
) -> HashMap<Preset, Expression> {
    let target_count = |instance: &MeshInstance| {
        instance
            .primitives
            .iter()
            .map(|&primitive| vertex_sets[primitives[primitive].vertex_set].targets.len())
            .max()
            .unwrap_or(0)
    };
    let mut out = HashMap::new();
    for (name, expression) in expressions["preset"].as_object().into_iter().flatten() {
        let Some(preset) = preset_vrm1(name) else {
            continue;
        };
        let binds = expression["morphTargetBinds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|bind| {
                let node = bind["node"].as_u64()? as usize;
                let target = bind["index"].as_u64()? as usize;
                let instance = instances.iter().position(|instance| instance.node == node)?;
                (target < target_count(&instances[instance])).then_some(MorphBind {
                    instance,
                    target,
                    weight: bind["weight"].as_f64().unwrap_or(1.0) as f32,
                })
            })
            .collect();
        let override_blink = match expression["overrideBlink"].as_str() {
            Some("block") => BlinkOverride::Block,
            Some("blend") => BlinkOverride::Blend,
            _ => BlinkOverride::None,
        };
        out.insert(
            preset,
            Expression {
                binds,
                binary: expression["isBinary"].as_bool().unwrap_or(false),
                override_blink,
            },
        );
    }
    out
}

fn read_vrm0_expressions(
    master: &Value,
    instances: &[MeshInstance],
    mesh_of_instance: &[usize],
) -> HashMap<Preset, Expression> {
    let mut out = HashMap::new();
    for group in master["blendShapeGroups"].as_array().into_iter().flatten() {
        let Some(preset) = group["presetName"].as_str().and_then(preset_vrm0) else {
            continue;
        };
        let mut binds = Vec::new();
        for bind in group["binds"].as_array().into_iter().flatten() {
            let (Some(mesh), Some(target)) = (bind["mesh"].as_u64(), bind["index"].as_u64()) else {
                continue;
            };
            let weight = bind["weight"].as_f64().unwrap_or(100.0) as f32 / 100.0;
            for (instance, &instance_mesh) in mesh_of_instance.iter().enumerate() {
                if instance_mesh == mesh as usize && (target as usize) < instances[instance].default_weights.len() {
                    binds.push(MorphBind {
                        instance,
                        target: target as usize,
                        weight,
                    });
                }
            }
        }
        // VRM 0.x has no overrides, but emotions usually narrow or close the eyes already.
        let override_blink = match preset {
            Preset::Happy | Preset::Relaxed | Preset::Sad => BlinkOverride::Blend,
            _ => BlinkOverride::None,
        };
        out.insert(
            preset,
            Expression {
                binds,
                binary: group["isBinary"].as_bool().unwrap_or(false),
                override_blink,
            },
        );
    }
    out
}

fn vec3_object(value: &Value) -> Option<Vec3> {
    Some(Vec3::new(
        value["x"].as_f64()? as f32,
        value["y"].as_f64()? as f32,
        value["z"].as_f64()? as f32,
    ))
}

fn vec3_array(value: &Value) -> Option<Vec3> {
    let array = value.as_array()?;
    Some(Vec3::new(
        array.first()?.as_f64()? as f32,
        array.get(1)?.as_f64()? as f32,
        array.get(2)?.as_f64()? as f32,
    ))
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

/// VRM 0.x lists the root of each swinging subtree; every node below it swings, its first child
/// being its tail. Vectors in the extension use Unity's axes, which flip Z.
fn read_vrm0_springs(
    animation: &Value,
    nodes: &[Node],
    rest_world: &[Mat4],
    root_rotation: Quat,
) -> (Vec<SpringPair>, Vec<Collider>) {
    let unity = |v: Vec3| Vec3::new(v.x, v.y, -v.z);
    let mut colliders = Vec::new();
    let mut groups = Vec::new();
    for group in animation["colliderGroups"].as_array().into_iter().flatten() {
        let mut members = Vec::new();
        if let Some(node) = group["node"].as_u64().map(|node| node as usize).filter(|&node| node < nodes.len()) {
            for collider in group["colliders"].as_array().into_iter().flatten() {
                colliders.push(Collider {
                    node,
                    offset: vec3_object(&collider["offset"]).map_or(Vec3::ZERO, unity),
                    tail: None,
                    radius: collider["radius"].as_f64().unwrap_or(0.0) as f32,
                });
                members.push(colliders.len() - 1);
            }
        }
        groups.push(members);
    }

    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    for group in animation["boneGroups"].as_array().into_iter().flatten() {
        let gravity_dir = vec3_object(&group["gravityDir"]).map_or(Vec3::NEG_Y, unity);
        let settings = SpringSettings {
            hit_radius: group["hitRadius"].as_f64().unwrap_or(0.02) as f32,
            stiffness: group["stiffiness"].as_f64().unwrap_or(1.0) as f32,
            gravity_power: group["gravityPower"].as_f64().unwrap_or(0.0) as f32,
            gravity_dir: root_rotation * gravity_dir.try_normalize().unwrap_or(Vec3::NEG_Y),
            drag_force: group["dragForce"].as_f64().unwrap_or(0.4) as f32,
        };
        let group_colliders: Vec<usize> = group["colliderGroups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|group| groups.get(group.as_u64()? as usize))
            .flatten()
            .copied()
            .collect();

        let mut stack: Vec<usize> = group["bones"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|bone| bone.as_u64().map(|bone| bone as usize))
            .filter(|&bone| bone < nodes.len())
            .collect();
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            let tail = match nodes[node].children.first() {
                Some(&child) => Tail::Node(child),
                None => {
                    // Continue the direction from the parent, past this node.
                    let here = rest_world[node].w_axis.truncate();
                    let from = nodes[node].parent.map_or(here - Vec3::Y, |parent| rest_world[parent].w_axis.truncate());
                    let direction = (here - from).try_normalize().unwrap_or(Vec3::NEG_Y);
                    let world_tail = here + direction * VRM0_TAIL_LENGTH;
                    Tail::Offset(rest_world[node].inverse().transform_point3(world_tail))
                }
            };
            pairs.push(SpringPair {
                head: node,
                tail,
                settings,
                colliders: group_colliders.clone(),
            });
            stack.extend(nodes[node].children.iter().rev());
        }
    }
    pairs.sort_by_key(|pair| depth(nodes, pair.head));
    (pairs, colliders)
}

fn read_vrm1_springs(spring_bone: &Value, nodes: &[Node]) -> (Vec<SpringPair>, Vec<Collider>) {
    let valid_node = |value: &Value| value.as_u64().map(|node| node as usize).filter(|&node| node < nodes.len());
    let colliders: Vec<Option<Collider>> = spring_bone["colliders"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|collider| {
            let node = valid_node(&collider["node"])?;
            let shape = &collider["shape"];
            if let Some(sphere) = shape.get("sphere") {
                Some(Collider {
                    node,
                    offset: vec3_array(&sphere["offset"]).unwrap_or(Vec3::ZERO),
                    tail: None,
                    radius: sphere["radius"].as_f64().unwrap_or(0.0) as f32,
                })
            } else {
                let capsule = shape.get("capsule")?;
                Some(Collider {
                    node,
                    offset: vec3_array(&capsule["offset"]).unwrap_or(Vec3::ZERO),
                    tail: Some(vec3_array(&capsule["tail"]).unwrap_or(Vec3::ZERO)),
                    radius: capsule["radius"].as_f64().unwrap_or(0.0) as f32,
                })
            }
        })
        .collect();
    // Renumber, leaving out broken colliders.
    let mut renumbered = vec![None; colliders.len()];
    let mut kept = Vec::new();
    for (index, collider) in colliders.into_iter().enumerate() {
        if let Some(collider) = collider {
            renumbered[index] = Some(kept.len());
            kept.push(collider);
        }
    }
    let groups: Vec<Vec<usize>> = spring_bone["colliderGroups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|group| {
            group["colliders"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|collider| *renumbered.get(collider.as_u64()? as usize)?)
                .collect()
        })
        .collect();

    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    for spring in spring_bone["springs"].as_array().into_iter().flatten() {
        let spring_colliders: Vec<usize> = spring["colliderGroups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|group| groups.get(group.as_u64()? as usize))
            .flatten()
            .copied()
            .collect();
        let joints: Vec<&Value> = spring["joints"].as_array().into_iter().flatten().collect();
        for pair in joints.windows(2) {
            let (Some(head), Some(tail)) = (valid_node(&pair[0]["node"]), valid_node(&pair[1]["node"])) else {
                continue;
            };
            if !seen.insert(head) {
                continue;
            }
            let joint = pair[0];
            let number = |name: &str, default: f64| joint[name].as_f64().unwrap_or(default) as f32;
            pairs.push(SpringPair {
                head,
                tail: Tail::Node(tail),
                settings: SpringSettings {
                    hit_radius: number("hitRadius", 0.0),
                    stiffness: number("stiffness", 1.0),
                    gravity_power: number("gravityPower", 0.0),
                    gravity_dir: vec3_array(&joint["gravityDir"])
                        .and_then(Vec3::try_normalize)
                        .unwrap_or(Vec3::NEG_Y),
                    drag_force: number("dragForce", 0.5),
                },
                colliders: spring_colliders.clone(),
            });
        }
    }
    pairs.sort_by_key(|pair| depth(nodes, pair.head));
    (pairs, kept)
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn read_vrm1_meta(meta: &Value) -> Meta {
    let authors: Vec<String> = meta["authors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(text)
        .collect();
    let license = text(&meta["licenseUrl"]).map(|url| {
        if url.contains("vrm.dev/licenses/1.0") {
            String::from("VRM Public License 1.0")
        } else {
            url
        }
    });
    Meta {
        title: text(&meta["name"]),
        authors: (!authors.is_empty()).then(|| authors.join(", ")),
        license,
        avatar_use: text(&meta["avatarPermission"]).map(|permission| {
            match permission.as_str() {
                "onlyAuthor" => "only the author",
                "onlySeparatelyLicensedPerson" => "only licensed people",
                "everyone" => "everyone",
                _ => "unknown",
            }
            .to_owned()
        }),
        commercial_use: text(&meta["commercialUsage"]).map(|usage| {
            match usage.as_str() {
                "personalNonProfit" => "personal non-profit only",
                "personalProfit" => "personal, including profit",
                "corporation" => "allowed, including corporations",
                _ => "unknown",
            }
            .to_owned()
        }),
        credit_required: meta["creditNotation"].as_str() == Some("required"),
    }
}

fn read_vrm0_meta(meta: &Value) -> Meta {
    let license = text(&meta["licenseName"]).map(|name| match name.as_str() {
        "Redistribution_Prohibited" => String::from("redistribution prohibited"),
        "CC0" => String::from("CC0"),
        "CC_BY" => String::from("CC BY"),
        "CC_BY_NC" => String::from("CC BY-NC"),
        "CC_BY_SA" => String::from("CC BY-SA"),
        "CC_BY_NC_SA" => String::from("CC BY-NC-SA"),
        "CC_BY_ND" => String::from("CC BY-ND"),
        "CC_BY_NC_ND" => String::from("CC BY-NC-ND"),
        _ => text(&meta["otherLicenseUrl"]).map_or_else(|| String::from("custom license"), |url| tr!("license: {url}", url)),
    });
    Meta {
        title: text(&meta["title"]),
        authors: text(&meta["author"]),
        license,
        avatar_use: text(&meta["allowedUserName"]).map(|allowed| {
            match allowed.as_str() {
                "OnlyAuthor" => "only the author",
                "ExplicitlyLicensedPerson" => "only licensed people",
                "Everyone" => "everyone",
                _ => "unknown",
            }
            .to_owned()
        }),
        commercial_use: text(&meta["commercialUssageName"]).map(|usage| {
            match usage.as_str() {
                "Allow" => "allowed",
                "Disallow" => "not allowed",
                _ => "unknown",
            }
            .to_owned()
        }),
        credit_required: false,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// All the words we have for the terms of a model.
    pub fn terms() -> Vec<String> {
        let vrm0 = |license: &str, user: &str, usage: &str| {
            read_vrm0_meta(&json!({
                "licenseName": license, "allowedUserName": user, "commercialUssageName": usage,
            }))
        };
        let vrm1 = |user: &str, usage: &str| {
            read_vrm1_meta(&json!({ "avatarPermission": user, "commercialUsage": usage }))
        };
        [
            vrm0("Redistribution_Prohibited", "OnlyAuthor", "Allow"),
            vrm0("Other", "ExplicitlyLicensedPerson", "Disallow"),
            vrm0("Other", "Everyone", "?"),
            vrm1("onlyAuthor", "personalNonProfit"),
            vrm1("onlySeparatelyLicensedPerson", "personalProfit"),
            vrm1("everyone", "corporation"),
            vrm1("?", "?"),
        ]
        .into_iter()
        .flat_map(|meta| [meta.license, meta.avatar_use, meta.commercial_use])
        .flatten()
        .collect()
    }

    /// Checks the models in `assets/vrm` (downloaded with `scripts/fetch-assets.sh`). Passes
    /// trivially on a fresh clone.
    #[test]
    fn loads_downloaded_models() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vrm");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("vrm") {
                continue;
            }
            let started = std::time::Instant::now();
            let model = Model::load(&path, "test").unwrap_or_else(|err| panic!("{err}"));
            let (min, max) = model.bounds;
            eprintln!(
                "{}: {} nodes, {} instances, {} primitives, {} springs, {} colliders, \
                 expressions {:?}, bounds {min:.2} .. {max:.2}, {:?}\n  {}\n  warning: {:?}",
                path.display(),
                model.nodes.len(),
                model.instances.len(),
                model.primitives.len(),
                model.springs.len(),
                model.colliders.len(),
                model.expressions.keys().collect::<Vec<_>>(),
                started.elapsed(),
                model.meta.summary(),
                model.warning,
            );
            // Standing on the ground, facing +Z (the nose is in front of the head bone), and
            // about human height.
            assert!(min.y.abs() < 0.1, "{min}");
            assert!(max.y > 0.5 && max.y < 3.0, "{max}");
            assert!(model.springs.iter().all(|pair| pair.head < model.nodes.len()));
            assert!(model.expressions.contains_key(&Preset::Blink));
        }
    }
}

