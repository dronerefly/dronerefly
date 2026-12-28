//! The app on a phone: a player of one flight. The tabs are those of a wider window, one of their
//! panels at a time over a timeline for a thumb, and a menu of two choices. The panels are copies:
//! what is changed in them here leaves the wider window's as they are, which alone arranges them,
//! has the settings and exports. On the page of a server, the flights of its libraries come first, in
//! a list.

use std::collections::HashMap;

use dronerefly_flight_views::internal::{
    icons::{self, Icon},
    theme, widgets,
};
use dronerefly_flight_views::{MapOverlays, Pane, Units, View, ViewId, Viewer};
use dronerefly_model::Flight;
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, Response, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};
use egui_tiles::{Tile, TileId, Tiles, Tree};

use crate::app::ViewerApp;
use crate::content::Content;
use crate::library::ServerAction;
use crate::workspaces::tab_icons;
use crate::workspaces::{TabId, WorkspaceId, Workspaces};

/// Under this width, or this height for a phone on its side, the panels don't fit side by side
const WIDTH: f32 = 600.0;
const HEIGHT: f32 = 450.0;
/// What a finger touches in a menu is as high, and as wide in the bar
const TOUCH: f32 = 44.0;
/// The bar at the top, and the names of the panels under it: lower, as the flight needs the room
const BAR: f32 = 38.0;
const NAMES: f32 = 38.0;
/// Around the text of what is touched
const PAD: f32 = 12.0;
/// The app's mark in the bar
const MARK: f32 = 24.0;
/// Between the menu and the edges of the screen
const EDGE: f32 = 6.0;

pub fn fits(ctx: &egui::Context) -> bool {
    let size = ctx.content_rect().size();
    size.x < WIDTH || size.y < HEIGHT
}

/// On its side: what goes on two lines goes on one
fn on_its_side(ctx: &egui::Context) -> bool {
    let size = ctx.content_rect().size();
    size.x > size.y
}

/// What a phone shows of the tabs
#[derive(Default)]
pub struct Phone {
    /// The panel each tab shows, by its view in the tab, where it was chosen
    open: HashMap<(WorkspaceId, TabId), ViewId>,
    /// The copies of the views of the open tab and of those opened before, by the view in the tab
    copies: Vec<(ViewId, View)>,
}

impl Phone {
    /// The panels of the open tab that the flight has data for, as they are read in it, and which
    /// one shows
    fn panels(&self, content: &mut Content) -> (Vec<(ViewId, String)>, Option<ViewId>) {
        let workspace = content.workspaces.current();
        let key = (workspace.id(), workspace.tab().id());
        let tree = &workspace.tab().tree;
        let mut panels: Vec<(Pane, ViewId, String)> = (in_order(tree).into_iter())
            .filter_map(|tile| match tree.tiles.get(tile) {
                Some(Tile::Pane(view)) => Some((view.pane, view.id(), view.title())),
                _ => None,
            })
            .collect();
        panels.retain(|(pane, _, _)| content.has_data(*pane));
        let panels: Vec<(ViewId, String)> = (panels.into_iter())
            .map(|(_, id, title)| (id, title))
            .collect();
        let chosen = self.open.get(&key);
        let open = (panels.iter().map(|(id, _)| *id))
            .find(|id| Some(id) == chosen)
            .or(panels.first().map(|(id, _)| *id));
        (panels, open)
    }

    /// Shows a panel of the open tab from now on
    fn choose(&mut self, workspaces: &Workspaces, panel: ViewId) {
        let workspace = workspaces.current();
        (self.open).insert((workspace.id(), workspace.tab().id()), panel);
    }

