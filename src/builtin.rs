//! "Doodle", an original stick-figure dancer drawn in code. It ships with the plugin so there is
//! always something to show without any downloaded artwork. It is rendered into an ordinary
//! sprite sheet, so it goes through exactly the same path as the sheets loaded from disk.

use crate::sheet::FRAMES_PER_ROW;
use image::{Rgba, RgbaImage};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::ops::{Add, Mul, Sub};

pub const NAME: &str = "Doodle (built-in)";
/// Same conventions as Fruity Dance: the first row doubles as the waiting animation and the last
/// one is played while the dancer is held.
pub const ROW_NAMES: [&str; 6] = ["Waiting", "Bounce", "Sway", "Raise the roof", "Kick", "Held"];

const CELL_WIDTH: u32 = 128;
const CELL_HEIGHT: u32 = 160;

const GROUND: f32 = 150.0;
const HIP: V = V(64.0, 96.0);
const TORSO: f32 = 36.0;
const HEAD_RADIUS: f32 = 14.0;
const UPPER_ARM: f32 = 21.0;
const FOREARM: f32 = 20.0;
/// Length of both the thigh and the shin.
const LEG: f32 = 27.0;
const LIMB_RADIUS: f32 = 4.5;
const TORSO_RADIUS: f32 = 7.0;
/// How far the shoulders and hip joints sit from the spine.
const SHOULDER_WIDTH: f32 = 5.0;
const HIP_WIDTH: f32 = 3.5;
const OUTLINE: f32 = 2.5;

const INK: [f32; 3] = [0.14, 0.12, 0.19];
const BODY: [f32; 3] = [1.0, 0.77, 0.25];
/// Limbs on the far side are a bit darker, for depth.
const FAR_BODY: [f32; 3] = [0.86, 0.62, 0.16];

