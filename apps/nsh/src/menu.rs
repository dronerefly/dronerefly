//! Menus that drop from their name, and the dialogs over the window.

use std::rc::Rc;

use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::icons::{self, icon};
use crate::look::{self, ACCENT, Clicked, FONT, INK, PANEL, RADIUS, icon_button, line, small};

/// What closes a menu
pub type Close = Rc<dyn Fn()>;

/// A row of a menu
#[derive(Clone)]
pub enum Row {
    Heading(SharedString),
    Choice {
        name: String,
        on: bool,
        pick: Rc<dyn Fn()>,
    },
    /// A library, with where it lives and what is out of the ordinary
    Place {
        icon: &'static str,
        name: String,
        says: &'static str,
        on: bool,
        pick: Rc<dyn Fn()>,
    },
    /// Something to do, with its icon and its keys
    Act {
        icon: &'static str,
        name: &'static str,
        keys: &'static str,
        pick: Rc<dyn Fn()>,
    },
    Line,
    /// Drawn by whoever asks, with what closes the menu
    Drawn(Rc<dyn Fn(Close) -> View>),
}

impl Row {
    pub fn choice(name: impl Into<String>, on: bool, pick: impl Fn() + 'static) -> Row {
        Row::Choice {
            name: name.into(),
            on,
            pick: Rc::new(pick),
        }
    }

    pub fn act(
        icon: &'static str,
        name: &'static str,
        keys: &'static str,
        pick: impl Fn() + 'static,
    ) -> Row {
        Row::Act {
            icon,
            name,
            keys,
            pick: Rc::new(pick),
        }
    }
}

/// What floats has none of the text's looks of the window
pub fn floating(content: View) -> View {
    content
        .rounded(px(8.0))
        .bg(PANEL)
        .border_1()
        .border_color(line())
        .shadow_lg()
        .font_family(FONT)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(INK)
}

