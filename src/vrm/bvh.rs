//! BVH motions (Biovision Hierarchy), the motion capture format most animation tools read and
//! write, read for [`super::capture`], which retargets them. Written from the publicly documented
//! file layout.
//!
//! A BVH skeleton rests with every joint unturned, in the pose its joint offsets draw. A joint's
//! position channels stand for its offset, and its rotation channels apply in the order they are
//! listed.

use super::capture::{self, Capture, MAX_SECONDS};
use super::motion::Frame;
use glam::{Quat, Vec3};
use std::ops::RangeInclusive;

/// Limits on what a file may declare, against broken files.
const MAX_JOINTS: usize = 1024;
const MAX_CHANNELS_PER_JOINT: usize = 16;
/// Frame times outside this range, in seconds, are taken to be 1/30 s.
const FRAME_TIMES: RangeInclusive<f64> = 0.0005..=1.0;
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// Samples a BVH motion into motion frames.
pub(super) fn frames(bytes: &[u8]) -> Result<Vec<Frame>, String> {
    let text = String::from_utf8_lossy(bytes);
    capture::frames(&Bvh::parse(&text)?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    Position(usize),
    Rotation(usize),
    /// A channel nothing here uses, such as a scale.
    Other,
}

impl Channel {
    fn from_name(name: &str) -> Channel {
        let name = name.to_ascii_lowercase();
        let axis = match name.as_bytes().first() {
            Some(b'x') => 0,
            Some(b'y') => 1,
            Some(b'z') => 2,
            _ => return Channel::Other,
        };
        match &name[1..] {
            "position" => Channel::Position(axis),
            "rotation" => Channel::Rotation(axis),
            _ => Channel::Other,
        }
    }
}

#[derive(Debug, Clone)]
struct Joint {
    name: String,
    parent: Option<usize>,
    offset: Vec3,
    channels: Vec<Channel>,
    /// Where the joint's values start in a frame.
    first: usize,
    /// The offset of the end site, for a joint that ends a chain.
    end: Option<Vec3>,
}

/// A BVH file as it is written. Joints come after their parents.
#[derive(Debug, Clone)]
struct Bvh {
    joints: Vec<Joint>,
    /// Seconds per frame.
    frame_time: f64,
    /// Values per frame.
    width: usize,
    values: Vec<f32>,
}

impl Bvh {
    fn parse(text: &str) -> Result<Bvh, String> {
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let first = lines.next().unwrap_or_default().trim_start_matches('\u{feff}').trim();
        if !first.eq_ignore_ascii_case("HIERARCHY") {
            return Err(String::from("it is not a BVH motion"));
        }

        let mut joints: Vec<Joint> = Vec::new();
        // The blocks open around the current line: joints, and end sites (`None`).
        let mut open: Vec<Option<usize>> = Vec::new();
        // What the next `{` opens.
        let mut declared: Option<Option<usize>> = None;
        let mut width = 0;
        let mut found_motion = false;
        for line in lines.by_ref() {
            if line.starts_with('}') {
                for _ in 0..line.matches('}').count() {
                    open.pop().ok_or("a block closes that never opened")?;
                }
                continue;
            }
            if line.starts_with('{') {
                open.push(declared.take().ok_or("a block opens without a joint")?);
                continue;
            }
            let (keyword, rest) = line
                .split_once(char::is_whitespace)
                .map_or((line, ""), |(keyword, rest)| (keyword, rest.trim()));
            match keyword.to_ascii_uppercase().as_str() {
                "ROOT" | "JOINT" => {
                    let parent = if keyword.eq_ignore_ascii_case("ROOT") {
                        None
                    } else {
                        Some(open.last().copied().flatten().ok_or("a joint lies outside any other")?)
                    };
                    if joints.len() == MAX_JOINTS {
                        return Err(String::from("its skeleton has too many joints"));
                    }
                    let (name, opens) = match rest.strip_suffix('{') {
                        Some(name) => (name.trim_end(), true),
                        None => (rest, false),
                    };
                    joints.push(Joint {
                        name: name.to_owned(),
                        parent,
                        offset: Vec3::ZERO,
                        channels: Vec::new(),
                        first: 0,
                        end: None,
                    });
                    let block = Some(joints.len() - 1);
                    if opens {
                        open.push(block);
                    } else {
                        declared = Some(block);
                    }
                }
                // End Site.
                "END" => {
                    if open.last().copied().flatten().is_none() {
                        return Err(String::from("an end site lies outside a joint"));
                    }
                    if rest.ends_with('{') {
                        open.push(None);
                    } else {
                        declared = Some(None);
                    }
                }
                "OFFSET" => {
                    let offset = vec3(rest)?;
                    match open.last().copied() {
                        Some(Some(joint)) => joints[joint].offset = offset,
                        // An end site's offset is its joint's.
                        Some(None) => {
                            if let Some(&Some(joint)) = open.iter().rev().nth(1) {
                                joints[joint].end.get_or_insert(offset);
                            }
                        }
                        None => return Err(String::from("an offset lies outside any joint")),
                    }
                }
                "CHANNELS" => {
                    let Some(Some(joint)) = open.last().copied() else {
                        return Err(String::from("channels lie outside a joint"));
                    };
                    let mut words = rest.split_whitespace();
                    let count: usize = words
                        .next()
                        .and_then(|count| count.parse().ok())
                        .ok_or("a joint's channels are not counted")?;
                    if count > MAX_CHANNELS_PER_JOINT {
                        return Err(String::from("a joint has too many channels"));
                    }
                    let channels: Vec<Channel> = words.take(count).map(Channel::from_name).collect();
                    if channels.len() < count {
                        return Err(String::from("a joint has fewer channels than it says"));
                    }
                    joints[joint].first = width;
                    joints[joint].channels = channels;
                    width += count;
                }
                "MOTION" => {
                    found_motion = true;
                    break;
                }
                _ => {}
            }
        }
        if !open.is_empty() {
            return Err(String::from("its skeleton's blocks do not close"));
        }
        if joints.is_empty() {
            return Err(String::from("it has no skeleton"));
        }
        if !found_motion {
            return Err(String::from("it has no motion"));
        }
        if width == 0 {
            return Err(String::from("it moves no joints"));
        }

        let mut frame_count: Option<usize> = None;
        let mut frame_time: Option<f64> = None;
        while frame_count.is_none() || frame_time.is_none() {
            let line = lines.next().ok_or("its motion has no frames")?.to_ascii_lowercase();
            if let Some(count) = line.strip_prefix("frames:") {
                frame_count = Some(count.trim().parse().map_err(|_| "its frame count is not a number")?);
            } else if let Some(time) = line.strip_prefix("frame time:") {
                frame_time = Some(time.trim().parse().map_err(|_| "its frame time is not a number")?);
            } else {
                return Err(String::from("its motion does not say how many frames it has and how long they are"));
            }
        }
        let frame_time = frame_time
            .filter(|time| FRAME_TIMES.contains(time))
            .unwrap_or(1.0 / 30.0);
        let wanted = frame_count
            .unwrap_or(usize::MAX)
            .min((MAX_SECONDS / frame_time).ceil() as usize + 2)
            .saturating_mul(width);
        let mut values = Vec::with_capacity(wanted.min(text.len() / 2));
        'frames: for line in lines {
            for word in line.split_whitespace() {
                if values.len() >= wanted {
                    break 'frames;
                }
                // A frame cut short ends the motion.
                let Ok(value) = word.parse::<f32>() else {
                    break 'frames;
                };
                values.push(if value.is_finite() { value } else { 0.0 });
            }
        }
        values.truncate(values.len() / width * width);
        if values.is_empty() {
            return Err(String::from("its motion has no frames"));
        }
        Ok(Bvh {
            joints,
            frame_time,
            width,
            values,
        })
    }

    fn frame(&self, index: usize) -> &[f32] {
        &self.values[index * self.width..(index + 1) * self.width]
    }
}

