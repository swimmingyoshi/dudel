//! Layer > New comic panels…: lay out a page's panels and add their borders.

use crate::Dudel;
use dudel_core::panels::{Gutter, Layout, MAX_COLUMNS, MAX_ROWS, MAX_SIZE, MAX_SLANT};
use eframe::egui;

#[derive(Default)]
pub(crate) struct PanelsDialog {
    pub(crate) open: bool,
    /// The layout being set up, kept between openings.
    pub(crate) layout: Option<Layout>,
    /// The gap being dragged in the preview.
    dragging: Option<GapDrag>,
    /// The gap whose slant the number below the preview sets.
    pub(crate) chosen: Option<Gutter>,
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
        let added = if layout.folders {
            "Added comic panels: art in a panel's folder stays inside it"
        } else {
            "Added comic panels: draw under the Panels layer"
        };
        if self.dispatch_document_edit(
            crate::document_edits::Edit::Panels {
                layer: crate::document::LayerId::new(),
                layout,
            },
            added,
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
                let dialog = &mut self.panels_dialog;
                let Some(layout) = dialog.layout.as_mut() else {
                    return;
                };
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| layout_ui(ui, layout, canvas));
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        let chosen = &mut dialog.chosen;
                        preview(ui, layout, canvas, &mut dialog.dragging, chosen);
                        slant_ui(ui, layout, canvas, chosen);
                    });
                });
                let count = layout.quads(canvas).len();
                ui.separator();
                if count == 0 {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "The margins and gutters leave no room for panels",
                    );
                } else {
                    let how = if layout.folders {
                        "borders on a new layer at the top, and a folder for each panel \
                         under it. Draw in a panel's folder to stay inside its border."
                    } else {
                        "on a new layer at the top. Draw on the layers under it; the Magic \
                         Wand selects a panel to paint inside."
                    };
                    ui.label(
                        egui::RichText::new(format!("{count} panels: {how}"))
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
                layout.set_rows(rows);
            }
            ui.end_row();
            for row in 0..layout.columns.len() {
                ui.label(format!("Row {} panels", row + 1));
                let mut columns = layout.columns[row];
                if ui
                    .add(egui::DragValue::new(&mut columns).range(1..=MAX_COLUMNS))
                    .changed()
                {
                    layout.set_columns(row, columns);
                }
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
            ui.label("Panel art");
            ui.checkbox(&mut layout.folders, "Folder for each panel")
                .on_hover_text("Art in a panel's folder shows only inside that panel");
            ui.end_row();
        });
}

fn px(value: &mut f64, largest: f64) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .range(0.0..=largest)
        .speed(1.0)
        .suffix(" px")
}

/// The part of a gap a press takes hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    /// Moves the whole gap, resizing the panels beside it.
    Middle,
    /// Moves the left or top end, slanting the gap.
    First,
    /// Moves the right or bottom end.
    Second,
}

/// A gap being dragged in the preview, measured from where the drag began.
struct GapDrag {
    gutter: Gutter,
    part: Part,
    from: [f64; 2],
    layout: Layout,
}

/// How much of a gap's length, at each end, slants it.
const END_SHARE: f64 = 0.3;

