//! Menus that drop from their name, and the dialogs over the window.

use std::rc::Rc;

use nsh_base::{
    ContextMenuElement, ContextMenuEvents, MenuElement, MenuEvent, MenuItemElement,
    MenuPresentation, PopoverElement, PopoverEvent, SheetEvent, context_menu, dialog,
    menu as drop_menu, menu_item, popover, sheet, submenu,
};
use nsh_core::element::input;
use nsh_core::prelude::*;
use nsh_core::{ModalAnimation, TouchEvent, TouchPhase};

use crate::app::BAR;
use crate::controls::button;
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, FONT, INK, PANEL, RADIUS, icon_button, line, small};
use crate::phone::is_phone;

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
    /// It opens a menu beside it
    Lead(Lead),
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
pub fn floating<T: Styled>(content: T) -> T {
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

/// What comes up from the bottom of a phone, in place of what floats beside its button
fn rising<T: Styled>(content: T) -> T {
    content
        .rounded_t(px(20.0))
        .bg(PANEL)
        .border_t_1()
        .border_color(line())
        .shadow_lg()
        .px(px(8.0))
        .pb(|| safe_area().bottom + px(12.0))
        // Followed, as the phone may be turned
        .max_h(|| window().height - safe_area().top - px(24.0))
        .font_family(FONT)
        .text_size(px(16.0))
        .line_height(px(22.0))
        .text_color(INK)
}

fn scrim<T: Styled>(behind: T) -> T {
    behind.bg(rgb(0x000000).to_hsla().opacity(0.45))
}

/// The room of the handle a finger drags a sheet by
fn grabbed<T: Styled>(grabber: T) -> T {
    grabber.w_full().h(px(22.0)).items_center().justify_center()
}

fn grabber() -> View {
    view()
        .w(px(36.0))
        .h(px(5.0))
        .rounded(px(2.5))
        .bg(look::ink_3())
}

/// What a sheet is about: it covers the button that opened it
fn sheet_title(name: &'static str) -> View {
    view().flex_none().px(px(10.0)).pb(px(8.0)).child(
        text(name)
            .text_size(px(18.0))
            .line_height(px(24.0))
            .font_weight(FontWeight::SEMIBOLD),
    )
}

/// How a menu shows: beside its button, or at the bottom of a phone, whatever its browser says
/// it runs on
pub fn presented(menu: MenuElement, name: &'static str) -> MenuElement {
    match untracked(is_phone) {
        false => menu,
        true => menu
            .presentation(MenuPresentation::Sheet)
            .popup_style(rising)
            .backdrop_style(scrim)
            .grabber(true)
            .grabber_style(grabbed)
            .grabber_content(grabber())
            .header(sheet_title(name)),
    }
}

/// A panel a button opens at the bottom of a phone
pub fn sheet_of(
    trigger: View,
    open: Signal<bool>,
    name: &'static str,
    content: impl Fn() -> View + 'static,
) -> View {
    let panel = sheet()
        .open(move || Some(open.get()))
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(on, _) = event {
                open.set(*on);
            }
        })
        .close_on_swipe(true)
        .accessibility_label(name)
        .popup_style(rising)
        .backdrop_style(scrim)
        .grabber(true)
        .grabber_style(grabbed)
        .grabber_content(grabber())
        .child(dynamic(move || {
            on_key("escape", move |_| open.set(false));
            content()
        }));
    let trigger = trigger.on_press(move || open.set(true));
    view().child(trigger).child(panel)
}

