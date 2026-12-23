//! The images of the flight: a click on one moves the playhead to when it was taken, and one can be
//! shown large, over the app. Those whose time isn't known come after the others.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Weak};

use dronerefly_model::{FlightLog, Media, MediaTime};
use dronerefly_session::Call;
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, Key, Modifiers, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use serde_json::json;

use crate::jobs::Jobs;
use crate::theme;
use crate::timeline::clock;
use crate::ui::icons::{self, Icon};
use crate::ui::widgets;

/// The width of an image in the grid, in points: the least in a narrow panel and in a large one,
/// and the most
const NARROWEST: (f32, f32) = (124.0, 220.0);
const WIDEST: f32 = 360.0;
const GAP: f32 = 8.0;
/// The shape of a place in the grid: an image of another stands within
const SHAPE: f32 = 16.0 / 9.0;
/// The width of an image by the pointer, over the map
const PREVIEW: f32 = 240.0;
/// Under an image, its time
const CAPTION: f32 = 20.0;
/// The bar over an image shown large
const BAR: f32 = 44.0;
/// Between an image shown large and the edges of the app
const AROUND: f32 = 24.0;
/// Pixels of the longest side of an image in the grid, and of one shown large
const SMALL: u32 = 560;
const LARGE: u32 = 4096;

/// An image the user asked to save
pub struct Save {
    pub name: String,
    pub extension: &'static str,
    pub bytes: Arc<[u8]>,
}

/// An image to draw, once decoded
enum Picture {
    Decoding,
    Ready(TextureHandle),
    /// It isn't an image, or of a kind the viewer doesn't read
    Damaged,
}

/// Whose image was decoded, and for which size
struct Decoded {
    flight: Weak<FlightLog>,
    index: usize,
    size: u32,
    image: Option<ColorImage>,
}

/// What the panels of the images share: the images decoded, and the one shown large
pub struct SnapshotsView {
    /// The flight they are of
    flight: Weak<FlightLog>,
    small: HashMap<usize, Picture>,
    /// The one shown large, by its index
    enlarged: Option<usize>,
    large: Option<(usize, Picture)>,
    jobs: Jobs<Decoded>,
}

/// What a panel keeps between frames
#[derive(Clone, Copy)]
struct Followed {
    current: Option<usize>,
    /// The image last clicked: in sight already, the grid stays where it is
    clicked: Option<usize>,
}

impl SnapshotsView {
    pub fn new(ctx: &egui::Context) -> Self {
        SnapshotsView {
            flight: Weak::new(),
            small: HashMap::new(),
            enlarged: None,
            large: None,
            jobs: Jobs::new(ctx),
        }
    }

    /// Shows an image large, by its place in the panel
    pub fn enlarge(&mut self, flight: &Arc<FlightLog>, place: usize) {
        self.follow(flight);
        self.enlarged = order(flight.media()).get(place).copied();
    }

    /// Lets go of the images of another flight
    fn follow(&mut self, flight: &Arc<FlightLog>) {
        let weak = Arc::downgrade(flight);
        if !self.flight.ptr_eq(&weak) {
            self.flight = weak;
            self.small.clear();
            self.enlarged = None;
            self.large = None;
        }
    }

    /// Takes the images decoded since the last frame
    fn poll(&mut self, ctx: &egui::Context) {
        for decoded in self.jobs.poll().into_iter().flatten() {
            if !self.flight.ptr_eq(&decoded.flight) {
                continue;
            }
            let picture = decoded.image.map_or(Picture::Damaged, |image| {
                let name = format!("snapshot {} {}", decoded.index, decoded.size);
                Picture::Ready(ctx.load_texture(name, image, TextureOptions::LINEAR))
            });
            if decoded.size == SMALL {
                self.small.insert(decoded.index, picture);
            } else if let Some(large) = &mut self.large {
                if large.0 == decoded.index {
                    large.1 = picture;
                }
            }
        }
    }

