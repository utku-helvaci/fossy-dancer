//! Dances from motion files: MikuMikuDance's VMD motions, VRM animations, and BVH and FBX motion
//! capture, retargeted onto the humanoid rig so that they play on any 3D dancer, VRM or MMD, in
//! time with the music.
//!
//! A motion is sampled once, at 30 frames per second, into poses in the rig's normalized frame
//! (rotations relative to the T-pose). VMD rotations are relative to an MMD model's A-pose, so
//! the arms are turned out of it as the rig does for MMD models. Legs on IK become foot targets,
//! in leg lengths, so that they fit dancers of any size. VRM animations and motion capture are
//! sampled in their own modules. The motion's tempo comes from its file name
//! (`dance_128bpm.vmd`) or from how its movement repeats.

use super::dance::{Face, Timing};
use super::humanoid::{Bone, BONE_COUNT};
use super::mmd;
use super::rig::{humanoid_parent, t_pose_corrections, Pose, Rig, Side, Straighten};
use super::vmd::{self, Vmd};
use glam::{Quat, Vec3};
use std::path::Path;

/// Beats per row of the dance; see the stage.
const BEATS_PER_ROW: f64 = 2.0;
/// Refuse absurdly large files.
const MAX_FILE_SIZE: u64 = 64 << 20;
/// Frames per beat when the tempo cannot be found: 120 BPM.
const DEFAULT_FRAMES_PER_BEAT: f32 = 15.0;
/// Tempos a motion may have.
const MIN_BPM: f32 = 60.0;
const MAX_BPM: f32 = 200.0;
/// Seconds over which a motion's wandering about the stage is averaged out, so the dancer stays
/// in the middle.
const RECENTER_SECONDS: f32 = 1.5;

/// Where the bones of MikuMikuDance's own model rest, which VMD motions are made for: in MMD
/// units, left-handed, the left side at +X.
mod standard {
    use glam::Vec3;
    pub const CENTER: Vec3 = Vec3::new(0.0, 8.0, 0.0);
    pub const LOWER_BODY: Vec3 = Vec3::new(0.0, 13.24, -0.26);
    pub const UPPER_BODY: Vec3 = Vec3::new(0.0, 13.30, -0.26);
    pub const NECK: Vec3 = Vec3::new(0.0, 16.42, 0.0);
    pub const HEAD: Vec3 = Vec3::new(0.0, 16.80, 0.0);
    pub const SHOULDER: Vec3 = Vec3::new(0.14, 16.13, 0.26);
    pub const ARM: Vec3 = Vec3::new(0.89, 15.69, 0.32);
    pub const ELBOW: Vec3 = Vec3::new(3.59, 14.15, 0.28);
    pub const WRIST: Vec3 = Vec3::new(5.27, 12.73, 0.27);
    pub const MIDDLE: Vec3 = Vec3::new(6.15, 11.96, 0.23);
    pub const LEG: Vec3 = Vec3::new(0.80, 10.75, -0.07);
    pub const KNEE: Vec3 = Vec3::new(0.67, 5.93, -0.05);
    pub const ANKLE: Vec3 = Vec3::new(0.88, 1.34, 0.0);
}

/// One sampled moment of a motion.
#[derive(Debug, Clone)]
pub(super) struct Frame {
    /// Each bone's rotation relative to its humanoid parent, normalized.
    pub rotations: [Quat; BONE_COUNT],
    /// How far the hips moved, in leg lengths.
    pub hips: Vec3,
    /// For each leg on IK (left, right): the ankle's offset from where it rests, in leg lengths,
    /// and the foot's rotation relative to the model.
    pub feet: [Option<(Vec3, Quat)>; 2],
    pub face: Face,
}

/// A dance from a motion file.
pub struct Motion {
    pub name: String,
    frames: Vec<Frame>,
    pub frames_per_beat: f32,
    /// The frame of a beat.
    pub beat_offset: f32,
}

