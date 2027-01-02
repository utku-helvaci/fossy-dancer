//! The mouse on the stage.
//!
//! The left button drags the dancer, or beside it the chord wheels, if they are shown. The right
//! button then turns the camera the wheels are seen through, and the middle one turns the wheels
//! away from it. Double-clicking with a button puts back what it changes.

use crate::params::DancerParams;
use crate::stage::Touch;
use crate::wheel_camera::WheelCamera;
use nih_plug_egui::egui::{CursorIcon, PointerButton, Pos2, Rect, Response, Vec2};

const BUTTONS: [PointerButton; 3] = [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle];

/// What a drag changes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grip {
    /// The dancer's place.
    Dancer,
    /// The wheels' place.
    Wheels,
    /// Which way the camera looks at the line of wheels.
    Camera,
    /// How far the wheels are turned away from the camera.
    Tilt,
}

/// A mouse button held down on the stage.
struct Hold {
    button: PointerButton,
    /// Unknown until `touch` is answered.
    grip: Option<Grip>,
    /// Asks whether it is the dancer that the button went down on.
    touch: Touch,
    pressed_at: Pos2,
    moved: Vec2,
    /// The dancer's place and the camera from before.
    offset: (f32, f32),
    camera: WheelCamera,
    released: bool,
    double_clicked: bool,
}

/// Follows the mouse on the stage.
#[derive(Default)]
pub struct StageMouse {
    hold: Option<Hold>,
}

impl StageMouse {
    /// Whether the dancer is held with the mouse.
    pub fn holds_dancer(&self) -> bool {
        self.hold.as_ref().is_some_and(|hold| hold.grip == Some(Grip::Dancer) && !hold.released)
    }

    /// What the next frame drawn has to answer.
    pub fn touch(&self) -> Option<&Touch> {
        self.hold.as_ref().filter(|hold| hold.grip.is_none()).map(|hold| &hold.touch)
    }

    /// Takes in what the mouse did on `stage` since the last frame, `wheels` being whether the
    /// chord wheels are shown. Every drag counts from where the button went down, so what is
    /// dragged stays under the mouse.
    pub fn update(&mut self, response: &Response, stage: Rect, wheels: bool, params: &DancerParams) {
        self.follow(response, stage, params);
        if self.press(response, wheels, params) {
            self.follow(response, stage, params);
        }
    }

