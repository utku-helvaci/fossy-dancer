//! The camera the chord wheels are seen through.
//!
//! The wheels stand one behind the other on a straight line, evenly spaced, the newest in front.
//! The camera sees them in an orthographic projection, without perspective: a wheel further back
//! looks as large as the first, and peeks out from behind it by as much as the camera looks at
//! the line from the side. Looking straight down the line hides all but the newest; looking at it
//! from the side lays them out next to each other.
//!
//! The wheels turn along with the camera, so they always face it the same way. How far they are
//! turned away from it is set separately.

use nih_plug_egui::egui::{vec2, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_PI_2;

/// How far apart the wheels stand, in wheel radii. Seen from the side, they just clear each other.
const SPACING: f32 = 2.2;
/// The furthest the wheels turn away from the camera, in radians. Edge on, there would be nothing
/// left to see.
const MAX_TILT: f32 = 1.4;
/// Between the stage's corner and the newest wheel, in points, until it is moved.
const MARGIN: f32 = 8.0;

/// How the chord wheels are looked at, saved with the project. Angles are in radians, and given as
/// the way something leans on screen (to the right and down) and how far.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WheelCamera {
    /// How far the wheels are moved from the stage's top left corner, in fractions of its size.
    pub place: [f32; 2],
    /// How far from looking straight down the line of wheels the camera is turned: the older
    /// wheels lean out from behind the newest this way.
    pub view: [f32; 2],
    /// How far the wheels are turned away from the camera.
    pub tilt: [f32; 2],
}

impl Default for WheelCamera {
    /// In the top left corner, facing the camera, each wheel a bit below and to the right of the
    /// one in front of it.
    fn default() -> Self {
        Self {
            place: [0.0, 0.0],
            view: Self::view_for(vec2(0.5, 0.38)),
            tilt: [0.0, 0.0],
        }
    }
}

impl WheelCamera {
    /// How large the wheels are on `stage`.
    pub fn radius(stage: Rect) -> f32 {
        (stage.width().min(stage.height()) * 0.22).clamp(36.0, 150.0)
    }

    /// The middle of the newest wheel until it is moved.
    fn corner(stage: Rect) -> Pos2 {
        stage.left_top() + Vec2::splat(Self::radius(stage) + MARGIN)
    }

    /// The middle of the newest wheel. It stays on the stage, so it can always be seen.
    pub fn newest(&self, stage: Rect) -> Pos2 {
        stage.clamp(Self::corner(stage) + sane(self.place) * stage.size())
    }

    /// From the middle of each wheel to the next older one, in wheel radii.
    pub fn step(&self) -> Vec2 {
        let view = limited(self.view, FRAC_PI_2);
        view.normalized() * (view.length().sin() * SPACING)
    }

    /// How to look at the line of wheels to see them that step apart, or as good as it goes.
    fn view_for(step: Vec2) -> [f32; 2] {
        let angle = (step.length() / SPACING).min(1.0).asin();
        (step.normalized() * angle).into()
    }

    /// The wheel whose middle is at `center`, as the camera sees it.
    pub fn wheel(&self, center: Pos2) -> Disc {
        let tilt = limited(self.tilt, MAX_TILT);
        Disc {
            center,
            away: tilt.normalized(),
            shrink: 1.0 - tilt.length().cos(),
        }
    }

    /// Moved by a drag across the stage: the wheels come along with the mouse.
    pub fn moved(mut self, drag: Vec2, stage: Rect) -> Self {
        let corner = Self::corner(stage);
        let middle = stage.clamp(corner + sane(self.place) * stage.size() + drag);
        self.place = ((middle - corner) / stage.size().max(Vec2::splat(1.0))).into();
        self
    }

    /// Turned by a drag across the stage: the wheel behind the newest follows the mouse, and the
    /// older ones line up behind it.
    pub fn turned(mut self, drag: Vec2, stage: Rect) -> Self {
        self.view = Self::view_for(self.step() + drag / Self::radius(stage));
        self
    }

    /// The wheels turned away from the camera, or back to it, by a drag across the stage.
    /// Dragging as far as a wheel's radius turns them by one radian.
    pub fn tilted(mut self, drag: Vec2, stage: Rect) -> Self {
        let tilt = limited(self.tilt, MAX_TILT) + drag / Self::radius(stage);
        self.tilt = limited(tilt.into(), MAX_TILT).into();
        self
    }
}

/// A saved pair of numbers, or nothing in place of ones that make no sense.
fn sane(pair: [f32; 2]) -> Vec2 {
    let pair = Vec2::from(pair);
    if pair.is_finite() {
        pair
    } else {
        Vec2::ZERO
    }
}

/// The same way, but no further than `most`.
fn limited(pair: [f32; 2], most: f32) -> Vec2 {
    let pair = sane(pair);
    let length = pair.length();
    if length > most {
        pair * (most / length)
    } else {
        pair
    }
}

/// A wheel as the camera sees it: round when it faces the camera, and flatter the further it is
/// turned away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Disc {
    center: Pos2,
    /// Which way on screen it leans away from the camera (or toward it, which looks the same), as
    /// a unit vector.
    away: Vec2,
    /// How much shorter it looks that way: 0 is not at all.
    shrink: f32,
}

impl Disc {
    /// Where a point of the wheel is seen, given from the wheel's middle as it is when the wheel
    /// faces the camera.
    pub fn at(&self, point: Vec2) -> Pos2 {
        self.center + point - self.away * (self.away.dot(point) * self.shrink)
    }

