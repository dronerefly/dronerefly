//! Menus that drop from their name, and the dialogs over the window.

use std::rc::Rc;

use nsh_core::prelude::*;

use crate::icons::{self, icon};
use crate::look::{self, ACCENT, FONT, INK, PANEL, RADIUS, icon_button, line, small};

/// A row of a menu
#[derive(Clone)]
pub enum Row {
    Heading(&'static str),
    Choice {
        name: String,
        on: bool,
        pick: Rc<dyn Fn()>,
    },
}

impl Row {
    pub fn choice(name: impl Into<String>, on: bool, pick: impl Fn() + 'static) -> Row {
        Row::Choice {
            name: name.into(),
            on,
            pick: Rc::new(pick),
        }
    }
}

/// What floats has none of the text's looks of the window
fn floating(content: View) -> View {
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
    let open = signal(false);
    let button = element_ref();
    let rows = Rc::new(rows);
    view()
        .flex_none()
        .child(
            view()
                .element_ref(&button)
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .h(px(22.0))
                .px(px(6.0))
                .rounded(px(RADIUS))
                .hover(|s| s.bg(look::hover()))
                .style_when(move || open.get(), |s| s.bg(look::on()))
                .label(label)
                .on_press(move || open.update(|open| *open = !*open))
                .child(small(move || SharedString::from(name())))
                .child(icon(icons::DOWN).size(px(12.0)).text_color(look::ink_3())),
        )
        .child(when(open, move || {
            let rows = rows.clone();
            overlay()
                .anchor(&button)
                .placement(Placement::Bottom)
                .align(Align::Start)
                .offset(px(4.0))
                .on_press_outside(move |_: &Point<Points>| open.set(false))
                .child(
                    floating(view()).min_w(px(180.0)).max_h(px(380.0)).child(
                        scroll()
                            .flex_shrink_1()
                            .child(view().py(px(5.0)).child(dynamic(move || {
                                let rows = rows().into_iter();
                                rows.map(|row| shown(row, open, stays)).collect::<Vec<_>>()
                            }))),
                    ),
                )
        }))
}

fn shown(row: Row, open: Signal<bool>, stays: bool) -> View {
    match row {
        Row::Heading(name) => view()
            .px(px(12.0))
            .pt(px(7.0))
            .pb(px(3.0))
            .child(small(name).text_color(look::ink_3())),
        Row::Choice { name, on, pick } => view()
            .flex_row()
            .items_center()
            .h(px(28.0))
            .px(px(12.0))
            .gap(px(16.0))
            .hover(|s| s.bg(look::hover()))
            .label(name.clone())
            .on_press(move || {
                if !stays {
                    open.set(false);
                }
                pick();
            })
            .child(text(name).flex_1().number_of_lines(1u32))
            .child(check(on)),
    }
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
    title: String,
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
            title: title.into(),
            width,
            content: Rc::new(move || content().into_element()),
        }));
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
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .flex_none()
                                    .pl(px(20.0))
                                    .pr(px(12.0))
                                    .pt(px(12.0))
                                    .pb(px(6.0))
                                    .child(
                                        text(shown.title.clone())
                                            .flex_1()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(icon_button(icons::CLOSE, "Close", move || {
                                        self.close();
                                    })),
                            )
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
        .justify_center()
        .px(px(14.0))
        .rounded(px(RADIUS))
        .label(name)
        .on_press(press);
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