    /// Draws the panel `open` of the open tab, in the room left in `ui`
    fn show(&mut self, ui: &mut Ui, viewer: &mut Viewer, workspaces: &Workspaces, open: ViewId) {
        let tab = workspaces.current().tab();
        for view in tab.views() {
            if self.copies.iter().any(|(id, _)| *id == view.id()) {
                continue;
            }
            let mut copy = view.clone();
            copy.renew();
            if copy.pane == Pane::Map {
                // Without what would cover the flight on a small map
                copy.map = Some(MapOverlays {
                    sticks: false,
                    gimbal: false,
                    ..view.map.unwrap_or(tab.map)
                });
            }
            self.copies.push((view.id(), copy));
        }
        // Those of the tab only: a map takes over the land and the camera of the one that left
        let ids: Vec<ViewId> = tab.views().map(View::id).collect();
        let shown = (self.copies.iter_mut())
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, view)| view);
        viewer.set_views(shown, tab.map);
        let area = ui.available_rect_before_wrap();
        if let Some((_, view)) = self.copies.iter_mut().find(|(id, _)| *id == open) {
            let builder = UiBuilder::new().id_salt(view.id()).max_rect(area);
            let mut panel = ui.new_child(builder);
            panel.shrink_clip_rect(area);
            viewer.show(&mut panel, view);
        }
        viewer.end_views();
    }
}

/// The tiles of a tree's panels as they are read: from left to right and from top to bottom, those
/// of a group in the order of its tabs
fn in_order(tree: &Tree<View>) -> Vec<TileId> {
    fn walk(tiles: &Tiles<View>, id: TileId, found: &mut Vec<TileId>) {
        match tiles.get(id) {
            Some(Tile::Pane(view)) if view.pane != Pane::Unknown => found.push(id),
            Some(Tile::Container(container)) => {
                (container.children()).for_each(|&child| walk(tiles, child, found));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    if let Some(root) = tree.root {
        walk(&tree.tiles, root, &mut found);
    }
    found
}

/// Whether the flights of a server are on the screen, or one of them being opened, rather than the
/// flight that is open
pub fn lists(app: &ViewerApp) -> bool {
    app.libraries.served_by().is_some() && (app.libraries.shown || app.comes_from_library())
}

/// Whether the screen is that of a flight, rather than what is chosen before
fn plays(app: &ViewerApp) -> bool {
    app.content.viewer.flight().is_some() && !lists(app)
}

pub fn ui(app: &mut ViewerApp, ui: &mut Ui) {
    let chrome = Frame::new().fill(theme::chrome());
    let open = plays(app);
    let side = on_its_side(ui.ctx());
    egui::Panel::top("phone_bar")
        .frame(chrome.inner_margin(Margin::symmetric(EDGE as i8, 0)))
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            bar(app, ui, side);
            if open && !side {
                names(ui, app);
            }
        });
    if open {
        egui::Panel::bottom("phone_timeline")
            .frame(chrome.inner_margin(Margin::symmetric(PAD as i8, 2)))
            .show_separator_line(false)
            .show(ui, |ui| {
                if side {
                    app.content.viewer.timeline(ui);
                } else {
                    app.content.viewer.touch_timeline(ui);
                }
            });
    }
    egui::CentralPanel::no_frame()
        .frame(Frame::new().fill(theme::bg()))
        .show(ui, |ui| {
            let area = ui.max_rect();
            if !open {
                return home(app, ui);
            }
            ui.painter().hline(
                area.x_range(),
                area.top() + 0.5,
                Stroke::new(1.0, theme::line()),
            );
            panel(app, ui);
            // The next flight being opened, over the open one
            if let Some(loading) = &app.loading {
                let opacity = crate::loading::opacity(ui.ctx(), loading);
                if opacity > 0.0 {
                    crate::loading::top_line(ui.ctx(), area, opacity);
                }
            }
        });
}

/// The panel shown, in the room left in `ui`
fn panel(app: &mut ViewerApp, ui: &mut Ui) {
    let (_, open) = app.phone.panels(&mut app.content);
    let content = &mut app.content;
    // The menus raised to hold in the window stop under the bar
    let top = ui.available_rect_before_wrap().top();
    content.viewer.set_menus_below(ui.ctx(), top);
    let Some(open) = open else {
        let detail = "This flight has no data for the panels of this tab.";
        widgets::placeholder(ui, Icon::Panels, "Nothing to show", detail);
        return;
    };
    (app.phone).show(ui, &mut content.viewer, &content.workspaces, open);
}

/// The app's name, or the open tab's, which opens the others, then the menu
fn bar(app: &mut ViewerApp, ui: &mut Ui, side: bool) {
    let empty = crate::platform::window::title_bar(ui, ui.max_rect().expand2(Vec2::new(EDGE, 0.0)));
    app.title_bar.over_control = crate::platform::window::over_control(ui, &empty);
    let flight = app.content.viewer.flight().cloned();
    let flight = flight.filter(|_| plays(app));
    ui.horizontal(|ui| {
        ui.set_height(BAR);
        ui.add_space(app.title_bar.buttons);
        let Some(flight) = flight else {
            ui.add_space(PAD - EDGE);
            let (mark, _) = ui.allocate_exact_size(Vec2::splat(MARK), Sense::hover());
            crate::logo::paint(ui.painter(), mark, theme::ink());
            let name = egui::RichText::new(app.called()).font(theme::semibold(15.0));
            let name = egui::Label::new(name.color(theme::ink())).truncate();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                server_menu(app, ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(name));
            });
            return;
        };
        ui.spacing_mut().item_spacing.x = 0.0;
        if app.libraries.served_by().is_some() && back(ui).clicked() {
            app.show_library(true);
        }
        if let Some(index) = tab_menu(ui, &app.content.workspaces) {
            app.content.workspaces.open_tab(index);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            menu(app, &flight, ui);
            if side {
                names(ui, app);
            }
        });
    });
}

