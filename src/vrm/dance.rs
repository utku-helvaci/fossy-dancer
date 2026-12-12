//! Procedural dances for VRM models, timed to the beat.
//!
//! Each move is a function of where the dancer is within a row: as with sprite sheets, a row
//! lasts two beats at normal speed. The moves are original, written for this project.

use super::humanoid::{Bone, LEFT_FINGERS, RIGHT_FINGERS};
use super::rig::{Pose, Rig, Side};
use glam::{EulerRot, Mat3, Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Row names, as for sprite sheets: the first row doubles as the idle animation and the last one
/// plays while the dancer is held.
pub const ROW_NAMES: [&str; 9] = [
    "Waiting",
    "Bounce",
    "Sway",
    "Raise the roof",
    "Kick",
    "Clap",
    "Spin",
    "Wave",
    "Held",
];

pub const HELD_ROW: usize = ROW_NAMES.len() - 1;
/// Rows from this one on play motions from files, in the order the stage lists them.
pub const MOTION_ROW: usize = ROW_NAMES.len();

pub fn move_names() -> Vec<String> {
    ROW_NAMES[..HELD_ROW]
        .iter()
        .map(|&name| name.to_owned())
        .collect()
}

/// Expression weights, 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Face {
    pub happy: f32,
    pub relaxed: f32,
    pub surprised: f32,
    pub sad: f32,
    pub aa: f32,
    pub oh: f32,
    /// Closes the eyes on top of the dancer's own blinking.
    pub blink: f32,
}

impl Face {
    /// The face tinted by the music: `dark` (minor chords, 0 to 1) saddens it, `tense`
    /// (diminished and augmented chords) surprises it.
    pub fn with_mood(self, dark: f32, tense: f32) -> Face {
        Face {
            happy: self.happy * (1.0 - dark),
            relaxed: self.relaxed * (1.0 - 0.7 * dark) * (1.0 - 0.5 * tense),
            sad: self.sad.max(0.5 * dark),
            surprised: self.surprised.max(0.45 * tense),
            ..self
        }
    }

    pub fn blend(&self, other: &Face, amount: f32) -> Face {
        let mix = |a: f32, b: f32| a + (b - a) * amount;
        Face {
            happy: mix(self.happy, other.happy),
            relaxed: mix(self.relaxed, other.relaxed),
            surprised: mix(self.surprised, other.surprised),
            sad: mix(self.sad, other.sad),
            aa: mix(self.aa, other.aa),
            oh: mix(self.oh, other.oh),
            blink: mix(self.blink, other.blink),
        }
    }
}

/// Where the dancer is: `phase` runs from 0 to 1 over a row and `cycle` counts rows, so moves
/// can alternate from one row to the next.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub phase: f32,
    pub cycle: i64,
}

impl Timing {
    /// Beats into the row, 0 to 2.
    fn beat(self) -> f32 {
        self.phase * 2.0
    }

    /// How far into the current beat, 0 to 1.
    fn within_beat(self) -> f32 {
        self.beat().fract()
    }

    /// 0 to 1 over two rows (four beats), for slower patterns.
    fn bar(self) -> f32 {
        (self.cycle.rem_euclid(2) as f32 + self.phase) / 2.0
    }
}

/// 1 on the beat, falling smoothly to 0 halfway to the next one.
fn on_beat(within_beat: f32) -> f32 {
    0.5 + 0.5 * (TAU * within_beat).cos()
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A rotation from angles in degrees: `pitch` leans forward (or nods down), `yaw` turns to the
/// model's left, `roll` tilts towards the model's right.
fn rot(pitch: f32, yaw: f32, roll: f32) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        yaw.to_radians(),
        pitch.to_radians(),
        roll.to_radians(),
    )
}

