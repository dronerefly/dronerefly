//! The map of the flight: its GPU view, the user's moves on it, and what lies over it.

mod atlas;
mod display;
mod missing;
mod over;
mod renderer;
mod shown;
mod traffic;
mod twist;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_drawing::map::choices::{Camera, Choices, Framing};
use dronerefly_flight_drawing::map::hands::{Moves, Pair, pinched, wheeled};
use dronerefly_flight_drawing::map::scene::{Drawing, Place, Scene};
use dronerefly_flight_drawing::map::traffic::Spotted;
use dronerefly_flight_drawing::over::on_land;
use dronerefly_flight_drawing::paint::{Tint, palette};
use dronerefly_map::{Drag, Language, Viewport};
use dronerefly_map_text::{Face, Typeface};
use nsh_core::prelude::*;
use nsh_core::time::Instant;
use nsh_gpu::GpuViewExt;

pub use self::atlas::{Atlas, atlas};
pub use self::display::button as display_button;
pub use self::over::pane;
use self::renderer::{MapRenderer, Shown};
pub use self::shown::{Display, Displayed};
use crate::fingers::{Fingers, two_fingers};
use crate::panels::canvas::adaptive;
use crate::player::Player;
use crate::settings::settings;
use crate::tiles::{Bell, Host};

pub const INTER: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Variable.ttf");

/// Points of a line of a wheel that turns by lines
const WHEEL_LINE: f32 = 20.0;
/// How far a tap moves, at most
const TAP: f32 = 8.0;

fn choices(camera: Signal<Camera>, display: Displayed) -> Choices {
    let mapbox = settings().mapbox.get();
    Choices {
        camera: camera.get(),
        display: display.shown(Display::clone),
        dark: dark(),
        look: settings().map.get(),
        servers: mapbox.servers(),
        trees: mapbox.has_trees(),
        language: language(),
        framing: Framing::default(),
    }
}

/// That of the system or of the browser, in the letters there is a font for
fn language() -> Language {
    Language::of(locale().as_str()).in_alphabets()
}

/// What the map keeps between its frames
pub struct Map {
    scene: RefCell<Scene>,
    shown: Arc<Shown>,
    /// The user's moves since the last frame
    moves: RefCell<Moves>,
    viewport: Cell<Viewport>,
    camera: Signal<Camera>,
    display: Displayed,
    /// The camera of the views left, and where they were seen from
    left: RefCell<BTreeMap<String, (Camera, Place)>>,
    /// The aircraft around the drone
    around: Signal<Vec<Spotted>>,
    /// The land is a map, by day
    pale: Signal<bool>,
    /// Whom the tiles shown are owed to: some only once they came
    credits: Signal<String>,
    /// Where the camera looks, in radians clockwise from the north
    heading: Signal<f32>,
    flat: Signal<bool>,
    /// The room it has, in points
    size: Signal<(f32, f32)>,
    /// What bars lie over at its top and at its bottom, in points
    pub inset: Signal<(f32, f32)>,
    /// These bars leave it alone: a tap on the map takes them away and back
    pub bare: Signal<bool>,
    /// Two of them on a touch screen
    fingers: Fingers,
    player: Rc<Player>,
    made: Instant,
}

impl Map {
    /// The map of the views, which starts in the one of this key
    pub fn new(player: &Rc<Player>, view: String) -> Rc<Map> {
        let bell = Arc::new(Bell::default());
        let camera = signal(Camera::Free);
        let display = Displayed { view: signal(view) };
        let host = Host::shared(bell.clone());
        let map = Rc::new(Map {
            scene: RefCell::new(Scene::new(
                &player.flight,
                host,
                Typeface::new(vec![Face::new(INTER).axis(*b"wght", 400.0)]),
                untracked(|| choices(camera, display)),
            )),
            shown: Arc::default(),
            moves: RefCell::default(),
            viewport: Cell::new(Viewport {
                size: [0.0; 2],
                ..Viewport::default()
            }),
            camera,
            display,
            left: RefCell::default(),
            around: signal(Vec::new()),
            pale: signal(false),
            credits: signal(String::new()),
            heading: signal(0.0),
            flat: signal(untracked(|| display.shown(|display| !display.three_d))),
            size: signal((0.0, 0.0)),
            inset: signal((0.0, 0.0)),
            bare: signal(false),
            fingers: Fingers::default(),
            player: player.clone(),
            made: Instant::now(),
        });
        let drawn = map.clone();
        player.draw(move |dt| drawn.draw(dt));
        let changed = map.clone();
        effect(move || {
            let choices = choices(changed.camera, changed.display);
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
                bell.due(timer).await;
                player.request_frame();
            }
        });
        map
    }

    /// Goes to another view, as the user left it: its land stays, what it shows is its own
    pub fn turn_to(&self, view: &str) {
        let before = self.display.view.get_untracked();
        if before == view {
            return;
        }
        let place = self.scene.borrow().place();
        let mut left = self.left.borrow_mut();
        left.insert(before, (self.camera.get_untracked(), place));
        let seen = left.get(view).copied();
        drop(left);
        self.display.view.set(view.to_owned());
        let (camera, place) = seen.unwrap_or_else(|| {
            let flat = untracked(|| self.display.shown(|display| !display.three_d));
            (Camera::Free, Place::whole(flat))
        });
        self.flat.set(place.is_flat());
        self.camera.set(camera);
        self.change(|scene| scene.turn_to(place));
    }

    /// Whether the map still moves by itself
    fn draw(&self, dt: f64) -> bool {
        let viewport = self.viewport.get();
        if viewport.size[0] < 1.0 || viewport.size[1] < 1.0 {
            return false;
        }
        let now = self.made.elapsed().as_secs_f64();
        let gestures = self.moves.borrow_mut().take(now, dt as f32);
        let t = self.player.playhead.get_untracked();
        let frame = self.scene.borrow_mut().frame(&gestures, &viewport, t);
        {
            let scene = self.scene.borrow();
            self.credits.set(scene.credits());
            self.heading.set(scene.heading());
            self.pale.set(scene.is_pale());
        }
        // Kept once the user goes from the one to the other, not where someone's eyes look
        let flat = self.scene.borrow().is_flat();
        if flat != self.flat.get_untracked() {
            self.flat.set(flat);
            if matches!(self.camera.get_untracked(), Camera::Free | Camera::Follow) {
                self.display.show(|display| display.three_d = !flat);
            }
        }
        frame.is_some_and(|drawing| {
            let Drawing {
                frame,
                names,
                around,
                again,
            } = drawing;
            self.shown.show(frame, names);
            self.around.set(around);
            again
        })
    }

    /// Of what is right on the land, without glass
    fn ink(&self) -> Tint {
        on_land(self.pale.get())
    }

    fn gesture(&self, change: impl FnOnce(&mut Moves)) {
        change(&mut self.moves.borrow_mut());
        self.player.request_frame();
    }

    fn change(&self, change: impl FnOnce(&mut Scene)) {
        change(&mut self.scene.borrow_mut());
        self.player.request_frame();
    }
}

