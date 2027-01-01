//! The thrust of each motor, on the aircraft.

use std::rc::Rc;

use dronerefly_flight_drawing::thrust::{draw, rotors};
use nsh_core::prelude::*;

use super::canvas::drawn;
use crate::player::Player;

pub fn thrust(player: &Rc<Player>) -> View {
    let player = player.clone();
    let rotors = rotors(&player.flight);
    drawn(move |w, h| draw(&player.flight, &rotors, player.read_at(), w, h))
}
