//! An open flight: its views, the panels of the one shown, and its time.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::details::Part;
use dronerefly_model::Flight;
use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::prelude::*;

use crate::flights::Entry;
use crate::icons::{self, icon};
use crate::in_place::in_place;
use crate::info::Written;
use crate::layout::{Along, Area, FOLDED, Handle, Node, Place, Side, TITLE, leaf, row};
use crate::look::{self, ACCENT, CONTENT, Clicked, icon_button, line, pressed_icon, small};
use crate::map::{Displayed, Map, OWN, display_button, map};
use crate::menu::{Dialogs, Row, button, check, menu_at};
use crate::panels::analyser::{Analyser, Slot};
use crate::panels::attitude::attitude;
use crate::panels::chart::{Hidden, chart, names};
use crate::panels::details::details;
use crate::panels::events::events;
use crate::panels::frames::Frames;
use crate::panels::proximity::proximity;
use crate::panels::snapshots::Snapshots;
use crate::panels::states::states;
use crate::panels::step::Step;
use crate::panels::sticks::sticks;
use crate::panels::thrust::thrust;
use crate::panels::{Panel, catalog, painted};
use crate::player::Player;
use crate::reorder::{self, DRAG, Reorder};
use crate::settings::{hides_serials, units};
use crate::timebar::timebar;
use crate::views::ready;

/// How far a title is dragged before its panel moves: as far as a press may go and still be one
/// What a line between two panels is grabbed by
const GRIP: f32 = 9.0;

/// A view of the flight: ready, or the user's own
#[derive(Clone, PartialEq)]
struct Kept {
    id: usize,
    name: String,
    icon: &'static str,
    layout: Node,
    /// What the display of its map is kept under
    key: String,
    /// What a view ready goes back to
    original: Option<Node>,
}

impl Kept {
    fn has_map(&self) -> bool {
        self.layout.panels().contains(&Panel::Map)
    }

    fn is_changed(&self) -> bool {
        self.original
            .as_ref()
            .is_some_and(|ready| *ready != self.layout)
    }
}

/// What an open flight keeps while another one shows
pub struct Opened {
    pub entry: Rc<Entry>,
    /// Its name, which may change while it is open
    pub title: Signal<SharedString>,
    pub player: Rc<Player>,
    map: Rc<Map>,
    views: Signal<Vec<Kept>>,
    /// The id of the view shown
    view: Signal<usize>,
    /// The view whose name is typed in its tab
    renaming: Signal<Option<usize>>,
    /// The panel shown alone, over the others of its view
    alone: Signal<Option<Panel>>,
    hidden: Hidden,
    step: Step,
    snapshots: Snapshots,
    frames: Frames,
    analysers: Vec<(Slot, Rc<Analyser>)>,
    /// The panels the flight has something for
    panels: Vec<Panel>,
    /// Of all the above
    owner: Owner,
}

impl PartialEq for Opened {
    fn eq(&self, other: &Self) -> bool {
        self.entry.id == other.entry.id
    }
}

impl Opened {
    pub fn new(entry: &Rc<Entry>, flight: &Arc<Flight>) -> Rc<Opened> {
        let player = Player::new(flight.clone());
        let (of, read) = (Rc::downgrade(&player), flight.clone());
        spawn(async move {
            let ground = crate::relief::under(&read).await;
            // Its tab may be closed since
            if let (Some(player), Some(ground)) = (of.upgrade(), ground) {
                player.set_ground(ground);
            }
        });
        let views: Vec<Kept> = ready(flight)
            .into_iter()
            .enumerate()
            .map(|(id, view)| Kept {
                id,
                name: view.name.to_owned(),
                icon: view.icon,
                key: view.name.to_owned(),
                original: Some(view.layout.clone()),
                layout: view.layout,
            })
            .collect();
        let mapped = views.iter().find(|view| view.has_map());
        let first = mapped.map_or(String::new(), |view| view.key.clone());
        let panels = catalog().into_iter().flat_map(|(_, panels)| panels);
        let panels: Vec<Panel> = panels.filter(|panel| panel.is_in(flight)).collect();
        let analysers = Slot::ALL
            .into_iter()
            .filter(|slot| panels.contains(&Panel::Analyser(*slot)))
            .map(|slot| (slot, Analyser::new(slot, flight)))
            .collect();
        Rc::new(Opened {
            title: signal(entry.title.clone()),
            entry: entry.clone(),
            map: Map::new(&player, first),
            views: signal(views),
            view: signal(0),
            renaming: signal(None),
            alone: signal(None),
            hidden: signal(Vec::new()),
            step: Step::new(),
            snapshots: Snapshots::new(),
            frames: Frames::new(&player),
            analysers,
            panels,
            player,
            owner: Owner::current(),
        })
    }

