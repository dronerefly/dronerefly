//! The flights along the years, as bars: the zoom chooses whether they are of a year, a month, a
//! week or a day, and a drag lists the flights of a part of them.

use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use dronerefly_library::DayTotal;
use jiff::civil::{Date, date};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::segments;
use crate::filter::{Filters, Period, named};
use crate::list::{count, time_flown};
use crate::look::{self, ACCENT, INK, line, small};
use crate::panels::{painted, pinched, rect, wheeled};
use crate::settings::settings;

/// Under the bars, for the names of the months and of the years
const AXIS: f32 = 20.0;
/// At both ends
const PAD: f32 = 12.0;
/// Points a day at the closest
const CLOSEST: f32 = 26.0;
/// A log with a wrong clock would leave a line to all the others
const LONGEST: i32 = 40 * 366;

/// From an end of the days listed, how far it is taken
const GRIP: f32 = 6.0;

/// A day, from the first of 1970
type Day = i32;

fn number(day: Date) -> Day {
    let from = date(1970, 1, 1);
    from.until(day).map_or(0, |span| span.get_days())
}

fn day(number: Day) -> Date {
    let from = date(1970, 1, 1);
    from.checked_add(number.days()).unwrap_or(from)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grain {
    Day,
    Week,
    Month,
    Year,
}

impl Grain {
    /// By the points a day has
    fn of(zoom: f32) -> Grain {
        match zoom {
            5.0.. => Grain::Day,
            1.0.. => Grain::Week,
            0.23.. => Grain::Month,
            _ => Grain::Year,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Grain::Day => "by day",
            Grain::Week => "by week",
            Grain::Month => "by month",
            Grain::Year => "by year",
        }
    }

    /// Where the bar of a day starts, and where the next one does
    fn around(self, at: Day) -> (Day, Day) {
        let of = day(at);
        let next = |first: Date, span: jiff::Span| {
            let next = first.checked_add(span).unwrap_or(first);
            (number(first), number(next).max(number(first) + 1))
        };
        match self {
            Grain::Day => (at, at + 1),
            Grain::Week => {
                let first = at - i32::from(of.weekday().to_monday_zero_offset());
                (first, first + 7)
            }
            Grain::Month => next(of.first_of_month(), 1.month()),
            Grain::Year => next(of.first_of_year(), 1.year()),
        }
    }
}

/// What is seen, once it is laid out
#[derive(Debug, Clone, Copy, PartialEq)]
struct Laid {
    grain: Grain,
    /// The days it goes over, the last one left out
    from: Day,
    to: Day,
    width: f32,
    /// Points a day, as asked: under what fills the width, only the grain changes
    zoom: f32,
    /// The least and the most it can be, and what shows all of it
    zooms: (f32, f32, f32),
    /// Points a day, as drawn
    scale: f32,
    /// Points left out on the left
    off: f32,
}

impl Laid {
    /// `zoom` is none to show all of it, and `left` the day on the left
    fn new((from, to): (Day, Day), width: f32, zoom: Option<f32>, left: f64) -> Laid {
        let room = (width - 2.0 * PAD).max(1.0);
        let days = (to - from).max(1) as f32;
        let all = room / days;
        let least = all.min(if days > 730.0 { 0.18 } else { 0.3 });
        let most = all.max(CLOSEST);
        let zoom = zoom.unwrap_or(all).clamp(least, most);
        let grain = Grain::of(zoom);
        let (from, to) = match grain {
            Grain::Year => (grain.around(from).0, grain.around(to - 1).1),
            _ => (from, to),
        };
        let scale = zoom.max(room / (to - from).max(1) as f32);
        let mut laid = Laid {
            grain,
            from,
            to,
            width,
            zoom,
            zooms: (least, most, all),
            scale,
            off: 0.0,
        };
        laid.off = laid.held(((left - f64::from(from)) * f64::from(scale)) as f32);
        laid
    }

    fn long(&self) -> f32 {
        (self.to - self.from) as f32 * self.scale + 2.0 * PAD
    }

    fn held(&self, off: f32) -> f32 {
        off.clamp(0.0, (self.long() - self.width).max(0.0))
    }

    fn is_part(&self) -> bool {
        self.long() > self.width + 1.0
    }

    fn x(&self, day: Day) -> f32 {
        PAD + (day - self.from) as f32 * self.scale - self.off
    }

    fn at(&self, x: f32) -> f64 {
        f64::from(self.from) + f64::from((x + self.off - PAD) / self.scale)
    }

    /// The day under a point, one of those it goes over
    fn day(&self, x: f32) -> Day {
        (self.at(x).floor() as Day).clamp(self.from, self.to - 1)
    }

    /// The day on the left once moved by so many points
    fn moved(&self, by: f32) -> f64 {
        let off = self.held(self.off + by);
        f64::from(self.from) + f64::from(off / self.scale)
    }

    /// Where the thumb of the bar that scrolls it starts, and how long it is
    fn thumb(&self) -> (f32, f32) {
        let long =
            (self.width * self.width / self.long()).clamp(32.0_f32.min(self.width), self.width);
        let hidden = (self.long() - self.width).max(1.0);
        (self.off / hidden * (self.width - long), long)
    }

    /// The day on the left once the thumb starts there
    fn scrolled(&self, start: f32) -> f64 {
        let room = (self.width - self.thumb().1).max(1.0);
        self.moved(start / room * (self.long() - self.width) - self.off)
    }

    /// The zoom and the day on the left once so many times closer, the day under a point staying
    fn closer(&self, by: f32, x: f32) -> (Option<f32>, f64) {
        let (least, most, all) = self.zooms;
        let zoom = (self.zoom * by).clamp(least, most);
        let zoom = Some(zoom).filter(|zoom| (zoom / all - 1.0).abs() > 1e-4);
        let scale = zoom.unwrap_or(all).max(all);
        let left = self.at(x) - f64::from((x - PAD) / scale);
        (zoom, left)
    }

    /// The end of the days listed that is under a point: the other one, and how far from it the
    /// point is
    fn grip(&self, (first, next): (Day, Day), x: f32) -> Option<(Day, f32)> {
        let (start, end) = (self.x(first.max(self.from)), self.x(next.min(self.to)));
        // Something is left between them to press
        let inside = GRIP.min((end - start) / 4.0);
        if (start - GRIP..=start + inside).contains(&x) {
            Some((next, x - start))
        } else if (end - inside..=end + GRIP).contains(&x) {
            Some((first, x - end))
        } else {
            None
        }
    }

    /// The days from one that stays to the nearest end of a bar, one bar at least
    fn pulled(&self, stays: Day, x: f32) -> (Day, Day) {
        let at = self.at(x).clamp(f64::from(self.from), f64::from(self.to));
        let (start, next) = self.grain.around(self.day(x));
        let is_start = at - f64::from(start) < f64::from(next) - at;
        let end = if is_start { start } else { next };
        match end.cmp(&stays) {
            Ordering::Less => (end, stays),
            Ordering::Greater => (stays, end),
            Ordering::Equal if at < f64::from(stays) => (self.grain.around(stays - 1).0, stays),
            Ordering::Equal => (stays, self.grain.around(stays).1),
        }
    }

    /// The bars seen, by their first day and the next one's
    fn bars(&self) -> Vec<(Day, Day)> {
        let (mut at, last) = (self.day(0.0), self.day(self.width));
        let mut bars = Vec::new();
        while at <= last {
            let bar = self.grain.around(at);
            at = bar.1;
            bars.push(bar);
        }
        bars
    }
}

/// From the month of the first flight to that of the last, half a year at least
fn over(days: &[DayTotal]) -> Option<(Day, Day)> {
    let last = days.last()?.day;
    let first = number(days.first()?.day).max(number(last) - LONGEST);
    let is_short = number(last) - first < 150;
    let first = day(first).first_of_month();
    let first = match is_short {
        true => first.checked_sub(5.months()).unwrap_or(first),
        false => first,
    };
    Some((number(first), Grain::Month.around(number(last)).1))
}

/// The flights of some days, the last one left out, and their time
fn sum(days: &[DayTotal], (from, to): (Day, Day)) -> (u64, f64) {
    let (from, to) = (day(from), day(to));
    let start = days.partition_point(|one| one.day < from);
    let some = days[start..].iter().take_while(|one| one.day < to);
    some.fold((0, 0.0), |(flights, time), one| {
        (flights + one.flights, time + one.time)
    })
}

/// The days a press under the bars lists: a month, or its year when the months have no name there
fn named_at(laid: &Laid, x: f32) -> (Day, Day) {
    /// What the name of a year takes
    const NAME: f32 = 34.0;
    let at = laid.day(x);
    let month = Grain::Month.around(at);
    let is_year = laid.scale * 30.4 < NAME || (day(at).month() == 1 && x - laid.x(month.0) < NAME);
    match is_year {
        true => Grain::Year.around(at),
        false => month,
    }
}

/// The flights along the years, by their time or by their count
pub fn history(tabs: &Rc<Tabs>) -> View {
    let shelf = tabs.shelf.clone();
    let (stats, totals, filters) = (shelf.stats, shelf.totals, shelf.filters);
    // Those left out by the filters stay behind the others, and the years don't move
    let whole = computed(move || stats.with(|stats| over(&stats.days)));
    let on = settings().overview;
    let by_flights = computed(move || on.with(|on| on.by_flights));
    let (width, zoom, left) = (signal(0.0_f32), signal(None::<f32>), signal(0.0_f64));
    let laid = computed(move || Some(Laid::new(whole.get()?, width.get(), zoom.get(), left.get())));
    let pointed = signal(None::<Point<Points>>);
    let bar = computed(move || {
        let laid = laid.get()?;
        Some(laid.grain.around(laid.day(pointed.get()?.x.0)))
    });
    // The days a drag goes over
    let dragged = signal(None::<(Day, Day)>);
    let listed = computed(move || {
        dragged.get().or_else(|| {
            let period = filters.with(|filters| filters.period);
            let (first, last) = period.days(Timestamp::now(), TimeZone::system())?;
            Some((number(first), number(last) + 1))
        })
    });
    let told = move || {
        let bar = dragged.get().or(bar.get())?;
        let (flights, time) = totals.with(|totals| sum(&totals.days, bar));
        let name = named(day(bar.0), day(bar.1 - 1));
        let flown = (flights > 0).then(|| format!(", {}", time_flown(time)));
        let flown = flown.unwrap_or_default();
        Some(format!("{name}, {}{flown}", count(flights as usize)))
    };
    let year = move || {
        let laid = laid.get().filter(Laid::is_part)?;
        Some(day(laid.day(PAD)).year().to_string())
    };
    let header = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(36.0))
        .child(dynamic(move || {
            year().map(|year| {
                small(year)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(INK)
            })
        }))
        .child(small(move || {
            let name = laid.with(|laid| laid.map_or("", |laid| laid.grain.name()));
            SharedString::from(
                match laid.with(|laid| laid.is_some_and(|laid| laid.is_part())) {
                    true => name.to_owned(),
                    false => name.replacen('b', "B", 1),
                },
            )
        }))
        .child(
            small(move || SharedString::from(told().unwrap_or_default()))
                .ml(px(10.0))
                .text_color(INK),
        )
        .child(view().flex_1())
        .child(
            segments(
                "Bars",
                &[false, true],
                |flights| if flights { "Flights" } else { "Hours" },
                None,
                move || by_flights.get(),
                move |flights| on.update(|on| on.by_flights = flights),
            )
            .w(px(112.0))
            .h(px(24.0)),
        );
    let high = signal(0.0_f32);
    let grip_at = move |at: Point<Points>| {
        let is_over_bars = at.y.0 <= high.get() - AXIS;
        let days = listed.get().filter(|_| is_over_bars)?;
        laid.get()?.grip(days, at.x.0)
    };
    // The end taken, as `Laid::grip` tells it
    let grabbed = signal(None::<(Day, f32)>);
    let on_grip = computed(move || {
        grabbed.with(Option::is_some)
            || dragged.with(Option::is_none) && pointed.get().and_then(grip_at).is_some()
    });
    let bars = painted(move |w, h| {
        let Some(laid) = laid.get() else {
            return Painter::new();
        };
        let value = |of: (u64, f64)| match by_flights.get() {
            true => of.0 as f64,
            false => of.1,
        };
        let values = laid.bars().into_iter().map(|bar| Bar {
            days: bar,
            all: value(stats.with(|stats| sum(&stats.days, bar))),
            listed: value(totals.with(|totals| sum(&totals.days, bar))),
        });
        let values: Vec<Bar> = values.collect();
        // Nothing stands out where nothing was flown
        let pointed = bar.get().filter(|days| {
            let is_flown = |one: &Bar| one.days == *days && one.all > 0.0;
            dragged.with(Option::is_none) && values.iter().any(is_flown)
        });
        drawn(&laid, &values, listed.get(), on_grip.get(), pointed, w, h)
    });
    let zooms = move |by: f64, x: f32| {
        if let Some(laid) = laid.get_untracked() {
            let (to, at) = laid.closer((1.0 / by) as f32, x);
            batch(|| {
                zoom.set(to);
                left.set(at);
            });
        }
    };
    let start = Rc::new(Cell::new(0));
    let from = start.clone();
    let let_go = move || {
        let is_end = grabbed.get_untracked().is_some();
        grabbed.set(None);
        let Some((first, next)) = dragged.get_untracked() else {
            return;
        };
        let period = Period::Between(day(first), day(next - 1));
        let filters = shelf.filters.get_untracked();
        // Pressed again, it lists them all
        let period = match filters.period == period && !is_end {
            true => Period::All,
            false => period,
        };
        batch(|| {
            dragged.set(None);
            shelf.filter(Filters { period, ..filters });
        });
    };
    let chart = view()
        .flex_1()
        .min_h(px(0.0))
        .test_id("history")
        .cursor(move || match on_grip.get() {
            true => Cursor::EwResize,
            false => Cursor::Pointer,
        })
        .on_layout(move |b: &Bounds<Points>| {
            width.set(b.size.width.0);
            high.set(b.size.height.0);
        })
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            let Some(laid) = laid.get_untracked() else {
                return;
            };
            // An end of what is listed is pulled, and only pressed it changes nothing
            grabbed.set(untracked(|| grip_at(event.location)));
            if grabbed.get_untracked().is_some() {
                return;
            }
            let x = event.location.x.0;
            start.set(laid.day(x));
            dragged.set(Some(
                match event.location.y.0 > high.get_untracked() - AXIS {
                    true => named_at(&laid, x),
                    false => laid.grain.around(laid.day(x)),
                },
            ));
        })
        .on_responder_move(move |event: &ResponderEvent| {
            if event.gesture.delta.x.0.abs() < nsh_core::input::PRESS_SLOP.0 {
                return;
            }
            if let Some(laid) = laid.get_untracked() {
                let x = event.location.x.0;
                if let Some((stays, off)) = grabbed.get_untracked() {
                    dragged.set(Some(laid.pulled(stays, x - off)));
                    return;
                }
                let (one, other) = (from.get(), laid.day(x));
                let first = laid.grain.around(one.min(other)).0;
                dragged.set(Some((first, laid.grain.around(one.max(other)).1)));
            }
        })
        .on_responder_release(move |_: &ResponderEvent| let_go())
        .on_responder_terminate(move |_: &ResponderEvent| {
            grabbed.set(None);
            dragged.set(None);
        })
        .on_wheel(move |event: &WheelEvent| {
            let by = event.delta.points(px(20.0));
            let across = match event.modifiers.shift && by.x.0 == 0.0 {
                true => by.y.0,
                false => by.x.0,
            };
            if across.abs() > by.y.0.abs() || event.modifiers.shift {
                if let Some(laid) = laid.get_untracked() {
                    left.set(laid.moved(across));
                }
            } else {
                zooms(wheeled(event), event.position.x.0);
            }
        })
        .on_pinch(move |event: &PinchEvent| zooms(pinched(event), event.position.x.0))
        .on_mouse_move(move |event: &MouseEvent| pointed.set(Some(event.position)))
        .on_mouse_leave(move |_: &MouseEvent| pointed.set(None))
        .child(bars.pointer_events(PointerEvents::None));
    view()
        .flex_none()
        .h(px(168.0))
        .border_t_1()
        .border_color(line())
        .test_id("months")
        .style_when(move || whole.with(Option::is_none), |s| s.hidden())
        .child(header.px(px(PAD)))
        .child(chart)
        .child(scrolls(laid, left))
}

