//! The states of the flight as lanes along the time.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_drawing::states::{across, cursor, draw, heights};
use nsh_core::prelude::*;
use nsh_core::{PointerType, TouchEvent, TouchPhase};

use super::canvas::drawn;
use super::moves_time_or;
use crate::player::Player;

pub fn states(player: &Rc<Player>) -> View {
    let (base, over, of) = (player.clone(), player.clone(), player.clone());
    let (width, tall) = (signal(0.0_f32), signal(0.0_f32));
    // How far the lanes are scrolled
    let down = signal(0.0_f32);
    let count = player.curves().lanes.len();
    let area = view()
        .flex_1()
        .test_id("lanes")
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| {
            width.set(b.size.width.0);
            tall.set(b.size.height.0);
        })
        .child(drawn(move |w, h| {
            let across = across(w, base.range.get());
            draw(&base.curves().lanes, across, w, h, down.get())
        }))
        .child(
            drawn(move |w, h| {
                let across = across(w, over.range.get());
                cursor(across, h, over.playhead.get(), over.pointed.get())
            })
            .pointer_events(PointerEvents::None),
        );
    let across = move || across(width.get_untracked(), of.range.get());
    let drawn = moves_time_or(area, player, across, move |event| {
        let (_, most) = heights(count, tall.get_untracked());
        let by = event.delta.points(px(20.0));
        let zooms = event.modifiers.ctrl || event.modifiers.cmd;
        if most == 0.0 || zooms || by.x.0.abs() > by.y.0.abs() {
            return false;
        }
        // From where it is drawn: the panel may be higher since
        let now = down.get_untracked().min(most);
        down.set((now + by.y.0).clamp(0.0, most));
        true
    });
    // A finger scrolls them too, there is no wheel
    let last = Cell::new(None::<f32>);
    view()
        .flex_1()
        .on_touch(move |event: &TouchEvent| {
            let at = match (event.phase, event.points.as_slice()) {
                (TouchPhase::Start | TouchPhase::Move, [point])
                    if point.pointer_type == PointerType::Touch =>
                {
                    Some(point.page.y.0)
                }
                _ => None,
            };
            let (_, most) = heights(count, tall.get_untracked());
            if let (Some(before), Some(now)) = (last.replace(at), at)
                && most > 0.0
            {
                let from = down.get_untracked().min(most);
                down.set((from + before - now).clamp(0.0, most));
            }
        })
        .child(drawn)
}