/// The same with its name over it, scrolled when it is higher than the phone
pub fn named_sheet(
    trigger: View,
    open: Signal<bool>,
    name: &'static str,
    content: impl Fn() -> View + 'static,
) -> View {
    sheet_of(trigger, open, name, move || {
        let content = view().px(px(10.0)).child(content());
        view()
            .flex_shrink_1()
            .min_h(px(0.0))
            .child(sheet_title(name))
            .child(scroll().flex_shrink_1().child(content))
    })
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
pub fn menu_of(
    name: Text,
    label: &'static str,
    stays: bool,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> View {
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .h(px(if untracked(is_phone) { 34.0 } else { 22.0 }))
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
    menu_with(drawn, label, side, move |open| {
        listed(rows.clone(), open, stays)
    })
}

/// The menu a button drops, of any items
fn menu_with(
    drawn: View,
    label: &'static str,
    side: Placement,
    items: impl Fn(Signal<bool>) -> AnyElement + 'static,
) -> View {
    let open = signal(false);
    let menu = drop_menu()
        .open(move || Some(open.get()))
        .on_open_change(move |event: &MenuEvent| {
            if let MenuEvent::OpenChange(on, _) = event {
                open.set(*on);
            }
        })
        .placement(side)
        .align(Align::Start)
        .offset(px(4.0))
        // A long one, and those beside it, scroll before the edges of the window
        .margin(px(8.0))
        .popup_style(|s| floating(s).min_w(px(180.0)).py(px(5.0)))
        .trigger(drops_from(drawn, label, open))
        .child(dynamic(move || items(open)));
    let menu = presented(menu, label);
    view().flex_none().child(menu)
}

/// The looks of a button that drops something
fn drops_from(drawn: View, label: &'static str, open: Signal<bool>) -> View {
    drawn
        .rounded(px(RADIUS))
        .cursor_pointer()
        .hover(|s| s.bg(look::hover()))
        .focus_visible(look::ring)
        .style_when(move || open.get(), |s| s.bg(look::on()))
        .label(label)
}

/// A button that drops a panel beside it, until a press elsewhere
pub fn dropped(
    drawn: View,
    label: &'static str,
    side: Placement,
    content: impl Fn() -> View + 'static,
) -> View {
    let open = signal(false);
    view().flex_none().child(panel_of(
        drops_from(drawn, label, open),
        open,
        (side, Align::Start, 4.0),
        move || floating(content()),
    ))
}

/// The panel of a trigger that is all drawn, where it is placed and how far
pub fn panel_of(
    trigger: View,
    open: Signal<bool>,
    (side, align, away): (Placement, Align, f32),
    content: impl Fn() -> View + 'static,
) -> PopoverElement {
    popover()
        .open(move || Some(open.get()))
        .on_open_change(move |event: &PopoverEvent| {
            if let PopoverEvent::OpenChange(on, _) = event {
                open.set(*on);
            }
        })
        .placement(side)
        .align(align)
        .offset(px(away))
        .trigger(trigger)
        .child(dynamic(content))
}

/// A row that opens a menu beside it, with what is chosen there
#[derive(Clone)]
pub struct Lead {
    pub name: &'static str,
    pub now: Rc<dyn Fn() -> String>,
    pub rows: Rc<dyn Fn() -> Vec<Row>>,
}

/// A button that drops rows, each with a menu of its own: it all stays while choices are made
pub fn leads(
    drawn: View,
    label: &'static str,
    side: Placement,
    leads: impl Into<Rc<[Lead]>>,
) -> View {
    let leads = leads.into();
    menu_at_side(drawn, label, true, side, move || {
        leads.iter().cloned().map(Row::Lead).collect()
    })
}

/// The menu of a right click on something, or of a finger held on it. Before it opens, `ask` is
/// told where, and says whether there is one.
pub fn menu_on(
    on: View,
    open: Signal<bool>,
    ask: impl Fn(Point<Points>) -> bool + 'static,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> ContextMenuElement {
    let at = signal(Point::default());
    let on = on
        .on_context_menu(move |event: &ContextMenuEvent| at.set(event.page_position))
        .on_touch(move |event: &TouchEvent| {
            if let (TouchPhase::Start, Some(point)) = (event.phase, event.points.first()) {
                at.set(point.page);
            }
        });
    let rows = Rc::new(rows);
    context_menu()
        .open(move || Some(open.get()))
        .on_open_change(move |event: &ContextMenuEvents| {
            if let ContextMenuEvents::OpenChange(on, _) = event {
                open.set(*on && ask(at.get_untracked()));
            }
        })
        .popup_style(|s| floating(s).min_w(px(180.0)).py(px(5.0)))
        .trigger(on)
        .child(dynamic(move || {
            let rows = rows.clone();
            // About what it was asked on, whatever changes meanwhile
            untracked(|| {
                view().children(rows().into_iter().map(|row| shown(row, open, false, None)))
            })
        }))
}

/// The rows of a menu. Those of one that stays are made once, for the keyboard to stay on its
/// item: only the checks change.
fn listed(rows: Rc<dyn Fn() -> Vec<Row>>, open: Signal<bool>, stays: bool) -> AnyElement {
    if !stays {
        return dynamic(move || {
            let rows = rows().into_iter();
            rows.map(|row| shown(row, open, false, None))
                .collect::<Vec<_>>()
        })
        .into_element();
    }
    let made = untracked(|| rows());
    let on = computed(move || {
        let rows = rows().into_iter();
        rows.map(|row| matches!(row, Row::Choice { on: true, .. }))
            .collect::<Vec<_>>()
    });
    let made = made.into_iter().enumerate().map(|(index, row)| {
        let on = computed(move || on.with(|on| on.get(index) == Some(&true)));
        shown(row, open, true, Some(on))
    });
    view().children(made.collect::<Vec<_>>()).into_element()
}

/// An item of a menu, which the keyboard shows as the pointer does
pub fn item(name: impl Into<SharedString>) -> MenuItemElement {
    menu_item()
        .accessibility_label(name.into())
        .flex_row()
        .items_center()
        // A finger needs more room than a pointer
        .map(|item| match untracked(is_phone) {
            true => item.h(px(46.0)).px(px(10.0)).rounded(px(10.0)),
            false => item.h(px(28.0)).px(px(12.0)),
        })
        .gap(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(look::hover()))
        .focus_visible(|s| s.bg(look::hover()))
}

fn shown(row: Row, open: Signal<bool>, stays: bool, now: Option<Memo<bool>>) -> AnyElement {
    match row {
        Row::Drawn(draw) => draw(Rc::new(move || open.set(false))).into_element(),
        Row::Heading(name) => view()
            .px(px(12.0))
            .pt(px(7.0))
            .pb(px(3.0))
            .child(small(name).text_color(look::ink_3()))
            .into_element(),
        Row::Lead(Lead { name, now, rows }) => {
            let row = item(name)
                .child(text(name).flex_1())
                .child(small(move || SharedString::from(now())))
                .child(icon(icons::RIGHT).size(px(12.0)).text_color(look::ink_2()));
            let beside = dynamic(move || {
                let rows = listed(rows.clone(), open, true);
                view().test_id("more").child(rows)
            });
            // In place of the rows it is among, on a phone
            let back = item(name)
                .child(icon(icons::LEFT).size(px(14.0)).text_color(look::ink_2()))
                .child(text(name).font_weight(FontWeight::SEMIBOLD));
            submenu()
                .back(back)
                .offset(px(4.0))
                .trigger(row)
                .child(beside)
                .into_element()
        }
        Row::Line => view().h(px(1.0)).my(px(5.0)).bg(line()).into_element(),
        Row::Place {
            icon: path,
            name,
            says,
            on,
            pick,
        } => item(name.clone())
            .max_w(px(320.0))
            .role(AccessibilityRole::MenuItemRadio)
            .checked(Some(on))
            .on_select(move || pick())
            .child(icon(path).size(px(15.0)).text_color(look::ink_2()))
            .child(text(name).flex_1().number_of_lines(1u32))
            .child(small(says).text_color(look::WARNING))
            .child(check(on))
            .into_element(),
        Row::Act {
            icon: path,
            name,
            keys,
            pick,
        } => item(name)
            .on_select(move || pick())
            .child(icon(path).size(px(15.0)).text_color(look::ink_2()))
            .child(text(name).flex_1().number_of_lines(1u32))
            .child(small(keys).text_color(look::ink_3()))
            .into_element(),
        Row::Choice { name, on, pick } => {
            let on = move || now.map_or(on, |now| now.get());
            item(name.clone())
                .gap(px(16.0))
                .checked(move || Some(on()))
                .close_on_select(!stays)
                .on_select(move || pick())
                .child(text(name).flex_1().number_of_lines(1u32))
                .child(dynamic(move || check(on())))
                .into_element()
        }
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
    name: String,
    /// Whether it is named in a bar, not where the content has its own
    is_titled: bool,
    /// At the top of the window rather than in its middle
    is_high: bool,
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
            name: title.into(),
            is_titled: true,
            is_high: false,
            width,
            content: Rc::new(move || content().into_element()),
        }));
    }

    /// Shows a content with its own bar, at the top of the window or in its middle
    pub fn show_bare<E: IntoElement>(
        &self,
        name: &str,
        is_high: bool,
        width: f32,
        content: impl Fn() -> E + 'static,
    ) {
        self.0.set(Some(Shown {
            name: name.to_owned(),
            is_titled: false,
            is_high,
            width,
            content: Rc::new(move || content().into_element()),
        }));
    }

    pub fn is_named(&self, name: &str) -> bool {
        self.0
            .with_untracked(|shown| shown.as_ref().is_some_and(|shown| shown.name == name))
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

    /// The same, followed
    pub fn shows(&self) -> bool {
        self.0.with(Option::is_some)
    }

    /// Over everything else of the window, whose keys it takes. What is `over` is seen in it too.
    pub fn layer(self, over: impl Fn() -> View + 'static) -> AnyElement {
        dynamic(move || {
            self.0.get().map(|shown| {
                let name = shown.name.clone();
                let bar = shown.is_titled.then(|| {
                    view()
                        .flex_row()
                        .items_center()
                        .flex_none()
                        .pl(px(20.0))
                        .pr(px(12.0))
                        .pt(px(12.0))
                        .pb(px(6.0))
                        .child(
                            text(shown.name.clone())
                                .flex_1()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(icon_button(icons::CLOSE, "Close", move || self.close()))
                });
                let behind = view()
                    .absolute()
                    .inset_0()
                    .bg(rgb(0x000000).to_hsla().opacity(0.45))
                    .window_drag(false)
                    .focusable(false)
                    .label("Close dialog")
                    .on_press(move || self.close());
                let panel = floating(view())
                    .w(px(shown.width))
                    .max_w(percentage(0.94))
                    .max_h(percentage(0.9))
                    .overflow_hidden()
                    .children(bar)
                    .child((shown.content)());
                dialog()
                    .label(name)
                    .animation(ModalAnimation::Fade)
                    .on_cancel(move || self.close())
                    .child(
                        view()
                            .flex_1()
                            .items_center()
                            .when(!shown.is_high, |v| v.justify_center())
                            .when(shown.is_high, |v| v.pt(px(BAR + 6.0)))
                            .child(behind)
                            .child(panel)
                            .child(over()),
                    )
            })
        })
        .into_element()
    }
}
