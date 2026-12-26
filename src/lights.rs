//! Stage spotlights in the colors of the chords heard.
//!
//! Four lamps hang above the stage. Left to right they show the last four chords in the order
//! they came, the newest on the right, just like the spectrogram: when a chord comes, every color
//! moves one lamp to the left. Their beams sweep over the stage with the beat and follow the
//! dancer's hands and feet, so they only now and then fall on the dancer; when the music stops
//! they come together on the dancer.
//!
//! Everything is placed on the stage in units of the dancer's height, with the dancer standing
//! at the origin: x to the viewer's right, y up, z toward the viewer.

use crate::vrm::performer::Marks;
use crate::vrm::render::{self, Spotlights, MAX_SPOTLIGHTS};
use glam::{Vec2, Vec3};
use nih_plug_egui::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape};
use serde::{Deserialize, Serialize};

pub const LAMPS: usize = MAX_SPOTLIGHTS;
/// Where the lamps hang, left to right.
const LAMP_X: [f32; LAMPS] = [-0.8, -0.27, 0.27, 0.8];
const LAMP_HEIGHT: f32 = 2.2;
const LAMP_FRONT: f32 = 0.4;
/// The beams' half-angles, in degrees: full strength within the first, none past the second.
const BEAM_INNER: f32 = 2.5;
const BEAM_OUTER: f32 = 5.5;
/// How long a new chord's color takes to come in, in seconds.
const ARRIVAL_SECONDS: f32 = 0.35;
/// Warm white, for lamps without a chord yet.
const NO_CHORD: [u8; 3] = [255, 240, 222];
const NO_CHORD_STRENGTH: f32 = 0.45;
/// How bright the lamps light the dancer and the podium, where 1 is the main light.
const INTENSITY: f32 = 1.8;
/// How bright the beams are in the air, in their middle.
const BEAM_GLOW: f32 = 0.48;
/// How much of its brightness a beam takes from what is behind it.
const BEAM_DIMS: f32 = 0.6;
/// Time constants, in seconds, of the beams following their aim and of the dance's energy.
const AIM_EASE: f32 = 0.12;
const ENERGY_EASE: f32 = 0.6;

/// A chord to light the stage with: its color and how long ago it came, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChordLight {
    pub color: [u8; 3],
    pub age: f32,
}

/// One lamp as it shines in a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lamp {
    pub position: Vec3,
    /// Where the middle of its beam meets the floor.
    pub aim: Vec3,
    /// sRGB, 0 to 1.
    pub color: [f32; 3],
    pub strength: f32,
}

impl Lamp {
    fn linear(&self) -> Vec3 {
        Vec3::from_array(self.color.map(|channel| channel.powf(2.2)))
    }

    /// The radius of the beam's light on the floor.
    fn spread(&self) -> f32 {
        (self.aim - self.position).length() * BEAM_OUTER.to_radians().tan()
    }
}

/// The spotlights in one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rig {
    pub lamps: [Lamp; LAMPS],
    /// The color for the podium's light strips: the newest chord's, linear.
    pub glow: Vec3,
}

/// Where the beams point, from frame to frame.
#[derive(Debug, Default)]
pub struct StageLights {
    aims: Option<[Vec2; LAMPS]>,
    energy: f32,
    dancing: f32,
    last_marks: Option<Marks>,
}

