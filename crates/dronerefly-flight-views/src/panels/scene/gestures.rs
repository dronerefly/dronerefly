//! What the user did on the map since the last frame, read from egui at one place: the map's
//! view moves its camera from this alone.

use dronerefly_map::{Drag, Gestures};
use egui::{Event, PointerButton, Pos2, Rect, Response, TouchId, TouchPhase, Ui, Vec2};

/// How far a finger goes before two of them tell what they do, in points
const TOLD: f32 = 5.0;
/// How far one goes with the other still before it is a pinch around that one, in points
const ALONE: f32 = 20.0;

/// What two fingers do on the map, from when they told it until they are all lifted
#[derive(Debug, Clone, Copy, PartialEq)]
enum Two {
    /// Side by side, both go up or down: they tilt the camera, more as they go up
    Tilt,
    /// Anything else: the land follows them, closer as they spread
    Pinch,
}

/// The fingers on the screen, where each went down and where it is
#[derive(Debug, Default, Clone)]
struct Fingers {
    touches: Vec<(TouchId, Pos2, Pos2)>,
    two: Option<Two>,
}

impl Fingers {
    fn follow(&mut self, events: &[Event]) {
        for event in events {
            let Event::Touch { id, phase, pos, .. } = *event else {
                continue;
            };
            match phase {
                TouchPhase::Start => {
                    self.touches.retain(|touch| touch.0 != id);
                    self.touches.push((id, pos, pos));
                    // Where the first went before the second came isn't a move of the two
                    for touch in &mut self.touches {
                        touch.1 = touch.2;
                    }
                }
                TouchPhase::Move => {
                    for touch in self.touches.iter_mut().filter(|touch| touch.0 == id) {
                        touch.2 = pos;
                    }
                }
                TouchPhase::End | TouchPhase::Cancel => self.touches.retain(|t| t.0 != id),
            }
        }
        if self.touches.is_empty() {
            self.two = None;
        } else if self.two.is_none() {
            self.two = self.told();
        }
    }

    /// What the fingers do, once they went far enough to tell
    fn told(&self) -> Option<Two> {
        let (a, b) = match self.touches[..] {
            [] | [_] => return None,
            [a, b] => (a, b),
            _ => return Some(Two::Pinch),
        };
        let moves = [a.2 - a.1, b.2 - b.1];
        let apart = b.1 - a.1;
        match moves.map(|by| by.length() > TOLD) {
            [true, true] => {
                let upright = moves.iter().all(|by| by.y.abs() > by.x.abs());
                let together = moves[0].y * moves[1].y > 0.0;
                let beside = apart.y.abs() < 1.5 * apart.x.abs();
                Some(if upright && together && beside {
                    Two::Tilt
                } else {
                    Two::Pinch
                })
            }
            // The other may start late
            _ if moves.iter().any(|by| by.length() > ALONE) => Some(Two::Pinch),
            _ => None,
        }
    }
}

/// The user's moves on the view in `rect`, whose clicks and drags are `response`'s
pub fn read(ui: &Ui, response: &Response, rect: Rect) -> Gestures {
    let (now, dt, modifier, scroll, pinch) = ui.input(|i| {
        (
            i.time,
            i.stable_dt.min(0.1),
            i.modifiers.shift || i.modifiers.ctrl || i.modifiers.command,
            i.smooth_scroll_delta.y,
            i.zoom_delta(),
        )
    });
    let by = |button| response.dragged_by(button);
    let drag = if by(PointerButton::Secondary) || by(PointerButton::Middle) {
        Some(Drag::Turn)
    } else if by(PointerButton::Primary) {
        Some(if modifier { Drag::Turn } else { Drag::Pan })
    } else {
        None
    };
    // Where the pointer is: while it drags the view, off it too
    let pointer = response
        .interact_pointer_pos()
        .filter(|_| drag.is_some())
        .or(response.hover_pos());
    // As the drag starts, from where the button went down: what the pointer was on then is
    // what the drag moves, not what it was on once it had gone far enough to be a drag
    let pressed = ui
        .input(|i| i.pointer.press_origin())
        .filter(|_| response.drag_started());
    let delta = match (pointer, pressed) {
        (Some(at), Some(pressed)) => at - pressed,
        _ => response.drag_delta(),
    };
    let mut drag = drag.map(|drag| (drag, delta));
    let mut pointer = pointer;
    let mut factor = (-scroll * 0.002).exp() / pinch;
    let (two, touches) = fingers(ui, response);
    if response.is_pointer_button_down_on() {
        let (by, center) = touches.unwrap_or((Vec2::ZERO, Pos2::ZERO));
        match (two, touches) {
            // Still, once one of the two is lifted: the other doesn't pan as it leaves too
            (Some(Two::Tilt), _) => {
                drag = Some((Drag::Turn, Vec2::new(0.0, by.y)));
                factor = 1.0;
            }
            (Some(Two::Pinch), Some(_)) => {
                drag = Some((Drag::Pan, by));
                pointer = Some(center);
            }
            // Two that didn't tell yet: the map waits
            (None, Some(_)) => {
                drag = Some((Drag::Turn, Vec2::ZERO));
                factor = 1.0;
            }
            (_, None) => {}
        }
    }
    Gestures {
        now,
        dt,
        drag: drag.map(|(drag, delta)| (drag, [delta.x, delta.y])),
        released: response.drag_stopped(),
        zoom: (response.hovered() && factor != 1.0).then_some(factor),
        turn: None,
        pointer: pointer.map(|at| at - rect.min).map(|at| [at.x, at.y]),
        double_click: response.double_clicked(),
    }
}

