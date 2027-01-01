//! The log as a table: a row per step of time, or per record of one stream, and a column per
//! channel picked, which are pulled wider or moved by their titles. The row at the playhead is lit;
//! a press on one goes to its time.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::table::{
    default_columns, fpv_columns, group, has_values, header, lowest_cells, rate, raw, stream_label,
    thousands, time, value,
};
use dronerefly_flight_log::{Export, Format};
use dronerefly_model::alerts::{self, Alert};
use dronerefly_model::table::{KeptRows, Rows, Table};
use dronerefly_model::{BatteryChannel, Channel, Flight, LogKind};
use nsh_base::data_table::ColumnFixed;
use nsh_base::{
    DataTable, DataTableAlign, DataTableApi, DataTableCell, DataTableClasses, DataTableColumn,
    DataTableColumnMove, DataTableEvent, DataTablePress, DataTableSelection, data_table,
};
use nsh_core::prelude::*;

use crate::icons;
use crate::look::{self, ERROR, INK, WARNING, icon_button, mono, small};
use crate::menu::{Row, menu};
use crate::player::Player;
use crate::settings::{Columns, settings, units};

const HEADER: f32 = 26.0;
const ROW: f32 = 22.0;
const TIME: f32 = 88.0;
const LEAST: f32 = 88.0;
const MOST: f32 = 190.0;
const PAD: f32 = 10.0;
/// How far a column can be pulled
const NARROWEST: f32 = 48.0;
const WIDEST: f32 = 600.0;
/// The column of the times, which is no channel
const TIME_KEY: &str = "time";

#[derive(Clone, Copy)]
pub struct Frames {
    rows: Signal<Rows>,
    kind: LogKind,
    /// The name the columns of these rows are kept under
    of: Memo<String>,
    kept: Memo<KeptRows>,
    columns: Memo<Vec<Channel>>,
    /// Changes when the usual columns are back, with their widths
    reset: Signal<u32>,
}

fn usual(flight: &Flight) -> Vec<Channel> {
    match LogKind::of(&flight.meta) {
        LogKind::Fpv => fpv_columns(flight),
        _ => default_columns(flight),
    }
}

/// No name for the rows of any rate, which have the same columns
fn name_of(rows: &Rows) -> &str {
    match rows {
        Rows::Rate(_) => "",
        Rows::Stream(name) => name,
    }
}

fn width(channel: Channel) -> f32 {
    let name = header(channel, units()).chars().count() as f32;
    (name * 7.0 + 2.0 * PAD).clamp(LEAST, MOST)
}

impl Frames {
    pub fn new(player: &Rc<Player>) -> Frames {
        let rows = signal(Rows::default());
        let kind = LogKind::of(&player.flight.meta);
        let flight = player.flight.clone();
        let kept = computed(move || Table::new(&flight, &rows.get()).keep());
        let flight = player.flight.clone();
        let of = computed(move || {
            kept.with(|kept| name_of(Table::again(&flight, kept).rows()).to_owned())
        });
        let flight = player.flight.clone();
        let columns = computed(move || {
            let table = kept.with(|kept| Table::again(&flight, kept));
            let picked = settings().columns.with(|kinds| {
                let picked = kinds.get(&kind)?.picked.get(name_of(table.rows()))?;
                let channels = picked.iter().filter_map(|id| flight.channel(id));
                Some(channels.collect::<Vec<_>>())
            });
            let mut columns = picked.unwrap_or_else(|| usual(&flight));
            columns.retain(|channel| table.has(*channel));
            // A stream may have none of them
            if columns.is_empty() && matches!(table.rows(), Rows::Stream(_)) {
                columns = table.channels();
            }
            columns
        });
        Frames {
            rows,
            kind,
            of,
            kept,
            columns,
            reset: signal(0),
        }
    }

