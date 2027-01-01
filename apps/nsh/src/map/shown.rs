//! What the user has the map of each view show: the same for every flight, kept from one start to
//! the next.

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_drawing::map::choices;
pub use dronerefly_flight_drawing::map::choices::{Display, Layer, Lighting, PathShown, battery};
use dronerefly_model::Channel;
use nsh_core::prelude::*;

use crate::icons;
use crate::player::Player;
use crate::settings::settings;

pub fn has(player: &Player, channel: Channel) -> bool {
    choices::has(player.channels(), channel)
}

/// Whether the flight has a figure
pub fn has_figure(player: &Player, figure: MapValue) -> bool {
    choices::has_figure(player.channels(), figure)
}

pub fn icon_of(layer: Layer) -> &'static str {
    match layer {
        Layer::Camera => icons::CAMERA,
        Layer::Photos => icons::PICTURE,
        Layer::Snapshots => icons::PICTURES,
        Layer::Obstacles => icons::OBSTACLES,
        Layer::Buildings => icons::BUILDING,
        Layer::Traffic => icons::PLANE,
        Layer::Status => icons::STATUS,
        Layer::Battery => icons::BATTERY,
        Layer::Attitude => icons::ATTITUDE,
        Layer::Gimbal => icons::GIMBAL,
        Layer::Sticks => icons::PILOTING,
        Layer::Legend => icons::LEGEND,
    }
}

/// What the map of the view shown has, apart from those of the other views
#[derive(Clone, Copy)]
pub struct Displayed {
    /// The key of the view
    pub view: Signal<String>,
}

impl Displayed {
    /// Something of it, tracked
    pub fn shown<T>(self, read: impl FnOnce(&Display) -> T) -> T {
        self.view.with(|view| {
            settings()
                .displays
                .with(|displays| match displays.get(view) {
                    Some(display) => read(display),
                    None => read(&Display::of(view)),
                })
        })
    }

    pub fn show(self, change: impl FnOnce(&mut Display)) {
        let view = self.view.get_untracked();
        settings().displays.update(|displays| {
            let new = || Display::of(&view);
            change(displays.entry(view.clone()).or_insert_with(new));
        });
    }

    /// Has a view start with what another shows
    pub fn copy(from: &str, to: &str) {
        settings().displays.update(|displays| {
            if let Some(display) = displays.get(from).cloned() {
                displays.insert(to.to_owned(), display);
            } else {
                displays.insert(to.to_owned(), Display::of(from));
            }
        });
    }
}

/// Takes an item off a list, or adds it
pub fn toggle<T: PartialEq>(items: &mut Vec<T>, item: T) {
    match items.iter().position(|other| *other == item) {
        Some(at) => {
            items.remove(at);
        }
        None => items.push(item),
    }
}
