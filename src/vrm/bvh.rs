//! BVH motions (Biovision Hierarchy), the motion capture format most animation tools read and
//! write, sampled into the frames of a [`super::motion::Motion`]. Written from the publicly
//! documented file layout.
//!
//! A BVH file names its joints as it likes, has no fixed axes, and rests in whatever pose its
//! skeleton was built in: its rotations are relative to the pose its joint offsets draw. So the
//! humanoid bones are found by the joint names the common conventions use (MotionBuilder and
//! Mixamo, the CMU conversions, 3ds Max Biped, Poser and Second Life, Xsens, Unreal and more);
//! the up, left and forward axes by where those joints rest; and the turns from the rest pose
//! into the T-pose by where the arms and legs point. Each bone's normalized rotation is then its
//! world rotation, turned out of the rest pose.
//!
//! Motion capture is not made to loop or to face an audience, so the motion is turned to face
//! the front on average, its feet are put on the floor, and a leading T-pose frame (which some
//! conversions add for retargeting) is left out.

use super::dance::Face;
use super::humanoid::{Bone, BONE_COUNT};
use super::motion::Frame;
use super::rig::{humanoid_parent, t_pose_corrections, Side, Straighten};
use super::vmd::FPS;
use glam::{Mat3, Quat, Vec3};
use std::ops::RangeInclusive;

