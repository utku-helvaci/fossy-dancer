//! Posing a model's humanoid skeleton.
//!
//! Poses are given in a "normalized" frame that is the same for every model: rotations of the
//! humanoid bones relative to the T-pose, with X pointing to the model's left, Y up and Z forward.
//! The rig converts them to each node's own local rotation, whatever the skeleton's rest
//! orientations are: for a bone `b` whose parent node rests at world rotation `Wp`, the local
//! rotation is `Wp⁻¹ · n · Wb`, where `n` is the normalized rotation and `Wb` the bone's rest
//! world rotation.
//!
//! MMD models rest in an A-pose, arms angled down. Each of their arm bones gets a correction `C`,
//! a world rotation that turns it from its rest into the T-pose, so the local rotation becomes
//! `Wp⁻¹ · Cp⁻¹ · n · C · Wb`, with `Cp` the correction of the bone's humanoid parent.

use super::humanoid::{Bone, BONE_COUNT};
use super::model::{Model, RestPose};
use glam::{Mat3, Mat4, Quat, Vec3};

/// A pose: each humanoid bone's rotation relative to its humanoid parent, in the normalized
/// frame (identity everywhere is the T-pose), and how far the hips move from their rest position.
#[derive(Debug, Clone)]
pub struct Pose {
    pub rotations: [Quat; BONE_COUNT],
    pub hips_offset: Vec3,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            rotations: [Quat::IDENTITY; BONE_COUNT],
            hips_offset: Vec3::ZERO,
        }
    }
}

impl Pose {
    pub fn get(&self, bone: Bone) -> Quat {
        self.rotations[bone.index()]
    }

    pub fn set(&mut self, bone: Bone, rotation: Quat) {
        self.rotations[bone.index()] = rotation;
    }

    /// Blends towards `other` by `amount` (0 keeps this pose, 1 gives `other`).
    pub fn blend(&self, other: &Pose, amount: f32) -> Pose {
        let mut out = self.clone();
        for (rotation, target) in out.rotations.iter_mut().zip(&other.rotations) {
            *rotation = rotation.slerp(*target, amount);
        }
        out.hips_offset = self.hips_offset.lerp(other.hips_offset, amount);
        out
    }
}

/// The humanoid parent of each bone, as the VRM specification arranges them, whether or not
/// the model has the parent.
pub(super) fn humanoid_parent(bone: Bone) -> Option<Bone> {
    use Bone::*;
    Some(match bone {
        Hips => return None,
        Spine => Hips,
        Chest => Spine,
        UpperChest => Chest,
        Neck => UpperChest,
        Head => Neck,
        LeftEye | RightEye | Jaw => Head,
        LeftUpperLeg | RightUpperLeg => Hips,
        LeftLowerLeg => LeftUpperLeg,
        RightLowerLeg => RightUpperLeg,
        LeftFoot => LeftLowerLeg,
        RightFoot => RightLowerLeg,
        LeftToes => LeftFoot,
        RightToes => RightFoot,
        LeftShoulder | RightShoulder => UpperChest,
        LeftUpperArm => LeftShoulder,
        RightUpperArm => RightShoulder,
        LeftLowerArm => LeftUpperArm,
        RightLowerArm => RightUpperArm,
        LeftHand => LeftLowerArm,
        RightHand => RightLowerArm,
        LeftThumbMetacarpal | LeftIndexProximal | LeftMiddleProximal | LeftRingProximal
        | LeftLittleProximal => LeftHand,
        RightThumbMetacarpal | RightIndexProximal | RightMiddleProximal | RightRingProximal
        | RightLittleProximal => RightHand,
        LeftThumbProximal => LeftThumbMetacarpal,
        LeftThumbDistal => LeftThumbProximal,
        LeftIndexIntermediate => LeftIndexProximal,
        LeftIndexDistal => LeftIndexIntermediate,
        LeftMiddleIntermediate => LeftMiddleProximal,
        LeftMiddleDistal => LeftMiddleIntermediate,
        LeftRingIntermediate => LeftRingProximal,
        LeftRingDistal => LeftRingIntermediate,
        LeftLittleIntermediate => LeftLittleProximal,
        LeftLittleDistal => LeftLittleIntermediate,
        RightThumbProximal => RightThumbMetacarpal,
        RightThumbDistal => RightThumbProximal,
        RightIndexIntermediate => RightIndexProximal,
        RightIndexDistal => RightIndexIntermediate,
        RightMiddleIntermediate => RightMiddleProximal,
        RightMiddleDistal => RightMiddleIntermediate,
        RightRingIntermediate => RightRingProximal,
        RightRingDistal => RightRingIntermediate,
        RightLittleIntermediate => RightLittleProximal,
        RightLittleDistal => RightLittleIntermediate,
    })
}