/// Poses an arm. The upper arm points `elevation` degrees up from hanging down (90 is out to the
/// side, 180 straight up) and `swing` degrees forward from the side. The elbow bends by `elbow`
/// degrees, moving the forearm towards `bend` (a direction in the model's frame; only its part
/// across the upper arm counts). Building the rotation from these two directions keeps the elbow
/// and the palm where they are expected, without hidden twist.
fn arm(pose: &mut Pose, side: Side, elevation: f32, swing: f32, bend: Vec3, elbow: f32) {
    let s = side.sign();
    let (upper, lower) = match side {
        Side::Left => (Bone::LeftUpperArm, Bone::LeftLowerArm),
        Side::Right => (Bone::RightUpperArm, Bone::RightLowerArm),
    };
    let (e, a) = (elevation.to_radians(), swing.to_radians());
    let direction = Vec3::new(s * e.sin() * a.cos(), -e.cos(), e.sin() * a.sin()).normalize();
    let across = (bend - direction * bend.dot(direction))
        .try_normalize()
        .or_else(|| (Vec3::Z - direction * direction.z).try_normalize())
        .unwrap_or(Vec3::Y);

    // In the T-pose the arm points along ±X and the elbow bends forward (+Z).
    let rest_direction = Vec3::X * s;
    let rest_across = Vec3::Z;
    let hinge = rest_direction.cross(rest_across);
    let rest = Mat3::from_cols(rest_direction, rest_across, hinge);
    let posed = Mat3::from_cols(direction, across, direction.cross(across));
    pose.set(upper, Quat::from_mat3(&(posed * rest.transpose())).normalize());
    pose.set(lower, Quat::from_axis_angle(hinge, elbow.to_radians()));
}

/// Bends a hand at the wrist: `lift` raises the back of the hand, `turn` swings it towards the
/// elbow's bending side.
fn hand(pose: &mut Pose, side: Side, lift: f32, turn: f32) {
    let s = side.sign();
    let bone = match side {
        Side::Left => Bone::LeftHand,
        Side::Right => Bone::RightHand,
    };
    let hinge = (Vec3::X * s).cross(Vec3::Z);
    pose.set(
        bone,
        Quat::from_rotation_z((s * lift).to_radians()) * Quat::from_axis_angle(hinge, turn.to_radians()),
    );
}

/// Curls the four fingers of a hand: 0 leaves them straight, 1 makes a fist.
fn curl(pose: &mut Pose, side: Side, amount: f32) {
    let s = side.sign();
    let fingers = match side {
        Side::Left => &LEFT_FINGERS,
        Side::Right => &RIGHT_FINGERS,
    };
    for (index, &bone) in fingers.iter().enumerate() {
        let angle = [55.0, 75.0, 55.0][index % 3] * amount;
        pose.set(bone, Quat::from_rotation_z((-s * angle).to_radians()));
    }
}

/// Raises a leg without planting the foot: `forward` swings the thigh forward, `out` to the
/// side, and `knee` bends the knee.
fn leg(pose: &mut Pose, side: Side, forward: f32, out: f32, knee: f32) {
    let s = side.sign();
    let (upper, lower) = match side {
        Side::Left => (Bone::LeftUpperLeg, Bone::LeftLowerLeg),
        Side::Right => (Bone::RightUpperLeg, Bone::RightLowerLeg),
    };
    pose.set(upper, rot(-forward, 0.0, -s * out));
    pose.set(lower, Quat::from_rotation_x(knee.to_radians()));
}

/// Plants both feet where they rest (turned by `turn` degrees about the hips for spins), with
/// the knees bending to make up for the hips' offset.
fn plant_feet(rig: &Rig, pose: &mut Pose, turn: f32, spread: f32) {
    let turn = Quat::from_rotation_y(turn.to_radians());
    let hips = rig.rest_position(Bone::Hips);
    for (side, bone) in [(Side::Left, Bone::LeftFoot), (Side::Right, Bone::RightFoot)] {
        let mut rest = rig.rest_position(bone);
        rest.x += side.sign() * spread;
        let around = Vec3::new(rest.x - hips.x, 0.0, rest.z - hips.z);
        let target = Vec3::new(hips.x, rest.y, hips.z) + turn * around;
        rig.place_foot(pose, side, target, turn);
    }
}

