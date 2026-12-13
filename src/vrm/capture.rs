//! Motion capture, retargeted onto the humanoid rig: what BVH and FBX motions share once their
//! files are read.
//!
//! A motion capture file names its joints as it likes, has no fixed axes, and rests in whatever
//! pose its skeleton was built in. So the humanoid bones are found by the joint names the common
//! conventions use (MotionBuilder and Mixamo, the CMU conversions, 3ds Max Biped, Poser and
//! Second Life, Xsens, Unreal and more); the up, left and forward axes by where those joints
//! rest; and the turns from the rest pose into the T-pose by where the arms and legs point. Each
//! bone's normalized rotation is then its world rotation relative to its rest, turned out of the
//! rest pose.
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

/// Motions longer than this are cut, in seconds.
pub(super) const MAX_SECONDS: f64 = 600.0;
/// The share of frames whose feet are lower than the floor: a little, for noise.
const FLOOR_PERCENTILE: f32 = 0.1;

/// A skeleton and its motion, as a file describes them. Joints come after their parents.
pub(super) trait Capture {
    fn joint_count(&self) -> usize;
    fn name(&self, joint: usize) -> &str;
    fn parent(&self, joint: usize) -> Option<usize>;
    /// The end of a joint that ends a chain, like a BVH end site, in the joint's own frame.
    fn end(&self, joint: usize) -> Option<Vec3>;
    /// Each joint's rotation and position in the file's world when the skeleton rests.
    fn rest(&self) -> Vec<(Quat, Vec3)>;
    fn frame_count(&self) -> usize;
    /// Seconds per frame.
    fn frame_time(&self) -> f64;
    /// Each joint's rotation and position in the file's world at `frame`, into `world`.
    fn pose(&self, frame: usize, world: &mut Vec<(Quat, Vec3)>);
}

/// Samples a motion capture into motion frames, at 30 frames per second.
pub(super) fn frames(capture: &impl Capture) -> Result<Vec<Frame>, String> {
    if capture.joint_count() == 0 || capture.frame_count() == 0 {
        return Err(String::from("it has no motion"));
    }
    Ok(Retarget::new(capture)?.frames())
}

/// Whether `joint` lies below `ancestor`.
fn is_below(capture: &impl Capture, joint: usize, ancestor: usize) -> bool {
    let mut at = capture.parent(joint);
    while let Some(parent) = at {
        if parent == ancestor {
            return true;
        }
        at = capture.parent(parent);
    }
    false
}

/// Words that name a rig rather than a bone, like Biped's `Bip01` and Mixamo's `mixamorig`,
/// or a bone's kind, like VRoid's `J` (joint) and `C` (center).
const PREFIXES: [&str; 9] = ["mixamorig", "bip", "j", "jnt", "jt", "def", "bn", "c", "m"];

/// A joint's name read for the bone it is: its side, and the rest in lowercase words, with
/// what says nothing about the bone left out. `Bip01 L Thigh` is the left `thigh`,
/// `mixamorig:LeftForeArm` the left `fore arm`, `spine_01` is `spine 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Name {
    side: Option<Side>,
    words: Vec<String>,
}