impl Motion {
    /// Reads a motion file: MMD's VMD, a VRM animation (VRMA), or BVH or FBX motion capture.
    pub fn load(path: &Path) -> Result<Motion, String> {
        let size = std::fs::metadata(path)
            .map_err(|err| format!("Could not read {}: {err}", path.display()))?
            .len();
        if size > MAX_FILE_SIZE {
            return Err(format!("{} is too large to load", path.display()));
        }
        let bytes = std::fs::read(path).map_err(|err| format!("Could not read {}: {err}", path.display()))?;
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
        let motion = match extension.as_deref() {
            Some("vrma") => super::vrma::frames(&bytes).map(|frames| Motion::from_frames(name, frames)),
            Some("bvh") => super::bvh::frames(&bytes).map(|frames| Motion::from_frames(name, frames)),
            Some("fbx") => super::fbx::frames(&bytes).map(|frames| Motion::from_frames(name, frames)),
            _ => Vmd::parse(&bytes).and_then(|vmd| Motion::from_vmd(&vmd, name)),
        };
        motion.map_err(|err| format!("Could not load {}: {err}", path.display()))
    }

    pub fn from_vmd(vmd: &Vmd, name: String) -> Result<Motion, String> {
        let moves_body = SOURCES.iter().any(|(_, names)| names.iter().any(|name| vmd.bones.contains_key(*name)))
            || ["センター", "下半身", "上半身", "左足IK", "右足IK"]
                .iter()
                .any(|name| vmd.bones.contains_key(*name));
        if !moves_body {
            return Err(String::from("it moves no body bones (it may be a camera or a face motion)"));
        }
        let source = Source::new();
        let count = vmd.last_frame() as usize + 1;
        let frames: Vec<Frame> = (0..count).map(|frame| source.frame(vmd, frame as f32)).collect();
        Ok(Motion::from_frames(name, frames))
    }

    /// A motion from frames sampled at 30 per second: kept in the middle of the stage, with its
    /// tempo from its name or its movement.
    pub(super) fn from_frames(name: String, mut frames: Vec<Frame>) -> Motion {
        recenter(&mut frames);
        let (frames_per_beat, beat_offset) = tempo_from_name(&name)
            .map(|bpm| (vmd::FPS * 60.0 / bpm, 0.0))
            .or_else(|| find_tempo(&frames))
            .unwrap_or((DEFAULT_FRAMES_PER_BEAT, 0.0));
        Motion {
            name,
            frames,
            frames_per_beat,
            beat_offset,
        }
    }

    /// The tempo the motion was made for.
    #[cfg(test)]
    pub fn bpm(&self) -> f32 {
        vmd::FPS * 60.0 / self.frames_per_beat
    }

    /// The pose and face at `timing`, for `rig`'s dancer.
    pub fn pose(&self, rig: &Rig, timing: Timing) -> (Pose, Face) {
        let beats = (timing.cycle as f64 + f64::from(timing.phase)) * BEATS_PER_ROW;
        let count = self.frames.len();
        let at = (beats * f64::from(self.frames_per_beat) + f64::from(self.beat_offset)).rem_euclid(count as f64);
        let index = (at.floor() as usize).min(count - 1);
        let t = at.fract() as f32;
        let (a, b) = (&self.frames[index], &self.frames[(index + 1) % count]);

        let mut pose = Pose::default();
        for (rotation, (from, to)) in pose.rotations.iter_mut().zip(a.rotations.iter().zip(&b.rotations)) {
            *rotation = from.slerp(*to, t);
        }
        let leg = rig.leg_length(Side::Left).max(0.1);
        pose.hips_offset = a.hips.lerp(b.hips, t) * leg;
        for (side, foot, index) in [(Side::Left, Bone::LeftFoot, 0), (Side::Right, Bone::RightFoot, 1)] {
            if let (Some((from, from_turn)), Some((to, to_turn))) = (a.feet[index], b.feet[index]) {
                let target = rig.rest_position(foot) + from.lerp(to, t) * leg;
                rig.place_foot(&mut pose, side, target, from_turn.slerp(to_turn, t));
            }
        }
        (pose, a.face.blend(&b.face, t))
    }
}