    /// Moves what is held along with the mouse.
    fn follow(&mut self, response: &Response, stage: Rect, params: &DancerParams) {
        let Some(hold) = &mut self.hold else {
            return;
        };
        if !hold.released {
            response.ctx.input(|input| {
                if let Some(pointer) = input.pointer.interact_pos() {
                    hold.moved = pointer - hold.pressed_at;
                }
                hold.released = !input.pointer.button_down(hold.button);
            });
            // Right after clicks with another button, a double-click counts as a triple one.
            hold.double_clicked |= hold.released
                && (response.double_clicked_by(hold.button) || response.triple_clicked_by(hold.button));
        }
        if hold.grip.is_none() {
            hold.grip = hold.touch.on_dancer().map(|on_dancer| if on_dancer { Grip::Dancer } else { Grip::Wheels });
        }
        let Some(grip) = hold.grip else {
            return;
        };

        let (mut offset, mut camera) = (hold.offset, hold.camera);
        if hold.double_clicked {
            let usual = WheelCamera::default();
            match grip {
                Grip::Dancer => offset = (0.0, 0.0),
                Grip::Wheels => camera.place = usual.place,
                Grip::Camera => camera.view = usual.view,
                Grip::Tilt => camera.tilt = usual.tilt,
            }
        } else if hold.moved != Vec2::ZERO {
            match grip {
                Grip::Dancer => {
                    let moved = hold.moved / stage.size().max(Vec2::splat(1.0));
                    offset = ((offset.0 + moved.x).clamp(-0.5, 0.5), (offset.1 + moved.y).clamp(-0.5, 0.5));
                }
                Grip::Wheels => camera = camera.moved(hold.moved, stage),
                Grip::Camera => camera = camera.turned(hold.moved, stage),
                Grip::Tilt => camera = camera.tilted(hold.moved, stage),
            }
        }
        if grip == Grip::Dancer {
            if let Ok(mut current) = params.offset.write() {
                *current = offset;
            }
        } else if let Ok(mut current) = params.wheel_camera.write() {
            *current = camera;
        }
        if hold.released {
            self.hold = None;
        } else {
            response.ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    /// Gets hold of something when a button goes down on the stage, unless another button already
    /// has. Returns whether it did.
    fn press(&mut self, response: &Response, wheels: bool, params: &DancerParams) -> bool {
        if self.hold.as_ref().is_some_and(|hold| !hold.released) {
            return false;
        }
        // Only what the input says is looked up in here: asking the response would lock up egui.
        let (button, pressed_at, shift) = response.ctx.input(|input| {
            (
                BUTTONS.into_iter().find(|&button| input.pointer.button_pressed(button)),
                input.pointer.press_origin().or(input.pointer.interact_pos()),
                input.modifiers.shift,
            )
        });
        let (Some(button), Some(pressed_at)) = (button, pressed_at) else {
            return false;
        };
        // A quick click may go down and up again within a frame.
        if !response.is_pointer_button_down_on() && !response.clicked_by(button) {
            return false;
        }
        let grip = match button {
            PointerButton::Primary if wheels => None,
            PointerButton::Primary => Some(Grip::Dancer),
            _ if !wheels => return false,
            // Trackpads have no middle button.
            PointerButton::Secondary if !shift => Some(Grip::Camera),
            _ => Some(Grip::Tilt),
        };
        self.hold = Some(Hold {
            button,
            grip,
            touch: Touch::new(pressed_at),
            pressed_at,
            moved: Vec2::ZERO,
            offset: params.offset.read().map_or((0.0, 0.0), |offset| *offset),
            camera: params.wheel_camera(),
            released: false,
            double_clicked: false,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{OnScreen, Screen};
    use crate::shared::SharedState;
    use nih_plug_egui::egui::{self, pos2, vec2, Event, Modifiers, Sense};
    use std::sync::Arc;
    use PointerButton::{Middle, Primary, Secondary};

    const STAGE: Rect = Rect::from_min_max(pos2(0.0, 60.0), pos2(400.0, 360.0));
    /// A point beside the dancer, which takes the right half of the stage, and one on it.
    const BESIDE: Pos2 = pos2(60.0, 200.0);
    const DANCER: Pos2 = pos2(300.0, 200.0);

    struct Trial {
        screen: Screen,
        mouse: StageMouse,
        params: DancerParams,
        wheels: bool,
    }

    impl OnScreen for Trial {
        fn screen(&mut self) -> &mut Screen {
            &mut self.screen
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.screen.frame(events, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let response = ui.allocate_rect(STAGE, Sense::click_and_drag());
                    self.mouse.update(&response, STAGE, self.wheels, &self.params);
                    if let Some(touch) = self.mouse.touch() {
                        touch.answer(touch.at().x > 200.0);
                    }
                });
            });
        }
    }

    impl Trial {
        fn new() -> Self {
            let mut trial = Self {
                screen: Screen::new(STAGE.max.to_vec2()),
                mouse: StageMouse::default(),
                params: DancerParams::new(Arc::new(SharedState::default())),
                wheels: true,
            };
            trial.frame(vec![]);
            trial
        }

        fn offset(&self) -> (f32, f32) {
            *self.params.offset.read().unwrap()
        }

        fn camera(&self) -> WheelCamera {
            self.params.wheel_camera()
        }
    }

    #[test]
    fn the_left_button_drags_the_wheels_beside_the_dancer() {
        let mut trial = Trial::new();
        let before = trial.camera();
        trial.press(Primary, BESIDE);
        trial.frame(vec![Event::PointerMoved(BESIDE + vec2(30.0, 12.0))]);
        assert!(!trial.mouse.holds_dancer());
        trial.release(Primary, BESIDE + vec2(30.0, 12.0));
        // They follow the mouse exactly, from the first pixel on.
        let moved = trial.camera().newest(STAGE) - before.newest(STAGE);
        assert!((moved - vec2(30.0, 12.0)).length() < 1e-3, "{moved:?}");
        assert_eq!((trial.camera().view, trial.camera().tilt), (before.view, before.tilt));
        assert_eq!(trial.offset(), (0.0, 0.0));
        // Once let go, they stay.
        let after = trial.camera();
        trial.frame(vec![Event::PointerMoved(DANCER)]);
        assert_eq!(trial.camera(), after);
        // So they do for a click that moves nothing.
        trial.press(Primary, BESIDE);
        trial.release(Primary, BESIDE);
        assert_eq!(trial.camera(), after);
    }

    #[test]
    fn the_left_button_drags_the_dancer_it_goes_down_on() {
        let mut trial = Trial::new();
        let before = trial.camera();
        trial.press(Primary, DANCER);
        trial.frame(vec![Event::PointerMoved(DANCER + vec2(-40.0, 30.0))]);
        assert!(trial.mouse.holds_dancer());
        // Over the wheels it is still the dancer that moves.
        trial.frame(vec![Event::PointerMoved(DANCER + vec2(-100.0, 30.0))]);
        trial.release(Primary, DANCER + vec2(-100.0, 30.0));
        assert!(!trial.mouse.holds_dancer());
        assert!((trial.offset().0 + 0.25).abs() < 1e-4 && (trial.offset().1 - 0.1).abs() < 1e-4, "{:?}", trial.offset());
        assert_eq!(trial.camera(), before);
        // Past the edge it stops, and comes back with the mouse.
        trial.press(Primary, DANCER);
        trial.frame(vec![Event::PointerMoved(DANCER + vec2(-900.0, 0.0))]);
        assert_eq!(trial.offset().0, -0.5);
        trial.release(Primary, DANCER);
        assert!((trial.offset().0 + 0.25).abs() < 1e-4);
    }

    #[test]
    fn the_right_button_turns_the_camera_and_the_middle_one_the_wheels() {
        // On the dancer too: it has no use for them.
        for at in [BESIDE, DANCER] {
            let mut trial = Trial::new();
            let before = trial.camera();
            trial.drag(Secondary, at, vec2(25.0, -40.0));
            let turned = trial.camera();
            assert_eq!(turned, before.turned(vec2(25.0, -40.0), STAGE));
            assert_eq!((turned.place, turned.tilt), (before.place, before.tilt));
            assert!(turned.step().y < before.step().y && turned.step().x > before.step().x);

            trial.drag(Middle, at, vec2(-20.0, 15.0));
            let tilted = trial.camera();
            assert_eq!(tilted, turned.tilted(vec2(-20.0, 15.0), STAGE));
            assert_eq!((tilted.place, tilted.view), (turned.place, turned.view));

            // Without a middle button, Shift and the right one do the same.
            trial.screen.modifiers = Modifiers::SHIFT;
            trial.drag(Secondary, at, vec2(5.0, 5.0));
            assert_eq!(trial.camera(), tilted.tilted(vec2(5.0, 5.0), STAGE));
            assert_eq!(trial.offset(), (0.0, 0.0));
            assert!(!trial.mouse.holds_dancer());
        }
    }

    #[test]
    fn double_clicks_put_back_what_their_button_changes() {
        let mut trial = Trial::new();
        let usual = WheelCamera::default();
        trial.drag(Primary, DANCER, vec2(50.0, 50.0));
        trial.drag(Primary, BESIDE, vec2(50.0, 50.0));
        trial.drag(Secondary, BESIDE, vec2(50.0, 50.0));
        trial.drag(Middle, BESIDE, vec2(50.0, 50.0));
        let changed = trial.camera();
        assert!(changed.place != usual.place && changed.view != usual.view && changed.tilt != usual.tilt);

        trial.double_click(Middle, BESIDE);
        assert_eq!(trial.camera(), WheelCamera { tilt: usual.tilt, ..changed });
        trial.double_click(Primary, BESIDE);
        assert_eq!(trial.camera(), WheelCamera { view: changed.view, ..usual });
        trial.double_click(Secondary, BESIDE);
        assert_eq!(trial.camera(), usual);
        assert!(trial.offset() != (0.0, 0.0));
        trial.double_click(Primary, DANCER);
        assert_eq!(trial.offset(), (0.0, 0.0));

        // Also in quick succession.
        trial.drag(Secondary, BESIDE, vec2(50.0, 50.0));
        trial.drag(Middle, BESIDE, vec2(50.0, 50.0));
        trial.screen.time += 1.0;
        for button in [Middle, Middle, Secondary, Secondary] {
            trial.press(button, BESIDE);
            trial.release(button, BESIDE);
        }
        assert_eq!(trial.camera(), usual);
    }

    #[test]
    fn quick_double_clicks_count_even_when_frames_are_slow() {
        let mut trial = Trial::new();
        trial.drag(Primary, BESIDE, vec2(50.0, 50.0));
        assert!(trial.camera() != WheelCamera::default());
        // Down and up again within a frame, twice.
        trial.screen.time += 1.0;
        for _ in 0..2 {
            let [down, up] = [true, false].map(|pressed| trial.screen.button(Primary, pressed, BESIDE));
            trial.frame(vec![Event::PointerMoved(BESIDE), down, up]);
        }
        trial.frame(vec![]);
        assert_eq!(trial.camera(), WheelCamera::default());
    }

    #[test]
    fn without_wheels_dragging_anywhere_moves_the_dancer() {
        let mut trial = Trial::new();
        trial.wheels = false;
        let before = trial.camera();
        trial.press(Primary, BESIDE);
        // Held at once: there is nothing to find out.
        assert!(trial.mouse.holds_dancer());
        trial.frame(vec![Event::PointerMoved(BESIDE + vec2(40.0, 0.0))]);
        trial.release(Primary, BESIDE + vec2(40.0, 0.0));
        assert!((trial.offset().0 - 0.1).abs() < 1e-4);
        trial.drag(Secondary, BESIDE, vec2(50.0, 50.0));
        trial.drag(Middle, BESIDE, vec2(50.0, 50.0));
        assert_eq!(trial.camera(), before);
        assert!((trial.offset().0 - 0.1).abs() < 1e-4);
    }

    #[test]
    fn one_button_at_a_time() {
        let mut trial = Trial::new();
        let before = trial.camera();
        trial.press(Secondary, BESIDE);
        // Another button going down and up changes nothing about the drag.
        let at = BESIDE + vec2(10.0, 0.0);
        trial.press(Primary, at);
        trial.release(Primary, at);
        trial.frame(vec![Event::PointerMoved(BESIDE + vec2(40.0, 0.0))]);
        trial.release(Secondary, BESIDE + vec2(40.0, 0.0));
        assert_eq!(trial.camera(), before.turned(vec2(40.0, 0.0), STAGE));
        // The mouse leaving the window keeps the hold, and the last place counts.
        trial.press(Primary, BESIDE);
        trial.frame(vec![Event::PointerMoved(BESIDE + vec2(0.0, 20.0))]);
        trial.frame(vec![Event::PointerGone]);
        trial.frame(vec![]);
        let camera = trial.camera();
        assert!((camera.newest(STAGE) - before.newest(STAGE) - vec2(0.0, 20.0)).length() < 1e-3);
        trial.release(Primary, BESIDE + vec2(0.0, 25.0));
        assert!((trial.camera().newest(STAGE) - before.newest(STAGE) - vec2(0.0, 25.0)).length() < 1e-3);
    }
}
