//! A name changed where it is written.

use std::cell::Cell;
use std::rc::Rc;

use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::look::{FONT, INK, RADIUS, SUNKEN};

/// The field in the place of a name, all of it selected: return or a press elsewhere keeps what
/// is typed, escape doesn't. `done` is told once, with the new name if there is one.
pub fn in_place(name: &str, done: impl Fn(Option<String>) + 'static) -> Input {
    let before = name.to_owned();
    let typed = signal(before.clone());
    let over = Cell::new(false);
    let done = Rc::new(move |keeps: bool| {
        // Taken off the window, it is left too
        if over.replace(true) {
            return;
        }
        let now = typed.get_untracked().trim().to_owned();
        done(Some(now).filter(|now| keeps && *now != before));
    });
    let (entered, left) = (done.clone(), done.clone());
    input()
        .value(move || typed.get())
        .on_change(move |text: &str| typed.set(text.to_owned()))
        .on_submit(move |_: &str| entered(true))
        .on_blur(move || left(true))
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                done(false);
            }
        })
        .auto_focus(true)
        .select_text_on_focus(true)
        .test_id("in-place")
        .px(px(6.0))
        .rounded(px(RADIUS))
        .bg(SUNKEN)
        .font_family(FONT)
        .text_size(px(13.0))
        .text_color(INK)
}