/// The MMD bones that move each humanoid bone, in order: their rotations multiply.
const SOURCES: &[(Bone, &[&str])] = &[
    (Bone::Hips, &["下半身"]),
    (Bone::Spine, &["上半身"]),
    (Bone::Chest, &["上半身2"]),
    (Bone::Neck, &["首"]),
    (Bone::Head, &["頭"]),
    (Bone::LeftShoulder, &["左肩P", "左肩"]),
    (Bone::RightShoulder, &["右肩P", "右肩"]),
    (Bone::LeftUpperArm, &["左腕", "左腕捩"]),
    (Bone::RightUpperArm, &["右腕", "右腕捩"]),
    (Bone::LeftLowerArm, &["左ひじ", "左手捩"]),
    (Bone::RightLowerArm, &["右ひじ", "右手捩"]),
    (Bone::LeftHand, &["左手首"]),
    (Bone::RightHand, &["右手首"]),
    (Bone::LeftUpperLeg, &["左足"]),
    (Bone::RightUpperLeg, &["右足"]),
    (Bone::LeftLowerLeg, &["左ひざ"]),
    (Bone::RightLowerLeg, &["右ひざ"]),
    (Bone::LeftFoot, &["左足首"]),
    (Bone::RightFoot, &["右足首"]),
    (Bone::LeftThumbMetacarpal, &["左親指0"]),
    (Bone::LeftThumbProximal, &["左親指1"]),
    (Bone::LeftThumbDistal, &["左親指2"]),
    (Bone::LeftIndexProximal, &["左人指1"]),
    (Bone::LeftIndexIntermediate, &["左人指2"]),
    (Bone::LeftIndexDistal, &["左人指3"]),
    (Bone::LeftMiddleProximal, &["左中指1"]),
    (Bone::LeftMiddleIntermediate, &["左中指2"]),
    (Bone::LeftMiddleDistal, &["左中指3"]),
    (Bone::LeftRingProximal, &["左薬指1"]),
    (Bone::LeftRingIntermediate, &["左薬指2"]),
    (Bone::LeftRingDistal, &["左薬指3"]),
    (Bone::LeftLittleProximal, &["左小指1"]),
    (Bone::LeftLittleIntermediate, &["左小指2"]),
    (Bone::LeftLittleDistal, &["左小指3"]),
    (Bone::RightThumbMetacarpal, &["右親指0"]),
    (Bone::RightThumbProximal, &["右親指1"]),
    (Bone::RightThumbDistal, &["右親指2"]),
    (Bone::RightIndexProximal, &["右人指1"]),
    (Bone::RightIndexIntermediate, &["右人指2"]),
    (Bone::RightIndexDistal, &["右人指3"]),
    (Bone::RightMiddleProximal, &["右中指1"]),
    (Bone::RightMiddleIntermediate, &["右中指2"]),
    (Bone::RightMiddleDistal, &["右中指3"]),
    (Bone::RightRingProximal, &["右薬指1"]),
    (Bone::RightRingIntermediate, &["右薬指2"]),
    (Bone::RightRingDistal, &["右薬指3"]),
    (Bone::RightLittleProximal, &["右小指1"]),
    (Bone::RightLittleIntermediate, &["右小指2"]),
    (Bone::RightLittleDistal, &["右小指3"]),
];

/// The skeleton VMD motions are made for.
struct Source {
    /// Corrections from its A-pose to the T-pose, as world rotations.
    corrections: [Quat; BONE_COUNT],
    leg_length: f32,
}

impl Source {
    fn new() -> Self {
        use standard::*;
        let d = mmd::direction;
        let mut rest = [Vec3::ZERO; BONE_COUNT];
        let mirror = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
        let known: [(Bone, Vec3); 18] = [
            (Bone::Hips, LOWER_BODY),
            (Bone::Spine, UPPER_BODY),
            (Bone::Neck, NECK),
            (Bone::Head, HEAD),
            (Bone::LeftShoulder, SHOULDER),
            (Bone::LeftUpperArm, ARM),
            (Bone::LeftLowerArm, ELBOW),
            (Bone::LeftHand, WRIST),
            (Bone::LeftMiddleProximal, MIDDLE),
            (Bone::RightShoulder, mirror(SHOULDER)),
            (Bone::RightUpperArm, mirror(ARM)),
            (Bone::RightLowerArm, mirror(ELBOW)),
            (Bone::RightHand, mirror(WRIST)),
            (Bone::RightMiddleProximal, mirror(MIDDLE)),
            (Bone::LeftUpperLeg, LEG),
            (Bone::LeftLowerLeg, KNEE),
            (Bone::LeftFoot, ANKLE),
            (Bone::RightUpperLeg, mirror(LEG)),
        ];
        for &bone in Bone::ALL {
            rest[bone.index()] = humanoid_parent(bone).map_or(Vec3::ZERO, |parent| rest[parent.index()]);
            if let Some(&(_, position)) = known.iter().find(|(known, _)| *known == bone) {
                rest[bone.index()] = d(position);
            }
        }
        rest[Bone::RightLowerLeg.index()] = d(mirror(KNEE));
        rest[Bone::RightFoot.index()] = d(mirror(ANKLE));
        let has = |bone: Bone| known.iter().any(|(known, _)| *known == bone);
        Self {
            corrections: t_pose_corrections(has, &rest, Straighten::Arms),
            leg_length: (LEG - KNEE).length() + (KNEE - ANKLE).length(),
        }
    }

