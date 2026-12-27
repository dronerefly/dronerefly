//! The settings window: a page per subject, chosen in a sidebar. General: the theme, the units,
//! the serial numbers hidden and the workspaces. Map: the world far out on the globe or flat, the
//! shadows of the buildings, the hints over it and the Mapbox token, whose imagery, map and buildings it shows in place of the
//! viewer's own. DJI API key: what opens the encrypted logs, on the desktop only. Libraries: where those of the flights are, on the desktop only.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use serde::{Deserialize, Serialize};

use crate::dialogs;
use crate::platform::key::{self, Stored};
use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme,
    widgets::{self, Kind},
};
use dronerefly_flight_views::{MapSources, Projection, StickMode, Theme, TileServer, Units};

/// Where the key stands
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyState {
    Loading,
    Missing,
    Set(Stored),
    Failed(String),
}

/// A page of the window
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    General,
    Map,
    Key,
    #[cfg(not(target_arch = "wasm32"))]
    Libraries,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Map => "Map",
            Page::Key => "DJI API key",
            #[cfg(not(target_arch = "wasm32"))]
            Page::Libraries => "Libraries",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::General => Icon::Settings,
            Page::Map => Icon::Map,
            Page::Key => Icon::Key,
            #[cfg(not(target_arch = "wasm32"))]
            Page::Libraries => Icon::Disk,
        }
    }
}

/// The pages, in the sidebar
#[cfg(not(target_arch = "wasm32"))]
const SIDEBAR: &[Page] = &[Page::General, Page::Map, Page::Libraries, Page::Key];
#[cfg(target_arch = "wasm32")]
const SIDEBAR: &[Page] = if key::OWN {
    &[Page::General, Page::Map, Page::Key]
} else {
    &[Page::General, Page::Map]
};

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    /// How far the user moved the window from the middle of the app's
    pub moved: Vec2,
    pub page: Page,
    /// The key being typed
    pub draft: String,
    /// Whether DJI is asked about the key typed, before it is kept
    pub key_checking: bool,
    /// Why the key typed wasn't kept
    pub key_problem: Option<String>,
    /// The Mapbox token, kept between launches: the map is Mapbox's with it, the viewer's own
    /// without
    pub mapbox: Option<String>,
    /// What it is used for
    pub layers: Layers,
    /// The token being typed
    pub token_draft: String,
    /// Whether a tile is being fetched with the token typed, before it is kept
    pub checking: bool,
    /// Why the token typed wasn't kept
    pub problem: Option<String>,
}

/// What of the map is Mapbox's with a token, the viewer's own else. The trees are only Mapbox's:
/// they show or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layers {
    pub satellite: bool,
    /// The map and the buildings
    pub map: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            satellite: true,
            map: true,
        }
    }
}

impl Settings {
    /// Where the map's tiles come from: Mapbox with a token, for what was chosen, the viewer's
    /// own else
    pub fn map_sources(&self) -> MapSources {
        self.mapbox
            .as_deref()
            .map_or_else(MapSources::default, |token| {
                mapbox_sources(token, self.layers)
            })
    }
}

/// Mapbox's imagery, and its vector tiles for the map, the buildings and the trees, or for the
/// trees alone; the viewer's own elevation, sharper
pub fn mapbox_sources(token: &str, layers: Layers) -> MapSources {
    let mut sources = MapSources::default();
    if layers.satellite {
        sources.imagery = Some(TileServer::mapbox_satellite(token));
    }
    if layers.map {
        sources.vector = Some(TileServer::mapbox_streets(token));
    } else {
        sources.trees = Some(TileServer::mapbox_trees(token));
    }
    sources
}

/// A token as typed: one word
fn clean_token(typed: &str) -> Option<String> {
    let token = typed.trim();
    (!token.is_empty() && !token.contains(char::is_whitespace)).then(|| token.to_owned())
}