/// The gap under `pos`, a point on the page, and the part of it, allowing
/// `slack` pixels either side of thin gaps.
pub(crate) fn gutter_at(
    layout: &Layout,
    canvas: [usize; 2],
    pos: [f64; 2],
    slack: f64,
) -> Option<(Gutter, Part)> {
    layout
        .gap_lines(canvas)
        .into_iter()
        .filter_map(|(gutter, [a, b])| {
            let run = [b[0] - a[0], b[1] - a[1]];
            let long = run[0].hypot(run[1]).max(1e-9);
            let off = [pos[0] - a[0], pos[1] - a[1]];
            let along = (off[0] * run[0] + off[1] * run[1]) / (long * long);
            let away = (off[0] * run[1] - off[1] * run[0]).abs() / long;
            let gap = match gutter {
                Gutter::Rows(_) => layout.gutter[1],
                Gutter::Panels { .. } => layout.gutter[0],
            };
            let part = match along {
                t if t < END_SHARE => Part::First,
                t if t > 1.0 - END_SHARE => Part::Second,
                _ => Part::Middle,
            };
            let hit = (0.0..=1.0).contains(&along) && away <= (gap / 2.0).max(slack);
            hit.then_some((away, (gutter, part)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, found)| found)
}

/// The page in miniature, with its panels. Dragging a gap's middle resizes
/// the panels beside it, and dragging an end slants it.
fn preview(
    ui: &mut egui::Ui,
    layout: &mut Layout,
    canvas: [usize; 2],
    dragging: &mut Option<GapDrag>,
    chosen: &mut Option<Gutter>,
) {
    let [width, height] = canvas.map(|v| v.max(1) as f32);
    let scale = (260.0 / width).min(340.0 / height);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width * scale, height * scale),
        egui::Sense::drag(),
    );
    #[cfg(test)]
    ui.data_mut(|d| d.insert_temp(egui::Id::new("panels preview"), rect));
    let on_page = |pos: egui::Pos2| {
        let at = (pos - rect.min) / scale;
        [f64::from(at.x), f64::from(at.y)]
    };
    let slack = f64::from(8.0 / scale);
    if response.drag_started() {
        *dragging = response.interact_pointer_pos().and_then(|pos| {
            let from = on_page(pos);
            let (gutter, part) = gutter_at(layout, canvas, from, slack)?;
            Some(GapDrag {
                gutter,
                part,
                from,
                layout: layout.clone(),
            })
        });
        *chosen = dragging.as_ref().map(|drag| drag.gutter);
    }
    if !response.dragged() && !response.drag_started() {
        *dragging = None;
    }
    if let Some(drag) = dragging
        && let Some(pos) = response.interact_pointer_pos()
    {
        let at = on_page(pos);
        let delta = match drag.gutter {
            Gutter::Panels { .. } => at[0] - drag.from[0],
            Gutter::Rows(_) => at[1] - drag.from[1],
        };
        if delta != 0.0 {
            *layout = drag.layout.clone();
            match drag.part {
                Part::Middle => layout.drag(canvas, drag.gutter, delta),
                Part::First => layout.drag_end(canvas, drag.gutter, false, delta),
                Part::Second => layout.drag_end(canvas, drag.gutter, true, delta),
            }
        }
    }
    let held = dragging.as_ref().map(|drag| (drag.gutter, drag.part));
    let hovered = held.or_else(|| {
        response
            .hover_pos()
            .and_then(|pos| gutter_at(layout, canvas, on_page(pos), slack))
    });
    if let Some((gutter, _)) = hovered {
        ui.ctx().set_cursor_icon(match gutter {
            Gutter::Panels { .. } => egui::CursorIcon::ResizeHorizontal,
            Gutter::Rows(_) => egui::CursorIcon::ResizeVertical,
        });
    }
    let painter = ui.painter_at(rect);
    let color = |rgb: [u8; 3]| egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let paper = layout.cover.map_or(egui::Color32::from_gray(235), color);
    painter.rect_filled(rect, 0.0, paper);
    let border = (layout.border as f32 * scale).max(1.0);
    let place = |p: [f64; 2]| rect.min + egui::vec2(p[0] as f32, p[1] as f32) * scale;
    for quad in layout.quads(canvas) {
        let stroke = if layout.border > 0.0 {
            egui::epaint::PathStroke::new(border, color(layout.color)).inside()
        } else {
            egui::epaint::PathStroke::NONE
        };
        painter.add(egui::epaint::PathShape {
            points: quad.map(place).to_vec(),
            closed: true,
            fill: egui::Color32::from_gray(250),
            stroke,
        });
    }
    // Dots mark the ends that slant a gap; the gap in hand shows in full.
    let accent = ui.visuals().selection.bg_fill;
    for (gutter, [a, b]) in layout.gap_lines(canvas) {
        let [a, b] = [place(a), place(b)];
        let grabbed = hovered.filter(|(g, _)| *g == gutter).map(|(_, part)| part);
        let shown = grabbed.is_some() || *chosen == Some(gutter);
        if shown {
            painter.line_segment([a, b], egui::Stroke::new(2.0_f32, accent));
        }
        for (part, t) in [(Part::First, 0.12), (Part::Second, 0.88)] {
            let radius = if grabbed == Some(part) { 5.0 } else { 3.0 };
            let fill = if shown {
                accent
            } else {
                egui::Color32::from_gray(150)
            };
            let ring = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
            painter.circle(a + (b - a) * t, radius, fill, ring);
        }
    }
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
        egui::StrokeKind::Outside,
    );
}

