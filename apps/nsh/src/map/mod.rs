//! The map of the flight: its GPU view, the user's moves on it, and what lies over it.

mod display;
mod over;
mod renderer;
mod scene;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::track::ColorBy;
use dronerefly_map::vector::style::Palette;
use dronerefly_map::{Drag, Gestures, Viewport};
use nsh_core::prelude::*;
use nsh_gpu::GpuViewExt;
use web_time::Instant;

pub use self::display::modes;
use self::over::Over;
pub use self::over::home;
use self::renderer::{MapRenderer, Shown};
use self::scene::{Camera, Choices, PathShown, Scene};
use crate::player::Player;
use crate::settings::settings;
use crate::tiles::{Bell, Host};

pub const INTER: &[u8] =
    include_bytes!("../../../../crates/dronerefly-flight-views/assets/fonts/Inter-Variable.ttf");

/// Points of a line of a wheel that turns by lines
const WHEEL_LINE: f32 = 20.0;
/// How much farther the view goes for a point of the wheel, as a power of e
const WHEEL_ZOOM: f32 = 0.002;
/// Milliseconds between the two presses of a double click, at most
const DOUBLE_CLICK: f64 = 300.0;

/// What the user chose of the map, each of its own
#[derive(Clone, Copy)]
struct Chosen {
    camera: Signal<Camera>,
    path: Signal<PathShown>,
    color_by: Signal<ColorBy>,
    drawn: Signal<bool>,
    /// What lies over the map
    over: Signal<Vec<Over>>,
}

impl Chosen {
    fn get(&self) -> Choices {
        Choices {
            camera: self.camera.get(),
            path: self.path.get(),
            color_by: self.color_by.get(),
            map: self.drawn.get().then(|| {
                if dark() {
                    Palette::Dark
                } else {
                    Palette::Light
                }
            }),
            obstacles: self.shows(Over::Obstacles),
            look: settings().map.get(),
        }
    }

    /// Of what is right on the land, without glass: a photo is dark in both themes, the map drawn
    /// is as the theme
    fn ink(&self) -> Hsla {
        match self.drawn.get() && !dark() {
            true => rgb(0x16181d).to_hsla(),
            false => rgb(0xffffff).to_hsla(),
        }
    }

    fn shows(&self, over: Over) -> bool {
        self.over.with(|shown| shown.contains(&over))
    }

    fn toggle(&self, over: Over) {
        self.over
            .update(|shown| match shown.iter().position(|o| *o == over) {
                Some(at) => {
                    shown.remove(at);
                }
                None => shown.push(over),
            });
    }
}

/// What the map keeps between its frames
pub struct Map {
    scene: RefCell<Scene>,
    shown: Arc<Shown>,
    /// The user's moves since the last frame
    gestures: RefCell<Gestures>,
    viewport: Cell<Viewport>,
    chosen: Chosen,
    /// Whom the tiles shown are owed to: some only once they came
    credits: Signal<String>,
    /// Where the camera looks, in radians clockwise from the north
    heading: Signal<f32>,
    flat: Signal<bool>,
    /// The room it has, in points
    size: Signal<(f32, f32)>,
    player: Rc<Player>,
    made: Instant,
}

impl Map {
    pub fn new(player: &Rc<Player>) -> Rc<Map> {
        let bell = Arc::new(Bell::default());
        let chosen = Chosen {
            camera: signal(Camera::Free),
            path: signal(PathShown::Whole),
            color_by: signal(ColorBy::default()),
            drawn: signal(false),
            over: signal(Over::ALL.to_vec()),
        };
        let host = Host::shared(bell.clone());
        let map = Rc::new(Map {
            scene: RefCell::new(Scene::new(&player.flight, host, untracked(|| chosen.get()))),
            shown: Arc::default(),
            gestures: RefCell::default(),
            viewport: Cell::new(Viewport {
                size: [0.0; 2],
                ..Viewport::default()
            }),
            chosen,
            credits: signal(String::new()),
            heading: signal(0.0),
            flat: signal(true),
            size: signal((0.0, 0.0)),
            player: player.clone(),
            made: Instant::now(),
        });
        let drawn = map.clone();
        player.draw(move |dt| drawn.draw(dt));
        let changed = map.clone();
        effect(move || {
            let choices = changed.chosen.get();
            changed.change(|scene| scene.choose(choices));
        });
        let (grounded, of) = (player.grounded, map.clone());
        effect(move || {
            if grounded.get()
                && let Some(ground) = of.player.ground()
            {
                of.change(|scene| scene.set_ground(ground));
            }
        });
        let player = player.clone();
        spawn(async move {
            loop {
                let after = bell.heard().await;
                if !after.is_zero() {
                    timer(after).await;
                }
                player.request_frame();
            }
        });
        map
    }

    /// Whether the map still moves by itself
    fn draw(&self, dt: f64) -> bool {
        let viewport = self.viewport.get();
        if viewport.size[0] < 1.0 || viewport.size[1] < 1.0 {
            return false;
        }
        let mut gestures = self.gestures.take();
        gestures.now = self.made.elapsed().as_secs_f64();
        gestures.dt = dt as f32;
        // The pointer stays where it is until it moves
        self.gestures.borrow_mut().pointer = gestures.pointer;
        let t = self.player.playhead.get_untracked();
        let frame = self.scene.borrow_mut().frame(&gestures, &viewport, t);
        {
            let scene = self.scene.borrow();
            self.credits.set(scene.credits());
            self.heading.set(scene.heading());
            self.flat.set(scene.is_flat());
        }
        frame.is_some_and(|(frame, names, again)| {
            self.shown.show(frame, names);
            again
        })
    }