/// Motions longer than this are cut, in seconds.
const MAX_SECONDS: f64 = 600.0;
/// Limits on what a file may declare, against broken files.
const MAX_JOINTS: usize = 1024;
const MAX_CHANNELS_PER_JOINT: usize = 16;
/// Frame times outside this range, in seconds, are taken to be 1/30 s.
const FRAME_TIMES: RangeInclusive<f64> = 0.0005..=1.0;
/// The share of frames whose feet are lower than the floor: a little, for noise.
const FLOOR_PERCENTILE: f32 = 0.1;
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// Samples a BVH motion into motion frames.
pub(super) fn frames(bytes: &[u8]) -> Result<Vec<Frame>, String> {
    let text = String::from_utf8_lossy(bytes);
    let bvh = Bvh::parse(&text)?;
    Ok(Retarget::new(&bvh)?.frames())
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

    fn frame_count(&self) -> usize {
        self.values.len() / self.width
    }

    fn frame(&self, index: usize) -> &[f32] {
        &self.values[index * self.width..(index + 1) * self.width]
    }

    /// Where each joint rests.
    fn rest_positions(&self) -> Vec<Vec3> {
        let mut positions: Vec<Vec3> = Vec::with_capacity(self.joints.len());
        for joint in &self.joints {
            let parent = joint.parent.map_or(Vec3::ZERO, |parent| positions[parent]);
            positions.push(parent + joint.offset);
        }
        positions
    }

    /// Whether `joint` lies below `ancestor`.
    fn is_below(&self, joint: usize, ancestor: usize) -> bool {
        let mut at = self.joints[joint].parent;
        while let Some(parent) = at {
            if parent == ancestor {
                return true;
            }
            at = self.joints[parent].parent;
        }
        false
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

/// Words that name a rig rather than a bone, like Biped's `Bip01` and Mixamo's `mixamorig`,
/// or a bone's kind, like VRoid's `J` (joint) and `C` (center).
const PREFIXES: [&str; 9] = ["mixamorig", "bip", "j", "jnt", "jt", "def", "bn", "c", "m"];

/// A joint's name read for the bone it is: its side, and the rest in lowercase words, with
/// what says nothing about the bone left out. `Bip01 L Thigh` is the left `thigh`,
/// `mixamorig:LeftForeArm` the left `fore arm`, `spine_01` is `spine 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Name {
    side: Option<Side>,
    words: Vec<String>,
}

impl Name {
    fn read(name: &str) -> Name {
        // Namespaces, like `mixamorig:` or `Armature|`.
        let name = name.rsplit([':', '|']).next().unwrap_or(name);
        let mut words: Vec<String> = Vec::new();
        let mut after_prefix = false;
        for word in split_words(name) {
            let digits = word.bytes().all(|byte| byte.is_ascii_digit());
            if PREFIXES.contains(&word.as_str()) || (digits && after_prefix) {
                after_prefix = true;
                continue;
            }
            after_prefix = false;
            if digits {
                let trimmed = word.trim_start_matches('0');
                words.push(String::from(if trimmed.is_empty() { "0" } else { trimmed }));
                continue;
            }
            // `leftarm`, written without a break.
            match ["left", "right"].into_iter().find(|side| word.len() > side.len() && word.starts_with(side)) {
                Some(side) => {
                    words.push(side.to_owned());
                    words.push(word[side.len()..].to_owned());
                }
                None => words.push(word),
            }
        }
        let Some(at) = words.iter().position(|word| matches!(word.as_str(), "left" | "l" | "right" | "r")) else {
            return Name { side: None, words };
        };
        let side = if words[at].starts_with('l') { Side::Left } else { Side::Right };
        // A side at the end follows the bone's name (`upperarm_l`); anywhere else it leads it,
        // after whatever names the rig (`Skeleton_LeftArm`).
        let words = if at + 1 == words.len() {
            words[..at].to_vec()
        } else {
            words[at + 1..].to_vec()
        };
        Name {
            side: Some(side),
            words,
        }
    }

    /// The words run together, like `upleg`.
    fn base(&self) -> String {
        self.words.concat()
    }

    /// The last word that is not a number.
    fn last_word(&self) -> Option<&str> {
        self.words
            .iter()
            .rev()
            .find(|word| !word.bytes().all(|byte| byte.is_ascii_digit()))
            .map(String::as_str)
    }

    fn is_hips(&self) -> bool {
        self.side.is_none() && matches!(self.last_word(), Some("hips" | "hip" | "pelvis"))
    }

    fn is_neck(&self) -> bool {
        self.side.is_none() && self.words.iter().any(|word| word == "neck")
    }

    fn is_head(&self) -> bool {
        self.side.is_none() && self.last_word() == Some("head")
    }

    /// The finger bone this is, for names like `LeftHandIndex1`, `lMid2` or `thumb_01_r`.
    fn finger(&self, base: &str) -> Option<Bone> {
        use Bone::*;
        let segment: usize = self.words.last()?.parse().ok().filter(|segment| (1..=3).contains(segment))?;
        let finger = match ["thumb", "index", "middle", "ring", "pinky", "little", "mid"]
            .iter()
            .position(|finger| base.contains(finger))?
        {
            0 => 0,
            1 => 1,
            2 | 6 => 2,
            3 => 3,
            _ => 4,
        };
        let bones = match self.side? {
            Side::Left => [
                [LeftThumbMetacarpal, LeftThumbProximal, LeftThumbDistal],
                [LeftIndexProximal, LeftIndexIntermediate, LeftIndexDistal],
                [LeftMiddleProximal, LeftMiddleIntermediate, LeftMiddleDistal],
                [LeftRingProximal, LeftRingIntermediate, LeftRingDistal],
                [LeftLittleProximal, LeftLittleIntermediate, LeftLittleDistal],
            ],
            Side::Right => [
                [RightThumbMetacarpal, RightThumbProximal, RightThumbDistal],
                [RightIndexProximal, RightIndexIntermediate, RightIndexDistal],
                [RightMiddleProximal, RightMiddleIntermediate, RightMiddleDistal],
                [RightRingProximal, RightRingIntermediate, RightRingDistal],
                [RightLittleProximal, RightLittleIntermediate, RightLittleDistal],
            ],
        };
        Some(bones[finger][segment - 1])
    }
}

/// Splits a name into lowercase words at separators, at changes of case (`LeftUpLeg`,
/// `LHipJoint`) and between letters and digits (`Spine1`).
fn split_words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    for (index, &char) in chars.iter().enumerate() {
        if !char.is_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        if let Some(&before) = index.checked_sub(1).and_then(|before| chars.get(before)) {
            let after = chars.get(index + 1).copied();
            let boundary = (before.is_lowercase() && char.is_uppercase())
                || (before.is_uppercase() && char.is_uppercase() && after.is_some_and(char::is_lowercase))
                || (before.is_alphanumeric() && before.is_ascii_digit() != char.is_ascii_digit());
            if boundary && !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        }
        word.extend(char.to_lowercase());
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// The names each limb bone goes by, the most telling first, with its bone on each side.
/// `shoulder` is the upper arm only in skeletons that also have a collar bone.
const LIMBS: [([Bone; 2], &[&str]); 8] = [
    ([Bone::LeftShoulder, Bone::RightShoulder], &["clavicle", "collar", "shoulder"]),
    ([Bone::LeftUpperArm, Bone::RightUpperArm], &["upperarm", "uparm", "arm", "shldr", "shoulder"]),
    ([Bone::LeftLowerArm, Bone::RightLowerArm], &["forearm", "lowerarm", "loarm", "elbow"]),
    ([Bone::LeftHand, Bone::RightHand], &["hand", "wrist"]),
    ([Bone::LeftUpperLeg, Bone::RightUpperLeg], &["upleg", "upperleg", "thigh", "hip"]),
    ([Bone::LeftLowerLeg, Bone::RightLowerLeg], &["leg", "lowerleg", "loleg", "calf", "shin", "knee"]),
    ([Bone::LeftFoot, Bone::RightFoot], &["foot", "ankle"]),
    ([Bone::LeftToes, Bone::RightToes], &["toebase", "toe", "toes", "ball", "toe0"]),
];

/// Where the humanoid bones are in a BVH skeleton.
#[derive(Debug, Clone)]
struct Skeleton {
    /// The joint of each humanoid bone.
    joints: [Option<usize>; BONE_COUNT],
    /// The joint whose rotation turns each bone: the last joint before the next bone along its
    /// chain, which folds in joints between them, like a second neck joint.
    turns: [Option<usize>; BONE_COUNT],
}

impl Skeleton {
    fn find(bvh: &Bvh) -> Result<Skeleton, String> {
        use Bone::*;
        let joints = &bvh.joints;
        let names: Vec<Name> = joints.iter().map(|joint| Name::read(&joint.name)).collect();
        let bases: Vec<String> = names.iter().map(Name::base).collect();
        let mut depth: Vec<usize> = Vec::with_capacity(joints.len());
        for joint in joints {
            depth.push(joint.parent.map_or(0, |parent| depth[parent] + 1));
        }
        let shallowest = |found: &mut dyn Iterator<Item = usize>| found.min_by_key(|&joint| depth[joint]);
        let mut map = [None; BONE_COUNT];

        // The hips by name, or else the root; the neck and head above them.
        let hips = shallowest(&mut (0..joints.len()).filter(|&joint| names[joint].is_hips())).unwrap_or(0);
        map[Hips.index()] = Some(hips);
        let neck = shallowest(&mut (0..joints.len()).filter(|&joint| names[joint].is_neck() && bvh.is_below(joint, hips)));
        let head = shallowest(&mut (0..joints.len()).filter(|&joint| {
            names[joint].is_head() && bvh.is_below(joint, neck.unwrap_or(hips))
        }));
        map[Neck.index()] = neck;
        map[Head.index()] = head;

        // The spine is what lies between the hips and the neck (or the head).
        if let Some(top) = neck.or(head) {
            let mut chain = Vec::new();
            let mut at = joints[top].parent;
            while let Some(joint) = at.filter(|&joint| joint != hips) {
                chain.push(joint);
                at = joints[joint].parent;
            }
            chain.reverse();
            map[Spine.index()] = chain.first().copied();
            map[Chest.index()] = chain.get(1).copied();
            if chain.len() >= 3 {
                map[UpperChest.index()] = chain.last().copied();
            }
        }

        for (index, side) in [Side::Left, Side::Right].into_iter().enumerate() {
            let mut used = Vec::new();
            for (bones, aliases) in &LIMBS {
                let found = aliases.iter().find_map(|alias| {
                    shallowest(&mut (0..joints.len()).filter(|&joint| {
                        names[joint].side == Some(side)
                            && bases[joint] == *alias
                            && !used.contains(&joint)
                            && bvh.is_below(joint, hips)
                    }))
                });
                if let Some(joint) = found {
                    map[bones[index].index()] = Some(joint);
                    used.push(joint);
                }
            }

            let mut fingers: Vec<(Bone, usize)> = Vec::new();
            for joint in 0..joints.len() {
                if names[joint].side != Some(side) {
                    continue;
                }
                if let Some(bone) = names[joint].finger(&bases[joint]) {
                    match fingers.iter_mut().find(|(known, _)| *known == bone) {
                        Some(found) if depth[joint] < depth[found.1] => found.1 = joint,
                        Some(_) => {}
                        None => fingers.push((bone, joint)),
                    }
                }
            }
            // A lone finger stands in for the whole hand, as in the CMU skeleton, which
            // captured none.
            let kinds = |bone: Bone| (bone.index() - LeftThumbMetacarpal.index()) % 15 / 3;
            let mut distinct: Vec<usize> = fingers.iter().map(|&(bone, _)| kinds(bone)).collect();
            distinct.sort_unstable();
            distinct.dedup();
            if distinct.len() >= 2 {
                for (bone, joint) in fingers {
                    map[bone.index()] = Some(joint);
                }
            }
        }

        // Each bone must lie below the bone it hangs from.
        for &bone in Bone::ALL {
            let Some(joint) = map[bone.index()] else {
                continue;
            };
            let mut parent = humanoid_parent(bone);
            while let Some(above) = parent.filter(|above| map[above.index()].is_none()) {
                parent = humanoid_parent(above);
            }
            if let Some(above) = parent.and_then(|above| map[above.index()]) {
                if !bvh.is_below(joint, above) {
                    map[bone.index()] = None;
                }
            }
        }

        let has = |bone: Bone| map[bone.index()].is_some();
        let legs = [LeftUpperLeg, LeftLowerLeg, RightUpperLeg, RightLowerLeg].into_iter().all(has);
        let arms = [LeftUpperArm, LeftLowerArm, RightUpperArm, RightLowerArm].into_iter().all(has);
        if !legs && !arms {
            return Err(String::from("its joints are not named like those of a human skeleton"));
        }

        let mut turns = map;
        for &bone in Bone::ALL {
            let Some(joint) = map[bone.index()] else {
                continue;
            };
            let next = chain_after(bone).into_iter().find_map(|next| map[next.index()]);
            if let Some(last) = next.and_then(|next| joints[next].parent) {
                if bvh.is_below(last, joint) {
                    turns[bone.index()] = Some(last);
                }
            }
        }
        Ok(Skeleton { joints: map, turns })
    }
}

/// The bones that continue `bone`'s chain, nearest first.
fn chain_after(bone: Bone) -> Vec<Bone> {
    const SPINE: [Bone; 5] = [Bone::Spine, Bone::Chest, Bone::UpperChest, Bone::Neck, Bone::Head];
    if let Some(at) = SPINE.iter().position(|&spine| spine == bone) {
        return SPINE[at + 1..].to_vec();
    }
    // Limbs and fingers: the bone's only child, its only child, and so on.
    let mut after = Vec::new();
    let mut at = bone;
    loop {
        let mut children = Bone::ALL.iter().filter(|&&child| humanoid_parent(child) == Some(at));
        match (children.next(), children.next()) {
            (Some(&child), None) => {
                after.push(child);
                at = child;
            }
            _ => return after,
        }
    }
}

/// The axis `vector` points along most, or `None` for no vector.
fn main_axis(vector: Vec3) -> Option<Vec3> {
    let size = vector.abs();
    if size.max_element() < 1e-6 {
        return None;
    }
    Some(if size.x >= size.y && size.x >= size.z {
        Vec3::X * vector.x.signum()
    } else if size.y >= size.z {
        Vec3::Y * vector.y.signum()
    } else {
        Vec3::Z * vector.z.signum()
    })
}

/// One moment of the motion, before it is turned to face the front.
#[derive(Debug, Clone)]
struct Sample {
    /// Each bone's world rotation relative to the T-pose.
    normalized: [Quat; BONE_COUNT],
    /// Where the hips are, in the normalized frame but the file's units.
    hips: Vec3,
    /// How high the lowest point of the feet is.
    floor: f32,
}

impl Sample {
    fn blend(&self, other: &Sample, t: f32) -> Sample {
        Sample {
            normalized: std::array::from_fn(|index| self.normalized[index].slerp(other.normalized[index], t)),
            hips: self.hips.lerp(other.hips, t),
            floor: self.floor + (other.floor - self.floor) * t,
        }
    }
}

/// How a BVH motion maps onto the humanoid rig.
struct Retarget<'a> {
    bvh: &'a Bvh,
    skeleton: Skeleton,
    /// Turns the file's axes into the normalized frame's.
    basis: Mat3,
    /// Each bone's turn from the rest pose into the T-pose, as a world rotation.
    corrections: [Quat; BONE_COUNT],
    /// The rest position of the hips, normalized frame.
    rest_hips: Vec3,
    leg_length: f32,
    /// How high the hips are above the floor in the T-pose, if the skeleton has legs.
    standing_height: Option<f32>,
    /// The points of the feet that may touch the floor: a joint, and an offset from it.
    feet: Vec<(usize, Vec3)>,
}

impl<'a> Retarget<'a> {
    fn new(bvh: &'a Bvh) -> Result<Self, String> {
        use Bone::*;
        let skeleton = Skeleton::find(bvh)?;
        let rest = bvh.rest_positions();
        let joint = |bone: Bone| skeleton.joints[bone.index()];
        let at = |bone: Bone| joint(bone).map(|joint| rest[joint]);

        // Up runs from the hips to the head, left from the right limbs to the left ones, and
        // ahead is where the toes point, or else left × up as in a right-handed file.
        let hips = at(Hips).expect("the skeleton has hips");
        let up = at(Head)
            .map(|head| head - hips)
            .or_else(|| Some(hips - (at(LeftFoot)? + at(RightFoot)?) / 2.0))
            .and_then(main_axis)
            .ok_or("its skeleton has no head or feet to tell which way is up")?;
        let mut across = Vec3::ZERO;
        for (left, right) in [
            (LeftUpperLeg, RightUpperLeg),
            (LeftFoot, RightFoot),
            (LeftUpperArm, RightUpperArm),
            (LeftHand, RightHand),
        ] {
            if let (Some(left), Some(right)) = (at(left), at(right)) {
                across += left - right;
            }
        }
        let left = main_axis(across - up * across.dot(up)).ok_or("its left and right sides rest in the same place")?;
        let mut ahead = left.cross(up);
        let mut toes = Vec3::ZERO;
        for (foot, toe) in [(LeftFoot, LeftToes), (RightFoot, RightToes)] {
            let Some(foot) = joint(foot) else {
                continue;
            };
            let tip = at(toe).or_else(|| bvh.joints[foot].end.map(|end| rest[foot] + end));
            if let Some(tip) = tip {
                toes += tip - rest[foot];
            }
        }
        if (toes - up * toes.dot(up)).dot(ahead) < -0.5 * toes.length() {
            ahead = -ahead;
        }
        let basis = Mat3::from_cols(left, up, ahead).transpose();

        let mut bone_rest = [Vec3::ZERO; BONE_COUNT];
        for &bone in Bone::ALL {
            bone_rest[bone.index()] = match joint(bone) {
                Some(joint) => basis * rest[joint],
                None => humanoid_parent(bone).map_or(Vec3::ZERO, |parent| bone_rest[parent.index()]),
            };
        }
        let corrections = t_pose_corrections(|bone| joint(bone).is_some(), &bone_rest, Straighten::Limbs);

        let mut feet = Vec::new();
        for bone in [LeftFoot, LeftToes, RightFoot, RightToes] {
            if let Some(joint) = joint(bone) {
                feet.push((joint, Vec3::ZERO));
                if let Some(end) = bvh.joints[joint].end {
                    feet.push((joint, end));
                }
            }
        }

        // Each leg, straightened: its length, and how high it holds the hips.
        let mut legs = Vec::new();
        for (upper, lower, foot, toe) in [
            (LeftUpperLeg, LeftLowerLeg, LeftFoot, LeftToes),
            (RightUpperLeg, RightLowerLeg, RightFoot, RightToes),
        ] {
            let (Some(_), Some(_), Some(ankle)) = (joint(upper), joint(lower), joint(foot)) else {
                continue;
            };
            let [hip, knee, ankle_at] = [upper, lower, foot].map(|bone| bone_rest[bone.index()]);
            let length = (knee - hip).length() + (ankle_at - knee).length();
            let lowest = feet
                .iter()
                .filter(|&&(joint, _)| joint == ankle || Some(joint) == skeleton.joints[toe.index()])
                .map(|&(joint, offset)| (basis * (rest[joint] + offset)).y)
                .fold(ankle_at.y, f32::min);
            legs.push((length, bone_rest[Hips.index()].y - hip.y + length + ankle_at.y - lowest));
        }
        let leg_length = if legs.is_empty() {
            at(Head).map_or(1.0, |head| (head - hips).length())
        } else {
            legs.iter().map(|&(length, _)| length).sum::<f32>() / legs.len() as f32
        };
        if leg_length < 1e-4 {
            return Err(String::from("its skeleton has no size"));
        }
        let standing_height = (!legs.is_empty()).then(|| legs.iter().map(|&(_, height)| height).sum::<f32>() / legs.len() as f32);

        Ok(Self {
            bvh,
            skeleton,
            basis,
            corrections,
            rest_hips: bone_rest[Hips.index()],
            leg_length,
            standing_height,
            feet,
        })
    }

    /// A rotation in the file's axes, in the normalized frame's.
    fn turn(&self, rotation: Quat) -> Quat {
        Quat::from_mat3(&(self.basis * Mat3::from_quat(rotation) * self.basis.transpose()))
    }

    /// The pose at a frame of the file. `world` is room for each joint's world transform.
    fn sample(&self, frame: usize, world: &mut Vec<(Quat, Vec3)>) -> Sample {
        let values = self.bvh.frame(frame);
        world.clear();
        for joint in &self.bvh.joints {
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

        let mut normalized = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            normalized[bone.index()] = match self.skeleton.turns[bone.index()] {
                Some(joint) => (self.turn(world[joint].0) * self.corrections[bone.index()].inverse()).normalize(),
                None => humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| normalized[parent.index()]),
            };
        }
        let hips = self.skeleton.joints[Bone::Hips.index()].expect("the skeleton has hips");
        let floor = self
            .feet
            .iter()
            .map(|&(joint, offset)| (self.basis * (world[joint].1 + world[joint].0 * offset)).y)
            .fold(f32::INFINITY, f32::min);
        Sample {
            normalized,
            hips: self.basis * world[hips].1,
            floor,
        }
    }

    /// Whether the first frame is a pose of its own, like the T-pose some conversions put
    /// first for retargeting, rather than the start of the motion: it jumps to the second.
    fn starts_with_a_pose(&self) -> bool {
        let probe = self
            .bvh
            .frame_count()
            .min((2.0 / self.bvh.frame_time) as usize + 2);
        if probe < 5 {
            return false;
        }
        let mut world = Vec::new();
        let samples: Vec<Sample> = (0..probe).map(|frame| self.sample(frame, &mut world)).collect();
        let bones: Vec<usize> = (0..BONE_COUNT).filter(|&index| self.skeleton.turns[index].is_some()).collect();
        let change = |a: &Sample, b: &Sample| {
            bones
                .iter()
                .map(|&index| a.normalized[index].angle_between(b.normalized[index]))
                .sum::<f32>()
                + 2.0 * (b.hips - a.hips).length() / self.leg_length
        };
        let mut steps: Vec<f32> = samples[1..].windows(2).map(|pair| change(&pair[0], &pair[1])).collect();
        steps.sort_by(f32::total_cmp);
        let typical = steps[steps.len() / 2].max(1e-3);
        let first = change(&samples[0], &samples[1]);
        first > 0.5 && first > 8.0 * typical
    }

    /// The motion at 30 frames per second.
    fn frames(&self) -> Vec<Frame> {
        let count = self.bvh.frame_count();
        let start = usize::from(self.starts_with_a_pose());
        let span = ((count - start - 1) as f64 * self.bvh.frame_time).min(MAX_SECONDS);
        // A little slack, for frame times written to only a few digits.
        let wanted = (span * f64::from(FPS) + 0.01).floor() as usize + 1;

        let mut world = Vec::new();
        let mut cached: Vec<(usize, Sample)> = Vec::new();
        let mut samples = Vec::with_capacity(wanted);
        for index in 0..wanted {
            let at = start as f64 + index as f64 / f64::from(FPS) / self.bvh.frame_time;
            let before = (at.floor() as usize).min(count - 1);
            let after = (before + 1).min(count - 1);
            cached.retain(|(frame, _)| *frame >= before);
            for frame in [before, after] {
                if !cached.iter().any(|(known, _)| *known == frame) {
                    cached.push((frame, self.sample(frame, &mut world)));
                }
            }
            let sample = |frame: usize| &cached.iter().find(|(known, _)| *known == frame).expect("sampled above").1;
            samples.push(sample(before).blend(sample(after), (at - before as f64).clamp(0.0, 1.0) as f32));
        }

        // Turn the dance to face the front, as it does on average, or as it starts out when it
        // spins all around.
        let heading = |sample: &Sample| {
            let ahead = sample.normalized[Bone::Hips.index()] * Vec3::Z;
            Vec3::new(ahead.x, 0.0, ahead.z).try_normalize()
        };
        let mean = samples.iter().filter_map(heading).sum::<Vec3>() / samples.len() as f32;
        let facing = if mean.length() > 0.3 {
            mean
        } else {
            heading(&samples[0]).unwrap_or(Vec3::Z)
        };
        let to_front = Quat::from_rotation_y(-facing.x.atan2(facing.z));

        // Heights are measured from the floor the feet stand on.
        let mut floors: Vec<f32> = samples.iter().map(|sample| sample.floor).collect();
        floors.sort_by(f32::total_cmp);
        let floor = floors[((floors.len() - 1) as f32 * FLOOR_PERCENTILE) as usize];
        let mean_height = samples.iter().map(|sample| sample.hips.y).sum::<f32>() / samples.len() as f32;

        samples
            .iter()
            .map(|sample| {
                let normalized = sample.normalized.map(|rotation| to_front * rotation);
                let mut rotations = [Quat::IDENTITY; BONE_COUNT];
                for &bone in Bone::ALL {
                    let parent = humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| normalized[parent.index()]);
                    rotations[bone.index()] = (parent.inverse() * normalized[bone.index()]).normalize();
                }
                let moved = to_front * (sample.hips - self.rest_hips);
                let height = match self.standing_height {
                    Some(standing) if floor.is_finite() => sample.hips.y - floor - standing,
                    _ => sample.hips.y - mean_height,
                };
                Frame {
                    rotations,
                    hips: Vec3::new(moved.x, height, moved.z) / self.leg_length,
                    feet: [None, None],
                    face: Face::default(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm::rig::{Pose, Rig};
    use std::path::Path;

    /// A test skeleton's joint: its name, its parent, its offset and its end site.
    struct J(&'static str, Option<usize>, [f32; 3], Option<[f32; 3]>);

    /// A small skeleton in the style of the CMU conversions, Y up and facing +Z: its legs rest
    /// 20° apart, its arms straight out. Legs are 16 units long.
    fn cmu_skeleton() -> Vec<J> {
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

    const LEFT_UP_LEG: usize = 2;
    const LEFT_FOOT: usize = 4;
    const RIGHT_UP_LEG: usize = 7;
    const RIGHT_FOOT: usize = 9;
    const LEFT_ARM: usize = 18;
    /// Legs turned in to stand straight, and feet turned back to rest flat on the floor, as a
    /// performer's are.
    const STRAIGHT_LEGS: [(usize, [f32; 3]); 4] = [
        (LEFT_UP_LEG, [-20.0, 0.0, 0.0]),
        (LEFT_FOOT, [20.0, 0.0, 0.0]),
        (RIGHT_UP_LEG, [20.0, 0.0, 0.0]),
        (RIGHT_FOOT, [-20.0, 0.0, 0.0]),
    ];
    /// How high the hips stand above the floor with straight legs: hip joints 1 below the hips,
    /// legs 16 long, ankles 0.5 above the toes.
    const STANDING: f32 = 17.5;

    /// Writes a BVH file. The root has positions and rotations, every other joint rotations;
    /// each frame gives the root position and then every joint's Z, Y and X rotation.
    fn write(joints: &[J], frames: &[Vec<f32>], frame_time: f32) -> String {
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
    fn frame(joints: usize, hips: [f32; 3], turns: &[(usize, [f32; 3])]) -> Vec<f32> {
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
    fn pointing(frame: &Frame, bone: Bone, rest: Vec3) -> Vec3 {
        let world = Rig::world_rotations(&Pose {
            rotations: frame.rotations,
            hips_offset: frame.hips,
        });
        world[bone.index()] * rest
    }

    #[test]
    fn reads_names_the_way_the_common_conventions_write_them() {
        let read = |name: &str| {
            let name = Name::read(name);
            (name.side, name.base())
        };
        let left = |base: &str| (Some(Side::Left), String::from(base));
        let right = |base: &str| (Some(Side::Right), String::from(base));
        let center = |base: &str| (None, String::from(base));
        assert_eq!(read("LeftUpLeg"), left("upleg"));
        assert_eq!(read("mixamorig:LeftForeArm"), left("forearm"));
        assert_eq!(read("mixamorig1_RightHandThumb1"), right("handthumb1"));
        assert_eq!(read("Bip01 L Thigh"), left("thigh"));
        assert_eq!(read("Bip001 R Toe0"), right("toe0"));
        assert_eq!(read("upperarm_r"), right("upperarm"));
        assert_eq!(read("lShldr"), left("shldr"));
        assert_eq!(read("LHipJoint"), left("hipjoint"));
        assert_eq!(read("Shoulder.L"), left("shoulder"));
        assert_eq!(read("leftarm"), left("arm"));
        assert_eq!(read("J_Bip_L_UpperArm"), left("upperarm"));
        assert_eq!(read("J_Bip_C_Hips"), center("hips"));
        assert_eq!(read("spine_01"), center("spine1"));
        assert_eq!(read("Hips"), center("hips"));
        assert_eq!(read("mPelvis"), center("pelvis"));
        assert!(Name::read("HeadTop_End").last_word() != Some("head"));
        assert_eq!(Name::read("thumb_01_l").finger("thumb1"), Some(Bone::LeftThumbMetacarpal));
        assert_eq!(Name::read("lMid2").finger("mid2"), Some(Bone::LeftMiddleIntermediate));
        assert_eq!(Name::read("RightHandPinky3").finger("handpinky3"), Some(Bone::RightLittleDistal));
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