impl StageLights {
    /// The lamps for the chords heard (newest first) at `beat`, `dt` seconds after the last
    /// frame. `marks` are the dancer's hands and feet on the stage, for a 3D dancer; `reach` is
    /// how far from the middle the beams may land.
    pub fn update(&mut self, chords: &[ChordLight], beat: f64, dancing: bool, marks: Option<Marks>, reach: f32, dt: f32) -> Rig {
        let dt = dt.clamp(0.0, 0.25);
        let ease = |time_constant: f32| if dt > 0.0 { 1.0 - (-dt / time_constant).exp() } else { 0.0 };

        // How much the dancer moves: hands and feet, in dancer heights per second.
        let speed = match (marks, self.last_marks) {
            (Some(now), Some(before)) if dt > 0.0 => {
                let moved = |a: Vec3, b: Vec3| (a - b).length();
                (moved(now.hands[0], before.hands[0])
                    + moved(now.hands[1], before.hands[1])
                    + moved(now.feet[0], before.feet[0])
                    + moved(now.feet[1], before.feet[1]))
                    / dt
            }
            (None, _) if dancing => 2.0,
            _ => 0.0,
        };
        self.last_marks = marks;
        self.energy += ((speed / 4.0).min(1.0) - self.energy) * ease(ENERGY_EASE);
        self.dancing += (f32::from(u8::from(dancing)) - self.dancing) * ease(0.5);

        let sweep = reach * (0.3 + 0.55 * self.energy) * self.dancing;
        let mut targets = [Vec2::ZERO; LAMPS];
        for (lamp, target) in targets.iter_mut().enumerate() {
            let phase = (beat * std::f64::consts::FRAC_PI_4) as f32 + lamp as f32 * std::f32::consts::FRAC_PI_2;
            // A slow figure of eight over two bars, each lamp a quarter of the way along.
            let swing = Vec2::new(phase.sin(), 0.5 * (2.0 * phase + lamp as f32).sin()) * sweep;
            // Each lamp follows a hand or a foot: from the left, the dancer's right hand, right
            // foot, left foot and left hand (the dancer faces the viewer).
            let pull = marks.map_or(Vec2::ZERO, |marks| {
                let limb = [marks.hands[1], marks.feet[1], marks.feet[0], marks.hands[0]][lamp];
                let away = limb - marks.hips;
                Vec2::new(away.x, away.z - 0.5 * (limb.y - marks.hips.y + 0.3)) * 1.4 * self.dancing
            });
            let home = marks.map_or(Vec2::ZERO, |marks| Vec2::new(marks.hips.x, marks.hips.z));
            let spread = Vec2::new(LAMP_X[lamp] * 0.2, 0.05);
            *target = (home + spread + swing + pull).clamp_length_max(reach);
        }
        let aims = self.aims.get_or_insert(targets);
        for (aim, target) in aims.iter_mut().zip(targets) {
            *aim += (target - *aim) * ease(AIM_EASE);
        }

        let colors = lamp_colors(chords);
        let mut lamps = [Lamp {
            position: Vec3::ZERO,
            aim: Vec3::ZERO,
            color: [1.0; 3],
            strength: 0.0,
        }; LAMPS];
        for (index, lamp) in lamps.iter_mut().enumerate() {
            let (color, strength) = colors.lamps[index];
            *lamp = Lamp {
                position: Vec3::new(LAMP_X[index], LAMP_HEIGHT, LAMP_FRONT),
                aim: Vec3::new(aims[index].x, 0.0, aims[index].y),
                color,
                strength,
            };
        }
        Rig {
            lamps,
            glow: Vec3::from_array(colors.glow.map(|channel| channel.powf(2.2))),
        }
    }
}

struct LampColors {
    /// sRGB color and strength, left to right.
    lamps: [([f32; 3], f32); LAMPS],
    glow: [f32; 3],
}

/// The lamps' colors: the newest chord on the right lamp, the ones before to its left, each
/// fading from the color the lamp had before the newest chord came.
fn lamp_colors(chords: &[ChordLight]) -> LampColors {
    let arrival = chords.first().map_or(1.0, |newest| {
        let t = (newest.age / ARRIVAL_SECONDS).clamp(0.0, 1.0);
        1.0 - (1.0 - t) * (1.0 - t)
    });
    let color = |index: usize| chords.get(index).map_or(NO_CHORD, |chord| chord.color).map(|channel| f32::from(channel) / 255.0);
    let strength = |index: usize| if index < chords.len() { 1.0 } else { NO_CHORD_STRENGTH };
    let mix = |before: [f32; 3], after: [f32; 3]| {
        // In linear light, so a fade does not dip through dark.
        std::array::from_fn(|channel| {
            let (a, b) = (before[channel].powf(2.2), after[channel].powf(2.2));
            (a + (b - a) * arrival).powf(1.0 / 2.2)
        })
    };
    let lamps = std::array::from_fn(|lamp| {
        let chord = LAMPS - 1 - lamp;
        let mut level = strength(chord + 1) + (strength(chord) - strength(chord + 1)) * arrival;
        // The newest chord's lamp flashes as it comes.
        if chord == 0 && !chords.is_empty() {
            level *= 1.0 + 0.6 * (1.0 - arrival);
        }
        (mix(color(chord + 1), color(chord)), level)
    });
    LampColors {
        lamps,
        glow: mix(color(1), color(0)),
    }
}

impl Rig {
    /// The lamps as lights for the 3D renderer.
    pub fn spotlights(&self) -> Spotlights {
        let mut spotlights = Spotlights {
            count: LAMPS,
            cone: (BEAM_OUTER.to_radians().cos(), BEAM_INNER.to_radians().cos()),
            ..Spotlights::default()
        };
        for (index, lamp) in self.lamps.iter().enumerate() {
            spotlights.positions[index] = lamp.position;
            spotlights.directions[index] = (lamp.aim - lamp.position).normalize_or_zero();
            spotlights.colors[index] = lamp.linear() * lamp.strength * INTENSITY;
        }
        spotlights
    }

