//! The menu of the workspaces, at the right of the top bar: the one open, the others to open,
//! and what can be done with it

use dronerefly_flight_views::theme;
use dronerefly_flight_views::ui::icons::{self, Icon};
use dronerefly_flight_views::ui::widgets;
use egui::{CornerRadius, Rect, Sense, Ui, Vec2};

use crate::workspaces::{Action, Workspaces};

/// The name of the open workspace, and under it the menu
pub fn button(ui: &mut Ui, workspaces: &Workspaces) -> Option<Action> {
    const PAD: f32 = 8.0;
    const ICON: f32 = 14.0;
    const GAP: f32 = 6.0;
    const CHEVRON: f32 = 7.0;
    /// Where a long name is cut
    const NAME: f32 = 180.0;
    let current = workspaces.current();
    let mut job = egui::text::LayoutJob::simple_singleline(
        current.name().to_owned(),
        theme::medium(13.0),
        theme::ink_2(),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(NAME);
    let name = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let width = PAD + ICON + GAP + name.size().x + GAP + CHEVRON + PAD;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, widgets::COMPACT_HEIGHT), Sense::click());
    let label = format!("Workspace: {}", current.name());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let popup = ui.make_persistent_id("workspace_menu");
    let painter = ui.painter();
    if response.hovered() || egui::Popup::is_id_open(ui.ctx(), popup) {
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        painter.rect_filled(rect, radius, theme::wash_hover());
    }
    let icon = Rect::from_center_size(
        egui::pos2(rect.left() + PAD + ICON / 2.0, rect.center().y),
        Vec2::splat(ICON),
    );
    icons::paint(painter, icon, Icon::Panels, theme::ink_2());
    let at = egui::pos2(icon.right() + GAP, rect.center().y - name.size().y / 2.0);
    painter.galley(at, name, theme::ink_2());
    let chevron = egui::pos2(rect.right() - PAD - CHEVRON / 2.0, rect.center().y + 1.0);
    widgets::chevron(painter, chevron, theme::ink_3());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Workspace");

    let mut action = None;
    let menu = egui::Popup::menu(&response).id(popup);
    widgets::fitted_menu(menu, &response, true, |ui| {
        ui.set_width(220.0);
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        let mut own = false;
        for workspace in workspaces.list() {
            // The app's, then the user's
            if workspace.is_own() && !own {
                own = true;
                widgets::menu_separator(ui);
            }
            let open = workspace.id() == current.id();
            if widgets::menu_row(ui, None, workspace.name(), None, open).clicked() {
                action = Some(Action::Open(workspace.id()));
            }
        }
        widgets::menu_separator(ui);
        let row = |ui: &mut Ui, label: &str, enabled: bool| {
            ui.add_enabled_ui(enabled, |ui| {
                widgets::menu_row(ui, None, label, None, false)
            })
            .inner
            .clicked()
        };
        let reset = format!("Reset {}", current.name());
        if row(ui, &reset, current.changed()) {
            action = Some(Action::Reset);
        }
        if row(ui, "New workspace…", true) {
            action = Some(Action::New);
        }
        if row(ui, "Rename…", current.is_own()) {
            action = Some(Action::Rename);
        }
        if row(ui, "Delete", current.is_own()) {
            action = Some(Action::Delete);
        }
        widgets::menu_separator(ui);
        if row(ui, "Export…", true) {
            action = Some(Action::Export);
        }
        if row(ui, "Import…", true) {
            action = Some(Action::Import);
        }
        if action.is_some() {
            ui.close();
        }
    });
    action
}
