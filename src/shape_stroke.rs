//! Shapes painted with the Brush or Eraser: a drag set to Line, Rectangle or
//! Ellipse paints that shape when the pen lifts, and a freehand stroke the
//! pen holds still at its end turns into the clean shape it looks like
//! ("hold to snap"). Both paint through the ordinary stroke, so the shape
//! uses the current brush and is one undo step.

use crate::Dudel;
use crate::egui;
use dudel_core::shapes::{Fit, Shape, StrokeShape};
use dudel_core::stroke::Sample;
use serde::{Deserialize, Serialize};

/// Shape choices that carry between sessions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub kind: StrokeShape,
    /// Dragged boxes grow from where the pen went down.
    pub from_center: bool,
    pub hold_to_snap: bool,
    /// How long the pen holds still before a stroke snaps.
    pub hold_seconds: f32,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            kind: StrokeShape::Freehand,
            from_center: false,
            hold_to_snap: true,
            hold_seconds: 0.6,
        }
    }
}
pub(crate) const HOLD_RANGE: std::ops::RangeInclusive<f32> = 0.3..=1.5;

/// A pen moving less than this many screen pixels is holding still.
const STILL: f32 = 6.0;

/// One Brush or Eraser contact that may paint a shape.
#[derive(Clone, Debug)]
pub(crate) struct ShapeStroke {
    stage: Stage,
    /// The pen in document pixels, newest last.
    pen: [f32; 2],
    /// The pen's sample, for tilt and the like; pressure is the stroke's mean.
    template: Sample,
    pressure: f32,
    samples: u32,
}

#[derive(Clone, Debug)]
enum Stage {
    /// Dragging out a shape: nothing is painted until the pen lifts.
    Drag {
        kind: StrokeShape,
        from: [f32; 2],
        constrain: bool,
        centered: bool,
    },
    /// Painting freehand, watching for the pen to hold still.
    Watch {
        points: Vec<[f32; 2]>,
        /// Where the pen came to rest and when (frame seconds).
        rest: [f32; 2],
        since: f64,
        /// This rest was already tried and kept freehand.
        tried: bool,
    },
    /// Snapped: the shape follows the pen, turning and scaling about its
    /// center, until it lifts (a line's end follows the pen instead).
    Snapped {
        shape: Shape,
        center: [f32; 2],
        grab: [f32; 2],
        /// The pen where the shape was last painted.
        painted: [f32; 2],
    },
}

impl ShapeStroke {
    pub(crate) fn drag(options: &Options, from: [f32; 2], sample: Sample) -> Self {
        Self::new(
            Stage::Drag {
                kind: options.kind,
                from,
                constrain: false,
                centered: options.from_center,
            },
            from,
            sample,
        )
    }
    pub(crate) fn watch(from: [f32; 2], sample: Sample, now: f64) -> Self {
        Self::new(
            Stage::Watch {
                points: vec![from],
                rest: from,
                since: now,
                tried: false,
            },
            from,
            sample,
        )
    }
    fn new(stage: Stage, pen: [f32; 2], sample: Sample) -> Self {
        Self {
            stage,
            pen,
            template: sample,
            pressure: sample.pressure,
            samples: 1,
        }
    }
    pub(crate) fn is_drag(&self) -> bool {
        matches!(self.stage, Stage::Drag { .. })
    }
    fn feed(&mut self, at: [f32; 2], sample: Sample) {
        self.pen = at;
        self.template = sample;
        // Shapes take the pen's mean pressure: a dragged box should not get
        // thinner where the pen happened to press less.
        if matches!(self.stage, Stage::Drag { .. } | Stage::Watch { .. }) {
            self.pressure += sample.pressure;
            self.samples += 1;
        }
    }
    /// The shape a drag would paint now.
    pub(crate) fn dragged(&self) -> Option<Shape> {
        match &self.stage {
            Stage::Drag {
                kind,
                from,
                constrain,
                centered,
            } => Shape::drag(*kind, *from, self.pen, *constrain, *centered),
            _ => None,
        }
    }
    fn current(&self) -> Option<Shape> {
        match &self.stage {
            Stage::Drag { .. } => self.dragged(),
            Stage::Snapped {
                shape,
                center,
                grab,
                ..
            } => Some(follow(shape, *center, *grab, self.pen)),
            Stage::Watch { .. } => None,
        }
    }
    /// The shape's points as stroke samples, every `step` document pixels.
    fn samples(&self, shape: &Shape, step: f32) -> Vec<Sample> {
        let pressure = self.pressure / self.samples.max(1) as f32;
        shape
            .outline(step)
            .into_iter()
            .map(|[x, y]| Sample {
                x,
                y,
                pressure,
                time: None,
                speed: None,
                ..self.template
            })
            .collect()
    }
}

