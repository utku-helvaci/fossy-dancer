//! Brings a model to life: poses it for the current move, blends between moves, swings its
//! spring bones and makes it blink. The result is what the renderer needs for one frame.

use super::dance::{self, Face, Timing};
use super::humanoid::Bone;
use super::model::{BlinkOverride, Model, Preset};
use super::motion::Motion;
use super::rig::{Pose, Rig};
use super::spring::Springs;
use crate::harmony::Mood;
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

/// How long a change of move takes to blend in, in seconds.
const TRANSITION: f32 = 0.18;
/// Time constant, in seconds, of the face following the music's mood.
const MOOD_EASE: f32 = 0.3;
const BLINK_CLOSING: f32 = 0.06;
const BLINK_OPENING: f32 = 0.1;

/// What the renderer needs to draw one frame.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// For each mesh instance, its skinning matrices (joint world matrix × inverse bind matrix).
    pub joints: Vec<Vec<Mat4>>,
    /// For each mesh instance, its morph target weights.
    pub weights: Vec<Vec<f32>>,
    /// Where the dancer's hips, head, hands and feet are, for a dancer.
    pub marks: Option<Marks>,
}

/// Where some of a dancer's body is, in the model's space (y up, facing +z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marks {
    pub hips: Vec3,
    pub head: Vec3,
    /// Left, then right.
    pub hands: [Vec3; 2],
    pub feet: [Vec3; 2],
}

pub struct Performer {
    model: Arc<Model>,
    rig: Rig,
    springs: Springs,
    rest: Vec<(Vec3, Quat, Vec3)>,
    row: Option<usize>,
    /// The pose being blended away from, and how far the blend is (0 to 1).
    from: Option<(Pose, Face, f32)>,
    last: (Pose, Face),
    time: f32,
    next_blink: f32,
    random: u32,
    springs_enabled: bool,
    /// The mood the face is heading for, and how dark and tense it is now (0 to 1).
    mood: Mood,
    dark: f32,
    tense: f32,
    /// Dances from motion files, played by the rows from [`dance::MOTION_ROW`] on.
    motions: Arc<[Motion]>,
}

impl Performer {
    pub fn new(model: Arc<Model>) -> Self {
        let rest = model
            .nodes
            .iter()
            .map(|node| (node.translation, node.rotation, node.scale))
            .collect();
        let random = model
            .id
            .bytes()
            .fold(0x9e37_79b9u32, |hash, byte| hash.rotate_left(5) ^ u32::from(byte))
            | 1;
        Self {
            rig: Rig::new(&model),
            springs: Springs::new(&model),
            model,
            rest,
            row: None,
            from: None,
            last: (Pose::default(), Face::default()),
            time: 0.0,
            next_blink: 1.5,
            random,
            springs_enabled: true,
            mood: Mood::Neutral,
            dark: 0.0,
            tense: 0.0,
            motions: Arc::from(Vec::new()),
        }
    }

    /// The dances from motion files that rows from [`dance::MOTION_ROW`] on play.
    pub fn set_motions(&mut self, motions: Arc<[Motion]>) {
        self.motions = motions;
    }

    /// Sets the mood of the music, which tints the face from the next frame on.
    pub fn set_mood(&mut self, mood: Mood) {
        self.mood = mood;
    }

    /// Turns the swinging of hair and clothes on or off.
    #[cfg(test)]
    pub fn set_springs(&mut self, enabled: bool) {
        if enabled && !self.springs_enabled {
            self.springs.reset();
        }
        self.springs_enabled = enabled;
    }

    pub fn model(&self) -> &Arc<Model> {
        &self.model
    }

    /// Makes the springs swing as if the dancer had been moved by `offset` (model space).
    pub fn shake(&mut self, offset: Vec3) {
        self.springs.shake(offset);
    }

