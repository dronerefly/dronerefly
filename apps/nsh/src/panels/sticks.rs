//! The two sticks of the remote controller.

use std::rc::Rc;

use dronerefly_flight_drawing::sticks::draw;
use nsh_core::prelude::*;

use super::canvas::drawn;
use crate::player::Player;
use crate::settings::settings;

pub fn sticks(player: &Rc<Player>) -> View {
    let player = player.clone();
    drawn(move |w, h| {
        let mode = settings().sticks.get();
        draw(&player.flight, mode, player.read_at(), w, h)
    })
}
