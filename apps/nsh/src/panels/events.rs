//! What happened in the flight, in the order of time.

use std::rc::Rc;

use dronerefly_flight_display::events::text as text_of;
use dronerefly_flight_display::format::clock;
use dronerefly_model::{Event, EventKind, Severity};
use nsh_core::prelude::*;

use crate::icons::{self, icon};
use crate::look::{self, Clicked, ERROR, WARNING, mono};
use crate::player::Player;
use crate::settings::units;

const ROW: f32 = 30.0;

/// The color of what calls for attention
pub fn alert(event: &Event) -> Option<AdaptiveColor> {
    match event.severity {
        Severity::Critical => Some(ERROR),
        Severity::Warning => Some(WARNING),
        _ => None,
    }
}

fn icon_of(event: &Event) -> &'static str {
    match event.kind {
        _ if alert(event).is_some() => icons::WARNING,
        EventKind::Photo | EventKind::Snapshot => icons::PHOTO,
        EventKind::VideoStart | EventKind::VideoStop => icons::VIDEO,
        EventKind::Takeoff => icons::TAKEOFF,
        EventKind::Landing => icons::LANDING,
        EventKind::LowBattery | EventKind::CriticalBattery | EventKind::BatteryLevel => {
            icons::BATTERY
        }
        EventKind::FlightMode => icons::MODE,
        EventKind::Farthest => icons::FARTHEST,
        _ => icons::INFO,
    }
}

pub fn events(player: &Rc<Player>) -> Scroll {
    let height = signal(0.0_f32);
    let of = player.clone();
    // The last one there was at the playhead
    let current = computed(move || {
        let t = of.playhead.get() + 1e-3;
        of.flight
            .events()
            .partition_point(|e| e.t <= t)
            .checked_sub(1)
    });
    let list = element_ref();
    let scrolled = list;
    effect(move || {
        let Some(current) = current.get() else { return };
        let middle = (height.get() - ROW) / 2.0;
        let top = (current as f32 * ROW - middle).max(0.0);
        scrolled.scroll_to(point(px(0.0), px(top)), false);
    });
    let rows = player
        .flight
        .events()
        .iter()
        .enumerate()
        .map(|(index, event)| {
            let (player, t) = (player.clone(), event.t);
            let ink = alert(event).unwrap_or(look::ink_3());
            view()
                .flex_row()
                .items_center()
                .h(px(ROW))
                .flex_none()
                .px(px(14.0))
                .gap(px(8.0))
                .hover(|s| s.bg(look::hover()))
                .style_when(
                    move || current.get() == Some(index),
                    |s| s.bg(look::picked()),
                )
                .on_click(move || player.go(t))
                .child(
                    mono(clock(t))
                        .w(px(42.0))
                        .flex_none()
                        .text_color(look::ink_3()),
                )
                .child(
                    icon(icon_of(event))
                        .size(px(14.0))
                        .flex_none()
                        .text_color(ink),
                )
                .child(
                    text(text_of(event, units()))
                        .flex_1()
                        .number_of_lines(1u32)
                        .truncate(),
                )
        });
    scroll()
        .element_ref(&list)
        .flex_1()
        .on_layout(move |b: &Bounds<Points>| height.set(b.size.height.0))
        .children(rows)
}