/// The same for an event of NSH
fn wheel_of(event: &WheelEvent) -> f32 {
    wheeled(event.delta.points(px(WHEEL_LINE)).y.0, event.modifiers.ctrl)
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
    let (credits, inked) = (map.credits, map.clone());
    let (size, inset) = (map.size, map.inset);
    let failed = signal(false);
    view()
        .flex_1()
        .overflow_hidden()
        .bg(rgb(palette::CONTENT[1]))
        .child(surface(map, failed))
        .child(traffic::traffic(map))
        .child(over::over(map))
        .child(
            text(move || credits.get())
                .absolute()
                .right(px(8.0))
                .max_w(move || px((size.get().0 - 16.0).max(0.0)))
                .bottom(move || px(inset.get().1 + 3.0))
                .number_of_lines(1u32)
                .text_size(px(10.0))
                .line_height(px(13.0))
                .text_color(move || adaptive(inked.ink()).opacity(0.8)),
        )
        .child(missing::missing(failed))
}

/// The GPU view, and the user's moves on it
fn surface(map: &Rc<Map>, failed: Signal<bool>) -> View {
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
    let (pinched_by, ended, stopped) = (map.clone(), map.clone(), map.clone());
    let surface = two_fingers(view(), &map.fingers, move |from, _| {
        let (map, mut hands) = (pinched_by.clone(), Pair::new(from));
        Box::new(move |now| {
            if let Some(does) = hands.go(now) {
                let camera = map.camera.get_untracked();
                map.gesture(|moves| moves.follow(does, camera));
            }
        })
    });
    // A window goes to another screen without a change of its size
    let rescaled = map.clone();
    effect(move || {
        let scale = pixel_ratio();
        let viewport = rescaled.viewport.get();
        rescaled.viewport.set(Viewport { scale, ..viewport });
        rescaled.player.request_frame();
    });
    twist::turned_by(surface, map)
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
            wheel.gesture(|moves| moves.zoom(wheel_of(event), Some(xy(event.position))));
        })
        .on_pinch(map.fingers.on_touchpad(move |event: &PinchEvent| {
            pinch.gesture(|moves| moves.zoom(pinched(event.delta.0), Some(xy(event.position))));
        }))
        .on_mouse_move(move |event: &MouseEvent| {
            let at = xy(event.position);
            hovered.moves.borrow_mut().point(Some(at));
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
                hovered.gesture(|moves| moves.drag(Drag::Turn, moved(last, at)));
            }
        })
        // As the responder it hears the drag to its end, out of the view too
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            taken.set(true);
            went.set([0.0; 2]);
            if !grabbed.fingers.are_two() {
                grabbed.gesture(|moves| moves.press(event.timestamp));
            }
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = xy(event.gesture.delta);
            let last = before.replace(by);
            if dragged.fingers.are_two() {
                return;
            }
            let kind = drag_with(&event.modifiers);
            dragged.gesture(|moves| moves.drag(kind, moved(last, by)));
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            lost.set(false);
            stopped.gesture(Moves::release);
        })
        .on_responder_release(move |event: &ResponderEvent| {
            left.set(false);
            let [x, y] = xy(event.gesture.delta);
            if x.hypot(y) < TAP && !ended.fingers.are_two() {
                ended.bare.update(|bare| *bare = !*bare);
            }
            released.gesture(Moves::release);
        })
        .child(
            gpu_view()
                .renderer(move || MapRenderer::new(shown.clone()))
                .on_error(move |_: &GpuViewErrorEvent| failed.set(true))
                .size_full(),
        )
}
