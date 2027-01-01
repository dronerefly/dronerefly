//! The attitude of the aircraft, beside how far its camera looks down.

use std::rc::Rc;

use dronerefly_flight_drawing::attitude::draw;
use nsh_core::prelude::*;

use super::canvas::drawn;
use crate::player::Player;

pub fn attitude(player: &Rc<Player>) -> View {
    let player = player.clone();
    drawn(move |w, h| draw(&player.read(), player.read_at(), w, h))
}
