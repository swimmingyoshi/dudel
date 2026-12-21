//! Layer > New comic panels…: lay out a page's panels and add their borders.

use crate::Dudel;
use dudel_core::panels::{Layout, MAX_COLUMNS, MAX_ROWS, MAX_SIZE};
use eframe::egui;

#[derive(Default)]
pub(crate) struct PanelsDialog {
    pub(crate) open: bool,
    /// The layout being set up, kept between openings.
    pub(crate) layout: Option<Layout>,
}

impl Dudel {
    /// Why panels can't be added now, if they can't.
    pub(crate) fn panels_blocker(&self) -> Option<&'static str> {
        if self.doc.animation.is_some() {
            Some(dudel_core::panels::ANIMATION_BLOCKER)
        } else if !self.doc.has_room(1, 1) {
            Some("Layer limit reached")
        } else {
            None
        }
    }

    pub(crate) fn open_panels_dialog(&mut self) {
        if let Some(blocker) = self.panels_blocker() {
            self.status = blocker.into();
            return;
        }
        let canvas = [self.doc.width, self.doc.height];
        self.panels_dialog
            .layout
            .get_or_insert_with(|| Layout::for_canvas(canvas));
        self.panels_dialog.open = true;
    }

    /// Add the dialog's panels as a new layer at the top.
    pub(crate) fn add_panels(&mut self) {
        let Some(layout) = self.panels_dialog.layout.clone() else {
            return;
        };
        if let Some(blocker) = self.panels_blocker() {
            self.status = blocker.into();
            return;
        }
        self.finish_layer_rename(true);
        self.close_input_gestures();
        if self.dispatch_document_edit(
            crate::document_edits::Edit::Panels {
                layer: crate::document::LayerId::new(),
                layout,
            },
            "Added comic panels: draw under the Panels layer",
            "No panels added",
        ) {
            self.panels_dialog.open = false;
        }
    }

    pub(crate) fn panels_window(&mut self, ctx: &egui::Context) {
        if !self.panels_dialog.open {
            return;
        }
        let canvas = [self.doc.width, self.doc.height];
        let mut open = true;
        let mut add = false;
        let mut cancel = false;
        egui::Window::new("New comic panels")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                let Some(layout) = self.panels_dialog.layout.as_mut() else {
                    return;
                };
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| layout_ui(ui, layout, canvas));
                    ui.add_space(8.0);
                    preview(ui, layout, canvas);
                });
                let count = layout.panels(canvas).len();
                ui.separator();
                if count == 0 {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "The margins and gutters leave no room for panels",
                    );
                } else {
                    ui.label(
                        egui::RichText::new(format!(
                            "{count} panels on a new layer at the top. Draw on the layers \
                             under it; the Magic Wand selects a panel to paint inside."
                        ))
                        .small()
                        .weak(),
                    );
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(count > 0, egui::Button::new("Add panels"))
                        .clicked()
                    {
                        add = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if ui.button("Reset").clicked() {
                        *layout = Layout::for_canvas(canvas);
                    }
                });
            });
        if add {
            self.add_panels();
        }
        if !open || cancel {
            self.panels_dialog.open = false;
        }
    }
}

