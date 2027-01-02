//! The controls of the app: they are NSH's, which knows the keyboard and the screen readers, with
//! our look.

use nsh_base::{ButtonElement, CheckboxElement, RadioElement, SwitchElement, checkbox, radio};
use nsh_base::{ProgressElement, RadioGroupElement, progress, radio_group};
use nsh_core::element::input;
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use crate::current::Current;
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, CONTROL, INK, ON_ACCENT, RADIUS, RAISED, SUNKEN, ring};

/// A button with its name
pub fn button(name: &'static str, primary: bool, press: impl Fn() + 'static) -> ButtonElement {
    button_of(None, name, primary, press)
}

/// The same, with an icon before its name
pub fn button_with(
    sign: &'static str,
    name: &'static str,
    primary: bool,
    press: impl Fn() + 'static,
) -> ButtonElement {
    button_of(Some(sign), name, primary, press)
}

fn button_of(
    sign: Option<&'static str>,
    name: &'static str,
    primary: bool,
    press: impl Fn() + 'static,
) -> ButtonElement {
    let ink = if primary { ON_ACCENT } else { INK };
    let sign = sign.map(|sign| icon(sign).size(px(16.0)).text_color(ink));
    let button = nsh_base::button()
        .accessibility_label(name)
        .on_press(press)
        .cursor_pointer()
        .h(px(30.0))
        .flex_row()
        .gap(px(7.0))
        .items_center()
        .justify_center()
        .px(px(14.0))
        .rounded(px(RADIUS))
        .disabled_style(|s| s.opacity(0.45));
    match primary {
        true => button
            .bg(ACCENT)
            .focus_visible(|s| {
                let inside = px(-4.0);
                ring(s).outline_color(ON_ACCENT).outline_offset(inside)
            })
            .children(sign)
            .child(text(name).text_color(ON_ACCENT)),
        false => button
            .bg(CONTROL)
            .hover(|s| s.bg(look::on()))
            .focus_visible(ring)
            .children(sign)
            .child(text(name)),
    }
}

/// A line to type in
pub fn field() -> Input {
    input()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(RADIUS))
        .bg(SUNKEN)
        .font_family(look::FONT)
        .text_size(px(13.0))
        .text_color(INK)
}

/// A button that opens a page in the browser
pub fn link(name: &'static str, press: impl Fn() + 'static) -> ButtonElement {
    let out = icon(icons::EXTERNAL)
        .size(px(14.0))
        .text_color(look::ink_2());
    button(name, false, press)
        .flex_row()
        .gap(px(5.0))
        .pr(px(10.0))
        .child(out)
}

pub fn switch(
    name: &'static str,
    on: impl Fn() -> bool + Clone + 'static,
    flip: impl Fn() + 'static,
) -> SwitchElement {
    let lit = on.clone();
    let color = move || if lit() { ACCENT } else { look::ink_4() };
    nsh_base::switch()
        .accessibility_label(name)
        .checked(on)
        .on_change(move |_: &bool| flip())
        .cursor_pointer()
        .flex_none()
        .border_2()
        .border_color(rgb(0x000000).to_hsla().opacity(0.0))
        .rounded(px(12.0))
        // Around its track, whose color is the same
        .focus_visible(|s| s.border_color(ACCENT))
        .track_class("w-[34px] h-[20px] p-[2px] rounded-full transition-colors duration-150")
        .track_style(|s| s.bg(color))
        .thumb_class(
            "w-[16px] h-[16px] rounded-full bg-white transition-transform duration-150 \
             checked:translate-x-[14px]",
        )
}

/// One of a `radio_group`, which moves from one to the next by the arrow keys
pub fn option(
    name: impl Into<SharedString>,
    on: impl Fn() -> bool + 'static,
    pick: impl Fn() + 'static,
) -> RadioElement {
    let name = name.into();
    let written = text(name.clone()).number_of_lines(1u32).text_color(INK);
    option_of(name, on, pick, written)
}