    /// Decodes an image off the UI thread
    fn decode(&mut self, ctx: &egui::Context, index: usize, media: &Media, size: u32) {
        let (flight, data) = (self.flight.clone(), media.data.clone());
        let most = ctx.input(|i| i.max_texture_side) as u32;
        let failed = flight.clone();
        self.jobs.spawn_or(
            async move {
                Decoded {
                    flight,
                    index,
                    size,
                    image: decode(&data, size.min(most)),
                }
            },
            move |_| Decoded {
                flight: failed,
                index,
                size,
                image: None,
            },
        );
    }

    /// The images of the flight in a grid
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        flight: &Arc<FlightLog>,
        playhead: f64,
        calls: &mut Vec<Call>,
    ) {
        self.follow(flight);
        self.poll(ui.ctx());
        let media = flight.media();
        if media.is_empty() {
            let pane = super::Pane::Snapshots;
            widgets::placeholder(ui, pane.icon(), pane.title(), "No image in this flight");
            return;
        }
        let order = order(media);
        let timed = order.iter().filter(|&&i| is_timed(&media[i])).count();
        let current = current(media, playhead);
        let id = ui.make_persistent_id("snapshots_followed");
        let last = ui.data(|d| d.get_temp::<Followed>(id));
        let mut followed = Followed {
            current,
            clicked: last.and_then(|last| last.clicked),
        };
        let changed = last.is_none_or(|last| last.current != current);
        let follow = changed && followed.clicked != current;
        if changed {
            followed.clicked = None;
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .content_margin(egui::Margin::same(super::PANEL_MARGIN))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let (columns, width) = columns(ui.available_width(), media.len());
                let (with, without) = order.split_at(timed);
                for (images, heading) in [(with, None), (without, Some("Time unknown"))] {
                    if images.is_empty() {
                        continue;
                    }
                    if let Some(heading) = heading {
                        widgets::section_label(ui, heading);
                        ui.add_space(6.0);
                    }
                    for row in images.chunks(columns) {
                        let caption = if heading.is_none() { CAPTION } else { 0.0 };
                        let height = width / SHAPE + caption;
                        let room = vec2(ui.available_width(), height + GAP);
                        let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
                        for (column, &index) in row.iter().enumerate() {
                            let left = rect.left() + column as f32 * (width + GAP);
                            let place =
                                Rect::from_min_size(pos2(left, rect.top()), vec2(width, height));
                            let image = &media[index];
                            let is_current = current == Some(index);
                            if follow && is_current {
                                ui.scroll_to_rect(place, None);
                            }
                            match self.place(ui, place, index, image, is_current) {
                                Some(Asked::Large) => self.enlarged = Some(index),
                                Some(Asked::Seek) => {
                                    followed.clicked = Some(index);
                                    calls.push(Call::new("playback_seek", json!({ "t": image.t })));
                                }
                                None => {}
                            }
                        }
                    }
                }
            });
        ui.data_mut(|d| d.insert_temp(id, followed));
    }

    /// An image in its place of the grid, over its time
    fn place(
        &mut self,
        ui: &mut Ui,
        place: Rect,
        index: usize,
        image: &Media,
        current: bool,
    ) -> Option<Asked> {
        if !ui.is_rect_visible(place) {
            return None;
        }
        self.keep(ui.ctx(), index, image);
        let timed = is_timed(image);
        let frame = Rect::from_min_size(place.min, vec2(place.width(), place.width() / SHAPE));
        let response = ui
            .interact(
                place,
                ui.scope_id().with(("snapshot", index)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let label = match timed {
            true => format!("Snapshot at {}", clock(image.t)),
            false => "Snapshot, time unknown".to_owned(),
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let painter = ui.painter();
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(frame, radius, theme::sunken());
        paint(painter, frame, self.small.get(&index), None, radius);
        let stroke = match current {
            true => Stroke::new(2.0, theme::accent()),
            false if response.hovered() => Stroke::new(1.0, theme::ink_3()),
            false => Stroke::new(1.0, theme::line()),
        };
        painter.rect_stroke(frame, radius, stroke, StrokeKind::Inside);
        if timed {
            let color = if current {
                theme::ink()
            } else {
                theme::ink_3()
            };
            painter.text(
                pos2(frame.left() + 1.0, (frame.bottom() + place.bottom()) / 2.0),
                Align2::LEFT_CENTER,
                clock(image.t),
                theme::mono(12.0),
                color,
            );
        }
        // Always there: a touch screen has no hover to show it
        let button = Rect::from_min_size(frame.right_top() + vec2(-28.0, 4.0), Vec2::splat(24.0));
        let enlarge = ui
            .interact(
                button,
                ui.scope_id().with(("enlarge", index)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Enlarge");
        enlarge.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Enlarge the snapshot")
        });
        let shade = if enlarge.hovered() { 200 } else { 120 };
        let painter = ui.painter();
        painter.rect_filled(button, radius, Color32::from_black_alpha(shade));
        icons::paint(painter, button.shrink(6.0), Icon::Maximize, Color32::WHITE);
        if enlarge.clicked() || response.double_clicked() || (response.clicked() && !timed) {
            Some(Asked::Large)
        } else {
            response.clicked().then_some(Asked::Seek)
        }
    }

    /// The image taken at a time, by the pointer: over its pinhole on the map
    pub fn preview(&mut self, ui: &Ui, flight: &Arc<FlightLog>, t: f64) {
        self.follow(flight);
        self.poll(ui.ctx());
        let mut images = flight.media().iter().enumerate();
        let Some((index, image)) = images.find(|(_, image)| is_timed(image) && image.t == t) else {
            return;
        };
        self.keep(ui.ctx(), index, image);
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique("snapshot_preview"),
            egui::PopupAnchor::Pointer,
        )
        .gap(14.0)
        .show(|ui| {
            let size = vec2(PREVIEW, PREVIEW / SHAPE);
            let (place, _) = ui.allocate_exact_size(size, Sense::hover());
            let radius = CornerRadius::same(theme::CONTROL_RADIUS);
            ui.painter().rect_filled(place, radius, theme::sunken());
            paint(ui.painter(), place, self.small.get(&index), None, radius);
            let time = egui::RichText::new(clock(t)).font(theme::mono(12.0));
            ui.label(time.color(theme::ink_2()));
        });
    }

    /// Decodes an image for the grid, once
    fn keep(&mut self, ctx: &egui::Context, index: usize, image: &Media) {
        let known = self.small.contains_key(&index);
        if !known {
            self.small.insert(index, Picture::Decoding);
            self.decode(ctx, index, image, SMALL);
        }
    }

    /// The arrows go from an image to the next while one is shown large, rather than along the
    /// flight
    pub fn shortcuts(&mut self, ctx: &egui::Context, flight: &Arc<FlightLog>) {
        self.follow(flight);
        if self.enlarged.is_none() {
            return;
        }
        for (key, by) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                self.step(flight.media(), by);
            }
        }
    }

    /// Shows the image before or after the one shown large, if there is one
    fn step(&mut self, media: &[Media], by: isize) {
        let order = order(media);
        let at = order.iter().position(|&i| Some(i) == self.enlarged);
        let next = at.and_then(|at| order.get(at.checked_add_signed(by)?));
        self.enlarged = next.copied().or(self.enlarged);
    }

    /// The image shown large over the app, if there is one. Gives it when the user saves it, which
    /// is offered with `export`.
    pub fn enlarged(
        &mut self,
        ctx: &egui::Context,
        flight: &Arc<FlightLog>,
        export: bool,
    ) -> Option<Save> {
        self.follow(flight);
        let media = flight.media();
        let index = self.enlarged?;
        let image = media.get(index)?;
        if self.large.as_ref().is_none_or(|(of, _)| *of != index) {
            self.large = Some((index, Picture::Decoding));
            self.decode(ctx, index, image, LARGE);
        }
        self.poll(ctx);
        let order = order(media);
        let at = order.iter().position(|&i| i == index)?;

        let screen = ctx.content_rect().shrink(AROUND).size();
        let size = |side: Option<u32>, or: f32| side.map_or(or, |side| side.max(1) as f32);
        let pixels = vec2(size(image.width, 1280.0), size(image.height, 720.0));
        let room = (screen - vec2(0.0, BAR)).max(Vec2::splat(1.0));
        // Up to twice its size: the images are small on a large screen
        let scale = (room / pixels).min_elem().min(2.0);
        let shown = pixels * scale;
        // Room for the bar over an image that is narrow
        let window = vec2(shown.x.max(screen.x.min(320.0)), shown.y + BAR);

        let mut save = None;
        let mut step = 0;
        let response = egui::Modal::new(egui::Id::unique("snapshot_enlarged"))
            .frame(widgets::dialog_frame().inner_margin(egui::Margin::ZERO))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(window, Sense::hover());
                let (bar, view) = rect.split_top_bottom_at_y(rect.top() + BAR);
                let title = match is_timed(image) {
                    true => clock(image.t),
                    false => "Time unknown".to_owned(),
                };
                let title = ui.painter().text(
                    pos2(bar.left() + 16.0, bar.center().y),
                    Align2::LEFT_CENTER,
                    title,
                    theme::semibold(14.0),
                    theme::ink(),
                );
                ui.painter().text(
                    pos2(title.right() + 10.0, bar.center().y),
                    Align2::LEFT_CENTER,
                    format!("{} of {}", at + 1, order.len()),
                    theme::body(13.0),
                    theme::ink_3(),
                );
                let buttons = egui::UiBuilder::new()
                    .max_rect(bar.shrink2(vec2(8.0, 0.0)))
                    .layout(egui::Layout::right_to_left(egui::Align::Center));
                ui.scope_builder(buttons, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if widgets::icon_button(ui, Icon::Close, "Close (Esc)").clicked() {
                        ui.close();
                    }
                    if export && widgets::icon_button(ui, Icon::Export, "Save the image").clicked()
                    {
                        save = Some(file(image, at));
                    }
                    ui.add_enabled_ui(at + 1 < order.len(), |ui| {
                        if widgets::icon_button(ui, Icon::Right, "Next (→)").clicked() {
                            step = 1;
                        }
                    });
                    ui.add_enabled_ui(at > 0, |ui| {
                        if widgets::icon_button(ui, Icon::Left, "Previous (←)").clicked() {
                            step = -1;
                        }
                    });
                });
                let bottom = CornerRadius {
                    sw: theme::PANEL_RADIUS,
                    se: theme::PANEL_RADIUS,
                    ..CornerRadius::ZERO
                };
                ui.painter().rect_filled(view, bottom, theme::sunken());
                let large = self.large.as_ref().map(|(_, picture)| picture);
                paint(ui.painter(), view, large, self.small.get(&index), bottom);
            });
        if step != 0 {
            self.step(media, step);
        }
        if response.should_close() {
            self.enlarged = None;
            self.large = None;
        }
        save
    }
}