/// Whether Mapbox gives its tiles with a token: the one of the whole world, an image. The error
/// says why not.
pub async fn check(token: &str) -> Result<(), String> {
    let server = TileServer::mapbox_satellite(token);
    let url = server
        .url
        .replace("{z}", "0")
        .replace("{x}", "0")
        .replace("{y}", "0");
    let response = ehttp::fetch_async(ehttp::Request::get(url))
        .await
        .map_err(|error| format!("Mapbox can't be reached: {error}."))?;
    match response.status {
        401 | 403 => Err("Invalid token".to_owned()),
        _ if !response.ok => Err(format!(
            "Mapbox answered {} {}.",
            response.status, response.status_text
        )),
        _ if !response
            .content_type()
            .is_some_and(|t| t.starts_with("image/")) =>
        {
            Err("Mapbox didn't answer with an image.".to_owned())
        }
        _ => Ok(()),
    }
}

/// What the user asked for
pub enum Action {
    Save(String),
    Remove,
    /// The app's workspaces as at the first launch
    ResetWorkspaces,
    /// A Mapbox token typed: kept, and its imagery shown, once a tile came with it
    CheckToken(String),
    /// Back to the viewer's own imagery
    RemoveToken,
    /// What the Mapbox token is used for changed
    ChooseLayers,
    /// What the page of the libraries asks of them
    #[cfg(not(target_arch = "wasm32"))]
    Libraries(Vec<crate::library::Action>),
}

const DEVELOPER: &str = "https://developer.dji.com/user";
const SIZE: Vec2 = Vec2::new(760.0, 520.0);
const SIDEBAR_WIDTH: f32 = 196.0;

/// What the window changes besides itself
pub struct Values<'a> {
    pub key: &'a KeyState,
    pub units: &'a mut Units,
    pub theme: &'a mut Theme,
    /// How the map draws the world far out
    pub projection: &'a mut Projection,
    /// The windows on the buildings of the map
    pub windows: &'a mut bool,
    /// The shadows the buildings cast on the map
    pub shadows: &'a mut bool,
    /// The trees on the map, with a Mapbox token
    pub trees: &'a mut bool,
    /// The parts over the map named on hover
    pub hints: &'a mut bool,
    /// The serial numbers shown only by their ends, and left out of the exports
    pub hide_serials: &'a mut bool,
    /// The images of the log in the flight files exported
    pub export_images: &'a mut bool,
    /// Which axes each stick of the remote moves
    pub stick_mode: &'a mut StickMode,
    pub busy: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub libraries: &'a mut crate::library::Libraries,
}

pub fn ui(settings: &mut Settings, values: Values<'_>, ctx: &egui::Context) -> Option<Action> {
    if !settings.open {
        return None;
    }
    let mut action = None;
    let id = egui::Id::unique("settings");
    // Whole in the app's window, also once that one is smaller
    let room = ((ctx.content_rect().size() - SIZE) / 2.0).max(Vec2::ZERO);
    settings.moved = settings.moved.clamp(-room, room);
    let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_CENTER, settings.moved);
    let response = egui::Modal::new(id)
        .area(area)
        .frame(widgets::dialog_frame().inner_margin(Margin::ZERO))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(SIZE, Sense::hover());
            // Its top moves it, as a title bar, where no control is
            let top = rect.with_max_y(rect.top() + dialogs::HEADER_HEIGHT);
            settings.moved += dialogs::drag(ui, top, id);
            let (side, page) = rect.split_left_right_at_x(rect.left() + SIDEBAR_WIDTH);
            sidebar(ui, side, &mut settings.page);
            let mut page_ui = ui.new_child(UiBuilder::new().max_rect(page));
            let bar = page.with_max_y(top.bottom());
            if dialogs::header(&mut page_ui, bar, settings.page.title()) {
                ui.close();
            }
            let body =
                Rect::from_min_max(page.min + Vec2::new(0.0, dialogs::HEADER_HEIGHT), page.max);
            let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body));
            egui::ScrollArea::vertical()
                .id_salt(("settings page", settings.page))
                .auto_shrink(false)
                .show(&mut body_ui, |ui| {
                    // Each page's parts are its own: by their place alone, a switch would take the
                    // state of the one there on the page before, and slide from it
                    ui.push_id(settings.page, |ui| {
                        Frame::new()
                            .inner_margin(Margin::same(dialogs::MARGIN as i8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let chosen = match settings.page {
                                    Page::General => general(
                                        ui,
                                        values.units,
                                        values.theme,
                                        values.stick_mode,
                                        values.hide_serials,
                                        values.export_images,
                                    ),
                                    Page::Map => map(
                                        ui,
                                        settings,
                                        values.projection,
                                        values.windows,
                                        values.shadows,
                                        values.trees,
                                        values.hints,
                                    ),
                                    Page::Key => key_page(ui, settings, values.key, values.busy),
                                    #[cfg(not(target_arch = "wasm32"))]
                                    Page::Libraries => {
                                        let asked =
                                            crate::library::settings::ui(values.libraries, ui);
                                        (!asked.is_empty()).then_some(Action::Libraries(asked))
                                    }
                                };
                                if chosen.is_some() {
                                    action = chosen;
                                }
                            });
                    });
                });
        });
    if response.should_close() {
        settings.open = false;
    }
    action
}