/// The bar that scrolls it, once some of it is out of sight: its room is always kept
fn scrolls(laid: Memo<Option<Laid>>, left: Signal<f64>) -> View {
    let thumb = computed(move || laid.with(|laid| laid.filter(Laid::is_part).map(|of| of.thumb())));
    let held = signal(false);
    // Where the thumb is held, from its start
    let grab = Rc::new(Cell::new(0.0_f32));
    let to = move |x: f32, grab: f32| {
        if let Some(laid) = laid.get_untracked() {
            left.set(laid.scrolled(x - grab));
        }
    };
    let (taken, moved) = (grab.clone(), grab);
    view()
        .test_id("history-scroll")
        .flex_none()
        .h(px(10.0))
        .group()
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            let Some((start, long)) = thumb.get_untracked() else {
                return;
            };
            let x = event.location.x.0;
            // Pressed beside it, it comes under the pointer
            let on = (start..=start + long).contains(&x);
            taken.set(if on { x - start } else { long / 2.0 });
            held.set(true);
            to(x, taken.get());
        })
        .on_responder_move(move |event: &ResponderEvent| {
            if held.get_untracked() {
                to(event.location.x.0, moved.get());
            }
        })
        .on_responder_release(move |_: &ResponderEvent| held.set(false))
        .on_responder_terminate(move |_: &ResponderEvent| held.set(false))
        .child(
            view()
                .absolute()
                .test_id("history-thumb")
                .pointer_events(PointerEvents::None)
                .left(move || px(thumb.get().map_or(0.0, |(start, _)| start)))
                .w(move || px(thumb.get().map_or(0.0, |(_, long)| long)))
                .bottom(px(2.0))
                .h(px(4.0))
                .rounded(px(4.0))
                .bg(look::ink_4())
                .group_hover(|s| s.h(px(7.0)).bg(look::ink_3()))
                .style_when(move || held.get(), |s| s.h(px(7.0)).bg(look::ink_3()))
                .style_when(move || thumb.get().is_none(), |s| s.hidden()),
        )
}