    /// Whether it faces the camera as good as straight on.
    pub fn faces_camera(&self) -> bool {
        self.shrink < 1e-4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nih_plug_egui::egui::pos2;

    fn stage() -> Rect {
        Rect::from_min_size(pos2(10.0, 50.0), vec2(440.0, 500.0))
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn starts_in_the_corner_with_the_older_wheels_below_and_to_the_right() {
        let camera = WheelCamera::default();
        let radius = WheelCamera::radius(stage());
        assert_eq!(camera.newest(stage()), stage().min + Vec2::splat(radius + MARGIN));
        assert!(close(camera.step(), vec2(0.5, 0.38)), "{:?}", camera.step());
        let wheel = camera.wheel(pos2(100.0, 100.0));
        assert!(wheel.faces_camera());
        assert_eq!(wheel.at(vec2(30.0, -20.0)), pos2(130.0, 80.0));
    }

    #[test]
    fn the_wheels_move_with_the_mouse_and_stay_on_the_stage() {
        let camera = WheelCamera::default();
        let moved = camera.moved(vec2(60.0, 25.0), stage());
        assert!(close(moved.newest(stage()) - camera.newest(stage()), vec2(60.0, 25.0)));
        // Nothing else changes.
        assert_eq!((moved.view, moved.tilt), (camera.view, camera.tilt));

        let lost = camera.moved(vec2(-5000.0, 9000.0), stage());
        assert_eq!(lost.newest(stage()), stage().left_bottom());
        // It comes straight back, without the way it could not go.
        let back = lost.moved(vec2(10.0, -10.0), stage());
        assert!(close(back.newest(stage()) - stage().left_bottom(), vec2(10.0, -10.0)));
        // On a smaller stage it keeps its place in proportion.
        let small = Rect::from_min_size(Pos2::ZERO, vec2(240.0, 200.0));
        assert!(small.contains(moved.newest(small)));
    }

    #[test]
    fn turning_the_camera_spreads_the_older_wheels_the_way_of_the_mouse() {
        let straight = WheelCamera { view: [0.0, 0.0], ..WheelCamera::default() };
        assert_eq!(straight.step(), Vec2::ZERO);
        for way in [vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(-0.6, 0.8)] {
            let radius = WheelCamera::radius(stage());
            // The second wheel stays under the mouse.
            let turned = straight.turned(way * 30.0, stage());
            assert!(close(turned.step() * radius, way * 30.0), "{:?}", turned.step());
            let further = turned.turned(vec2(12.0, 50.0), stage());
            assert!(close(further.step() * radius, way * 30.0 + vec2(12.0, 50.0)), "{:?}", further.step());
            // From the side they clear each other, and the camera goes no further.
            let side = straight.turned(way * 4000.0, stage());
            assert!(close(side.step(), way * SPACING), "{:?}", side.step());
            let back = side.turned(way * -50.0, stage());
            assert!(close(back.step() * radius, way * (SPACING * radius - 50.0)), "{:?}", back.step());
        }
        // The wheels still face the camera.
        assert!(straight.turned(vec2(70.0, 20.0), stage()).wheel(Pos2::ZERO).faces_camera());
    }

    #[test]
    fn tilted_wheels_look_flatter_one_way_and_never_show_their_back() {
        let camera = WheelCamera::default();
        let radius = WheelCamera::radius(stage());
        let wheel = camera.tilted(vec2(radius, 0.0), stage()).wheel(pos2(50.0, 50.0));
        // One radian: the width shrinks by its cosine, the height stays.
        assert!(close(wheel.at(vec2(10.0, 0.0)) - pos2(50.0, 50.0), vec2(10.0 * 1f32.cos(), 0.0)));
        assert!(close(wheel.at(vec2(0.0, 10.0)) - pos2(50.0, 50.0), vec2(0.0, 10.0)));
        // Whichever way and however far, right stays right of left and below stays below.
        for way in 0..16 {
            let angle = way as f32 / 16.0 * std::f32::consts::TAU;
            let wheel = camera.tilted(Vec2::angled(angle) * 9000.0, stage()).wheel(Pos2::ZERO);
            let (x, y) = (wheel.at(vec2(1.0, 0.0)).to_vec2(), wheel.at(vec2(0.0, 1.0)).to_vec2());
            let area = x.x * y.y - x.y * y.x;
            assert!((area - MAX_TILT.cos()).abs() < 1e-3, "{area}");
        }
        // Tilting leaves the older wheels where they are.
        assert_eq!(camera.tilted(vec2(50.0, 9.0), stage()).step(), camera.step());
    }

    #[test]
    fn survives_damaged_projects() {
        // What is left out is as it would be in a new project.
        let partial: WheelCamera = serde_json::from_str(r#"{"place": [0.25, 0.5]}"#).unwrap();
        assert_eq!(partial, WheelCamera { place: [0.25, 0.5], ..WheelCamera::default() });
        let wild = WheelCamera {
            place: [f32::NAN, 1e30],
            view: [f32::INFINITY, 0.0],
            tilt: [1e20, -1e20],
        };
        assert!(stage().contains(wild.newest(stage())));
        assert_eq!(wild.step(), Vec2::ZERO);
        assert!(wild.wheel(Pos2::ZERO).at(vec2(1.0, 1.0)).is_finite());
        for changed in [wild.moved(vec2(1.0, 1.0), stage()), wild.turned(vec2(1.0, 1.0), stage()), wild.tilted(vec2(1.0, 1.0), stage())] {
            assert!(changed.newest(stage()).is_finite() && changed.step().is_finite());
        }
    }
}