    /// Lets go of what the flight took, once nothing draws it any more
    pub fn let_go(&self) {
        self.owner.dispose();
        self.player.let_go();
    }

    /// Shows the view of the same name as another flight does, if there is one
    pub fn show_as(&self, other: &Opened) {
        let Some(shown) = untracked(|| other.shown()) else {
            return;
        };
        let same = self.views.with_untracked(|views| {
            let same = views.iter().find(|view| view.key == shown.key);
            same.map(|view| view.id)
        });
        if let Some(id) = same {
            self.pick(id);
        }
    }

    /// Shows one of the views, by its place in their bar
    pub fn show(&self, index: usize) {
        let id = self
            .views
            .with_untracked(|views| views.get(index).map(|view| view.id));
        if let Some(id) = id {
            self.pick(id);
        }
    }

    fn pick(&self, id: usize) {
        self.alone.set(None);
        self.view.set(id);
    }

    fn shown(&self) -> Option<Kept> {
        let id = self.view.get();
        self.views
            .with(|views| views.iter().find(|view| view.id == id).cloned())
    }

    fn edit(&self, id: usize, edit: impl FnOnce(&mut Kept)) {
        self.views.update(|views| {
            if let Some(view) = views.iter_mut().find(|view| view.id == id) {
                edit(view);
            }
        });
    }

    fn change(&self, change: impl FnOnce(&mut Node)) {
        self.edit(self.view.get_untracked(), |view| change(&mut view.layout));
    }

    /// Adds a view of the user's own, shows it and asks for its name; its map shows what the one
    /// of the view of the key `like` does
    fn add(&self, name: &str, icon: &'static str, layout: Node, like: Option<&str>) {
        let (id, name) = self.views.with_untracked(|views| {
            let id = views.iter().map(|view| view.id + 1).max().unwrap_or(0);
            let names: Vec<&str> = views.iter().map(|view| view.name.as_str()).collect();
            (id, apart(name, &names))
        });
        let key = format!("{OWN}{}/{id}", self.entry.id);
        if let Some(like) = like {
            Displayed::copy(like, &key);
        }
        self.views.update(|views| {
            views.push(Kept {
                key,
                id,
                name,
                icon,
                layout,
                original: None,
            });
        });
        self.pick(id);
        self.renaming.set(Some(id));
    }

    fn delete(&self) {
        let id = self.view.get_untracked();
        let next = self.views.with_untracked(|views| {
            let at = views.iter().position(|view| view.id == id)?;
            let beside = at.checked_sub(1).unwrap_or(at + 1);
            Some(views.get(beside)?.id)
        });
        // The last one stays
        let Some(next) = next else { return };
        self.pick(next);
        self.views
            .update(|views| views.retain(|view| view.id != id));
    }

    fn analyser(&self, slot: Slot) -> Option<&Rc<Analyser>> {
        let known = self.analysers.iter().find(|(other, _)| *other == slot);
        known.map(|(_, analyser)| analyser)
    }

    /// The name of a panel, which an analyser changes with its analysis
    fn title(&self, panel: Panel) -> impl Fn() -> &'static str + Clone + 'static + use<> {
        let kind = match panel {
            Panel::Analyser(slot) => self.analyser(slot).map(|analyser| analyser.kind),
            _ => None,
        };
        move || kind.map_or(panel.title(), |kind| kind.get().label())
    }
}

/// A name, with a number after it when it is taken
fn apart(name: &str, taken: &[&str]) -> String {
    let numbered = (2..).map(|n| format!("{name} {n}"));
    let mut names = std::iter::once(name.to_owned()).chain(numbered);
    names
        .find(|name| !taken.contains(&name.as_str()))
        .expect("one of them is free")
}

/// An open flight, with what is written about it in its details
pub fn flight(tab: &Rc<Opened>, dialogs: Dialogs, written: Written) -> View {
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(views(tab, dialogs))
        .child(panels(tab, dialogs, written))
        .child(timebar(&tab.player))
}