/// `shape` turned and scaled about `center` the way the pen moved from `grab`.
fn follow(shape: &Shape, center: [f32; 2], grab: [f32; 2], pen: [f32; 2]) -> Shape {
    if let Shape::Line(a, _) = shape {
        return Shape::Line(*a, pen);
    }
    let from = [grab[0] - center[0], grab[1] - center[1]];
    let to = [pen[0] - center[0], pen[1] - center[1]];
    let reach = from[0].hypot(from[1]);
    if reach < 1e-3 {
        return shape.clone();
    }
    let scale = to[0].hypot(to[1]) / reach;
    let turn = to[1].atan2(to[0]) - from[1].atan2(from[0]);
    shape.transformed(center, scale.max(0.05), turn)
}

fn center_of(shape: &Shape) -> [f32; 2] {
    match shape {
        Shape::Line(a, b) => [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
        Shape::Polygon { points, .. } => {
            let n = points.len().max(1) as f32;
            let sum = points
                .iter()
                .fold([0.0, 0.0], |s, p| [s[0] + p[0], s[1] + p[1]]);
            [sum[0] / n, sum[1] / n]
        }
        Shape::Ellipse { center, .. } => *center,
    }
}

impl Dudel {
    /// Spacing of shape points: about two screen pixels, which the stroke
    /// fills in with dabs at the brush's own spacing.
    fn shape_step(&self) -> f32 {
        2.0 / self.zoom.max(1e-3)
    }
    /// Start watching or dragging for the contact that just began.
    pub(crate) fn begin_shape_stroke(&mut self, at: [f32; 2], sample: Sample, now: f64) {
        self.shape_stroke = if self.script_stroke.is_some() {
            None
        } else if self.shapes.kind != StrokeShape::Freehand {
            Some(ShapeStroke::drag(&self.shapes, at, sample))
        } else if self.shapes.hold_to_snap {
            Some(ShapeStroke::watch(at, sample, now))
        } else {
            None
        };
    }
    /// A pen packet for the open stroke. True when the shape used it, so
    /// the stroke must not also paint it.
    pub(crate) fn shape_packet(
        &mut self,
        at: [f32; 2],
        sample: Sample,
        shift: bool,
        end: bool,
        now: f64,
    ) -> bool {
        let zoom = self.zoom;
        let step = self.shape_step();
        let Some(shape) = &mut self.shape_stroke else {
            return false;
        };
        shape.feed(at, sample);
        match &mut shape.stage {
            Stage::Drag { constrain, .. } => {
                *constrain = shift;
                if end {
                    let painted = shape.dragged().map(|s| shape.samples(&s, step));
                    if let Some(points) = painted {
                        self.paint_shape(points);
                    }
                    self.finish_painted_stroke();
                }
                true
            }
            Stage::Watch {
                points,
                rest,
                since,
                tried,
            } => {
                points.push(at);
                let moved = (at[0] - rest[0]).hypot(at[1] - rest[1]) * zoom;
                if moved > STILL {
                    *rest = at;
                    *since = now;
                    *tried = false;
                }
                false
            }
            Stage::Snapped { painted, .. } => {
                let moved = (at[0] - painted[0]).hypot(at[1] - painted[1]) * zoom;
                if end {
                    if moved > 0.5 {
                        self.repaint_snapped_shape();
                    }
                    self.finish_painted_stroke();
                }
                true
            }
        }
    }
    /// Once a frame: snap a held stroke, or move a snapped shape after the pen.
    pub(crate) fn shape_stroke_frame(&mut self, ctx: &egui::Context) {
        if !self.stroking || self.stroke_snap.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let zoom = self.zoom;
        let hold = f64::from(
            self.shapes
                .hold_seconds
                .clamp(*HOLD_RANGE.start(), *HOLD_RANGE.end()),
        );
        let Some(stroke) = &mut self.shape_stroke else {
            return;
        };
        match &mut stroke.stage {
            Stage::Watch {
                points,
                since,
                tried,
                ..
            } => {
                if *tried {
                    return;
                }
                let waited = now - *since;
                if waited < hold {
                    // The pen may send nothing while it holds still: wake up
                    // when the hold is over.
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(hold - waited));
                    return;
                }
                *tried = true;
                let Some(shape) = dudel_core::shapes::fit(points, Fit { zoom }) else {
                    return;
                };
                let grab = stroke.pen;
                let center = center_of(&shape);
                stroke.stage = Stage::Snapped {
                    shape,
                    center,
                    grab,
                    painted: grab,
                };
                self.repaint_snapped_shape();
            }
            Stage::Snapped { painted, .. } => {
                let moved = (stroke.pen[0] - painted[0]).hypot(stroke.pen[1] - painted[1]) * zoom;
                if moved > 1.0 {
                    self.repaint_snapped_shape();
                }
            }
            Stage::Drag { .. } => {}
        }
    }
    /// Paint the snapped shape where the pen has it now, in place of what
    /// the stroke painted so far.
    fn repaint_snapped_shape(&mut self) {
        let step = self.shape_step();
        let Some(stroke) = &mut self.shape_stroke else {
            return;
        };
        let Some(shape) = stroke.current() else {
            return;
        };
        if let Stage::Snapped { painted, .. } = &mut stroke.stage {
            *painted = stroke.pen;
        }
        let name = shape.name();
        let points = stroke.samples(&shape, step);
        if !self.restart_open_stroke() {
            self.shape_stroke = None;
            return;
        }
        self.paint_shape(points);
        self.status =
            format!("Snapped to a {name} · keep holding to turn and size it, lift to keep");
    }
    /// Paint `points` as the whole of the open stroke and lift it.
    fn paint_shape(&mut self, points: Vec<Sample>) {
        if points.is_empty() {
            return;
        }
        self.draw_stroke_points(points, true, true);
    }
    /// Throw away what the open stroke painted and open it again with the
    /// same settings, without a stabilizer, for a shape to paint into.
    pub(crate) fn restart_open_stroke(&mut self) -> bool {
        let Some(mut settings) = self.stroke_settings.clone() else {
            return false;
        };
        if self.queued_stroke.take().is_some() {
            self.render_queue.cancel_open();
        } else if self.stroking
            && self.stroke_buffer.is_some()
            && self.history.discard_pending_checkpoint(&self.doc)
        {
            self.stroke_buffer.take().unwrap().restore(&mut self.doc);
            self.replay.finish(&self.doc, true);
            self.history.refresh_memory(&self.doc);
            self.changed();
        } else {
            return false;
        }
        self.last_stroke_end = self.stroke_previous_end;
        self.stroke_settings = None;
        self.stroke.reset();
        self.vector_record = None;
        self.stroking = false;
        settings.brush.stabilization = 0.0;
        if !self.begin_canvas_stroke(settings) {
            return false;
        }
        self.begin_vector_record();
        true
    }
    /// The shape being dragged out, drawn over the canvas until the pen lifts.
    pub(crate) fn paint_shape_preview(&self, painter: &egui::Painter, view: &crate::view::View) {
        let Some(shape) = self.shape_stroke.as_ref().and_then(ShapeStroke::dragged) else {
            return;
        };
        let points: Vec<egui::Pos2> = shape
            .outline(4.0 / self.zoom.max(1e-3))
            .into_iter()
            .map(|[x, y]| view.to_screen(egui::pos2(x, y)))
            .collect();
        if points.len() < 2 {
            return;
        }
        let accent = painter.ctx().style().visuals.selection.bg_fill;
        for (width, color) in [
            (3.0_f32, egui::Color32::from_black_alpha(140)),
            (1.5, accent),
        ] {
            painter.add(egui::Shape::line(
                points.clone(),
                egui::Stroke::new(width, color),
            ));
        }
    }
}

