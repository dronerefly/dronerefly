//! The colors and the shapes of the app, in light and in dark, and the small elements drawn with
//! them.

use dronerefly_flight_display::{Hue, Shade};
use dronerefly_flight_drawing::paint::palette;
use nsh_base::button;
use nsh_core::FadingEdge;
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;

use crate::icons::icon;
use crate::phone::is_phone;

pub const FONT: &str = "Inter, sans-serif";
pub const MONO: &str = "Geist Mono, monospace";
/// The same, in a canvas
pub const CANVAS_FONT: &str = "11px Inter, sans-serif";
pub const CANVAS_MONO: &str = "11px 'Geist Mono', monospace";

/// A color the views have too, in light and in dark
const fn shared([light, dark]: [u32; 2]) -> AdaptiveColor {
    AdaptiveColor::rgb(light, dark)
}

/// The only accent: the primary action, what is selected, the playhead
pub const ACCENT: AdaptiveColor = shared(palette::ACCENT);
/// Over the accent
pub const ON_ACCENT: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0xffffff);
/// The names of the tags, over `tag()`
pub const TAG: AdaptiveColor = AdaptiveColor::rgb(0x1257b5, 0x9ccaff);
/// Behind the content: the bar of the window
pub const CHROME: AdaptiveColor = AdaptiveColor::rgb(0xeceef1, 0x0b0c0e);
pub const CONTENT: AdaptiveColor = shared(palette::CONTENT);
/// What floats
pub const PANEL: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0x18191d);
pub const CONTROL: AdaptiveColor = AdaptiveColor::rgb(0xe8eaee, 0x1f2125);
/// What is chosen in a control
pub const RAISED: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0x3a3d44);
/// Inputs and wells
pub const SUNKEN: AdaptiveColor = AdaptiveColor::rgb(0xdfe2e7, 0x08090b);
pub const INK: AdaptiveColor = shared(palette::INK);
pub const WARNING: AdaptiveColor = shared(palette::WARNING);
pub const ERROR: AdaptiveColor = shared(palette::ERROR);
pub const SUCCESS: AdaptiveColor = AdaptiveColor::rgb(0x1f9d60, 0x4cc78a);

/// Radius of what is pressed
pub const RADIUS: f32 = 3.0;

/// `INK` seen through, by its opacity in light and in dark
fn faded(light: f32, dark: f32) -> AdaptiveColor {
    AdaptiveColor::new(INK.light.opacity(light), INK.dark.opacity(dark))
}

/// Black in light and white in dark, laid over any surface
fn wash(light: f32, dark: f32) -> AdaptiveColor {
    AdaptiveColor::new(
        rgb(0x000000).to_hsla().opacity(light),
        rgb(0xffffff).to_hsla().opacity(dark),
    )
}

pub fn ink_2() -> AdaptiveColor {
    faded(0.78, 0.72)
}

pub fn ink_3() -> AdaptiveColor {
    let [light, dark] = palette::INK_3;
    faded(light, dark)
}

/// Of what is off
pub fn ink_4() -> AdaptiveColor {
    faded(0.30, 0.28)
}

pub fn line() -> AdaptiveColor {
    let [light, dark] = palette::LINE;
    wash(light, dark)
}

pub fn hover() -> AdaptiveColor {
    wash(0.04, 0.05)
}

/// Under the pointer: the one shown has its mark under it already
pub fn hover_unless(shown: impl Fn() -> bool + 'static) -> impl Fn() -> AdaptiveColor + 'static {
    move || if shown() { wash(0.0, 0.0) } else { hover() }
}

/// Of what is on, among others that are not
pub fn on() -> AdaptiveColor {
    wash(0.08, 0.10)
}

/// Under the row picked in a list
pub fn picked() -> AdaptiveColor {
    ACCENT.opacity(0.16)
}

/// A tag, or what the list is filtered by
pub fn chip() -> View {
    view()
        .flex_row()
        .items_center()
        .h(px(22.0))
        .px(px(8.0))
        .gap(px(4.0))
        .rounded(px(RADIUS))
}

/// Under the name of a tag
pub fn tag() -> AdaptiveColor {
    ACCENT.opacity(0.24)
}

pub fn hue(hue: Hue) -> AdaptiveColor {
    let of = |dark| {
        let [r, g, b] = hue.rgb(dark);
        u32::from_be_bytes([0, r, g, b])
    };
    AdaptiveColor::rgb(of(false), of(true))
}

pub fn shade(shade: Shade) -> AdaptiveColor {
    match shade {
        Shade::Normal => hue(Hue::Blue),
        Shade::Automatic => hue(Hue::Teal),
        Shade::Assisted => hue(Hue::Purple),
        Shade::Neutral => hue(Hue::Gray),
        Shade::Success => SUCCESS,
        Shade::Warning => WARNING,
        Shade::Error => ERROR,
    }
}

/// The color of a state in its lane, gray where nothing happens
pub fn state(state: Shade, label: &str) -> AdaptiveColor {
    match state {
        Shade::Neutral if label == "On ground" => hue(Hue::Gray),
        Shade::Neutral => hue(Hue::Blue),
        Shade::Success => hue(Hue::Green),
        Shade::Warning => hue(Hue::Orange),
        other => shade(other),
    }
}

/// A color as the map takes it: sRGB, opaque
pub fn bytes(color: u32) -> [u8; 4] {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b, 0xff]
}