/// The open tab's name, and under it the tabs: the one chosen, by its place
fn tab_menu(ui: &mut Ui, workspaces: &Workspaces) -> Option<usize> {
    const GAP: f32 = 8.0;
    const CHEVRON: f32 = 7.0;
    /// With the bar's margin, the text starts where the panels' names do
    const PAD: f32 = self::PAD - EDGE;
    let current = workspaces.current();
    let tab = current.tab();
    // A long name leaves its room to the menu
    let room = ui.available_width() - TOUCH - 2.0 * PAD - GAP - CHEVRON;
    let mut job = egui::text::LayoutJob::simple_singleline(
        tab.name.clone(),
        theme::semibold(15.0),
        theme::ink(),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
    let name = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let width = PAD + name.size().x + GAP + CHEVRON + PAD;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, BAR), Sense::click());
    let label = format!("Tab: {}", tab.name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let painter = ui.painter();
    let left = rect.left() + PAD;
    let right = left + name.size().x + GAP + CHEVRON / 2.0;
    let at = egui::pos2(left, rect.center().y - name.size().y / 2.0);
    painter.galley(at, name, theme::ink());
    widgets::chevron(
        painter,
        egui::pos2(right, rect.center().y + 1.0),
        theme::ink_3(),
    );

    let mut opened = None;
    let popup = egui::Popup::menu(&response).id(response.id.with("tabs"));
    widgets::fitted_menu(popup, &response, false, |ui| {
        ui.set_width(260.0);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for (index, tab) in (current.tabs).iter().enumerate() {
            let paint = |painter: &egui::Painter, rect: Rect, ink: Color32| {
                tab_icons::paint(tab, painter, rect, ink);
            };
            if row(ui, Some(&paint), &tab.name, index == current.active).clicked() {
                opened = Some(index);
            }
        }
        if opened.is_some() {
            ui.close();
        }
    });
    opened
}

/// The names of the panels of the open tab, side by side, the `open` one underlined, scrolled with
/// a finger where they don't fit
fn names(ui: &mut Ui, app: &mut ViewerApp) {
    let (panels, open) = app.phone.panels(&mut app.content);
    let tall = if on_its_side(ui.ctx()) { BAR } else { NAMES };
    let size = Vec2::new(ui.available_width(), tall);
    let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
    // Up to the edges of the screen, the first name under the tab's
    let bar = if on_its_side(ui.ctx()) {
        bar
    } else {
        bar.expand2(Vec2::new(EDGE, 0.0))
    };
    let mut chosen = None;
    let builder = UiBuilder::new()
        .max_rect(bar)
        .layout(Layout::left_to_right(Align::Center));
    let mut child = ui.new_child(builder);
    egui::ScrollArea::horizontal()
        .id_salt("panel names")
        .auto_shrink(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (view, name) in &panels {
                let selected = Some(*view) == open;
                let ink = if selected {
                    theme::ink()
                } else {
                    theme::ink_3()
                };
                let galley = ui
                    .painter()
                    .layout_no_wrap(name.clone(), theme::medium(13.5), ink);
                let size = Vec2::new(galley.size().x + 2.0 * PAD, tall);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Tab, true, selected, name)
                });
                let at = rect.center() - galley.size() / 2.0;
                ui.painter().galley(at, galley, ink);
                if selected {
                    let under = rect.shrink2(Vec2::new(PAD, 0.0));
                    let under = under.with_min_y(under.bottom() - 2.0);
                    ui.painter().rect_filled(under, 1.0, theme::accent());
                }
                if response.clicked() {
                    response.scroll_to_me(Some(Align::Center));
                    chosen = Some(*view);
                }
            }
        });
    if let Some(view) = chosen {
        app.phone.choose(&app.content.workspaces, view);
    }
}