/// Its days, and how high it is for all the flights and for those listed
struct Bar {
    days: (Day, Day),
    all: f64,
    listed: f64,
}

fn drawn(
    laid: &Laid,
    bars: &[Bar],
    listed: Option<(Day, Day)>,
    on_grip: bool,
    pointed: Option<(Day, Day)>,
    w: f32,
    h: f32,
) -> Painter {
    let high = (h - AXIS).max(1.0);
    let most = bars.iter().map(|bar| bar.all.max(bar.listed));
    let most = most.fold(0.0, f64::max).max(f64::MIN_POSITIVE);
    let mut p = Painter::new()
        .text_align(CanvasTextAlign::Left)
        .text_baseline(CanvasTextBaseline::Middle);
    if let Some((first, next)) = listed {
        let start = laid.x(first.max(laid.from)).max(0.0);
        let end = laid.x(next.min(laid.to)).min(w);
        if end > start {
            p = p
                .fill_color(color(ACCENT.opacity(0.12)))
                .begin_path()
                .rect(rect(start, 0.0, end - start, high))
                .fill()
                .fill_color(color(ACCENT.opacity(if on_grip { 1.0 } else { 0.5 })));
            // Its ends, that can be pulled
            for (day, x) in [(first, start), (next, end - 2.0)] {
                if (laid.from..=laid.to).contains(&day) && (0.0..=w).contains(&laid.x(day)) {
                    p = p.begin_path().rect(rect(x, 0.0, 2.0, high)).fill();
                }
            }
        }
    }
    let gap = if laid.grain == Grain::Day { 1.0 } else { 2.0 };
    for bar in bars {
        let (start, end) = (
            laid.x(bar.days.0.max(laid.from)),
            laid.x(bar.days.1.min(laid.to)),
        );
        let mut wide = (end - start - gap).max(1.5);
        let mut x = start + gap / 2.0;
        if laid.grain == Grain::Year && wide > 72.0 {
            (x, wide) = ((start + end) / 2.0 - 36.0, 72.0);
        }
        let is_left_out = pointed.is_some_and(|days| days != bar.days);
        let grey = color(look::ink_3().opacity(0.35));
        for (value, ink) in [(bar.all, grey), (bar.listed, color(ACCENT))] {
            if value <= 0.0 {
                continue;
            }
            // One flight among hundreds still shows
            let tall = ((value / most) as f32 * (high - 4.0)).max(2.0);
            p = p
                .global_alpha(if is_left_out { 0.45 } else { 1.0 })
                .fill_color(ink)
                .begin_path()
                .round_rect(
                    rect(x, high - tall, wide, tall),
                    px(1.5_f32.min(tall / 2.0).min(wide / 2.0)),
                )
                .fill()
                .global_alpha(1.0);
        }
    }
    p = p
        .fill_color(color(line()))
        .begin_path()
        .rect(rect(0.0, high, w, 1.0))
        .fill();
    names(p, laid, w, high)
}