/// The window's name and its pages, the open one lit
fn sidebar(ui: &mut Ui, rect: Rect, page: &mut Page) {
    let radius = theme::PANEL_RADIUS;
    ui.painter().rect_filled(
        rect,
        CornerRadius {
            nw: radius,
            sw: radius,
            ne: 0,
            se: 0,
        },
        theme::chrome(),
    );
    ui.painter().vline(
        rect.right(),
        rect.y_range(),
        Stroke::new(1.0, theme::line()),
    );
    // The window's name, on the line of the page's: painted, the window moves by it too
    let bar = rect.with_max_y(rect.top() + dialogs::HEADER_HEIGHT);
    ui.painter().text(
        bar.left_center() + Vec2::new(18.0, 0.0),
        egui::Align2::LEFT_CENTER,
        "Settings",
        theme::medium(13.0),
        theme::ink_3(),
    );
    let rows = rect.with_min_y(bar.bottom()).shrink2(Vec2::new(10.0, 0.0));
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rows)
            .layout(Layout::top_down(Align::Min)),
    );
    ui.spacing_mut().item_spacing.y = 2.0;
    for &item in SIDEBAR {
        if sidebar_row(&mut ui, item, *page == item).clicked() {
            *page = item;
        }
    }
}

fn sidebar_row(ui: &mut Ui, page: Page, selected: bool) -> egui::Response {
    let size = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
    let (row, response) = ui.allocate_exact_size(size, Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, page.title()));
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    if selected {
        painter.rect_filled(row, radius, theme::wash_selected());
    } else if response.hovered() {
        painter.rect_filled(row, radius, theme::wash_hover());
    }
    let ink = if selected || response.hovered() {
        theme::ink()
    } else {
        theme::ink_2()
    };
    let icon = Rect::from_center_size(
        egui::pos2(row.left() + 8.0 + 7.0, row.center().y),
        Vec2::splat(14.0),
    );
    icons::paint(painter, icon, page.icon(), ink);
    let galley = painter.layout_no_wrap(page.title().to_owned(), theme::body(13.0), ink);
    painter.galley(
        egui::pos2(icon.right() + 10.0, row.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn general(
    ui: &mut Ui,
    units: &mut Units,
    choice: &mut Theme,
    stick_mode: &mut StickMode,
    hide_serials: &mut bool,
    export_images: &mut bool,
) -> Option<Action> {
    let mut action = None;
    group(ui, "Appearance", |ui| {
        row(ui, "Theme", "Light or dark, or as the system is.", |ui| {
            let labels = Theme::ALL.map(Theme::label);
            let selected = Theme::ALL.iter().position(|c| c == choice).unwrap_or(0);
            if let Some(index) = widgets::segmented(ui, &labels, selected) {
                *choice = Theme::ALL[index];
            }
        });
        gap(ui);
        row(
            ui,
            "Units",
            "Of the heights, distances and speeds, in the charts and the readouts.",
            |ui| {
                let labels = Units::ALL.map(Units::label);
                let selected = Units::ALL.iter().position(|u| u == units).unwrap_or(0);
                if let Some(index) = widgets::dropdown(ui, "settings units", &labels, selected) {
                    *units = Units::ALL[index];
                }
            },
        );
        gap(ui);
        row(
            ui,
            "Stick mode",
            "Which axes each stick of the remote moves, in the sticks shown. Mode 2: throttle and yaw on the left.",
            |ui| {
                let labels = StickMode::ALL.map(StickMode::label);
                let selected = StickMode::ALL
                    .iter()
                    .position(|m| m == stick_mode)
                    .unwrap_or(1);
                if let Some(index) = widgets::dropdown(ui, "settings sticks", &labels, selected) {
                    *stick_mode = StickMode::ALL[index];
                }
            },
        );
    });
    group(ui, "Privacy", |ui| {
        row(
            ui,
            "Hide serial numbers",
            "Of the aircraft, its camera, remote and batteries, shown by their ends only and left out of the exports: for screenshots and files you share.",
            |ui| {
                if widgets::switch(ui, *hide_serials, "Hide serial numbers", 18.0) {
                    *hide_serials = !*hide_serials;
                }
            },
        );
        gap(ui);
        row(
            ui,
            "Images in exports",
            "Those some DJI logs hold, which may show people: in the .refly files you export. Off, the files are smaller too.",
            |ui| {
                if widgets::switch(ui, *export_images, "Images in exports", 18.0) {
                    *export_images = !*export_images;
                }
            },
        );
    });
    group(ui, "Workspaces", |ui| {
        row(
            ui,
            "Default workspaces",
            "The app's workspaces as at the first launch. Those you created are kept.",
            |ui| {
                if widgets::button(ui, Kind::Secondary, None, "Restore").clicked() {
                    action = Some(Action::ResetWorkspaces);
                }
            },
        );
    });
    action
}

/// The world far out, the windows, the shadows, the hints, and the Mapbox token: with it, the map is Mapbox's; without,
/// the viewer's own. A token typed is kept once a tile came with it; once kept, only its removal
/// shows the field again.
fn map(
    ui: &mut Ui,
    settings: &mut Settings,
    projection: &mut Projection,
    windows: &mut bool,
    shadows: &mut bool,
    trees: &mut bool,
    hints: &mut bool,
) -> Option<Action> {
    let mut action = None;
    group(ui, "World", |ui| {
        row(
            ui,
            "Projection",
            "How the world is drawn far out: on the globe, or flat.",
            |ui| {
                let labels = Projection::ALL.map(Projection::label);
                let selected = Projection::ALL
                    .iter()
                    .position(|p| p == projection)
                    .unwrap_or(0);
                if let Some(index) = widgets::segmented(ui, &labels, selected) {
                    *projection = Projection::ALL[index];
                }
            },
        );
    });
    group(ui, "Buildings", |ui| {
        row(
            ui,
            "Windows",
            "Drawn on the walls of the buildings in 3D, some of them lit at night.",
            |ui| {
                if widgets::switch(ui, *windows, "Windows", 18.0) {
                    *windows = !*windows;
                }
            },
        );
        gap(ui);
        row(
            ui,
            "Shadows",
            "Cast by the buildings on the ground and on each other, in 3D. Turn them off if the map is slow.",
            |ui| {
                if widgets::switch(ui, *shadows, "Shadows", 18.0) {
                    *shadows = !*shadows;
                }
            },
        );
    });
    group(ui, "Overlays", |ui| {
        row(
            ui,
            "Hints on hover",
            "Name each part over the map, with its values, as the pointer goes over it.",
            |ui| {
                if widgets::switch(ui, *hints, "Hints on hover", 18.0) {
                    *hints = !*hints;
                }
            },
        );
    });
    group(ui, "Mapbox", |ui| {
        ui.label(
            egui::RichText::new(
                "Use your own Mapbox access token for better imagery and buildings, and for trees.",
            )
            .color(theme::ink_2()),
        );
        ui.add_space(12.0);
        if settings.mapbox.is_some() {
            if set_line(ui, "Mapbox token set", Some("Remove")) {
                action = Some(Action::RemoveToken);
            }
            line(ui);
            let before = settings.layers;
            let layers = &mut settings.layers;
            row(ui, "Satellite", "The imagery from Mapbox.", |ui| {
                if widgets::switch(ui, layers.satellite, "Satellite", 18.0) {
                    layers.satellite = !layers.satellite;
                }
            });
            gap(ui);
            row(
                ui,
                "Map and buildings",
                "The map and the buildings in 3D from Mapbox.",
                |ui| {
                    if widgets::switch(ui, layers.map, "Map and buildings", 18.0) {
                        layers.map = !layers.map;
                    }
                },
            );
            if settings.layers != before {
                action = Some(Action::ChooseLayers);
            }
            gap(ui);
            row(
                ui,
                "Trees",
                "In 3D, in the streets and the woods, only from Mapbox. Turn them off if the map is slow.",
                |ui| {
                    if widgets::switch(ui, *trees, "Trees", 18.0) {
                        *trees = !*trees;
                    }
                },
            );
            return;
        }
        let label = if settings.checking {
            "Checking…"
        } else {
            "Save"
        };
        let typed = clean_token(&settings.token_draft);
        let ready = typed.is_some() && !settings.checking;
        let (changed, save) = entry(ui, &mut settings.token_draft, false, "pk.…", label, ready);
        if changed {
            settings.problem = None;
        }
        if save {
            action = typed.map(Action::CheckToken);
        }
        if let Some(problem) = &settings.problem {
            below(ui, problem, theme::error());
        }
    });
    action
}

fn key_page(ui: &mut Ui, settings: &mut Settings, key: &KeyState, busy: bool) -> Option<Action> {
    let mut action = None;
    card(ui, |ui| {
        let text = |text: &str| egui::RichText::new(text).color(theme::ink_2());
        ui.label(text(
            "Flight logs from recent DJI apps are encrypted and need a DJI App Key to open.",
        ));
        ui.add_space(8.0);
        ui.label(text(
            "To get one for free, create an app of type Open API on DJI Developer, then copy \
             its App Key.",
        ));
        ui.add_space(8.0);
        let open = Some(Icon::External);
        if widgets::button(ui, Kind::Secondary, open, "Open DJI Developer").clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(DEVELOPER));
        }
        line(ui);
        if let KeyState::Set(stored) = key {
            // Only a key the viewer kept is the viewer's to remove
            let removable = matches!(stored, Stored::Keychain);
            if set_line(ui, "App Key set", removable.then_some("Remove")) {
                action = Some(Action::Remove);
            }
            return;
        }
        let label = if settings.key_checking {
            "Checking…"
        } else {
            "Save"
        };
        let typed = key::clean(&settings.draft);
        let ready = typed.is_some() && !busy && !settings.key_checking;
        let (changed, save) = entry(ui, &mut settings.draft, true, "App Key", label, ready);
        if changed {
            settings.key_problem = None;
        }
        if save {
            action = typed.map(Action::Save);
        }
        match (&settings.key_problem, key) {
            (Some(problem), _) => below(ui, problem, theme::error()),
            (None, KeyState::Loading) => below(ui, "Reading the key…", theme::ink_3()),
            (None, KeyState::Failed(error)) => below(
                ui,
                &format!(
                    "The key could not be read: {}.",
                    error.trim_end_matches('.')
                ),
                theme::error(),
            ),
            (None, _) => {}
        }
    });
    action
}

