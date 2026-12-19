//! The log being opened. Before a flight is open, in the place of the empty state: the mark with
//! its rotors turning, the file's name and the step the load is at. Once one is open, it stays as
//! it is until the next one is ready: a pill in the place of its title in the top bar, and a line
//! sliding along the top of the panels. Shown after a moment, so that a log that opens at once
//! shows nothing, and faded in.

use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Ui, Vec2};

use dronerefly_viewer::theme;
use dronerefly_viewer::ui::icons::{self, Icon};
use dronerefly_viewer::ui::widgets::{self, Kind};

use crate::app::Loading;

/// Seconds before a load shows, and to fade it in
const DELAY: f64 = 0.15;
const FADE: f64 = 0.2;

/// How much of `loading` to show, from 0 to 1: nothing in the first moment, then faded in.
/// Repaints until the load ends, for the animations.
pub fn opacity(ctx: &egui::Context, loading: &Loading) -> f32 {
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|data| {
        *data.get_temp_mut_or_insert_with(Id::unique(("loading_since", loading.id)), || now)
    });
    ctx.request_repaint();
    ((now - since - DELAY) / FADE).clamp(0.0, 1.0) as f32
}

/// What the load is, for people and for screen readers: the file and the step
fn told(loading: &Loading) -> String {
    match &loading.name {
        Some(name) => format!("{} · {}", shortened(name, 44), loading.step),
        None => loading.step.to_owned(),
    }
}

/// A name within `most` characters: its start and its end, which tells the file apart
fn shortened(name: &str, most: usize) -> String {
    let count = name.chars().count();
    if count <= most {
        return name.to_owned();
    }
    let end = most / 3;
    let start: String = name.chars().take(most - end - 1).collect();
    let tail: String = name.chars().skip(count - end).collect();
    format!("{start}…{tail}")
}

/// The load in the place of the empty state: true when it is cancelled
pub fn first_load(ui: &mut Ui, loading: &Loading, opacity: f32) -> bool {
    const MARK: f32 = 72.0;
    let rect = ui.available_rect_before_wrap();
    let painter = ui.painter().clone();
    let time = ui.input(|i| i.time);
    let faded = |color: Color32| color.gamma_multiply(opacity);
    let center = rect.center();
    let mark = Rect::from_center_size(center - Vec2::new(0.0, 84.0), Vec2::splat(MARK));
    crate::logo::paint_turning(&painter, mark, faded(theme::ink()), time);
    let title = loading
        .name
        .as_deref()
        .map_or_else(|| "Opening a flight log".to_owned(), |n| shortened(n, 60));
    painter.text(
        center - Vec2::new(0.0, 20.0),
        Align2::CENTER_CENTER,
        title,
        theme::semibold(20.0),
        faded(theme::ink()),
    );
    painter.text(
        center + Vec2::new(0.0, 8.0),
        Align2::CENTER_CENTER,
        loading.step,
        theme::body(14.0),
        faded(theme::ink_3()),
    );
    // Told to screen readers as a load going on
    let response = ui.interact(mark, Id::unique("first_load"), Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, told(loading))
    });

    let button = Rect::from_center_size(
        center + Vec2::new(0.0, 52.0),
        Vec2::new(160.0, theme::CONTROL_HEIGHT),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(button)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    child.set_opacity(opacity);
    widgets::button(&mut child, Kind::Quiet, None, "Cancel").clicked()
}

/// The load in the top bar, in a right-to-left layout, within the room left there: three dots,
/// the file and the step, cut short at the end where they don't fit, and a button to cancel it.
/// True when it is cancelled.
pub fn pill(ui: &mut Ui, loading: &Loading, opacity: f32) -> bool {
    const PAD: f32 = 8.0;
    const DOTS: Vec2 = Vec2::new(18.0, 6.0);
    const CLOSE: f32 = 18.0;
    const ROOM: f32 = PAD + DOTS.x + 8.0 + 6.0 + CLOSE + 4.0;
    let text = told(loading);
    // The name, then the step dimmer, one line cut at its end
    let mut job = egui::text::LayoutJob::default();
    let format =
        |color: Color32| egui::TextFormat::simple(theme::body(12.5), color.gamma_multiply(opacity));
    match &loading.name {
        Some(name) => {
            job.append(name, 0.0, format(theme::ink_2()));
            job.append(&format!(" · {}", loading.step), 0.0, format(theme::ink_3()));
        }
        None => job.append(loading.step, 0.0, format(theme::ink_2())),
    }
    job.wrap.max_width = (ui.available_width() - ROOM).max(40.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = Vec2::new(ROOM + galley.size().x, widgets::COMPACT_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &text));
    let painter = ui.painter();
    let faded = |color: Color32| color.gamma_multiply(opacity);
    painter.rect_filled(
        rect,
        CornerRadius::same(theme::CONTROL_RADIUS),
        faded(theme::wash()),
    );
    let dots = Rect::from_min_size(
        egui::pos2(rect.left() + PAD, rect.center().y - DOTS.y / 2.0),
        DOTS,
    );
    paint_dots(painter, dots, faded(theme::ink_2()), ui.input(|i| i.time));
    let top = rect.center().y - galley.size().y / 2.0;
    painter.galley(
        egui::pos2(dots.right() + 8.0, top),
        galley,
        faded(theme::ink_2()),
    );
    response.on_hover_text(&text);
    let close = Rect::from_center_size(
        egui::pos2(rect.right() - 4.0 - CLOSE / 2.0, rect.center().y),
        Vec2::splat(CLOSE),
    );
    let cancel = ui
        .interact(
            close,
            Id::unique(("loading_cancel", loading.id)),
            Sense::click(),
        )
        .on_hover_text("Cancel");
    if cancel.hovered() {
        ui.painter()
            .rect_filled(close, CornerRadius::same(4), theme::wash_hover());
    }
    icons::paint(
        ui.painter(),
        close.shrink(3.0),
        Icon::Close,
        faded(theme::ink_3()),
    );
    cancel.clicked()
}

/// A line sliding along the top edge of `rect`, over what is drawn there
pub fn top_line(ctx: &egui::Context, rect: Rect, opacity: f32) {
    const HEIGHT: f32 = 2.0;
    const SECONDS: f64 = 1.4;
    let painter = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("loading_line"),
        ))
        .with_clip_rect(rect);
    let time = ctx.input(|i| i.time);
    // Eased across and back in from the left, a quarter of the width long
    let phase = ((time / SECONDS).fract()) as f32;
    let eased = phase * phase * (3.0 - 2.0 * phase);
    let length = rect.width() * 0.25;
    let left = rect.left() - length + (rect.width() + length) * eased;
    let line = Rect::from_min_size(egui::pos2(left, rect.top()), Vec2::new(length, HEIGHT));
    painter.rect_filled(line, 1.0, theme::accent().gamma_multiply(opacity));
}

/// Three dots that light up one after the other, in `rect`
fn paint_dots(painter: &egui::Painter, rect: Rect, color: Color32, time: f64) {
    let radius = (rect.height() / 2.0).min(rect.width() / 7.0);
    let step = (rect.width() - 2.0 * radius) / 2.0;
    for i in 0..3 {
        // A wave across them, once a second
        let wave = (time * std::f64::consts::TAU - f64::from(i) * 1.2).sin() as f32;
        let light = 0.3 + 0.7 * (0.5 + 0.5 * wave);
        let center = egui::pos2(rect.left() + radius + step * i as f32, rect.center().y);
        painter.circle_filled(center, radius, color.gamma_multiply(light));
    }
}
