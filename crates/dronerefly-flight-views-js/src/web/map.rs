//! The map in a canvas: its scene, what lies over it, and what the hands do on both.

use dronerefly_flight_drawing::map::choices::Choices;
use dronerefly_flight_drawing::map::hands::{wheeled, Moves, Pair};
use dronerefly_flight_drawing::map::hud::{Button, Hit, Hud, Laid, Menu, Page};
use dronerefly_flight_drawing::map::scene::Scene;
use dronerefly_flight_drawing::map::traffic::Spotted;
use dronerefly_flight_drawing::paint::Drawing;
use dronerefly_map::{Drag, Servers, Viewport};
use dronerefly_map_text::{Face, Typeface};
use web_sys::CanvasRenderingContext2d;

use super::gpu::Gpu;
use super::paint::{measure, INTER};
use super::state::State;
use super::tiles::platform;
use super::view::{Down, Pointer, Room};
use super::wake;
use crate::options::{MapState, Options, Wheel};

/// Farther, and nearer, by a press of the buttons
const ZOOM: f32 = 0.6;
/// Points a finger goes before it scrolls a menu
const TOLD: f32 = 6.0;

/// What the pointer holds over the map
struct Held {
    hit: Hit,
    from: [f32; 2],
    /// It scrolls the menu: it chooses nothing
    scrolls: bool,
}

pub struct Map {
    id: u32,
    /// Of the flight of this count: none before the first, nor without a flight
    scene: Option<(u32, Scene)>,
    /// What the scene was last told, as of a change, in a theme
    told: Option<(u32, bool)>,
    has_ground: bool,
    moves: Moves,
    pair: Option<Pair>,
    around: Vec<Spotted>,
    menu: Menu,
    laid: Laid,
    held: Option<Held>,
    pointed: Option<[f32; 2]>,
    pub is_touched: bool,
    last: f64,
}

impl Map {
    pub fn new(id: u32) -> Map {
        Map {
            id,
            scene: None,
            told: None,
            has_ground: false,
            moves: Moves::default(),
            pair: None,
            around: Vec::new(),
            menu: Menu::default(),
            laid: Laid::default(),
            held: None,
            pointed: None,
            is_touched: false,
            last: 0.0,
        }
    }

    pub fn renew(&mut self) {
        self.told = None;
    }

    pub fn scene(&mut self) -> Option<&mut Scene> {
        self.scene.as_mut().map(|(_, scene)| scene)
    }

    /// The scene of the flight open, as its options say
    fn follow(&mut self, state: &State, options: &MapState) -> Option<()> {
        let Some(flight) = state.session.flight() else {
            self.scene = None;
            return None;
        };
        let is_old = self
            .scene
            .as_ref()
            .is_none_or(|(of, _)| *of != state.flights);
        let told = (state.changes, state.is_dark);
        if is_old || self.told != Some(told) {
            self.told = Some(told);
            let choices = Choices {
                camera: options.shown.camera,
                display: options.shown.display.clone(),
                dark: state.is_dark,
                look: options.look,
                servers: Servers {
                    elevation: state.elevation.clone(),
                    ..state.settings.tiles.clone()
                },
                trees: options.trees,
                framing: options.framing,
            };
            match &mut self.scene {
                Some((_, scene)) if !is_old => {
                    if scene.is_flat() == choices.display.three_d {
                        scene.toggle_flat();
                    }
                    scene.choose(choices);
                }
                _ => {
                    let inter = Face::new(INTER).axis(*b"wght", 400.0);
                    let lettering = Typeface::new(vec![inter]);
                    let scene = Scene::new(flight, platform(self.id), lettering, choices);
                    self.scene = Some((state.flights, scene));
                    self.has_ground = false;
                }
            }
        }
        if let (false, Some(ground)) = (self.has_ground, state.session.ground()) {
            self.scene()?.set_ground(ground);
            self.has_ground = true;
        }
        Some(())
    }

    /// Draws the land, and gives what lies over it
    pub fn draw(
        &mut self,
        c: &CanvasRenderingContext2d,
        gpu: &mut Gpu,
        state: &State,
        options: &MapState,
        (room, now): (Room, f64),
    ) -> Drawing {
        self.laid = Laid::default();
        if self.follow(state, options).is_none() {
            return Drawing::default();
        }
        let dt = ((now - self.last) / 1000.0).clamp(0.0, 0.1);
        self.last = now;
        let gestures = self.moves.take(now / 1000.0, dt as f32);
        let viewport = Viewport {
            origin: [0.0; 2],
            size: room.size,
            scale: room.density,
        };
        let t = state.session.playhead();
        let (Some((_, scene)), Some(read)) = (&mut self.scene, state.read()) else {
            return Drawing::default();
        };
        let Some(drawing) = scene.frame(&gestures, &viewport, t) else {
            return Drawing::default();
        };
        let image = gpu.draw(self.id, &drawing);
        let is_drawn = image.is_some_and(|image| {
            let _ = c.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
            c.draw_image_with_offscreen_canvas(image, 0.0, 0.0).is_ok()
        });
        if drawing.again || !is_drawn {
            wake::ask(self.id, 0.0);
        }
        self.around = drawing.around;
        let hud = Hud {
            read: &read,
            t,
            size: (room.size[0], room.size[1]),
            scene,
            shown: &options.shown,
            controls: options.controls,
            sticks: state.settings.stick_mode,
            around: &self.around,
            menu: self.menu,
            pointed: self.pointed,
            touched: self.is_touched,
        };
        self.laid = hud.lay(&|font, text| measure(c, font, text));
        std::mem::take(&mut self.laid.drawing)
    }

