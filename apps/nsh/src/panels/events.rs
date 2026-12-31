//! What happened in the flight, in the order of time.

use std::rc::Rc;

use dronerefly_flight_display::events::text as text_of;
use dronerefly_flight_display::format::clock;
use dronerefly_model::{Event, EventKind, Severity};
use nsh_core::element::{List, list as virtual_list};
use nsh_core::prelude::*;

use crate::icons;
use crate::look::{self, Clicked, ERROR, WARNING, mono};
use crate::phone::is_phone;
use crate::player::Player;
use crate::settings::units;

const ROW: f32 = 30.0;
/// The same under a finger
const TALL: f32 = 44.0;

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

pub fn events(player: &Rc<Player>) -> List {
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
    effect(move || {
        // In the middle again once it has another height
        height.get();
        if let Some(current) = current.get() {
            list.scroll_to_index(current as u32, percentage(0.5), px(0.0), false);
        }
    });
    let player = player.clone();
    let on_phone = untracked(is_phone);
    let count = player.flight.events().len();
    // Some logs repeat their warnings thousands of times: only the rows in sight are made
    virtual_list(
        move || count,
        move |at| {
            let of = player.clone();
            let shown = computed(move || of.flight.events().get(at.index()).cloned());
            let time = move || shown.with(|event| event.as_ref().map(|event| event.t));
            let ink = move || shown.with(|event| event.as_ref().and_then(alert));
            let sign = move || shown.with(|event| event.as_ref().map_or(icons::INFO, icon_of));
            let told =
                move || shown.with(|event| event.as_ref().map(|event| text_of(event, units())));
            let pressed = player.clone();
            view()
                .flex_row()
                .items_center()
                .flex_none()
                // Too narrow for most of them: they take the lines they need
                .when(on_phone, |v| v.min_h(px(TALL)).py(px(8.0)))
                .when(!on_phone, |v| v.h(px(ROW)))
                .px(px(14.0))
                .gap(px(8.0))
                .hover(|s| s.bg(look::hover()))
                .style_when(
                    move || current.get() == Some(at.index()),
                    |s| s.bg(look::picked()),
                )
                .on_click(move || {
                    if let Some(t) = untracked(time) {
                        pressed.go(t);
                    }
                })
                .child(
                    mono(move || SharedString::from(time().map(clock).unwrap_or_default()))
                        .w(px(42.0))
                        .flex_none()
                        .text_color(look::ink_3()),
                )
                .child(
                    icons::icon_of(sign)
                        .size(px(14.0))
                        .flex_none()
                        .text_color(move || color(ink().unwrap_or(look::ink_3()))),
                )
                .child({
                    let told = text(move || SharedString::from(told().unwrap_or_default()));
                    match on_phone {
                        true => told.flex_1(),
                        false => told.flex_1().number_of_lines(1u32).truncate(),
                    }
                })
        },
    )
    .element_ref(&list)
    .estimated_item_size(px(if on_phone { TALL } else { ROW }))
    .flex_1()
    .on_layout(move |b: &Bounds<Points>| height.set(b.size.height.0))
}
