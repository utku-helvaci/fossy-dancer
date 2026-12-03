//! Spring bones: hair, skirts and accessories that swing as the model moves.
//!
//! A Verlet simulation of each swinging section's tail, as the VRM spring bone specification
//! describes it: inertia, a pull back to the rest direction (stiffness), gravity, and pushing out
//! of sphere and capsule colliders.

use super::model::{parent_world, update_subtree, Model, Tail};
use glam::{Mat4, Quat, Vec3};

/// The simulation runs at a fixed rate so it behaves the same at any frame rate.
const STEP: f32 = 1.0 / 60.0;
/// After a pause longer than this, the simulation starts over instead of catching up.
const MAX_CATCH_UP: f32 = 0.25;

#[derive(Debug, Clone, Copy)]
struct Joint {
    /// The tail's position in the head's local space at rest.
    tail_local: Vec3,
    bone_axis: Vec3,
    length: f32,
    current: Vec3,
    previous: Vec3,
}

pub struct Springs {
    joints: Vec<Joint>,
    started: bool,
    pending: f32,
}

impl Springs {
    pub fn new(model: &Model) -> Self {
        let joints = model
            .springs
            .iter()
            .map(|pair| {
                let tail_local = match pair.tail {
                    Tail::Node(tail) if model.nodes[tail].parent == Some(pair.head) => model.nodes[tail].translation,
                    Tail::Node(tail) => model.rest_world[pair.head]
                        .inverse()
                        .transform_point3(model.rest_world[tail].w_axis.truncate()),
                    Tail::Offset(offset) => offset,
                };
                Joint {
                    tail_local,
                    bone_axis: tail_local.try_normalize().unwrap_or(Vec3::NEG_Y),
                    length: model.rest_world[pair.head]
                        .transform_vector3(tail_local)
                        .length(),
                    current: Vec3::ZERO,
                    previous: Vec3::ZERO,
                }
            })
            .collect();
        Self {
            joints,
            started: false,
            pending: 0.0,
        }
    }

    /// Starts over from the current pose, without swinging.
    #[cfg(test)]
    pub fn reset(&mut self) {
        self.started = false;
        self.pending = 0.0;
    }

    /// Moves every tail as if the whole model had jumped by `offset` (model space), so the
    /// springs swing. Used when the desktop dancer is dragged around.
    pub fn shake(&mut self, offset: Vec3) {
        for joint in &mut self.joints {
            joint.current -= offset;
            joint.previous -= offset;
        }
    }

    /// Advances the simulation by `dt` seconds and rotates the swinging nodes in `locals`
    /// (translation, rotation, scale). `world` must hold the world matrices of `locals` and is
    /// kept up to date.
    pub fn update(
        &mut self,
        model: &Model,
        locals: &mut [(Vec3, Quat, Vec3)],
        world: &mut [Mat4],
        dt: f32,
    ) {
        if model.springs.is_empty() {
            return;
        }
        if !self.started || !(0.0..MAX_CATCH_UP).contains(&dt) {
            self.start(model, locals, world);
            self.pending = 0.0;
        }
        self.pending += dt.clamp(0.0, MAX_CATCH_UP);
        let mut steps = 0;
        while self.pending >= STEP && steps < 4 {
            self.step(model, locals, world, STEP);
            self.pending -= STEP;
            steps += 1;
        }
        if steps == 0 {
            // Hold the springs where they are between steps.
            self.step(model, locals, world, 0.0);
        }
        self.pending = self.pending.min(STEP);
    }

    fn start(&mut self, model: &Model, locals: &[(Vec3, Quat, Vec3)], world: &[Mat4]) {
        for (joint, pair) in self.joints.iter_mut().zip(&model.springs) {
            let head = initial_world(model, locals, world, pair.head);
            joint.current = head.transform_point3(joint.tail_local);
            joint.previous = joint.current;
        }
        self.started = true;
    }

    fn step(&mut self, model: &Model, locals: &mut [(Vec3, Quat, Vec3)], world: &mut [Mat4], dt: f32) {
        for (joint, pair) in self.joints.iter_mut().zip(&model.springs) {
            let head_world = initial_world(model, locals, world, pair.head);
            let origin = head_world.w_axis.truncate();
            let settings = &pair.settings;

            let mut next = if dt > 0.0 {
                let inertia = (joint.current - joint.previous) * (1.0 - settings.drag_force);
                let rest_direction = head_world
                    .transform_vector3(joint.bone_axis)
                    .try_normalize()
                    .unwrap_or(Vec3::NEG_Y);
                let stiffness = rest_direction * (dt * settings.stiffness);
                let gravity = settings.gravity_dir * (dt * settings.gravity_power);
                joint.current + inertia + stiffness + gravity
            } else {
                joint.current
            };
            next = origin + (next - origin).try_normalize().unwrap_or(Vec3::NEG_Y) * joint.length;

            for &collider in &pair.colliders {
                let collider = &model.colliders[collider];
                let matrix = world[collider.node];
                let start = matrix.transform_point3(collider.offset);
                let mut delta = next - start;
                if let Some(tail) = collider.tail {
                    let segment = matrix.transform_point3(tail) - start;
                    let along = segment.dot(delta);
                    let length_squared = segment.length_squared();
                    if along > length_squared {
                        delta -= segment;
                    } else if along > 0.0 && length_squared > 0.0 {
                        delta -= segment * (along / length_squared);
                    }
                }
                let distance = delta.length() - collider.radius - settings.hit_radius;
                if distance < 0.0 {
                    next -= delta.try_normalize().unwrap_or(Vec3::Y) * distance;
                    next = origin + (next - origin).try_normalize().unwrap_or(Vec3::NEG_Y) * joint.length;
                }
            }

            if dt > 0.0 {
                joint.previous = joint.current;
                joint.current = next;
            }

            // Rotate the head so that its rest direction points at the tail.
            let to = head_world
                .inverse()
                .transform_point3(next)
                .try_normalize()
                .unwrap_or(joint.bone_axis);
            let rest_rotation = model.nodes[pair.head].rotation;
            locals[pair.head].1 = rest_rotation * Quat::from_rotation_arc(joint.bone_axis, to);
            update_subtree(model, locals, world, pair.head);
        }
    }
}

/// The head's world matrix with its rest rotation, under its current parent.
fn initial_world(model: &Model, locals: &[(Vec3, Quat, Vec3)], world: &[Mat4], node: usize) -> Mat4 {
    let parent = parent_world(model, world, node);
    let (translation, _, scale) = locals[node];
    parent * Mat4::from_scale_rotation_translation(scale, model.nodes[node].rotation, translation)
}
