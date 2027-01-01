//! The images of the flight: a press on one moves the playhead to when it was taken, and one can
//! be shown large. Those whose time isn't known come after the others.

use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::format::clock;
use dronerefly_model::{Flight, Media, MediaTime};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;

use crate::export;
use crate::flight::Say;
use crate::icons;
use crate::look::{self, ACCENT, Clicked, SUNKEN, icon_button, line, mono, small};
use crate::menu::Dialogs;
use crate::player::Player;
use crate::work::Desk;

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
    /// An image is still saved once its dialog is closed
    owner: Owner,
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
            owner: Owner::current(),
        }
    }

    pub fn panel(&self, player: &Rc<Player>, dialogs: Dialogs, say: &Say) -> Scroll {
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
        let enlarged = Enlarged {
            flight: player.flight.clone(),
            order: Rc::new(order(media)),
            small: self.small.clone(),
            large: self.large.clone(),
            owner: self.owner,
            say: say.clone(),
        };
        let images = order(media).into_iter().enumerate().map(|(at, index)| {
            let (player, t) = (player.clone(), media[index].t);
            let timed = is_timed(&media[index]);
            let small_ones = self.small.result;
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
            let enlarged = enlarged.clone();
            let enlarge = move || enlarged.show(dialogs, at);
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

/// The images one at a time, in a dialog
#[derive(Clone)]
struct Enlarged {
    flight: Arc<Flight>,
    /// The index of each, as the panel has them
    order: Rc<Vec<usize>>,
    small: Rc<Desk<(), Vec<Option<Picture>>>>,
    large: Rc<Desk<usize, Large>>,
    owner: Owner,
    say: Say,
}

impl Enlarged {
    /// The one at a place of the panel
    fn media(&self, at: usize) -> &Media {
        &self.flight.media()[self.order[at]]
    }

    fn show(&self, dialogs: Dialogs, first: usize) {
        let of = self.clone();
        dialogs.show_bare("Image", false, 1100.0, move || of.content(dialogs, first));
    }

    fn content(&self, dialogs: Dialogs, first: usize) -> View {
        let at = signal(first);
        let of = self.clone();
        effect(move || of.ask(at.get()));
        let last = self.order.len() - 1;
        let back = move || at.update(|at| *at = at.saturating_sub(1));
        let on = move || at.update(|at| *at = last.min(*at + 1));
        on_key("left", move |_| back());
        on_key("right", move |_| on());
        let (named, saved, shown) = (self.clone(), self.clone(), self.clone());
        let title = move || match named.media(at.get()) {
            image if is_timed(image) => format!("Image at {}", clock(image.t)),
            _ => "Image, time unknown".to_owned(),
        };
        let place = move || SharedString::from(format!("{} of {}", at.get() + 1, last + 1));
        let steps = [
            (
                icons::LEFT,
                "Previous image",
                0,
                Rc::new(back) as Rc<dyn Fn()>,
            ),
            (icons::RIGHT, "Next image", last, Rc::new(on)),
        ]
        .map(|(icon, name, end, go)| {
            icon_button(icon, name, move || go())
                .style_when(move || at.get() == end, |s| s.opacity(0.35))
        });
        let bar = view()
            .flex_row()
            .items_center()
            .flex_none()
            .gap(px(4.0))
            .pl(px(20.0))
            .pr(px(12.0))
            .pt(px(12.0))
            .pb(px(6.0))
            .child(
                text(move || SharedString::from(title()))
                    .flex_1()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(1u32),
            )
            .when(last > 0, |bar| {
                bar.child(small(place).mr(px(4.0))).children(steps)
            })
            .child(icon_button(icons::EXPORT, "Save image", move || {
                saved.save(at.get_untracked());
            }))
            .child(icon_button(icons::CLOSE, "Close", move || dialogs.close()));
        let picture = dynamic(move || {
            let index = shown.order[at.get()];
            let large = shown.large.result.get();
            let large = large.filter(|large| large.0.0 == index);
            let picture = match large {
                Some(large) => large.0.1.clone(),
                // The one of the panel until then
                None => shown.small.result.get()?.0.get(index)?.clone(),
            };
            Some(match picture {
                Some(picture) => image(picture.source())
                    .size_full()
                    .object_fit(ResizeMode::Contain)
                    .into_element(),
                None => small("Unreadable image").into_element(),
            })
        });
        let room = view().h(px(620.0)).flex_shrink_1().p(px(12.0));
        view().flex_shrink_1().child(bar).child(room.child(picture))
    }

    fn ask(&self, at: usize) {
        let flight = self.flight.clone();
        self.large.ask(self.order[at], move |&index| {
            let flight = flight.clone();
            move || (index, decode(&flight.media()[index].data, LARGE))
        });
    }

    /// Its file as the log holds it
    fn save(&self, at: usize) {
        let image = self.media(at);
        let (name, kind) = (file_name(image, at), ("Image", image.extension()));
        let (data, say) = (image.data.to_vec(), self.say.clone());
        self.owner.run(|| {
            spawn(async move {
                export::save(&say, "Image saved", kind, &name, async { Ok(data) }).await;
            });
        });
    }
}

/// Named by its time, else by its place in the panel
fn file_name(image: &Media, at: usize) -> String {
    let name = match is_timed(image) {
        // No colon in the name of a file
        true => clock(image.t).replace(':', "-"),
        false => (at + 1).to_string(),
    };
    format!("snapshot-{name}.{}", image.extension())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_an_image_gives_none() {
        assert!(decode(b"not an image", SMALL).is_none());
    }
}