    /// The pose at `frame` of `vmd`.
    fn frame(&self, vmd: &Vmd, frame: f32) -> Frame {
        use standard::*;
        let d = mmd::direction;
        // A bone's translation (MMD units, turned right-handed) and rotation at this frame.
        let key = |name: &str| {
            vmd.bone(name, frame)
                .map_or((Vec3::ZERO, Quat::IDENTITY), |(translation, rotation)| (d(translation), mmd::rotation(rotation)))
        };
        let (root_move, root) = key("全ての親");
        let (center_move, center) = key("センター");
        let (groove_move, groove) = key("グルーブ");
        let (waist_move, waist) = key("腰");
        let base = root * center * groove * waist;

        let mut world = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            let parent = match bone {
                Bone::Hips | Bone::Spine => base,
                _ => humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| world[parent.index()]),
            };
            let own = SOURCES
                .iter()
                .find(|(source, _)| *source == bone)
                .map_or(Quat::IDENTITY, |(_, names)| names.iter().fold(Quat::IDENTITY, |turn, name| turn * key(name).1));
            world[bone.index()] = parent * own;
        }

        // Normalized: turned out of the A-pose, then relative to the humanoid parent.
        let normalized: [Quat; BONE_COUNT] =
            std::array::from_fn(|index| world[index] * self.corrections[index].inverse());
        let mut rotations = [Quat::IDENTITY; BONE_COUNT];
        for &bone in Bone::ALL {
            let parent = humanoid_parent(bone).map_or(Quat::IDENTITY, |parent| normalized[parent.index()]);
            rotations[bone.index()] = (parent.inverse() * normalized[bone.index()]).normalize();
        }

        // Where the lower body ends up, through the root, center, groove and waist.
        let hips_at = root_move
            + root * (d(CENTER) + center_move + center * (groove_move + groove * (waist_move + waist * (d(LOWER_BODY) - d(CENTER)))));
        let hips = (hips_at - d(LOWER_BODY)) / self.leg_length;

        let mut feet = [None, None];
        for (index, (ik, ankle)) in [("左足IK", ANKLE), ("右足IK", Vec3::new(-ANKLE.x, ANKLE.y, ANKLE.z))].into_iter().enumerate() {
            if !vmd.ik_on(ik, frame) {
                continue;
            }
            let (ik_move, ik_turn) = key(ik);
            let rest = d(ankle);
            let target = root_move + root * (rest + ik_move);
            feet[index] = Some(((target - rest) / self.leg_length, (root * ik_turn).normalize()));
        }

        let morph = |name: &str| vmd.morph(name, frame).clamp(0.0, 1.0);
        let face = Face {
            happy: morph("笑い").max(0.7 * morph("にこり")),
            relaxed: morph("なごみ"),
            surprised: morph("びっくり"),
            sad: morph("困る"),
            aa: (morph("あ") + 0.5 * morph("え") + 0.3 * morph("い")).min(1.0),
            oh: (morph("お") + 0.6 * morph("う")).min(1.0),
            blink: morph("まばたき").max(0.5 * (morph("ウィンク") + morph("ウィンク右"))),
        };
        Frame {
            rotations,
            hips,
            feet,
            face,
        }
    }
}

