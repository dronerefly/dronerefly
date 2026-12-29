//! An open flight: its views, the panels of the one shown, and its time.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_display::details::Part;
use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::prelude::*;

use crate::flights::Entry;
use crate::icons::icon;
use crate::layout::{Along, Area, FOLDED, Handle, Node, Place, Side, TITLE};
use crate::look::{self, ACCENT, CONTENT, line};
use crate::map::{Map, map, modes};
use crate::panels::chart::{Hidden, chart, names};
use crate::panels::details::details;
use crate::panels::events::events;
use crate::panels::states::states;
use crate::panels::{Panel, painted};
use crate::player::Player;
use crate::timebar::timebar;
use crate::views::{Ready, ready};

/// How far a title goes before it is a drag, not a press
const DRAG: f32 = 5.0;
/// What a line between two panels is grabbed by
const GRIP: f32 = 9.0;

/// What an open flight keeps while another one shows
pub struct Opened {
    pub entry: Rc<Entry>,
    pub player: Rc<Player>,
    map: Rc<Map>,
    views: Vec<Ready>,
    /// The panels of each view, as the user left them
    layouts: Signal<Vec<Node>>,
    view: Signal<usize>,
    hidden: Hidden,
    /// Whether the timeline is the small one
    pub short: Signal<bool>,
    /// The panels the flight has something for
    panels: Vec<Panel>,
}

impl PartialEq for Opened {
    fn eq(&self, other: &Self) -> bool {
        self.entry == other.entry
    }
}

impl Opened {
    pub fn new(entry: &Rc<Entry>) -> Rc<Opened> {
        let player = Player::new(entry.flight.clone());
        let views = ready(&entry.flight);
        let all = Area {
            w: 1000.0,
            h: 1000.0,
            ..Area::default()
        };
        let mut panels = vec![Panel::Map];
        for view in &views {
            let (places, _) = view.layout.places(all, &|_| true);
            panels.extend(places.iter().map(|place| place.panel));
        }
        panels.retain(|panel| panel.is_in(&entry.flight));
        Rc::new(Opened {
            entry: entry.clone(),
            map: Map::new(&player),
            layouts: signal(views.iter().map(|view| view.layout.clone()).collect()),
            views,
            view: signal(0),
            hidden: signal(Vec::new()),
            short: signal(false),
            panels,
            player,
        })
    }

    /// Shows one of the views, by its place in their bar
    pub fn show(&self, index: usize) {
        if index < self.views.len() {
            self.view.set(index);
        }
    }

    fn change(&self, change: impl FnOnce(&mut Node)) {
        let view = self.view.get_untracked();
        self.layouts.update(|layouts| change(&mut layouts[view]));
    }
}

pub fn flight(tab: &Rc<Opened>) -> View {
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(views(tab))
        .child(panels(tab))
        .child(timebar(&tab.player, tab.short))
}

fn views(tab: &Rc<Opened>) -> View {
    let buttons = tab.views.iter().enumerate().map(|(index, ready)| {
        let (shown, tab) = (tab.view, tab.clone());
        view()
            .flex_row()
            .items_center()
            .h(px(30.0))
            .px(px(11.0))
            .gap(px(7.0))
            .rounded(px(7.0))
            .hover(|s| s.bg(look::hover()))
            .style_when(move || shown.get() == index, |s| s.bg(look::on()))
            .label(ready.name)
            .on_press(move || tab.show(index))
            .child(icon(ready.icon).size(px(15.0)).text_color(look::ink_2()))
            .child(text(ready.name).font_weight(FontWeight::MEDIUM))
    });
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(44.0))
        .px(px(8.0))
        .gap(px(2.0))
        .border_b_1()
        .border_color(line())
        .children(buttons)
}

/// The panels of the view shown, each at its place
fn panels(tab: &Rc<Opened>) -> View {
    let size = signal((0.0_f32, 0.0_f32));
    // Where a panel being dragged would go
    let drop = signal(None::<Area>);
    let of = tab.clone();
    let placed = computed(move || {
        let (w, h) = size.get();
        let whole = Area {
            w,
            h,
            ..Area::default()
        };
        let layouts = of.layouts.get();
        let has = |panel: Panel| of.panels.contains(&panel);
        let (mut places, handles) = layouts[of.view.get()].places(whole, &has);
        // The map stays, without room, in the views without it: it keeps its land and its camera
        if has(Panel::Map) && !places.iter().any(|place| place.panel == Panel::Map) {
            places.push(Place {
                panel: Panel::Map,
                area: Area::default(),
                folded: false,
                upright: false,
                last: false,
            });
        }
        // In an order that no move changes
        places.sort_by_key(|place| place.panel.id());
        (places, handles)
    });
    let (shown, lined) = (tab.clone(), tab.clone());
    let zone = move || drop.get().unwrap_or_default();
    view()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(each(
            move || placed.get().0,
            |place| place.panel,
            move |place, _| panel(&shown, place, placed, drop),
        ))
        .child(each(
            move || placed.get().1,
            |handle| (handle.path.clone(), handle.between),
            move |handle, _| splitter(&lined, handle),
        ))
        .child(
            at(view(), zone)
                .pointer_events(PointerEvents::None)
                .bg(ACCENT.opacity(0.28))
                .border_2()
                .border_color(ACCENT)
                .style_when(move || drop.get().is_none(), |s| s.hidden()),
        )
}

/// A view in an area
fn at(view: View, area: impl Fn() -> Area + Copy + 'static) -> View {
    view.absolute()
        .left(move || px(area().x))
        .top(move || px(area().y))
        .w(move || px(area().w))
        .h(move || px(area().h))
}