    fn gesture(&self, change: impl FnOnce(&mut Gestures)) {
        change(&mut self.gestures.borrow_mut());
        self.player.request_frame();
    }

    fn change(&self, change: impl FnOnce(&mut Scene)) {
        change(&mut self.scene.borrow_mut());
        self.player.request_frame();
    }

    fn zoom(&self, factor: f32, at: Point<Points>) {
        self.gesture(|gestures| {
            gestures.zoom = Some(gestures.zoom.unwrap_or(1.0) * factor);
            gestures.pointer = Some(xy(at));
        });
    }

    fn drag(&self, kind: Drag, by: [f32; 2]) {
        self.gesture(|gestures| {
            let before = gestures.drag.map_or([0.0; 2], |(_, by)| by);
            gestures.drag = Some((kind, [before[0] + by[0], before[1] + by[1]]));
        });
    }
}

fn xy(point: Point<Points>) -> [f32; 2] {
    [point.x.0, point.y.0]
}

fn moved(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    [to[0] - from[0], to[1] - from[1]]
}

/// What a drag with the first button does: it turns the view with a modifier, as another button
fn drag_with(keys: &nsh_core::keymap::Modifiers) -> Drag {
    match keys.shift || keys.ctrl || keys.cmd {
        true => Drag::Turn,
        false => Drag::Pan,
    }
}

pub fn map(map: &Rc<Map>) -> View {
    let (credits, chosen) = (map.credits, map.chosen);
    view()
        .flex_1()
        .overflow_hidden()
        .bg(rgb(0x131417))
        .child(surface(map))
        .child(over::over(map))
        .child(
            text(move || credits.get())
                .absolute()
                .right(px(8.0))
                .bottom(px(3.0))
                .number_of_lines(1u32)
                .text_size(px(10.0))
                .line_height(px(13.0))
                .text_color(move || chosen.ink().opacity(0.8)),
        )
}

/// The GPU view, and the user's moves on it
fn surface(map: &Rc<Map>) -> View {
    let shown = map.shown.clone();
    let (sized, wheel, pinch, hovered) = (map.clone(), map.clone(), map.clone(), map.clone());
    let (grabbed, dragged, released) = (map.clone(), map.clone(), map.clone());
    // Whether the first button is followed as the responder
    let held = Rc::new(Cell::new(false));
    let (taken, left, lost) = (held.clone(), held.clone(), held.clone());
    // Where the pointer was at the last event of a drag, with another button than the first
    let turned = Cell::new(None::<[f32; 2]>);
    // How far a drag with the first button went at its last event, and when the last one began
    let went = Rc::new(Cell::new([0.0_f32; 2]));
    let before = went.clone();
    let pressed = Cell::new(f64::NEG_INFINITY);
    view()
        .test_id("map")
        .absolute()
        .inset_0()
        .on_layout(move |bounds: &Bounds<Points>| {
            sized.viewport.set(Viewport {
                origin: [0.0; 2],
                size: [bounds.size.width.0, bounds.size.height.0],
                scale: pixel_ratio(),
            });
            sized.size.set((bounds.size.width.0, bounds.size.height.0));
            sized.player.request_frame();
        })
        .on_wheel(move |event: &WheelEvent| {
            let by = event.delta.points(px(WHEEL_LINE)).y.0;
            wheel.zoom((by * WHEEL_ZOOM).exp(), event.position);
        })
        .on_pinch(move |event: &PinchEvent| {
            pinch.zoom(1.0 / (1.0 + event.delta.0).max(0.1), event.position);
        })
        .on_mouse_move(move |event: &MouseEvent| {
            let at = xy(event.position);
            hovered.gestures.borrow_mut().pointer = Some(at);
            let turning = turned.get();
            let turns = match event.pressed_button {
                Some(MouseButton::Right | MouseButton::Middle) => true,
                // On macOS a press with Control is one of the second button, which no responder
                // hears, but its drag is told as one of the first
                Some(MouseButton::Left) => {
                    !held.get() && (event.modifiers.ctrl || turning.is_some())
                }
                _ => false,
            };
            let last = turned.replace(turns.then_some(at));
            if let (true, Some(last)) = (turns, last) {
                hovered.drag(Drag::Turn, moved(last, at));
            }
        })
        // As the responder it hears the drag to its end, out of the view too
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            taken.set(true);
            went.set([0.0; 2]);
            let last = pressed.replace(event.timestamp);
            if event.timestamp - last < DOUBLE_CLICK {
                grabbed.gesture(|gestures| gestures.double_click = true);
            }
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = xy(event.gesture.delta);
            let last = before.replace(by);
            dragged.drag(drag_with(&event.modifiers), moved(last, by));
        })
        .on_responder_terminate(move |_: &ResponderEvent| lost.set(false))
        .on_responder_release(move |_: &ResponderEvent| {
            left.set(false);
            released.gesture(|gestures| gestures.released = true);
        })
        .child(
            gpu_view()
                .renderer(move || MapRenderer::new(shown.clone()))
                .size_full(),
        )
}
