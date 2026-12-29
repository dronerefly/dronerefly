//! The map of the flight: its GPU view, the user's moves on it, and what lies over it.

mod renderer;
mod scene;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::Units;
use dronerefly_flight_display::format::number;
use dronerefly_map::{Drag, Gestures, Viewport};
use dronerefly_model::Channel;
use nsh_core::prelude::*;
use nsh_gpu::GpuViewExt;
use web_time::Instant;

use self::renderer::{MapRenderer, Shown};
use self::scene::Scene;
use crate::look::{self, button};
use crate::player::Player;
use crate::tiles::{Bell, Host};

/// Points of a line of a wheel that turns by lines
const WHEEL_LINE: f32 = 20.0;
/// How much farther the view goes for a point of the wheel, as a power of e
const WHEEL_ZOOM: f32 = 0.002;
/// Milliseconds between the two presses of a double click, at most
const DOUBLE_CLICK: f64 = 300.0;

/// What the map keeps between its frames
struct Map {
    scene: RefCell<Scene>,
    shown: Arc<Shown>,
    /// The user's moves since the last frame
    gestures: RefCell<Gestures>,
    viewport: Cell<Viewport>,
    /// Whom the tiles shown are owed to: some only once they came
    credits: Signal<String>,
    player: Rc<Player>,
    made: Instant,
}

impl Map {
    fn new(player: &Rc<Player>) -> Rc<Map> {
        let bell = Arc::new(Bell::default());
        let map = Rc::new(Map {
            scene: RefCell::new(Scene::new(&player.flight, Host::shared(bell.clone()))),
            shown: Arc::default(),
            gestures: RefCell::default(),
            viewport: Cell::new(Viewport {
                size: [0.0; 2],
                ..Viewport::default()
            }),
            credits: signal(String::new()),
            player: player.clone(),
            made: Instant::now(),
        });
        let drawn = map.clone();
        player.draw(move |dt| drawn.draw(dt));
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
        let credits = self.scene.borrow().credits();
        if self.credits.with_untracked(|shown| *shown != credits) {
            self.credits.set(credits);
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

pub fn map(player: &Rc<Player>) -> View {
    let map = Map::new(player);
    let as_map = signal(false);
    let following = signal(false);
    let credits = map.credits;
    let (land, flat, follow, fit) = (map.clone(), map.clone(), map.clone(), map.clone());
    let buttons = view()
        .absolute()
        .top(px(12.0))
        .right(px(12.0))
        .flex_row()
        .gap_2()
        .child(button(
            "land",
            move || SharedString::from(if as_map.get() { "Satellite" } else { "Map" }),
            move || {
                as_map.update(|on| *on = !*on);
                land.change(|scene| scene.show_map(as_map.get_untracked()));
            },
        ))
        .child(button("flat", "2D / 3D", move || {
            flat.change(Scene::toggle_flat);
        }))
        .child(button(
            "follow",
            move || {
                SharedString::from(if following.get() {
                    "Free camera"
                } else {
                    "Follow"
                })
            },
            move || {
                following.update(|on| *on = !*on);
                follow.change(|scene| scene.follow(following.get_untracked()));
            },
        ))
        .child(button("fit", "Fit", move || fit.change(Scene::fit)));
    view()
        .flex_1()
        .overflow_hidden()
        .bg(rgb(look::BACKGROUND))
        .child(surface(&map))
        .child(figures(player))
        .child(buttons)
        .child(
            text(move || credits.get())
                .absolute()
                .right(px(8.0))
                .bottom(px(4.0))
                .text_xs()
                .text_color(rgb(look::INK).opacity(0.65)),
        )
}

/// The GPU view, and the user's moves on it
fn surface(map: &Rc<Map>) -> View {
    let shown = map.shown.clone();
    let (sized, wheel, pinch, hovered) = (map.clone(), map.clone(), map.clone(), map.clone());
    let (grabbed, dragged, released) = (map.clone(), map.clone(), map.clone());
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
            let turns = matches!(
                event.pressed_button,
                Some(MouseButton::Right | MouseButton::Middle)
            );
            let last = turned.replace(turns.then_some(at));
            if let (true, Some(last)) = (turns, last) {
                hovered.drag(Drag::Turn, moved(last, at));
            }
        })
        // As the responder it hears the drag to its end, out of the view too
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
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
        .on_responder_release(move |_: &ResponderEvent| {
            released.gesture(|gestures| gestures.released = true);
        })
        .child(
            gpu_view()
                .renderer(move || MapRenderer::new(shown.clone()))
                .size_full(),
        )
}

/// The flight's figures at the playhead
fn figures(player: &Rc<Player>) -> View {
    let shown = [
        ("Height", Channel::HeightAboveTakeoff),
        ("Speed", Channel::HorizontalSpeed),
        ("Distance", Channel::DistanceToHome),
    ];
    view()
        .absolute()
        .left(px(12.0))
        .bottom(px(12.0))
        .flex_row()
        .gap(px(20.0))
        .px_4()
        .py_2()
        .rounded(px(10.0))
        .bg(rgb(look::PANEL).opacity(0.85))
        .children(shown.map(|(name, channel)| figure(player, name, channel)))
}

fn figure(player: &Rc<Player>, name: &'static str, channel: Channel) -> View {
    let (flight, playhead) = (player.flight.clone(), player.playhead);
    let (info, units) = (channel.info(), Units::default());
    // The text changes only with what it shows
    let value = computed(move || {
        let value = flight.value_at(channel, playhead.get());
        match value.filter(|value| value.is_finite()) {
            Some(value) => number(
                units.convert(info.quantity, value),
                usize::from(info.precision),
            ),
            None => "–".to_owned(),
        }
    });
    view()
        .gap(px(2.0))
        .child(text(name).text_xs().text_color(rgb(look::INK_FAINT)))
        .child(
            view()
                .flex_row()
                .items_baseline()
                .gap(px(4.0))
                .child(
                    text(move || value.get())
                        .text_size(px(22.0))
                        .tabular_nums()
                        .text_color(rgb(look::INK)),
                )
                .child(
                    text(units.channel_unit(channel))
                        .text_xs()
                        .text_color(rgb(look::INK_FAINT)),
                ),
        )
}
