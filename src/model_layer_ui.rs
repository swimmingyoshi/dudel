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

/// Preview pixels while dragging: at most about this many, scaled up to the
/// canvas.
const PREVIEW_PIXELS: usize = 1_000_000;

/// How finely a model is drawn while it is dragged. A slow picture makes the
/// next one smaller and a quick one larger again, so turning keeps up with
/// the pen on a slower computer or with a heavy model; the picture is drawn
/// in full once the drag ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pace {
    /// Side of the picture as a share of its full side.
    scale: f32,
}

impl Default for Pace {
    fn default() -> Self {
        Self { scale: 1.0 }
    }
}

impl Pace {
    /// The time one picture may take while dragging, in milliseconds.
    const AIM: f32 = 20.0;
    /// Smallest share of the side: past this the model gets too blocky.
    const LEAST: f32 = 0.35;
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }
    /// The side lengths of `size` drawn at this pace.
    pub(crate) fn size(&self, size: [usize; 2]) -> [usize; 2] {
        size.map(|v| ((v as f32 * self.scale).round() as usize).max(1))
    }
    /// A picture at this pace took `took`. The time follows the pixel
    /// count, so the side changes by the square root, a step at a time.
    pub(crate) fn note(&mut self, took: std::time::Duration) {
        let ms = (took.as_secs_f32() * 1000.0).max(0.1);
        let by = (Self::AIM / ms).sqrt().clamp(0.7, 1.15);
        if !(0.9..=1.0).contains(&by) {
            self.scale = (self.scale * by).clamp(Self::LEAST, 1.0);
        }
    }
}

/// What a drag on a 3D layer changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Turn,
    Move,
    Zoom,
}

type PreviewResult = Result<(Pixels, std::time::Duration), String>;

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
    job: Option<(View, Handle<PreviewResult>)>,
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
            && let Ok(Ok((pixels, took))) = job.join()
        {
            self.model_view.layer_pace.note(took);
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
            let pace = self.model_view.layer_pace;
            turn.job = Some((
                view,
                background::spawn(move || {
                    let pixels = preview(&stored.mesh, &view, size, pace);
                    repaint.request_repaint();
                    pixels
                }),
            ));
        }
        // Until the layer is drawn at the turn's view, keep coming back.
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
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
        // Space pans the canvas: it never presses a control here that kept
        // the keyboard focus (Front or Reset would turn the model).
        let space = ui.input(|i| {
            i.key_down(egui::Key::Space)
                || i.key_pressed(egui::Key::Space)
                || i.key_released(egui::Key::Space)
        });
        let mut lock = locked;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("3D layer").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .checkbox(&mut lock, "Lock view")
                    .on_hover_text(
                        "Keeps the model where it is: drags on the canvas pan instead of \
                         turning it. The same as locking the layer.",
                    )
                    .clicked()
                    && !space
                {
                    self.set_canvas_property(id, crate::document_edits::Property::Locked(lock));
                }
            });
        });
        ui.label(
            egui::RichText::new(if locked {
                "Locked: drags pan the canvas."
            } else {
                "Drag to turn · Shift to move · Ctrl to zoom · Space to pan"
            })
            .small()
            .weak(),
        );
        ui.add_space(4.0);
        // A slider being dragged shows a preview; the change is one step
        // when it is let go.
        let mut sliding = false;
        ui.add_enabled_ui(!locked, |ui| {
            setting_row(ui, "View", |ui| {
                match row_buttons(
                    ui,
                    &[
                        ("Front", "Look at the model from the front"),
                        ("Frame", "Center the model and fit it in the canvas"),
                        ("Reset", "The view a new 3D layer starts with"),
                    ],
                ) {
                    Some(0) => {
                        view.camera.yaw = 0.0;
                        view.camera.pitch = 0.0;
                    }
                    Some(1) => {
                        view.camera.target = [0.0; 3];
                        view.camera.distance = Camera::default().distance;
                    }
                    Some(_) => view = View::default(),
                    None => {}
                }
            });
            setting_row(ui, "Shading", |ui| {
                egui::ComboBox::from_id_salt("3d layer shading")
                    .selected_text(view.shading.name())
                    .show_ui(ui, |ui| {
                        for shading in Shading::ALL {
                            ui.selectable_value(&mut view.shading, shading, shading.name());
                        }
                    });
            });
            setting_row(ui, "Colors", |ui| {
                crate::ui::widgets::segmented(
                    ui,
                    &mut view.clay,
                    &[(false, "Own"), (true, "Clay")],
                );
            })
            .response
            .on_hover_text("The model's own colors and textures, or plain gray to judge form");
            let mut degrees = view.light.map(f32::to_degrees);
            let was = degrees;
            let around = setting_row(ui, "Light", |ui| {
                degrees_slider(ui, &mut degrees[0], 0.0..=359.0)
            })
            .inner
            .on_hover_text("Where the light comes from, around the model");
            let height = setting_row(ui, "Light height", |ui| {
                degrees_slider(ui, &mut degrees[1], -89.0..=89.0)
            })
            .inner
            .on_hover_text("How high the light is: low lights rake across the form");
            if used(&around, was[0], degrees[0]) || used(&height, was[1], degrees[1]) {
                view.light = degrees.map(f32::to_radians);
            }
            let mut field = view.camera.field.to_degrees();
            let field_was = field;
            let wide = setting_row(ui, "Field of view", |ui| {
                ui.add_enabled_ui(!view.camera.flat, |ui| {
                    degrees_slider(ui, &mut field, 10.0..=100.0)
                })
                .inner
            })
            .inner
            .on_hover_text("Wide for strong perspective, narrow for a flatter look");
            if used(&wide, field_was, field) {
                // Keep the model the same size on the canvas.
                let field = field.to_radians();
                let ratio = (view.camera.field / 2.0).tan() / (field / 2.0).tan();
                view.camera.distance = (view.camera.distance * ratio).clamp(0.05, 40.0);
                view.camera.field = field;
            }
            sliding = [&around, &height, &wide].iter().any(|r| r.dragged());
            setting_row(ui, "", |ui| {
                ui.vertical(|ui| {
                    ui.checkbox(&mut view.camera.flat, "No perspective")
                        .on_hover_text("Parallel lines stay parallel");
                    ui.checkbox(&mut view.sharp, "Sharp texture pixels")
                        .on_hover_text("Texture pixels stay square, for pixel art");
                });
            });
        });
        ui.add_space(4.0);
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

