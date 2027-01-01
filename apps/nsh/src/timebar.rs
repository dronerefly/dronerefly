//! The time of the flight, whole, whatever the charts show: where it is played from.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;

use dronerefly_flight_display::Hue;
use dronerefly_flight_display::format::clock;
use dronerefly_flight_drawing::paint::{Drawing, Rect, state};
use dronerefly_flight_drawing::states::strip;
use dronerefly_model::LogKind;
use dronerefly_session::Direction;
use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::prelude::*;

use crate::fingers::{Fingers, spread, two_fingers};
use crate::icons::{self, icon, icon_of};
use crate::look::{self, ACCENT, CONTENT, CONTROL, Clicked, icon_button, line, pressed_icon};
use crate::menu::{self, Lead, Row, menu_under};
use crate::panels::canvas::draw;
use crate::panels::events::alert;
use crate::panels::{Across, painted, pinched, rect, segment, wheeled};
use crate::phone::is_phone;
use crate::player::{Player, SPEEDS};
use crate::profile::{self, Profile};
use crate::settings::{Timeline, settings};

/// The least it has when it isn't the small one
const LEAST: f32 = 84.0;
const SHORT: f32 = 40.0;
/// Pulled under this, it becomes the small one
const SNAP: f32 = 62.0;
/// What it leaves to the panels over it
const REST: f32 = 320.0;
/// What its edge is pulled by
const PULL: f32 = 9.0;
/// Milliseconds between the two presses of a double click, at most
const DOUBLE_CLICK: f64 = 300.0;
/// Just what the buttons take
const CONTROLS: f32 = 237.0;
const EDGE: f32 = 12.0;
/// On a phone, upright and on its side
const UPRIGHT: f32 = 48.0;
const LYING: f32 = 40.0;
/// The room of the button that makes it small, before the others
const FOLD: f32 = 26.0;
/// How near an end of the time shown is grabbed
const GRIP: f32 = 7.0;

/// `1×`, `0.25×`
pub fn speed_text(speed: f64) -> String {
    format!("{speed}×")
}

/// The same, short enough for a button: `.25×`
fn speed_sign(speed: f64) -> String {
    speed_text(speed).trim_start_matches('0').to_owned()
}

pub fn timebar(player: &Rc<Player>) -> View {
    let kept = settings().timeline;
    // While its edge is pulled: only what it ends at is kept
    let pulled = signal(None::<Timeline>);
    let size = computed(move || pulled.get().unwrap_or_else(|| kept.get()));
    let short = computed(move || size.get().short);
    let height = move || match short.get() {
        true => SHORT,
        false => tall(size.get()),
    };
    view()
        .flex_row()
        .flex_none()
        .h(move || px(height()))
        .border_t_1()
        .border_color(line())
        .child(controls(player, short))
        .child(track(player, short))
        .child(
            view()
                .flex_none()
                .justify_center()
                .pr(px(8.0))
                .style_when(move || !short.get(), |s| s.hidden())
                .child(rate(player)),
        )
        .child(edge(pulled, height))
}

/// How high it is on a phone, upright or on its side
pub fn height_on_phone(is_lying: bool) -> f32 {
    match is_lying {
        true => LYING,
        false => UPRIGHT,
    }
}