/// From the flight back to the list
fn back(ui: &mut Ui) -> Response {
    let size = Vec2::new(TOUCH - EDGE, BAR);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Flights"));
    // The arrow in line with the names of the panels
    let center = rect.center() - Vec2::new(5.0, 0.0);
    let icon = Rect::from_center_size(center, Vec2::splat(20.0));
    icons::paint(ui.painter(), icon, Icon::Left, theme::ink_2());
    response
}

/// Three dots, that open a menu
fn dots(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(TOUCH, BAR), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Menu"));
    for x in [-5.0, 0.0, 5.0] {
        let dot = rect.center() + Vec2::new(x, 0.0);
        ui.painter().circle_filled(dot, 1.6, theme::ink_2());
    }
    response
}

/// The pages of the server the app came from, and the way out. Nothing without one.
fn server_menu(app: &mut ViewerApp, ui: &mut Ui) {
    let Some(server) = app.libraries.own_server().cloned() else {
        return;
    };
    let response = dots(ui);
    let mut action = None;
    let popup = egui::Popup::menu(&response).id(response.id.with("menu"));
    widgets::fitted_menu(popup, &response, true, |ui| {
        ui.set_width(240.0);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let rows = [
            (
                Icon::External,
                "Manage the server…",
                server.manage.map(ServerAction::Page),
            ),
            (
                Icon::External,
                "My account…",
                server.page.map(ServerAction::Page),
            ),
            (Icon::Close, "Sign out", Some(ServerAction::SignOutOfOwn)),
        ];
        for (icon, label, does) in rows {
            let paint = |painter: &egui::Painter, rect: Rect, ink: Color32| {
                icons::paint(painter, rect, icon, ink);
            };
            if does.is_some() && row(ui, Some(&paint), label, false).clicked() {
                action = does;
                ui.close();
            }
        }
    });
    app.library_actions(action.map(Into::into).into_iter().collect());
}

/// The flight's name and date, another file to open, and the units, under three dots
fn menu(app: &mut ViewerApp, flight: &Flight, ui: &mut Ui) {
    let response = dots(ui);
    let current = app.content.viewer.settings().units;
    let popup = egui::Popup::menu(&response).id(response.id.with("menu"));
    widgets::fitted_menu(popup, &response, true, |ui| {
        ui.set_width(240.0);
        let open = |painter: &egui::Painter, rect: Rect, ink: Color32| {
            icons::paint(painter, rect, Icon::Open, ink);
        };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        heading(
            ui,
            &crate::content::title(flight),
            theme::semibold(14.0),
            theme::ink(),
        );
        if let Some(start) = flight.summary.start {
            let start = flight.meta.local_time(start).strftime("%Y-%m-%d %H:%M");
            let date = format!("{start} {}", flight.meta.zone());
            heading(ui, &date, theme::body(12.0), theme::ink_3());
        }
        if app.libraries.refuses_logs().is_none() {
            widgets::menu_separator(ui);
            if row(ui, Some(&open), "Open another file…", false).clicked() {
                app.pick();
                ui.close();
            }
        }
        widgets::menu_separator(ui);
        heading(ui, "Units", theme::body(12.0), theme::ink_3());
        for units in Units::ALL {
            if row(ui, None, units.label(), units == current).clicked() {
                app.content.viewer.set_units(units);
                ui.close();
            }
        }
    });
}

/// Paints an icon in a square, in a color
type PaintIcon<'a> = &'a dyn Fn(&egui::Painter, Rect, Color32);

