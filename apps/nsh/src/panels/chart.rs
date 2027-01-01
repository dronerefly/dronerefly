//! A chart of the flight's channels over time, as every host draws it.

use std::rc::Rc;

use dronerefly_flight_display::chart::Trace;
use dronerefly_flight_display::{Chart, ChartOptions};
use dronerefly_flight_drawing::chart::{self, Lines, Read, Room};
use dronerefly_flight_drawing::paint::Tint;
use dronerefly_model::Channel;
use nsh_core::prelude::*;

use super::canvas::{adaptive, draw};
use super::plot::legend;
use super::{moves_time, painted};
use crate::player::Player;
use crate::settings::units;

/// The lines a user hid, of any chart
pub type Hidden = Signal<Vec<(Chart, Channel)>>;

/// What a chart is drawn from
#[derive(Clone)]
struct Drawn {
    lines: Rc<Lines>,
    player: Rc<Player>,
    hidden: Hidden,
}

/// The flight and the time shown, followed
fn read(player: &Player) -> Read<'_> {
    Read {
        channels: player.channels(),
        curves: player.curves(),
        range: player.range.get(),
        units: units(),
    }
}

impl Drawn {
    fn new(chart: Chart, player: &Rc<Player>, hidden: Hidden) -> Drawn {
        let lines = Lines::new(chart, &ChartOptions::default(), &read(player));
        Drawn {
            lines: Rc::new(lines),
            player: player.clone(),
            hidden,
        }
    }

    fn hidden(&self) -> Vec<Channel> {
        let chart = self.lines.chart;
        self.hidden.with(|hidden| {
            let of = hidden.iter().filter(|(of, _)| *of == chart);
            of.map(|(_, channel)| *channel).collect()
        })
    }
}

/// The names of the lines and their values, which show and hide them
pub fn names(chart: Chart, player: &Rc<Player>, hidden: Hidden) -> Vec<View> {
    let drawn = Drawn::new(chart, player, hidden);
    let name = |line: &Trace| {
        let (of, line) = (drawn.clone(), line.clone());
        let (name, ink) = (line.name.clone(), adaptive(Tint::Of(line.color)));
        let key = (chart, line.channel);
        let value = computed(move || {
            let t = of.player.read_at();
            of.lines.value(&line, &read(&of.player), t)
        });
        let off = move || hidden.with(|hidden| hidden.contains(&key));
        legend(
            name,
            ink,
            move || SharedString::from(value.get()),
            off,
            move || {
                hidden.update(|hidden| match hidden.iter().position(|k| *k == key) {
                    Some(at) => {
                        hidden.remove(at);
                    }
                    None => hidden.push(key),
                });
            },
        )
    };
    drawn.lines.traces.iter().map(name).collect()
}

pub fn chart(chart: Chart, player: &Rc<Player>, hidden: Hidden, times: Memo<bool>) -> View {
    let base = Drawn::new(chart, player, hidden);
    let over = base.clone();
    let width = signal(0.0_f32);
    let of = player.clone();
    let room = move |w, h| Room {
        w,
        h,
        times: times.get(),
    };
    let lines = move |w, h| {
        let read = read(&base.player);
        let drawing = base.lines.draw(&read, &base.hidden(), room(w, h));
        draw(Painter::new(), &drawing)
    };
    let cursor = move |w, h| {
        let (player, hidden) = (&over.player, over.hidden());
        let (playhead, pointed) = (player.playhead.get(), player.pointed.get());
        let drawing = over
            .lines
            .cursor(&read(player), &hidden, room(w, h), playhead, pointed);
        draw(Painter::new(), &drawing)
    };
    let area = view()
        .flex_1()
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(painted(lines))
        .child(painted(cursor).pointer_events(PointerEvents::None));
    moves_time(area, player, move || {
        chart::across(width.get_untracked(), of.range.get())
    })
}