/// Settings that belong together: their name over a card holding them
pub fn group(ui: &mut Ui, name: &str, add_contents: impl FnOnce(&mut Ui)) {
    widgets::section_label(ui, name);
    ui.add_space(8.0);
    card(ui, add_contents);
}

/// Between the sides of a card and what it holds
const CARD_PAD: i8 = 16;

/// What a [`group`] holds, with a line around it
pub fn card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
        .inner_margin(Margin::symmetric(CARD_PAD, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(24.0);
}

/// The room between the rows of a card
pub fn gap(ui: &mut Ui) {
    ui.add_space(14.0);
}

/// A line across a card from side to side, between what it holds and its settings
pub fn line(ui: &mut Ui) {
    gap(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range().expand(f32::from(CARD_PAD)),
        rect.center().y,
        Stroke::new(1.0, theme::line()),
    );
    gap(ui);
}

/// A setting on a line: its name and what it does on the left, its control on the right
pub fn row(ui: &mut Ui, name: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    let detail = egui::RichText::new(detail).color(theme::ink_3());
    row_with(ui, name, detail, control);
}

/// A [`row`] whose detail says that something failed
#[cfg(not(target_arch = "wasm32"))]
pub fn failed_row(ui: &mut Ui, name: &str, error: &str, control: impl FnOnce(&mut Ui)) {
    let error = egui::RichText::new(error).color(theme::error());
    row_with(ui, name, error, control);
}

fn row_with(ui: &mut Ui, name: &str, detail: egui::RichText, control: impl FnOnce(&mut Ui)) {
    const CONTROL_ROOM: f32 = 170.0;
    let width = ui.available_width();
    let top = ui.cursor().min;
    let text = ui
        .scope_builder(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    top,
                    Vec2::new(width - CONTROL_ROOM - 16.0, f32::INFINITY),
                ))
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(
                    egui::RichText::new(name)
                        .font(theme::medium(13.0))
                        .color(theme::ink()),
                );
                ui.label(detail.font(theme::body(12.0)));
            },
        )
        .response
        .rect;
    let height = text.height().max(theme::CONTROL_HEIGHT);
    let line = Rect::from_min_size(top, Vec2::new(width, height));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(line)
            .layout(Layout::right_to_left(Align::Center)),
        control,
    );
    ui.advance_cursor_after_rect(line);
}

