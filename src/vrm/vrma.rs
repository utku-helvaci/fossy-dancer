//! VRM animations (`.vrma`, the VRM Consortium's VRMC_vrm_animation): glTF animations of a
//! humanoid skeleton resting in a T-pose, sampled into the frames of a [`super::motion::Motion`].
//!
//! Each humanoid bone's normalized rotation is its animated world rotation relative to its rest
//! world rotation, which makes the animation's own node orientations drop out. Expressions are
//! animated as the X translation of their nodes, as the specification says.

use super::dance::Face;
use super::gltf::Glb;
use super::humanoid::{Bone, BONE_COUNT};
use super::model::{hierarchy_order, read_nodes, world_matrices};
use super::motion::Frame;
use super::rig::humanoid_parent;
use super::vmd::FPS;
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;

/// Animations longer than this are cut, in seconds.
const MAX_SECONDS: f32 = 600.0;
/// The leg length assumed when the animation's skeleton has no legs, in meters.
const DEFAULT_LEG_LENGTH: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Path {
    Translation,
    Rotation,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interpolation {
    Linear,
    Step,
    CubicSpline,
}

/// One animated property of one node.
struct Channel {
    node: usize,
    path: Path,
    interpolation: Interpolation,
    times: Vec<f32>,
    /// The values, `width` numbers each (for cubic splines, the in-tangent, the value and the
    /// out-tangent of each key).
    values: Vec<f32>,
    width: usize,
}

impl Channel {
    /// The value at `time`, as up to four numbers.
    fn sample(&self, time: f32) -> [f32; 4] {
        let keys = self.times.len();
        let value = |key: usize| {
            let stride = if self.interpolation == Interpolation::CubicSpline { 3 } else { 1 };
            let start = (key * stride + stride / 2) * self.width;
            let mut out = [0.0; 4];
            out[..self.width].copy_from_slice(&self.values[start..start + self.width]);
            out
        };
        let next = self.times.partition_point(|&at| at <= time);
        if next == 0 {
            return value(0);
        }
        if next >= keys || self.interpolation == Interpolation::Step {
            return value(next - 1);
        }
        let (from, to) = (self.times[next - 1], self.times[next]);
        let t = if to > from { ((time - from) / (to - from)).clamp(0.0, 1.0) } else { 0.0 };
        let (a, b) = (value(next - 1), value(next));
        if self.path == Path::Rotation {
            let a = Quat::from_array(a).normalize();
            let b = Quat::from_array(b).normalize();
            a.slerp(b, t).to_array()
        } else {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        }
    }
}

/// Samples a VRM animation into motion frames.
pub(super) fn frames(bytes: &[u8]) -> Result<Vec<Frame>, String> {
    let glb = Glb::parse(bytes)?;
    let extension = glb
        .json
        .pointer("/extensions/VRMC_vrm_animation")
        .ok_or("it is not a VRM animation")?;
    let nodes = read_nodes(&glb)?;
    let order = hierarchy_order(&nodes);
    let rest_world = world_matrices(&nodes, &order, Quat::IDENTITY, |node| nodes[node].local_matrix());
    let valid = |value: &Value| value.as_u64().map(|node| node as usize).filter(|&node| node < nodes.len());

    let mut humanoid = [None; BONE_COUNT];
    for (name, bone) in extension["humanoid"]["humanBones"].as_object().into_iter().flatten() {
        if let (Some(bone), Some(node)) = (Bone::from_name(name, false), valid(&bone["node"])) {
            humanoid[bone.index()] = Some(node);
        }
    }
    let hips = humanoid[Bone::Hips.index()].ok_or("its skeleton has no hips")?;
    let expression = |name: &str| valid(&extension["expressions"]["preset"][name]["node"]);
    let faces = [
        "happy", "relaxed", "surprised", "sad", "aa", "oh", "blink",
    ]
    .map(expression);

    let channels = read_channels(&glb, nodes.len())?;
    if !channels.iter().any(|channel| channel.path == Path::Rotation) {
        return Err(String::from("it turns no bones"));
    }
    let duration = channels
        .iter()
        .filter_map(|channel| channel.times.last().copied())
        .fold(0.0f32, f32::max)
        .min(MAX_SECONDS);

    let rest_position = |bone: Bone| humanoid[bone.index()].map(|node| rest_world[node].w_axis.truncate());
    let leg_length = match (
        rest_position(Bone::LeftUpperLeg),
        rest_position(Bone::LeftLowerLeg),
        rest_position(Bone::LeftFoot),
    ) {
        (Some(hip), Some(knee), Some(ankle)) => ((knee - hip).length() + (ankle - knee).length()).max(0.1),
        _ => DEFAULT_LEG_LENGTH,
    };
    let rest_rotation: Vec<Quat> = rest_world.iter().map(|world| world.to_scale_rotation_translation().1).collect();

    let count = (duration * FPS).floor() as usize + 1;
    let mut frames = Vec::with_capacity(count);
    for frame in 0..count {
        let time = frame as f32 / FPS;
        let mut locals: Vec<(Vec3, Quat, Vec3)> = nodes
            .iter()
            .map(|node| (node.translation, node.rotation, node.scale))
            .collect();
        for channel in &channels {
            let value = channel.sample(time);
            let local = &mut locals[channel.node];
            match channel.path {
                Path::Translation => local.0 = Vec3::new(value[0], value[1], value[2]),
                Path::Rotation => local.1 = Quat::from_array(value).normalize(),
                Path::Scale => local.2 = Vec3::new(value[0], value[1], value[2]),
            }
        }
        let world = world_matrices(&nodes, &order, Quat::IDENTITY, |node| {
            let (translation, rotation, scale) = locals[node];
            Mat4::from_scale_rotation_translation(scale, rotation, translation)
        });

        // Each bone's world rotation relative to its rest, then relative to its parent's.
        let mut normalized = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            normalized[bone.index()] = match humanoid[bone.index()] {
                Some(node) => (world[node].to_scale_rotation_translation().1 * rest_rotation[node].inverse()).normalize(),
                None => humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| normalized[parent.index()]),
            };
        }
        let mut rotations = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            let parent = humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| normalized[parent.index()]);
            rotations[bone.index()] = (parent.inverse() * normalized[bone.index()]).normalize();
        }

        let hips_moved = world[hips].w_axis.truncate() - rest_world[hips].w_axis.truncate();
        let weight = |node: Option<usize>| node.map_or(0.0, |node| locals[node].0.x.clamp(0.0, 1.0));
        let [happy, relaxed, surprised, sad, aa, oh, blink] = faces.map(weight);
        frames.push(Frame {
            rotations,
            hips: hips_moved / leg_length,
            feet: [None, None],
            face: Face {
                happy,
                relaxed,
                surprised,
                sad,
                aa,
                oh,
                blink,
            },
        });
    }
    Ok(frames)
}