#[derive(Debug, Clone, Copy)]
struct RigBone {
    node: usize,
    /// The nearest ancestor bone the model has.
    present_parent: Option<Bone>,
    /// Inverse rest world rotation of the bone's parent node.
    parent_rest_inverse: Quat,
    rest: Quat,
    /// Turns the bone from its rest into the T-pose, and the inverse of its parent's.
    correction: Quat,
    parent_correction_inverse: Quat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// +1 for the left side (+X in the normalized frame), -1 for the right.
    pub fn sign(self) -> f32 {
        match self {
            Side::Left => 1.0,
            Side::Right => -1.0,
        }
    }
}

pub struct Rig {
    bones: [Option<RigBone>; BONE_COUNT],
    /// Rest positions of the bones in model space (meters, feet at Y = 0).
    rest_positions: [Vec3; BONE_COUNT],
    hips_node: usize,
    /// Turns a hips offset in model space into the hips' parent space.
    hips_offset_to_local: Mat3,
}

impl Rig {
    pub fn new(model: &Model) -> Self {
        let rest_rotation = |node: usize| model.rest_world[node].to_scale_rotation_translation().1;
        let mut bones = [None; BONE_COUNT];
        let mut rest_positions = [Vec3::ZERO; BONE_COUNT];
        for &bone in Bone::ALL {
            let Some(node) = model.humanoid.node(bone) else {
                continue;
            };
            let mut present_parent = humanoid_parent(bone);
            while let Some(parent) = present_parent {
                if model.humanoid.node(parent).is_some() {
                    break;
                }
                present_parent = humanoid_parent(parent);
            }
            let parent_rest = model.nodes[node]
                .parent
                .map_or(model.root_rotation, rest_rotation);
            bones[bone.index()] = Some(RigBone {
                node,
                present_parent,
                parent_rest_inverse: parent_rest.inverse(),
                rest: rest_rotation(node),
                correction: Quat::IDENTITY,
                parent_correction_inverse: Quat::IDENTITY,
            });
            rest_positions[bone.index()] = model.rest_world[node].w_axis.truncate();
        }
        // Bones the model lacks rest where their parent does.
        for &bone in Bone::ALL {
            if bones[bone.index()].is_none() {
                if let Some(parent) = humanoid_parent(bone) {
                    rest_positions[bone.index()] = rest_positions[parent.index()];
                }
            }
        }
        if model.rest_pose == RestPose::Mmd {
            let corrections =
                t_pose_corrections(|bone| model.humanoid.node(bone).is_some(), &rest_positions, Straighten::Arms);
            for &bone in Bone::ALL {
                if let Some(rig_bone) = &mut bones[bone.index()] {
                    rig_bone.correction = corrections[bone.index()];
                    rig_bone.parent_correction_inverse = rig_bone
                        .present_parent
                        .map_or(Quat::IDENTITY, |parent| corrections[parent.index()].inverse());
                }
            }
        }

        let hips_node = model
            .humanoid
            .node(Bone::Hips)
            .expect("loading checks for the hips");
        let hips_parent = match model.nodes[hips_node].parent {
            Some(parent) => model.rest_world[parent],
            None => Mat4::from_quat(model.root_rotation),
        };
        Self {
            bones,
            rest_positions,
            hips_node,
            hips_offset_to_local: Mat3::from_mat4(hips_parent).inverse(),
        }
    }

