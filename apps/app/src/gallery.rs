//! The first page of the web app on its own site, while it has no flight: a log to choose, or an
//! example in pictures.

use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use nsh_core::element::ResizeMode;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button_with;
use crate::flights::{EXAMPLES, Example, distance};
use crate::icons;
use crate::look::{self, Clicked, line};
use crate::opening::{self, LogFile};
use crate::phone::is_phone;
use crate::settings::units;

const WIDTH: f32 = 984.0;
/// Around each card: two of them make the room between two cards
const AROUND: f32 = 8.0;
/// A picture's height for its width
const SHAPE: f32 = 450.0 / 720.0;
/// The least room of a card
const LEAST: f32 = 250.0;

pub fn gallery(tabs: &Rc<Tabs>) -> View {
    let room = signal(0.0_f32);
    let across = computed(move || (room.get() / LEAST).floor().clamp(1.0, 3.0));
    let cards = EXAMPLES
        .iter()
        .map(|example| card(tabs, example, room, across));
    let cards = view()
        .flex_row()
        .flex_wrap()
        .children(cards.collect::<Vec<_>>());
    let content = view()
        .w_full()
        .max_w(px(WIDTH))
        .px(px(12.0))
        .pt(px(52.0))
        .pb(px(40.0))
        .child(head(tabs))
        .child(
            view()
                .on_layout(move |b: &Bounds<Points>| room.set(b.size.width.0))
                .child(heading("Explore a flight"))
                .child(cards),
        );
    view().flex_1().min_h(px(0.0)).test_id("gallery").child(
        scroll()
            .flex_1()
            .child(view().w_full().items_center().child(content)),
    )
}

fn head(tabs: &Rc<Tabs>) -> View {
    let says = match untracked(is_phone) {
        true => "Your logs are read in your browser and never uploaded.",
        false => "Drop a log anywhere on this page. It's read in your browser and never uploaded.",
    };
    let pick = tabs.clone();
    view()
        .items_center()
        .gap(px(10.0))
        .px(px(AROUND))
        .child(
            text("Refly every flight")
                .text_center()
                .text_size(px(30.0))
                .line_height(px(38.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            text(says)
                .text_center()
                .text_size(px(15.0))
                .line_height(px(22.0))
                .text_color(look::ink_2()),
        )
        .child(view().my(px(8.0)).child(button_with(
            icons::FOLDER,
            "Choose files",
            true,
            move || opening::pick(&pick),
        )))
        .child(view().child(opening::progress(tabs)))
        .child(
            text("DJI, ArduPilot, PX4, Betaflight, INAV, Parrot, Autel, Litchi, Airdata and more")
                .text_size(px(12.0))
                .text_center()
                .text_color(look::ink_3()),
        )
}

fn heading(title: &'static str) -> Text {
    text(title)
        .px(px(AROUND))
        .pt(px(36.0))
        .pb(px(6.0))
        .text_size(px(15.0))
        .line_height(px(20.0))
        .font_weight(FontWeight::SEMIBOLD)
}

fn card(tabs: &Rc<Tabs>, example: &'static Example, room: Signal<f32>, across: Memo<f32>) -> View {
    let tabs = tabs.clone();
    let width = move || (room.get() / across.get()).floor();
    let picture = image(format!("examples/{}.jpg", example.file))
        .w_full()
        .h(move || px(((width() - 2.0 * AROUND) * SHAPE).max(0.0)))
        .bg(look::SUNKEN)
        .object_fit(ResizeMode::Cover);
    let pair = |left: Text, right: Text| {
        let row = view().flex_row().justify_between().gap(px(8.0));
        row.child(left.flex_shrink_1().number_of_lines(1u32))
            .child(right.text_color(look::ink_2()))
    };
    let title = text(example.title).font_weight(FontWeight::SEMIBOLD);
    let aircraft = text(example.aircraft).text_color(look::ink_2());
    let far = move || SharedString::from(distance(example.meters, units()));
    let told = view()
        .gap(px(2.0))
        .px(px(12.0))
        .py(px(10.0))
        .child(pair(title, text(clock(example.seconds))))
        .child(pair(aircraft, text(far)));
    view().w(move || px(width())).p(px(AROUND)).child(
        view()
            .flex_1()
            .rounded(px(look::FRAME))
            .border_1()
            .border_color(line())
            .bg(look::PANEL)
            .overflow_hidden()
            .cursor_pointer()
            .hover(|s| s.bg(look::CONTROL))
            .focus_visible(look::ring)
            .label(example.title)
            .on_click(move || opening::open(&tabs, vec![LogFile::Example(example)]))
            .child(picture)
            .child(told),
    )
}
