//! Compact client-side window chrome. Movement and sizing stay with the OS /
//! compositor, while every close entry point uses the document save workflow.
use crate::{Dudel, document_actions::Action, egui};

/// A window button's size.
const CONTROL: egui::Vec2 = egui::vec2(38.0, 28.0);

/// One window button; the floating copy's are told apart from the title
/// bar's own.
fn control(ui: &mut egui::Ui, name: &str, floating: bool) -> egui::Response {
    let (_, rect) = ui.allocate_space(CONTROL);
    let response = ui.interact(
        rect,
        if floating {
            floating_controls_id().with(("window-control", name))
        } else {
            egui::Id::new(("window-control", name))
        },
        egui::Sense::click(),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), name));
    let close_hover = name == "Close" && response.hovered();
    let visuals = ui.style().interact(&response);
    if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
        ui.painter().rect_filled(
            rect,
            3.0,
            if close_hover {
                egui::Color32::from_rgb(190, 47, 57)
            } else {
                visuals.bg_fill
            },
        );
    }
    let stroke = egui::Stroke::new(
        1.3_f32,
        if close_hover {
            egui::Color32::WHITE
        } else {
            visuals.fg_stroke.color
        },
    );
    let icon = egui::Rect::from_center_size(rect.center(), egui::vec2(10.0, 10.0));
    match name {
        "Close" => {
            ui.painter()
                .line_segment([icon.left_top(), icon.right_bottom()], stroke);
            ui.painter()
                .line_segment([icon.right_top(), icon.left_bottom()], stroke);
        }
        "Minimize" => {
            ui.painter()
                .hline(icon.x_range(), icon.center().y + 3.0, stroke);
        }
        "Restore" => {
            let back = icon.translate(egui::vec2(2.0, -2.0)).shrink(1.0);
            ui.painter()
                .line_segment([back.left_top(), back.right_top()], stroke);
            ui.painter()
                .line_segment([back.right_top(), back.right_bottom()], stroke);
            ui.painter().rect_stroke(
                icon.translate(egui::vec2(-1.0, 1.0)).shrink(1.0),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        _ => {
            ui.painter()
                .rect_stroke(icon, 0.0, stroke, egui::StrokeKind::Inside);
        }
    }
    response.on_hover_text(name)
}

/// Whether the title bar's window buttons were drawn whole on the last
/// frame it was shown: (frame, fitted).
fn controls_id() -> egui::Id {
    egui::Id::new("window-controls-fit")
}

/// The layer the window buttons float on when the title bar has no room.
fn floating_controls_id() -> egui::Id {
    egui::Id::new("floating window controls")
}

/// The window is never made smaller than this (screen points at 100%), nor
/// larger than the screen it is on.
const SMALLEST: egui::Vec2 = egui::vec2(960.0, 640.0);

impl Dudel {
    /// Close, maximize or restore, and minimize, right to left; the close
    /// button's rectangle.
    fn window_controls(&mut self, ui: &mut egui::Ui, floating: bool) -> egui::Rect {
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        ui.spacing_mut().item_spacing.x = 2.0;
        let close = control(ui, "Close", floating);
        if close.clicked() {
            self.request_replace(Action::Close);
        }
        ui.add_enabled_ui(!fullscreen, |ui| {
            if control(ui, if maximized { "Restore" } else { "Maximize" }, floating).clicked() {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
        });
        if control(ui, "Minimize", floating).clicked() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        close.rect
    }

    pub(crate) fn window_title_ui(&mut self, ui: &mut egui::Ui) {
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let close = self.window_controls(ui, false);
                // Menus that fill the row push the buttons out of sight; the
                // next frame then shows them floating (`window_resize_ui`).
                let fitted = ui.clip_rect().contains_rect(close)
                    && ui.ctx().content_rect().contains_rect(close);
                let frame = ui.ctx().cumulative_frame_nr();
                ui.ctx()
                    .data_mut(|d| d.insert_temp(controls_id(), (frame, fitted)));
                ui.add_space(10.0);
                let (_, title_rect) = ui.allocate_space(egui::vec2(ui.available_width(), 28.0));
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(title_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        self.document_status_ui(ui);
                    },
                );
                let drag = ui.interact(
                    title_rect,
                    egui::Id::new("window-title-drag"),
                    egui::Sense::CLICK | egui::Sense::DRAG,
                );
                if !fullscreen {
                    if drag.double_clicked() {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    } else if drag.drag_started_by(egui::PointerButton::Primary) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                }
            },
        );
    }

    /// The window buttons in the top right corner, over everything, when the
    /// title bar was drawn on the last frame without room for them.
    fn floating_window_controls(&mut self, ctx: &egui::Context) {
        let shown = ctx.data(|d| d.get_temp::<(u64, bool)>(controls_id()));
        let previous = ctx.cumulative_frame_nr().saturating_sub(1);
        if !matches!(shown, Some((frame, false)) if frame >= previous) {
            return;
        }
        // A fixed corner on a layer of its own, not an `Area`: an area's
        // first frame keeps clicks elsewhere in the window from landing.
        let size = egui::vec2(3.0 * CONTROL.x + 2.0 * 2.0, CONTROL.y) + egui::vec2(8.0, 8.0);
        let content = ctx.content_rect();
        let rect = egui::Rect::from_min_size(
            egui::pos2(content.right() - size.x - 2.0, content.top() + 2.0),
            size,
        );
        let layer = egui::LayerId::new(egui::Order::Foreground, floating_controls_id());
        let mut ui = egui::Ui::new(
            ctx.clone(),
            floating_controls_id(),
            egui::UiBuilder::new()
                .layer_id(layer)
                .max_rect(rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let visuals = &ui.style().visuals;
        ui.painter().rect(
            rect,
            visuals.menu_corner_radius,
            visuals.window_fill,
            visuals.window_stroke,
            egui::StrokeKind::Inside,
        );
        ui.add_space(4.0);
        self.window_controls(&mut ui, true);
    }

    /// Keeps the window within its screen: the smallest size allowed never
    /// exceeds the screen (a tablet at a large display scale can be smaller
    /// than 960 × 640), and a restored window larger than the screen is
    /// shrunk to fit, so its buttons cannot be left off the edge.
    fn fit_window_to_screen(&self, ctx: &egui::Context) {
        let (monitor, outer, maximized, minimized, fullscreen) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.monitor_size,
                v.outer_rect,
                v.maximized.unwrap_or(false),
                v.minimized.unwrap_or(false),
                v.fullscreen.unwrap_or(false),
            )
        });
        let Some(monitor) = monitor.filter(|m| m.x > 100.0 && m.y > 100.0) else {
            return;
        };
        // Points include the interface scale, so the same window holds fewer
        // of them at a larger scale.
        let smallest = (SMALLEST / ctx.zoom_factor()).min(monitor * 0.9);
        let id = egui::Id::new("window-smallest");
        if ctx.data(|d| d.get_temp::<egui::Vec2>(id)) != Some(smallest) {
            ctx.data_mut(|d| d.insert_temp(id, smallest));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(smallest));
        }
        if maximized || minimized || fullscreen {
            return;
        }
        if let Some(outer) = outer
            && (outer.width() > monitor.x + 1.0 || outer.height() > monitor.y + 1.0)
        {
            let fitted = outer.size().min(monitor * 0.9);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(fitted));
        }
    }

    pub(crate) fn window_resize_ui(&mut self, ctx: &egui::Context) {
        self.fit_window_to_screen(ctx);
        self.floating_window_controls(ctx);
        if ctx.input(|i| {
            i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
        }) {
            return;
        }
        let rect = ctx.content_rect();
        let (w, h) = (rect.width(), rect.height());
        use egui::{CursorIcon as C, ResizeDirection as D};
        // Thin edges leave sidebar splitters and canvas controls accessible;
        // larger corner targets make diagonal sizing easier.
        for (direction, cursor, x, y, width, height) in [
            (D::NorthWest, C::ResizeNwSe, 0.0, 0.0, 10.0, 10.0),
            (D::NorthEast, C::ResizeNeSw, w - 10.0, 0.0, 10.0, 10.0),
            (D::SouthWest, C::ResizeNeSw, 0.0, h - 10.0, 10.0, 10.0),
            (D::SouthEast, C::ResizeNwSe, w - 10.0, h - 10.0, 10.0, 10.0),
            (D::North, C::ResizeVertical, 10.0, 0.0, w - 20.0, 4.0),
            (D::South, C::ResizeVertical, 10.0, h - 4.0, w - 20.0, 4.0),
            (D::West, C::ResizeHorizontal, 0.0, 10.0, 4.0, h - 20.0),
            (D::East, C::ResizeHorizontal, w - 4.0, 10.0, 4.0, h - 20.0),
        ] {
            egui::Area::new(egui::Id::new(("window-edge", direction as u8)))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min + egui::vec2(x, y))
                .movable(false)
                .sense(egui::Sense::hover())
                .constrain(false)
                .show(ctx, |ui| {
                    let (_, response) = ui.allocate_exact_size(
                        egui::vec2(width, height),
                        egui::Sense::CLICK | egui::Sense::DRAG,
                    );
                    let response = response.on_hover_cursor(cursor);
                    if response.is_pointer_button_down_on()
                        && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
                    {
                        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
                    }
                });
        }
    }
}
