//! The images of the flight: a press on one moves the playhead to when it was taken, and one can
//! be shown large. Those whose time isn't known come after the others.

use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::format::clock;
use dronerefly_model::{Media, MediaTime};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;

use crate::icons;
use crate::look::{self, ACCENT, Clicked, SUNKEN, icon_button, line, mono, small};
use crate::menu::Dialogs;
use crate::player::Player;
use crate::work::{Desk, Shared};

/// The least width of an image in the grid
const NARROWEST: f32 = 124.0;
const GAP: f32 = 8.0;
const PAD: f32 = 14.0;
/// Pixels of the longest side of an image in the grid, and of one shown large
const SMALL: u32 = 560;
const LARGE: u32 = 2400;

/// An image decoded: its width, its height and its pixels
#[derive(Clone)]
struct Picture(u32, u32, Arc<[u8]>);

impl Picture {
    fn source(&self) -> ImageSrc {
        ImageSrc::rgba(self.0, self.1, self.2.clone())
    }
}

/// One enlarged, with its index
type Large = (usize, Option<Picture>);

pub struct Snapshots {
    small: Rc<Desk<(), Vec<Option<Picture>>>>,
    /// The one enlarged last, with its index
    large: Rc<Desk<usize, Large>>,
}

fn is_timed(image: &Media) -> bool {
    image.time == MediaTime::Taken
}

/// Those with their time first, in its order
fn order(media: &[Media]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..media.len()).collect();
    order.sort_by_key(|&index| !is_timed(&media[index]));
    order
}

/// The last taken at a time
fn current(media: &[Media], t: f64) -> Option<usize> {
    media
        .iter()
        .rposition(|image| is_timed(image) && image.t <= t)
}

fn decode(data: &[u8], most: u32) -> Option<Picture> {
    let reader = image::ImageReader::new(Cursor::new(data));
    let image = reader.with_guessed_format().ok()?.decode().ok()?;
    let image = match image.width().max(image.height()) > most {
        true => image.thumbnail(most, most),
        false => image,
    };
    let image = image.into_rgba8();
    Some(Picture(
        image.width(),
        image.height(),
        image.into_raw().into(),
    ))
}

impl Snapshots {
    pub fn new() -> Snapshots {
        Snapshots {
            small: Desk::new(),
            large: Desk::new(),
        }
    }

    pub fn panel(&self, player: &Rc<Player>, dialogs: Dialogs) -> Scroll {
        let flight = player.flight.clone();
        self.small.ask((), move |()| {
            let flight = flight.clone();
            move || {
                let media = flight.media().iter();
                media.map(|image| decode(&image.data, SMALL)).collect()
            }
        });
        let width = signal(0.0_f32);
        let each = computed(move || {
            let room = width.get() - 2.0 * PAD;
            let columns = ((room + GAP) / (NARROWEST + GAP)).floor().max(1.0);
            ((room + GAP) / columns - GAP).max(1.0)
        });
        let of = player.clone();
        let now = computed(move || current(of.flight.media(), of.playhead.get() + 1e-3));
        let media = player.flight.media();
        let images = order(media).into_iter().map(|index| {
            let (player, t) = (player.clone(), media[index].t);
            let timed = is_timed(&media[index]);
            let (small_ones, large) = (self.small.result, self.large.clone());
            let shown = dynamic(move || {
                let known = small_ones.with(|all| Some(all.as_ref()?.0.get(index)?.clone()));
                known.map(|picture| match picture {
                    Some(picture) => image(picture.source())
                        .size_full()
                        .object_fit(ResizeMode::Contain)
                        .into_element(),
                    None => small("Unreadable image").into_element(),
                })
            });
            let flight = player.flight.clone();
            let enlarge = move || {
                let flight = flight.clone();
                large.ask(index, move |&index| {
                    let flight = flight.clone();
                    move || (index, decode(&flight.media()[index].data, LARGE))
                });
                show_large(dialogs, large.result, index, timed.then_some(t));
            };
            view()
                .w(move || px(each.get()))
                .child(
                    view()
                        .group()
                        .w_full()
                        .h(move || px(each.get() * 9.0 / 16.0))
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .rounded(px(look::RADIUS))
                        .bg(SUNKEN)
                        .border_2()
                        .border_color(line())
                        .style_when(move || now.get() == Some(index), |s| s.border_color(ACCENT))
                        .label("Image")
                        .on_click(move || {
                            if timed {
                                player.go(t);
                            }
                        })
                        .child(shown)
                        .child(
                            view()
                                .absolute()
                                .top(px(4.0))
                                .right(px(4.0))
                                .rounded(px(look::RADIUS))
                                .bg(look::PANEL)
                                .child(icon_button(icons::ENLARGE, "Enlarge", enlarge)),
                        ),
                )
                .child(
                    mono(match timed {
                        true => clock(t),
                        false => "Time unknown".to_owned(),
                    })
                    .mt(px(3.0))
                    .text_color(look::ink_3()),
                )
        });
        scroll()
            .flex_1()
            .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(GAP))
                    .px(px(PAD))
                    .pb(px(PAD))
                    .children(images),
            )
    }
}

fn show_large(
    dialogs: Dialogs,
    result: Signal<Option<Shared<Large>>>,
    index: usize,
    t: Option<f64>,
) {
    let title = t.map_or("Image".to_owned(), |t| format!("Image at {}", clock(t)));
    dialogs.show(title, 1100.0, move || {
        view().h(px(620.0)).p(px(12.0)).child(dynamic(move || {
            // Not the one enlarged before it
            let shown = result.get().filter(|shown| shown.0.0 == index)?;
            Some(match &shown.0.1 {
                Some(picture) => image(picture.source())
                    .size_full()
                    .object_fit(ResizeMode::Contain)
                    .into_element(),
                None => small("Unreadable image").into_element(),
            })
        }))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_an_image_gives_none() {
        assert!(decode(b"not an image", SMALL).is_none());
    }
}