/// The chosen gap's slant as a number, and the ways back to a plain layout.
fn slant_ui(
    ui: &mut egui::Ui,
    layout: &mut Layout,
    canvas: [usize; 2],
    chosen: &mut Option<Gutter>,
) {
    ui.label(
        egui::RichText::new("Drag a gap's middle to resize panels, or an end to slant it")
            .small()
            .weak(),
    );
    // The gap may have gone with its row or panel.
    let gone = |gutter: &Gutter| !layout.gutters(canvas).iter().any(|(g, _)| g == gutter);
    if chosen.as_ref().is_some_and(gone) {
        *chosen = None;
    }
    ui.horizontal(|ui| {
        ui.label("Slant");
        let mut degrees = chosen.map_or(0.0, |gutter| layout.slant(gutter));
        let value = egui::DragValue::new(&mut degrees)
            .range(-MAX_SLANT..=MAX_SLANT)
            .speed(0.25)
            .max_decimals(1)
            .suffix("°");
        let response = ui
            .add_enabled(chosen.is_some(), value)
            .on_hover_text("How far the chosen gap leans; 0° is straight")
            .on_disabled_hover_text("Tap a gap first");
        if response.changed()
            && let Some(gutter) = *chosen
        {
            layout.set_slant(canvas, gutter, degrees);
        }
        if chosen.is_none() {
            ui.weak("Tap a gap to set it");
        }
    });
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!layout.straight(), egui::Button::new("Straighten"))
            .on_hover_text("Make every gap straight again")
            .clicked()
        {
            layout.straighten();
        }
        if ui
            .add_enabled(!layout.even(), egui::Button::new("Even sizes"))
            .on_hover_text("Give every row and panel the same size")
            .clicked()
        {
            layout.make_even();
        }
    });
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
        // Uneven sizes are kept with the layout and reach the layer: the
        // gap after the first of two panels, dragged right, widens it.
        let canvas = [400, 300];
        let layout = app.panels_dialog.layout.as_mut().unwrap();
        layout.columns = vec![2];
        let gap = layout.gutters(canvas)[0].1;
        let middle = [(gap[0] + gap[2]) / 2.0, (gap[1] + gap[3]) / 2.0];
        // A thin gap is found a few pixels to either side.
        let found = gutter_at(layout, canvas, [middle[0] + 15.0, middle[1]], 20.0);
        let gutter = Gutter::Panels { row: 0, after: 0 };
        assert_eq!(found, Some((gutter, Part::Middle)));
        // Its ends slant it.
        for (y, part) in [(gap[1] + 5.0, Part::First), (gap[3] - 5.0, Part::Second)] {
            let found = gutter_at(layout, canvas, [middle[0], y], 1.0);
            assert_eq!(found, Some((gutter, part)));
        }
        assert_eq!(
            gutter_at(layout, canvas, [middle[0] + 15.0, middle[1]], 1.0),
            None
        );
        layout.drag(canvas, Gutter::Panels { row: 0, after: 0 }, 100.0);
        app.add_panels();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        let top = app.doc.layers.last().unwrap();
        // Where the gap used to be is now inside the first panel.
        let x = middle[0] as usize;
        assert_eq!(top.pixels.rgba(150 * 400 + x)[3], 0);
        assert!(!app.panels_dialog.layout.as_ref().unwrap().even());
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        // A slanted gap reaches the layer too: panels show art where a
        // straight gap would be, and the gap covers where they were.
        let layout = app.panels_dialog.layout.as_mut().unwrap();
        layout.make_even();
        layout.drag_end(canvas, gutter, false, 60.0);
        layout.drag_end(canvas, gutter, true, -60.0);
        assert!(!layout.straight());
        app.add_panels();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        let top = app.doc.layers.last().unwrap();
        let at = |x: usize, y: usize| top.pixels.rgba(y * 400 + x);
        assert_eq!(at(200, 40)[3], 0);
        assert_eq!(at(200, 260)[3], 0);
        assert_eq!(at(200, 150), [255; 4]);
        let lean = |y: f64| (200.0 + 60.0 * (150.0 - y) / 132.0) as usize;
        assert_eq!(at(lean(40.0), 40), [255; 4]);
        assert_eq!(at(lean(260.0), 260), [255; 4]);
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        assert_eq!(app.doc.layers.len(), layers);
        // With folders, a stroke across the whole page stays in its panel.
        let layout = app.panels_dialog.layout.as_mut().unwrap();
        *layout = Layout::for_canvas(canvas);
        layout.columns = vec![2];
        layout.cover = None;
        layout.folders = true;
        app.add_panels();
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        assert_eq!(app.doc.layers.len(), layers + 5);
        assert_eq!(app.doc.layers[app.doc.active].name, "Panel 1 art");
        let before = app.doc.composite();
        app.color = [255, 0, 0];
        app.fill_canvas(300, 150);
        crate::workflow_tests::finish_jobs(&mut app);
        app.flush_render_queue();
        let after = app.doc.composite();
        let at = |image: &[u8], x: usize| -> [u8; 4] {
            image[(150 * 400 + x) * 4..][..4].try_into().unwrap()
        };
        assert_eq!(at(&after, 100), [255, 0, 0, 255]);
        assert_eq!(at(&after, 300), at(&before, 300));
        app.undo();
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