    pub fn rest_position(&self, bone: Bone) -> Vec3 {
        self.rest_positions[bone.index()]
    }

    /// Height of the hips above the ground in the rest pose.
    pub fn hips_height(&self) -> f32 {
        self.rest_position(Bone::Hips).y.max(0.1)
    }

    /// Each bone's rotation in the normalized frame, relative to the model rather than its
    /// parent.
    pub fn world_rotations(pose: &Pose) -> [Quat; BONE_COUNT] {
        let mut world = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            let parent = humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| world[parent.index()]);
            world[bone.index()] = parent * pose.get(bone);
        }
        world
    }

    /// Writes the pose into the local transforms of the model's nodes (translation, rotation,
    /// scale), which start out as the rest pose.
    pub fn apply(&self, pose: &Pose, locals: &mut [(Vec3, Quat, Vec3)], rest: &[(Vec3, Quat, Vec3)]) {
        let world = Self::world_rotations(pose);
        for &bone in Bone::ALL {
            let Some(rig_bone) = self.bones[bone.index()] else {
                continue;
            };
            let parent_world = rig_bone
                .present_parent
                .map_or(Quat::IDENTITY, |parent| world[parent.index()]);
            // The rotation relative to the nearest bone the model has, which folds in the
            // rotations of bones it lacks.
            let normalized = parent_world.inverse() * world[bone.index()];
            locals[rig_bone.node].1 = (rig_bone.parent_rest_inverse
                * rig_bone.parent_correction_inverse
                * normalized
                * rig_bone.correction
                * rig_bone.rest)
                .normalize();
        }
        let (translation, _, _) = &mut locals[self.hips_node];
        *translation = rest[self.hips_node].0 + self.hips_offset_to_local * pose.hips_offset;
    }

    fn leg_bones(side: Side) -> (Bone, Bone, Bone) {
        match side {
            Side::Left => (Bone::LeftUpperLeg, Bone::LeftLowerLeg, Bone::LeftFoot),
            Side::Right => (Bone::RightUpperLeg, Bone::RightLowerLeg, Bone::RightFoot),
        }
    }

    /// Where the hip joint of a leg is with the pose's hips rotation and offset.
    pub fn hip_position(&self, pose: &Pose, side: Side) -> Vec3 {
        let hips_rest = self.rest_position(Bone::Hips);
        let (upper, _, _) = Self::leg_bones(side);
        hips_rest + pose.hips_offset + pose.get(Bone::Hips) * (self.rest_position(upper) - hips_rest)
    }

    /// The length of a straight leg, from the hip joint to the ankle.
    pub fn leg_length(&self, side: Side) -> f32 {
        let (upper, lower, foot) = Self::leg_bones(side);
        (self.rest_position(lower) - self.rest_position(upper)).length()
            + (self.rest_position(foot) - self.rest_position(lower)).length()
    }

    /// Bends a leg so that its ankle reaches `target` (model space), with the knee pointing
    /// forward from the hips, and turns the foot to `foot_rotation` (normalized, relative to the
    /// model). Expects the hips rotation and offset to be set already.
    pub fn place_foot(&self, pose: &mut Pose, side: Side, target: Vec3, foot_rotation: Quat) {
        let (upper, lower, foot) = Self::leg_bones(side);
        let hips = pose.get(Bone::Hips);
        let rest_hip = self.rest_position(upper);
        let rest_knee = self.rest_position(lower);
        let rest_ankle = self.rest_position(foot);

        let hip = self.hip_position(pose, side);
        let thigh = (rest_knee - rest_hip).length().max(1e-3);
        let shin = (rest_ankle - rest_knee).length().max(1e-3);

        let to_target = target - hip;
        let reach = to_target
            .length()
            .clamp((thigh - shin).abs() + 1e-3, (thigh + shin) * 0.999);
        let direction = to_target.try_normalize().unwrap_or(Vec3::NEG_Y);
        // The angle between the thigh and the hip-to-ankle line, by the law of cosines.
        let cos_hip = ((thigh * thigh + reach * reach - shin * shin) / (2.0 * thigh * reach)).clamp(-1.0, 1.0);
        let forward = hips * Vec3::Z;
        let bend = (forward - direction * forward.dot(direction))
            .try_normalize()
            .unwrap_or(Vec3::Z);
        let knee = hip + (direction * cos_hip + bend * (1.0 - cos_hip * cos_hip).sqrt()) * thigh;
        let ankle = hip + direction * reach;

        let rest_thigh = (rest_knee - rest_hip).try_normalize().unwrap_or(Vec3::NEG_Y);
        let rest_shin = (rest_ankle - rest_knee).try_normalize().unwrap_or(Vec3::NEG_Y);
        let upper_local = Quat::from_rotation_arc(rest_thigh, hips.inverse() * (knee - hip).normalize());
        let upper_world = hips * upper_local;
        let lower_local = Quat::from_rotation_arc(
            rest_shin,
            upper_world.inverse() * (ankle - knee).try_normalize().unwrap_or(Vec3::NEG_Y),
        );
        let lower_world = upper_world * lower_local;

        pose.set(upper, upper_local);
        pose.set(lower, lower_local);
        pose.set(foot, lower_world.inverse() * foot_rotation);
    }
}