fn vec3(text: &str) -> Result<Vec3, String> {
    let mut numbers = text.split_whitespace().map(str::parse::<f32>);
    let mut next = || {
        numbers
            .next()
            .and_then(Result::ok)
            .filter(|number| number.is_finite())
            .ok_or_else(|| String::from("an offset is not three numbers"))
    };
    Ok(Vec3::new(next()?, next()?, next()?))
}

impl Capture for Bvh {
    fn joint_count(&self) -> usize {
        self.joints.len()
    }

    fn name(&self, joint: usize) -> &str {
        &self.joints[joint].name
    }

    fn parent(&self, joint: usize) -> Option<usize> {
        self.joints[joint].parent
    }

    fn end(&self, joint: usize) -> Option<Vec3> {
        self.joints[joint].end
    }

    fn rest(&self) -> Vec<(Quat, Vec3)> {
        let mut rest: Vec<(Quat, Vec3)> = Vec::with_capacity(self.joints.len());
        for joint in &self.joints {
            let parent = joint.parent.map_or(Vec3::ZERO, |parent| rest[parent].1);
            rest.push((Quat::IDENTITY, parent + joint.offset));
        }
        rest
    }

    fn frame_count(&self) -> usize {
        self.values.len() / self.width
    }

    fn frame_time(&self) -> f64 {
        self.frame_time
    }

