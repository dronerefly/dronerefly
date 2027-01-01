//! An open flight: its views, the panels of the one shown, and its time.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::details::Part;
use dronerefly_model::{Flight, LogKind};
use nsh_core::FadingEdge;
use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::element::after_render;
use nsh_core::prelude::*;

use crate::controls::button;
use crate::current::Current;
use crate::export;
use crate::flights::Entry;
use crate::icons::{self, icon};
use crate::in_place::in_place;
use crate::info::Written;
use crate::layout::{Along, Area, FOLDED, Handle, Node, Place, Side, TITLE, row};
use crate::look::{self, ACCENT, CONTENT, Clicked, icon_button, line, pressed_icon, small};
use crate::map::{Displayed, Map, display_button, map, pane};
use crate::menu::{Dialogs, Row, check, drops, menu_on, menu_under};
use crate::notices::{More, Says};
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
use crate::phone::{is_lying, is_phone};
use crate::player::Player;
use crate::reorder::{self, DRAG, Reorder};
use crate::settings::{hides_serials, settings, units};
use crate::slide::{share, slide_up};
use crate::sounds::Tone;
use crate::timebar::{self, timebar};
use crate::views::{Arranged, Own, Ready, Which, ready};

/// How far a title is dragged before its panel moves: as far as a press may go and still be one
/// What a line between two panels is grabbed by
const GRIP: f32 = 9.0;

/// A view of the flight, as the user arranged it
#[derive(Clone, PartialEq)]
struct Kept {
    id: Which,
    name: String,
    icon: &'static str,
    layout: Node,
    /// A view ready whose panels were moved
    is_changed: bool,
}

impl Kept {
    fn has_map(&self) -> bool {
        self.layout.panels().contains(&Panel::Map)
    }
}

/// Tells the user something, in a notice
pub type Say = Rc<dyn Fn(Says, More)>;

