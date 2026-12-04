//! 3D layers on the canvas: the Pointer turns, moves and zooms the active
//! 3D layer's model, with a quick preview in the layer's place while the pen
//! moves, and its view, light and look are set in the Pointer's panel. Each
//! finished change is one `Edit::SetModel`, drawn in full by the queue.
use crate::{
    Dudel,
    background::{self, Handle},
    document::{Document, LayerId},
    document_edits::Edit,
    egui,
    mesh_render::{Camera, Shading},
    model_layer::View,
    pixels::Pixels,
    tools::Tool,
};

/// Preview pixels while dragging: about this many, scaled up to the canvas.
const PREVIEW_PIXELS: usize = 1_000_000;

/// What a drag on a 3D layer changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Turn,
    Move,
    Zoom,
}

/// A 3D layer whose view is being changed on the canvas.
pub(crate) struct ModelTurn {
    id: LayerId,
    /// Where the drag began, on screen and on the canvas.
    from: egui::Pos2,
    from_doc: [f32; 2],
    start: View,
    view: View,
    grab: Grab,
    dragging: bool,
    /// Changed from the panel's sliders, not on the canvas.
    panel: bool,
    /// A preview being drawn, and the view it is of.
    job: Option<(View, Handle<Result<Pixels, String>>)>,
    /// The latest preview, shown in the layer's place until the layer has
    /// been drawn at this view.
    shown: Option<(View, Pixels)>,
}

impl Dudel {
    /// The active layer, when it is a 3D layer.
    pub(crate) fn active_model_layer(&self) -> Option<usize> {
        self.input_layer()
            .filter(|&i| self.doc.layers.get(i).is_some_and(|l| l.model.is_some()))
    }

    /// Whether a Pointer press at this canvas point takes hold of the active
    /// 3D layer (turning it) rather than panning the canvas.
    pub(crate) fn pointer_grabs_model(&self, at: egui::Pos2) -> bool {
        self.tool == Tool::Pointer
            && self.picked_lines().is_empty()
            && at.x >= 0.0
            && at.y >= 0.0
            && at.x < self.doc.width as f32
            && at.y < self.doc.height as f32
            && self
                .active_model_layer()
                .is_some_and(|i| self.doc.shown(i) && !self.doc.layers[i].locked)
    }

    /// A drag on the canvas is turning, moving or zooming a 3D layer.
    pub(crate) fn model_turn_dragging(&self) -> bool {
        self.model_turn
            .as_ref()
            .is_some_and(|t| t.dragging && !t.panel)
    }