/// On a phone, all on one line
pub fn on_phone(player: &Rc<Player>, is_lying: Memo<bool>) -> View {
    let short = computed(|| true);
    let act = |act: fn(&Rc<Player>)| {
        let player = player.clone();
        move || act(&player)
    };
    let of = player.clone();
    let end = clock(player.flight.end());
    let widest = end.len() as f32 * 8.5;
    let step = |button: View| {
        // Upright, their room is the time's: the events have their panel
        let button = button.size(px(LYING));
        button.style_when(move || !is_lying.get(), |s| s.hidden())
    };
    let play = play(player)
        .w(px(44.0))
        .h_full()
        .child(play_sign(player).size(px(16.0)).text_color(look::INK));
    view()
        .flex_row()
        .items_center()
        .h(move || px(height_on_phone(is_lying.get())))
        .pl(px(4.0))
        .pr(px(4.0))
        .border_t_1()
        .border_color(line())
        .child(step(icon_button(
            icons::PREVIOUS,
            "Previous event",
            act(|p| p.step(Direction::Previous)),
        )))
        .child(play)
        .child(step(icon_button(
            icons::NEXT,
            "Next event",
            act(|p| p.step(Direction::Next)),
        )))
        .child(
            view()
                .flex_row()
                .items_baseline()
                .gap(px(6.0))
                .px(px(8.0))
                .child(
                    text(move || clock(of.playhead.get()))
                        .font_family(look::MONO)
                        .number_of_lines(1u32)
                        .text_size(px(14.0))
                        .min_w(px(widest)),
                )
                .child(look::mono(end).text_color(look::ink_3())),
        )
        .child(track(player, short).h_full())
        .child(rate(player).size(px(LYING)))
}

/// What plays and pauses, whatever it looks like
fn play(player: &Rc<Player>) -> View {
    let (playing, player) = (player.playing, player.clone());
    view()
        .flex_none()
        .items_center()
        .justify_center()
        .label(move || SharedString::from(if playing.get() { "Pause" } else { "Play" }))
        .test_id("play")
        .on_click(move || player.toggle())
}

fn play_sign(player: &Rc<Player>) -> Svg {
    let playing = player.playing;
    icon_of(move || match playing.get() {
        true => icons::PAUSE,
        false => icons::PLAY,
    })
}

fn tall(size: Timeline) -> f32 {
    f32::from(size.height).clamp(LEAST, most())
}

fn most() -> f32 {
    (window().height.0 - REST).max(120.0)
}

/// The edge over it: a drag gives it more room or less, down to the small one, and a double click
/// the room it had at first
fn edge(pulled: Signal<Option<Timeline>>, height: impl Fn() -> f32 + 'static) -> View {
    let kept = settings().timeline;
    let from = Rc::new(Cell::new(0.0_f32));
    let start = from.clone();
    let pressed = Cell::new(f64::NEG_INFINITY);
    let end = move || {
        if let Some(to) = pulled.get_untracked() {
            batch(|| {
                kept.set(to);
                pulled.set(None);
            });
        }
    };
    let held = move || pulled.get().is_some();
    view()
        .test_id("timeline-edge")
        .absolute()
        .left_0()
        .right_0()
        .top(px(-(PULL + 1.0) / 2.0))
        .h(px(PULL))
        .justify_center()
        .group()
        .cursor(Cursor::RowResize)
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            start.set(untracked(&height));
            let last = pressed.replace(event.timestamp);
            if event.timestamp - last < DOUBLE_CLICK {
                kept.set(Timeline::default());
            }
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = event.gesture.delta.y.0;
            if by == 0.0 && pulled.get_untracked().is_none() {
                return;
            }
            let to = from.get() - by;
            let before = kept.get_untracked();
            pulled.set(Some(match to < SNAP {
                // It opens again as high as it was
                true => Timeline {
                    short: true,
                    ..before
                },
                false => Timeline {
                    short: false,
                    height: to.clamp(LEAST, untracked(most)).round() as u16,
                },
            }));
        })
        .on_responder_release(move |_: &ResponderEvent| end())
        .on_responder_terminate(move |_: &ResponderEvent| end())
        .child(
            view()
                .h(px(1.0))
                .group_hover(|s| s.bg(ACCENT))
                .style_when(held, |s| s.bg(ACCENT)),
        )
}

