//! The aircraft around the drone, over the map.

use std::rc::Rc;

use dronerefly_flight_drawing::map::traffic::draw;
use nsh_core::prelude::*;

use super::Map;
use crate::panels::canvas::drawn;
use crate::settings::units;

pub fn traffic(map: &Rc<Map>) -> View {
    let around = map.around;
    drawn(move |w, h| around.with(|around| draw(around, units(), w, h)))
        .pointer_events(PointerEvents::None)
}
