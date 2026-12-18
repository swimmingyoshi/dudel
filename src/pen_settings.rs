//! Settings › Pen: what the pen's side button and eraser end do, the pen
//! test and pressure, and the quick menu.
use crate::{Dudel, commands::Action, egui, tools::Tool};
use serde::{Deserialize, Serialize};

/// What the side button (or a right-click) does on the canvas. Over panels
/// it is always a right-click, for their menus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum SideAction {
    /// The ring of brushes, colors and commands.
    #[default]
    QuickMenu,
    /// Take the color under the pen.
    PickColor,
    Undo,
    /// Switch between the eraser and the paint tool.
    ToggleEraser,
    Nothing,
}
impl SideAction {
    pub(crate) const ALL: [SideAction; 5] = [
        SideAction::QuickMenu,
        SideAction::PickColor,
        SideAction::Undo,
        SideAction::ToggleEraser,
        SideAction::Nothing,
    ];
    pub(crate) fn name(self) -> &'static str {
        match self {
            SideAction::QuickMenu => "Quick menu",
            SideAction::PickColor => "Pick color",
            SideAction::Undo => "Undo",
            SideAction::ToggleEraser => "Eraser on / off",
            SideAction::Nothing => "Nothing",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PenPrefs {
    pub side: SideAction,
    /// Turning the pen over to its eraser end erases while a paint tool is
    /// in hand.
    pub eraser_end: bool,
    /// What fingers do on the canvas of a touch screen.
    pub touch: crate::touch::TouchMode,
    /// Two fingers may turn the view.
    pub touch_turns: bool,
}
impl Default for PenPrefs {
    fn default() -> Self {
        Self {
            side: SideAction::QuickMenu,
            eraser_end: true,
            touch: crate::touch::TouchMode::Gestures,
            touch_turns: true,
        }
    }
}

impl Dudel {
    /// The side button or a right-click pressed on the canvas at `at`.
    pub(crate) fn side_button_on_canvas(&mut self, at: egui::Pos2, area: egui::Rect) {
        match self.pen.side {
            SideAction::QuickMenu => self.open_quick_menu(at, area),
            SideAction::PickColor => {
                let p = self.view(area).to_doc(at);
                if let Some(color) = self.pick_visible_color(p) {
                    self.color = color;
                    self.hsv = crate::color_wheel::rgb_to_hsv(color);
                    self.status = format!("Picked #{}", crate::color_wheel::hex(color));
                }
            }
            SideAction::Undo => self.execute_command(Action::Undo),
            SideAction::ToggleEraser => {
                let tool = if self.tool == Tool::Eraser {
                    Tool::Brush
                } else {
                    Tool::Eraser
                };
                self.execute_command(Action::Tool(tool));
            }
            SideAction::Nothing => {}
        }
    }

    /// Settings › Pen.
    pub(crate) fn pen_settings_ui(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("pen buttons")
            .num_columns(2)
            .spacing(egui::vec2(12.0, 8.0))
            .show(ui, |ui| {
                ui.label("Side button on the canvas");
                egui::ComboBox::from_id_salt("pen side button")
                    .selected_text(self.pen.side.name())
                    .show_ui(ui, |ui| {
                        for action in SideAction::ALL {
                            ui.selectable_value(&mut self.pen.side, action, action.name());
                        }
                    })
                    .response
                    .on_hover_text(
                        "Also a right-click with a mouse. Over panels and layers the side \
                         button is always a right-click, for their menus.",
                    );
                ui.end_row();
                ui.label("Eraser end");
                ui.checkbox(
                    &mut self.pen.eraser_end,
                    "Erases while a paint tool is in hand",
                );
                ui.end_row();
                ui.label("Pen input");
                ui.checkbox(&mut self.input.native_requested, "Use native pen input");
                ui.end_row();
                ui.label("Touch on the canvas");
                egui::ComboBox::from_id_salt("touch on the canvas")
                    .selected_text(self.pen.touch.name())
                    .show_ui(ui, |ui| {
                        for mode in crate::touch::TouchMode::ALL {
                            ui.selectable_value(&mut self.pen.touch, mode, mode.name())
                                .on_hover_text(mode.describe());
                        }
                    })
                    .response
                    .on_hover_text(self.pen.touch.describe());
                ui.end_row();
                ui.label("");
                ui.add_enabled(
                    self.pen.touch != crate::touch::TouchMode::Off,
                    egui::Checkbox::new(&mut self.pen.touch_turns, "Two fingers turn the canvas"),
                );
                ui.end_row();
            });
        ui.weak(
            "For touch screens: fingers on the canvas are told from the pen only with native \
             pen input on, and are ignored while the pen is near the screen. Not yet tried \
             on real touch hardware; please report how it works for you.",
        );
        ui.weak(&self.input.diagnostics.status);
        ui.horizontal(|ui| {
            if ui
                .button("Test pen and pressure…")
                .on_hover_text(
                    "Pressure, tilt and buttons as Dudel receives them; fit a pressure curve",
                )
                .clicked()
            {
                self.input_settings = true;
            }
            ui.weak("Each brush's own pressure curve is in Brush Studio.");
        });
    }
}
