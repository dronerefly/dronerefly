//! The time of the flight, whole, whatever the charts show: where it is played from.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_flight_display::{Hue, Shade};
use dronerefly_model::Channel;
use dronerefly_session::Direction;
use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::prelude::*;

use crate::icons::{self, icon_of};
use crate::look::{self, ACCENT, CONTENT, Clicked, icon_button, line, pressed_icon};
use crate::panels::events::alert;
use crate::panels::states::strip;
use crate::panels::{Across, painted, rect, segment};
use crate::player::{Player, SPEEDS};

const TALL: f32 = 92.0;
const SHORT: f32 = 40.0;
const CONTROLS: f32 = 248.0;
const EDGE: f32 = 12.0;
/// The room of the button that makes it small, before the others
const FOLD: f32 = 28.0;
/// How near an end of the time shown is grabbed
const GRIP: f32 = 7.0;
/// Points of the profile of the flight
const PROFILE: usize = 400;

/// `1×`, `0.25×`
fn speed_text(speed: f64) -> String {
    format!("{speed}×")
}

pub fn timebar(player: &Rc<Player>, short: Signal<bool>) -> View {
    view()
        .flex_row()
        .flex_none()
        .h(move || px(if short.get() { SHORT } else { TALL }))
        .border_t_1()
        .border_color(line())
        .child(controls(player, short))
        .child(track(player, short))
}

fn controls(player: &Rc<Player>, short: Signal<bool>) -> View {
    let of = player.clone();
    let time = computed(move || clock(of.playhead.get()));
    let end = clock(player.flight.end());
    let (speed, playing) = (player.speed, player.playing);
    let chosen = player.clone();
    let clocks = view()
        .flex_row()
        .items_baseline()
        .gap(px(6.0))
        .style_when(move || !short.get(), |s| s.w_full())
        .child(
            text(move || time.get())
                .font_family(look::MONO)
                .number_of_lines(1u32)
                .text_size(move || px(if short.get() { 13.0 } else { 21.0 })),
        )
        .child(
            look::mono(end)
                .text_color(look::ink_3())
                .style_when(move || short.get(), |s| s.hidden()),
        )
        .child(view().flex_1())
        .child(
            view()
                .h(px(24.0))
                .px(px(7.0))
                .justify_center()
                .rounded(px(look::RADIUS))
                .hover(|s| s.bg(look::on()))
                .label("Speed")
                .style_when(move || short.get(), |s| s.hidden())
                .on_click(move || {
                    let items = SPEEDS.map(|speed| {
                        let player = chosen.clone();
                        MenuItem::new(speed_text(speed))
                            .checked(player.speed.get_untracked() == speed)
                            .on_select(move || player.set_speed(speed))
                    });
                    drop(popup_menu(items.into()));
                })
                .child(look::mono(move || speed_text(speed.get()))),
        );
    let act = |act: fn(&Rc<Player>)| {
        let player = player.clone();
        move || act(&player)
    };
    let play = view()
        .w(px(40.0))
        .h(px(30.0))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(look::RADIUS))
        .bg(ACCENT)
        .hover(|s| s.opacity(0.9))
        .label(move || SharedString::from(if playing.get() { "Pause" } else { "Play" }))
        .test_id("play")
        .on_click(act(Player::toggle))
        .child(
            icon_of(move || {
                if playing.get() {
                    icons::PAUSE
                } else {
                    icons::PLAY
                }
            })
            .size(px(16.0))
            .text_color(rgb(0xffffff)),
        );
    let folds = icon_of(move || {
        if short.get() {
            icons::UNFOLD
        } else {
            icons::FOLD
        }
    });
    // At the same place whether the timeline is small or not, by the corner that doesn't move
    let fold = pressed_icon(folds, "Small timeline", move || {
        short.update(|short| *short = !*short);
    })
    .absolute()
    .left(px(8.0))
    .bottom(px(5.0));
    let buttons = view()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .style_when(move || !short.get(), |s| s.ml(px(FOLD)))
        .child(icon_button(
            icons::PREVIOUS,
            "Previous event",
            act(|p| p.step(Direction::Previous)),
        ))
        .child(
            icon_button(icons::BACK, "10 s back", act(|p| p.skip(-10.0)))
                .style_when(move || short.get(), |s| s.hidden()),
        )
        .child(play)
        .child(
            icon_button(icons::FORWARD, "10 s on", act(|p| p.skip(10.0)))
                .style_when(move || short.get(), |s| s.hidden()),
        )
        .child(icon_button(
            icons::NEXT,
            "Next event",
            act(|p| p.step(Direction::Next)),
        ));
    view()
        .w(px(CONTROLS))
        .flex_none()
        .px(px(12.0))
        .border_r_1()
        .border_color(line())
        .style_when(
            move || short.get(),
            |s| {
                s.flex_row()
                    .items_center()
                    .justify_between()
                    .pl(px(12.0 + FOLD))
            },
        )
        .style_when(
            move || !short.get(),
            |s| s.justify_between().pt(px(11.0)).pb(px(5.0)),
        )
        .child(fold)
        .child(clocks)
        .child(buttons)
}