/// What the fingers on the screen do, and with two or more, how far they went together since the
/// last frame and the point between them
fn fingers(ui: &Ui, response: &Response) -> (Option<Two>, Option<(Vec2, Pos2)>) {
    let id = response.id.with("fingers");
    let mut fingers: Fingers = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let touches = ui.input(|i| {
        // Those lifted while the map wasn't drawn
        if !i.any_touches() {
            fingers = Fingers::default();
        } else {
            fingers.follow(&i.events);
        }
        i.multi_touch()
            .map(|touch| (touch.translation_delta, touch.center_pos))
    });
    let two = fingers.two;
    ui.data_mut(|data| data.insert_temp(id, fingers));
    (two, touches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Modifiers, RawInput, Sense, TouchDeviceId};

    const DOWN: [Pos2; 2] = [pos2(150.0, 300.0), pos2(250.0, 310.0)];

    fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(0),
            id: TouchId(id),
            phase,
            pos,
            force: None,
        }
    }

    /// A frame of a map over the whole screen, with these events
    fn frame(ctx: &egui::Context, events: Vec<Event>) -> Gestures {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 800.0));
        let input = RawInput {
            screen_rect: Some(rect),
            events,
            ..RawInput::default()
        };
        let mut gestures = Gestures::default();
        let mut output = ctx.run_ui(input, |ui| {
            let response = ui.allocate_rect(rect, Sense::click_and_drag());
            gestures = read(ui, &response, rect);
        });
        output.textures_delta.clear();
        gestures
    }

    /// Two fingers put down, each moved by so much a frame, the first as the pointer too
    fn swipe(ctx: &egui::Context, by: [Vec2; 2], frames: usize) -> Vec<Gestures> {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, vec![]);
        frame(
            ctx,
            vec![
                touch(1, TouchPhase::Start, DOWN[0]),
                Event::PointerMoved(DOWN[0]),
                button(DOWN[0], true),
            ],
        );
        frame(ctx, vec![touch(2, TouchPhase::Start, DOWN[1])]);
        (1..=frames)
            .map(|i| {
                let at = [0, 1].map(|k| DOWN[k] + by[k] * i as f32);
                let events = vec![
                    touch(1, TouchPhase::Move, at[0]),
                    Event::PointerMoved(at[0]),
                    touch(2, TouchPhase::Move, at[1]),
                ];
                frame(ctx, events)
            })
            .collect()
    }

    #[test]
    fn two_fingers_up_together_tilt_the_camera_and_nothing_else() {
        let ctx = egui::Context::default();
        let moves = swipe(&ctx, [vec2(0.5, -4.0), vec2(-0.5, -4.0)], 10);
        for (i, gestures) in moves.iter().enumerate() {
            let (drag, by) = gestures.drag.unwrap();
            assert_eq!((drag, by[0], gestures.zoom), (Drag::Turn, 0.0, None), "{i}");
        }
        assert_eq!(moves[0].drag, Some((Drag::Turn, [0.0, 0.0])));
        assert_eq!(moves[9].drag, Some((Drag::Turn, [0.0, -4.0])));
        // One lifted, the other doesn't pan the map
        frame(&ctx, vec![touch(2, TouchPhase::End, DOWN[1])]);
        let at = DOWN[0] + vec2(30.0, 0.0);
        let left = frame(
            &ctx,
            vec![touch(1, TouchPhase::Move, at), Event::PointerMoved(at)],
        );
        assert_eq!(left.drag, Some((Drag::Turn, [0.0, 0.0])));
    }

    #[test]
    fn two_fingers_apart_or_sideways_move_the_land() {
        let ctx = egui::Context::default();
        let apart = swipe(&ctx, [vec2(-4.0, 0.0), vec2(4.0, 0.0)], 10)[9];
        assert_eq!(apart.drag, Some((Drag::Pan, [0.0, 0.0])));
        assert!(apart.zoom.unwrap() < 1.0);
        assert_eq!(apart.pointer, Some([200.0, 305.0]));

        let ctx = egui::Context::default();
        let sideways = swipe(&ctx, [vec2(4.0, 0.0); 2], 10)[9];
        assert_eq!(sideways.drag, Some((Drag::Pan, [4.0, 0.0])));
    }

    #[test]
    fn two_fingers_tell_what_they_do_once_both_moved() {
        let told = |by: [Vec2; 2], down: [Pos2; 2]| {
            let touches = [0, 1].map(|k| (TouchId(k as u64), down[k], down[k] + by[k]));
            let fingers = Fingers {
                touches: touches.to_vec(),
                two: None,
            };
            fingers.told()
        };
        let up = vec2(0.0, -10.0);
        assert_eq!(told([up, up], DOWN), Some(Two::Tilt));
        assert_eq!(told([-up, -up], DOWN), Some(Two::Tilt));
        assert_eq!(told([up, -up], DOWN), Some(Two::Pinch));
        assert_eq!(told([up, Vec2::ZERO], DOWN), None);
        assert_eq!(told([up * 3.0, Vec2::ZERO], DOWN), Some(Two::Pinch));
        // One above the other: the land follows them
        let above = [pos2(200.0, 200.0), pos2(210.0, 400.0)];
        assert_eq!(told([up, up], above), Some(Two::Pinch));
    }
}