fn views(tab: &Rc<Opened>, dialogs: Dialogs) -> View {
    let (all, of) = (tab.views, tab.clone());
    // The view whose menu is open, and where
    let asked = signal(None::<(usize, Point<Points>)>);
    let order = Reorder::new(
        move || all.with_untracked(|all| all.iter().map(|view| view.id).collect()),
        move |which, before| {
            all.update(|all| reorder::take(all, |view| view.id, &which, before.as_ref()));
        },
    );
    let mark = order.mark();
    let buttons = each(
        move || all.get(),
        |view| view.id,
        move |kept, _| {
            let (id, icon_of) = kept.with_untracked(|kept| (kept.id, kept.icon));
            let (shown, tab, on) = (of.view, of.clone(), of.clone());
            let (renaming, renamed) = (of.renaming, of.clone());
            let name = move || {
                kept.with(|kept| match kept.is_changed() {
                    true => SharedString::from(format!("{} *", kept.name)),
                    false => SharedString::from(kept.name.clone()),
                })
            };
            // What the menu does is seen: it is on the view shown
            let ask = Rc::new(move |at| {
                on.pick(id);
                asked.set(Some((id, at)));
            });
            let held = ask.clone();
            let button = view()
                .flex_row()
                .items_center()
                .flex_none()
                .h(px(30.0))
                .px(px(11.0))
                .gap(px(7.0))
                .rounded(px(7.0))
                .hover(|s| s.bg(look::hover()))
                .style_when(move || shown.get() == id, |s| s.bg(look::on()))
                .test_id("view")
                .label(name)
                .on_click(move |press: &PressEvent| match press.clicks {
                    2 => renaming.set(Some(id)),
                    _ => tab.pick(id),
                })
                .on_context_menu(move |event: &ContextMenuEvent| ask(event.page_position))
                .on_long_press(move |press: &PressEvent| held(press.page_position))
                .child(icon(icon_of).size(px(15.0)).text_color(look::ink_2()))
                .child(dynamic(move || match renaming.get() {
                    Some(which) if which == id => {
                        let renamed = renamed.clone();
                        let now = kept.with_untracked(|kept| kept.name.clone());
                        in_place(&now, move |name| {
                            // A name was typed, not taken off
                            if let Some(name) = name.filter(|name| !name.is_empty()) {
                                renamed.edit(id, |view| view.name = name);
                            }
                            if renaming.get_untracked() == Some(id) {
                                renaming.set(None);
                            }
                        })
                        .w(px(130.0))
                        .h(px(22.0))
                        .into_element()
                    }
                    _ => text(name)
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1u32)
                        .into_element(),
                }));
            order.tab(id, button)
        },
    );
    let (new, acted) = (tab.clone(), tab.clone());
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(44.0))
        .px(px(8.0))
        .gap(px(2.0))
        .border_b_1()
        .border_color(line())
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_shrink_1()
                .overflow_hidden()
                .gap(px(2.0))
                .child(buttons)
                .child(mark),
        )
        .child(icon_button(icons::ADD, "New view", move || {
            new.add("New view", icons::OVERVIEW, row(1.0, []), None);
        }))
        .child(menu_at(asked, move |_| view_rows(&acted, dialogs)))
}

/// What can be done with the view shown
fn view_rows(tab: &Rc<Opened>, dialogs: Dialogs) -> Vec<Row> {
    let Some(shown) = tab.shown() else {
        return Vec::new();
    };
    let (adding, renamed, copied) = (tab.clone(), tab.clone(), tab.clone());
    let (reset, deleted) = (tab.clone(), tab.clone());
    let (id, copy) = (shown.id, shown.clone());
    let mut rows = vec![
        Row::act(icons::ADD, "Add a panel", "", move || {
            add_panel(&adding, dialogs)
        }),
        Row::Line,
        Row::act(icons::PENCIL, "Rename", "", move || {
            renamed.renaming.set(Some(id))
        }),
        Row::act(icons::COPY, "Duplicate", "", move || {
            copied.add(&copy.name, copy.icon, copy.layout.clone(), Some(&copy.key));
        }),
    ];
    if shown.is_changed() {
        rows.push(Row::act(
            icons::RESET,
            "Reset to the original",
            "",
            move || {
                reset.edit(id, |view| {
                    if let Some(original) = view.original.clone() {
                        view.layout = original;
                    }
                });
            },
        ));
    }
    if tab.views.with(|views| views.len() > 1) {
        rows.push(Row::act(icons::TRASH, "Delete", "", move || {
            deleted.delete()
        }));
    }
    rows
}