#[derive(Clone, Copy)]
enum Grabbed {
    Playhead,
    From,
    To,
}

/// The modes, the height and the events of the flight from its start to its end
fn track(player: &Rc<Player>, short: Signal<bool>) -> View {
    let width = signal(0.0_f32);
    let end = player.flight.end();
    let whole = move |w: f32| Across {
        left: EDGE,
        right: (w - EDGE).max(EDGE + 1.0),
        from: 0.0,
        to: end,
    };
    let profile: Rc<Vec<[f64; 2]>> = Rc::new(profile(player));
    let (base, shaped) = (player.clone(), profile.clone());
    let over = player.clone();
    let (grab, drag) = (player.clone(), player.clone());
    let grabbed = Rc::new(Cell::new(Grabbed::Playhead));
    let held = grabbed.clone();
    view()
        .test_id("timeline")
        .flex_1()
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            let across = whole(width.get_untracked());
            let x = event.location.x.0;
            let (from, to) = grab.range.get_untracked();
            let near = |t: f64| (across.x(t) - x).abs() < GRIP;
            let zoomed = to - from < end - 0.5;
            grabbed.set(match zoomed {
                true if near(from) => Grabbed::From,
                true if near(to) => Grabbed::To,
                _ => {
                    grab.go(across.t(x));
                    Grabbed::Playhead
                }
            });
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let t = whole(width.get_untracked()).t(event.location.x.0);
            let (from, to) = drag.range.get_untracked();
            match held.get() {
                Grabbed::Playhead => drag.go(t),
                Grabbed::From => drag.show(t.clamp(0.0, to - 2.0), to),
                Grabbed::To => drag.show(from, t.clamp(from + 2.0, end)),
            }
        })
        .child(painted(move |w, h| {
            still(&base, &shaped, whole(w), h, short.get())
        }))
        .child(
            painted(move |w, h| moving(&over, &profile, whole(w), h, short.get()))
                .pointer_events(PointerEvents::None),
        )
}

/// The height along the flight, from 0 to 1 of the highest
fn profile(player: &Player) -> Vec<[f64; 2]> {
    let channel = [Channel::HeightAboveTakeoff, Channel::AltitudeMsl]
        .into_iter()
        .find(|channel| player.curves().has(*channel));
    let Some(channel) = channel else {
        return Vec::new();
    };
    let points: Vec<[f64; 2]> = player
        .curves()
        .runs(channel, 0.0, player.flight.end(), PROFILE)
        .flatten()
        .collect();
    let heights = points.iter().map(|point| point[1]);
    let low = heights.clone().fold(f64::INFINITY, f64::min);
    let high = heights.fold(f64::NEG_INFINITY, f64::max);
    let share = |v: f64| (v - low) / (high - low).max(1.0);
    points.iter().map(|[t, v]| [*t, share(*v)]).collect()
}

/// Where the profile stands: under the modes, over the events
fn rows(h: f32, short: bool) -> (f32, f32) {
    match short {
        true => (6.0, h - 8.0),
        false => (26.0, h - 18.0),
    }
}