/// The pose and expression for a row at a moment in time.
pub fn pose(rig: &Rig, row: usize, timing: Timing) -> (Pose, Face) {
    let mut pose = Pose::default();
    let h = rig.hips_height();
    let face = match row {
        0 => waiting(rig, &mut pose, timing, h),
        1 => bounce(rig, &mut pose, timing, h),
        2 => sway(rig, &mut pose, timing, h),
        3 => raise_the_roof(rig, &mut pose, timing, h),
        4 => kick(rig, &mut pose, timing, h),
        5 => clap(rig, &mut pose, timing, h),
        6 => spin(rig, &mut pose, timing, h),
        7 => wave(rig, &mut pose, timing, h),
        _ => held(&mut pose, timing, h),
    };
    (pose, face)
}

/// Standing at ease, shifting weight slowly.
fn waiting(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let bar = t.bar();
    let sway = (TAU * bar).sin();
    let breath = (TAU * 2.0 * bar).sin();
    pose.hips_offset = Vec3::new(0.012 * h * sway, -0.012 * h, 0.0);
    pose.set(Bone::Hips, rot(0.0, 2.0 * sway, -2.0 * sway));
    pose.set(Bone::Spine, rot(1.5, 0.0, 1.5 * sway));
    pose.set(Bone::Chest, rot(1.0 + 1.0 * breath, 0.0, 0.0));
    pose.set(Bone::Head, rot(-2.0 + 1.5 * breath, 3.0 * (TAU * bar + 1.0).sin(), 3.0 * sway));
    for side in [Side::Left, Side::Right] {
        arm(pose, side, 13.0, 0.0, Vec3::Z, 10.0 + 3.0 * breath);
        hand(pose, side, 0.0, 5.0);
        curl(pose, side, 0.35);
    }
    plant_feet(rig, pose, 0.0, 0.0);
    Face {
        relaxed: 0.25,
        ..Face::default()
    }
}

/// Knees bounce down on every beat, fists pumping.
fn bounce(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let down = on_beat(t.within_beat());
    pose.hips_offset = Vec3::new(0.0, -0.03 * h - 0.05 * h * down, 0.01 * h * down);
    pose.set(Bone::Hips, rot(4.0 + 5.0 * down, 0.0, 0.0));
    pose.set(Bone::Spine, rot(2.0 * down, 0.0, 0.0));
    pose.set(Bone::Chest, rot(3.0 * down, 0.0, 0.0));
    pose.set(Bone::Head, rot(-6.0 + 12.0 * down, 0.0, 0.0));
    for side in [Side::Left, Side::Right] {
        arm(pose, side, 22.0 + 8.0 * down, 30.0, Vec3::new(0.0, 0.4, 1.0), 70.0 + 20.0 * down);
        hand(pose, side, 10.0, 0.0);
        curl(pose, side, 0.9);
    }
    plant_feet(rig, pose, 0.0, 0.02 * h);
    Face {
        relaxed: 0.6,
        aa: 0.15 * down,
        ..Face::default()
    }
}

/// Hips swaying from side to side, one side per beat.
fn sway(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let side = (PI * t.beat()).cos();
    let down = on_beat(t.within_beat());
    pose.hips_offset = Vec3::new(0.06 * h * side, -0.03 * h - 0.02 * h * down, 0.0);
    pose.set(Bone::Hips, rot(2.0, 6.0 * side, -7.0 * side));
    pose.set(Bone::Spine, rot(1.0, 0.0, 4.0 * side));
    pose.set(Bone::Chest, rot(1.0, -3.0 * side, 4.0 * side));
    pose.set(Bone::Head, rot(-2.0, -5.0 * side, 6.0 * side));
    let bend = Vec3::new(0.0, 0.4, 1.0);
    arm(pose, Side::Left, 30.0 + 16.0 * side, 30.0, bend, 35.0 + 15.0 * side);
    arm(pose, Side::Right, 30.0 - 16.0 * side, 30.0, bend, 35.0 - 15.0 * side);
    for side in [Side::Left, Side::Right] {
        curl(pose, side, 0.4);
    }
    plant_feet(rig, pose, 0.0, 0.035 * h);
    Face {
        relaxed: 0.7,
        ..Face::default()
    }
}