    /// The rows and the columns shown, to be exported
    pub fn as_shown(&self, player: &Player) -> Export {
        let table = |kept: &KeptRows| Table::again(&player.flight, kept).rows().clone();
        Export {
            rows: self.kept.with_untracked(table),
            channels: Some(self.columns.get_untracked()),
            ..Export::new(Format::Csv)
        }
    }

    pub fn menus(&self, player: &Rc<Player>, export: impl Fn() + 'static) -> Vec<View> {
        let (rows, kind, kept, columns) = (self.rows, self.kind, self.kept, self.columns);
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
            let mut list = vec![Row::Heading("All columns, resampled".into())];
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
        let (flight, of, reset) = (player.flight.clone(), self.of, self.reset);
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
                let is_own = settings().columns.with(|kinds| kinds.contains_key(&kind));
                let mut list = vec![Row::choice("Default columns", !is_own, move || {
                    batch(|| {
                        settings().columns.update(|kinds| {
                            kinds.remove(&kind);
                        });
                        reset.update(|times| *times += 1);
                    });
                })];
                let mut last = None;
                for channel in all {
                    let group = group(channel);
                    if last.replace(group) != Some(group) {
                        list.push(Row::Heading(group.into()));
                    }
                    let on = shown.contains(&channel);
                    list.push(Row::choice(channel.label(), on, move || {
                        // The menu stays open from a choice to the next one
                        let shown = columns.get_untracked();
                        let on = shown.contains(&channel);
                        change(kind, |columns| {
                            let shown = || shown.iter().map(|c| c.id().to_string()).collect();
                            let picked = columns
                                .picked
                                .entry(of.get_untracked())
                                .or_insert_with(shown);
                            let id = channel.id().to_string();
                            picked.retain(|other| *other != id);
                            if !on {
                                picked.push(id);
                            }
                        });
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
        let export = icon_button(icons::EXPORT, "Export these columns as CSV", export);
        vec![of_rows, of_columns, export, view().flex_none().child(count)]
    }

    pub fn panel(&self, player: &Rc<Player>) -> View {
        let (frames, player) = (*self, player.clone());
        let table = dynamic(move || {
            frames.reset.get();
            frames.table(&player)
        });
        view().flex_1().min_h(px(0.0)).child(table)
    }

    fn table(self, player: &Rc<Player>) -> AnyElement {
        let (of, kept, columns, kind) = (self.of, self.kept, self.columns, self.kind);
        let playhead = player.playhead;
        let current = computed(move || kept.with(|kept| kept.row_at(playhead.get() + 1e-6)));
        let table = component_ref::<DataTable>();
        // The row just pressed is in sight: the others stay where they are
        let pressed = Rc::new(Cell::new(None::<usize>));
        let own = pressed.clone();
        // Nothing scrolls before it has its room
        let height = signal(0.0_f32);
        effect(move || {
            let Some(row) = current.get().filter(|_| height.get() > 0.0) else {
                return;
            };
            if own.take() == Some(row) {
                return;
            }
            if let Some(table) = table.api::<DataTableApi>() {
                let y = (row as f32 + 0.5) * ROW - height.get_untracked() / 2.0;
                let x = table.scroll_offset().x;
                table.scroll_to_offset(point(x, px(y.max(0.0))), None);
            }
        });
        let (flight, player) = (player.flight.clone(), player.clone());
        let named = player.flight.clone();
        data_table()
            .columns(move || {
                let mut time = column(TIME_KEY.into(), "Time".into(), TIME);
                time.fixed = ColumnFixed::Left;
                time.resizable = Some(false);
                time.movable = Some(false);
                // Those pulled are followed by the table itself: given back, they would stop the pull
                let widths = settings().columns.with_untracked(|kinds| {
                    let kind = kinds.get(&kind);
                    kind.map(|kind| kind.widths.clone()).unwrap_or_default()
                });
                let others = columns.with(|columns| {
                    let others = columns.iter().map(|&channel| {
                        let id = channel.id();
                        let wide = widths.get(&*id).map_or(width(channel), |w| f32::from(*w));
                        let title = header(channel, units());
                        let mut column = column(id.to_string().into(), title.into(), wide);
                        column.align = DataTableAlign::End;
                        column
                    });
                    others.collect::<Vec<_>>()
                });
                std::iter::once(time).chain(others).collect::<Vec<_>>()
            })
            .row_count(move || Some(kept.with(|kept| kept.len()) as u32))
            .row_height(px(ROW))
            .header_height(Some(px(HEADER)))
            .column_selectable(false)
            .selection(move || {
                let mut selection = DataTableSelection::default();
                selection.row = current.get().map(|row| row as u32);
                Some(selection)
            })
            .bounces(false)
            .accessibility_label("Frames")
            .classes(classes())
            .render_cell(move |cell: &DataTableCell| {
                let (flight, row) = (flight.clone(), cell.row as usize);
                match named.channel(&cell.key) {
                    Some(channel) => value_of(flight, kept, columns, channel, row),
                    None => time_of(kept, row),
                }
            })
            .on_row_press(move |press: &DataTablePress| {
                let row = press.row as usize;
                if let Some(t) = kept.with_untracked(|kept| kept.times().get(row).copied()) {
                    pressed.set((current.get_untracked() != Some(row)).then_some(row));
                    player.go(t);
                }
                // The keys stay those of the player
                if let Some(table) = table.api::<DataTableApi>() {
                    table.blur();
                }
            })
            .on_column_resize(move |event: &DataTableEvent| {
                if let DataTableEvent::ColumnResize(key, wide) = event {
                    let (key, wide) = (key.to_string(), wide.0.round() as u16);
                    change(kind, |columns| {
                        columns.widths.insert(key, wide);
                    });
                }
            })
            .on_column_move(move |moved: &DataTableColumnMove| {
                let order = moved.order.iter().map(ToString::to_string);
                let order = order.filter(|key| key != TIME_KEY).collect();
                change(kind, |columns| {
                    let picked = columns.picked.entry(of.get_untracked()).or_default();
                    *picked = reordered(picked, order);
                });
            })
            .on_scroll(move |event: &DataTableEvent| {
                if let DataTableEvent::Scroll(_, _, room) = event {
                    height.set(room.height.0);
                }
            })
            .component_ref(&table)
            .flex_1()
            .into_element()
    }
}

fn column(key: SharedString, title: SharedString, wide: f32) -> DataTableColumn {
    let mut column = DataTableColumn::default();
    column.key = key;
    column.title = Some(title);
    column.width = Some(px(wide));
    column.min_width = Some(px(NARROWEST));
    column.max_width = Some(px(WIDEST));
    column
}

fn classes() -> DataTableClasses {
    let mut classes = DataTableClasses::default();
    let mut set = |part: fn(&mut DataTableClasses) -> &mut Option<SharedString>,
                   class: &'static str| {
        *part(&mut classes) = Some(class.into());
    };
    set(
        |c| &mut c.header,
        "border-b border-[#2b4470]/[0.14] dark:border-[#96b4eb]/[0.16]",
    );
    set(
        |c| &mut c.header_cell,
        "px-[10px] text-[12px] font-medium text-[#1b2230]/[0.78] dark:text-[#e9ecf2]/[0.72]",
    );
    set(|c| &mut c.header_cell_dragging, "opacity-50");
    set(
        |c| &mut c.resize_handle,
        "bg-[#2b4470]/[0.14] dark:bg-[#96b4eb]/[0.16]",
    );
    set(|c| &mut c.move_indicator, "bg-[#4a8cf0]");
    set(
        |c| &mut c.fixed_edge,
        "bg-[#2b4470]/[0.14] dark:bg-[#96b4eb]/[0.16]",
    );
    set(|c| &mut c.row, "cursor-pointer");
    set(
        |c| &mut c.row_hover,
        "bg-[#2b4470]/[0.05] dark:bg-[#96b4eb]/[0.07]",
    );
    set(|c| &mut c.row_selected, "bg-[#4a8cf0]/[0.16]");
    classes
}

/// Changes the columns of a kind of flight, which are kept
fn change(kind: LogKind, with: impl FnOnce(&mut Columns)) {
    settings()
        .columns
        .update(|kinds| with(kinds.entry(kind).or_default()));
}

/// The columns picked, once those that show are in another order: the others, which this flight
/// doesn't have, keep their places
fn reordered(before: &[String], order: Vec<String>) -> Vec<String> {
    let mut left = order.clone().into_iter();
    let moved = before.iter().filter_map(|id| match order.contains(id) {
        true => left.next(),
        false => Some(id.clone()),
    });
    let mut moved: Vec<String> = moved.collect();
    moved.extend(left);
    moved
}

fn time_of(kept: Memo<KeptRows>, row: usize) -> View {
    let at = move || kept.with(|kept| kept.times().get(row).map(|t| time(*t)));
    let at = move || SharedString::from(at().unwrap_or_default());
    view().px(px(PAD)).child(mono(at).text_color(look::ink_3()))
}

/// What is told of a value beside it
#[derive(Clone, PartialEq)]
struct Told {
    value: Option<String>,
    alert: Option<Alert>,
    /// Worked out between two records
    is_computed: bool,
    /// The cell of its battery that lags
    is_lowest: bool,
}

fn value_of(
    flight: Arc<Flight>,
    kept: Memo<KeptRows>,
    columns: Memo<Vec<Channel>>,
    channel: Channel,
    row: usize,
) -> View {
    let told = computed(move || {
        kept.with(|kept| {
            let table = Table::again(&flight, kept);
            // The rows may be others already, fewer
            let t = table.times().get(row).copied();
            let is_cell = matches!(channel, Channel::Battery(_, BatteryChannel::CellVoltage(_)));
            Told {
                value: t.and_then(|_| value(&table, channel, row, units())),
                alert: t
                    .and_then(|t| alerts::alert(&flight, channel, t, raw(&table, channel, row))),
                is_computed: t.is_some() && table.computed(channel, row),
                is_lowest: is_cell
                    && t.is_some()
                    && columns.with(|all| lowest_cells(&table, all, row).contains(&channel)),
            }
        })
    });
    let ink = move || {
        told.with(|told| {
            let alert = told.alert.as_ref().map(|alert| match alert {
                Alert::Danger => ERROR,
                Alert::Caution => WARNING,
            });
            match alert {
                Some(ink) if told.is_computed => ink.opacity(0.6),
                Some(ink) => ink,
                None if told.is_computed || told.value.is_none() => look::ink_3(),
                None => INK,
            }
        })
    };
    let read = move || told.with(|told| told.value.clone().unwrap_or("–".to_owned()));
    let wash = move |alert: Alert| move || told.with(|told| told.alert == Some(alert));
    view()
        .h_full()
        .justify_center()
        .items_end()
        .px(px(PAD))
        .style_when(wash(Alert::Danger), |s| s.bg(ERROR.opacity(0.16)))
        .style_when(wash(Alert::Caution), |s| s.bg(WARNING.opacity(0.16)))
        .child(
            mono(move || SharedString::from(read()))
                .max_w_full()
                .text_color(ink)
                .style_when(move || told.with(|told| told.is_lowest), |s| s.underline()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_moved_leaves_those_the_flight_lacks_in_place() {
        let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        let moved = reordered(&ids(&["a", "x", "b", "c"]), ids(&["c", "a", "b"]));
        assert_eq!(moved, ids(&["c", "x", "a", "b"]));
        // None was picked yet
        assert_eq!(reordered(&[], ids(&["b", "a"])), ids(&["b", "a"]));
    }
}