impl Name {
    pub(super) fn read(name: &str) -> Name {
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

/// Where the humanoid bones are in a motion capture skeleton.
#[derive(Debug, Clone)]
pub(super) struct Skeleton {
    /// The joint of each humanoid bone.
    pub joints: [Option<usize>; BONE_COUNT],
    /// The joint whose rotation turns each bone: the last joint before the next bone along its
    /// chain, which folds in joints between them, like a second neck joint.
    pub turns: [Option<usize>; BONE_COUNT],
}

impl Skeleton {
    pub(super) fn find(capture: &impl Capture) -> Result<Skeleton, String> {
        use Bone::*;
        let count = capture.joint_count();
        let names: Vec<Name> = (0..count).map(|joint| Name::read(capture.name(joint))).collect();
        let bases: Vec<String> = names.iter().map(Name::base).collect();
        let mut depth: Vec<usize> = Vec::with_capacity(count);
        for joint in 0..count {
            depth.push(capture.parent(joint).map_or(0, |parent| depth[parent] + 1));
        }
        let shallowest = |found: &mut dyn Iterator<Item = usize>| found.min_by_key(|&joint| depth[joint]);
        let mut map = [None; BONE_COUNT];

        // The hips by name, or else the root; the neck and head above them.
        let hips = shallowest(&mut (0..count).filter(|&joint| names[joint].is_hips())).unwrap_or(0);
        map[Hips.index()] = Some(hips);
        let neck = shallowest(&mut (0..count).filter(|&joint| names[joint].is_neck() && is_below(capture, joint, hips)));
        let head = shallowest(&mut (0..count).filter(|&joint| {
            names[joint].is_head() && is_below(capture, joint, neck.unwrap_or(hips))
        }));
        map[Neck.index()] = neck;
        map[Head.index()] = head;

        // The spine is what lies between the hips and the neck (or the head).
        if let Some(top) = neck.or(head) {
            let mut chain = Vec::new();
            let mut at = capture.parent(top);
            while let Some(joint) = at.filter(|&joint| joint != hips) {
                chain.push(joint);
                at = capture.parent(joint);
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
                    shallowest(&mut (0..count).filter(|&joint| {
                        names[joint].side == Some(side)
                            && bases[joint] == *alias
                            && !used.contains(&joint)
                            && is_below(capture, joint, hips)
                    }))
                });
                if let Some(joint) = found {
                    map[bones[index].index()] = Some(joint);
                    used.push(joint);
                }
            }

            let mut fingers: Vec<(Bone, usize)> = Vec::new();
            for joint in 0..count {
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
                if !is_below(capture, joint, above) {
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
            if let Some(last) = next.and_then(|next| capture.parent(next)) {
                if is_below(capture, last, joint) {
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

/// How a motion capture maps onto the humanoid rig.
struct Retarget<'a, C: Capture> {
    capture: &'a C,
    skeleton: Skeleton,
    /// Turns the file's axes into the normalized frame's.
    basis: Mat3,
    /// Each bone's turn from the rest pose into the T-pose, as a world rotation.
    corrections: [Quat; BONE_COUNT],
    /// Each joint's rest rotation, inverted.
    rest_inverse: Vec<Quat>,
    /// The rest position of the hips, normalized frame.
    rest_hips: Vec3,
    leg_length: f32,
    /// How high the hips are above the floor in the T-pose, if the skeleton has legs.
    standing_height: Option<f32>,
    /// The points of the feet that may touch the floor: a joint, and an offset from it.
    feet: Vec<(usize, Vec3)>,
}

impl<'a, C: Capture> Retarget<'a, C> {
    fn new(capture: &'a C) -> Result<Self, String> {
        use Bone::*;
        let skeleton = Skeleton::find(capture)?;
        let rest_pose = capture.rest();
        let rest: Vec<Vec3> = rest_pose.iter().map(|&(_, position)| position).collect();
        // A point given in a joint's own frame, where it rests.
        let resting = |joint: usize, offset: Vec3| rest[joint] + rest_pose[joint].0 * offset;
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
            let tip = at(toe).or_else(|| capture.end(foot).map(|end| resting(foot, end)));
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
                if let Some(end) = capture.end(joint) {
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
                .map(|&(joint, offset)| (basis * resting(joint, offset)).y)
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
            capture,
            skeleton,
            basis,
            corrections,
            rest_inverse: rest_pose.iter().map(|(rotation, _)| rotation.inverse()).collect(),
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
        self.capture.pose(frame, world);
        let mut normalized = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            normalized[bone.index()] = match self.skeleton.turns[bone.index()] {
                Some(joint) => {
                    let turned = world[joint].0 * self.rest_inverse[joint];
                    (self.turn(turned) * self.corrections[bone.index()].inverse()).normalize()
                }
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
            .capture
            .frame_count()
            .min((2.0 / self.capture.frame_time()) as usize + 2);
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
        let count = self.capture.frame_count();
        let start = usize::from(self.starts_with_a_pose());
        let span = ((count - start - 1) as f64 * self.capture.frame_time()).min(MAX_SECONDS);
        // A little slack, for frame times written to only a few digits.
        let wanted = (span * f64::from(FPS) + 0.01).floor() as usize + 1;

        let mut world = Vec::new();
        let mut cached: Vec<(usize, Sample)> = Vec::new();
        let mut samples = Vec::with_capacity(wanted);
        for index in 0..wanted {
            let at = start as f64 + index as f64 / f64::from(FPS) / self.capture.frame_time();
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
}