    fn pose(&self, frame: usize, world: &mut Vec<(Quat, Vec3)>) {
        let values = self.frame(frame);
        world.clear();
        for joint in &self.joints {
            let mut translation = joint.offset;
            let mut rotation = Quat::IDENTITY;
            for (channel, &value) in joint.channels.iter().zip(&values[joint.first..]) {
                match *channel {
                    // Positions stand for the offset (as the tools that write them mean it).
                    Channel::Position(axis) => translation[axis] = value,
                    // Rotations apply in the order they are listed.
                    Channel::Rotation(axis) => rotation *= Quat::from_axis_angle(AXES[axis], value.to_radians()),
                    Channel::Other => {}
                }
            }
            let (parent_rotation, parent_position) = joint.parent.map_or((Quat::IDENTITY, Vec3::ZERO), |parent| world[parent]);
            world.push(((parent_rotation * rotation).normalize(), parent_position + parent_rotation * translation));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::vrm::capture::Skeleton;
    use crate::vrm::humanoid::Bone;
    use crate::vrm::motion::Frame;
    use crate::vrm::rig::{Pose, Rig};
    use std::path::Path;

    /// A test skeleton's joint: its name, its parent, its offset and its end site.
    pub(crate) struct J(pub &'static str, pub Option<usize>, pub [f32; 3], pub Option<[f32; 3]>);

    /// A small skeleton in the style of the CMU conversions, Y up and facing +Z: its legs rest
    /// 20° apart, its arms straight out. Legs are 16 units long.
    pub(crate) fn cmu_skeleton() -> Vec<J> {
        let (out, down) = (8.0 * 20f32.to_radians().sin(), -8.0 * 20f32.to_radians().cos());
        vec![
            J("Hips", None, [0.0, 0.0, 0.0], None),
            J("LHipJoint", Some(0), [0.0, 0.0, 0.0], None),
            J("LeftUpLeg", Some(1), [1.0, -1.0, 0.0], None),
            J("LeftLeg", Some(2), [out, down, 0.0], None),
            J("LeftFoot", Some(3), [out, down, 0.0], None),
            J("LeftToeBase", Some(4), [0.0, -0.5, 2.0], Some([0.0, 0.0, 1.0])),
            J("RHipJoint", Some(0), [0.0, 0.0, 0.0], None),
            J("RightUpLeg", Some(6), [-1.0, -1.0, 0.0], None),
            J("RightLeg", Some(7), [-out, down, 0.0], None),
            J("RightFoot", Some(8), [-out, down, 0.0], None),
            J("RightToeBase", Some(9), [0.0, -0.5, 2.0], Some([0.0, 0.0, 1.0])),
            J("LowerBack", Some(0), [0.0, 0.0, 0.0], None),
            J("Spine", Some(11), [0.0, 2.0, 0.0], None),
            J("Spine1", Some(12), [0.0, 2.0, 0.0], None),
            J("Neck", Some(13), [0.0, 0.0, 0.0], None),
            J("Neck1", Some(14), [0.0, 1.5, 0.0], None),
            J("Head", Some(15), [0.0, 1.5, 0.0], Some([0.0, 1.5, 0.0])),
            J("LeftShoulder", Some(13), [0.0, 0.0, 0.0], None),
            J("LeftArm", Some(17), [3.0, 1.2, 0.0], None),
            J("LeftForeArm", Some(18), [5.0, 0.0, 0.0], None),
            J("LeftHand", Some(19), [3.5, 0.0, 0.0], Some([1.0, 0.0, 0.0])),
            J("RightShoulder", Some(13), [0.0, 0.0, 0.0], None),
            J("RightArm", Some(21), [-3.0, 1.2, 0.0], None),
            J("RightForeArm", Some(22), [-5.0, 0.0, 0.0], None),
            J("RightHand", Some(23), [-3.5, 0.0, 0.0], Some([-1.0, 0.0, 0.0])),
        ]
    }

    pub(crate) const LEFT_UP_LEG: usize = 2;
    pub(crate) const LEFT_FOOT: usize = 4;
    pub(crate) const RIGHT_UP_LEG: usize = 7;
    pub(crate) const RIGHT_FOOT: usize = 9;
    pub(crate) const LEFT_ARM: usize = 18;
    /// Legs turned in to stand straight, and feet turned back to rest flat on the floor, as a
    /// performer's are.
    pub(crate) const STRAIGHT_LEGS: [(usize, [f32; 3]); 4] = [
        (LEFT_UP_LEG, [-20.0, 0.0, 0.0]),
        (LEFT_FOOT, [20.0, 0.0, 0.0]),
        (RIGHT_UP_LEG, [20.0, 0.0, 0.0]),
        (RIGHT_FOOT, [-20.0, 0.0, 0.0]),
    ];
    /// How high the hips stand above the floor with straight legs: hip joints 1 below the hips,
    /// legs 16 long, ankles 0.5 above the toes.
    pub(crate) const STANDING: f32 = 17.5;

    /// Writes a BVH file. The root has positions and rotations, every other joint rotations;
    /// each frame gives the root position and then every joint's Z, Y and X rotation.
    pub(crate) fn write(joints: &[J], frames: &[Vec<f32>], frame_time: f32) -> String {
        fn block(out: &mut String, joints: &[J], index: usize, order: &mut Vec<usize>) {
            order.push(index);
            let J(name, parent, [x, y, z], end) = &joints[index];
            let kind = if parent.is_none() { "ROOT" } else { "JOINT" };
            let channels = if parent.is_none() {
                "6 Xposition Yposition Zposition Zrotation Yrotation Xrotation"
            } else {
                "3 Zrotation Yrotation Xrotation"
            };
            out.push_str(&format!("{kind} {name}\n{{\n\tOFFSET {x} {y} {z}\n\tCHANNELS {channels}\n"));
            for child in (0..joints.len()).filter(|&child| joints[child].1 == Some(index)) {
                block(out, joints, child, order);
            }
            if let Some([x, y, z]) = end {
                out.push_str(&format!("\tEnd Site\n\t{{\n\t\tOFFSET {x} {y} {z}\n\t}}\n"));
            }
            out.push_str("}\n");
        }
        let mut out = String::from("HIERARCHY\n");
        let mut order = Vec::new();
        block(&mut out, joints, 0, &mut order);
        assert_eq!(order, (0..joints.len()).collect::<Vec<_>>(), "joints must be listed depth first");
        out.push_str(&format!("MOTION\nFrames: {}\nFrame Time: {frame_time}\n", frames.len()));
        for frame in frames {
            let line: Vec<String> = frame.iter().map(f32::to_string).collect();
            out.push_str(&line.join(" "));
            out.push('\n');
        }
        out
    }

    /// A frame: the root at `hips`, and some joints turned, by Z, Y and X degrees.
    pub(crate) fn frame(joints: usize, hips: [f32; 3], turns: &[(usize, [f32; 3])]) -> Vec<f32> {
        let mut values = vec![0.0; 3 + 3 * joints];
        values[..3].copy_from_slice(&hips);
        for &(joint, turn) in turns {
            values[3 + 3 * joint..6 + 3 * joint].copy_from_slice(&turn);
        }
        values
    }

    fn sampled(text: &str) -> Vec<Frame> {
        frames(text.as_bytes()).unwrap_or_else(|err| panic!("{err}"))
    }

    /// Where `bone` points in the normalized frame, relative to the model.
    pub(crate) fn pointing(frame: &Frame, bone: Bone, rest: Vec3) -> Vec3 {
        let world = Rig::world_rotations(&Pose {
            rotations: frame.rotations,
            hips_offset: frame.hips,
        });
        world[bone.index()] * rest
    }

    fn mapped(joints: &[(&str, Option<usize>)]) -> Vec<(Bone, String)> {
        let joints: Vec<Joint> = joints
            .iter()
            .map(|&(name, parent)| Joint {
                name: name.to_owned(),
                parent,
                offset: Vec3::ZERO,
                channels: Vec::new(),
                first: 0,
                end: None,
            })
            .collect();
        let bvh = Bvh {
            joints,
            frame_time: 1.0 / 30.0,
            width: 1,
            values: vec![0.0],
        };
        let skeleton = Skeleton::find(&bvh).unwrap_or_else(|err| panic!("{err}"));
        Bone::ALL
            .iter()
            .filter_map(|&bone| Some((bone, bvh.joints[skeleton.joints[bone.index()]?].name.clone())))
            .collect()
    }

    fn assert_has(found: &[(Bone, String)], expected: &[(Bone, &str)]) {
        for &(bone, name) in expected {
            let got = found.iter().find(|(known, _)| *known == bone).map(|(_, name)| name.as_str());
            assert_eq!(got, Some(name), "{bone:?}");
        }
    }

    #[test]
    fn finds_the_bones_of_cmu_skeletons() {
        let joints: Vec<(&str, Option<usize>)> = cmu_skeleton().iter().map(|J(name, parent, ..)| (*name, *parent)).collect();
        let found = mapped(&joints);
        assert_has(
            &found,
            &[
                (Bone::Hips, "Hips"),
                (Bone::Spine, "LowerBack"),
                (Bone::Chest, "Spine"),
                (Bone::UpperChest, "Spine1"),
                (Bone::Neck, "Neck"),
                (Bone::Head, "Head"),
                (Bone::LeftShoulder, "LeftShoulder"),
                (Bone::LeftUpperArm, "LeftArm"),
                (Bone::LeftLowerArm, "LeftForeArm"),
                (Bone::LeftHand, "LeftHand"),
                (Bone::RightUpperLeg, "RightUpLeg"),
                (Bone::RightLowerLeg, "RightLeg"),
                (Bone::RightFoot, "RightFoot"),
                (Bone::RightToes, "RightToeBase"),
            ],
        );
        assert_eq!(found.len(), 22);
    }

    #[test]
    fn finds_the_bones_of_poser_xsens_and_biped_skeletons() {
        // Poser and Second Life: collar, then shoulder for the upper arm.
        let poser = mapped(&[
            ("hip", None),
            ("abdomen", Some(0)),
            ("chest", Some(1)),
            ("neck", Some(2)),
            ("head", Some(3)),
            ("lCollar", Some(2)),
            ("lShldr", Some(5)),
            ("lForeArm", Some(6)),
            ("lHand", Some(7)),
            ("lThumb1", Some(8)),
            ("lIndex1", Some(8)),
            ("lIndex2", Some(10)),
            ("rCollar", Some(2)),
            ("rShldr", Some(12)),
            ("rForeArm", Some(13)),
            ("rHand", Some(14)),
            ("lButtock", Some(0)),
            ("lThigh", Some(16)),
            ("lShin", Some(17)),
            ("lFoot", Some(18)),
            ("rButtock", Some(0)),
            ("rThigh", Some(20)),
            ("rShin", Some(21)),
            ("rFoot", Some(22)),
        ]);
        assert_has(
            &poser,
            &[
                (Bone::Hips, "hip"),
                (Bone::Spine, "abdomen"),
                (Bone::Chest, "chest"),
                (Bone::LeftShoulder, "lCollar"),
                (Bone::LeftUpperArm, "lShldr"),
                (Bone::LeftThumbMetacarpal, "lThumb1"),
                (Bone::LeftIndexIntermediate, "lIndex2"),
                (Bone::LeftUpperLeg, "lThigh"),
                (Bone::RightLowerLeg, "rShin"),
            ],
        );

        // Xsens: shoulder is the upper arm, hip the upper leg.
        let xsens = mapped(&[
            ("Hips", None),
            ("Chest", Some(0)),
            ("Chest2", Some(1)),
            ("Chest3", Some(2)),
            ("Chest4", Some(3)),
            ("Neck", Some(4)),
            ("Head", Some(5)),
            ("RightCollar", Some(4)),
            ("RightShoulder", Some(7)),
            ("RightElbow", Some(8)),
            ("RightWrist", Some(9)),
            ("LeftCollar", Some(4)),
            ("LeftShoulder", Some(11)),
            ("LeftElbow", Some(12)),
            ("LeftWrist", Some(13)),
            ("RightHip", Some(0)),
            ("RightKnee", Some(15)),
            ("RightAnkle", Some(16)),
            ("RightToe", Some(17)),
            ("LeftHip", Some(0)),
            ("LeftKnee", Some(19)),
            ("LeftAnkle", Some(20)),
            ("LeftToe", Some(21)),
        ]);
        assert_has(
            &xsens,
            &[
                (Bone::Spine, "Chest"),
                (Bone::Chest, "Chest2"),
                (Bone::UpperChest, "Chest4"),
                (Bone::RightShoulder, "RightCollar"),
                (Bone::RightUpperArm, "RightShoulder"),
                (Bone::RightLowerArm, "RightElbow"),
                (Bone::RightHand, "RightWrist"),
                (Bone::LeftUpperLeg, "LeftHip"),
                (Bone::LeftToes, "LeftToe"),
            ],
        );

        // 3ds Max Biped: the clavicles hang from the neck.
        let biped = mapped(&[
            ("Bip01", None),
            ("Bip01 Pelvis", Some(0)),
            ("Bip01 Spine", Some(1)),
            ("Bip01 L Thigh", Some(2)),
            ("Bip01 L Calf", Some(3)),
            ("Bip01 L Foot", Some(4)),
            ("Bip01 R Thigh", Some(2)),
            ("Bip01 R Calf", Some(6)),
            ("Bip01 R Foot", Some(7)),
            ("Bip01 Spine1", Some(2)),
            ("Bip01 Neck", Some(9)),
            ("Bip01 L Clavicle", Some(10)),
            ("Bip01 L UpperArm", Some(11)),
            ("Bip01 L Forearm", Some(12)),
            ("Bip01 L Hand", Some(13)),
            ("Bip01 R Clavicle", Some(10)),
            ("Bip01 R UpperArm", Some(15)),
            ("Bip01 R Forearm", Some(16)),
            ("Bip01 R Hand", Some(17)),
            ("Bip01 Head", Some(10)),
        ]);
        assert_has(
            &biped,
            &[
                (Bone::Hips, "Bip01 Pelvis"),
                (Bone::Spine, "Bip01 Spine"),
                (Bone::Chest, "Bip01 Spine1"),
                (Bone::Neck, "Bip01 Neck"),
                (Bone::LeftShoulder, "Bip01 L Clavicle"),
                (Bone::LeftLowerLeg, "Bip01 L Calf"),
            ],
        );
    }

    #[test]
    fn turns_joints_between_bones_into_the_bone_before() {
        let joints: Vec<(&str, Option<usize>)> = cmu_skeleton().iter().map(|J(name, parent, ..)| (*name, *parent)).collect();
        let bvh = Bvh::parse(&write(&cmu_skeleton(), &[frame(25, [0.0; 3], &[])], 1.0 / 30.0)).unwrap();
        let skeleton = Skeleton::find(&bvh).unwrap();
        let name = |joint: Option<usize>| joint.map(|joint| joints[joint].0);
        // Neck1 turns the neck, which reaches the head through it.
        assert_eq!(name(skeleton.turns[Bone::Neck.index()]), Some("Neck1"));
        assert_eq!(name(skeleton.turns[Bone::LeftUpperArm.index()]), Some("LeftArm"));
    }

    #[test]
    fn rest_poses_become_the_t_pose() {
        let joints = cmu_skeleton();
        let rest = frame(joints.len(), [0.0, STANDING, 0.0], &[]);
        // Legs together, and the left arm down at the side.
        let mut turns = STRAIGHT_LEGS.to_vec();
        turns.push((LEFT_ARM, [-90.0, 0.0, 0.0]));
        let standing = frame(joints.len(), [0.0, STANDING, 0.0], &turns);
        let frames = sampled(&write(&joints, &[rest, standing], 1.0 / 30.0));
        assert_eq!(frames.len(), 2);

        // At rest the legs stay apart, as the skeleton rests...
        let leg = pointing(&frames[0], Bone::LeftUpperLeg, Vec3::NEG_Y);
        let apart = Vec3::new(20f32.to_radians().sin(), -20f32.to_radians().cos(), 0.0);
        assert!(leg.abs_diff_eq(apart, 1e-3), "{leg}");
        // ...and turned in, they stand straight, in the T-pose.
        for bone in [Bone::LeftUpperLeg, Bone::LeftLowerLeg, Bone::RightUpperLeg, Bone::RightFoot, Bone::Spine] {
            let rotation = frames[1].rotations[bone.index()];
            assert!(rotation.angle_between(Quat::IDENTITY) < 1e-3, "{bone:?}: {rotation}");
        }
        let arm = pointing(&frames[1], Bone::LeftUpperArm, Vec3::X);
        assert!(arm.abs_diff_eq(Vec3::NEG_Y, 1e-3), "{arm}");
        // Standing straight with the feet on the floor, the hips are where they rest.
        assert!(frames[1].hips.length() < 1e-3, "{}", frames[1].hips);
    }

    #[test]
    fn axes_units_and_handedness_do_not_matter() {
        // The same motion: the hips turned 30° left and the left arm lowered by 60°.
        let turns = [(0, [0.0, 30.0, 0.0]), (LEFT_ARM, [-60.0, 0.0, 0.0])];
        let joints = cmu_skeleton();
        let y_up = sampled(&write(
            &joints,
            &[frame(joints.len(), [0.0, STANDING, 0.0], &[]), frame(joints.len(), [0.0, STANDING, 0.0], &turns)],
            1.0 / 30.0,
        ));

        // Z up and in centimeters: (x, y, z) becomes (x, -z, y) times 100, so rotations about
        // Y turn about Z, and about Z about -Y.
        let z_up_joints: Vec<J> = cmu_skeleton()
            .into_iter()
            .map(|J(name, parent, [x, y, z], end)| J(name, parent, [100.0 * x, -100.0 * z, 100.0 * y], end.map(|[x, y, z]| [100.0 * x, -100.0 * z, 100.0 * y])))
            .collect();
        let z_up_turns = [(0, [30.0, 0.0, 0.0]), (LEFT_ARM, [0.0, 60.0, 0.0])];
        let hips = [0.0, 0.0, 100.0 * STANDING];
        let z_up = sampled(&write(
            &z_up_joints,
            &[frame(joints.len(), hips, &[]), frame(joints.len(), hips, &z_up_turns)],
            1.0 / 30.0,
        ));

        // Mirrored front to back, as a left-handed file would have it: Z flips, and so do
        // rotations about X and Y.
        let mirrored_joints: Vec<J> = cmu_skeleton()
            .into_iter()
            .map(|J(name, parent, [x, y, z], end)| J(name, parent, [x, y, -z], end.map(|[x, y, z]| [x, y, -z])))
            .collect();
        let mirrored_turns = [(0, [0.0, -30.0, 0.0]), (LEFT_ARM, [-60.0, 0.0, 0.0])];
        let mirrored = sampled(&write(
            &mirrored_joints,
            &[frame(joints.len(), [0.0, STANDING, 0.0], &[]), frame(joints.len(), [0.0, STANDING, 0.0], &mirrored_turns)],
            1.0 / 30.0,
        ));

        for other in [&z_up, &mirrored] {
            for (a, b) in y_up.iter().zip(other.iter()) {
                for &bone in Bone::ALL {
                    let (a, b) = (a.rotations[bone.index()], b.rotations[bone.index()]);
                    assert!(a.angle_between(b) < 1e-3, "{bone:?}: {a} != {b}");
                }
                assert!(a.hips.abs_diff_eq(b.hips, 1e-3), "{} != {}", a.hips, b.hips);
            }
        }
        // The arm went down by 60° in front of the turned body: out and down, not forward.
        let arm = pointing(&y_up[1], Bone::LeftUpperArm, Vec3::X);
        let body = y_up[1].rotations[Bone::Hips.index()];
        let expected = body * Quat::from_rotation_z(-60f32.to_radians()) * Vec3::X;
        assert!(arm.abs_diff_eq(expected, 1e-3), "{arm} != {expected}");
    }

    #[test]
    fn leaves_out_a_leading_t_pose_and_faces_the_front() {
        let joints = cmu_skeleton();
        // A T-pose, then the dance: turned 90° to the right, the arm down, swaying.
        let mut frames = vec![frame(joints.len(), [0.0, STANDING, 0.0], &[])];
        for index in 0..20 {
            let sway = 3.0 * (index as f32 * 0.5).sin();
            frames.push(frame(joints.len(), [0.0, STANDING, 0.0], &[(0, [0.0, -90.0 + sway, 0.0]), (LEFT_ARM, [-70.0, 0.0, 0.0])]));
        }
        let sampled = sampled(&write(&joints, &frames, 1.0 / 30.0));
        assert_eq!(sampled.len(), 20);
        let arm = pointing(&sampled[0], Bone::LeftUpperArm, Vec3::X);
        assert!(arm.y < -0.8, "the T-pose was left out: {arm}");
        // Faces the front on average.
        let ahead: Vec3 = sampled.iter().map(|frame| frame.rotations[Bone::Hips.index()] * Vec3::Z).sum();
        assert!(ahead.normalize().z > 0.99, "{ahead}");
    }

    #[test]
    fn resamples_to_30_frames_per_second() {
        let joints = cmu_skeleton();
        // One second at 120 frames per second, the hips sliding 4 units to the side.
        let frames: Vec<Vec<f32>> = (0..=120)
            .map(|index| frame(joints.len(), [index as f32 / 30.0, STANDING, 0.0], &[]))
            .collect();
        let sampled = super::frames(write(&joints, &frames, 1.0 / 120.0).as_bytes()).unwrap();
        assert_eq!(sampled.len(), 31);
        let step = (sampled[16].hips - sampled[15].hips) * 16.0;
        assert!(step.abs_diff_eq(Vec3::new(4.0 / 30.0, 0.0, 0.0), 1e-3), "{step}");
    }

    #[test]
    fn feet_stand_on_the_floor_wherever_the_file_puts_it() {
        let joints = cmu_skeleton();
        for floor in [0.0, 100.0, -40.0] {
            // Standing, with a jump of 2 units in the middle.
            let frames: Vec<Vec<f32>> = (0..30)
                .map(|index| {
                    let jump = if index == 15 { 2.0 } else { 0.0 };
                    frame(joints.len(), [0.0, floor + STANDING + jump, 0.0], &STRAIGHT_LEGS)
                })
                .collect();
            let sampled = sampled(&write(&joints, &frames, 1.0 / 30.0));
            assert!(sampled[0].hips.y.abs() < 1e-3, "{}", sampled[0].hips);
            assert!((sampled[15].hips.y - 2.0 / 16.0).abs() < 1e-3, "{}", sampled[15].hips);
        }
    }

    #[test]
    fn rejects_files_that_are_no_human_motion() {
        assert!(frames(b"not a motion").is_err());
        assert!(frames(b"HIERARCHY\nROOT Hips\n{\nOFFSET 0 0 0\n").is_err());
        let tail = [J("Root", None, [0.0; 3], None), J("Tail1", Some(0), [0.0, 0.0, -1.0], None), J("Tail2", Some(1), [0.0, 0.0, -1.0], Some([0.0, 0.0, -1.0]))];
        let err = frames(write(&tail, &[frame(3, [0.0; 3], &[])], 1.0 / 30.0).as_bytes()).unwrap_err();
        assert!(err.contains("human"), "{err}");
    }

    #[test]
    fn files_cut_short_are_refused_or_read_but_never_crash() {
        let joints = cmu_skeleton();
        let frames: Vec<Vec<f32>> = (0..8)
            .map(|index| frame(joints.len(), [0.0, STANDING + index as f32, 0.0], &STRAIGHT_LEGS))
            .collect();
        let text = write(&joints, &frames, 1.0 / 30.0);
        for end in (0..text.len()).step_by(5) {
            let _ = super::frames(&text.as_bytes()[..end]);
        }
        // A motion cut in its last frame keeps the frames before it.
        let cut = &text[..text.len() - 20];
        assert_eq!(super::frames(cut.as_bytes()).unwrap().len(), 7);
    }

    #[test]
    fn rotations_apply_in_the_order_the_channels_list_them() {
        // Z, then Y, then X: the arm turns about X first, which leaves it pointing out, and then
        // about Z, which raises it straight up. The other way round it would point ahead.
        let joints = cmu_skeleton();
        let raised = frame(joints.len(), [0.0, STANDING, 0.0], &[(LEFT_ARM, [90.0, 0.0, 90.0])]);
        let frames = sampled(&write(&joints, &[frame(joints.len(), [0.0, STANDING, 0.0], &[]), raised], 1.0 / 30.0));
        let arm = pointing(&frames[1], Bone::LeftUpperArm, Vec3::X);
        assert!(arm.abs_diff_eq(Vec3::Y, 1e-3), "{arm}");
    }

    /// Samples the BVH motions in `assets/mmd/motions/` (see `scripts/fetch-assets.sh`), which
    /// should stand on their feet and face the front.
    #[test]
    fn samples_the_sample_motions() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mmd/motions");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            eprintln!("No motions in {}; skipped", dir.display());
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("bvh")) {
                continue;
            }
            let frames = frames(&std::fs::read(&path).unwrap()).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            let count = frames.len() as f32;
            let height = frames.iter().map(|frame| frame.hips.y).sum::<f32>() / count;
            let down = frames.iter().map(|frame| pointing(frame, Bone::LeftUpperLeg, Vec3::NEG_Y).y).sum::<f32>() / count;
            let ahead: Vec3 = frames.iter().map(|frame| frame.rotations[Bone::Hips.index()] * Vec3::Z).sum();
            eprintln!(
                "{}: {} frames, hips {height:+.2} leg lengths, thighs {down:.2} down, facing {:.2}",
                path.display(),
                frames.len(),
                ahead.normalize().z
            );
            assert!(height.abs() < 0.25, "the hips float or sink");
            assert!(down < -0.6, "the legs do not hang down");
        }
    }
}