    pub fn press(&mut self, down: &Down, pointer: &Pointer) {
        self.is_touched = pointer.is_touch;
        if let Some(two) = down.two() {
            self.held = None;
            self.pair = Some(Pair::new(two));
            return;
        }
        let hit = self.laid.at(pointer.at);
        self.held = hit.map(|hit| Held {
            hit,
            from: pointer.at,
            scrolls: false,
        });
        if hit.is_none() {
            self.menu.close();
            self.moves.press(pointer.time);
        }
    }

    pub fn go(
        &mut self,
        down: &Down,
        options: &Options,
        pointer: &Pointer,
        was: Option<[f32; 2]>,
    ) -> Option<&'static str> {
        if !pointer.is_touch {
            self.is_touched = false;
            self.pointed = Some(pointer.at);
            self.moves.point(Some(pointer.at));
        }
        let Some(was) = was else {
            return Some(match self.laid.at(pointer.at) {
                Some(Hit::Button(_) | Hit::Row(_)) => "pointer",
                _ => "default",
            });
        };
        let by = [pointer.at[0] - was[0], pointer.at[1] - was[1]];
        if let Some(held) = &mut self.held {
            let is_in_menu = !matches!(held.hit, Hit::Button(_));
            let is_far = (pointer.at[1] - held.from[1]).abs() > TOLD;
            if pointer.is_touch && is_in_menu && (held.scrolls || is_far) {
                held.scrolls = true;
                self.menu.scroll(-by[1], &self.laid);
            }
            return None;
        }
        if let Some(two) = down.two() {
            let camera = match options {
                Options::Map(of, _) => of.shown.camera,
                _ => return None,
            };
            let does = self.pair.as_mut().and_then(|pair| pair.go(two));
            if let Some(does) = does {
                self.moves.follow(does, camera);
            }
        } else if !down.were_two {
            // A finger alone is the page's, unless the map has all of them
            if !pointer.is_touch || options.wheel() == Wheel::Always {
                let kind = if pointer.turns { Drag::Turn } else { Drag::Pan };
                self.moves.drag(kind, by);
            }
        }
        None
    }

    pub fn lift(
        &mut self,
        down: &Down,
        options: &mut Options,
        pointer: &Pointer,
        is_cancelled: bool,
    ) -> bool {
        if pointer.is_touch {
            self.pointed = None;
        }
        if let Some(held) = self.held.take() {
            let is_still = !held.scrolls && self.laid.at(pointer.at) == Some(held.hit);
            return match options {
                Options::Map(of, _) if is_still && !is_cancelled => self.act(held.hit, of),
                _ => false,
            };
        }
        if !down.all.is_empty() || !down.were_two {
            self.pair = None;
            self.moves.release();
        }
        false
    }

    /// Does what was pressed: whether the options changed
    fn act(&mut self, hit: Hit, options: &mut MapState) -> bool {
        let Some((_, scene)) = &mut self.scene else {
            return false;
        };
        let button = match hit {
            Hit::Menu => return false,
            Hit::Row(pick) => {
                let before = options.shown.clone();
                pick.apply(&mut self.menu, &mut options.shown);
                self.told = None;
                return options.shown != before;
            }
            Hit::Button(button) => button,
        };
        match button {
            Button::ZoomIn => scene.zoom(ZOOM),
            Button::ZoomOut => scene.zoom(1.0 / ZOOM),
            Button::Fit => scene.fit(),
            Button::North => scene.face_north(),
            Button::Camera => self.menu.toggle(Page::Camera),
            Button::Layers => self.menu.toggle(Page::Layers),
            Button::Dimension => {
                let display = &mut options.shown.display;
                display.three_d = !display.three_d;
                self.told = None;
                return true;
            }
        }
        false
    }

    pub fn leave(&mut self) {
        self.pointed = None;
        self.moves.point(None);
    }

    pub fn wheel(&mut self, at: [f32; 2], by: f32, ctrl: bool, zooms: bool) -> bool {
        if self.scene.is_none() {
            return false;
        }
        if matches!(self.laid.at(at), Some(Hit::Menu | Hit::Row(_))) {
            self.menu.scroll(by, &self.laid);
            return true;
        }
        if zooms {
            self.moves.zoom(wheeled(by, ctrl), Some(at));
        }
        zooms
    }

    pub fn escape(&mut self) -> bool {
        let was_open = self.menu.is_open();
        self.menu.close();
        was_open
    }
}