/// How fast it plays
fn rate(player: &Rc<Player>) -> View {
    let (speed, chosen) = (player.speed, player.clone());
    let says = look::mono(move || speed_sign(speed.get()));
    if untracked(is_phone) {
        let button = view()
            .size(px(LYING))
            .items_center()
            .justify_center()
            .child(says.text_size(px(14.0)));
        return menu_under(button, "Speed", false, move || {
            let rows = SPEEDS.map(|of| {
                let player = chosen.clone();
                Row::choice(speed_text(of), speed.get() == of, move || {
                    player.set_speed(of)
                })
            });
            rows.into()
        });
    }
    view()
        .size(px(28.0))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::on()))
        .label("Speed")
        .on_click(move || {
            let items = SPEEDS.map(|speed| {
                let player = chosen.clone();
                MenuItem::new(speed_text(speed))
                    .checked(player.speed.get_untracked() == speed)
                    .on_select(move || player.set_speed(speed))
            });
            drop(popup_menu(items.into()));
        })
        .child(says.text_size(px(11.5)))
}

/// What is drawn along the flight, among what this one has: a state, and a graph under it
fn picks(player: &Rc<Player>) -> View {
    let (profiles, strips) = (settings().profiles, settings().strips);
    let kind = LogKind::of(&player.flight.meta);
    let mut leads = Vec::new();
    if !player.curves().lanes.is_empty() {
        let (of, player) = (player.clone(), player.clone());
        leads.push(Lead {
            name: "State",
            now: Rc::new(move || {
                let lane = strips.with(|picked| profile::lane(&of, picked).map(|lane| lane.name));
                lane.unwrap_or_default().to_owned()
            }),
            rows: Rc::new(move || {
                let shown =
                    strips.with(|picked| profile::lane(&player, picked).map(|lane| lane.channel));
                let lanes = player.curves().lanes.iter();
                let rows = lanes.map(|lane| {
                    let channel = lane.channel;
                    Row::choice(lane.name, shown == Some(channel), move || {
                        strips.update(|picked| {
                            picked.insert(kind, channel.id());
                        });
                    })
                });
                rows.collect()
            }),
        });
    }
    if !Profile::of(player).is_empty() {
        let (of, player) = (player.clone(), player.clone());
        leads.push(Lead {
            name: "Graph",
            now: Rc::new(move || {
                let shown = profiles.with(|picked| Profile::shown(&of, picked));
                shown.map_or("", Profile::name).to_owned()
            }),
            rows: Rc::new(move || {
                let shown = profiles.with(|picked| Profile::shown(&player, picked));
                let has = Profile::of(&player).into_iter();
                let rows = has.map(|profile| {
                    Row::choice(profile.name(), shown == Some(profile), move || {
                        profiles.update(|picked| {
                            picked.insert(kind, profile);
                        });
                    })
                });
                rows.collect()
            }),
        });
    }
    let none = leads.is_empty();
    let button = view()
        .size(px(24.0))
        .items_center()
        .justify_center()
        .child(icon(icons::SETTINGS).size(px(14.0)).text_color(look::INK));
    // Over it: the window ends under the timeline
    menu::leads(button, "Timeline settings", Placement::Top, leads)
        .rounded(px(look::RADIUS))
        .bg(CONTROL)
        .when(none, |v| v.hidden())
}