/// The host of a URL, the credit of a server given none
// Only the environment gives one a URL alone, and the web has none
#[cfg(any(test, not(target_arch = "wasm32")))]
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest).to_owned()
}

/// A field and, on its line, the button that saves it: whether it changed, and whether to save
/// what it holds, by the button or by Enter
fn entry(
    ui: &mut Ui,
    text: &mut String,
    password: bool,
    hint: &str,
    label: &str,
    ready: bool,
) -> (bool, bool) {
    let size = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        let clicked = ui
            .add_enabled_ui(ready, |ui| widgets::button(ui, Kind::Primary, None, label))
            .inner
            .clicked();
        let input = ui.add(
            egui::TextEdit::singleline(text)
                .password(password)
                .hint_text(hint)
                .font(theme::mono(13.0))
                .margin(Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
        let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        (input.changed(), ready && (clicked || entered))
    })
    .inner
}

/// A line under a field: why its value wasn't kept, or what is under way
fn below(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(text)
            .font(theme::body(12.0))
            .color(color),
    );
}

/// A secret kept, said in green after a tick, with the button that removes it on the right:
/// whether it was clicked
fn set_line(ui: &mut Ui, text: &str, remove: Option<&str>) -> bool {
    let size = Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        icons::paint(ui.painter(), rect, Icon::Check, theme::success());
        ui.label(
            egui::RichText::new(text)
                .font(theme::body(12.0))
                .color(theme::success()),
        );
        remove.is_some_and(|label| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::button(ui, Kind::Secondary, None, label).clicked()
            })
            .inner
        })
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_flight_views::Palettes;

    #[test]
    fn the_window_is_moved_by_its_top_and_stays_in_the_app() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut settings = Settings {
            open: true,
            ..Settings::default()
        };
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    SIZE + Vec2::splat(200.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let values = Values {
                    key: &KeyState::Missing,
                    units: &mut Units::default(),
                    theme: &mut Theme::Dark,
                    projection: &mut Projection::default(),
                    windows: &mut true,
                    shadows: &mut true,
                    trees: &mut true,
                    hints: &mut true,
                    hide_serials: &mut false,
                    export_images: &mut true,
                    stick_mode: &mut StickMode::default(),
                    busy: false,
                    #[cfg(not(target_arch = "wasm32"))]
                    libraries: &mut crate::library::Libraries::closed(ui.ctx(), Default::default()),
                };
                super::ui(&mut settings, values, ui.ctx());
            });
            output.textures_delta.clear();
            (settings.moved, settings.open)
        };
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // In the header, right of the page's title
        let from = egui::pos2(600.0, 120.0);
        for events in [vec![], vec![], vec![egui::Event::PointerMoved(from)]] {
            frame(events);
        }
        frame(vec![button(from, true)]);
        let to = from + Vec2::new(-30.0, 40.0);
        assert_eq!(
            frame(vec![egui::Event::PointerMoved(to)]).0,
            Vec2::new(-30.0, 40.0)
        );
        frame(vec![egui::Event::PointerMoved(from + Vec2::splat(900.0))]);
        assert_eq!(frame(vec![]).0, Vec2::splat(100.0));
        frame(vec![button(from + Vec2::splat(900.0), false)]);
        assert_eq!(frame(vec![]), (Vec2::splat(100.0), true));
    }

    #[test]
    fn a_switch_takes_nothing_from_another_page() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut settings = Settings {
            open: true,
            ..Settings::default()
        };
        let mut switches = |page: Page| {
            settings.page = page;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SIZE * 2.0)),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let values = Values {
                        key: &KeyState::Missing,
                        units: &mut Units::default(),
                        theme: &mut Theme::Dark,
                        projection: &mut Projection::default(),
                        windows: &mut true,
                        shadows: &mut true,
                        trees: &mut true,
                        hints: &mut true,
                        hide_serials: &mut false,
                        export_images: &mut true,
                        stick_mode: &mut StickMode::default(),
                        busy: false,
                        #[cfg(not(target_arch = "wasm32"))]
                        libraries: &mut crate::library::Libraries::closed(
                            ui.ctx(),
                            Default::default(),
                        ),
                    };
                    super::ui(&mut settings, values, ui.ctx());
                });
                output.textures_delta.clear();
            }
            ctx.viewport(|viewport| {
                (viewport.prev_pass.widgets.layers())
                    .flat_map(|(_, widgets)| widgets)
                    .filter(|widget| (widget.rect.size() - Vec2::new(32.4, 18.0)).length() < 0.5)
                    .map(|widget| widget.id)
                    .collect::<Vec<_>>()
            })
        };
        let (general, map) = (switches(Page::General), switches(Page::Map));
        assert!(!general.is_empty() && !map.is_empty());
        assert!(general.iter().all(|id| !map.contains(id)));
    }

    #[test]
    fn a_server_is_credited_to_its_host() {
        assert_eq!(
            host_of("https://tiles.example.org/{z}/{x}/{y}.jpg"),
            "tiles.example.org"
        );
    }

    #[test]
    fn a_token_is_one_word_and_shows_mapbox() {
        assert_eq!(clean_token("  pk.abc  "), Some("pk.abc".to_owned()));
        assert_eq!(clean_token("pk.a bc"), None);
        assert_eq!(clean_token(" "), None);
        let mut settings = Settings::default();
        assert_eq!(settings.map_sources(), MapSources::default());
        settings.mapbox = Some("pk.abc".to_owned());
        let mapbox = settings.map_sources();
        assert_eq!(mapbox.vector, Some(TileServer::mapbox_streets("pk.abc")));
        assert_eq!(mapbox.elevation, MapSources::default().elevation);
        assert_eq!(mapbox.imagery, Some(TileServer::mapbox_satellite("pk.abc")));
        // The trees come with its map
        assert_eq!(mapbox.trees, None);
        // The trees alone: the rest is the viewer's own
        settings.layers = Layers {
            satellite: false,
            map: false,
        };
        let trees = settings.map_sources();
        assert_eq!(trees.trees, Some(TileServer::mapbox_trees("pk.abc")));
        let own = MapSources::default();
        assert_eq!((trees.imagery, trees.vector), (own.imagery, own.vector));
    }
}
