//! The obstacles around the aircraft.

use std::rc::Rc;

use dronerefly_flight_drawing::proximity::draw;
use nsh_core::prelude::*;

use super::canvas::drawn;
use crate::player::Player;
use crate::settings::units;

pub fn proximity(player: &Rc<Player>) -> View {
    let player = player.clone();
    drawn(move |w, h| draw(&player.flight, units(), player.read_at(), w, h))
}