fn controls(player: &Rc<Player>, short: Memo<bool>) -> View {
    let of = player.clone();
    let time = computed(move || clock(of.playhead.get()));
    let end = clock(player.flight.end());
    // The small one leaves the time the room it takes at the end: the bar beside stays still
    let widest = end.len() as f32 * 8.5;
    let clocks = view()
        .flex_row()
        .items_baseline()
        .gap(px(6.0))
        .child(
            text(move || time.get())
                .font_family(look::MONO)
                .number_of_lines(1u32)
                .text_size(move || px(if short.get() { 14.0 } else { 21.0 }))
                .style_when(move || short.get(), move |s| s.min_w(px(widest))),
        )
        .child(look::mono(end).text_color(look::ink_3()));
    let clocks = view()
        .flex_row()
        .items_center()
        .justify_between()
        .style_when(move || !short.get(), |s| s.w_full())
        .child(clocks)
        .child(picks(player).style_when(move || short.get(), |s| s.hidden()));
    let act = |act: fn(&Rc<Player>)| {
        let player = player.clone();
        move || act(&player)
    };
    let play = play(player)
        .w(px(40.0))
        .h(px(30.0))
        .rounded(px(look::RADIUS))
        .style_when(move || !short.get(), |s| s.bg(ACCENT))
        .hover(move |s| match short.get() {
            true => s.bg(look::on()),
            false => s.opacity(0.9),
        })
        .child(
            play_sign(player)
                .size(px(16.0))
                .text_color(move || match short.get() {
                    true => look::INK,
                    false => AdaptiveColor::rgb(0xffffff, 0xffffff),
                }),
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
        let timeline = settings().timeline;
        timeline.update(|timeline| timeline.short = !timeline.short);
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
            icon_button(icons::BACK, "Back 10 s", act(|p| p.skip(-10.0)))
                .style_when(move || short.get(), |s| s.hidden()),
        )
        .child(play)
        .child(
            icon_button(icons::FORWARD, "Forward 10 s", act(|p| p.skip(10.0)))
                .style_when(move || short.get(), |s| s.hidden()),
        )
        .child(icon_button(
            icons::NEXT,
            "Next event",
            act(|p| p.step(Direction::Next)),
        ))
        .child(rate(player).style_when(move || short.get(), |s| s.hidden()));
    view()
        .flex_none()
        .px(px(12.0))
        .border_color(line())
        .style_when(
            move || short.get(),
            |s| {
                // The time after the buttons
                s.flex_row_reverse()
                    .items_center()
                    .justify_end()
                    .gap(px(12.0))
                    .pl(px(12.0 + FOLD))
                    .pr(px(4.0))
            },
        )
        .style_when(
            move || !short.get(),
            |s| {
                s.w(px(CONTROLS))
                    .pr(px(8.0))
                    .border_r_1()
                    .justify_between()
                    .pt(px(11.0))
                    .pb(px(5.0))
            },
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

/// A state, a graph and the events of the flight from its start to its end
fn track(player: &Rc<Player>, short: Memo<bool>) -> View {
    let width = signal(0.0_f32);
    let end = player.flight.end();
    let whole = move |w: f32| Across {
        left: EDGE,
        right: (w - EDGE).max(EDGE + 1.0),
        from: 0.0,
        to: end,
    };
    let of = player.clone();
    let shown = computed(move || {
        let shown = settings()
            .profiles
            .with(|picked| Profile::shown(&of, picked));
        shown.map_or(Vec::new(), |shown| shown.points(&of))
    });
    let base = player.clone();
    let over = player.clone();
    let (grab, drag) = (player.clone(), player.clone());
    let (wheel, pinch, hovered) = (player.clone(), player.clone(), player.clone());
    // Whether the pointer is on the playhead, or on an end of what the charts show
    let on_grip = signal(false);
    let fingers = Fingers::default();
    let (alone, held_by) = (fingers.clone(), player.clone());
    // Where the playhead was before the last press
    let left_at = Rc::new(Cell::new(0.0));
    let was = left_at.clone();
    let grabbed = Rc::new(Cell::new(Grabbed::Playhead));
    let held = grabbed.clone();
    // It shows the whole flight: two fingers close in on the playhead
    let track = two_fingers(view(), &fingers, move |from, together| {
        // The first one wasn't there to choose a time
        if together {
            held_by.go(was.get());
        }
        let (player, mut last) = (held_by.clone(), from);
        Box::new(move |now| {
            let factor = 1.0 / f64::from(spread(last, now));
            last = now;
            player.zoom(factor, player.playhead.get_untracked());
        })
    });
    track
        .test_id("timeline")
        .cursor(move || match on_grip.get() {
            true => Cursor::EwResize,
            false => Cursor::Pointer,
        })
        // A drag keeps the one it started with
        .on_mouse_move(move |event: &MouseEvent| {
            if event.pressed_button.is_none() {
                let across = whole(width.get_untracked());
                let near = |t: f64| (across.x(t) - event.position.x.0).abs() < GRIP;
                let (from, to) = hovered.range.get_untracked();
                let edges = hovered.is_zoomed() && !short.get_untracked();
                let on =
                    near(hovered.playhead.get_untracked()) || edges && (near(from) || near(to));
                if on_grip.get_untracked() != on {
                    on_grip.set(on);
                }
            }
        })
        .flex_1()
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            if fingers.are_two() {
                return;
            }
            let across = whole(width.get_untracked());
            let x = event.location.x.0;
            let (from, to) = grab.range.get_untracked();
            left_at.set(grab.playhead.get_untracked());
            let near = |t: f64| (across.x(t) - x).abs() < GRIP;
            let zoomed = to - from < end - 0.5 && !short.get_untracked();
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
            if alone.are_two() {
                return;
            }
            let t = whole(width.get_untracked()).t(event.location.x.0);
            let (from, to) = drag.range.get_untracked();
            match held.get() {
                Grabbed::Playhead => drag.go(t),
                Grabbed::From => drag.show(t.clamp(0.0, to - 2.0), to),
                Grabbed::To => drag.show(from, t.clamp(from + 2.0, end)),
            }
        })
        // It shows the whole flight: what the charts show closes in on the playhead
        .on_wheel(move |event: &WheelEvent| {
            wheel.zoom(wheeled(event), wheel.playhead.get_untracked());
        })
        .on_pinch(move |event: &PinchEvent| {
            pinch.zoom(pinched(event), pinch.playhead.get_untracked());
        })
        .child(painted(move |w, h| match short.get() {
            true => Painter::new(),
            false => shown.with(|shown| still(&base, shown, whole(w), h)),
        }))
        .child(
            painted(move |w, h| match short.get() {
                true => bar(&over, whole(w), h),
                false => shown.with(|shown| moving(&over, shown, whole(w), h)),
            })
            .pointer_events(PointerEvents::None),
        )
}