fn shape(
    mut p: Painter,
    profile: &[[f64; 2]],
    across: Across,
    (top, bottom): (f32, f32),
) -> Painter {
    let (Some(first), Some(last)) = (profile.first(), profile.last()) else {
        return p;
    };
    p = p.begin_path().move_to(across.x(first[0]), bottom);
    for [t, share] in profile {
        p = p.line_to(across.x(*t), bottom - (bottom - top) * *share as f32);
    }
    p.line_to(across.x(last[0]), bottom).close_path().fill()
}

fn still(player: &Player, profile: &[[f64; 2]], across: Across, h: f32, short: bool) -> Painter {
    let mut p = Painter::new().text_baseline(CanvasTextBaseline::Middle);
    let (top, bottom) = rows(h, short);
    if !short {
        for mode in &player.curves().modes {
            let (from, to) = (across.x(mode.from), across.x(mode.to));
            let shade = mode.shade.unwrap_or(Shade::Normal);
            let ink = look::state(shade, &mode.label);
            p = strip(p, [from, 6.0, to - from, 14.0], color(ink), &mode.label);
        }
    }
    let gray = color(look::hue(Hue::Gray));
    p = shape(
        p.fill_color(gray.opacity(0.3)),
        profile,
        across,
        (top, bottom),
    );
    p = p.stroke_color(color(line())).line_width(1.0);
    p = segment(p, [across.left, bottom + 0.5], [across.right, bottom + 0.5]);
    if short {
        return p;
    }
    // The warnings over the others
    let (warned, others): (Vec<_>, Vec<_>) = player
        .flight
        .events()
        .iter()
        .partition(|event| alert(event).is_some());
    p = p.stroke_color(color(look::ink_3()));
    for event in others {
        let x = across.x(event.t);
        p = segment(p, [x, h - 14.0], [x, h - 6.0]);
    }
    for event in warned {
        let x = across.x(event.t);
        p = p
            .fill_color(color(alert(event).unwrap_or(look::WARNING)))
            .begin_path()
            .move_to(x, h - 15.0)
            .line_to(x + 4.5, h - 6.5)
            .line_to(x - 4.5, h - 6.5)
            .close_path()
            .fill();
    }
    p
}

fn moving(player: &Player, profile: &[[f64; 2]], across: Across, h: f32, short: bool) -> Painter {
    let (top, bottom) = rows(h, short);
    let x = across.x(player.playhead.get());
    let mut p = Painter::new()
        .save()
        .begin_path()
        .rect(rect(0.0, 0.0, x, h))
        .clip()
        .fill_color(color(ACCENT).opacity(0.38));
    p = shape(p, profile, across, (top, bottom)).restore();
    if player.is_zoomed() {
        let (from, to) = player.range.get();
        let (from, to) = (across.x(from), across.x(to));
        let frame = rect(from, top - 3.0, to - from, bottom - top + 5.0);
        p = p
            .begin_path()
            .round_rect(frame, px(4.0))
            .fill_color(color(ACCENT).opacity(0.1))
            .fill()
            .stroke_color(color(ACCENT).opacity(0.8))
            .line_width(1.0)
            .stroke()
            .fill_color(color(ACCENT));
        for x in [from, to] {
            let middle = (top + bottom) / 2.0;
            p = p
                .begin_path()
                .round_rect(rect(x - 2.0, middle - 9.0, 4.0, 18.0), px(2.0))
                .fill();
        }
    }
    if let Some(t) = player.pointed.get() {
        let x = across.x(t);
        p = p.stroke_color(color(look::ink_3())).line_width(1.0);
        p = segment(p, [x, top], [x, bottom]);
    }
    p = p.stroke_color(color(CONTENT)).line_width(4.0);
    p = segment(p, [x, 2.0], [x, h]);
    p = p.stroke_color(color(ACCENT)).line_width(2.0);
    p = segment(p, [x, 2.0], [x, h]);
    p.fill_color(color(ACCENT))
        .begin_path()
        .round_rect(rect(x - 4.5, 0.0, 9.0, 8.0), px(2.5))
        .fill()
}