    /// The Pointer's pen input on the active 3D layer. True when it is used.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn model_layer_packet(
        &mut self,
        pos: egui::Pos2,
        at: egui::Pos2,
        start: bool,
        end: bool,
        on_canvas: bool,
        shift: bool,
        command: bool,
        panning: bool,
    ) -> bool {
        if start {
            if self.tool != Tool::Pointer
                || panning
                || !on_canvas
                || !self.picked_lines().is_empty()
            {
                return false;
            }
            let Some(index) = self.active_model_layer() else {
                return false;
            };
            let layer = &self.doc.layers[index];
            if layer.locked {
                // A locked view stays put: the Pointer pans the canvas.
                return false;
            }
            if !self.doc.shown(index) {
                self.status = "Show the 3D layer to change its view".into();
                return true;
            }
            let view = layer.model.as_ref().unwrap().view;
            let grab = if command {
                Grab::Zoom
            } else if shift {
                Grab::Move
            } else {
                Grab::Turn
            };
            let shown = self
                .model_turn
                .take()
                .filter(|turn| turn.id == layer.id)
                .and_then(|turn| turn.shown);
            self.model_turn = Some(ModelTurn {
                id: layer.id,
                from: pos,
                from_doc: [at.x, at.y],
                start: view,
                view,
                grab,
                dragging: true,
                panel: false,
                job: None,
                shown,
            });
            self.status = match grab {
                Grab::Turn => "Turning the model (Shift: move it, Ctrl: zoom)",
                Grab::Move => "Moving the model",
                Grab::Zoom => "Zooming on the model",
            }
            .into();
            return true;
        }
        let size = [self.doc.width, self.doc.height];
        let Some(turn) = self.model_turn.as_mut().filter(|t| t.dragging && !t.panel) else {
            return false;
        };
        let by = pos - turn.from;
        let mut view = turn.start;
        match turn.grab {
            Grab::Turn => {
                // Across the shorter side of the canvas on screen is half a turn.
                let side = (size[0].min(size[1]) as f32 * self.zoom).max(1.0);
                let rate = std::f32::consts::PI / side;
                view.camera.orbit([by.x * rate, by.y * rate]);
            }
            Grab::Move => {
                let moved = [at.x - turn.from_doc[0], at.y - turn.from_doc[1]];
                view.camera.pan(moved, size);
            }
            // Right or up zooms in, as the canvas's own zoom drag does.
            Grab::Zoom => view.camera.zoom(((by.x - by.y) * 0.006).exp()),
        }
        turn.view = view;
        if end {
            turn.dragging = false;
            let (id, start) = (turn.id, turn.start);
            if view != start {
                self.set_model_view(id, view, "Changed the 3D layer's view");
            } else {
                self.status = "3D layer selected".into();
            }
        }
        true
    }

    /// A lost contact puts the view back where the drag began.
    pub(crate) fn cancel_model_turn(&mut self) {
        if self.model_turn.as_ref().is_some_and(|t| t.dragging) {
            self.model_turn = None;
            self.dirty = true;
        }
    }

    /// Give a 3D layer a view, drawn in full by the queue as one step.
    pub(crate) fn set_model_view(&mut self, id: LayerId, view: View, done: &'static str) {
        self.close_input_gestures();
        self.dispatch_document_edit(
            Edit::SetModel { target: id, view },
            done,
            "The 3D layer already looks like that",
        );
    }

    /// A perspective ruler matching a 3D layer's view.
    fn add_model_layer_ruler(&mut self, view: &View) {
        if self.rulers.len() >= crate::rulers::MAX_RULERS {
            self.status = format!("At most {} rulers", crate::rulers::MAX_RULERS);
            return;
        }
        let size = [self.doc.width, self.doc.height];
        match view.camera.ruler(size).filter(crate::rulers::Ruler::usable) {
            Some(ruler) => {
                self.push_ruler(ruler);
                self.snapping = true;
                self.status = "Strokes now follow the 3D layer's perspective".into();
            }
            None => self.status = "This view has no vanishing points".into(),
        }
    }

    /// Takes finished previews and starts the next one the drag wants.
    pub(crate) fn poll_model_turn(&mut self, ctx: &egui::Context) {
        let Some(turn) = &mut self.model_turn else {
            return;
        };
        let Some(index) = self.doc.layers.iter().position(|l| l.id == turn.id) else {
            self.model_turn = None;
            self.dirty = true;
            return;
        };
        let layer = &self.doc.layers[index];
        let Some(record) = &layer.model else {
            self.model_turn = None;
            self.dirty = true;
            return;
        };
        if turn.job.as_ref().is_some_and(|(_, job)| job.is_finished())
            && let Some((view, job)) = turn.job.take()
            && let Ok(Ok(pixels)) = job.join()
        {
            turn.shown = Some((view, pixels));
            self.dirty = true;
        }
        // Drawn in full at the view the drag ended on: the preview has done
        // its work.
        if !turn.dragging && record.view == turn.view && turn.job.is_none() {
            self.model_turn = None;
            self.dirty = true;
            return;
        }
        let shown = turn.shown.as_ref().map(|(view, _)| *view);
        if turn.job.is_none() && shown != Some(turn.view) && turn.view != record.view {
            let Some(stored) = self.doc.models.get(&record.model).cloned() else {
                return;
            };
            let (view, size, repaint) = (turn.view, [self.doc.width, self.doc.height], ctx.clone());
            turn.job = Some((
                view,
                background::spawn(move || {
                    let pixels = preview(&stored.mesh, &view, size);
                    repaint.request_repaint();
                    pixels
                }),
            ));
        }
        if turn.job.is_some() || turn.dragging {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// The document as the canvas shows it while a 3D layer is turned: the
    /// preview in the layer's place.
    pub(crate) fn model_turn_display(&self, base: &Document) -> Option<Document> {
        let turn = self.model_turn.as_ref()?;
        let (view, pixels) = turn.shown.as_ref()?;
        let index = base.layers.iter().position(|l| l.id == turn.id)?;
        if base.layers[index]
            .model
            .as_ref()
            .is_some_and(|m| m.view == *view)
        {
            return None;
        }
        let mut doc = base.clone();
        doc.layers[index].pixels = pixels.clone();
        Some(doc)
    }

    /// The Pointer panel's section for the active 3D layer.
    pub(crate) fn model_layer_panel_ui(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.active_model_layer() else {
            return;
        };
        let layer = &self.doc.layers[index];
        let (id, locked) = (layer.id, layer.locked);
        let record = layer.model.clone().unwrap();
        let shown = self
            .model_turn
            .as_ref()
            .filter(|t| t.id == id)
            .map_or(record.view, |t| t.view);
        let mut view = shown;
        ui.label(egui::RichText::new("3D layer").strong());
        ui.label(
            egui::RichText::new(
                "Drag on the canvas to turn the model, Shift + drag to move it, \
                 Ctrl + drag to zoom. Space + drag pans the canvas.",
            )
            .small()
            .weak(),
        );
        // Space pans the canvas: it never presses a control here that kept
        // the keyboard focus (Front or Reset would turn the model).
        let space = ui.input(|i| {
            i.key_down(egui::Key::Space)
                || i.key_pressed(egui::Key::Space)
                || i.key_released(egui::Key::Space)
        });
        let mut lock = locked;
        if ui
            .checkbox(&mut lock, "Lock view")
            .on_hover_text(
                "Keeps the model where it is: drags on the canvas pan instead of                  turning it. The same as locking the layer.",
            )
            .clicked()
            && !space
        {
            self.set_canvas_property(id, crate::document_edits::Property::Locked(lock));
        }
        // A slider being dragged shows a preview; the change is one step
        // when it is let go.
        let mut sliding = false;
        ui.add_enabled_ui(!locked, |ui| {
            egui::ComboBox::from_label("Shading")
                .selected_text(view.shading.name())
                .show_ui(ui, |ui| {
                    for shading in Shading::ALL {
                        ui.selectable_value(&mut view.shading, shading, shading.name());
                    }
                });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut view.clay, false, "Own colors")
                    .on_hover_text("The model's own colors and textures");
                ui.selectable_value(&mut view.clay, true, "Clay")
                    .on_hover_text("Plain light gray, to judge form and light");
            });
            let mut degrees = view.light.map(f32::to_degrees);
            let was = degrees;
            let around = ui.add(
                egui::Slider::new(&mut degrees[0], 0.0..=359.0)
                    .custom_formatter(|v, _| format!("{v:.0}"))
                    .suffix("°")
                    .text("Light around"),
            );
            let height = ui.add(
                egui::Slider::new(&mut degrees[1], -89.0..=89.0)
                    .custom_formatter(|v, _| format!("{v:.0}"))
                    .suffix("°")
                    .text("Light height"),
            );
            if used(&around, was[0], degrees[0]) || used(&height, was[1], degrees[1]) {
                view.light = degrees.map(f32::to_radians);
            }
            let mut field = view.camera.field.to_degrees();
            let field_was = field;
            let wide = ui
                .add(
                    egui::Slider::new(&mut field, 10.0..=100.0)
                        .custom_formatter(|v, _| format!("{v:.0}"))
                        .suffix("°")
                        .text("Field of view"),
                )
                .on_hover_text("Wide for strong perspective, narrow for a flatter look");
            if used(&wide, field_was, field) {
                // Keep the model the same size on the canvas.
                let field = field.to_radians();
                let ratio = (view.camera.field / 2.0).tan() / (field / 2.0).tan();
                view.camera.distance = (view.camera.distance * ratio).clamp(0.05, 40.0);
                view.camera.field = field;
            }
            sliding = [&around, &height, &wide].iter().any(|r| r.dragged());
            ui.checkbox(&mut view.camera.flat, "No perspective")
                .on_hover_text("Parallel lines stay parallel");
            ui.checkbox(&mut view.sharp, "Whole texture pixels")
                .on_hover_text("For pixel art textures");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Front")
                    .on_hover_text("Look at the model from the front")
                    .clicked()
                {
                    view.camera.yaw = 0.0;
                    view.camera.pitch = 0.0;
                }
                if ui
                    .button("Frame")
                    .on_hover_text("Center the model and fit it in the canvas")
                    .clicked()
                {
                    view.camera.target = [0.0; 3];
                    view.camera.distance = Camera::default().distance;
                }
                if ui
                    .button("Reset")
                    .on_hover_text("The view a new 3D layer starts with")
                    .clicked()
                {
                    view = View::default();
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Open in 3D window")
                .on_hover_text("Shows this model and view in the 3D model window")
                .clicked()
                && !space
            {
                self.open_model_layer_in_window(index);
            }
            if ui
                .add_enabled(!shown.camera.flat, egui::Button::new("Perspective ruler"))
                .on_hover_text(
                    "A perspective ruler with this view's vanishing points, so lines \
                     you draw around the model share its perspective",
                )
                .on_disabled_hover_text("Needs perspective: turn off No perspective")
                .clicked()
                && !space
            {
                self.add_model_layer_ruler(&shown);
            }
            if ui
                .button("Rasterize")
                .on_hover_text("Keep the pixels as a plain layer you can paint on")
                .clicked()
                && !space
            {
                self.rasterize_layer();
            }
        });
        if locked {
            return;
        }
        if space {
            view = shown;
        }
        if sliding {
            if view != shown {
                self.preview_model_view(id, record.view, view);
            }
        } else if let Some(turn) = self
            .model_turn
            .as_mut()
            .filter(|t| t.id == id && t.dragging && t.panel)
        {
            // Let go: the slider's last value, as one step.
            turn.dragging = false;
            let view = if view != shown { view } else { turn.view };
            turn.view = view;
            if view != record.view {
                self.set_model_view(id, view, "Changed the 3D layer");
            }
        } else if view != shown {
            self.set_model_view(id, view, "Changed the 3D layer");
        }
    }

    /// Shows a 3D layer at `view` as a preview while a slider is dragged.
    fn preview_model_view(&mut self, id: LayerId, start: View, view: View) {
        match &mut self.model_turn {
            Some(turn) if turn.id == id && turn.panel => turn.view = view,
            _ => {
                let shown = self
                    .model_turn
                    .take()
                    .filter(|t| t.id == id)
                    .and_then(|t| t.shown);
                self.model_turn = Some(ModelTurn {
                    id,
                    from: egui::Pos2::ZERO,
                    from_doc: [0.0; 2],
                    start,
                    view,
                    grab: Grab::Turn,
                    dragging: true,
                    panel: true,
                    job: None,
                    shown,
                });
            }
        }
    }
}