/// The same, whatever it shows of its name
fn option_of(
    name: SharedString,
    on: impl Fn() -> bool + 'static,
    pick: impl Fn() + 'static,
    content: impl IntoElement,
) -> RadioElement {
    radio()
        .accessibility_label(name)
        .checked(on)
        .on_change(move |_: &bool| pick())
        .cursor_pointer()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS))
        .focus_visible(ring)
        .child(content)
}

/// One of a few, side by side, `sign` before each name if there is one
pub fn segments<T: Copy + PartialEq + 'static>(
    says: &'static str,
    all: &[T],
    name: fn(T) -> &'static str,
    sign: Option<fn(T) -> &'static str>,
    chosen: impl Fn() -> T + Copy + 'static,
    choose: impl Fn(T) + Copy + 'static,
) -> RadioGroupElement {
    let tabs = Current::new();
    let parts = all.iter().map(|&of| {
        let on = move || chosen() == of;
        let sign = sign.map(|sign| {
            let sign = icon(sign(of)).size(px(15.0));
            sign.text_color(look::ink_2())
        });
        let content = view()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .children(sign)
            .child(text(name(of)).number_of_lines(1u32).text_color(INK));
        let part = option_of(name(of).into(), on, move || choose(of), content)
            .flex_1()
            .px(px(6.0));
        let part = view().flex_grow(1.0).h_full().child(part);
        tabs.tab(part, on)
    });
    let parts: Vec<View> = parts.collect();
    let current = tabs.mark().top(px(2.0)).bottom(px(2.0));
    radio_group()
        .axis(Axis::Horizontal)
        .accessibility_label(says)
        .flex_row()
        .flex_none()
        .rounded(px(look::RADIUS))
        .bg(SUNKEN)
        .child(current.rounded(px(look::RADIUS)).bg(RAISED))
        .children(parts)
}

/// A row that is ticked or not, `mark` at its end
pub fn ticked(
    name: impl Into<SharedString>,
    on: impl Fn() -> bool + 'static,
    turn: impl Fn() + 'static,
    content: View,
    mark: impl IntoElement,
) -> CheckboxElement {
    checkbox()
        .accessibility_label(name.into())
        .checked(on)
        .on_change(move |_: &bool| turn())
        .cursor_pointer()
        .focus_visible(ring)
        // The mark comes first in it, and shows last
        .flex_row_reverse()
        .items_center()
        .indicator(mark)
        .child(content.flex_1().min_w(px(0.0)))
}

/// How much is done, from 0 to 1
pub fn done(part: impl Fn() -> f32 + 'static) -> ProgressElement {
    progress()
        .value(move || part() * 100.0)
        .track_class("h-[4px] rounded-full overflow-hidden")
        .track_style(|s| s.bg(CONTROL))
        .indicator_class("h-full rounded-full")
        .indicator_style(|s| s.bg(ACCENT))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use nsh_base::radio_group;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    use super::*;

    #[component]
    fn Shown() -> impl IntoElement {
        let (unit, is_on, ticks) = (signal("Meters"), signal(false), signal(0));
        let units = ["Meters", "Feet"]
            .map(|name| option(name, move || unit.get() == name, move || unit.set(name)));
        view()
            .child(radio_group().children(units))
            .child(switch(
                "Sound",
                move || is_on.get(),
                move || is_on.update(|on| *on = !*on),
            ))
            .child(ticked(
                "Home",
                move || ticks.get() == 1,
                move || ticks.update(|ticks| *ticks += 1),
                view().child(text("Home")),
                view(),
            ))
            .child(button("Save", true, || ()).disabled(true))
            .child(text(move || {
                format!("{}, {}, {}", unit.get(), is_on.get(), ticks.get())
            }))
    }

    #[test]
    fn the_keyboard_reaches_them() {
        let mut config = EngineConfig::new(windowed_root::<Shown>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Meters, false, 0").unwrap();
        for key in ["tab", "right", "tab", "space", "tab", "space"] {
            app.press_key(key).unwrap();
        }
        app.wait_for("Feet, true, 1").unwrap();
        app.wait_for("role:switch[Sound]").unwrap();
        app.wait_for("role:checkbox[Home]").unwrap();
    }
}
