//! The log as a table: a row per step of time, or per record of one stream, and a column per
//! channel picked. The row at the playhead is lit; a press on one goes to its time.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_display::table::{
    default_columns, fpv_columns, group, has_values, header, lowest_cells, rate, raw, stream_label,
    thousands, time, value,
};
use dronerefly_model::alerts::{self, Alert};
use dronerefly_model::table::{KeptRows, Rows, Table};
use dronerefly_model::{Channel, Flight, LogKind};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use super::segment;
use crate::look::{self, Clicked, ERROR, INK, WARNING, line, small};
use crate::menu::{Row, menu};
use crate::player::Player;
use crate::settings::units;

const HEADER: f32 = 26.0;
const ROW: f32 = 22.0;
const TIME: f32 = 88.0;
const LEAST: f32 = 88.0;
const MOST: f32 = 190.0;
const PAD: f32 = 10.0;
const FONT: &str = "12px 'Geist Mono', monospace";
/// Points for a character of the values, about
const CHARACTER: f32 = 7.2;

pub struct Frames {
    rows: Signal<Rows>,
    /// The columns picked, in their order; the usual ones until then
    picked: Signal<Option<Vec<Channel>>>,
    kept: Memo<KeptRows>,
    columns: Memo<Vec<Channel>>,
}

fn usual(flight: &Flight) -> Vec<Channel> {
    match LogKind::of(&flight.meta) {
        LogKind::Fpv => fpv_columns(flight),
        _ => default_columns(flight),
    }
}

fn width(channel: Channel) -> f32 {
    let name = header(channel, units()).chars().count() as f32;
    (name * 7.0 + 2.0 * PAD).clamp(LEAST, MOST)
}

