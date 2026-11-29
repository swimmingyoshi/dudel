//! View › Focus mode: only the canvas, with a small island of the controls
//! needed while drawing. The island can be dragged anywhere; the Focus mode
//! shortcut (Ctrl+Shift+F) or the island's Exit brings the interface back.
use crate::{Dudel, color_wheel, commands::Action, egui, tools::Tool};

impl Dudel {
    /// Focus mode is on and allowed.
    pub(crate) fn focused(&self) -> bool {
        self.focus && self.extras.focus_mode
    }

    pub(crate) fn toggle_focus(&mut self) {
        self.focus = !self.focus;
        self.status = if self.focus {
            format!(
                "Focus mode · {} to leave",
                match self.shortcuts.label(Action::FocusMode) {
                    keys if keys.is_empty() => "View › Focus mode".to_owned(),
                    keys => keys,
                }
            )
        } else {
            "Focus mode off".into()
        };
    }

    /// The floating island of drawing controls.
    pub(crate) fn focus_island(&mut self, ctx: &egui::Context) {
        let mut command = None;
        egui::Area::new(egui::Id::new("focus island"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 12.0))
            .movable(true)
            .constrain(true)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(14.0)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let tool_button =
                                |ui: &mut egui::Ui, tool: Tool, icon, tip: &str, current: Tool| {
                                    crate::icons::button(ui, icon, 26.0, current == tool, true)
                                        .on_hover_text(tip)
                                        .clicked()
                                        .then_some(Action::Tool(tool))
                                };
                            let current = self.tool;
                            command = command
                                .or(tool_button(
                                    ui,
                                    Tool::Brush,
                                    crate::icons::Icon::Brush,
                                    "Paint",
                                    current,
                                ))
                                .or(tool_button(
                                    ui,
                                    Tool::Eraser,
                                    crate::icons::Icon::Eraser,
                                    "Eraser",
                                    current,
                                ));
                            ui.separator();
                            // The size, dragged or typed.
                            ui.add(
                                egui::DragValue::new(&mut self.brush.size)
                                    .range(1.0..=300.0)
                                    .speed(0.5)
                                    .fixed_decimals(0)
                                    .suffix(" px"),
                            )
                            .on_hover_text("Brush size");
                            // A swatch, the width of the buttons around it.
                            ui.scope(|ui| {
                                ui.spacing_mut().interact_size = egui::vec2(26.0, 22.0);
                                let mut color = self.color;
                                if ui
                                    .color_edit_button_srgb(&mut color)
                                    .on_hover_text("Paint color")
                                    .changed()
                                {
                                    self.color = color;
                                    self.hsv = color_wheel::rgb_to_hsv(color);
                                }
                            });
                            ui.separator();
                            for (action, icon) in [
                                (Action::Undo, crate::icons::Icon::Undo),
                                (Action::Redo, crate::icons::Icon::Redo),
                            ] {
                                let enabled = self.command_disabled(action).is_none();
                                if crate::icons::button(ui, icon, 26.0, false, enabled)
                                    .on_hover_text(
                                        self.command_hint(
                                            action,
                                            crate::commands::get(action).label,
                                        ),
                                    )
                                    .clicked()
                                    && enabled
                                {
                                    command = Some(action);
                                }
                            }
                            ui.separator();
                            if ui
                                .small_button("Exit")
                                .on_hover_text(
                                    self.command_hint(Action::FocusMode, "Leave focus mode"),
                                )
                                .clicked()
                            {
                                command = Some(Action::FocusMode);
                            }
                        });
                    });
            });
        if let Some(action) = command {
            self.execute_command(action);
        }
    }
}