/// What an open flight keeps while another one shows
pub struct Opened {
    pub entry: Rc<Entry>,
    /// Its name, which may change while it is open
    pub title: Signal<SharedString>,
    pub player: Rc<Player>,
    map: Rc<Map>,
    /// The views ready are those of its kind
    kind: LogKind,
    ready: Rc<Vec<Ready>>,
    /// Those ready, then the user's own
    views: Memo<Vec<Kept>>,
    /// The view shown
    view: Signal<Which>,
    /// The view whose name is typed in its tab
    renaming: Signal<Option<Which>>,
    /// The panel shown alone, over the whole window
    alone: Signal<Option<Panel>>,
    /// The one enlarged last, while it goes back to its place too
    over: Signal<Option<Panel>>,
    /// How far it is to the whole window, from 0 to 1
    grown: Signal<f32>,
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
        let kind = LogKind::of(&flight.meta);
        let ready = Rc::new(ready(flight));
        let (all, own, of) = (settings().views, settings().own_views, ready.clone());
        let views = computed(move || {
            let arranged = all.with(|all| all.get(&kind).cloned().unwrap_or_default());
            own.with(|own| views_of(&of, &arranged, own))
        });
        let first = views.with_untracked(|views| {
            let mapped = views.iter().find(|view| view.has_map());
            mapped.map_or(String::new(), |view| view.id.key())
        });
        let panels = catalog().into_iter().flat_map(|(_, _, panels)| panels);
        let panels: Vec<Panel> = panels.filter(|panel| panel.is_in(flight)).collect();
        let analysers = Slot::ALL
            .into_iter()
            .filter(|slot| panels.contains(&Panel::Analyser(*slot)))
            .map(|slot| (slot, Analyser::new(slot, flight)))
            .collect();
        let alone = signal(None);
        Rc::new(Opened {
            title: signal(entry.title.clone()),
            entry: entry.clone(),
            map: Map::new(&player, first),
            view: signal(Which::Ready(ready.first().map_or("", |view| view.name))),
            kind,
            ready,
            views,
            renaming: signal(None),
            alone,
            over: signal(None),
            grown: share(move || alone.get().is_some()),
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

    /// Shows the same view as another flight does, if there is one
    pub fn show_as(&self, other: &Opened) {
        let Some(shown) = untracked(|| other.shown()) else {
            return;
        };
        let same = self.views.with_untracked(|views| {
            let same = views.iter().find(|view| view.id == shown.id);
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

    /// The names of the views, in their order, and which one is shown
    pub fn names(&self) -> Vec<(String, bool)> {
        let shown = self.shown().map(|view| view.id);
        self.views.with(|views| {
            let names = views.iter();
            names
                .map(|view| (view.name.clone(), shown == Some(view.id)))
                .collect()
        })
    }

    /// The panel that has the whole window, followed
    pub fn enlarged(&self) -> Option<Panel> {
        let alone = self.alone.get()?;
        let is_there = self.shown()?.layout.panels().contains(&alone);
        is_there.then_some(alone)
    }

    /// How much of the window a panel took from what is around it, followed: from 0 to 1
    pub fn grown(&self) -> f32 {
        self.grown.get()
    }

    fn enlarge(&self, which: Panel) {
        self.over.set(Some(which));
        self.alone.set(Some(which));
    }

    /// Back to the view, if a panel had the whole window
    pub fn reduce(&self) {
        self.alone.set(None);
    }

    fn pick(&self, id: Which) {
        self.alone.set(None);
        self.view.set(id);
    }

    /// The first one when it was deleted from another flight
    fn shown(&self) -> Option<Kept> {
        let id = self.view.get();
        self.views.with(|views| {
            let shown = views.iter().find(|view| view.id == id);
            shown.or(views.first()).cloned()
        })
    }

    fn arrange(&self, change: impl FnOnce(&mut Arranged)) {
        let kind = self.kind;
        settings()
            .views
            .update(|all| change(all.entry(kind).or_default()));
    }

    fn change(&self, change: impl FnOnce(&mut Node)) {
        let Some(shown) = untracked(|| self.shown()) else {
            return;
        };
        let mut layout = shown.layout.clone();
        change(&mut layout);
        if layout == shown.layout {
            return;
        }
        match shown.id {
            Which::Ready(name) => {
                if let Some(ready) = self.ready.iter().find(|ready| ready.name == name) {
                    self.arrange(|arranged| arranged.arrange(ready, layout));
                }
            }
            Which::Own(id) => settings().own_views.update(|all| {
                if let Some(own) = all.iter_mut().find(|own| own.id == id) {
                    own.layout = layout;
                }
            }),
        }
    }

    /// Puts the panels of a view ready back where they were
    fn reset(&self, name: &str) {
        if let Some(ready) = self.ready.iter().find(|ready| ready.name == name) {
            self.arrange(|arranged| arranged.arrange(ready, ready.layout.clone()));
        }
    }

    /// Adds a view of the user's own, shows it and asks for its name; its map shows what the one
    /// of the view `like` does
    fn add(&self, name: &str, layout: Node, like: Option<Which>) {
        let name = self.views.with_untracked(|views| {
            let names: Vec<&str> = views.iter().map(|view| view.name.as_str()).collect();
            apart(name, &names)
        });
        let own = settings().own_views;
        let id = own.with_untracked(|all| all.iter().map(|own| own.id + 1).max().unwrap_or(0));
        let which = Which::Own(id);
        if let Some(like) = like {
            Displayed::copy(&like.key(), &which.key());
        }
        own.update(|all| all.push(Own { id, name, layout }));
        self.pick(which);
        self.renaming.set(Some(which));
    }

    fn rename(&self, id: Which, name: String) {
        settings().own_views.update(|all| {
            if let Some(own) = all.iter_mut().find(|own| Which::Own(own.id) == id) {
                own.name = name;
            }
        });
    }

    /// Deletes a view of the user's own, and gives what takes it back
    fn delete(self: &Rc<Self>, id: u32) -> Option<(String, Rc<dyn Fn()>)> {
        let which = Which::Own(id);
        let beside = self.views.with_untracked(|views| {
            let at = views.iter().position(|view| view.id == which)?;
            Some(views.get(at.checked_sub(1)?)?.id)
        });
        let mut taken = None;
        settings().own_views.update(|all| {
            if let Some(at) = all.iter().position(|own| own.id == id) {
                taken = Some((at, all.remove(at)));
            }
        });
        let (at, own) = taken?;
        let mut display = None;
        settings()
            .displays
            .update(|displays| display = displays.remove(&which.key()));
        if let Some(beside) = beside {
            self.pick(beside);
        }
        let (name, tab) = (own.name.clone(), Rc::downgrade(self));
        let back = move || {
            settings().own_views.update(|all| {
                if all.iter().all(|other| other.id != id) {
                    all.insert(at.min(all.len()), own.clone());
                }
            });
            if let Some(display) = display.clone() {
                settings()
                    .displays
                    .update(|displays| _ = displays.insert(which.key(), display));
            }
            // Unless its flight is closed
            if let Some(tab) = tab.upgrade() {
                tab.pick(which);
            }
        };
        Some((name, Rc::new(back)))
    }

    /// Whether the flight has nothing for any of the panels of a view, which has some
    fn lacks(&self, layout: &Node) -> bool {
        let panels = layout.panels();
        !panels.is_empty() && !panels.iter().any(|panel| self.panels.contains(panel))
    }

    /// Of the tab, not of the panel, which may go before the end
    fn export_frames(&self, say: &Say) {
        let export = self.frames.as_shown(&self.player);
        let (flight, entry, say) = (self.player.flight.clone(), self.entry.clone(), say.clone());
        self.owner.run(|| {
            spawn(async move { export::table(&say, &entry, flight, export).await });
        });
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

/// The views of a flight that has these ready
fn views_of(ready: &[Ready], arranged: &Arranged, own: &[Own]) -> Vec<Kept> {
    let ready = ready.iter().map(|ready| {
        let layout = arranged.layout(ready);
        Kept {
            id: Which::Ready(ready.name),
            name: ready.name.to_owned(),
            icon: ready.icon,
            is_changed: layout != ready.layout,
            layout,
        }
    });
    let own = own.iter().map(|own| Kept {
        id: Which::Own(own.id),
        name: own.name.clone(),
        icon: icons::VIEW,
        layout: own.layout.clone(),
        is_changed: false,
    });
    ready.chain(own).collect()
}

/// A name, with a number after it when it is taken
fn apart(name: &str, taken: &[&str]) -> String {
    let numbered = (2..).map(|n| format!("{name} {n}"));
    let mut names = std::iter::once(name.to_owned()).chain(numbered);
    names
        .find(|name| !taken.contains(&name.as_str()))
        .expect("one of them is free")
}

/// The panel chosen in each view on a phone, by the key of the view: the same in every flight
#[derive(Clone, Default)]
struct OnPhone(BTreeMap<String, Panel>);

impl Opened {
    /// The panels of the view shown that the flight has something for, in their order: a phone
    /// shows them one at a time
    fn one_by_one(&self) -> Vec<Panel> {
        let Some(shown) = self.shown() else {
            return Vec::new();
        };
        let mut panels: Vec<Panel> = Vec::new();
        for panel in shown.layout.panels() {
            if self.panels.contains(&panel) && !panels.contains(&panel) {
                panels.push(panel);
            }
        }
        panels
    }

    /// The one of them shown
    fn single(&self) -> Option<Panel> {
        let panels = self.one_by_one();
        let key = self.shown()?.id.key();
        let chosen = global::<OnPhone>().with(|chosen| chosen.0.get(&key).copied());
        let chosen = chosen.filter(|panel| panels.contains(panel));
        chosen.or(panels.first().copied())
    }

    fn choose(&self, panel: Panel) {
        if let Some(shown) = untracked(|| self.shown()) {
            let chosen = untracked(global::<OnPhone>);
            chosen.update(|chosen| {
                chosen.0.insert(shown.id.key(), panel);
            });
        }
    }
}

/// How high the two rows over a panel are on a phone upright, the name of the flight then the
/// choices, and the only one on its side
const NAME: f32 = 44.0;
const CHOICES: f32 = 44.0;
const LYING: f32 = 40.0;

/// An open flight on a phone: one panel at a time, between what is over it and its time. On its
/// side, the map takes the whole screen, under both. `back` goes back to the list.
pub fn on_phone(
    tab: &Rc<Opened>,
    dialogs: Dialogs,
    written: Written,
    say: Say,
    back: impl Fn() + Clone + 'static,
) -> View {
    let is_lying = computed(is_lying);
    let of = tab.clone();
    let is_over = computed(move || is_lying.get() && of.single() == Some(Panel::Map));
    let (inset, bare) = (tab.map.inset, tab.map.bare);
    let gone = share(move || is_over.get() && bare.get());
    effect(move || {
        let is_over = is_over.get();
        if !is_over {
            bare.set(false);
        }
        let by = if is_over { 1.0 - gone.get() } else { 0.0 };
        inset.set((LYING * by, timebar::height_on_phone(is_lying.get()) * by));
    });
    let of = tab.clone();
    let over = dynamic(move || match is_lying.get() {
        true => choices(&of, Some(back_button(back.clone()).size(px(LYING)))),
        false => view()
            .flex_1()
            .child(named(&of, back.clone()))
            .child(choices(&of, None)),
    });
    // Over the map they are on glass, and slide out of the screen
    let bar = |height: Rc<dyn Fn() -> f32>, is_top: bool, content: View| {
        let place = view().absolute().left_0().right_0();
        let place = match is_top {
            true => place.bottom_0(),
            false => place.top_0(),
        };
        let all = height.clone();
        view()
            .flex_none()
            .overflow_hidden()
            .h(move || px((height() * (1.0 - gone.get())).round()))
            .style_when(
                move || is_over.get(),
                move |s| {
                    let s = s.absolute().left_0().right_0().z_index(2).bg(pane());
                    match is_top {
                        true => s.top_0(),
                        false => s.bottom_0(),
                    }
                },
            )
            .child(place.h(move || px(all())).child(content))
    };
    let top = Rc::new(move || match is_lying.get() {
        true => LYING,
        false => NAME + CHOICES,
    });
    let bottom = Rc::new(move || timebar::height_on_phone(is_lying.get()));
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(bar(top, true, view().flex_1().child(over)))
        .child(panels(tab, dialogs, written, say))
        .child(bar(bottom, false, timebar::on_phone(&tab.player, is_lying)))
}

fn back_button(back: impl Fn() + 'static) -> View {
    icon_button(icons::LEFT, "Back to flights", back)
}

/// The way back, and the name of the flight in the middle of the screen
fn named(tab: &Rc<Opened>, back: impl Fn() + 'static) -> View {
    let title = tab.title;
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(NAME))
        .child(back_button(back).size(px(NAME)))
        .child(
            view()
                .test_id("name")
                .flex_row()
                .flex_1()
                .min_w(px(0.0))
                .justify_center()
                .child(
                    text(move || title.get())
                        .flex_shrink_1()
                        .text_size(px(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1u32),
                ),
        )
        // As wide as the button, for the name to be in the middle
        .child(view().flex_none().w(px(NAME)))
}

/// The view shown, which drops the others, then its panels, after the way back if it is given
fn choices(tab: &Rc<Opened>, back: Option<View>) -> View {
    let is_alone = back.is_some();
    let height = if is_alone { LYING } else { CHOICES };
    let (of, named) = (tab.clone(), tab.clone());
    let shown = computed(move || of.shown().map(|view| (view.icon, view.name)));
    let button = view()
        .flex_row()
        .items_center()
        .h(px(height))
        .px(px(8.0))
        .gap(px(7.0))
        .child(
            icons::icon_of(move || shown.get().map_or(icons::VIEW, |(icon, _)| icon))
                .size(px(16.0))
                .text_color(look::ink_2()),
        )
        .child(
            text(move || SharedString::from(shown.get().map_or(String::new(), |(_, name)| name)))
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(drops());
    let views = menu_under(button, "View", false, move || {
        let shown = named.shown().map(|view| view.id);
        let views = named.views.get().into_iter();
        // One without a panel is made on a computer
        let views =
            views.filter(|view| !view.layout.panels().is_empty() && !named.lacks(&view.layout));
        let rows = views.map(|view| {
            let (of, id) = (named.clone(), view.id);
            Row::choice(view.name, shown == Some(id), move || of.pick(id))
        });
        rows.collect()
    });
    let (of, on, current) = (tab.clone(), tab.clone(), Current::new());
    let single = computed(move || on.single());
    let mark = current
        .mark()
        .top(px(5.0))
        .bottom(px(5.0))
        .rounded(px(look::RADIUS))
        .bg(look::on());
    let at = current.shown();
    effect(move || {
        if let Some(at) = at.get() {
            after_render(move || at.reveal(RevealOptions::default()));
        }
    });
    let of_view = tab.clone();
    let panels = each(
        move || of_view.one_by_one(),
        |panel| *panel,
        move |panel, _| {
            let panel = panel.get_untracked();
            let (tab, name) = (of.clone(), of.title(panel));
            let is_shown = move || single.get() == Some(panel);
            let drawn = view()
                .flex_none()
                .justify_center()
                .h_full()
                .px(px(12.0))
                .on_click(move || tab.choose(panel))
                .child(
                    text(move || SharedString::from(name()))
                        .number_of_lines(1u32)
                        .font_weight(FontWeight::MEDIUM)
                        .style_when(move || !is_shown(), |s| s.text_color(look::ink_2())),
                );
            let name = of.title(panel);
            let drawn = drawn.label(move || SharedString::from(name()));
            current.tab(look::as_tab(drawn, is_shown), is_shown)
        },
    );
    view()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h(px(height))
        .border_b_1()
        .border_color(line())
        .when(!is_alone, |v| v.pl(px(6.0)))
        .children(back)
        .child(views)
        .child(view().flex_none().w(px(1.0)).h(px(20.0)).bg(line()))
        .child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .fading_edge_length(|| FadingEdge::both(px(20.0)))
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .test_id("panels")
                .role(AccessibilityRole::Tablist)
                .label("Panels")
                .child(
                    view()
                        .flex_row()
                        .flex_none()
                        .h_full()
                        .px(px(6.0))
                        .child(mark)
                        .child(panels),
                ),
        )
}

/// The height of the row of the views
const VIEWS: f32 = 44.0;

/// An open flight, with what is written about it in its details
pub fn flight(tab: &Rc<Opened>, dialogs: Dialogs, written: Written, say: Say) -> View {
    let of = tab.clone();
    let views = views(tab, dialogs, say.clone());
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(slide_up(VIEWS, move || of.grown(), views))
        .child(panels(tab, dialogs, written, say))
        .child(timebar(&tab.player))
}

fn views(tab: &Rc<Opened>, dialogs: Dialogs, say: Say) -> View {
    let (all, of) = (tab.views, tab.clone());
    let own = move |own: bool| {
        let some = |all: &Vec<Kept>| {
            all.iter()
                .filter(|view| view.id.is_own() == own)
                .cloned()
                .collect::<Vec<_>>()
        };
        all.with(some)
    };
    let order = Reorder::new(
        move || untracked(|| own(true).iter().map(|view| view.id).collect()),
        move |which, before| {
            settings().own_views.update(|all| {
                let id = |own: &Own| Which::Own(own.id);
                reorder::take(all, id, &which, before.as_ref());
            });
        },
    );
    let mark = order.mark();
    let on = tab.clone();
    let shown = computed(move || on.shown().map(|view| view.id));
    let tabs = Current::new();
    let current = tabs
        .mark()
        .top_0()
        .bottom_0()
        .rounded(px(7.0))
        .bg(look::on());
    let is_held = order.is_held();
    let current = current.style_when(is_held, |s| s.hidden());
    let acted = tab.clone();
    let draw = Rc::new(move |kept: ReadSignal<Kept>| {
        let (id, icon_of) = kept.with_untracked(|kept| (kept.id, kept.icon));
        let (tab, on) = (of.clone(), of.clone());
        let (renaming, renamed) = (of.renaming, of.clone());
        let name = move || kept.with(|kept| SharedString::from(kept.name.clone()));
        // What the menu does is seen: it is on the view shown
        let ask = move |_| {
            on.pick(id);
            true
        };
        let drawn = view()
            .flex_row()
            .items_center()
            .h(px(30.0))
            .px(px(11.0))
            .gap(px(7.0))
            .rounded(px(7.0))
            .hover(|s| s.bg(look::hover_unless(move || shown.get() == Some(id))))
            .test_id("view")
            .label(name)
            .on_click(move |press: &PressEvent| match press.clicks {
                2 if id.is_own() => renaming.set(Some(id)),
                _ => tab.pick(id),
            })
            .child(icon(icon_of).size(px(15.0)).text_color(look::ink_2()))
            .child(dynamic(move || match renaming.get() {
                Some(which) if which == id => {
                    let renamed = renamed.clone();
                    let now = kept.with_untracked(|kept| kept.name.clone());
                    in_place(&now, move |name| {
                        // A name was typed, not taken off
                        if let Some(name) = name.filter(|name| !name.is_empty()) {
                            renamed.rename(id, name);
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
        let (acted, say) = (acted.clone(), say.clone());
        let lacking = acted.clone();
        let lacks = move || kept.with(|kept| lacking.lacks(&kept.layout));
        let drawn = look::as_tab(drawn, move || shown.get() == Some(id))
            .style_when(lacks, |s| s.opacity(0.42));
        let menu = menu_on(drawn, signal(false), ask, move || {
            view_rows(&acted, dialogs, &say)
        });
        view().flex_none().child(menu)
    });
    let button = Rc::new(move |kept: ReadSignal<Kept>| {
        let id = kept.with_untracked(|kept| kept.id);
        let is_shown = move || shown.get() == Some(id);
        let button = tabs
            .tab(draw(kept), is_shown)
            .style_when(move || is_held() && is_shown(), |s| s.bg(look::on()));
        match id {
            Which::Ready(_) => button,
            Which::Own(_) => {
                let draw = draw.clone();
                order.tab(id, button, move || draw(kept))
            }
        }
    });
    let drawn = button.clone();
    let ready = each(
        move || own(false),
        |view| view.id,
        move |kept, _| drawn(kept),
    );
    let owned = each(
        move || own(true),
        |view| view.id,
        move |kept, _| button(kept),
    );
    let has_own = computed(move || !own(true).is_empty());
    // Between the views ready and the user's own
    let between = when(has_own, || {
        view()
            .flex_none()
            .w(px(1.0))
            .h(px(18.0))
            .mx(px(8.0))
            .bg(look::line())
    });
    let new = tab.clone();
    view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(VIEWS))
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
                .test_id("views")
                .role(AccessibilityRole::Tablist)
                .label("Views")
                .child(current)
                .child(ready)
                .child(between)
                .child(owned)
                .child(mark),
        )
        .child(icon_button(icons::ADD, "New view", move || {
            new.add("New view", row(1.0, []), None);
        }))
}

/// What can be done with the view shown
fn view_rows(tab: &Rc<Opened>, dialogs: Dialogs, say: &Say) -> Vec<Row> {
    let Some(shown) = tab.shown() else {
        return Vec::new();
    };
    let (of, id) = (tab.clone(), shown.id);
    let copy = move || of.add(&shown.name, shown.layout.clone(), Some(id));
    let of = tab.clone();
    match id {
        Which::Ready(name) => {
            let mut rows = vec![Row::act(icons::COPY, "Duplicate to customize", "", copy)];
            if shown.is_changed {
                rows.push(Row::act(
                    icons::RESET,
                    "Reset to the original",
                    "",
                    move || of.reset(name),
                ));
            }
            rows
        }
        Which::Own(own) => {
            let (adding, renaming, say) = (tab.clone(), tab.renaming, say.clone());
            vec![
                Row::act(icons::ADD, "Add panel", "", move || {
                    add_panel(&adding, dialogs)
                }),
                Row::Line,
                Row::act(icons::PENCIL, "Rename", "", move || renaming.set(Some(id))),
                Row::act(icons::COPY, "Duplicate", "", copy),
                Row::act(icons::TRASH, "Delete", "", move || {
                    if let Some((name, back)) = of.delete(own) {
                        let says = Says::from(("View deleted", name)).tone(Tone::Gone);
                        say(says, More::Act("Undo", back));
                    }
                }),
            ]
        }
    }
}

/// Every panel there is: those of the view checked, those without data in this flight faint
fn add_panel(tab: &Rc<Opened>, dialogs: Dialogs) {
    let tab = tab.clone();
    dialogs.show("Add panel", 900.0, move || {
        let there = tab.shown().map_or(Vec::new(), |view| view.layout.panels());
        let mut without = 0;
        let mut columns: [Vec<View>; 4] = Default::default();
        for (index, (group, mark, panels)) in catalog().into_iter().enumerate() {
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
            let head = view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .h(px(30.0))
                .mx(px(10.0))
                .mb(px(4.0))
                .border_b_1()
                .border_color(line())
                .child(icon(mark).size(px(15.0)).text_color(look::ink_2()))
                .child(text(group).font_weight(FontWeight::SEMIBOLD));
            let group = view()
                .pb(px(18.0))
                .child(head)
                .children(rows.collect::<Vec<_>>());
            // As even as they go, that all are seen without scrolling
            let column = [0, 1, 1, 0, 2, 3, 2][index];
            columns[column].push(group);
        }
        let foot = match without {
            0 => String::new(),
            1 => "1 panel has no data in this flight".to_owned(),
            n => format!("{n} panels have no data in this flight"),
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
fn panels(tab: &Rc<Opened>, dialogs: Dialogs, written: Written, say: Say) -> View {
    // Each view has a map of its own to the eye: they share the land
    let of = tab.clone();
    let mapped = computed(move || of.shown().filter(Kept::has_map).map(|view| view.id.key()));
    let map = tab.map.clone();
    effect(move || {
        if let Some(view) = mapped.get() {
            untracked(|| map.turn_to(&view));
        }
    });
    let size = signal((0.0_f32, 0.0_f32));
    let on_phone = untracked(is_phone);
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
        if on_phone {
            // The map stays without room, as below
            let single = of.single();
            let map = Some(Panel::Map).filter(|map| of.panels.contains(map));
            let others = map.filter(|map| Some(*map) != single);
            let place = |panel, area| Place {
                panel,
                area,
                folded: false,
                upright: false,
                last: true,
            };
            let shown = single.map(|panel| place(panel, whole));
            let kept = others.map(|panel| place(panel, Area::default()));
            return (shown.into_iter().chain(kept).collect(), Vec::new());
        }
        let has = |panel: Panel| of.panels.contains(&panel);
        let layout = of.shown().map_or(row(1.0, []), |view| view.layout);
        let grown = of.grown();
        let (mut places, mut handles) = layout.places(whole, &has);
        // Over the others, which stay where they are: made again when it goes back, they would
        // hold it up
        if grown > 0.0
            && let Some(over) = of.over.get()
            && let Some(place) = places.iter_mut().find(|place| place.panel == over)
        {
            place.area = place.area.towards(whole, grown);
            // It has no other under it to tell the times
            place.last |= of.enlarged().is_some();
            if grown == 1.0 {
                handles.clear();
            }
        }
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
        let shown = of.shown()?;
        let panels = shown.layout.panels();
        let says = match of.lacks(&shown.layout) {
            false if panels.is_empty() => ("This view is empty.", String::new()),
            false => return None,
            true => {
                let names: Vec<_> = panels.iter().map(|panel| panel.title()).collect();
                ("This flight has no data for this view.", names.join(", "))
            }
        };
        Some((says, shown.id.is_own()))
    });
    view()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(each(
            move || placed.get().0,
            |place| place.panel,
            move |place, _| panel(&shown, place, placed, drop, dialogs, (&written, &say)),
        ))
        .child(each(
            move || placed.get().1,
            // Which way it lies too: another view has other lines at the same places
            |handle| (handle.path.clone(), handle.between, handle.along),
            move |handle, _| splitter(&lined, handle),
        ))
        .child(dynamic(move || {
            let adding = adding.clone();
            let add = button("Add panel", true, move || add_panel(&adding, dialogs));
            nothing.get().map(|((says, names), own)| {
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .gap(px(12.0))
                    .child(text(says).text_color(look::ink_2()))
                    .when(!names.is_empty(), |v| {
                        let names = look::small(names).number_of_lines(3u32);
                        v.child(names.max_w(px(460.0)).text_center())
                    })
                    .when(own, |v| v.child(add))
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
    (written, say): (&Written, &Say),
) -> View {
    let which = place.get_untracked().panel;
    let (folded, upright) = (
        computed(move || place.get().folded),
        computed(move || place.get().upright),
    );
    let player = &tab.player;
    let (of, shown, own) = (tab.clone(), player.clone(), written.clone());
    let saying = say.clone();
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
        Panel::Snapshots => of.snapshots.panel(&shown, dialogs, &saying).into_element(),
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
    let (of, shown, told) = (tab.clone(), player.clone(), say.clone());
    let aside = move || match which {
        Panel::Map => vec![display_button(&of.map)],
        Panel::Step => of.step.menus(),
        Panel::Frames => {
            let (tab, say) = (of.clone(), told.clone());
            of.frames.menus(&shown, move || tab.export_frames(&say))
        }
        Panel::Analyser(slot) => of
            .analyser(slot)
            .map_or(Vec::new(), |analyser| analyser.menus(&shown)),
        Panel::Chart(which) => names(which, &shown, of.hidden),
        _ => Vec::new(),
    };
    let aside = match which {
        // It follows them itself: made again, its panel would close
        Panel::Map => view().children(aside()).into_element(),
        _ => dynamic(move || {
            let _ = units();
            if of_ground {
                grounded.get();
            }
            untracked(&aside)
        })
        .into_element(),
    };
    let name = tab.title(which);
    let analyser = match which {
        Panel::Analyser(slot) => tab.analyser(slot),
        _ => None,
    };
    let analyses = analyser.map(|analyser| analyser.title());
    let settings = analyser.map(|analyser| analyser.settings(player, say));
    let drops = analyses.is_some();
    if untracked(is_phone) {
        let bare = matches!(
            which,
            Panel::States
                | Panel::Events
                | Panel::Details
                | Panel::Batteries
                | Panel::Attitude
                | Panel::Thrust
                | Panel::Sticks
                | Panel::Proximity
                | Panel::Snapshots
        );
        // Its name is in the choices over it: only what is set in it is left
        let title = view()
            .flex_row()
            .items_center()
            .flex_none()
            .h(px(40.0))
            .when(bare, |v| v.hidden())
            .children(analyses.map(|analyses| view().flex_none().ml(px(8.0)).child(analyses)))
            .child(match which {
                Panel::Map => view().px(px(10.0)).child(aside).into_element(),
                _ => {
                    let row = view().flex_row().flex_none().items_center().h_full();
                    scroll()
                        .horizontal()
                        .scrollbar(false)
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .child(row.px(px(8.0)).child(aside))
                        .into_element()
                }
            })
            .children(settings.map(|settings| view().flex_none().pr(px(6.0)).child(settings)));
        let inset = tab.map.inset;
        // On its side, the map has the whole screen: it is set over it, beside its buttons
        let title = title.when(which == Panel::Map, |v| {
            let down = move || match is_lying() {
                true => inset.get().0 + 29.0,
                false => 0.0,
            };
            v.top(move || px(down()))
                .style_when(is_lying, |s| s.absolute().z_index(1).right(px(52.0)))
        });
        return at(view(), move || place.get().area)
            .test_id(which.id())
            .overflow_hidden()
            .bg(CONTENT)
            .child(title)
            .child(view().flex_1().min_h(px(0.0)).child(content));
    }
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
                .style_when(move || drops && !folded.get(), |s| s.hidden())
                .pointer_events(PointerEvents::None),
        )
        .children(analyses.map(|analyses| {
            view()
                .flex_none()
                .ml(px(8.0))
                .style_when(move || folded.get(), |s| s.hidden())
                .child(analyses)
        }))
        .when(which == Panel::Map, |v| {
            v.child(view().flex_1().pointer_events(PointerEvents::None))
        })
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_shrink_1()
                .overflow_hidden()
                .style_when(move || folded.get(), |s| s.hidden())
                .child(aside),
        )
        // The map's button is at the right, by the one that enlarges it
        .when(which != Panel::Map, |v| v.child(view().flex_1()))
        .child(
            view()
                .flex_row()
                .flex_none()
                .pr(px(6.0))
                .style_when(move || folded.get(), |s| s.hidden())
                .children(settings)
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
    let (over, grown) = (tab.over, tab.grown);
    at(view(), move || place.get().area)
        .style_when(
            move || grown.get() > 0.0 && over.get() == Some(which),
            |s| s.z_index(1),
        )
        .style_when(
            move || grown.get() == 1.0 && over.get() != Some(which),
            |s| s.hidden(),
        )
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

/// Gives a panel the whole window, or takes it out of its view
fn tools(tab: &Rc<Opened>, which: Panel) -> [AnyElement; 2] {
    let (alone, of) = (tab.alone, tab.clone());
    let is_alone = computed(move || alone.get() == Some(which));
    let small = |path, name, press: Rc<dyn Fn()>| {
        pressed_icon(icon(path), name, move || press())
            .size(px(22.0))
            .opacity(0.7)
    };
    let resize = dynamic(move || {
        let (path, name) = match is_alone.get() {
            true => (icons::REDUCE, "Back to view"),
            false => (icons::ENLARGE, "Enlarge"),
        };
        let of = of.clone();
        let press = move || match untracked(|| is_alone.get()) {
            true => of.reduce(),
            false => of.enlarge(which),
        };
        small(path, name, Rc::new(press))
    });
    let tab = tab.clone();
    let of = tab.clone();
    let own = computed(move || of.shown().is_some_and(|view| view.id.is_own()));
    // The views ready keep their panels
    let remove = when(own, move || {
        let tab = tab.clone();
        small(
            icons::CLOSE,
            "Remove from view",
            Rc::new(move || {
                alone.set(None);
                tab.change(|layout| *layout = layout.removed(which));
            }),
        )
    });
    [resize, remove.into_element()]
}

/// Under a title: a press folds the panel, a drag takes it beside another
fn grip(tab: &Rc<Opened>, which: Panel, placed: Placed, drop: Signal<Option<Area>>) -> View {
    let target = Rc::new(Cell::new(None::<(Panel, Side)>));
    let (aimed, lost, let_go) = (target.clone(), target.clone(), tab.clone());
    let (folded, name) = (tab.clone(), tab.title(which));
    let alone = tab.alone;
    view()
        .absolute()
        .inset_0()
        // Nothing to fold it for, nor to put it beside
        .style_when(move || alone.get() == Some(which), |s| s.hidden())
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
        .test_id("splitter")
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