/// A name that drops a menu: one choice closes it, unless several are made in it (`stays`)
pub fn menu(
    name: impl Fn() -> String + 'static,
    label: &'static str,
    stays: bool,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> View {
    menu_of(
        small(move || SharedString::from(name())),
        label,
        stays,
        rows,
    )
}

/// The same, its name already drawn
fn menu_of(
    name: Text,
    label: &'static str,
    stays: bool,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> View {
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .h(px(22.0))
        .px(px(6.0))
        .child(name)
        .child(drops());
    menu_under(button, label, stays, rows)
}

/// The sign of what drops a menu
pub fn drops() -> Svg {
    icon(icons::DOWN).size(px(12.0)).text_color(look::ink_3())
}

/// The menu that a button of any look drops
pub fn menu_under(
    drawn: View,
    label: &'static str,
    stays: bool,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> View {
    menu_at_side(drawn, label, stays, Placement::Bottom, rows)
}

/// The same, on the side asked for when there is room
pub fn menu_at_side(
    drawn: View,
    label: &'static str,
    stays: bool,
    side: Placement,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> View {
    let rows = Rc::new(rows);
    dropped(drawn, label, side, move |open| {
        let rows = rows.clone();
        view()
            .min_w(px(180.0))
            .max_h(px(380.0))
            .child(
                scroll()
                    .flex_shrink_1()
                    .child(view().py(px(5.0)).child(dynamic(move || {
                        let rows = rows().into_iter();
                        rows.map(|row| shown(row, open, stays)).collect::<Vec<_>>()
                    }))),
            )
    })
}

/// A button that drops what floats beside it, until a press elsewhere
pub fn dropped(
    drawn: View,
    label: &'static str,
    side: Placement,
    content: impl Fn(Signal<bool>) -> View + 'static,
) -> View {
    let open = signal(false);
    let button = element_ref();
    let content = Rc::new(content);
    view()
        .flex_none()
        .child(
            drawn
                .element_ref(&button)
                .rounded(px(RADIUS))
                .hover(|s| s.bg(look::hover()))
                .style_when(move || open.get(), |s| s.bg(look::on()))
                .label(label)
                .on_click(move || open.update(|open| *open = !*open)),
        )
        .child(when(open, move || {
            // Before what is in it, which may have a use for the key first
            on_key("escape", move |_| open.set(false));
            overlay()
                .anchor(&button)
                .placement(side)
                .align(Align::Start)
                .offset(px(4.0))
                .on_press_outside(move |_: &Point<Points>| open.set(false))
                .child(floating(content(open)))
        }))
}

/// A row that opens a menu beside it, with what is chosen there
pub struct Lead {
    pub name: &'static str,
    pub now: Rc<dyn Fn() -> String>,
    pub rows: Rc<dyn Fn() -> Vec<Row>>,
}

/// Rows that each open a menu, in what a button drops: it all stays while choices are made
pub fn leads(leads: &Rc<[Lead]>, open: Signal<bool>) -> View {
    let beside = signal(None::<usize>);
    let edges = element_ref();
    let places: Rc<[ElementRef]> = leads.iter().map(|_| element_ref()).collect();
    let rows = leads.iter().zip(places.iter()).enumerate();
    let rows = rows.map(|(index, (lead, place))| {
        let now = lead.now.clone();
        view()
            .element_ref(place)
            .flex_row()
            .items_center()
            .h(px(28.0))
            .px(px(12.0))
            .gap(px(8.0))
            .hover(|s| s.bg(look::hover()))
            .style_when(move || beside.get() == Some(index), |s| s.bg(look::hover()))
            .label(lead.name)
            .on_click(move || {
                let shut = beside.get_untracked() == Some(index);
                beside.set((!shut).then_some(index));
            })
            .child(text(lead.name).flex_1())
            .child(small(move || SharedString::from(now())))
            .child(icon(icons::RIGHT).size(px(12.0)).text_color(look::ink_2()))
    });
    let rows: Vec<View> = rows.collect();
    let of = leads.clone();
    let more = dynamic(move || {
        beside.get().map(|index| {
            on_key("escape", move |_| beside.set(None));
            let rows = of[index].rows.clone();
            let rows = dynamic(move || {
                let rows = rows().into_iter();
                rows.map(|row| shown(row, open, true)).collect::<Vec<_>>()
            });
            let rows = scroll()
                .flex_shrink_1()
                .child(view().py(px(5.0)).child(rows));
            overlay()
                .anchor_beside(&places[index], &edges)
                .placement(Placement::Right)
                // They go up from their row: what drops these is at the bottom of the window
                .align(Align::End)
                .offset(px(4.0))
                .on_press_outside(move |_: &Point<Points>| beside.set(None))
                .child(
                    floating(view())
                        .test_id("more")
                        .min_w(px(180.0))
                        .max_h(px(380.0))
                        .child(rows),
                )
        })
    });
    view()
        .element_ref(&edges)
        .min_w(px(210.0))
        .py(px(5.0))
        .children(rows)
        .child(more)
}

/// A menu where the pointer asked for one, on what it asked it
pub fn menu_at<T: Clone + 'static>(
    asked: Signal<Option<(T, Point<Points>)>>,
    rows: impl Fn(&T) -> Vec<Row> + 'static,
) -> impl IntoElement {
    dynamic(move || {
        let (on, at) = asked.get()?;
        on_key("escape", move |_| asked.set(None));
        let rows = rows(&on).into_iter().map(|row| match row {
            Row::Choice { name, on, pick } => Row::choice(name, on, move || {
                asked.set(None);
                pick();
            }),
            Row::Act {
                icon,
                name,
                keys,
                pick,
            } => Row::act(icon, name, keys, move || {
                asked.set(None);
                pick();
            }),
            Row::Drawn(draw) => {
                Row::Drawn(Rc::new(move |_| draw(Rc::new(move || asked.set(None)))))
            }
            heading => heading,
        });
        // Each choice closes it above
        let rows = rows.map(|row| shown(row, signal(true), true));
        let rows = view().py(px(5.0)).children(rows.collect::<Vec<_>>());
        let menu = overlay()
            .anchor_point(move || at)
            .placement(Placement::Bottom)
            .align(Align::Start)
            .on_press_outside(move |_: &Point<Points>| asked.set(None))
            .child(floating(view()).min_w(px(180.0)).child(rows));
        Some(menu.into_element())
    })
}

fn shown(row: Row, open: Signal<bool>, stays: bool) -> View {
    match row {
        Row::Drawn(draw) => draw(Rc::new(move || open.set(false))),
        Row::Heading(name) => view()
            .px(px(12.0))
            .pt(px(7.0))
            .pb(px(3.0))
            .child(small(name).text_color(look::ink_3())),
        Row::Line => view().h(px(1.0)).my(px(5.0)).bg(line()),
        Row::Place {
            icon: path,
            name,
            says,
            on,
            pick,
        } => view()
            .flex_row()
            .items_center()
            .h(px(28.0))
            .max_w(px(320.0))
            .px(px(12.0))
            .gap(px(8.0))
            .hover(|s| s.bg(look::hover()))
            .label(name.clone())
            .on_click(move || {
                open.set(false);
                pick();
            })
            .child(icon(path).size(px(15.0)).text_color(look::ink_2()))
            .child(text(name).flex_1().number_of_lines(1u32))
            .child(small(says).text_color(look::WARNING))
            .child(check(on)),
        Row::Act {
            icon: path,
            name,
            keys,
            pick,
        } => view()
            .flex_row()
            .items_center()
            .h(px(28.0))
            .px(px(12.0))
            .gap(px(8.0))
            .hover(|s| s.bg(look::hover()))
            .label(name)
            .on_click(move || {
                open.set(false);
                pick();
            })
            .child(icon(path).size(px(15.0)).text_color(look::ink_2()))
            .child(text(name).flex_1().number_of_lines(1u32))
            .child(small(keys).text_color(look::ink_3())),
        Row::Choice { name, on, pick } => view()
            .flex_row()
            .items_center()
            .h(px(28.0))
            .px(px(12.0))
            .gap(px(16.0))
            .hover(|s| s.bg(look::hover()))
            .label(name.clone())
            .on_click(move || {
                if !stays {
                    open.set(false);
                }
                pick();
            })
            .child(text(name).flex_1().number_of_lines(1u32))
            .child(check(on)),
    }
}

/// The check of what only some of them have
pub fn check_some() -> View {
    view()
        .size(px(14.0))
        .flex_none()
        .child(icon(icons::MINUS).size(px(14.0)).text_color(look::ink_2()))
}

/// A check, or its room
pub fn check(on: bool) -> View {
    let room = view().size(px(14.0)).flex_none();
    match on {
        true => room.child(icon(icons::CHECK).size(px(14.0)).text_color(ACCENT)),
        false => room,
    }
}

#[derive(Clone)]
struct Shown {
    /// None for a content that has its own bar
    title: Option<String>,
    width: f32,
    content: Rc<dyn Fn() -> AnyElement>,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.content, &other.content)
    }
}

/// The dialog over the window, one at a time
#[derive(Clone, Copy)]
pub struct Dialogs(Signal<Option<Shown>>);

impl Dialogs {
    pub fn new() -> Dialogs {
        Dialogs(signal(None))
    }

    pub fn show<E: IntoElement>(
        &self,
        title: impl Into<String>,
        width: f32,
        content: impl Fn() -> E + 'static,
    ) {
        self.0.set(Some(Shown {
            title: Some(title.into()),
            width,
            content: Rc::new(move || content().into_element()),
        }));
    }

    /// Shows a content with its own bar
    pub fn show_bare<E: IntoElement>(&self, width: f32, content: impl Fn() -> E + 'static) {
        self.0.set(Some(Shown {
            title: None,
            width,
            content: Rc::new(move || content().into_element()),
        }));
    }

    /// Asks for a name, which `named` takes, maybe empty
    pub fn ask_name(&self, title: &str, name: &str, named: impl Fn(String) + 'static) {
        let (dialogs, name) = (*self, name.to_owned());
        let named = Rc::new(named);
        self.show(title, 380.0, move || {
            let typed = signal(name.clone());
            let named = named.clone();
            let save = Rc::new(move || {
                let name = typed.get_untracked().trim().to_owned();
                dialogs.close();
                named(name);
            });
            let entered = save.clone();
            let field = input()
                .value(move || typed.get())
                .on_change(move |text: &str| typed.set(text.to_owned()))
                .on_submit(move |_: &str| entered())
                .auto_focus(true)
                .test_id("name")
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(RADIUS))
                .bg(look::SUNKEN)
                .font_family(FONT)
                .text_size(px(13.0))
                .text_color(INK);
            view()
                .px(px(20.0))
                .pb(px(18.0))
                .gap(px(14.0))
                .child(field)
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(button("Cancel", false, move || dialogs.close()))
                        .child(button("Rename", true, move || save())),
                )
        });
    }

    pub fn close(&self) {
        self.0.set(None);
    }

    pub fn is_open(&self) -> bool {
        self.0.with_untracked(Option::is_some)
    }

    /// Over everything else of the window
    pub fn layer(self) -> AnyElement {
        dynamic(move || {
            self.0.get().map(|shown| {
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .bg(rgb(0x000000).to_hsla().opacity(0.45))
                            .window_drag(false)
                            .label("Close the dialog")
                            .on_press(move || self.close()),
                    )
                    .child(
                        floating(view())
                            .w(px(shown.width))
                            .max_w(percentage(0.94))
                            .max_h(percentage(0.9))
                            .overflow_hidden()
                            .children(shown.title.clone().map(|title| {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .flex_none()
                                    .pl(px(20.0))
                                    .pr(px(12.0))
                                    .pt(px(12.0))
                                    .pb(px(6.0))
                                    .child(
                                        text(title)
                                            .flex_1()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(icon_button(icons::CLOSE, "Close", move || {
                                        self.close();
                                    }))
                            }))
                            .child((shown.content)()),
                    )
            })
        })
    }
}

/// A button with its name
pub fn button(name: &'static str, primary: bool, press: impl Fn() + 'static) -> View {
    let button = view()
        .h(px(30.0))
        .items_center()
        .justify_center()
        .px(px(14.0))
        .rounded(px(RADIUS))
        .label(name)
        .on_click(press);
    match primary {
        true => button
            .bg(ACCENT)
            .child(text(name).text_color(rgb(0xffffff))),
        false => button
            .bg(look::CONTROL)
            .hover(|s| s.bg(look::on()))
            .child(text(name)),
    }
}
