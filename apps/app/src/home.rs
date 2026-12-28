//! Before a flight is open: what the app opens, and the log being opened in its place

use dronerefly_flight_views::internal::{
    icons::Icon,
    theme,
    widgets::{self, Kind},
};
use egui::{Align, Align2, Layout, Rect, Sense, Ui, Vec2};

use crate::app::ViewerApp;

/// The logs the app opens, as pilots know them: the maker or the app, and the extensions of its
/// files
const OPENS: [(&str, &str); 12] = [
    ("DJI", ".txt"),
    ("Litchi", ".csv"),
    ("Airdata", ".csv"),
    ("DroneDeploy", ".log"),
    ("Parrot", ".pud .json"),
    ("Autel", "autel_*"),
    ("ArduPilot", ".bin .log"),
    ("PX4", ".ulg"),
    ("Betaflight", ".bbl .bfl"),
    ("INAV", ".bbl .txt"),
    ("GUTMA", ".gutma .json"),
    ("DroneRefly", ".refly"),
];

/// The width of a column of the logs the app opens, and the room between two
const OPENS_COLUMN: f32 = 220.0;
const OPENS_GAP: f32 = 40.0;
/// The height of a row of them
const OPENS_ROW: f32 = 24.0;

/// Before a flight is open: the logo, the logs the app opens, and the button to choose one, then on
/// the web the example flights. Scrolled where the window is too short for them.
pub fn ui(app: &mut ViewerApp, ui: &mut Ui) {
    if first_loading(app, ui) {
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| welcome(app, ui));
}

/// The height of the logs the app opens, in `columns`
pub fn formats_height(columns: usize) -> f32 {
    OPENS.len().div_ceil(columns) as f32 * OPENS_ROW
}

/// The logs the app opens over the width of `rect`, in `columns` with `gap` between two
pub fn formats(painter: &egui::Painter, rect: Rect, columns: usize, gap: f32) {
    let rows = OPENS.len().div_ceil(columns);
    let width = (rect.width() + gap) / columns as f32 - gap;
    for (i, (maker, extensions)) in OPENS.into_iter().enumerate() {
        let (column, row) = (i / rows, i % rows);
        let place = Vec2::new(column as f32 * (width + gap), row as f32 * OPENS_ROW);
        let row = Rect::from_min_size(rect.min + place, Vec2::new(width, OPENS_ROW));
        painter.text(
            row.left_center(),
            Align2::LEFT_CENTER,
            maker,
            theme::body(13.5),
            theme::ink_2(),
        );
        painter.text(
            row.right_center(),
            Align2::RIGHT_CENTER,
            extensions,
            theme::mono(12.5),
            theme::ink_3(),
        );
    }
}

/// The makers and the apps whose logs the app opens, on one line
pub fn makers() -> String {
    OPENS.map(|(maker, _)| maker).join(", ")
}

/// Whether a file found in a folder may be a log, by its name: photos and videos beside the logs
/// aren't read. A file given by hand always is.
pub fn may_be_a_log(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let known = || OPENS.iter().flat_map(|(_, ends)| ends.split(' '));
    known().any(|end| match end.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => name.ends_with(end),
    })
}

/// The first log being opened, in the place of what the app opens; false when none is
pub fn first_loading(app: &mut ViewerApp, ui: &mut Ui) -> bool {
    if let Some(loading) = app.loading.clone() {
        let opacity = crate::loading::opacity(ui.ctx(), &loading);
        if opacity > 0.0 {
            if crate::loading::first_load(ui, &loading, opacity) {
                app.cancel_loading();
            }
            return true;
        }
    }
    false
}

/// The example flights, from the top of `rect`: the one clicked opens
#[cfg(target_arch = "wasm32")]
pub fn examples(app: &mut ViewerApp, ui: &mut Ui, rect: Rect) {
    if app.loading.is_some() {
        return;
    }
    let units = app.content.viewer.settings().units;
    let link = app.examples.ui(ui, rect, units).and_then(|example| {
        crate::platform::files::Link::beside(&format!("examples/{}.refly", example.id))
    });
    if let Some(link) = link {
        app.open_link(link);
    }
}

