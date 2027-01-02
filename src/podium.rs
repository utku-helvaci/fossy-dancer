//! Podiums for the dancer to stand on: the built-in one, which `scripts/make-podium.py` builds
//! in Blender, and models from the podium folders.
//!
//! Whatever its size, a podium is drawn [`WIDTH`] dancer heights wide, with the middle of the
//! floor it has on top under the dancer's feet.

use crate::catalog;
use crate::language::tr;
use crate::vrm::Model;
use glam::{Mat4, Vec2, Vec3};
use std::sync::Arc;

/// The id of the podium that ships with Fossy Dancer.
pub const BUILTIN_PODIUM: &str = "@podium";
const BUILTIN_NAME: &str = "Round stage";
const BUILTIN_GLB: &[u8] = include_bytes!("../resources/podium.glb");
/// How wide podiums are drawn, in units of the dancer's height.
pub const WIDTH: f32 = 0.85;

/// The name to show for a podium id.
pub fn label(id: &str) -> String {
    if id == BUILTIN_PODIUM {
        tr!("Round stage (built in)").to_owned()
    } else {
        catalog::podium_label(id)
    }
}

/// A podium, ready to draw under a dancer.
pub struct Podium {
    pub id: String,
    pub model: Arc<Model>,
    /// From the model's space to the stage's: units of the dancer's height, with the middle of
    /// the podium's floor at the origin.
    pub to_stage: Mat4,
    /// The corners of the box around the podium, on the stage.
    pub bounds: (Vec3, Vec3),
}

impl Podium {
    /// Loads the built-in podium or one from the podium folders.
    pub fn load(id: &str) -> Result<Self, String> {
        let model = if id == BUILTIN_PODIUM {
            builtin_model()?
        } else {
            let entry = catalog::podiums().into_iter().find(|entry| entry.id == id).ok_or_else(|| {
                tr!(
                    "Podium \"{name}\" is not in {folder}",
                    name = id,
                    folder = catalog::display_path(&catalog::user_podium_dir())
                )
            })?;
            Model::load_prop(&entry.path, id)?
        };
        Self::new(id, model)
    }

    pub fn new(id: &str, model: Model) -> Result<Self, String> {
        let (min, max) = model.bounds;
        let middle = Vec2::new((min.x + max.x) / 2.0, (min.z + max.z) / 2.0);
        let width = (max.x - min.x).max(max.z - min.z);
        if !(width > 1e-6 && width.is_finite()) {
            return Err(tr!("The podium has no size").to_owned());
        }
        let floor = floor_at(&model.rest_triangles(), middle).unwrap_or(max.y);
        let to_stage = Mat4::from_scale(Vec3::splat(WIDTH / width))
            * Mat4::from_translation(Vec3::new(-middle.x, -floor, -middle.y));
        let bounds = (to_stage.transform_point3(min), to_stage.transform_point3(max));
        Ok(Self {
            id: id.to_owned(),
            model: Arc::new(model),
            to_stage,
            bounds,
        })
    }

    /// How far the podium's floor reaches from its middle, on the stage.
    pub fn radius(&self) -> f32 {
        (self.bounds.1.x - self.bounds.0.x).min(self.bounds.1.z - self.bounds.0.z) / 2.0
    }
}

fn builtin_model() -> Result<Model, String> {
    Model::prop_from_glb_bytes(BUILTIN_GLB, BUILTIN_PODIUM, Some(String::from(BUILTIN_NAME)))
}

/// The height of the highest surface straight above or below `at` (x and z), if any.
fn floor_at(triangles: &[[Vec3; 3]], at: Vec2) -> Option<f32> {
    let mut highest: Option<f32> = None;
    for [a, b, c] in triangles {
        let origin = Vec2::new(a.x, a.z);
        let (first, second, point) = (Vec2::new(b.x, b.z) - origin, Vec2::new(c.x, c.z) - origin, at - origin);
        let area = first.perp_dot(second);
        if area.abs() < 1e-12 {
            continue;
        }
        let along_first = point.perp_dot(second) / area;
        let along_second = first.perp_dot(point) / area;
        if along_first < -1e-5 || along_second < -1e-5 || along_first + along_second > 1.0 + 1e-5 {
            continue;
        }
        let height = a.y + along_first * (b.y - a.y) + along_second * (c.y - a.y);
        highest = Some(highest.map_or(height, |highest: f32| highest.max(height)));
    }
    highest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_podium_stands_under_the_dancer() {
        let podium = Podium::load(BUILTIN_PODIUM).unwrap();
        let (min, max) = podium.bounds;
        // Its floor is at the dancer's feet, and it is as wide as podiums are drawn.
        assert!(max.y.abs() < 1e-4, "{max}");
        assert!((max.x - min.x - WIDTH).abs() < 1e-3);
        assert!((max.x + min.x).abs() < 1e-3 && (max.z + min.z).abs() < 1e-3);
        // 0.25 m tall for 1.4 m wide.
        assert!((min.y + WIDTH * 0.25 / 1.4).abs() < 1e-3, "{min}");
        assert!((podium.radius() - WIDTH / 2.0).abs() < 1e-3);
        // Its light strips shine in the chords' colors; the rest keeps its own.
        let glowing: Vec<bool> = podium.model.materials.iter().map(|material| material.glow).collect();
        assert_eq!(glowing.iter().filter(|&&glow| glow).count(), 1, "{glowing:?}");
    }

    #[test]
    fn the_floor_is_found_under_decorations() {
        // A floor at height 1 with a post rising to 3 off to the side.
        let floor = [
            [Vec3::new(-1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, 1.0)],
            [Vec3::new(-1.0, 1.0, -1.0), Vec3::new(1.0, 1.0, 1.0), Vec3::new(-1.0, 1.0, 1.0)],
            [Vec3::new(0.8, 0.0, 0.8), Vec3::new(0.9, 3.0, 0.8), Vec3::new(0.9, 0.0, 0.9)],
        ];
        assert_eq!(floor_at(&floor, Vec2::ZERO), Some(1.0));
        assert_eq!(floor_at(&floor, Vec2::new(5.0, 5.0)), None);
    }
}