/// Palms up, pushing the ceiling on every beat.
fn raise_the_roof(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let push = on_beat(t.within_beat());
    pose.hips_offset = Vec3::new(0.0, -0.03 * h - 0.04 * h * push, 0.0);
    pose.set(Bone::Hips, rot(2.0 + 3.0 * push, 0.0, 0.0));
    pose.set(Bone::Chest, rot(-3.0, 0.0, 0.0));
    pose.set(Bone::Head, rot(-8.0 + 8.0 * push, 0.0, 0.0));
    for side in [Side::Left, Side::Right] {
        arm(pose, side, 100.0 + 12.0 * push, 15.0, Vec3::Y, 100.0 - 55.0 * push);
        hand(pose, side, 75.0, 0.0);
        curl(pose, side, 0.1);
    }
    plant_feet(rig, pose, 0.0, 0.03 * h);
    Face {
        relaxed: 0.5,
        happy: 0.15,
        aa: 0.4 * push,
        ..Face::default()
    }
}

/// A kick on every beat, alternating legs.
fn kick(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    // Each kick peaks on a beat, and the legs swap halfway between beats.
    let shifted = t.beat() + 0.5;
    let kick = (PI * shifted.fract()).sin().powi(2);
    let left_kicks = (t.cycle * 2 + shifted.floor() as i64).rem_euclid(2) == 0;
    let (kicking, standing) = if left_kicks {
        (Side::Left, Side::Right)
    } else {
        (Side::Right, Side::Left)
    };
    let k = kicking.sign();
    pose.hips_offset = Vec3::new(-k * 0.035 * h * kick, -0.04 * h - 0.03 * h * kick, -0.03 * h * kick);
    pose.set(Bone::Hips, rot(-8.0 * kick, 8.0 * k * kick, -5.0 * k * kick));
    pose.set(Bone::Spine, rot(-4.0 * kick, -4.0 * k * kick, -4.0 * k * kick));
    pose.set(Bone::Head, rot(6.0 * kick, -4.0 * k * kick, 0.0));
    arm(pose, kicking, 35.0, -30.0 * kick, Vec3::Z, 30.0);
    arm(pose, standing, 35.0 + 15.0 * kick, 40.0 + 40.0 * kick, Vec3::new(0.0, 0.3, 1.0), 45.0 + 30.0 * kick);
    for side in [Side::Left, Side::Right] {
        curl(pose, side, 0.7);
    }

    let foot = |side| match side {
        Side::Left => Bone::LeftFoot,
        Side::Right => Bone::RightFoot,
    };
    rig.place_foot(pose, standing, rig.rest_position(foot(standing)), Quat::IDENTITY);
    // Straighten the kicking leg up to 65 degrees, turned 35 degrees outwards so the kick shows
    // from the front.
    let (angle, outward) = ((65.0 * kick).to_radians(), 35f32.to_radians());
    let direction = Vec3::new(k * outward.sin() * angle.sin(), -angle.cos(), outward.cos() * angle.sin());
    let extended = rig.hip_position(pose, kicking) + direction * rig.leg_length(kicking) * 0.98;
    let target = rig.rest_position(foot(kicking)).lerp(extended, kick.sqrt());
    rig.place_foot(pose, kicking, target, rot(-(65.0 + 30.0) * kick, 35.0 * k * kick, 0.0));
    Face {
        relaxed: 0.5,
        happy: 0.2,
        ..Face::default()
    }
}