/// Width of the label column in 3D settings, so their rows line up.
const LABEL_WIDTH: f32 = 84.0;

/// A settings row: the label in a fixed column on the left, the control
/// filling the rest. Shared by the 3D layer's panel and the 3D window.
pub(crate) fn setting_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(LABEL_WIDTH, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.add(egui::Label::new(egui::RichText::new(label).weak()).truncate());
            },
        );
        add(ui)
    })
}

/// The width left in this row, up to the panel's visible edge: inside a
/// scroll area the space left can run past it, cutting controls off.
pub(crate) fn room(ui: &egui::Ui) -> f32 {
    (ui.available_width()
        .min(ui.clip_rect().right() - ui.cursor().min.x - 4.0)
        - 4.0)
        .max(0.0)
}

/// Buttons sharing the row equally, each with its tooltip; which was
/// clicked.
pub(crate) fn row_buttons(ui: &mut egui::Ui, buttons: &[(&str, &str)]) -> Option<usize> {
    let gap = ui.spacing().item_spacing.x;
    let count = buttons.len().max(1) as f32;
    let wide = ((room(ui) - gap * (count - 1.0)) / count).max(24.0);
    let height = ui.spacing().interact_size.y;
    let mut clicked = None;
    for (index, (label, tip)) in buttons.iter().enumerate() {
        if ui
            .add_sized([wide, height], egui::Button::new(*label))
            .on_hover_text(*tip)
            .clicked()
        {
            clicked = Some(index);
        }
    }
    clicked
}

/// A slider in degrees filling the row, its number shown whole (only shown:
/// the value itself is never rounded).
pub(crate) fn degrees_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> egui::Response {
    const NUMBER: f32 = 52.0;
    let room = room(ui);
    let gap = ui.spacing().item_spacing.x;
    ui.spacing_mut().slider_width = (room - NUMBER - gap).max(40.0);
    let rail = ui.add(egui::Slider::new(value, range.clone()).show_value(false));
    let number = ui.add_sized(
        [NUMBER, ui.spacing().interact_size.y],
        egui::DragValue::new(value)
            .range(range)
            .speed(1.0)
            .custom_formatter(|v, _| format!("{v:.0}"))
            .suffix("°"),
    );
    rail.union(number)
}