impl Dudel {
    /// The Brush and Eraser's shape choice, with the box options.
    pub(crate) fn stroke_shape_ui(&mut self, ui: &mut egui::Ui) {
        let row = |ui: &mut egui::Ui, shapes: &mut Options| {
            ui.label("Shape");
            for kind in StrokeShape::ALL {
                ui.selectable_value(&mut shapes.kind, kind, kind.name())
                    .on_hover_text(kind.describe());
            }
        };
        // Wraps in a narrow panel rather than pushing it wider.
        ui.horizontal_wrapped(|ui| row(ui, &mut self.shapes));
        if matches!(
            self.shapes.kind,
            StrokeShape::Rectangle | StrokeShape::Ellipse
        ) {
            ui.checkbox(&mut self.shapes.from_center, "From the center")
                .on_hover_text("The shape grows from where the pen goes down");
        }
        if self.shapes.kind == StrokeShape::Freehand {
            ui.checkbox(&mut self.shapes.hold_to_snap, "Hold to snap")
                .on_hover_text(
                    "Hold the pen still at the end of a stroke to turn it into a clean line, \
                     circle, ellipse, rectangle or triangle",
                );
        }
    }
    /// Settings > Drawing: hold to snap and its delay.
    pub(crate) fn hold_to_snap_ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.shapes.hold_to_snap,
            "Hold the pen still to snap a stroke into a shape",
        )
        .on_hover_text(
            "At the end of a Brush or Eraser stroke: a line, circle, ellipse, rectangle, \
             triangle or a few straight pieces. Keep holding to turn and size it; lift to keep it.",
        );
        ui.add_enabled_ui(self.shapes.hold_to_snap, |ui| {
            ui.horizontal(|ui| {
                ui.label("Hold for");
                ui.add(
                    egui::Slider::new(&mut self.shapes.hold_seconds, HOLD_RANGE)
                        .step_by(0.05)
                        .suffix(" s"),
                );
            });
        });
    }
}