type Placed = Memo<(Vec<Place>, Vec<Handle>)>;

fn panel(
    tab: &Rc<Opened>,
    place: ReadSignal<Place>,
    placed: Placed,
    drop: Signal<Option<Area>>,
) -> View {
    let which = place.get_untracked().panel;
    let (folded, upright) = (
        computed(move || place.get().folded),
        computed(move || place.get().upright),
    );
    let player = &tab.player;
    let content: AnyElement = match which {
        Panel::Map => map(&tab.map).into_element(),
        Panel::States => states(player).into_element(),
        Panel::Events => events(player).into_element(),
        Panel::Details => details(player, Part::All).into_element(),
        Panel::Batteries => details(player, Part::Batteries).into_element(),
        Panel::Chart(of) => {
            let times = computed(move || place.get().last);
            chart(of, player, tab.hidden, times).into_element()
        }
    };
    let aside: Vec<View> = match which {
        Panel::Map => vec![modes(&tab.map)],
        Panel::Chart(of) => names(of, player, tab.hidden),
        _ => Vec::new(),
    };
    let title = view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(TITLE))
        .overflow_hidden()
        .style_when(move || upright.get(), |s| s.hidden())
        .child(grip(tab, which, placed, drop))
        .child(
            text(which.title())
                .ml(px(14.0))
                .mr(px(8.0))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_shrink_1()
                .overflow_hidden()
                .style_when(move || folded.get(), |s| s.hidden())
                .children(aside),
        );
    let side = view()
        .absolute()
        .inset_0()
        .style_when(move || !upright.get(), |s| s.hidden())
        .child(painted(move |_, _| {
            Painter::new()
                .translate(FOLDED / 2.0, 12.0)
                .rotate(Radians(std::f32::consts::FRAC_PI_2))
                .font("600 12px Inter, sans-serif")
                .text_baseline(CanvasTextBaseline::Middle)
                .fill_color(color(look::ink_2()))
                .fill_text(which.title(), 0.0, 0.0)
        }))
        .child(grip(tab, which, placed, drop));
    at(view(), move || place.get().area)
        .test_id(which.id())
        .overflow_hidden()
        .bg(CONTENT)
        .child(title)
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .style_when(move || folded.get(), |s| s.hidden())
                .child(content),
        )
        .child(side)
}

/// Under a title: a press folds the panel, a drag takes it beside another
fn grip(tab: &Rc<Opened>, which: Panel, placed: Placed, drop: Signal<Option<Area>>) -> View {
    let target = Rc::new(Cell::new(None::<(Panel, Side)>));
    let dragged = Rc::new(Cell::new(false));
    let (aimed, moved, let_go) = (target.clone(), dragged.clone(), tab.clone());
    let folded = tab.clone();
    view()
        .absolute()
        .inset_0()
        .label(which.title())
        .hover(|s| s.bg(look::hover()))
        .on_press(move || folded.change(|layout| layout.toggle_fold(which)))
        .claim_touches(TouchClaim::on_move())
        .on_responder_move(move |event: &ResponderEvent| {
            let by = event.gesture.delta;
            if by.x.0.abs().max(by.y.0.abs()) > DRAG {
                moved.set(true);
            }
            if !moved.get() {
                return;
            }
            let over = placed.with_untracked(|(places, _)| {
                let own = places.iter().find(|place| place.panel == which)?.area;
                let pointer = [own.x + event.location.x.0, own.y + event.location.y.0];
                let over = places.iter().find(|place| place.area.has(pointer))?;
                let side = over.area.side(pointer);
                (over.panel != which).then_some((over.panel, side, over.area.half(side)))
            });
            aimed.set(over.map(|(panel, side, _)| (panel, side)));
            drop.set(over.map(|(_, _, area)| area));
        })
        .on_responder_release(move |_: &ResponderEvent| {
            drop.set(None);
            dragged.set(false);
            if let Some((to, side)) = target.take() {
                let_go.change(|layout| *layout = layout.moved(which, to, side));
            }
        })
}

/// The line between two panels
fn splitter(tab: &Rc<Opened>, handle: ReadSignal<Handle>) -> View {
    let along = handle.get_untracked().along;
    let grabbed = Rc::new(Cell::new(0.0_f32));
    let (start, held) = (grabbed.clone(), signal(false));
    let tab = tab.clone();
    let area = move || {
        let area = handle.get().area;
        let more = (GRIP - 1.0) / 2.0;
        match along {
            Along::Row => Area {
                x: area.x - more,
                w: GRIP,
                ..area
            },
            Along::Column => Area {
                y: area.y - more,
                h: GRIP,
                ..area
            },
        }
    };
    let ink = view()
        .bg(line())
        .group_hover(|s| s.bg(ACCENT))
        .style_when(move || held.get(), |s| s.bg(ACCENT));
    let (ink, cursor) = match along {
        Along::Row => (ink.w(px(1.0)).h_full(), Cursor::ColResize),
        Along::Column => (ink.h(px(1.0)).w_full(), Cursor::RowResize),
    };
    at(view(), area)
        .group()
        .items_center()
        .justify_center()
        .cursor(cursor)
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |_: &ResponderEvent| {
            start.set(handle.get_untracked().first);
            held.set(true);
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = match along {
                Along::Row => event.gesture.delta.x.0,
                Along::Column => event.gesture.delta.y.0,
            };
            let handle = handle.get_untracked();
            tab.change(|layout| layout.pull(&handle, grabbed.get() + by));
        })
        .on_responder_release(move |_: &ResponderEvent| held.set(false))
        .child(ink)
}