/// What a click on an image asks for
enum Asked {
    Seek,
    Large,
}

fn is_timed(image: &Media) -> bool {
    image.time == MediaTime::Taken
}

/// The images as they are shown: those whose time is known first, by time
fn order(media: &[Media]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..media.len()).collect();
    order.sort_by_key(|&i| !is_timed(&media[i]));
    order
}

/// The last image taken at the playhead
fn current(media: &[Media], playhead: f64) -> Option<usize> {
    media
        .iter()
        .rposition(|image| is_timed(image) && image.t <= playhead)
}

/// How many images of `count` stand side by side in a width, and how wide each is: larger in a
/// large panel, and where there are few
fn columns(width: f32, count: usize) -> (usize, f32) {
    let narrowest = (width / 5.0).clamp(NARROWEST.0, NARROWEST.1);
    let fit = ((width + GAP) / (narrowest + GAP)) as usize;
    let columns = fit.min(count).max(1);
    let each = (width + GAP) / columns as f32 - GAP;
    (columns, each.clamp(1.0, WIDEST))
}

/// Draws an image whole in a place, or `instead` until it is decoded
fn paint(
    painter: &egui::Painter,
    place: Rect,
    picture: Option<&Picture>,
    instead: Option<&Picture>,
    radius: CornerRadius,
) {
    let texture = match (picture, instead) {
        (Some(Picture::Ready(texture)), _) => texture,
        (Some(Picture::Damaged), _) => {
            let center = Rect::from_center_size(place.center(), Vec2::splat(24.0));
            icons::paint(painter, center, Icon::Warning, theme::ink_3());
            return;
        }
        (_, Some(Picture::Ready(texture))) => texture,
        _ => return,
    };
    let size = texture.resolution_vec2();
    let scale = (place.size() / size).min_elem();
    let rect = Rect::from_center_size(place.center(), size * scale);
    // Round only where it reaches the corners of its place
    let fills = (rect.size() - place.size()).abs().max_elem() < 1.0;
    let radius = if fills { radius } else { CornerRadius::ZERO };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let shape = egui::epaint::RectShape::filled(rect, radius, Color32::WHITE);
    painter.add(shape.with_texture(texture.id(), uv));
}