/// A slider the artist moved, from `was` to `now` degrees. Showing one, or
/// leaving its number box, writes back the rounded number it shows: no
/// reason to change the layer, so a typed number counts only when it differs
/// by more than that rounding.
pub(crate) fn used(response: &egui::Response, was: f32, now: f32) -> bool {
    response.changed()
        && (response.dragged()
            || response.drag_stopped()
            || ((response.clicked() || response.has_focus() || response.lost_focus())
                && (now - was).abs() >= 0.5))
}

/// The model at `view`, drawn small and scaled up to the canvas, for a quick
/// preview while dragging.
/// `pace` makes it coarser on a slow computer. Also how long drawing the
/// model took, for the pace.
fn preview(
    mesh: &crate::mesh::Mesh,
    view: &View,
    size: [usize; 2],
    pace: Pace,
) -> Result<(Pixels, std::time::Duration), String> {
    let budget = (PREVIEW_PIXELS as f64 * (pace.scale() as f64).powi(2)).max(1.0);
    let step = ((size[0] * size[1]) as f64 / budget).sqrt().ceil().max(1.0) as usize;
    let small = [size[0].div_ceil(step), size[1].div_ceil(step)];
    let start = std::time::Instant::now();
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
    let took = start.elapsed();
    Ok((
        crate::model_layer::scaled_up(&rgba, small, step, size),
        took,
    ))
}

impl Dudel {
    /// Screenshots: a 3D layer under a sketch, with the Pointer's controls.
    pub(crate) fn model_layer_capture_fixture(&mut self) {
        let mut ball = crate::mesh::sphere(48);
        // A warm and cool checker, so the turn and the light read at a glance.
        let size = [16, 8];
        let rgba = (0..size[0] * size[1])
            .flat_map(|i| {
                if (i % size[0] + i / size[0]) % 2 == 0 {
                    [236, 178, 112, 255]
                } else {
                    [92, 140, 196, 255]
                }
            })
            .collect();
        ball.materials[0].color = [255, 255, 255];
        ball.materials[0].texture = crate::mesh::Texture::new(size, rgba).map(std::sync::Arc::new);
        self.symmetry.mode = crate::symmetry::Mode::Off;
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
            shading: Shading::Smooth,
            sharp: true,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_slow_picture_makes_the_next_smaller_and_quick_ones_bring_it_back() {
        let mut pace = Pace::default();
        assert_eq!(pace.size([1000, 500]), [1000, 500]);
        // Drawing as fast as aimed for, or a little slower, changes nothing.
        pace.note(Duration::from_millis(20));
        pace.note(Duration::from_millis(23));
        assert_eq!(pace.scale(), 1.0);
        // Slow pictures shrink it a step at a time, never past the least.
        pace.note(Duration::from_millis(80));
        assert!((pace.scale() - 0.7).abs() < 1e-6);
        for _ in 0..20 {
            pace.note(Duration::from_millis(500));
        }
        assert_eq!(pace.scale(), Pace::LEAST);
        assert_eq!(pace.size([1000, 3]), [350, 1]);
        // Quick ones bring it back to full size, and no further.
        for _ in 0..20 {
            pace.note(Duration::from_millis(2));
        }
        assert_eq!(pace.scale(), 1.0);
    }

    #[test]
    #[ignore = "timing; run with --ignored --nocapture"]
    fn time_model_layer_drawing() {
        for rings in [40usize, 200, 500] {
            let mut mesh = crate::mesh::sphere(rings);
            mesh.materials[0].color = [120, 170, 220];
            let view = View::default();
            for size in [[1920usize, 1080usize], [4000, 3000], [8000, 6000]] {
                let t = std::time::Instant::now();
                let n = 5;
                for _ in 0..n {
                    preview(&mesh, &view, size, Pace::default()).unwrap();
                }
                let p = t.elapsed() / n;
                let t = std::time::Instant::now();
                crate::model_layer::draw(&mesh, &view, size, &|| Ok(())).unwrap();
                let d = t.elapsed();
                let small = [size[0] / 4, size[1] / 4];
                let t = std::time::Instant::now();
                crate::mesh_render::render(&mesh, &view.camera, &view.look(), small, 1, &|| Ok(()))
                    .unwrap();
                let r = t.elapsed();
                eprintln!(
                    "tris {:>7} size {:?}: preview {:?}, full draw {:?}, quarter render {:?}",
                    mesh.triangles.len(),
                    size,
                    p,
                    d,
                    r
                );
            }
        }
    }
}