/// A line of a menu that is only read, cut to its width
fn heading(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32) {
    let size = Vec2::new(ui.available_width(), 28.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 2.0 * PAD);
    let galley = ui.painter().layout_job(job);
    let top = rect.center().y - galley.size().y / 2.0;
    ui.painter()
        .galley(egui::pos2(rect.left() + PAD, top), galley, color);
}

/// A row of the menu, as high as a finger needs
fn row(ui: &mut Ui, icon: Option<PaintIcon<'_>>, label: &str, checked: bool) -> Response {
    const ICON: f32 = 16.0;
    let size = Vec2::new(ui.available_width(), TOUCH);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, checked, label));
    let painter = ui.painter();
    if response.is_pointer_button_down_on() || response.hovered() {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let ink = if checked {
        theme::ink()
    } else {
        theme::ink_2()
    };
    let mut x = rect.left() + PAD;
    if let Some(paint) = icon {
        let center = egui::pos2(x + ICON / 2.0, rect.center().y);
        let square = Rect::from_center_size(center, Vec2::splat(ICON));
        paint(painter, square, ink);
        x += ICON + 10.0;
    }
    painter.text(
        egui::pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::body(14.5),
        ink,
    );
    if checked {
        let at = egui::pos2(rect.right() - PAD - 4.5, rect.center().y);
        widgets::check(painter, at, theme::ink());
    }
    response
}

/// Before a flight is open: the flights of the server the page came from, else a file to choose, then
/// on the web the example flights
fn home(app: &mut ViewerApp, ui: &mut Ui) {
    if crate::home::first_loading(app, ui) {
        return;
    }
    if app.libraries.served_by().is_some() {
        let actions = if app.libraries.any() {
            let open = app.origin().map(|origin| origin.id.clone());
            crate::library::on_a_phone(&mut app.libraries, open.as_deref(), ui)
        } else {
            let action = crate::library::nothing(&app.libraries, ui);
            action.into_iter().collect()
        };
        return app.library_actions(actions);
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            ui.add_space(36.0);
            let mut line = |text: &str, font: egui::FontId, color: Color32, height: f32| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
                ui.painter()
                    .text(rect.center(), Align2::CENTER_CENTER, text, font, color);
            };
            line("Replay a flight", theme::semibold(22.0), theme::ink(), 30.0);
            let makers = "DJI, ArduPilot, Betaflight, Parrot and more";
            line(makers, theme::body(14.0), theme::ink_3(), 26.0);
            ui.add_space(20.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::hover());
            let size = Vec2::new((width - 48.0).min(320.0), 48.0);
            let button = Rect::from_center_size(rect.center(), size);
            if choose(ui, button).clicked() {
                app.pick();
            }
            ui.add_space(36.0);
            #[cfg(target_arch = "wasm32")]
            {
                let size = Vec2::new(width, crate::examples::height(width) + 24.0);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                crate::home::examples(app, ui, rect);
            }
        });
}

/// The button that chooses a file
fn choose(ui: &Ui, rect: Rect) -> Response {
    const LABEL: &str = "Choose a file";
    let response = ui.interact(rect, ui.scope_id().with("choose"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, LABEL));
    let fill = if response.is_pointer_button_down_on() {
        theme::ink_2()
    } else {
        theme::ink()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        LABEL,
        theme::semibold(15.0),
        theme::chrome(),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::panel_tree::{add_at, add_pane, find, Place};

    #[test]
    fn the_panels_of_a_phone_are_in_the_order_they_are_read() {
        let mut tree = Tree::empty(egui::Id::unique("tab"));
        add_pane(&mut tree, None, View::new(Pane::Map));
        let map = find(&tree, Pane::Map).unwrap();
        let group = tree.tiles.parent_of(map).unwrap();
        add_at(&mut tree, group, Place::Right, View::new(Pane::Details));
        let group = tree.tiles.parent_of(map).unwrap();
        add_at(&mut tree, group, Place::Below, View::new(Pane::Events));
        let group = tree.tiles.parent_of(map).unwrap();
        add_at(&mut tree, group, Place::Tab, View::new(Pane::Attitude));
        let order = [Pane::Map, Pane::Attitude, Pane::Events, Pane::Details];
        let order = order.map(|pane| find(&tree, pane).unwrap());
        assert_eq!(in_order(&tree), order);
    }
}