/// An image (JPEG, PNG, WebP) in pixels, its longest side of `most` at most
fn decode(data: &[u8], most: u32) -> Option<ColorImage> {
    let reader = image::ImageReader::new(Cursor::new(data));
    let image = reader.with_guessed_format().ok()?.decode().ok()?;
    let image = match image.width().max(image.height()) > most {
        true => image.thumbnail(most, most),
        false => image,
    };
    let image = image.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

/// The file of an image, named by its time, or by its place in the panel without one
fn file(image: &Media, at: usize) -> Save {
    let extension = match image.mime.as_str() {
        "image/png" => "png",
        "image/webp" => "webp",
        _ => "jpg",
    };
    let name = match is_timed(image) {
        // The colons of a time aren't allowed in the name of a file
        true => format!("snapshot-{}.{extension}", clock(image.t).replace(':', "-")),
        false => format!("snapshot-{}.{extension}", at + 1),
    };
    Save {
        name,
        extension,
        bytes: image.data.clone(),
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_model::MediaKind;

    use super::*;

    fn image(t: f64, time: MediaTime) -> Media {
        Media {
            t,
            time,
            kind: MediaKind::Snapshot,
            mime: "image/jpeg".into(),
            width: None,
            height: None,
            latitude: None,
            longitude: None,
            data: Arc::from([1]),
        }
    }

    #[test]
    fn those_without_a_time_come_last_and_are_never_the_current_one() {
        use MediaTime::{Taken, Written};
        let media = [image(5.0, Written), image(10.0, Taken), image(20.0, Taken)];
        assert_eq!(order(&media), [1, 2, 0]);
        assert_eq!(current(&media, 7.0), None);
        assert_eq!(current(&media, 10.0), Some(1));
        assert_eq!(current(&media, 99.0), Some(2));
        assert_eq!(file(&media[1], 0).name, "snapshot-0-10.jpg");
        assert_eq!(file(&media[0], 2).name, "snapshot-3.jpg");
    }

    /// A flight of 100 s with an image at 10 s, one at 20 s and one whose time is unknown
    fn flight() -> Arc<FlightLog> {
        use dronerefly_model::{Channel, FlightData, Frames, LogMeta, Series};
        let frames = Frames {
            t: vec![0.0, 100.0],
            series: [(Channel::HeightAboveTakeoff, Series::F32(vec![0.0, 1.0]))].into(),
            ..Frames::default()
        };
        let mut data = FlightData::from_frames(LogMeta::default(), frames);
        data.push_media(vec![
            image(10.0, MediaTime::Taken),
            image(20.0, MediaTime::Taken),
            image(90.0, MediaTime::Written),
        ]);
        Arc::new(FlightLog::new(data))
    }

    /// The times a click at a point asks for, and the image it shows large
    fn click(at: egui::Pos2) -> (Vec<f64>, Option<usize>) {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &theme::Palettes::default(), theme::Choice::Dark);
        let mut view = SnapshotsView::new(&ctx);
        let (flight, mut calls) = (flight(), Vec::new());
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let moved = vec![egui::Event::PointerMoved(at)];
        for events in [vec![], moved, vec![button(true)], vec![button(false)]] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(300.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| view.ui(ui, &flight, 0.0, &mut calls));
            output.textures_delta.clear();
        }
        let times = calls.iter().filter_map(|call| call.params["t"].as_f64());
        (times.collect(), view.enlarged)
    }

    #[test]
    fn a_click_goes_to_the_time_of_an_image_and_its_button_shows_it_large() {
        let margin = f32::from(super::super::PANEL_MARGIN);
        let (_, width) = columns(300.0 - 2.0 * margin, 3);
        let first = pos2(margin + 20.0, margin + 40.0);
        assert_eq!(click(first), (vec![10.0], None));
        let second = first + vec2(width + GAP, 0.0);
        assert_eq!(click(second), (vec![20.0], None));
        let button = pos2(margin + width - 16.0, margin + 16.0);
        assert_eq!(click(button), (vec![], Some(0)));
        // Nowhere to go for the one whose time is unknown, under the others
        let last = first + vec2(0.0, width / SHAPE + CAPTION + GAP + 30.0);
        assert_eq!(click(last), (vec![], Some(2)));
    }

    #[test]
    fn the_arrows_go_from_an_image_to_the_next_and_stop_at_the_ends() {
        let ctx = egui::Context::default();
        let mut view = SnapshotsView::new(&ctx);
        let flight = flight();
        view.enlarge(&flight, 0);
        let mut seen = Vec::new();
        for by in [-1, 1, 1, 1, -1] {
            view.step(flight.media(), by);
            seen.push(view.enlarged);
        }
        assert_eq!(seen, [0, 1, 2, 2, 1].map(Some));
        // Nothing is left of it for another flight
        view.follow(&super::tests::flight());
        assert_eq!(view.enlarged, None);
    }

    #[test]
    fn the_image_by_the_pointer_is_that_taken_at_the_time() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &theme::Palettes::default(), theme::Choice::Dark);
        let mut view = SnapshotsView::new(&ctx);
        let flight = flight();
        // The one whose time is unknown is never it
        for t in [20.0, 90.0] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                view.preview(ui, &flight, t);
            });
            output.textures_delta.clear();
        }
        assert_eq!(view.small.keys().collect::<Vec<_>>(), [&1]);
    }

    #[test]
    fn the_columns_fill_the_width() {
        assert_eq!(columns(256.0, 4), (2, 124.0));
        assert_eq!(columns(255.0, 4), (1, 255.0));
        assert_eq!(columns(60.0, 4), (1, 60.0));
        // Larger where there is room, and no wider than the most
        assert_eq!(columns(1360.0, 40).0, 6);
        assert_eq!(columns(1360.0, 1), (1, WIDEST));
    }

    #[test]
    fn an_image_is_decoded_no_larger_than_asked() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(decode(&png, 100).unwrap().resolution(), [40, 20]);
        let small = decode(&png, 10).unwrap();
        assert_eq!(
            (small.resolution(), small.pixels()[0]),
            ([10, 5], Color32::RED)
        );
        assert!(decode(b"no image", 10).is_none());
    }
}