/// Every panel there is: those of the view checked, those without data in this flight faint
fn add_panel(tab: &Rc<Opened>, dialogs: Dialogs) {
    let tab = tab.clone();
    dialogs.show("Add a panel", 860.0, move || {
        let there = tab.shown().map_or(Vec::new(), |view| view.layout.panels());
        let mut without = 0;
        let mut columns: [Vec<View>; 3] = Default::default();
        for (index, (group, panels)) in catalog().into_iter().enumerate() {
            let rows = panels.into_iter().map(|panel| {
                let (has, on) = (tab.panels.contains(&panel), there.contains(&panel));
                without += usize::from(!has);
                let tab = tab.clone();
                let row = view()
                    .flex_row()
                    .items_center()
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded(px(look::RADIUS))
                    .child(text(panel.title()).flex_1().number_of_lines(1u32))
                    .child(check(on));
                match has && !on {
                    true => row
                        .label(panel.title())
                        .hover(|s| s.bg(look::hover()))
                        .on_click(move || {
                            dialogs.close();
                            tab.alone.set(None);
                            tab.change(|layout| *layout = layout.with(panel));
                        }),
                    false if has => row,
                    false => row.opacity(0.42),
                }
            });
            let group = view()
                .pb(px(12.0))
                .child(
                    small(group)
                        .px(px(10.0))
                        .py(px(5.0))
                        .text_color(look::ink_3()),
                )
                .children(rows.collect::<Vec<_>>());
            // Two short ones over each other, then the long ones
            let column = [0, 1, 1, 0, 2, 2][index];
            columns[column].push(group);
        }
        let foot = match without {
            0 => String::new(),
            1 => "1 panel without data in this flight".to_owned(),
            n => format!("{n} panels without data in this flight"),
        };
        view()
            .flex_shrink_1()
            .child(scroll().flex_shrink_1().child(
                view().flex_row().px(px(10.0)).gap(px(8.0)).children(
                    columns.map(|groups| view().flex_1().min_w(px(0.0)).children(groups)),
                ),
            ))
            .child(
                small(foot)
                    .px(px(20.0))
                    .py(px(10.0))
                    .text_color(look::ink_3()),
            )
    });
}