/// Clapping in front of the chest on every beat.
fn clap(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let together = on_beat(t.within_beat()).powi(3);
    let down = on_beat(t.within_beat());
    pose.hips_offset = Vec3::new(0.0, -0.03 * h - 0.03 * h * down, 0.0);
    pose.set(Bone::Hips, rot(3.0 * down, 0.0, 0.0));
    pose.set(Bone::Chest, rot(2.0, 0.0, 0.0));
    pose.set(Bone::Head, rot(-4.0 + 8.0 * down, 0.0, 0.0));
    for side in [Side::Left, Side::Right] {
        let inward = Vec3::new(-side.sign(), 0.5, 0.6);
        arm(pose, side, 45.0 + 5.0 * together, 55.0 + 15.0 * together, inward, 70.0 + 25.0 * together);
        hand(pose, side, 10.0, 0.0);
        curl(pose, side, 0.05);
    }
    plant_feet(rig, pose, 0.0, 0.03 * h);
    Face {
        relaxed: 0.6,
        aa: 0.2 * together,
        ..Face::default()
    }
}

/// A full turn every row, arms out.
fn spin(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let turn = 360.0 * smoothstep(0.1, 0.85, t.phase);
    let down = on_beat(t.within_beat());
    pose.hips_offset = Vec3::new(0.0, -0.02 * h - 0.03 * h * down, 0.0);
    pose.set(Bone::Hips, rot(0.0, turn, 0.0));
    pose.set(Bone::Head, rot(-4.0, 0.0, 0.0));
    for side in [Side::Left, Side::Right] {
        arm(pose, side, 70.0, 10.0, Vec3::new(0.0, 0.3, 1.0), 25.0);
        hand(pose, side, -10.0, 0.0);
        curl(pose, side, 0.2);
    }
    plant_feet(rig, pose, turn, 0.0);
    Face {
        relaxed: 0.5,
        happy: 0.2,
        ..Face::default()
    }
}

/// Waving one hand above the head, swaying along.
fn wave(rig: &Rig, pose: &mut Pose, t: Timing, h: f32) -> Face {
    let side = (TAU * t.phase).sin();
    let waving = (TAU * 2.0 * t.beat()).sin();
    pose.hips_offset = Vec3::new(0.03 * h * side, -0.025 * h, 0.0);
    pose.set(Bone::Hips, rot(0.0, 0.0, -3.0 * side));
    pose.set(Bone::Chest, rot(0.0, 0.0, 3.0 * side - 4.0));
    pose.set(Bone::Head, rot(-3.0, -6.0, 4.0 * side));
    arm(pose, Side::Right, 135.0, 15.0, Vec3::new(1.0, 0.0, 0.3), 35.0 + 25.0 * waving);
    hand(pose, Side::Right, 10.0, 0.0);
    curl(pose, Side::Right, 0.05);
    arm(pose, Side::Left, 14.0, 10.0, Vec3::Z, 15.0);
    curl(pose, Side::Left, 0.4);
    plant_feet(rig, pose, 0.0, 0.02 * h);
    Face {
        relaxed: 0.5,
        happy: 0.25,
        ..Face::default()
    }
}

/// Picked up: arms up, legs kicking in the air.
fn held(pose: &mut Pose, t: Timing, h: f32) -> Face {
    let flutter = (TAU * 4.0 * t.phase).sin();
    pose.hips_offset = Vec3::new(0.0, 0.05 * h, 0.0);
    pose.set(Bone::Spine, rot(-4.0, 0.0, 0.0));
    pose.set(Bone::Head, rot(-6.0, 0.0, 3.0 * flutter));
    for side in [Side::Left, Side::Right] {
        let s = side.sign();
        arm(pose, side, 150.0 + 12.0 * s * flutter, 15.0, Vec3::new(-s, 0.0, 0.5), 25.0);
        curl(pose, side, 0.2);
        leg(pose, side, 15.0 + 20.0 * s * flutter, 6.0, 35.0 - 15.0 * s * flutter);
    }
    Face {
        surprised: 0.8,
        ..Face::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_land_where_they_should() {
        let at = |phase| Timing { phase, cycle: 3 };
        assert_eq!(at(0.0).beat(), 0.0);
        assert!((on_beat(at(0.5).within_beat()) - 1.0).abs() < 1e-6);
        assert!(on_beat(at(0.25).within_beat()) < 1e-6);
        // Two rows make a bar of four beats.
        assert!((at(0.5).bar() - 0.75).abs() < 1e-6);
    }
}