/// The years, and the months that have the room
fn names(mut p: Painter, laid: &Laid, w: f32, high: f32) -> Painter {
    const BOLD: &str = "600 11px Inter, sans-serif";
    let y = high + AXIS / 2.0;
    let month = laid.scale * 30.4;
    let mut free = 0.0;
    // From the month before what is seen: its name may show
    let mut at = Grain::Month.around(laid.day(-40.0)).0.max(laid.from);
    while at < laid.to && laid.x(at) < w {
        let next = Grain::Month.around(at).1;
        let (of, x, is_first) = (day(at), laid.x(at), at == laid.from);
        // Not over the name of the next year, which tells more
        let is_alone = laid.x(Grain::Year.around(at).1) - x > 40.0;
        let is_year = of.month() == 1 || (is_first && month < 34.0 && is_alone);
        let shows = is_year
            || laid.grain != Grain::Year
                && (month >= 34.0 || (month >= 12.0 && of.month() % 3 == 1));
        at = next;
        if !shows {
            continue;
        }
        let (name, font, ink) = match is_year {
            true => (of.year().to_string(), BOLD, color(INK)),
            false => (
                of.strftime("%b").to_string(),
                look::CANVAS_FONT,
                color(look::ink_3()),
            ),
        };
        let wide = measure_text(font, &name).0;
        let x = match laid.grain {
            Grain::Year => x + (laid.scale * 365.0 - wide) / 2.0,
            _ => x + 1.0,
        };
        if x >= free && x + wide <= w {
            p = p.font(font).fill_color(ink).fill_text(&name, x, y);
            free = x + wide + 8.0;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: &str) -> Day {
        number(day.parse().unwrap())
    }

    fn one(day: &str, flights: u64) -> DayTotal {
        DayTotal {
            day: day.parse().unwrap(),
            flights,
            time: 60.0 * flights as f64,
        }
    }

    #[test]
    fn a_day_is_in_a_week_a_month_and_a_year() {
        let of = |grain: Grain| {
            let (first, next) = grain.around(at("2024-02-29"));
            (day(first).to_string(), day(next).to_string())
        };
        let told = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(of(Grain::Day), told("2024-02-29", "2024-03-01"));
        assert_eq!(of(Grain::Week), told("2024-02-26", "2024-03-04"));
        assert_eq!(of(Grain::Month), told("2024-02-01", "2024-03-01"));
        assert_eq!(of(Grain::Year), told("2024-01-01", "2025-01-01"));
    }

    #[test]
    fn it_goes_over_whole_months() {
        let of = |days: &[DayTotal]| {
            let (from, to) = over(days).unwrap();
            (day(from).to_string(), day(to).to_string())
        };
        assert_eq!(over(&[]), None);
        let long = [one("2020-03-10", 1), one("2026-12-16", 1)];
        assert_eq!(of(&long), ("2020-03-01".into(), "2027-01-01".into()));
        // Not a few days across the whole window
        let short = [one("2026-12-16", 1)];
        assert_eq!(of(&short), ("2026-07-01".into(), "2027-01-01".into()));
        // A clock that was never set
        let wrong = [one("1970-01-01", 1), one("2026-12-16", 1)];
        assert_eq!(day(over(&wrong).unwrap().0).year(), 1986);
    }

    #[test]
    fn the_zoom_chooses_the_bars_and_keeps_the_day_under_the_pointer() {
        let whole = (at("2020-01-01"), at("2027-01-01"));
        let mut laid = Laid::new(whole, 1000.0, None, 0.0);
        assert_eq!((laid.grain, laid.is_part()), (Grain::Month, false));
        assert_eq!(laid.bars().len(), 84);
        let under = laid.at(700.0);
        for grain in [Grain::Week, Grain::Day] {
            while laid.grain != grain {
                let (zoom, left) = laid.closer(1.3, 700.0);
                laid = Laid::new(whole, 1000.0, zoom, left);
                assert!((laid.at(700.0) - under).abs() < 0.1);
            }
        }
        assert!(laid.is_part() && laid.bars().len() < 220);
        // Its thumb held and moved goes over all of it
        let (start, long) = laid.thumb();
        assert!((laid.scrolled(start) - laid.moved(0.0)).abs() < 0.1);
        assert_eq!(laid.scrolled(0.0), f64::from(whole.0));
        assert!((laid.scrolled(1000.0 - long) - laid.moved(1e9)).abs() < 0.1);
        // It stops at both ends
        let end = Laid::new(whole, 1000.0, Some(laid.zoom), laid.moved(1e9));
        assert_eq!(end.day(999.0), at("2026-12-31"));
        assert_eq!(laid.moved(-1e9), f64::from(whole.0));
        // Farther than all of it, only the bars change
        while laid.grain != Grain::Year {
            let (zoom, left) = laid.closer(0.7, 500.0);
            laid = Laid::new(whole, 1000.0, zoom, left);
        }
        assert_eq!((laid.bars().len(), laid.is_part()), (7, false));
    }

    #[test]
    fn an_end_of_the_days_listed_is_pulled_to_the_ends_of_the_bars() {
        let laid = Laid::new((at("2026-01-01"), at("2027-01-01")), 400.0, Some(0.5), 0.0);
        assert_eq!(laid.grain, Grain::Month);
        let days = (at("2026-03-01"), at("2026-06-01"));
        let (start, end) = (laid.x(days.0), laid.x(days.1));
        assert_eq!(laid.grip(days, start - 4.0), Some((days.1, -4.0)));
        assert_eq!(laid.grip(days, end + 3.0), Some((days.0, 3.0)));
        assert_eq!(laid.grip(days, (start + end) / 2.0), None);
        let to = |stays: Day, of: &str| {
            let (first, next) = laid.pulled(stays, laid.x(at(of)));
            (day(first).to_string(), day(next).to_string())
        };
        let told = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(to(days.0, "2026-08-28"), told("2026-03-01", "2026-09-01"));
        assert_eq!(to(days.0, "2026-04-05"), told("2026-03-01", "2026-04-01"));
        assert_eq!(to(days.1, "2026-01-03"), told("2026-01-01", "2026-06-01"));
        // Past the other one, and never nothing
        assert_eq!(to(days.0, "2026-01-30"), told("2026-02-01", "2026-03-01"));
        assert_eq!(to(days.0, "2026-03-02"), told("2026-03-01", "2026-04-01"));
        assert_eq!(to(days.0, "2027-01-01"), told("2026-03-01", "2027-01-01"));
    }

    #[test]
    fn a_bar_adds_up_its_days() {
        let days = [
            one("2026-01-31", 1),
            one("2026-02-01", 2),
            one("2026-02-28", 4),
        ];
        let of = |grain: Grain| sum(&days, grain.around(at("2026-02-10")));
        assert_eq!(of(Grain::Month), (6, 360.0));
        assert_eq!(of(Grain::Year), (7, 420.0));
        assert_eq!(of(Grain::Week), (0, 0.0));
    }
}