    /// Draws the beams in the air, over what is behind them. `body` is the box the
    /// stage's camera frames, on screen; the beams fade in from the top of `stage`. With `pools`,
    /// the light they cast on the floor too, for a stage without a podium.
    pub fn draw_beams(&self, painter: &Painter, body: Rect, stage: Rect, pools: bool) {
        let mut mesh = Mesh::default();
        for lamp in &self.lamps {
            add_beam(&mut mesh, lamp, body, stage, pools);
        }
        painter.with_clip_rect(stage).add(Shape::mesh(mesh));
    }

    /// The light falling on a flat dancer standing in the middle: the lamps whose beams land near
    /// its feet, as a color to add to its picture.
    pub fn light_on_dancer(&self) -> Color32 {
        let mut light = [0.0f32; 3];
        for lamp in &self.lamps {
            let distance = Vec2::new(lamp.aim.x, lamp.aim.z).length();
            let spread = lamp.spread();
            let near = 1.0 - smoothstep(spread * 0.4, spread * 1.4, distance);
            for (channel, value) in light.iter_mut().zip(lamp.color) {
                *channel += value * lamp.strength * near * 0.35;
            }
        }
        additive(light, 1.0)
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A color that adds light instead of covering: premultiplied with no alpha.
fn additive(color: [f32; 3], amount: f32) -> Color32 {
    let [r, g, b] = color.map(|channel| (channel * amount * 255.0).clamp(0.0, 255.0) as u8);
    Color32::from_rgba_premultiplied(r, g, b, 0)
}

/// A beam's color in the air. Light alone washes out toward white over a bright desktop, so the
/// beam also dims what is behind it a little.
fn beam_color(color: [f32; 3], level: f32) -> Color32 {
    let light = additive(color, level);
    Color32::from_rgba_premultiplied(light.r(), light.g(), light.b(), (level * BEAM_DIMS * 255.0) as u8)
}

/// Adds one lamp's beam: a soft-edged shaft from the lamp to its light on the floor.
fn add_beam(mesh: &mut Mesh, lamp: &Lamp, body: Rect, stage: Rect, pools: bool) {
    let Some(apex) = render::project(body, lamp.position) else {
        return;
    };
    let spread = lamp.spread();
    // The beam's outline: the light on the floor, seen from the camera, and its two edges as
    // seen from the lamp.
    let rim: Vec<Pos2> = (0..24)
        .filter_map(|step| {
            let angle = step as f32 / 24.0 * std::f32::consts::TAU;
            render::project(body, lamp.aim + Vec3::new(angle.cos(), 0.0, angle.sin()) * spread)
        })
        .collect();
    let Some(middle) = render::project(body, lamp.aim) else {
        return;
    };
    if rim.len() < 3 {
        return;
    }
    let axis = (middle - apex).normalized();
    let side = |point: &Pos2| axis.x * (point.y - apex.y) - axis.y * (point.x - apex.x);
    let left = *rim.iter().min_by(|a, b| side(a).total_cmp(&side(b))).expect("checked above");
    let right = *rim.iter().max_by(|a, b| side(a).total_cmp(&side(b))).expect("checked above");

    // Strongest along the middle, fading to nothing at the edges and a little toward the floor.
    // It also fades in from the top of the stage and out toward its sides: on the desktop
    // nothing shows where the window ends, so a beam must not be cut off there.
    const ROWS: usize = 16;
    const COLUMNS: usize = 9;
    let fade_in = stage.height() * 0.12;
    let fade_out = stage.width() * 0.12;
    let strength = BEAM_GLOW * lamp.strength;
    // The lamps hang far above the stage: start where the beam comes in.
    let enters = ((stage.top() - apex.y) / (middle.y - apex.y)).clamp(0.0, 0.95);
    let base = mesh.vertices.len() as u32;
    for row in 0..=ROWS {
        let t = enters + (1.0 - enters) * row as f32 / ROWS as f32;
        let along = |end: Pos2| apex + (end - apex) * t;
        let (left, middle, right) = (along(left), along(middle), along(right));
        // Out toward the floor too, so a beam that misses the podium ends softly in the air.
        let level = strength * (1.0 - 0.3 * t) * (1.0 - smoothstep(0.78, 1.0, t));
        for column in 0..COLUMNS {
            // From the left edge (-1) through the middle (0) to the right edge (1).
            let across = column as f32 / (COLUMNS - 1) as f32 * 2.0 - 1.0;
            let point = if across < 0.0 { middle + (left - middle) * -across } else { middle + (right - middle) * across };
            let profile = (0.5 * std::f32::consts::PI * across).cos().max(0.0);
            let inside = smoothstep(stage.top(), stage.top() + fade_in, point.y)
                * smoothstep(stage.left(), stage.left() + fade_out, point.x)
                * smoothstep(stage.right(), stage.right() - fade_out, point.x);
            mesh.colored_vertex(point, beam_color(lamp.color, level * profile * inside));
        }
        if row > 0 {
            let top = base + ((row - 1) * COLUMNS) as u32;
            let bottom = top + COLUMNS as u32;
            for column in 0..COLUMNS as u32 - 1 {
                mesh.add_triangle(top + column, top + column + 1, bottom + column);
                mesh.add_triangle(top + column + 1, bottom + column + 1, bottom + column);
            }
        }
    }

    if pools {
        let center = mesh.vertices.len() as u32;
        mesh.colored_vertex(middle, additive(lamp.color, 0.55 * lamp.strength));
        for (index, point) in rim.iter().enumerate() {
            mesh.colored_vertex(*point, additive(lamp.color, 0.0));
            let next = (index + 1) % rim.len();
            mesh.add_triangle(center, center + 1 + index as u32, center + 1 + next as u32);
        }
    }
}

/// A rectangle around the points, if there are any.
pub fn bounding(points: impl IntoIterator<Item = Pos2>) -> Option<Rect> {
    let mut points = points.into_iter();
    let first = points.next()?;
    Some(points.fold(Rect::from_min_max(first, first), |rect, point| rect.union(Rect::from_min_max(point, point))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nih_plug_egui::egui::pos2;

    fn chord(color: [u8; 3], age: f32) -> ChordLight {
        ChordLight { color, age }
    }

    const PINK: [u8; 3] = [255, 90, 170];
    const BROWN: [u8; 3] = [150, 90, 40];
    const RED: [u8; 3] = [230, 30, 30];
    const GREEN: [u8; 3] = [40, 220, 80];

    fn rgb(color: [f32; 3]) -> [u8; 3] {
        color.map(|channel| (channel * 255.0).round() as u8)
    }

    #[test]
    fn the_lamps_show_the_last_chords_in_the_order_they_came() {
        // Dm7, G7, C and Esus4, the last one long settled: pink, brown, red, green from the left.
        let chords = [chord(GREEN, 4.0), chord(RED, 6.0), chord(BROWN, 8.0), chord(PINK, 10.0), chord([0, 0, 255], 12.0)];
        let colors = lamp_colors(&chords);
        let shown: Vec<[u8; 3]> = colors.lamps.iter().map(|(color, _)| rgb(*color)).collect();
        assert_eq!(shown, [PINK, BROWN, RED, GREEN]);
        assert!(colors.lamps.iter().all(|&(_, strength)| strength == 1.0));
        assert_eq!(rgb(colors.glow), GREEN);

        // A chord just come: every lamp still shows the color it had, and the newest one flashes.
        let just = [chord([0, 0, 255], 0.0), chord(GREEN, 4.0), chord(RED, 6.0), chord(BROWN, 8.0), chord(PINK, 10.0)];
        let colors = lamp_colors(&just);
        let shown: Vec<[u8; 3]> = colors.lamps.iter().map(|(color, _)| rgb(*color)).collect();
        assert_eq!(shown, [PINK, BROWN, RED, GREEN]);
        assert!(colors.lamps[3].1 > 1.5);
        // Halfway in, each lamp is between its old and new color; then they settle, shifted left.
        let halfway = [chord([0, 0, 255], 0.1), chord(GREEN, 4.0), chord(RED, 6.0), chord(BROWN, 8.0), chord(PINK, 10.0)];
        let red_to_green = lamp_colors(&halfway).lamps[2].0;
        assert!(red_to_green[0] < RED[0] as f32 / 255.0 && red_to_green[1] > RED[1] as f32 / 255.0);
        let settled = [chord([0, 0, 255], 1.0), chord(GREEN, 4.0), chord(RED, 6.0), chord(BROWN, 8.0), chord(PINK, 10.0)];
        let shown: Vec<[u8; 3]> = lamp_colors(&settled).lamps.iter().map(|(color, _)| rgb(*color)).collect();
        assert_eq!(shown, [BROWN, RED, GREEN, [0, 0, 255]]);
    }

    #[test]
    fn lamps_without_a_chord_shine_a_dim_white() {
        let colors = lamp_colors(&[]);
        assert!(colors.lamps.iter().all(|&(color, strength)| rgb(color) == NO_CHORD && strength == NO_CHORD_STRENGTH));
        let colors = lamp_colors(&[chord(RED, 5.0)]);
        assert_eq!(rgb(colors.lamps[3].0), RED);
        assert_eq!(rgb(colors.lamps[0].0), NO_CHORD);
    }

    #[test]
    fn beams_sweep_while_dancing_and_meet_on_the_dancer_when_the_music_stops() {
        let mut lights = StageLights::default();
        let reach = 0.4;
        let mut spread_while_dancing: f32 = 0.0;
        for frame in 0..600 {
            let rig = lights.update(&[], frame as f64 / 30.0, true, None, reach, 1.0 / 60.0);
            for lamp in &rig.lamps {
                let landing = Vec2::new(lamp.aim.x, lamp.aim.z).length();
                assert!(landing <= reach + 1e-4);
                spread_while_dancing = spread_while_dancing.max(landing);
            }
        }
        assert!(spread_while_dancing > 0.25, "{spread_while_dancing}");

        let mut rig = None;
        for frame in 0..300 {
            rig = Some(lights.update(&[], 20.0 + frame as f64 / 30.0, false, None, reach, 1.0 / 60.0));
        }
        for lamp in rig.unwrap().lamps {
            assert!(Vec2::new(lamp.aim.x, lamp.aim.z).length() < 0.2, "{lamp:?}");
        }
    }

    #[test]
    fn beams_follow_the_dancers_hands() {
        let marks = |right_hand_x: f32| Marks {
            hips: Vec3::new(0.0, 0.5, 0.0),
            head: Vec3::new(0.0, 0.95, 0.0),
            hands: [Vec3::new(0.25, 0.5, 0.0), Vec3::new(right_hand_x, 0.5, 0.0)],
            feet: [Vec3::new(0.1, 0.0, 0.0), Vec3::new(-0.1, 0.0, 0.0)],
        };
        let aim = |right_hand_x: f32| {
            let mut lights = StageLights::default();
            let mut rig = None;
            for _ in 0..120 {
                rig = Some(lights.update(&[], 0.0, true, Some(marks(right_hand_x)), 1.0, 1.0 / 60.0));
            }
            rig.unwrap().lamps[0].aim.x
        };
        // The leftmost lamp follows the dancer's right hand out to the side.
        assert!(aim(-0.4) < aim(-0.1) - 0.3);
    }

    #[test]
    fn beams_come_from_above_and_light_falls_where_they_land() {
        let body = Rect::from_min_max(pos2(100.0, 100.0), pos2(260.0, 300.0));
        let stage = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 400.0));
        let mut lights = StageLights::default();
        let rig = lights.update(&[chord(RED, 5.0)], 0.0, false, None, 0.4, 0.0);
        for lamp in &rig.lamps {
            let source = render::project(body, lamp.position).unwrap();
            let landing = render::project(body, lamp.aim).unwrap();
            assert!(source.y < stage.top() && landing.y > body.center().y, "{source:?} {landing:?}");
        }
        let mut mesh = Mesh::default();
        add_beam(&mut mesh, &rig.lamps[3], body, stage, true);
        assert!(!mesh.vertices.is_empty());
        // What is behind it shows through, even where two beams cross.
        assert!(mesh.vertices.iter().all(|vertex| vertex.color.a() < 80));
        // Nothing is cut off where the stage ends.
        let mut wide = Mesh::default();
        for lamp in &rig.lamps {
            add_beam(&mut wide, lamp, body, body, false);
        }
        assert!(wide.vertices.iter().any(|vertex| !body.contains(vertex.pos)));
        assert!(wide
            .vertices
            .iter()
            .filter(|vertex| !body.contains(vertex.pos))
            .all(|vertex| vertex.color == Color32::TRANSPARENT));
        // Its light lands around the dancer's feet, at the bottom of the box.
        let feet = render::project(body, Vec3::ZERO).unwrap();
        let pool = mesh.vertices[mesh.vertices.len() - 25].pos;
        assert!((pool.y - feet.y).abs() < 20.0 && (pool.x - feet.x).abs() < 40.0, "{pool:?} {feet:?}");

        // A beam on the dancer lights a flat dancer in its color.
        let light = rig.light_on_dancer();
        assert!(light.r() > light.g() && light.a() == 0);
        let spotlights = rig.spotlights();
        assert_eq!(spotlights.count, LAMPS);
        assert!(spotlights.cone.0 < spotlights.cone.1);
        assert!(spotlights.directions.iter().all(|direction| direction.y < -0.5));
    }
}