/// The channels of the file's first animation.
fn read_channels(glb: &Glb, node_count: usize) -> Result<Vec<Channel>, String> {
    let animation = glb.json["animations"].get(0).ok_or("it has no animation")?;
    let samplers = animation["samplers"].as_array().ok_or("its animation has no samplers")?;
    let mut channels = Vec::new();
    for channel in animation["channels"].as_array().into_iter().flatten() {
        let Some(node) = channel["target"]["node"].as_u64().map(|node| node as usize).filter(|&node| node < node_count)
        else {
            continue;
        };
        let (path, width) = match channel["target"]["path"].as_str() {
            Some("translation") => (Path::Translation, 3),
            Some("rotation") => (Path::Rotation, 4),
            Some("scale") => (Path::Scale, 3),
            _ => continue,
        };
        let Some(sampler) = channel["sampler"].as_u64().and_then(|index| samplers.get(index as usize)) else {
            continue;
        };
        let interpolation = match sampler["interpolation"].as_str() {
            Some("STEP") => Interpolation::Step,
            Some("CUBICSPLINE") => Interpolation::CubicSpline,
            _ => Interpolation::Linear,
        };
        let (Some(input), Some(output)) = (sampler["input"].as_u64(), sampler["output"].as_u64()) else {
            continue;
        };
        let times = glb.read_floats(input as usize, 1)?;
        let values = glb.read_floats(output as usize, width)?;
        let per_key = if interpolation == Interpolation::CubicSpline { 3 * width } else { width };
        if times.is_empty() || values.len() < times.len() * per_key {
            continue;
        }
        channels.push(Channel {
            node,
            path,
            interpolation,
            times,
            values,
            width,
        });
    }
    Ok(channels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm::gltf::tests::glb;
    use serde_json::json;

    /// A two-bone skeleton (hips, then spine) whose spine turns 90° about Z over one second, its
    /// nodes resting turned as exporters often leave them, and a blink.
    fn tiny_vrma() -> Vec<u8> {
        let mut bin = Vec::new();
        let mut push = |values: &[f32]| {
            let offset = bin.len();
            for value in values {
                bin.extend_from_slice(&value.to_le_bytes());
            }
            offset
        };
        let times = push(&[0.0, 1.0]);
        let hips_turn = Quat::from_rotation_y(0.7);
        // Animated rotations replace the rest rotation, so they start from it.
        let rest = hips_turn.inverse();
        let turned = rest * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let rotations = push(&[rest.x, rest.y, rest.z, rest.w, turned.x, turned.y, turned.z, turned.w]);
        let blinks = push(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let json = json!({
            "asset": { "version": "2.0" },
            "nodes": [
                { "name": "hips", "rotation": hips_turn.to_array(), "translation": [0.0, 0.9, 0.0], "children": [1] },
                { "name": "spine", "rotation": hips_turn.inverse().to_array(), "translation": [0.0, 0.1, 0.0] },
                { "name": "blink" }
            ],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": times, "byteLength": 8 },
                { "buffer": 0, "byteOffset": rotations, "byteLength": 32 },
                { "buffer": 0, "byteOffset": blinks, "byteLength": 24 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" },
                { "bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3" }
            ],
            "animations": [{
                "samplers": [
                    { "input": 0, "output": 1 },
                    { "input": 0, "output": 2 }
                ],
                "channels": [
                    { "sampler": 0, "target": { "node": 1, "path": "rotation" } },
                    { "sampler": 1, "target": { "node": 2, "path": "translation" } }
                ]
            }],
            "extensions": { "VRMC_vrm_animation": {
                "specVersion": "1.0",
                "humanoid": { "humanBones": { "hips": { "node": 0 }, "spine": { "node": 1 } } },
                "expressions": { "preset": { "blink": { "node": 2 } } }
            } }
        });
        glb(&json, &bin)
    }

    #[test]
    fn samples_bones_relative_to_their_rest() {
        let frames = frames(&tiny_vrma()).unwrap();
        assert_eq!(frames.len(), 31);
        // At rest, every bone is in the T-pose, however the file's nodes are oriented.
        for rotation in frames[0].rotations {
            assert!(rotation.angle_between(Quat::IDENTITY) < 1e-4);
        }
        // Halfway, the spine has turned 45° about the model's Z axis; the nodes' rest turns
        // drop out.
        let half = frames[15].rotations[Bone::Spine.index()];
        let expected = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        assert!(half.angle_between(expected) < 1e-3, "{half} != {expected}");
        assert!((frames[30].face.blink - 1.0).abs() < 1e-6);
        assert!(frames[30].hips.length() < 1e-6);
    }

    #[test]
    fn rejects_plain_gltf() {
        let plain = glb(&json!({ "asset": { "version": "2.0" } }), &[]);
        assert!(frames(&plain).is_err());
    }
}