/// Numbers, and their units
pub fn mono(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .font_family(MONO)
        .text_size(px(12.0))
        .letter_spacing(px(-0.1))
        .number_of_lines(1u32)
}

/// Text beside the main one
pub fn small(content: impl IntoReactive<SharedString>) -> Text {
    let (size, height) = match untracked(is_phone) {
        true => (13.0, 17.0),
        false => (12.0, 16.0),
    };
    text(content)
        .text_size(px(size))
        .line_height(px(height))
        .text_color(ink_2())
        .number_of_lines(1u32)
}

/// A button of one icon
pub fn icon_button(path: &'static str, name: &'static str, press: impl Fn() + 'static) -> View {
    pressed_icon(icon(path), name, press)
}

/// A button of one icon, already drawn. What holds it takes its size and its place.
pub fn pressed_icon(icon: Svg, name: &'static str, press: impl Fn() + 'static) -> View {
    let button = button()
        .accessibility_label(name)
        .on_press(press)
        .cursor_pointer()
        .size_full()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS))
        .hover(|s| s.bg(on()))
        .focus_visible(ring)
        .tooltip(hint(name))
        .child(icon.size(px(16.0)).text_color(ink_2()));
    view()
        .size(px(28.0))
        .flex_none()
        .window_drag(false)
        .child(button)
}

/// What a click does something to: the pointer shows a hand over it
pub trait Clicked {
    fn on_click<M>(self, act: impl IntoListener<PressEvent, M>) -> Self;
}

impl Clicked for View {
    fn on_click<M>(self, act: impl IntoListener<PressEvent, M>) -> Self {
        self.cursor_pointer().focus_visible(ring).on_press(act)
    }
}

/// Around what the keyboard is on, in it: what is around may cut what goes out of it
pub fn ring(style: StyleRefinement) -> StyleRefinement {
    style
        .outline(px(2.0))
        .outline_color(ACCENT)
        .outline_offset(px(-2.0))
}

/// How a long content ends where there is more of it under what shows: over its last points
pub fn fade() -> FadingEdge {
    FadingEdge {
        end: px(24.0),
        ..FadingEdge::default()
    }
}

/// The fade of a content whose width changes, in points. NSH's mask in a browser takes a new width
/// only with a new fade, and cuts the content at the former one otherwise: this one changes with
/// the width, by less than shows.
pub fn fade_across(width: Signal<f32>) -> impl Fn() -> FadingEdge {
    move || {
        let mut fade = fade();
        if cfg!(target_arch = "wasm32") {
            fade.end += px(width.get() / 10_000.0);
        }
        fade
    }
}

/// One of several tabs, for the screen readers
pub fn as_tab(tab: View, is_shown: impl Fn() -> bool + 'static) -> View {
    tab.role(AccessibilityRole::Tab)
        .accessibility_state(move || AccessibilityState {
            selected: is_shown(),
            ..AccessibilityState::default()
        })
}

/// The name of what the pointer rests on
pub fn hint(name: &'static str) -> AnyElement {
    view()
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .bg(PANEL)
        .border_1()
        .border_color(line())
        .shadow_md()
        .child(small(name).font_family(FONT).text_color(INK))
        .into_element()
}

/// A line between two rows
pub fn rule() -> View {
    view().h(px(1.0)).flex_none().bg(line())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_keeps_its_channels() {
        assert_eq!(bytes(0x2f8cff), [0x2f, 0x8c, 0xff, 0xff]);
    }
}