/// Which bones [`t_pose_corrections`] turns into the T-pose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Straighten {
    /// Arms, hands and shoulders: MMD models rest in an A-pose, with sloping shoulders.
    Arms,
    /// Arms, hands, legs and feet: motion capture skeletons rest in all kinds of poses, legs
    /// apart among them, but their shoulders slope as the performer's did.
    Limbs,
}

/// Where a bone points in the T-pose.
#[derive(Debug, Clone, Copy)]
enum Aim {
    /// Straight out to its side.
    Out(Side),
    /// Level, keeping its heading.
    Level(Side),
    Down,
    /// Ahead, keeping its slope.
    Ahead,
}

/// For each bone, the world rotation that turns it from its rest into the T-pose: arms and
/// hands straight out to the sides, and as `straighten` says, shoulders level or legs straight
/// down with the feet pointing ahead. Bones below take on their parent's.
pub(super) fn t_pose_corrections(
    has: impl Fn(Bone) -> bool,
    rest_positions: &[Vec3; BONE_COUNT],
    straighten: Straighten,
) -> [Quat; BONE_COUNT] {
    use Bone::*;
    let shoulders = straighten == Straighten::Arms;
    let legs = straighten == Straighten::Limbs;
    let mut corrections = [Quat::IDENTITY; BONE_COUNT];
    for &bone in Bone::ALL {
        let parent = humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| corrections[parent.index()]);
        corrections[bone.index()] = parent;
        let (child, aim) = match bone {
            LeftShoulder if shoulders => (LeftUpperArm, Aim::Level(Side::Left)),
            RightShoulder if shoulders => (RightUpperArm, Aim::Level(Side::Right)),
            LeftUpperArm => (LeftLowerArm, Aim::Out(Side::Left)),
            RightUpperArm => (RightLowerArm, Aim::Out(Side::Right)),
            LeftLowerArm => (LeftHand, Aim::Out(Side::Left)),
            RightLowerArm => (RightHand, Aim::Out(Side::Right)),
            LeftHand => (LeftMiddleProximal, Aim::Out(Side::Left)),
            RightHand => (RightMiddleProximal, Aim::Out(Side::Right)),
            LeftUpperLeg if legs => (LeftLowerLeg, Aim::Down),
            RightUpperLeg if legs => (RightLowerLeg, Aim::Down),
            LeftLowerLeg if legs => (LeftFoot, Aim::Down),
            RightLowerLeg if legs => (RightFoot, Aim::Down),
            LeftFoot if legs => (LeftToes, Aim::Ahead),
            RightFoot if legs => (RightToes, Aim::Ahead),
            _ => continue,
        };
        if !has(bone) || !has(child) {
            continue;
        }
        // A foot rests flat on the floor however its leg stands, so straightening the leg does
        // not tilt it: it only turns to point ahead.
        let (base, turned_with) = match aim {
            Aim::Ahead => (Quat::IDENTITY, Quat::IDENTITY),
            _ => (parent, parent),
        };
        let Some(along) = (base * (rest_positions[child.index()] - rest_positions[bone.index()])).try_normalize()
        else {
            continue;
        };
        let target = match aim {
            Aim::Out(side) => Vec3::X * side.sign(),
            Aim::Level(side) => Vec3::new(along.x, 0.0, along.z)
                .try_normalize()
                .unwrap_or(Vec3::X * side.sign()),
            Aim::Down => Vec3::NEG_Y,
            Aim::Ahead => Vec3::new(0.0, along.y, along.x.hypot(along.z)),
        };
        corrections[bone.index()] = Quat::from_rotation_arc(along, target) * turned_with;
    }
    corrections
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm::model::world_matrices;
    use std::path::Path;

    fn sample_models() -> Vec<Model> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vrm");
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "vrm"))
            .map(|entry| Model::load(&entry.path(), "test").unwrap())
            .collect()
    }

    fn posed_world(model: &Model, rig: &Rig, pose: &Pose) -> Vec<Mat4> {
        let rest: Vec<_> = model
            .nodes
            .iter()
            .map(|node| (node.translation, node.rotation, node.scale))
            .collect();
        let mut locals = rest.clone();
        rig.apply(pose, &mut locals, &rest);
        world_matrices(&model.nodes, &model.order, model.root_rotation, |node| {
            let (t, r, s) = locals[node];
            Mat4::from_scale_rotation_translation(s, r, t)
        })
    }

    fn position(model: &Model, world: &[Mat4], bone: Bone) -> Vec3 {
        world[model.humanoid.node(bone).unwrap()].w_axis.truncate()
    }

    /// The same normalized pose moves every model the same way, whatever its rest orientations.
    #[test]
    fn normalized_rotations_mean_the_same_on_every_model() {
        for model in sample_models() {
            let rig = Rig::new(&model);
            let identity = posed_world(&model, &rig, &Pose::default());
            for (a, b) in identity.iter().zip(&model.rest_world) {
                assert!(a.abs_diff_eq(*b, 1e-4), "the identity pose must be the rest pose");
            }

            // Lowering the left arm by 90 degrees about +Z points it straight down.
            let mut pose = Pose::default();
            pose.set(Bone::LeftUpperArm, Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2));
            let world = posed_world(&model, &rig, &pose);
            let arm = position(&model, &world, Bone::LeftLowerArm) - position(&model, &world, Bone::LeftUpperArm);
            assert!(arm.normalize().dot(Vec3::NEG_Y) > 0.98, "{arm}");
            // The left arm is on +X: the model faces +Z.
            assert!(position(&model, &world, Bone::LeftUpperArm).x > 0.05);
        }
    }

    #[test]
    fn feet_reach_their_targets() {
        for model in sample_models() {
            let rig = Rig::new(&model);
            let mut pose = Pose {
                hips_offset: Vec3::new(0.02, -0.08, 0.0),
                ..Pose::default()
            };
            pose.set(Bone::Hips, Quat::from_rotation_y(0.3));
            let target = rig.rest_position(Bone::LeftFoot) + Vec3::new(0.0, 0.0, 0.05);
            rig.place_foot(&mut pose, Side::Left, target, Quat::IDENTITY);
            let world = posed_world(&model, &rig, &pose);
            let ankle = position(&model, &world, Bone::LeftFoot);
            assert!(ankle.distance(target) < 0.01, "{ankle} vs {target}");
            // The knee bends forward.
            let knee = position(&model, &world, Bone::LeftLowerLeg);
            assert!(knee.z > rig.rest_position(Bone::LeftLowerLeg).z);
        }
    }
}