/// Takes out the motion's slow wandering about the stage, keeping its steps and sways.
fn recenter(frames: &mut [Frame]) {
    let count = frames.len();
    let half = (RECENTER_SECONDS * vmd::FPS / 2.0) as usize;
    // Running sums of the horizontal hips offset make each window's average cheap.
    let mut sums = vec![Vec3::ZERO; count + 1];
    for (index, frame) in frames.iter().enumerate() {
        sums[index + 1] = sums[index] + Vec3::new(frame.hips.x, 0.0, frame.hips.z);
    }
    let drift: Vec<Vec3> = (0..count)
        .map(|index| {
            let start = index.saturating_sub(half);
            let end = (index + half + 1).min(count);
            (sums[end] - sums[start]) / (end - start) as f32
        })
        .collect();
    for (frame, drift) in frames.iter_mut().zip(drift) {
        frame.hips -= drift;
        for (offset, _) in frame.feet.iter_mut().flatten() {
            *offset -= drift;
        }
    }
}

/// A tempo in the file name, like `dance_128bpm.vmd` or `Dance 95 BPM.vmd`.
fn tempo_from_name(name: &str) -> Option<f32> {
    let lower = name.to_lowercase();
    let at = lower.find("bpm")?;
    let before = lower[..at].trim_end_matches([' ', '_', '-']);
    let digits: String = before.chars().rev().take_while(char::is_ascii_digit).collect();
    let bpm: f32 = digits.chars().rev().collect::<String>().parse().ok()?;
    (40.0..=300.0).contains(&bpm).then_some(bpm)
}