/// The panels of the view shown, each at its place
fn panels(tab: &Rc<Opened>, dialogs: Dialogs, written: Written) -> View {
    // Each view has a map of its own to the eye: they share the land
    let of = tab.clone();
    let mapped = computed(move || of.shown().filter(Kept::has_map).map(|view| view.key));
    let map = tab.map.clone();
    effect(move || {
        if let Some(view) = mapped.get() {
            untracked(|| map.turn_to(&view));
        }
    });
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
        let has = |panel: Panel| of.panels.contains(&panel);
        let layout = of.shown().map_or(row(1.0, []), |view| view.layout);
        let alone = of
            .alone
            .get()
            .filter(|panel| layout.panels().contains(panel));
        let (mut places, handles) = match alone {
            Some(panel) => leaf(panel, 1.0).places(whole, &has),
            None => layout.places(whole, &has),
        };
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
    let (of, adding) = (tab.clone(), tab.clone());
    // Why there is nothing to see
    let nothing = computed(move || {
        let panels = of.shown()?.layout.panels();
        match panels.iter().any(|panel| of.panels.contains(panel)) {
            true => None,
            false if panels.is_empty() => Some("This view is empty."),
            false => Some("None of these panels has data in this flight."),
        }
    });
    view()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(each(
            move || placed.get().0,
            |place| place.panel,
            move |place, _| panel(&shown, place, placed, drop, dialogs, &written),
        ))
        .child(each(
            move || placed.get().1,
            |handle| (handle.path.clone(), handle.between),
            move |handle, _| splitter(&lined, handle),
        ))
        .child(dynamic(move || {
            let adding = adding.clone();
            let add = button("Add a panel", true, move || add_panel(&adding, dialogs));
            nothing.get().map(|says| {
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .gap(px(12.0))
                    .child(text(says).text_color(look::ink_2()))
                    .child(add)
            })
        }))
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
    dialogs: Dialogs,
    written: &Written,
) -> View {
    let which = place.get_untracked().panel;
    let (folded, upright) = (
        computed(move || place.get().folded),
        computed(move || place.get().upright),
    );
    let player = &tab.player;
    let (of, shown, own) = (tab.clone(), player.clone(), written.clone());
    let content = move || match which {
        Panel::Map => map(&of.map).into_element(),
        Panel::States => states(&shown).into_element(),
        Panel::Events => events(&shown).into_element(),
        Panel::Details => details(&shown, Part::All, &own).into_element(),
        Panel::Batteries => details(&shown, Part::Batteries, &own).into_element(),
        Panel::Attitude => attitude(&shown).into_element(),
        Panel::Thrust => thrust(&shown).into_element(),
        Panel::Sticks => sticks(&shown).into_element(),
        Panel::Proximity => proximity(&shown).into_element(),
        Panel::Step => of.step.panel(&shown).into_element(),
        Panel::Snapshots => of.snapshots.panel(&shown, dialogs).into_element(),
        Panel::Frames => of.frames.panel(&shown).into_element(),
        Panel::Analyser(slot) => match of.analyser(slot) {
            Some(analyser) => analyser.panel(&shown).into_element(),
            None => view().into_element(),
        },
        Panel::Chart(which) => {
            let times = computed(move || place.get().last);
            chart(which, &shown, of.hidden, times).into_element()
        }
    };
    let grounded = player.grounded;
    // With more to show once the ground came
    let of_ground = matches!(which, Panel::Map | Panel::Chart(_));
    // Its units and what it hides are set for the whole app: it is made again with others
    let content = match which {
        // Apart from the rest, not to be made again while the user writes
        Panel::Map | Panel::Details | Panel::Batteries => content(),
        _ => dynamic(move || {
            let _ = (units(), hides_serials());
            if of_ground {
                grounded.get();
            }
            untracked(&content)
        })
        .into_element(),
    };
    let (of, shown) = (tab.clone(), player.clone());
    let aside = move || match which {
        Panel::Map => vec![display_button(&of.map)],
        Panel::Step => of.step.names(),
        Panel::Frames => of.frames.menus(&shown),
        Panel::Analyser(slot) => of
            .analyser(slot)
            .map_or(Vec::new(), |analyser| analyser.menus(&shown)),
        Panel::Chart(which) => names(which, &shown, of.hidden),
        _ => Vec::new(),
    };
    let aside = dynamic(move || {
        let _ = units();
        if of_ground {
            grounded.get();
        }
        untracked(&aside)
    });
    let name = tab.title(which);
    let title = view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(TITLE))
        .overflow_hidden()
        .style_when(move || upright.get(), |s| s.hidden())
        .child(grip(tab, which, placed, drop))
        .child(
            text(move || SharedString::from(name()))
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
                .child(aside),
        )
        .child(view().flex_1())
        .child(
            view()
                .flex_row()
                .flex_none()
                .pr(px(6.0))
                .style_when(move || folded.get(), |s| s.hidden())
                .children(tools(tab, which)),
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

/// Shows a panel alone, or takes it out of its view
fn tools(tab: &Rc<Opened>, which: Panel) -> [AnyElement; 2] {
    let alone = tab.alone;
    let is_alone = computed(move || alone.get() == Some(which));
    let small = |path, name, press: Rc<dyn Fn()>| {
        pressed_icon(icon(path), name, move || press())
            .size(px(22.0))
            .opacity(0.7)
    };
    let resize = dynamic(move || {
        let (path, name) = match is_alone.get() {
            true => (icons::REDUCE, "Back to the view"),
            false => (icons::ENLARGE, "Enlarge"),
        };
        let to = (!is_alone.get()).then_some(which);
        small(path, name, Rc::new(move || alone.set(to)))
    });
    let tab = tab.clone();
    let remove = small(
        icons::CLOSE,
        "Remove from the view",
        Rc::new(move || {
            alone.set(None);
            tab.change(|layout| *layout = layout.removed(which));
        }),
    );
    [resize, remove.into_element()]
}

/// Under a title: a press folds the panel, a drag takes it beside another
fn grip(tab: &Rc<Opened>, which: Panel, placed: Placed, drop: Signal<Option<Area>>) -> View {
    let target = Rc::new(Cell::new(None::<(Panel, Side)>));
    let (aimed, lost, let_go) = (target.clone(), target.clone(), tab.clone());
    let (folded, name) = (tab.clone(), tab.title(which));
    view()
        .absolute()
        .inset_0()
        .label(move || SharedString::from(name()))
        .hover(|s| s.bg(look::hover()))
        .on_click(move || folded.change(|layout| layout.toggle_fold(which)))
        // Only past a few points: a drag takes the press away, and a hand moves a little as it presses
        .claim_touches(TouchClaim::on_move().ask(|request: &ClaimRequest| {
            let by = request.event.gesture.delta;
            if by.x.0.abs().max(by.y.0.abs()) > DRAG {
                request.claim();
            }
        }))
        .on_responder_move(move |event: &ResponderEvent| {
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
            if let Some((to, side)) = target.take() {
                let_go.change(|layout| *layout = layout.moved(which, to, side));
            }
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            drop.set(None);
            lost.set(None);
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
            tab.change(|layout| layout.pull(&handle, grabbed.get(), by));
        })
        .on_responder_release(move |_: &ResponderEvent| held.set(false))
        .child(ink)
}
