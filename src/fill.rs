//! App side of `fill`: the parts that need the window, the app state or
//! app-only modules. The engine part is `dudel_core::fill`, re-exported
//! here so `crate::fill::…` paths keep working.
use crate::{Dudel, egui};
pub(crate) use dudel_core::fill::*;

/// A press with the Fill tool on a flats layer, in canvas pixels. Lifted in
/// place it fills as usual; dragged to another flat it gives that one the
/// color of the flat it began on.
#[derive(Clone, Copy)]
pub(crate) struct FlatDrag {
    from: [f32; 2],
    to: [f32; 2],
}

/// How far a press travels, in screen points, before it is a drag.
const FLAT_DRAG: f32 = 10.0;

fn pixel(at: [f32; 2]) -> [usize; 2] {
    at.map(|v| v.floor().max(0.0) as usize)
}

impl Dudel {
    /// The selected flats layer, when the Fill tool would paint on it.
    fn flats_layer(&self) -> Option<&crate::document::Layer> {
        if !self.input_stroke_target().is_raster() {
            return None;
        }
        let layer = self.doc.layers.get(self.input_layer()?)?;
        dudel_core::flats::is_flats(layer).then_some(layer)
    }
    /// Hold a press on a flats layer until it lifts; false on other layers,
    /// which fill at once.
    pub(crate) fn start_flat_drag(&mut self, at: [f32; 2]) -> bool {
        if self.flats_layer().is_none() {
            return false;
        }
        self.flat_drag = Some(FlatDrag { from: at, to: at });
        true
    }
    /// The colors where a drag began and where it is now, once it has gone
    /// far enough to join two different areas.
    fn flat_drag_colors(&self) -> Option<[[u8; 4]; 2]> {
        let FlatDrag { from, to } = self.flat_drag?;
        if (to[0] - from[0]).hypot(to[1] - from[1]) * self.zoom < FLAT_DRAG {
            return None;
        }
        let layer = self.flats_layer()?;
        let [width, height] = [self.doc.width, self.doc.height];
        let colors = [from, to].map(|at| {
            let [x, y] = pixel(at);
            layer
                .pixels
                .rgba(y.min(height - 1) * width + x.min(width - 1))
        });
        (colors[0] != colors[1]).then_some(colors)
    }
    pub(crate) fn flat_drag_packet(&mut self, at: [f32; 2], end: bool, inside: bool) {
        let Some(drag) = &mut self.flat_drag else {
            return;
        };
        drag.to = at;
        if !end {
            return;
        }
        let FlatDrag { from, to } = *drag;
        let colors = self.flat_drag_colors();
        self.flat_drag = None;
        if !inside {
            self.status = "Lift over a flat to merge it".into();
        } else if colors.is_none() {
            let [x, y] = pixel(from);
            self.fill_canvas(x, y);
        } else if let Some(target) = self.input_target() {
            self.dispatch_document_edit(
                crate::document_edits::Edit::MergeFlats {
                    target,
                    from: pixel(from),
                    to: pixel(to),
                },
                "Merged the flats",
                "No flats merged",
            );
        }
        self.finish_painted_stroke();
    }
    /// The drag from one flat to another, with the color it carries.
    pub(crate) fn paint_flat_drag(&self, painter: &egui::Painter, view: crate::view::View) {
        let (Some(drag), Some([[r, g, b, a], _])) = (self.flat_drag, self.flat_drag_colors())
        else {
            return;
        };
        if a == 0 {
            return;
        }
        let [from, to] = [drag.from, drag.to].map(|[x, y]| view.to_screen(egui::pos2(x, y)));
        for (width, color) in [
            (4.0_f32, egui::Color32::from_black_alpha(160)),
            (2.0_f32, egui::Color32::WHITE),
        ] {
            painter.line_segment([from, to], egui::Stroke::new(width, color));
            painter.circle_stroke(to, 11.0, egui::Stroke::new(width, color));
        }
        painter.circle_filled(to, 10.0, egui::Color32::from_rgb(r, g, b));
    }
    pub(crate) fn fill_edge_options_ui(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(self.input_stroke_target().is_raster(), |ui| {
            ui.checkbox(&mut self.fill_options.fill_edges, "Fill to edges")
                .on_hover_text("Fill beneath soft outlines without a pale seam. Follows up to 16 pixels of soft edging, stopping when the boundary fades toward another region. Applies to artwork, not mask coverage.");
            let lines = self.doc.layers.iter().any(|layer| layer.vector.is_some());
            ui.add_enabled_ui(lines, |ui| {
                ui.checkbox(&mut self.fill_options.line_centres, "Stop at line centres")
                    .on_hover_text("Vector lines stop the fill at their middles, so color runs under them with no gap. Uses every shown vector layer, or only the chosen one when the reference is a vector layer.");
            });
        });
        ui.add(egui::Slider::new(&mut self.fill_options.close_gap, 0..=8).text("Close gaps (px)"))
            .on_hover_text("Closes small breaks in outlines. Larger values can skip narrow areas.");
        ui.add(egui::Slider::new(&mut self.fill_options.expand, -16..=16).text("Expand (px)"))
            .on_hover_text("Grow the fill under outlines, or use negative values to shrink. Stays inside the selection.");
    }
    pub(crate) fn fill_canvas(&mut self, x: usize, y: usize) {
        if self.canvas_edit_ticket.is_some() {
            self.status = "Wait for the canvas bounds change to finish".into();
            return;
        }
        if let crate::paint_target::Target::Mask(id) = self.input_stroke_target() {
            self.edit_canvas_mask(crate::layer_mask_edits::Command::Fill {
                id,
                request: Request {
                    point: [x, y],
                    color: self.paint_color(),
                    opacity: self.brush.opacity,
                    tolerance: self.fill_tolerance,
                    source: self.fill_source,
                    options: self.fill_options,
                },
            });
            return;
        }
        let Some(target) = self.input_target() else {
            self.status = "Selected layer no longer exists".into();
            return;
        };
        self.close_input_gestures();
        let edit = crate::document_edits::Edit::FillTarget {
            target,
            source: self.fill_source,
            point: [x, y],
            color: self.color,
            opacity: self.brush.opacity,
            tolerance: self.fill_tolerance,
            options: self.fill_options,
        };
        match self.render_queue.edit(edit) {
            Ok(ticket) => {
                self.edit_feedback.insert(
                    ticket,
                    crate::render_controller::EditFeedback {
                        changed: "Filled connected area",
                        unchanged: "Fill made no changes",
                    },
                );
                self.status = "Fill queued".into();
                self.note_recent_color();
            }
            Err(error) => self.status = error,
        }
    }
    /// Why "Make flats" can't run on the selected layer, if it can't.
    pub(crate) fn flats_blocker(&self, from: dudel_core::flats::Lines) -> Option<&'static str> {
        if from == dudel_core::flats::Lines::Visible {
            // Any layer will do: the flats go under the lowest lines.
            return if self.doc.animation.is_some() {
                Some(dudel_core::flats::VISIBLE_ANIMATION_BLOCKER)
            } else if !self.doc.has_room(1, 1) {
                Some("Layer limit reached")
            } else {
                None
            };
        }
        let layer = self.input_layer().and_then(|i| self.doc.layers.get(i))?;
        if layer.folder || layer.adjustment.is_some() {
            Some("Select the layer with the line art")
        } else if self.doc.animation.is_some() && layer.depth == 0 {
            Some(dudel_core::flats::ANIMATION_BLOCKER)
        } else if !self.doc.has_room(1, 1) {
            Some("Layer limit reached")
        } else {
            None
        }
    }
    /// Fill every closed area of the line art with its own color, on a new
    /// layer under the selected one. The lines are that layer's, or whatever
    /// shows dark. Uses the fill tool's gap closing.
    pub(crate) fn make_flats(&mut self, from: dudel_core::flats::Lines) {
        let target = match from {
            dudel_core::flats::Lines::Layer => self.input_target(),
            dudel_core::flats::Lines::Visible => self.doc.layers.first().map(|l| l.id),
        };
        let Some(lines) = target else {
            self.status = "Select the layer with the line art".into();
            return;
        };
        if let Some(blocker) = self.flats_blocker(from) {
            self.status = blocker.into();
            return;
        }
        self.finish_layer_rename(true);
        self.close_input_gestures();
        self.dispatch_document_edit(
            crate::document_edits::Edit::Flats {
                lines,
                layer: crate::document::LayerId::new(),
                close_gap: self.fill_options.close_gap,
                from,
            },
            match (
                self.doc.selection.is_some() || self.doc.selection_mask.is_some(),
                from,
            ) {
                (true, _) => "Made flats inside the selection: fill one to recolor it, or drag between two to merge them",
                (false, dudel_core::flats::Lines::Visible) => {
                    "Made flats from the visible lines, under the lowest layer with lines: fill one to recolor it, or drag between two to merge them"
                }
                (false, dudel_core::flats::Lines::Layer) => {
                    "Made flats under the line art: fill one to recolor it, or drag between two to merge them"
                }
            },
            "No flats made",
        );
    }
    pub(crate) fn fill_source_ui(&mut self, ui: &mut egui::Ui) {
        if self.render_queue.has_background_edit() && ui.button("Cancel background edit").clicked()
        {
            self.render_queue.cancel_background_edit();
            self.status = "Canceling background edit".into();
        }
        let active_label = if self.input_stroke_target().is_raster() {
            "Active layer"
        } else {
            "Active mask"
        };
        let label = match self.fill_source {
            Source::Active => active_label,
            Source::Visible => "Visible layers",
            Source::Layer(id) => self
                .doc
                .layers
                .iter()
                .find(|layer| layer.id == id)
                .map_or("Missing reference layer", |layer| layer.name.as_str()),
        };
        egui::ComboBox::from_id_salt("fill reference")
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.fill_source, Source::Active, active_label);
                ui.selectable_value(&mut self.fill_source, Source::Visible, "Visible layers");
                ui.separator();
                for layer in self.doc.layers.iter().rev().filter(|layer| !layer.folder) {
                    ui.selectable_value(
                        &mut self.fill_source,
                        Source::Layer(layer.id),
                        &layer.name,
                    );
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dudel, document::LayerId};
    use crate::{document::Document, document_edits::Edit};

    fn line_art() -> Document {
        let mut doc = Document::new(5, 3);
        doc.add_layer();
        for y in 0..3 {
            doc.layers[1]
                .pixels
                .writer()
                .rgba_mut(y * 5 + 2)
                .copy_from_slice(&[0, 0, 0, 255]);
        }
        doc.active = 0;
        doc
    }

    #[test]
    fn dragging_between_flats_merges_them_and_a_press_still_fills() {
        let mut app = Dudel {
            doc: Document::new(40, 20),
            zoom: 1.0,
            ..Default::default()
        };
        let halves: Vec<u8> = (0..800)
            .flat_map(|i| match i % 40 {
                0..18 => [200, 40, 40, 255],
                18..36 => [40, 40, 200, 255],
                _ => [0; 4],
            })
            .collect();
        app.doc.layers[0].pixels = halves.clone().into();
        app.select_tool(crate::tools::Tool::Fill);
        // An ordinary layer fills at once.
        assert!(!app.start_flat_drag([5.5, 5.5]));
        app.doc.layers[0].name = "Flats 2".into();
        let at = |app: &Dudel, x: usize| app.doc.layers[0].pixels.rgba(5 * 40 + x);
        let drag = |app: &mut Dudel, from: f32, to: f32, inside| {
            assert!(app.start_flat_drag([from, 5.5]));
            app.flat_drag_packet([to, 5.5], false, inside);
            app.flat_drag_packet([to, 5.5], true, inside);
            assert!(app.flat_drag.is_none());
            crate::workflow_tests::finish_jobs(app);
            app.flush_render_queue();
        };
        drag(&mut app, 5.5, 25.5, true);
        assert_eq!(at(&app, 30), [200, 40, 40, 255]);
        assert_eq!(at(&app, 38), [0; 4]);
        // One undo step.
        app.undo();
        assert!(app.doc.layers[0].pixels == halves);
        assert!(!app.history.can_undo());
        // Lifting off the canvas, or starting on nothing, changes nothing.
        drag(&mut app, 5.5, 60.0, false);
        drag(&mut app, 38.5, 5.5, true);
        assert!(app.doc.layers[0].pixels == halves);
        // A press that hardly moves over an edge is a press: it fills with
        // the brush color where it began.
        app.color = [9, 99, 9];
        app.brush.opacity = 1.0;
        app.fill_tolerance = 0;
        drag(&mut app, 16.5, 20.5, true);
        assert_eq!(at(&app, 5), [9, 99, 9, 255]);
        assert_eq!(at(&app, 30), [40, 40, 200, 255]);
    }

    #[test]
    fn invalid_reference_target_and_opacity_are_atomic_and_preserve_redo() {
        let doc = line_art();
        let target = doc.layers[0].id;
        for (captured, source, opacity) in [
            (target, Source::Layer(crate::document::LayerId::new()), 1.0),
            (doc.layers[1].id, Source::Active, 1.0),
            (target, Source::Active, f32::NAN),
        ] {
            assert!(
                Edit::FillTarget {
                    target: captured,
                    source,
                    point: [0, 0],
                    color: [17, 83, 201],
                    opacity,
                    tolerance: 0,
                    options: crate::fill::Options::default(),
                }
                .prepare(&doc)
                .is_err()
            );
            assert!(doc.layers[0].pixels.iter().all(|byte| *byte == 0));
        }
        let mut app = Dudel {
            doc,
            ..Default::default()
        };
        app.set_canvas_property(target, crate::document_edits::Property::Opacity(0.5));
        app.undo();
        app.render_queue.edit(Edit::SelectLayer(0)).unwrap();
        app.fill_source = Source::Layer(crate::document::LayerId::new());
        app.fill_canvas(0, 0);
        app.flush_render_queue();
        assert!(app.status.contains("reference layer no longer exists"));
        assert!(app.history.can_redo() && !app.history.can_undo());
        assert!(app.doc.layers[0].pixels.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn queued_reference_paint_then_fill_uses_completed_pixels_and_separate_undo() {
        use crate::{
            stroke::Sample,
            stroke_buffer::{Settings, StrokeBuffer},
        };
        let mut app = Dudel {
            doc: Document::new(13, 7),
            ..Default::default()
        };
        app.doc.add_layer();
        let line_id = app.doc.layers[1].id;
        let settings = Settings {
            target: crate::paint_target::Target::Raster,
            brush: crate::brush::Brush {
                size: 1.0,
                pressure_size: false,
                tip: crate::brush::Tip::Square,
                hardness: 1.0,
                flow: 1.0,
                ..Default::default()
            },
            color: [0; 3],
            secondary: [0; 3],
            erase: false,
            layer: 1,
            symmetry: Default::default(),
        };
        let points: Vec<_> = (0..7)
            .map(|y| Sample {
                x: 6.5,
                y: y as f32 + 0.5,
                pressure: 1.0,
                distance: y as f64,
                ..Default::default()
            })
            .collect();
        let mut expected = app.doc.clone();
        let mut buffer = StrokeBuffer::default();
        for &point in &points {
            buffer.paint(&mut expected, point, &settings);
        }
        buffer.finish_tail(&mut expected, &settings);
        let line = expected.layers[1].pixels.clone();
        assert!((0..7).all(|y| line.rgba(y * 13 + 6)[3] == 255));
        assert!(app.begin_canvas_stroke(settings));
        app.deliver_canvas_dabs(points);
        assert!(app.select_layer_target(0));
        app.fill_source = Source::Layer(line_id);
        app.color = [17, 83, 201];
        app.brush.opacity = 1.0;
        app.fill_tolerance = 0;
        app.fill_canvas(0, 3);
        assert!(app.doc.layers[1].pixels.iter().all(|byte| *byte == 0));
        app.flush_render_queue();
        assert_eq!(app.doc.layers[1].pixels, line);
        for y in 0..7 {
            for x in 0..13 {
                assert_eq!(
                    app.doc.layers[0].pixels.rgba(y * 13 + x),
                    if x < 6 { [17, 83, 201, 255] } else { [0; 4] }
                );
            }
        }
        app.undo();
        assert!(app.doc.layers[0].pixels.iter().all(|byte| *byte == 0));
        assert_eq!(app.doc.layers[1].pixels, line);
        app.undo();
        assert!(app.doc.layers[1].pixels.iter().all(|byte| *byte == 0));
        assert!(!app.history.can_undo());
    }

    #[test]
    fn folder_references_reject_and_document_replacement_resets_session_layer_reference() {
        let mut doc = Document::new(5, 3);
        doc.group_active().unwrap();
        doc.active = 0;
        let folder = Source::Layer(doc.layers[1].id);
        assert!(doc.fill_using(0, 0, [17, 83, 201], 1.0, 0, folder).is_err());
        assert!(
            doc.fill_using(0, 0, [17, 83, 201], 0.0, 0, Source::Layer(LayerId::new()))
                .is_err()
        );
        assert!(doc.layers[0].pixels.iter().all(|byte| *byte == 0));
        let mut app = Dudel {
            fill_source: Source::Layer(doc.layers[0].id),
            doc,
            ..Default::default()
        };
        app.apply_action(crate::document_actions::Action::New(5, 3, 300.0));
        assert_eq!(app.fill_source, Source::Active);
        app.fill_source = Source::Visible;
        app.apply_action(crate::document_actions::Action::New(5, 3, 300.0));
        assert_eq!(app.fill_source, Source::Visible);
    }

    #[test]
    fn saved_worker_fill_excludes_later_fill_and_keeps_two_undo_states() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("worker-fill.dudel");
        let mut app = Dudel {
            doc: Document::new(75, 73),
            path: Some(path.clone()),
            color: [17, 83, 201],
            ..Default::default()
        };
        app.brush.opacity = 1.0;
        app.fill_canvas(0, 0);
        assert!(app.doc.layers[0].pixels.iter().all(|byte| *byte == 0));
        app.save(false);
        assert!(app.queued_save.is_some() && app.save_job.is_none());
        app.color = [201, 17, 83];
        app.fill_canvas(0, 0);
        app.flush_render_queue();
        assert!(
            app.doc.layers[0]
                .pixels
                .chunks_exact(4)
                .all(|rgba| rgba == [201, 17, 83, 255])
        );
        let job = app.save_job.take().unwrap();
        assert_ne!(job.revision, app.revision);
        job.worker.join().unwrap().unwrap();
        assert!(
            crate::storage::load_project(&path).unwrap().layers[0]
                .pixels
                .chunks_exact(4)
                .all(|rgba| rgba == [17, 83, 201, 255])
        );
        assert!(app.modified);
        app.undo();
        assert!(
            app.doc.layers[0]
                .pixels
                .chunks_exact(4)
                .all(|rgba| rgba == [17, 83, 201, 255])
        );
        app.undo();
        assert!(app.doc.layers[0].pixels.iter().all(|byte| *byte == 0));
        assert!(!app.history.can_undo());
    }
}