/// The motion's beat, from how its movement repeats: frames per beat, and the frame of a beat
/// (where the hips are lowest, as dances bounce down on the beat).
fn find_tempo(frames: &[Frame]) -> Option<(f32, f32)> {
    let count = frames.len();
    if count < 4 * vmd::FPS as usize {
        return None;
    }
    // How much the dancer moves from each frame to the next.
    let world: Vec<[Quat; BONE_COUNT]> = frames.iter().map(|frame| Rig::world_rotations(&Pose {
        rotations: frame.rotations,
        hips_offset: frame.hips,
    })).collect();
    let watched = [
        Bone::Hips,
        Bone::Spine,
        Bone::Head,
        Bone::LeftUpperArm,
        Bone::RightUpperArm,
        Bone::LeftLowerArm,
        Bone::RightLowerArm,
    ];
    let mut speed = vec![0.0f32; count];
    for index in 1..count {
        let turning: f32 = watched
            .iter()
            .map(|bone| world[index][bone.index()].angle_between(world[index - 1][bone.index()]))
            .sum();
        let stepping: f32 = frames[index]
            .feet
            .iter()
            .zip(&frames[index - 1].feet)
            .filter_map(|(now, before)| Some((now.as_ref()?.0 - before.as_ref()?.0).length()))
            .sum();
        speed[index] = turning + 4.0 * (frames[index].hips - frames[index - 1].hips).length() + 2.0 * stepping;
    }
    let mean = speed.iter().sum::<f32>() / count as f32;
    let signal: Vec<f32> = speed.iter().map(|value| value - mean).collect();
    let energy = signal.iter().map(|value| value * value).sum::<f32>() / count as f32;
    if energy <= 1e-9 {
        return None;
    }
    let correlation = |lag: usize| {
        if lag >= count {
            return 0.0;
        }
        let sum: f32 = signal[lag..].iter().zip(&signal).map(|(a, b)| a * b).sum();
        sum / (count - lag) as f32 / energy
    };
    let lag_of = |bpm: f32| vmd::FPS * 60.0 / bpm;
    let preferred = lag_of(120.0);
    let score = |lag: usize| {
        let octaves = (lag as f32 / preferred).log2() / 0.5;
        (-0.5 * octaves * octaves).exp() * (correlation(lag) + 0.5 * correlation(2 * lag)).max(0.0)
    };
    let shortest = lag_of(MAX_BPM).floor() as usize;
    let longest = lag_of(MIN_BPM).ceil() as usize;
    let best = (shortest..=longest).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    if correlation(best) < 0.1 {
        return None;
    }
    // Refine the period from its multiples, where whole frames measure it finer.
    let mut period = best as f32;
    for multiple in [8usize, 4, 2] {
        let center = best * multiple;
        if center + 3 >= count / 2 {
            continue;
        }
        let peak = (center - 2..=center + 2).max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))?;
        let (before, at, after) = (correlation(peak - 1), correlation(peak), correlation(peak + 1));
        let curvature = before - 2.0 * at + after;
        let offset = if curvature < 0.0 {
            (0.5 * (before - after) / curvature).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        period = (peak as f32 + offset) / multiple as f32;
        break;
    }

    // The beat falls where the hips are lowest, on average over the motion.
    let steps = period.ceil() as usize;
    let depth = |start: usize| {
        let mut sum = 0.0;
        let mut at = start as f32;
        while (at as usize) < count {
            sum -= frames[at as usize].hips.y;
            at += period;
        }
        sum
    };
    let offset = (0..steps).max_by(|&a, &b| depth(a).total_cmp(&depth(b))).unwrap_or(0);
    Some((period, offset as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm::vmd::tests::tiny_vmd;

    #[test]
    fn reads_the_tempo_from_the_file_name() {
        assert_eq!(tempo_from_name("wavefile_128bpm"), Some(128.0));
        assert_eq!(tempo_from_name("Dance 95 BPM (full)"), Some(95.0));
        assert_eq!(tempo_from_name("dance-140-bpm"), Some(140.0));
        assert_eq!(tempo_from_name("dance"), None);
        assert_eq!(tempo_from_name("bpm"), None);
        assert_eq!(tempo_from_name("dance_5000bpm"), None);
    }

    #[test]
    fn the_reference_arms_are_turned_out_of_the_a_pose() {
        let source = Source::new();
        // The reference's left upper arm points out and about 30° down; turned, it points out.
        let arm = mmd::direction(standard::ELBOW - standard::ARM).normalize();
        let turned = source.corrections[Bone::LeftUpperArm.index()] * arm;
        assert!(turned.abs_diff_eq(Vec3::X, 1e-4), "{turned}");
        assert!((9.0..10.0).contains(&source.leg_length));
    }

    #[test]
    fn a_motion_without_keys_stands_in_mmds_rest_pose() {
        let frame = Source::new().frame(&Vmd::default(), 0.0);
        // The arms hang out and down as on MMD's own model...
        let world = Rig::world_rotations(&Pose {
            rotations: frame.rotations,
            hips_offset: Vec3::ZERO,
        });
        let arm = world[Bone::LeftUpperArm.index()] * Vec3::X;
        let expected = mmd::direction(standard::ELBOW - standard::ARM).normalize();
        assert!(arm.abs_diff_eq(expected, 1e-4), "{arm} != {expected}");
        // ...and the rest stands straight.
        for bone in [Bone::Hips, Bone::Spine, Bone::Head, Bone::LeftUpperLeg] {
            assert!(frame.rotations[bone.index()].angle_between(Quat::IDENTITY) < 1e-4, "{bone:?}");
        }
        assert!(frame.hips.length() < 1e-4);
        for foot in frame.feet {
            let (offset, turn) = foot.expect("IK is on");
            assert!(offset.length() < 1e-4 && turn.angle_between(Quat::IDENTITY) < 1e-4);
        }
        // The tiny motion raises the center bone by 2 units over 10 frames and turns it.
        let vmd = Vmd::parse(&tiny_vmd()).unwrap();
        let motion = Motion::from_vmd(&vmd, String::from("tiny")).unwrap();
        assert_eq!(motion.frames.len(), 11);
        assert_eq!(motion.frames[5].face.blink, 1.0);
        let raised = motion.frames[10].hips.y * Source::new().leg_length;
        assert!((raised - 2.0).abs() < 0.05, "{raised}");
    }

    #[test]
    fn camera_motions_are_not_dances() {
        assert!(Motion::from_vmd(&Vmd::default(), String::from("camera")).is_err());
    }

    /// Reads the motions in `assets/mmd/motions/` (see `scripts/fetch-assets.sh`).
    #[test]
    fn reads_the_sample_motions() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mmd/motions");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            eprintln!("No motions in {}; skipped", dir.display());
            return;
        };
        for entry in entries.flatten() {
            let motion = Motion::load(&entry.path()).unwrap_or_else(|err| panic!("{err}"));
            eprintln!(
                "{}: {} frames, {:.1} BPM, beat at frame {}",
                motion.name,
                motion.frames.len(),
                motion.bpm(),
                motion.beat_offset
            );
            assert!(motion.frames.len() > 10);
        }
    }
}