/// What [`ui`] shows, at the middle of the room there is, or as tall as it needs
fn welcome(app: &mut ViewerApp, ui: &mut Ui) {
    /// Over and under it all, where it is scrolled
    const MARGIN: f32 = 24.0;
    /// Between the button and the examples
    #[cfg(target_arch = "wasm32")]
    const EXAMPLES_GAP: f32 = 44.0;
    let room = ui.available_size();
    // Two columns where they fit, else one
    let columns = if room.x >= 2.0 * OPENS_COLUMN + OPENS_GAP + 64.0 {
        2
    } else {
        1
    };
    let grid = Vec2::new(
        columns as f32 * OPENS_COLUMN + (columns - 1) as f32 * OPENS_GAP,
        formats_height(columns),
    );
    let (logo, title, subtitle, button) = (64.0, 26.0, 20.0, theme::CONTROL_HEIGHT);
    let height = logo + 18.0 + title + 4.0 + subtitle + 28.0 + grid.y + 28.0 + button;
    /// The line that tells that nothing is saved
    #[cfg(target_arch = "wasm32")]
    const GONE: f32 = 20.0;
    /// The way to a server, under the button
    #[cfg(target_arch = "wasm32")]
    const SERVER_GAP: f32 = 8.0;
    #[cfg(target_arch = "wasm32")]
    const SERVER: f32 = theme::CONTROL_HEIGHT;
    #[cfg(target_arch = "wasm32")]
    let height =
        height + GONE + SERVER_GAP + SERVER + EXAMPLES_GAP + crate::examples::height(room.x);
    let size = Vec2::new(room.x, room.y.max(height + 2.0 * MARGIN));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().clone();
    let center_x = rect.center().x;
    let mut y = rect.center().y - height / 2.0;

    crate::logo::paint(
        &painter,
        Rect::from_min_size(egui::pos2(center_x - logo / 2.0, y), Vec2::splat(logo)),
        theme::ink(),
    );
    y += logo + 18.0;
    painter.text(
        egui::pos2(center_x, y + title / 2.0),
        Align2::CENTER_CENTER,
        "Open a flight log",
        theme::semibold(20.0),
        theme::ink(),
    );
    y += title + 4.0;
    painter.text(
        egui::pos2(center_x, y + subtitle / 2.0),
        Align2::CENTER_CENTER,
        "Drop a file anywhere, or choose one",
        theme::body(14.0),
        theme::ink_3(),
    );
    y += subtitle;
    #[cfg(target_arch = "wasm32")]
    {
        painter.text(
            egui::pos2(center_x, y + GONE / 2.0),
            Align2::CENTER_CENTER,
            "Nothing is saved: your flights are cleared when you close this page",
            theme::body(12.5),
            theme::ink_3(),
        );
        y += GONE;
    }
    y += 28.0;

    let left = center_x - grid.x / 2.0;
    let place = Rect::from_min_size(egui::pos2(left, y), grid);
    formats(&painter, place, columns, OPENS_GAP);
    y += grid.y + 28.0;

    let button = Rect::from_center_size(
        egui::pos2(center_x, y + button / 2.0),
        Vec2::new(160.0, button),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(button)
            .layout(Layout::top_down(Align::Center)),
    );
    child.add_enabled_ui(app.loading.is_none(), |ui| {
        if widgets::button(ui, Kind::Primary, Some(Icon::Open), "Choose a file").clicked() {
            app.pick();
        }
    });

    #[cfg(target_arch = "wasm32")]
    {
        let top = button.bottom() + SERVER_GAP;
        let server = Rect::from_center_size(
            egui::pos2(center_x, top + SERVER / 2.0),
            Vec2::new(220.0, SERVER),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(server)
                .layout(Layout::top_down(Align::Center)),
        );
        let label = "Connect to a server…";
        // A phone only plays
        if !app.libraries.on_a_phone()
            && widgets::button(&mut child, Kind::Quiet, Some(Icon::Cloud), label).clicked()
        {
            let connect = crate::library::ServerAction::Connect(None);
            app.library_actions(vec![connect.into()]);
        }
        examples(app, ui, rect.with_min_y(server.bottom() + EXAMPLES_GAP));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::may_be_a_log;

    #[test]
    fn logs_are_told_from_what_is_beside_them() {
        for name in ["DJIFlightRecord.txt", "LOG1.BIN", "autel_2024", "a.refly"] {
            assert!(may_be_a_log(name), "{name}");
        }
        for name in ["DJI_0001.MP4", "photo.jpg", "readme", "txt"] {
            assert!(!may_be_a_log(name), "{name}");
        }
    }
}