/// Renders the whole sheet: 8 frames per row, one row per entry in [`ROW_NAMES`].
pub fn sheet() -> (RgbaImage, Vec<String>) {
    let mut image = RgbaImage::new(
        CELL_WIDTH * FRAMES_PER_ROW as u32,
        CELL_HEIGHT * ROW_NAMES.len() as u32,
    );
    for row in 0..ROW_NAMES.len() {
        for frame in 0..FRAMES_PER_ROW {
            let phase = frame as f32 / FRAMES_PER_ROW as f32;
            draw_cell(
                &mut image,
                frame as u32 * CELL_WIDTH,
                row as u32 * CELL_HEIGHT,
                &pose(row, phase),
            );
        }
    }

    (image, ROW_NAMES.iter().map(|&name| name.to_owned()).collect())
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct V(f32, f32);

impl Add for V {
    type Output = V;
    fn add(self, other: V) -> V {
        V(self.0 + other.0, self.1 + other.1)
    }
}

impl Sub for V {
    type Output = V;
    fn sub(self, other: V) -> V {
        V(self.0 - other.0, self.1 - other.1)
    }
}

impl Mul<f32> for V {
    type Output = V;
    fn mul(self, factor: f32) -> V {
        V(self.0 * factor, self.1 * factor)
    }
}

impl V {
    fn dot(self, other: V) -> f32 {
        self.0 * other.0 + self.1 * other.1
    }

    fn length(self) -> f32 {
        self.dot(self).sqrt()
    }
}

/// A direction for limbs: 0 points down, a quarter turn points right (+x), half a turn points up.
fn hanging(angle: f32) -> V {
    V(angle.sin(), angle.cos())
}

/// A direction for the spine: 0 points up, positive angles lean right.
fn upright(angle: f32) -> V {
    V(angle.sin(), -angle.cos())
}

/// A pose. "Near" limbs are on the right of the image and drawn in front of the body, "far" limbs
/// on the left and drawn behind it.
struct Pose {
    hip: V,
    torso: f32,
    /// Head tilt relative to the torso.
    head: f32,
    /// Upper arm and forearm angles, see [`hanging`].
    far_arm: [f32; 2],
    near_arm: [f32; 2],
    /// Where the feet should go. Knees bend to reach them.
    far_foot: V,
    near_foot: V,
    surprised: bool,
}

/// `phase` runs from 0 to 1 over one row, which is two beats at normal speed.
fn pose(row: usize, phase: f32) -> Pose {
    let beat_phase = (phase * 2.0).fract();
    // 1 on each beat, 0 halfway between beats.
    let on_beat = 0.5 + 0.5 * (TAU * beat_phase).cos();
    // One full swing to the right and back to the left per row.
    let swing = (TAU * phase).sin();
    let stance = |spread: f32| (V(HIP.0 - spread, GROUND), V(HIP.0 + spread, GROUND));

    match row {
        // Waiting: breathing, nodding and tapping a foot on the off-beat.
        0 => {
            let tap = (TAU * beat_phase).sin().max(0.0);
            let (far_foot, near_foot) = stance(9.0);
            Pose {
                hip: HIP + V(0.0, 1.5 * on_beat),
                torso: 0.03 * swing,
                head: 0.1 * swing,
                far_arm: [-0.4, -0.2],
                near_arm: [0.4, 0.2],
                far_foot,
                near_foot: near_foot + V(3.0 * tap, -6.0 * tap),
                surprised: false,
            }
        }
        // Bounce: knees bend on every beat while the fists pump.
        1 => {
            let (far_foot, near_foot) = stance(11.0);
            Pose {
                hip: HIP + V(0.0, 8.0 * on_beat),
                torso: 0.0,
                head: 0.08 * swing,
                far_arm: [-(0.55 + 0.3 * on_beat), -(2.4 - 0.6 * on_beat)],
                near_arm: [0.55 + 0.3 * on_beat, 2.4 - 0.6 * on_beat],
                far_foot,
                near_foot,
                surprised: false,
            }
        }
        // Sway: hips swing from side to side with both arms up.
        2 => {
            let (far_foot, near_foot) = stance(13.0);
            Pose {
                hip: HIP + V(9.0 * swing, 3.0 * on_beat),
                torso: -0.14 * swing,
                head: -0.08 * swing,
                far_arm: [-2.45 + 0.2 * swing, -2.7 + 0.3 * swing],
                near_arm: [2.45 + 0.2 * swing, 2.7 + 0.3 * swing],
                far_foot,
                near_foot,
                surprised: false,
            }
        }
        // Raise the roof: both hands push up on every beat.
        3 => {
            let (far_foot, near_foot) = stance(12.0);
            Pose {
                hip: HIP + V(0.0, 5.0 * on_beat),
                torso: 0.0,
                head: 0.06 * swing,
                // Elbows out with the hands by the head between beats, a wide V on the beat.
                far_arm: [-(1.9 + 0.65 * on_beat), -(3.05 - 0.3 * on_beat)],
                near_arm: [1.9 + 0.65 * on_beat, 3.05 - 0.3 * on_beat],
                far_foot,
                near_foot,
                surprised: false,
            }
        }
        // Kick: the near leg kicks on the first beat, the far leg on the second.
        4 => {
            let kick = on_beat * on_beat;
            // The leg of the closest beat, so each kick winds up with the right leg.
            let side = if (phase * 2.0).round() as i32 % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            let (mut far_foot, mut near_foot) = stance(10.0);
            let lift = V(30.0 * kick * side, -34.0 * kick);
            if side > 0.0 {
                near_foot = near_foot + lift;
            } else {
                far_foot = far_foot + lift;
            }

            Pose {
                hip: HIP + V(-4.0 * kick * side, -2.0 * kick),
                torso: -0.12 * kick * side,
                head: 0.0,
                far_arm: [-1.2 - 0.2 * kick * side, -1.6],
                near_arm: [1.2 - 0.2 * kick * side, 1.6],
                far_foot,
                near_foot,
                surprised: false,
            }
        }
        // Held: dangling from the mouse pointer with flailing legs.
        _ => {
            let flail = (TAU * 2.0 * phase).sin();
            let flail_late = (TAU * 2.0 * phase + FRAC_PI_2).sin();
            let hip = HIP + V(4.0 * swing, 2.0);
            Pose {
                hip,
                torso: 0.12 * swing,
                head: -0.1 * swing,
                far_arm: [-2.5 + 0.2 * flail, -2.75 + 0.3 * flail],
                near_arm: [2.5 + 0.2 * flail_late, 2.75 - 0.3 * flail_late],
                far_foot: hip + V(-8.0 + 10.0 * flail, 50.0),
                near_foot: hip + V(8.0 + 10.0 * flail_late, 48.0),
                surprised: true,
            }
        }
    }
}

/// Places the knee so a two-bone leg reaches `target` (or gets as close as it can). `bend` picks
/// the side the knee points to: positive is image left.
fn knee_for(hip: V, target: V, bend: f32) -> (V, V) {
    let delta = target - hip;
    let distance = delta.length();
    let direction = if distance > 1e-4 {
        delta * (1.0 / distance)
    } else {
        V(0.0, 1.0)
    };
    let reach = distance.clamp(1.0, 2.0 * LEG - 0.01);
    let half = reach / 2.0;
    let offset = (LEG * LEG - half * half).max(0.0).sqrt();
    let across = V(-direction.1, direction.0) * bend;

    let knee = hip + direction * half + across * offset;
    let foot = hip + direction * reach;
    (knee, foot)
}

/// A line segment with round ends. A circle when both ends are the same point.
struct Capsule {
    a: V,
    b: V,
    radius: f32,
}

impl Capsule {
    fn new(a: V, b: V, radius: f32) -> Self {
        Self { a, b, radius }
    }

    fn circle(center: V, radius: f32) -> Self {
        Self::new(center, center, radius)
    }

    /// Signed distance from `point` to the capsule's edge, negative inside.
    fn distance(&self, point: V) -> f32 {
        let ab = self.b - self.a;
        let ap = point - self.a;
        let length_squared = ab.dot(ab);
        let t = if length_squared > 0.0 {
            (ap.dot(ab) / length_squared).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (ap - ab * t).length() - self.radius
    }
}

/// Shapes that merge into one outlined silhouette, plus ink marks (the face) drawn inside it.
struct Layer {
    fill: [f32; 3],
    shapes: Vec<Capsule>,
    marks: Vec<Capsule>,
}

fn layers(pose: &Pose) -> [Layer; 3] {
    let spine = upright(pose.torso);
    // Points from the spine towards the right of the image.
    let across = V(pose.torso.cos(), pose.torso.sin());
    let neck = pose.hip + spine * TORSO;
    let shoulders = pose.hip + spine * (TORSO - 5.0);
    let head_angle = pose.torso + pose.head;
    let head_up = upright(head_angle);
    let head_right = V(head_angle.cos(), head_angle.sin());
    let head = neck + head_up * (HEAD_RADIUS + 2.0);

    // `side` is -1 for the far limbs (image left) and 1 for the near ones.
    let arm = |angles: [f32; 2], side: f32| {
        let shoulder = shoulders + across * (SHOULDER_WIDTH * side);
        let elbow = shoulder + hanging(angles[0]) * UPPER_ARM;
        let hand = elbow + hanging(angles[1]) * FOREARM;
        [
            Capsule::new(shoulder, elbow, LIMB_RADIUS),
            Capsule::new(elbow, hand, LIMB_RADIUS),
        ]
    };
    let leg = |target: V, side: f32| {
        let hip = pose.hip + across * (HIP_WIDTH * side);
        // Knees bend outwards, away from the other leg.
        let (knee, foot) = knee_for(hip, target, -side);
        [
            Capsule::new(hip, knee, LIMB_RADIUS),
            Capsule::new(knee, foot, LIMB_RADIUS),
        ]
    };
    let face_point = |across: f32, up: f32| head + head_right * across + head_up * up;

    let mut marks = vec![
        Capsule::circle(face_point(-5.0, 2.0), 1.8),
        Capsule::circle(face_point(5.0, 2.0), 1.8),
    ];
    if pose.surprised {
        marks.push(Capsule::circle(face_point(0.0, -6.0), 2.4));
    } else {
        marks.push(Capsule::new(face_point(-4.0, -4.5), face_point(0.0, -6.5), 1.0));
        marks.push(Capsule::new(face_point(0.0, -6.5), face_point(4.0, -4.5), 1.0));
    }

    let mut far = Vec::from(arm(pose.far_arm, -1.0));
    far.extend(leg(pose.far_foot, -1.0));

    let mut body = vec![
        Capsule::new(pose.hip, neck, TORSO_RADIUS),
        Capsule::circle(head, HEAD_RADIUS),
    ];
    body.extend(leg(pose.near_foot, 1.0));

    [
        Layer {
            fill: FAR_BODY,
            shapes: far,
            marks: Vec::new(),
        },
        Layer {
            fill: BODY,
            shapes: body,
            marks,
        },
        Layer {
            fill: BODY,
            shapes: Vec::from(arm(pose.near_arm, 1.0)),
            marks: Vec::new(),
        },
    ]
}

fn draw_cell(image: &mut RgbaImage, left: u32, top: u32, pose: &Pose) {
    let margin = OUTLINE + 1.0;
    for layer in layers(pose) {
        // Only visit the pixels near this layer's shapes, and never outside this cell.
        let (mut min, mut max) = (V(f32::MAX, f32::MAX), V(f32::MIN, f32::MIN));
        for shape in &layer.shapes {
            let pad = shape.radius + margin;
            min = V(min.0.min(shape.a.0.min(shape.b.0) - pad), min.1.min(shape.a.1.min(shape.b.1) - pad));
            max = V(max.0.max(shape.a.0.max(shape.b.0) + pad), max.1.max(shape.a.1.max(shape.b.1) + pad));
        }
        let x_range = (min.0.max(0.0) as u32)..(max.0.min(CELL_WIDTH as f32).max(0.0) as u32);
        let y_range = (min.1.max(0.0) as u32)..(max.1.min(CELL_HEIGHT as f32).max(0.0) as u32);

        for y in y_range {
            for x in x_range.clone() {
                let point = V(x as f32 + 0.5, y as f32 + 0.5);
                let distance = nearest(&layer.shapes, point);
                let alpha = (OUTLINE + 0.5 - distance).clamp(0.0, 1.0);
                if alpha <= 0.0 {
                    continue;
                }

                let inside = (0.5 - distance).clamp(0.0, 1.0);
                let mut color = mix(INK, layer.fill, inside);
                if !layer.marks.is_empty() {
                    let mark = (0.5 - nearest(&layer.marks, point)).clamp(0.0, 1.0) * inside;
                    color = mix(color, INK, mark);
                }

                blend_over(image.get_pixel_mut(left + x, top + y), color, alpha);
            }
        }
    }
}

fn nearest(shapes: &[Capsule], point: V) -> f32 {
    shapes
        .iter()
        .map(|shape| shape.distance(point))
        .fold(f32::INFINITY, f32::min)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|channel| a[channel] + (b[channel] - a[channel]) * t)
}

/// Porter-Duff "over" for an unpremultiplied source color onto an unpremultiplied pixel.
fn blend_over(pixel: &mut Rgba<u8>, color: [f32; 3], alpha: f32) {
    let below = f32::from(pixel[3]) / 255.0;
    let out_alpha = alpha + below * (1.0 - alpha);
    if out_alpha <= 0.0 {
        return;
    }

    for channel in 0..3 {
        let dst = f32::from(pixel[channel]) / 255.0;
        let value = (color[channel] * alpha + dst * below * (1.0 - alpha)) / out_alpha;
        pixel[channel] = (value * 255.0).round() as u8;
    }
    pixel[3] = (out_alpha * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn knees_keep_planted_feet_on_the_ground() {
        let (knee, foot) = knee_for(HIP + V(0.0, 8.0), V(HIP.0 + 11.0, GROUND), -1.0);
        assert!((foot - V(HIP.0 + 11.0, GROUND)).length() < 1e-3);
        assert!(knee.0 > HIP.0, "the near knee bends to the right");
        assert!(((knee - (HIP + V(0.0, 8.0))).length() - LEG).abs() < 1e-3);
    }

    #[test]
    fn unreachable_feet_stretch_the_leg_straight() {
        let (_, foot) = knee_for(HIP, V(HIP.0, GROUND + 100.0), 1.0);
        assert!(((foot - HIP).length() - 2.0 * LEG).abs() < 0.02);
    }

    /// Writes the sheet to `target/doodle.png` for a look at every frame:
    /// `cargo test export_doodle -- --ignored`
    #[test]
    #[ignore]
    fn export_doodle() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/doodle.png");
        sheet().0.save(&path).unwrap();
        eprintln!("Saved {}", path.display());
    }

    #[test]
    fn every_frame_has_a_visible_dancer_inside_its_cell() {
        let (image, names) = sheet();
        assert_eq!(names.len(), ROW_NAMES.len());

        for row in 0..ROW_NAMES.len() as u32 {
            for frame in 0..FRAMES_PER_ROW as u32 {
                let (left, top) = (frame * CELL_WIDTH, row * CELL_HEIGHT);
                let opaque = (0..CELL_HEIGHT)
                    .flat_map(|y| (0..CELL_WIDTH).map(move |x| (x, y)))
                    .filter(|&(x, y)| image.get_pixel(left + x, top + y)[3] > 128)
                    .count();
                assert!(opaque > 1500, "row {row} frame {frame} only has {opaque} pixels");

                // Nothing touches the cell border, so nothing bleeds into a neighbouring frame.
                for x in 0..CELL_WIDTH {
                    assert_eq!(image.get_pixel(left + x, top)[3], 0, "row {row} frame {frame}");
                }
                for y in 0..CELL_HEIGHT {
                    assert_eq!(image.get_pixel(left, top + y)[3], 0, "row {row} frame {frame}");
                    let right = left + CELL_WIDTH - 1;
                    assert_eq!(image.get_pixel(right, top + y)[3], 0, "row {row} frame {frame}");
                }
            }
        }
    }
}