fn layout_ui(ui: &mut egui::Ui, layout: &mut Layout, canvas: [usize; 2]) {
    let largest = MAX_SIZE.min(canvas[0].max(canvas[1]) as f64);
    egui::Grid::new("panel_layout")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("Rows");
            let mut rows = layout.columns.len();
            if ui
                .add(egui::DragValue::new(&mut rows).range(1..=MAX_ROWS))
                .changed()
            {
                layout.columns.resize(rows, 2);
            }
            ui.end_row();
            for (row, columns) in layout.columns.iter_mut().enumerate() {
                ui.label(format!("Row {} panels", row + 1));
                ui.add(egui::DragValue::new(columns).range(1..=MAX_COLUMNS));
                ui.end_row();
            }
            ui.label("Margin");
            ui.add(px(&mut layout.margin, largest));
            ui.end_row();
            ui.label("Gutter across");
            ui.add(px(&mut layout.gutter[0], largest));
            ui.end_row();
            ui.label("Gutter between rows");
            ui.add(px(&mut layout.gutter[1], largest));
            ui.end_row();
            ui.label("Border");
            ui.horizontal(|ui| {
                ui.add(px(&mut layout.border, largest));
                egui::color_picker::color_edit_button_srgb(ui, &mut layout.color);
            });
            ui.end_row();
            ui.label("Outside panels");
            ui.horizontal(|ui| {
                let mut covered = layout.cover.is_some();
                if ui
                    .checkbox(&mut covered, "Cover")
                    .on_hover_text("Paint margins and gutters, hiding art that runs past a border")
                    .changed()
                {
                    layout.cover = covered.then_some([255; 3]);
                }
                if let Some(cover) = &mut layout.cover {
                    egui::color_picker::color_edit_button_srgb(ui, cover);
                }
            });
            ui.end_row();
        });
}

fn px(value: &mut f64, largest: f64) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .range(0.0..=largest)
        .speed(1.0)
        .suffix(" px")
}

/// The page in miniature, with its panels.
fn preview(ui: &mut egui::Ui, layout: &Layout, canvas: [usize; 2]) {
    let [width, height] = canvas.map(|v| v.max(1) as f32);
    let scale = (150.0 / width).min(200.0 / height);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width * scale, height * scale),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    let color = |rgb: [u8; 3]| egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let paper = layout.cover.map_or(egui::Color32::from_gray(235), color);
    painter.rect_filled(rect, 0.0, paper);
    let border = (layout.border as f32 * scale).max(1.0);
    for [left, top, right, bottom] in layout.panels(canvas) {
        let at = |x: usize, y: usize| rect.min + egui::vec2(x as f32, y as f32) * scale;
        let panel = egui::Rect::from_min_max(at(left, top), at(right, bottom));
        painter.rect_filled(panel, 0.0, egui::Color32::from_gray(250));
        if layout.border > 0.0 {
            painter.rect_stroke(
                panel,
                0.0,
                egui::Stroke::new(border, color(layout.color)),
                egui::StrokeKind::Inside,
            );
        }
    }
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
        egui::StrokeKind::Outside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_adds_panels_on_top_as_one_undo_step() {
        let mut app = Dudel {
            doc: crate::document::Document::new(400, 300),
            ..Default::default()
        };
        let layers = app.doc.layers.len();
        app.execute_command(crate::commands::Action::ComicPanels);
        assert!(app.panels_dialog.open);
        let layout = app.panels_dialog.layout.as_mut().unwrap();
        // Sized for the page: about 1000 px wide pages get 60 px margins.
        assert_eq!(layout.margin, 18.0);
        layout.columns = vec![3, 1];
        app.add_panels();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        assert!(!app.panels_dialog.open);
        assert_eq!(app.doc.layers.len(), layers + 1);
        let top = app.doc.layers.last().unwrap();
        assert_eq!(top.name, "Panels");
        assert_eq!(app.doc.active, app.doc.layers.len() - 1);
        // The margin is covered and a panel's middle shows the art below.
        assert_eq!(top.pixels.rgba(0), [255, 255, 255, 255]);
        assert_eq!(top.pixels.rgba(80 * 400 + 70)[3], 0);
        // The layout is kept for next time, and one undo removes the panels.
        assert_eq!(app.panels_dialog.layout.as_ref().unwrap().columns, [3, 1]);
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        assert_eq!(app.doc.layers.len(), layers);
        // Animations have no pages.
        app.doc.animation = Some(Default::default());
        assert!(
            app.command_disabled(crate::commands::Action::ComicPanels)
                .is_some()
        );
    }
}
