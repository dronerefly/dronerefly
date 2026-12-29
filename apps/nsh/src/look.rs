//! The colors of the app, and the controls drawn with them.

use nsh_core::prelude::*;

pub const ACCENT: u32 = 0x2f8cff;
pub const BACKGROUND: u32 = 0x131417;
pub const PANEL: u32 = 0x18191d;
pub const CONTROL: u32 = 0x1f2125;
pub const CONTROL_OVER: u32 = 0x2a2d33;
pub const SUNKEN: u32 = 0x08090b;
pub const INK: u32 = 0xeceef1;
pub const INK_FAINT: u32 = 0x9a9da3;
pub const LINE: u32 = 0x26282c;
/// Around a control, seen on the dark map too
pub const BORDER: u32 = 0x3a3d44;
pub const WARNING: u32 = 0xf0b43c;
pub const ERROR: u32 = 0xf25f5c;

/// A color as the map takes it: sRGB, opaque
pub fn bytes(color: u32) -> [u8; 4] {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b, 0xff]
}

/// A button with a word on it
pub fn button<M>(
    id: &'static str,
    label: impl IntoReactive<SharedString>,
    press: impl IntoListener<PressEvent, M>,
) -> View {
    view()
        .test_id(id)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(CONTROL))
        .hover(|s| s.bg(rgb(CONTROL_OVER)))
        .active(|s| s.opacity(0.7))
        .on_press(press)
        .child(text(label).text_sm().text_color(rgb(INK)))
}

/// Minutes and seconds, with the tenths
pub fn clock(t: f64) -> String {
    let tenths = (t.max(0.0) * 10.0).floor() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_never_shows_sixty_seconds() {
        assert_eq!(clock(0.0), "0:00.0");
        assert_eq!(clock(59.99), "0:59.9");
        assert_eq!(clock(60.0), "1:00.0");
        assert_eq!(clock(483.25), "8:03.2");
    }

    #[test]
    fn a_color_keeps_its_channels() {
        assert_eq!(bytes(ACCENT), [0x2f, 0x8c, 0xff, 0xff]);
    }
}
