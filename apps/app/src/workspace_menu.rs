//! The menu of the workspaces, at the right of the top bar: the one open, the others to open,
//! and what can be done with it; and the dialog that names one

use dronerefly_viewer::theme;
use dronerefly_viewer::ui::icons::{self, Icon};
use dronerefly_viewer::ui::widgets::{self, Kind};
use egui::{Align, CornerRadius, Layout, Margin, Rect, RichText, Sense, Ui, Vec2};

use crate::workspaces::{WorkspaceId, Workspaces};

/// What the user asked for in the menu
pub enum Action {
    Open(WorkspaceId),
    Reset,
    New,
    Rename,
    Delete,
    /// Saves the open one in a file
    Export,
    /// Adds the one of a file
    Import,
}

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

/// The dialog that names a new workspace, or renames the open one
pub struct Naming {
    pub new: bool,
    name: String,
    /// The field takes the keyboard once shown, its text selected
    focus: bool,
}

/// How the dialog ended
pub enum Named {
    As(String),
    Cancelled,
}

impl Naming {
    pub fn new(new: bool, name: String) -> Self {
        Naming {
            new,
            name,
            focus: true,
        }
    }

    /// Shows the dialog, until it is answered. Esc or a click outside cancels it.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<Named> {
        let mut named = None;
        let (title, confirm) = match self.new {
            true => ("New workspace", "Create"),
            false => ("Rename workspace", "Rename"),
        };
        let response = egui::Modal::new(egui::Id::unique("name_workspace"))
            .frame(widgets::dialog_frame())
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold(15.0))
                        .color(theme::ink()),
                );
                ui.add_space(12.0);
                let mut output = egui::TextEdit::singleline(&mut self.name)
                    .font(theme::body(13.0))
                    .margin(Margin::symmetric(10, 7))
                    .desired_width(f32::INFINITY)
                    .show(ui);
                let input = output.response.response.clone();
                if std::mem::take(&mut self.focus) {
                    input.request_focus();
                    let all = egui::text::CCursorRange::select_all(&output.galley);
                    output.state.cursor.set_char_range(Some(all));
                    output.state.store(ui.ctx(), input.id);
                }
                let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if self.new {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("A copy of the open one, for you to change.")
                            .font(theme::body(12.5))
                            .color(theme::ink_3()),
                    );
                }
                ui.add_space(18.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let name = self.name.trim();
                    let clicked = ui
                        .add_enabled_ui(!name.is_empty(), |ui| {
                            widgets::button(ui, Kind::Primary, None, confirm).clicked()
                        })
                        .inner;
                    if !name.is_empty() && (clicked || entered) {
                        named = Some(Named::As(name.to_owned()));
                    }
                    if widgets::button(ui, Kind::Quiet, None, "Cancel").clicked() {
                        named = Some(Named::Cancelled);
                    }
                });
            });
        if named.is_none() && response.should_close() {
            named = Some(Named::Cancelled);
        }
        named
    }
}