/// As much of a text as a width has room for
fn cut(text: String, width: f32) -> String {
    let most = ((width - 2.0 * PAD) / CHARACTER).max(1.0) as usize;
    if text.chars().count() <= most {
        return text;
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

impl Frames {
    pub fn new(player: &Rc<Player>) -> Frames {
        let (rows, picked) = (signal(Rows::default()), signal(None::<Vec<Channel>>));
        let flight = player.flight.clone();
        let kept = computed(move || Table::new(&flight, &rows.get()).keep());
        let flight = player.flight.clone();
        let columns = computed(move || {
            let table = kept.with(|kept| Table::again(&flight, kept));
            let mut columns = picked.get().unwrap_or_else(|| usual(&flight));
            columns.retain(|channel| table.has(*channel));
            // A stream may have none of them
            if columns.is_empty() && matches!(table.rows(), Rows::Stream(_)) {
                columns = table.channels();
            }
            columns
        });
        Frames {
            rows,
            picked,
            kept,
            columns,
        }
    }

    pub fn menus(&self, player: &Rc<Player>) -> Vec<View> {
        let (rows, picked, kept, columns) = (self.rows, self.picked, self.kept, self.columns);
        let flight = player.flight.clone();
        let named = move |rows: &Rows| match rows {
            Rows::Rate(hz) => format!("{hz:.0} Hz"),
            Rows::Stream(name) => stream_label(name),
        };
        let shown = move || {
            kept.with(|kept| {
                let table = Table::again(&flight, kept);
                named(table.rows())
            })
        };
        let flight = player.flight.clone();
        let of_rows = menu(shown, "Rows", false, move || {
            let now = kept.with(|kept| Table::again(&flight, kept).rows().clone());
            let mut list = vec![Row::Heading("Every column, between its records".into())];
            for hz in Table::rates(&flight) {
                let new = Rows::Rate(f64::from(hz));
                list.push(Row::choice(format!("{hz} Hz"), now == new, move || {
                    rows.set(new.clone());
                }));
            }
            list.push(Row::Heading("One row per record".into()));
            for name in Table::streams(&flight) {
                let new = Rows::Stream(name.to_owned());
                let stream = flight.streams().iter().find(|s| s.name == name);
                let name = match stream.and_then(|stream| rate(stream.t())) {
                    Some(rate) => format!("{}, {rate}", stream_label(name)),
                    None => stream_label(name),
                };
                list.push(Row::choice(name, now == new, move || rows.set(new.clone())));
            }
            list
        });
        let flight = player.flight.clone();
        let of_columns = menu(
            || "Columns".to_owned(),
            "Columns",
            true,
            move || {
                let shown = columns.get();
                let mut all: Vec<Channel> = kept.with(|kept| {
                    let table = Table::again(&flight, kept);
                    let channels = flight.channels();
                    channels
                        .filter(|&c| has_values(&flight, c) && table.has(c))
                        .collect()
                });
                all.sort();
                let mut list = Vec::new();
                if picked.with(Option::is_some) {
                    list.push(Row::choice("The usual columns", false, move || {
                        picked.set(None)
                    }));
                }
                let mut last = None;
                for channel in all {
                    let group = group(channel);
                    if last.replace(group) != Some(group) {
                        list.push(Row::Heading(group.into()));
                    }
                    let on = shown.contains(&channel);
                    let shown = shown.clone();
                    list.push(Row::choice(channel.label(), on, move || {
                        let mut columns = shown.clone();
                        match on {
                            true => columns.retain(|other| *other != channel),
                            false => columns.push(channel),
                        }
                        picked.set(Some(columns));
                    }));
                }
                list
            },
        );
        let count = small(move || {
            let count = kept.with(|kept| kept.len());
            SharedString::from(format!("{} rows", thousands(count)))
        })
        .flex_none()
        .ml(px(6.0))
        .text_color(look::ink_3());
        vec![of_rows, of_columns, view().flex_none().child(count)]
    }

    pub fn panel(&self, player: &Rc<Player>) -> Scroll {
        let (kept, columns) = (self.kept, self.columns);
        let playhead = player.playhead;
        let current = computed(move || kept.with(|kept| kept.row_at(playhead.get() + 1e-6)));
        let rows = element_ref();
        // The row just pressed is in sight: the others stay where they are
        let pressed = Rc::new(Cell::new(None::<usize>));
        let own = pressed.clone();
        // Nothing scrolls before it has its room
        let height = signal(0.0_f32);
        effect(move || {
            let Some(row) = current.get().filter(|_| height.get() > 0.0) else {
                return;
            };
            if own.take() != Some(row) {
                rows.scroll_to_index(row as u32, percentage(0.5), px(0.0), false);
            }
        });
        let whole = computed(move || TIME + columns.get().iter().map(|c| width(*c)).sum::<f32>());
        let names = dynamic(move || {
            let columns = columns.get();
            let name = |name: String, wide: f32| {
                small(name)
                    .w(px(wide))
                    .flex_none()
                    .px(px(PAD))
                    .font_weight(FontWeight::MEDIUM)
            };
            let time = name("Time".to_owned(), TIME);
            let others = columns
                .iter()
                .map(|c| name(header(*c, units()), width(*c)).text_right());
            std::iter::once(time).chain(others).collect::<Vec<_>>()
        });
        let player = player.clone();
        let list = list(
            move || kept.with(|kept| kept.len()),
            move |at: Position| {
                let (flight, player, pressed) =
                    (player.flight.clone(), player.clone(), pressed.clone());
                view()
                    .h(px(ROW))
                    .w_full()
                    .hover(|s| s.bg(look::hover()))
                    .style_when(
                        move || current.get() == Some(at.index()),
                        |s| s.bg(look::picked()),
                    )
                    .on_click(move || {
                        let row = at.index();
                        let t = kept.with(|kept| kept.times().get(row).copied());
                        if let Some(t) = t {
                            pressed.set((current.get_untracked() != Some(row)).then_some(row));
                            player.go(t);
                        }
                    })
                    .child(
                        canvas(move || {
                            let row = at.index();
                            kept.with(|kept| {
                                let table = Table::again(&flight, kept);
                                columns.with(|columns| cells(&flight, &table, columns, row))
                            })
                        })
                        .size_full(),
                    )
            },
        )
        .element_ref(&rows)
        .on_layout(move |b: &Bounds<Points>| height.set(b.size.height.0))
        .flex_1();
        scroll().horizontal().flex_1().child(
            view()
                .h_full()
                .w(move || px(whole.get()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .flex_none()
                        .h(px(HEADER))
                        .border_b_1()
                        .border_color(line())
                        .child(names),
                )
                .child(list),
        )
    }
}

fn cells(flight: &Flight, table: &Table, columns: &[Channel], row: usize) -> Painter {
    let middle = ROW / 2.0;
    let Some(&t) = table.times().get(row) else {
        return Painter::new();
    };
    let mut p = Painter::new()
        .font(FONT)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_color(color(look::ink_3()))
        .fill_text(&time(t), PAD, middle)
        .text_align(CanvasTextAlign::Right);
    let lowest = lowest_cells(table, columns, row);
    let mut right = TIME;
    for &channel in columns {
        let wide = width(channel);
        right += wide;
        let alert = alerts::alert(flight, channel, t, raw(table, channel, row));
        let ink = match alert {
            Some(Alert::Danger) => color(ERROR),
            Some(Alert::Caution) => color(WARNING),
            None => color(INK),
        };
        if alert.is_some() {
            p = p.fill_color(ink.opacity(0.16)).fill_rect(
                right - wide + 1.0,
                2.0,
                wide - 2.0,
                ROW - 4.0,
            );
        }
        // Fainter when it is worked out between two records
        let ink = match (table.computed(channel, row), alert) {
            (true, Some(_)) => ink.opacity(0.6),
            (true, None) => color(look::ink_3()),
            _ => ink,
        };
        let Some(read) = value(table, channel, row, units()) else {
            p = p
                .fill_color(color(look::ink_3()))
                .fill_text("–", right - PAD, middle);
            continue;
        };
        let read = cut(read, wide);
        p = p.fill_color(ink).fill_text(&read, right - PAD, middle);
        // Which cell of its battery lags
        if lowest.contains(&channel) {
            let long = read.chars().count() as f32 * CHARACTER;
            p = p.stroke_color(ink.opacity(0.7)).line_width(1.0);
            p = segment(
                p,
                [right - PAD - long, middle + 7.5],
                [right - PAD, middle + 7.5],
            );
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_state_is_cut_to_its_column() {
        assert_eq!(cut("P-GPS".to_owned(), 88.0), "P-GPS");
        assert_eq!(cut("Automatic landing".to_owned(), 88.0), "Automati…");
    }
}