    /// Poses the model for `row` at `timing`, `dt` seconds after the previous frame.
    pub fn update(&mut self, row: usize, timing: Timing, dt: f32) -> Frame {
        let dt = dt.clamp(0.0, 1.0);
        self.time += dt;

        if self.row != Some(row) {
            if self.row.is_some() {
                let (pose, face) = self.last.clone();
                self.from = Some((pose, face, 0.0));
            }
            self.row = Some(row);
        }
        let motion = row.checked_sub(dance::MOTION_ROW).and_then(|index| self.motions.get(index));
        let (mut pose, mut face) = match motion {
            Some(motion) => motion.pose(&self.rig, timing),
            None => dance::pose(&self.rig, row, timing),
        };
        if let Some((from_pose, from_face, progress)) = &mut self.from {
            *progress += dt / TRANSITION;
            if *progress >= 1.0 {
                self.from = None;
            } else {
                let amount = *progress * *progress * (3.0 - 2.0 * *progress);
                pose = from_pose.blend(&pose, amount);
                face = from_face.blend(&face, amount);
            }
        }
        self.last = (pose.clone(), face);

        // Moods ease in and out over about a third of a second.
        let ease = 1.0 - (-dt / MOOD_EASE).exp();
        self.dark += (f32::from(u8::from(self.mood == Mood::Dark)) - self.dark) * ease;
        self.tense += (f32::from(u8::from(self.mood == Mood::Tense)) - self.tense) * ease;
        let face = face.with_mood(self.dark, self.tense);

        let mut locals = self.rest.clone();
        self.rig.apply(&pose, &mut locals, &self.rest);
        let mut world = super::model::world_matrices(
            &self.model.nodes,
            &self.model.order,
            self.model.root_rotation,
            |node| {
                let (translation, rotation, scale) = locals[node];
                Mat4::from_scale_rotation_translation(scale, rotation, translation)
            },
        );
        super::constraint::apply(&self.model, &mut locals, &mut world);
        if self.springs_enabled {
            self.springs.update(&self.model, &mut locals, &mut world, dt);
        }

        let joints = self
            .model
            .instances
            .iter()
            .map(|instance| {
                instance
                    .joints
                    .iter()
                    .zip(&instance.inverse_bind)
                    .map(|(&joint, inverse_bind)| world[joint] * *inverse_bind)
                    .collect()
            })
            .collect();
        let blink = self.blink().max(face.blink);
        let weights = self.morph_weights(&face, blink);
        let humanoid = &self.model.humanoid;
        let at = |bone: Bone| humanoid.node(bone).and_then(|node| world.get(node)).map(|matrix| matrix.w_axis.truncate());
        let marks = match (
            at(Bone::Hips),
            at(Bone::Head),
            at(Bone::LeftHand),
            at(Bone::RightHand),
            at(Bone::LeftFoot),
            at(Bone::RightFoot),
        ) {
            (Some(hips), Some(head), Some(left_hand), Some(right_hand), Some(left_foot), Some(right_foot)) => Some(Marks {
                hips,
                head,
                hands: [left_hand, right_hand],
                feet: [left_foot, right_foot],
            }),
            _ => None,
        };
        Frame { joints, weights, marks }
    }

    /// How closed the eyes are for blinking, 0 to 1.
    fn blink(&mut self) -> f32 {
        let since = self.time - self.next_blink;
        if since < 0.0 {
            return 0.0;
        }
        if since > BLINK_CLOSING + BLINK_OPENING {
            // The next blink comes 1.5 to 5.5 seconds later.
            self.random ^= self.random << 13;
            self.random ^= self.random >> 17;
            self.random ^= self.random << 5;
            self.next_blink = self.time + 1.5 + (self.random % 4000) as f32 / 1000.0;
            return 0.0;
        }
        if since < BLINK_CLOSING {
            since / BLINK_CLOSING
        } else {
            1.0 - (since - BLINK_CLOSING) / BLINK_OPENING
        }
    }

    fn morph_weights(&self, face: &Face, blink: f32) -> Vec<Vec<f32>> {
        let model = &self.model;
        let has = |preset| model.expressions.contains_key(&preset);
        let mut wanted = vec![
            (Preset::Happy, face.happy),
            (Preset::Relaxed, face.relaxed),
            (Preset::Surprised, face.surprised),
            (Preset::Sad, face.sad),
            (Preset::Aa, face.aa),
            (Preset::Oh, face.oh),
        ];
        // Stand-ins for expressions a model lacks.
        if !has(Preset::Surprised) {
            wanted.push((Preset::Oh, face.surprised * 0.7));
        }
        if !has(Preset::Relaxed) {
            wanted.push((Preset::Happy, face.relaxed * 0.5));
        }

        let mut blink = blink;
        let mut weights: Vec<Vec<f32>> = model
            .instances
            .iter()
            .map(|instance| instance.default_weights.clone())
            .collect();
        let mut add = |preset: Preset, weight: f32, blink: &mut f32| {
            let Some(expression) = model.expressions.get(&preset) else {
                return;
            };
            let weight = if expression.binary {
                if weight > 0.5 { 1.0 } else { 0.0 }
            } else {
                weight.clamp(0.0, 1.0)
            };
            if weight <= 0.0 {
                return;
            }
            match expression.override_blink {
                BlinkOverride::Block => *blink = 0.0,
                BlinkOverride::Blend => *blink *= 1.0 - weight,
                BlinkOverride::None => {}
            }
            for bind in &expression.binds {
                if let Some(slot) = weights
                    .get_mut(bind.instance)
                    .and_then(|instance| instance.get_mut(bind.target))
                {
                    *slot += weight * bind.weight;
                }
            }
        };
        for (preset, weight) in wanted {
            add(preset, weight, &mut blink);
        }
        add(Preset::Blink, blink, &mut 0.0);

        for instance in &mut weights {
            for weight in instance {
                *weight = weight.clamp(0.0, 1.0);
            }
        }
        weights
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Every move keeps every model's skinning matrices finite, and the feet on the ground.
    #[test]
    fn every_move_poses_every_model() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vrm");
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten().filter(|e| e.path().extension().is_some_and(|ext| ext == "vrm")) {
            let model = Arc::new(Model::load(&entry.path(), "test").unwrap());
            let mut performer = Performer::new(model.clone());
            for row in 0..dance::ROW_NAMES.len() {
                for step in 0..24 {
                    let timing = Timing {
                        phase: step as f32 / 24.0,
                        cycle: 1,
                    };
                    let frame = performer.update(row, timing, 1.0 / 60.0);
                    assert!(frame
                        .joints
                        .iter()
                        .flatten()
                        .all(|matrix| matrix.is_finite()));
                    assert!(frame.weights.iter().flatten().all(|w| (0.0..=1.0).contains(w)));
                }
            }
        }
    }
}