/// A slider the artist moved, from `was` to `now` degrees. Showing one, or
/// leaving its number box, writes back the rounded number it shows: no
/// reason to change the layer, so a typed number counts only when it differs
/// by more than that rounding.
fn used(response: &egui::Response, was: f32, now: f32) -> bool {
    response.changed()
        && (response.dragged()
            || response.drag_stopped()
            || ((response.clicked() || response.has_focus() || response.lost_focus())
                && (now - was).abs() >= 0.5))
}

/// The model at `view`, drawn small and scaled up to the canvas, for a quick
/// preview while dragging.
fn preview(mesh: &crate::mesh::Mesh, view: &View, size: [usize; 2]) -> Result<Pixels, String> {
    let step = ((size[0] * size[1]) as f64 / PREVIEW_PIXELS as f64)
        .sqrt()
        .ceil()
        .max(1.0) as usize;
    let small = [size[0].div_ceil(step), size[1].div_ceil(step)];
    let rgba = crate::mesh_render::render(
        mesh,
        // The framing follows the picture's shorter side, so a smaller
        // picture shows the same view.
        &view.camera,
        &view.look(),
        small,
        1,
        &|| Ok(()),
    )?;
    if step == 1 {
        let mut pixels = Pixels::sparse(size[0], size[1]);
        pixels
            .writer()
            .write_region(size[0], [0, 0, size[0], size[1]], &rgba);
        return Ok(pixels);
    }
    let mut pixels = Pixels::sparse(size[0], size[1]);
    let mut row = vec![0u8; size[0] * 4];
    let mut writer = pixels.writer();
    for y in 0..size[1] {
        let from = &rgba[(y / step).min(small[1] - 1) * small[0] * 4..][..small[0] * 4];
        if from.chunks_exact(4).all(|p| p[3] == 0) {
            continue;
        }
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let at = (x / step).min(small[0] - 1) * 4;
            out.copy_from_slice(&from[at..at + 4]);
        }
        writer.write_region(size[0], [0, y, size[0], y + 1], &row);
    }
    Ok(pixels)
}

impl Dudel {
    /// Screenshots: a 3D layer under a sketch, with the Pointer's controls.
    pub(crate) fn model_layer_capture_fixture(&mut self) {
        let mut ball = crate::mesh::sphere(40);
        ball.materials[0].color = [120, 170, 220];
        let stored = crate::model_layer::StoredModel::new("Ball", std::sync::Arc::new(ball))
            .expect("the ball can be kept");
        let key = stored.key.clone();
        self.doc
            .models
            .insert(key.clone(), std::sync::Arc::new(stored));
        if self.doc.insert_layer_above().is_err() {
            return;
        }
        let index = self.doc.active;
        self.doc.layers[index].name = "Ball".into();
        let mut view = View {
            shading: Shading::Toon,
            ..View::default()
        };
        view.camera.yaw = 0.5;
        view.camera.pitch = 0.35;
        view.light = [1.1, 0.7];
        let layer = crate::model_layer::ModelLayer { model: key, view };
        if crate::model_layer::set(&mut self.doc, index, layer, &|| Ok(())).is_err() {
            return;
        }
        self.select_tool(Tool::Pointer);
        self.changed();
    }
}