/// Where the profile stands: under the state, over the events
fn rows(h: f32) -> (f32, f32) {
    (26.0, h - 18.0)
}

/// The small one: a bar filled up to the playhead
fn bar(player: &Player, across: Across, h: f32) -> Painter {
    let y = h / 2.0;
    let strip = |p: Painter, from: f32, to: f32, tall: f32, ink: AdaptiveColor| {
        let strip = rect(from, y - tall / 2.0, (to - from).max(tall), tall);
        p.fill_color(color(ink))
            .begin_path()
            .round_rect(strip, px(tall / 2.0))
            .fill()
    };
    let mut p = strip(Painter::new(), across.left, across.right, 4.0, look::on());
    if player.is_zoomed() {
        let (from, to) = player.range.get();
        p = strip(p, across.x(from), across.x(to), 10.0, ACCENT.opacity(0.35));
    }
    let x = across.x(player.playhead.get());
    strip(p, across.left, x, 4.0, ACCENT)
        .fill_color(color(ACCENT))
        .stroke_color(color(CONTENT))
        .line_width(2.0)
        .begin_path()
        .arc(x, y, 7.0, 0.0, TAU)
        .fill()
        .stroke()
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

fn still(player: &Player, profile: &[[f64; 2]], across: Across, h: f32) -> Painter {
    let mut p = Painter::new().text_baseline(CanvasTextBaseline::Middle);
    let (top, bottom) = rows(h);
    let picked = settings().strips;
    let lane = picked.with(|picked| profile::lane(player, picked));
    for span in lane.into_iter().flat_map(|lane| &lane.spans) {
        let (from, to) = (across.x(span.from), across.x(span.to));
        let room = Rect::new(from, 6.0, to - from, 14.0);
        let mut drawing = Drawing::default();
        strip(
            &mut drawing,
            room,
            state(span.shade, &span.label),
            &span.label,
        );
        p = draw(p.save(), &drawing).restore();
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

fn moving(player: &Player, profile: &[[f64; 2]], across: Across, h: f32) -> Painter {
    let (top, bottom) = rows(h);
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
