//! Painting a 3D model through its texture layout, and placing that layout
//! on the canvas.
//!
//! The canvas is the model's texture. A `Placement` says where the model's
//! texture square lies on it: moved, scaled, turned by quarter turns and
//! mirrored, so a layout can share a canvas with other art or sit where the
//! artist already painted. Arrange on canvas moves it by dragging, and its
//! corner handles scale it.
//!
//! Painting on the model finds the texture point under the pen in the 3D
//! picture and paints the canvas there with the current brush, through the
//! ordinary stroke path: one undo step, with masks, locks and selections as
//! for any stroke. The pen's every packet is used, with its pressure, tilt
//! and timing, and the path between two packets is followed over the
//! surface. The brush keeps its size on screen: each dab is scaled by how
//! many canvas pixels the surface puts under a screen point there. Where
//! the pen crosses a seam (two points of the model far apart on the
//! canvas), turns nearly edge on or leaves the model, the line breaks
//! instead of drawing across the canvas.
use crate::{Dudel, egui, input::Packet, mesh_render::Placement, stroke::Sample, tools::Tool};

/// A point painted on the model: where it lands on the canvas, in canvas
/// pixels, or None off the model; and where the stroke starts and ends.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ModelPoint {
    pub at: Option<[f32; 2]>,
    pub material: Option<u16>,
    pub start: bool,
    pub end: bool,
    /// The pen's sample there: pressure, tilt, timing, eraser end. Its
    /// position is the screen's and is replaced by `at`.
    pub pen: Sample,
    /// Canvas pixels for one screen point, across the surface's least
    /// stretched direction: the dab's size multiplier. 0 when unknown.
    pub spread: f32,
    /// The same along the most stretched direction, for telling seams.
    pub stretch: f32,
    /// Screen points from the point before; 0 when unknown.
    pub step: f32,
    /// Where the tip also lands across a seam, and the dab's size there:
    /// painted too, so a stroke over a seam leaves no cut.
    pub others: Vec<([f32; 2], f32)>,
}

/// A stroke on the far side of a seam, painted alongside the pen's.
pub(crate) struct SeamStroke {
    stroke: crate::stroke::Stroke,
    last: [f32; 2],
}

/// Surfaces turned further from the viewer than this (facing, the cosine of
/// the angle; about 80°) are not painted: a dab there would smear along it.
pub(crate) const EDGE_ON: f32 = 0.17;
/// The longest screen step between two points painted on the model, so a
/// quick stroke over a curve follows the surface.
pub(crate) const PEN_STEP: f32 = 2.0;

/// The surface under a point of the 3D picture, in canvas terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Surface {
    /// The canvas pixel painted there (the texture repeats).
    pub at: [f32; 2],
    pub material: u16,
    pub triangle: u32,
    /// Canvas pixels for one screen point to the right (`[0]`) and down.
    pub jacobian: [[f32; 2]; 2],
    /// 1 facing the viewer, 0 edge on.
    pub facing: f32,
}

impl Surface {
    /// From a hit in a picture where one screen point is `per_point` picture
    /// pixels across and down.
    pub(crate) fn new(
        placement: &Placement,
        hit: &crate::mesh_render::Hit,
        per_point: [f32; 2],
        canvas: [usize; 2],
    ) -> Self {
        let size = canvas.map(|v| v as f32);
        let base = placement.apply(hit.uv);
        let column = |axis: usize| {
            let d = hit.uv_per_pixel[axis].map(|v| v * per_point[axis]);
            let moved = placement.apply([hit.uv[0] + d[0], hit.uv[1] + d[1]]);
            [
                (moved[0] - base[0]) * size[0],
                (moved[1] - base[1]) * size[1],
            ]
        };
        Self {
            at: canvas_point(placement, hit.uv, canvas),
            material: hit.material,
            triangle: hit.triangle,
            jacobian: [column(0), column(1)],
            facing: hit.facing,
        }
    }
    fn determinant(&self) -> f32 {
        let [a, b] = self.jacobian;
        a[0] * b[1] - a[1] * b[0]
    }
    /// The most and least canvas pixels one screen point covers, in any
    /// direction.
    pub(crate) fn stretches(&self) -> [f32; 2] {
        let [a, b] = self.jacobian;
        let sum = a[0] * a[0] + a[1] * a[1] + b[0] * b[0] + b[1] * b[1];
        let det = self.determinant();
        let apart = (sum * sum - 4.0 * det * det).max(0.0).sqrt();
        [
            ((sum + apart) / 2.0).sqrt(),
            ((sum - apart) / 2.0).max(0.0).sqrt(),
        ]
    }
    /// The dab's size multiplier: a brush this many points across on
    /// screen is at most that wide on the model however it turns away.
    pub(crate) fn spread(&self) -> f32 {
        let least = self.stretches()[1];
        if least.is_finite() {
            least.clamp(0.02, 64.0)
        } else {
            1.0
        }
    }
    /// Can be painted: on the model and not nearly edge on.
    pub(crate) fn paintable(&self) -> bool {
        self.facing >= EDGE_ON && self.determinant().abs() > 1e-9
    }
    /// A canvas offset from `at`, on screen.
    pub(crate) fn to_screen(self, offset: [f32; 2]) -> egui::Vec2 {
        let [a, b] = self.jacobian;
        let det = self.determinant();
        if det.abs() <= 1e-12 {
            return egui::Vec2::ZERO;
        }
        egui::vec2(
            (b[1] * offset[0] - b[0] * offset[1]) / det,
            (a[0] * offset[1] - a[1] * offset[0]) / det,
        )
    }
}

/// What a press while arranging took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grab {
    /// The whole square, to move it.
    Move,
    /// A corner, to scale about the one opposite.
    Corner(usize),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ArrangeDrag {
    grab: Grab,
    /// Where the press was, in canvas pixels.
    from: [f32; 2],
    original: Placement,
}

/// A corner handle's reach on screen, in points.
const HANDLE: f32 = 10.0;
/// Smallest the square may be scaled to, as a share of the canvas.
const SMALLEST: f32 = 0.02;
/// A jump on the canvas longer than this share of its longer side, between
/// two points next to each other on the model, is a seam.
const SEAM: f32 = 0.12;

/// The texture square's corners on the canvas, in pixels: top-left,
/// top-right, bottom-right, bottom-left of the square.
pub(crate) fn corners(placement: &Placement, size: [f32; 2]) -> [[f32; 2]; 4] {
    [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|uv| {
        let at = placement.apply(uv);
        [at[0] * size[0], at[1] * size[1]]
    })
}

/// The canvas pixel the texture point `uv` paints, under `placement`. The
/// texture repeats, so a point past the canvas comes back on its other side.
pub(crate) fn canvas_point(placement: &Placement, uv: [f32; 2], size: [usize; 2]) -> [f32; 2] {
    let at = placement.apply(uv);
    [0, 1].map(|i| at[i].rem_euclid(1.0) * size[i] as f32)
}

/// `placement` after dragging `grab` from `from` to `to` (canvas pixels).
fn dragged(
    grab: Grab,
    original: Placement,
    from: [f32; 2],
    to: [f32; 2],
    size: [f32; 2],
) -> Placement {
    match grab {
        Grab::Move => Placement {
            offset: [0, 1].map(|i| original.offset[i] + (to[i] - from[i]) / size[i]),
            ..original
        },
        Grab::Corner(index) => {
            let before = corners(&original, size);
            let pivot = before[(index + 2) % 4];
            let reach = [before[index][0] - pivot[0], before[index][1] - pivot[1]];
            let length = reach[0] * reach[0] + reach[1] * reach[1];
            if length <= f32::EPSILON {
                return original;
            }
            // Along the diagonal, so the square keeps its shape.
            let along = ((to[0] - pivot[0]) * reach[0] + (to[1] - pivot[1]) * reach[1]) / length;
            let smallest = SMALLEST
                / original.scale[0]
                    .abs()
                    .min(original.scale[1].abs())
                    .max(1e-6);
            let ratio = along.max(smallest);
            let mut placed = Placement {
                scale: original.scale.map(|s| s * ratio),
                ..original
            };
            // The opposite corner stays where it was.
            let moved = corners(&placed, size)[(index + 2) % 4];
            for i in 0..2 {
                placed.offset[i] += (pivot[i] - moved[i]) / size[i];
            }
            placed
        }
    }
}

/// Whether `at` is inside the quadrilateral `quad` (convex, any winding).
fn inside(quad: &[egui::Pos2; 4], at: egui::Pos2) -> bool {
    let mut sign = 0.0_f32;
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let cross = (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x);
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

impl Dudel {
    /// The 3D model is on screen: its window, or its palette.
    pub(crate) fn model_shown(&self) -> bool {
        if self.docked() {
            self.palette_present(crate::dock::Palette::Model)
        } else {
            self.model_view.open
        }
    }

    /// A pen packet on the canvas while the layout is being arranged: it
    /// moves the layout or scales it from a corner, and paints nothing.
    /// True when the packet was the arranging's.
    pub(crate) fn model_arrange_packet(
        &mut self,
        view: crate::view::View,
        pos: egui::Pos2,
        at: egui::Pos2,
        start: bool,
        end: bool,
    ) -> bool {
        if !self.model_view.arranging || !self.model_shown() {
            self.model_view.arrange = None;
            return false;
        }
        let size = [self.doc.width as f32, self.doc.height as f32];
        let to = [at.x, at.y];
        if start {
            let placement = self.model_view.placement;
            let on_screen =
                corners(&placement, size).map(|c| view.to_screen(egui::pos2(c[0], c[1])));
            let grab = (0..4)
                .find(|&i| on_screen[i].distance(pos) <= HANDLE * 1.5)
                .map(Grab::Corner)
                .or_else(|| inside(&on_screen, pos).then_some(Grab::Move));
            self.model_view.arrange = grab.map(|grab| ArrangeDrag {
                grab,
                from: to,
                original: placement,
            });
        } else if let Some(drag) = self.model_view.arrange {
            self.model_view.placement = dragged(drag.grab, drag.original, drag.from, to, size);
        }
        if end {
            self.model_view.arrange = None;
        }
        true
    }

    /// A lost contact puts the layout back where the drag began.
    pub(crate) fn cancel_model_arrange(&mut self) {
        if let Some(drag) = self.model_view.arrange.take() {
            self.model_view.placement = drag.original;
        }
    }

    /// While arranging: the texture square's outline and its corner handles.
    pub(crate) fn paint_model_arrange(&self, painter: &egui::Painter, view: crate::view::View) {
        if !self.model_view.arranging || !self.model_shown() {
            return;
        }
        let size = [self.doc.width as f32, self.doc.height as f32];
        let quad = corners(&self.model_view.placement, size)
            .map(|c| view.to_screen(egui::pos2(c[0], c[1])));
        let accent = egui::Color32::from_rgb(255, 170, 40);
        let mut outline = quad.to_vec();
        outline.push(quad[0]);
        painter.add(egui::Shape::line(
            outline.clone(),
            egui::Stroke::new(3.0_f32, egui::Color32::from_black_alpha(140)),
        ));
        painter.add(egui::Shape::line(
            outline,
            egui::Stroke::new(1.5_f32, accent),
        ));
        for corner in quad {
            painter.circle_filled(corner, HANDLE * 0.6, egui::Color32::WHITE);
            painter.circle_stroke(corner, HANDLE * 0.6, egui::Stroke::new(2.0_f32, accent));
        }
        // The square's top edge marked, so turns and mirroring read.
        let top = quad[0] + (quad[1] - quad[0]) * 0.5;
        painter.circle_filled(top, 4.0, accent);
    }

    /// Whether a stroke painted from the 3D model is under way; the canvas
    /// takes no pen input meanwhile.
    pub(crate) fn model_stroke_active(&self) -> bool {
        self.model_view.model_stroke || self.model_view.pen.is_some()
    }

    /// The frame's pen packets that belong to the 3D picture: a press on the
    /// model while painting there starts a stroke, and every packet until
    /// the pen lifts goes to it, wherever the pen goes.
    pub(crate) fn model_pen(&mut self, ctx: &egui::Context) {
        self.model_view.pen_frame = ctx.cumulative_frame_nr();
        let canvas = [self.doc.width, self.doc.height];
        let (space, alt) = ctx.input(|i| (i.key_down(egui::Key::Space), i.modifiers.alt));
        let space = space && !ctx.wants_keyboard_input();
        let painting = self.model_view.painting();
        // The Fill tool fills the island pressed instead of painting.
        let filling = self.tool == Tool::Fill;
        let mut fill_at = None;
        let mut points = Vec::new();
        for packet in self.frame_packets.clone() {
            match packet {
                Packet::Start(sample) => {
                    let pos = egui::pos2(sample.x, sample.y);
                    let tip = if sample.eraser {
                        self.eraser_for_stroke().size
                    } else {
                        self.brush.size
                    };
                    let view = &mut self.model_view;
                    // Space or Alt held turns the model instead; the pucks
                    // and the chooser over the picture take their own.
                    if painting
                        && !space
                        && !alt
                        && !view.controls.iter().any(|c| c.contains(pos))
                        && view.picture_rect.is_some_and(|r| r.contains(pos))
                        && view.picture_layer.is_some()
                        && ctx.layer_id_at(pos) == view.picture_layer
                    {
                        if filling && !sample.eraser {
                            fill_at = Some(pos);
                            continue;
                        }
                        view.pen = None;
                        points.extend(view.pen_points(sample, true, false, canvas, tip));
                    }
                }
                Packet::Move(sample) | Packet::End(sample) if self.model_view.pen.is_some() => {
                    let end = matches!(packet, Packet::End(_));
                    let tip = self
                        .stroke_settings
                        .as_ref()
                        .map_or(self.brush.size, |s| s.brush.size);
                    points.extend(self.model_view.pen_points(sample, false, end, canvas, tip));
                    if end {
                        self.model_view.pen = None;
                    }
                }
                Packet::Cancel if self.model_view.pen.is_some() => {
                    self.model_paint(std::mem::take(&mut points));
                    self.model_view.pen = None;
                    if self.model_view.model_stroke {
                        self.cancel_painted_stroke();
                    }
                    self.model_view.model_stroke = false;
                    self.model_view.model_last = None;
                }
                _ => {}
            }
        }
        if !points.is_empty() {
            self.model_paint(points);
        }
        if let Some(pos) = fill_at {
            self.fill_model_island(pos);
        }
        // A stroke the pen no longer holds (a new model came in under it).
        if self.model_view.model_stroke && self.model_view.pen.is_none() {
            self.finish_painted_stroke();
            self.model_view.model_stroke = false;
            self.model_view.model_last = None;
        }
    }

    /// The brush tip over the 3D picture while painting there: the tip's
    /// outline laid on the surface under the pen, as the dab will cover it,
    /// so it is round where the model faces the viewer and narrows where it
    /// turns away. A crossed ring where nothing would be painted. The same
    /// tip is shown on the canvas where that point of the model is.
    pub(crate) fn paint_model_tip(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        self.model_view.ghost = None;
        let (Some(rect), Some(layer)) =
            (self.model_view.picture_rect, self.model_view.picture_layer)
        else {
            return;
        };
        if !self.model_view.painting() {
            return;
        }
        // On the pen while it paints; else where it hovers.
        let pos = match (self.model_view.pen, self.model_view.capture_hover) {
            (Some(pen), _) => Some(egui::pos2(pen.x, pen.y)),
            (None, Some([x, y])) => Some(rect.min + egui::vec2(x, y) * rect.size()),
            (None, None) => ctx.input(|i| i.pointer.hover_pos()),
        };
        let Some(pos) = pos.filter(|p| rect.contains(*p)) else {
            return;
        };
        let stroking = self.model_view.model_stroke;
        let shown = self.model_view.capture_hover.is_some();
        if !stroking
            && (!shown && ctx.layer_id_at(pos) != Some(layer)
                || self.model_view.controls.iter().any(|c| c.contains(pos)))
        {
            return;
        }
        // Turning the model: the system's hand, not a tip.
        let (space, alt) = ctx.input(|i| (i.key_down(egui::Key::Space), i.modifiers.alt));
        if (space && !ctx.wants_keyboard_input() || alt) && !stroking {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
            return;
        }
        ctx.set_cursor_icon(egui::CursorIcon::None);
        let painter = ctx.layer_painter(layer).with_clip_rect(rect);
        let canvas = [self.doc.width, self.doc.height];
        let surface = self
            .model_view
            .surface(pos, canvas)
            .filter(|s| s.paintable());
        let Some(surface) = surface else {
            // Nothing is painted here.
            let dark = egui::Stroke::new(3.0_f32, egui::Color32::from_black_alpha(110));
            let light = egui::Stroke::new(1.5_f32, egui::Color32::from_white_alpha(210));
            let reach = 6.0;
            let cross = egui::vec2(reach, reach) * std::f32::consts::FRAC_1_SQRT_2;
            for stroke in [dark, light] {
                painter.circle_stroke(pos, reach, stroke);
                painter.line_segment([pos - cross, pos + cross], stroke);
            }
            return;
        };
        // While painting, the latest dab's own size and turn (pressure and
        // the surface it landed on); else the brush at this surface.
        let live = stroking
            .then(|| {
                let settings = self.stroke_settings.as_ref()?;
                let dab = self.stroke.last_dab()?;
                Some((
                    settings.brush.size_factor(&dab),
                    dab.rotation.unwrap_or(0.0),
                ))
            })
            .flatten();
        let idle = if self.model_view.texture_pixels {
            1.0
        } else {
            surface.spread()
        };
        let (factor, turn) = live.unwrap_or((idle, 0.0));
        let (sin, cos) = turn.to_radians().sin_cos();
        let to_canvas = move |[x, y]: [f32; 2]| {
            let (x, y) = (x * factor, y * factor);
            [x * cos - y * sin, x * sin + y * cos]
        };
        let erasing = match (&self.stroke_settings, stroking) {
            (Some(settings), true) => settings.erase,
            _ => self.tool == Tool::Eraser || self.input.eraser_in_range(),
        };
        let brush = self.cursor_brush();
        self.paint_tip_shape(&painter, &brush, pos, erasing, &|p| {
            surface.to_screen(to_canvas(p))
        });
        // The hotspot, for tips too small to read as a shape.
        painter.circle_filled(pos, 1.5, egui::Color32::from_white_alpha(220));
        painter.circle_stroke(
            pos,
            1.5,
            egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(140)),
        );
        self.model_view.ghost = Some(crate::model_view::Ghost {
            at: surface.at,
            factor,
            turn,
            frame,
        });
    }

    /// Where the pen is on the model, the brush tip on the canvas too, so
    /// the flat texture reads as the same surface.
    pub(crate) fn paint_model_ghost(
        &self,
        painter: &egui::Painter,
        view: crate::view::View,
        frame: u64,
    ) {
        let Some(ghost) = self.model_view.ghost.filter(|g| g.frame + 1 >= frame) else {
            return;
        };
        if !self.model_shown() {
            return;
        }
        let (sin, cos) = ghost.turn.to_radians().sin_cos();
        let to_offset = |[x, y]: [f32; 2]| {
            let (x, y) = (x * ghost.factor, y * ghost.factor);
            view.offset_to_screen(egui::vec2(x * cos - y * sin, x * sin + y * cos))
        };
        let center = view.to_screen(egui::pos2(ghost.at[0], ghost.at[1]));
        let erasing = self.tool == Tool::Eraser
            || (self.model_view.model_stroke
                && self.stroke_settings.as_ref().is_some_and(|s| s.erase));
        let brush = self.cursor_brush();
        self.paint_tip_shape(painter, &brush, center, erasing, &to_offset);
    }

    /// A stroke on the model whose picture stopped being drawn (its palette
    /// hidden mid-stroke) ends, so the canvas gets the pen back.
    pub(crate) fn end_stale_model_stroke(&mut self, ctx: &egui::Context) {
        let view = &self.model_view;
        if (view.model_stroke || view.pen.is_some())
            && view.pen_frame + 2 < ctx.cumulative_frame_nr()
        {
            if self.model_view.model_stroke {
                self.finish_painted_stroke();
            }
            self.model_view.model_stroke = false;
            self.model_view.model_last = None;
            self.model_view.pen = None;
        }
    }

    /// Paints the points the pen made on the model, on the canvas.
    pub(crate) fn model_paint(&mut self, points: Vec<ModelPoint>) {
        let size = [self.doc.width as f32, self.doc.height as f32];
        let longest = size[0].max(size[1]);
        for point in points {
            if point.start {
                self.finish_painted_stroke();
                self.begin_model_stroke(point.pen.eraser);
            }
            if !self.model_view.model_stroke || !self.stroking {
                self.model_view.model_stroke = false;
                continue;
            }
            match (point.at, point.material) {
                (Some(at), Some(material)) => {
                    // A seam, or another part: the line starts again here.
                    // Points a short step apart on screen are close on the
                    // canvas unless a seam lies between them.
                    let reach = if point.step > 0.0 && point.stretch > 0.0 {
                        (4.0 * point.stretch * point.step + 16.0).min(SEAM * longest)
                    } else {
                        SEAM * longest
                    };
                    let broken = self.model_view.model_last.is_some_and(|(last, part)| {
                        part != material || (last[0] - at[0]).hypot(last[1] - at[1]) > reach
                    });
                    if broken {
                        self.stroke.reset();
                    }
                    let known = point.pen.pressure_known && point.pen.pressure > 0.0;
                    let sample = Sample {
                        x: at[0],
                        y: at[1],
                        pressure: if known { point.pen.pressure } else { 1.0 },
                        pressure_known: known,
                        surface: (point.spread > 0.0).then_some(point.spread),
                        time: point.pen.time,
                        tilt: point.pen.tilt,
                        twist: point.pen.twist,
                        eraser: point.pen.eraser,
                        barrel: point.pen.barrel,
                        ..Default::default()
                    };
                    // Screen points per canvas pixel, so the stabilizer and
                    // spacing work in what the artist sees.
                    let zoom = if point.spread > 0.0 {
                        1.0 / point.spread
                    } else {
                        1.0
                    };
                    let Some(settings) = &self.stroke_settings else {
                        continue;
                    };
                    let dabs = if point.end {
                        self.stroke.finish_at_zoom(sample, &settings.brush, zoom)
                    } else {
                        self.stroke.sample_at_zoom(sample, &settings.brush, zoom)
                    };
                    self.deliver_canvas_dabs(dabs);
                    self.last_stroke_end = Some(sample);
                    self.model_view.model_last = Some((at, material));
                    self.paint_seams(&point.others, sample, point.end, reach);
                }
                _ => {
                    // Off the model: lift until it comes back.
                    self.stroke.reset();
                    self.model_view.model_last = None;
                    self.model_view.seams.clear();
                }
            }
            if point.end {
                self.finish_painted_stroke();
                self.model_view.model_stroke = false;
                self.model_view.model_last = None;
                self.model_view.seams.clear();
            }
        }
    }

    /// The dabs the tip lays across seams, each side its own stroke so its
    /// spacing carries on: a side the tip still covers continues the stroke
    /// that ended nearest; one it left is dropped.
    fn paint_seams(&mut self, others: &[([f32; 2], f32)], pen: Sample, end: bool, reach: f32) {
        let mut open = std::mem::take(&mut self.model_view.seams);
        let mut kept = Vec::with_capacity(others.len());
        for &(at, spread) in others {
            let near = open
                .iter()
                .position(|s| (s.last[0] - at[0]).hypot(s.last[1] - at[1]) <= reach);
            let mut seam = match near {
                Some(index) => open.swap_remove(index),
                None => SeamStroke {
                    stroke: Default::default(),
                    last: at,
                },
            };
            let sample = Sample {
                x: at[0],
                y: at[1],
                surface: Some(spread),
                ..pen
            };
            let Some(settings) = &self.stroke_settings else {
                return;
            };
            let zoom = 1.0 / spread.max(0.02);
            let dabs = if end {
                seam.stroke.finish_at_zoom(sample, &settings.brush, zoom)
            } else {
                seam.stroke.sample_at_zoom(sample, &settings.brush, zoom)
            };
            self.deliver_canvas_dabs(dabs);
            seam.last = at;
            kept.push(seam);
        }
        if !end {
            self.model_view.seams = kept;
        }
    }

    /// Fills the texture island under `pos` on the picture with the current
    /// color, on the active layer: one undo step, through the selection and
    /// the layer's locks, as the Lasso tool fills.
    pub(crate) fn fill_model_island(&mut self, pos: egui::Pos2) {
        let canvas = [self.doc.width, self.doc.height];
        let Some((surface, _)) = self.model_view.surface_once(pos, canvas) else {
            return;
        };
        if self.canvas_edit_ticket.is_some() {
            self.status = "Wait for the canvas bounds change to finish".into();
            return;
        }
        let paint_target = self.input_stroke_target();
        if let Some(blocker) = self.stroke_target_blocker(paint_target, false) {
            self.status = blocker.into();
            return;
        }
        let Some(target) = self.input_target() else {
            self.status = "Selected layer no longer exists".into();
            return;
        };
        let Some(cover) = self.model_view.island_cover(surface.triangle, canvas) else {
            return;
        };
        let mask =
            match dudel_core::selection_mask::Mask::from_coverage(canvas[0], canvas[1], cover) {
                Ok(mask) => mask,
                Err(error) => {
                    self.status = error;
                    return;
                }
            };
        self.close_input_gestures();
        let edit = crate::document_edits::Edit::ShapePaint {
            mask,
            settings: dudel_core::lasso_paint::Settings {
                target,
                paint_target,
                color: self.paint_color(),
                opacity: self.brush.opacity,
                erase: false,
            },
        };
        if self.dispatch_document_edit(edit, "Filled the island", "Fill made no changes") {
            self.note_recent_color();
        }
    }

    /// Starts a stroke with the brush in hand (the eraser's while the Eraser
    /// tool is chosen or the pen's eraser end is down), as a press on the
    /// canvas would.
    fn begin_model_stroke(&mut self, eraser_end: bool) {
        if let Some(blocker) = self
            .canvas_paint_blocker()
            .or_else(|| self.vector_stroke_blocker())
        {
            self.status = blocker.into();
            return;
        }
        let erase = self.tool == Tool::Eraser || eraser_end;
        if erase && self.input_stroke_target().is_raster() && self.input_alpha_locked() {
            self.status = "Alpha lock protects transparency — turn it off to erase".into();
            return;
        }
        let brush = if eraser_end {
            self.eraser_for_stroke().into_owned()
        } else {
            self.brush.clone()
        };
        let settings = crate::stroke_buffer::Settings {
            target: self.input_stroke_target(),
            brush,
            color: self.paint_color(),
            secondary: self.secondary_paint_color(),
            erase,
            layer: self.input_layer().unwrap_or(self.doc.active),
            symmetry: Default::default(),
        };
        self.stroke.reset();
        if self.begin_canvas_stroke(settings) {
            self.model_view.model_stroke = true;
            self.model_view.model_last = None;
            if !erase {
                self.note_recent_color();
            }
        }
    }
}

/// The 3D window's Layout placement controls: arranging on the canvas, and
/// once the layout is off the whole canvas, numbers for exact placing.
pub(crate) fn placement_ui(
    ui: &mut egui::Ui,
    placement: &mut Placement,
    arranging: &mut bool,
    canvas: [usize; 2],
) {
    use crate::model_layer_ui::{room, row_buttons, setting_row};
    let height = ui.spacing().interact_size.y;
    setting_row(ui, "Placement", |ui| {
        let label = if *arranging {
            "Done arranging"
        } else {
            "Arrange on canvas"
        };
        if ui
            .add_sized(
                [room(ui), height],
                egui::Button::new(label).selected(*arranging),
            )
            .on_hover_text(
                "Drag the layout's square on the canvas to move it, or a corner to scale it.                  The canvas paints nothing meanwhile.",
            )
            .clicked()
        {
            *arranging = !*arranging;
        }
    });
    if !*arranging && placement.is_identity() {
        return;
    }
    setting_row(ui, "", |ui| {
        match row_buttons(
            ui,
            &[
                ("Turn", "A quarter turn clockwise"),
                ("Mirror", "Left to right"),
                ("Reset", "The layout on the whole canvas again"),
            ],
        ) {
            Some(0) => placement.turns = (placement.turns + 1) % 4,
            Some(1) => placement.mirror = !placement.mirror,
            Some(_) => *placement = Placement::default(),
            None => {}
        }
    });
    // The corner in canvas pixels and the size in percent of the canvas,
    // shown whole: only shown, so the layout never snaps to them.
    let whole = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{v:.0}");
    let [w, h] = canvas.map(|v| v as f32);
    setting_row(ui, "Corner", |ui| {
        let gap = ui.spacing().item_spacing.x;
        let each = ((room(ui) - gap) / 2.0).max(40.0);
        let mut x = placement.offset[0] * w;
        let mut y = placement.offset[1] * h;
        if ui
            .add_sized([each, height], corner_number(&mut x, "x"))
            .on_hover_text("From the canvas's left edge")
            .changed()
        {
            placement.offset[0] = x / w;
        }
        if ui
            .add_sized([each, height], corner_number(&mut y, "y"))
            .on_hover_text("From the canvas's top edge")
            .changed()
        {
            placement.offset[1] = y / h;
        }
    });
    setting_row(ui, "Size", |ui| {
        let mut percent = placement.scale[0] * 100.0;
        if ui
            .add_sized(
                [72.0, height],
                egui::DragValue::new(&mut percent)
                    .range(2.0..=1000.0)
                    .speed(0.5)
                    .custom_formatter(whole)
                    .suffix(" %"),
            )
            .on_hover_text("Of the canvas's width")
            .changed()
        {
            let ratio = placement.scale[1] / placement.scale[0];
            placement.scale = [percent / 100.0, percent / 100.0 * ratio];
        }
    });
}

/// A corner coordinate in canvas pixels, shown whole.
fn corner_number<'a>(value: &'a mut f32, axis: &str) -> egui::DragValue<'a> {
    egui::DragValue::new(value)
        .speed(1.0)
        .custom_formatter(|v, _| format!("{v:.0}"))
        .prefix(format!("{axis} "))
        .suffix(" px")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_moves_the_square_and_a_corner_scales_it_about_the_opposite() {
        let size = [1000.0, 500.0];
        let start = Placement::default();
        let moved = dragged(Grab::Move, start, [100.0, 100.0], [350.0, 150.0], size);
        assert_eq!(moved.offset, [0.25, 0.1]);
        assert_eq!(moved.scale, [1.0, 1.0]);
        // The bottom-right corner pulled halfway in: half size, top-left kept.
        let half = dragged(
            Grab::Corner(2),
            start,
            [1000.0, 500.0],
            [500.0, 250.0],
            size,
        );
        assert!(
            (half.scale[0] - 0.5).abs() < 1e-5 && (half.scale[1] - 0.5).abs() < 1e-5,
            "{half:?}"
        );
        assert!(half.offset[0].abs() < 1e-5 && half.offset[1].abs() < 1e-5);
        // The top-left corner: the bottom-right stays put.
        let shrunk = dragged(Grab::Corner(0), start, [0.0, 0.0], [500.0, 250.0], size);
        let after = corners(&shrunk, size);
        assert!(
            (after[2][0] - 1000.0).abs() < 1e-3 && (after[2][1] - 500.0).abs() < 1e-3,
            "{after:?}"
        );
        // Never turned inside out or to nothing.
        let flat = dragged(
            Grab::Corner(2),
            start,
            [1000.0, 500.0],
            [-400.0, -400.0],
            size,
        );
        assert!(flat.scale[0] >= SMALLEST - 1e-6 && flat.scale[1] >= SMALLEST - 1e-6);
        // Turned a quarter, a corner still scales about its opposite.
        let turned = Placement { turns: 1, ..start };
        let before = corners(&turned, size);
        let scaled = dragged(
            Grab::Corner(1),
            turned,
            before[1],
            [
                before[1][0] * 0.5 + before[3][0] * 0.5,
                before[1][1] * 0.5 + before[3][1] * 0.5,
            ],
            size,
        );
        let after = corners(&scaled, size);
        assert!(
            (after[3][0] - before[3][0]).abs() < 1e-2 && (after[3][1] - before[3][1]).abs() < 1e-2
        );
    }

    #[test]
    fn texture_points_land_on_the_canvas_where_the_layout_is_placed() {
        let half = Placement {
            offset: [0.5, 0.0],
            scale: [0.5, 0.5],
            ..Placement::default()
        };
        assert_eq!(canvas_point(&half, [0.5, 0.5], [800, 400]), [600.0, 100.0]);
        // Repeating: a point past the canvas wraps round.
        assert_eq!(
            canvas_point(&Placement::default(), [1.25, -0.25], [800, 400]),
            [200.0, 300.0]
        );
    }

    #[test]
    fn the_tip_on_the_surface_is_never_wider_on_screen_than_the_brush() {
        let hit = |uv_per_pixel, facing| crate::mesh_render::Hit {
            material: 0,
            uv: [0.5, 0.5],
            triangle: 0,
            uv_per_pixel,
            facing,
        };
        // A texture twice as dense across as down: one screen point is two
        // canvas pixels across and one down.
        let surface = Surface::new(
            &Placement::default(),
            &hit([[0.01, 0.0], [0.0, 0.01]], 1.0),
            [1.0, 1.0],
            [200, 100],
        );
        assert_eq!(surface.at, [100.0, 50.0]);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let [across, down] = surface.jacobian;
        assert!(close(across[0], 2.0) && close(across[1], 0.0), "{across:?}");
        assert!(close(down[0], 0.0) && close(down[1], 1.0), "{down:?}");
        let [most, least] = surface.stretches();
        assert!((most - 2.0).abs() < 1e-4 && (least - 1.0).abs() < 1e-4);
        assert_eq!(surface.spread(), least);
        let back = surface.to_screen([2.0, 0.0]);
        assert!(close(back.x, 1.0) && close(back.y, 0.0), "{back:?}");
        assert!(surface.paintable());
        // Turned and sheared any way, a tip of radius 10 scaled by the
        // spread reaches 10 points on screen at most, and does reach it.
        for uv_per_pixel in [
            [[0.01, 0.003], [-0.002, 0.004]],
            [[-0.02, 0.0], [0.001, 0.005]],
            [[0.0, 0.01], [0.01, 0.0]],
        ] {
            let surface = Surface::new(
                &Placement {
                    turns: 1,
                    mirror: true,
                    ..Placement::default()
                },
                &hit(uv_per_pixel, 0.6),
                [1.5, 1.5],
                [300, 200],
            );
            let spread = surface.spread();
            let reach = (0..360)
                .map(|degree| {
                    let (sin, cos) = (degree as f32).to_radians().sin_cos();
                    surface
                        .to_screen([10.0 * cos * spread, 10.0 * sin * spread])
                        .length()
                })
                .fold(0.0_f32, f32::max);
            assert!((reach - 10.0).abs() < 0.05, "{reach} for {uv_per_pixel:?}");
        }
        // Nearly edge on: not painted.
        let edge = Surface::new(
            &Placement::default(),
            &hit([[0.01, 0.0], [0.0, 0.01]], 0.1),
            [1.0, 1.0],
            [200, 100],
        );
        assert!(!edge.paintable());
    }

    #[test]
    fn a_press_inside_the_square_holds_it() {
        let quad = [
            egui::pos2(0.0, 0.0),
            egui::pos2(10.0, 0.0),
            egui::pos2(10.0, 10.0),
            egui::pos2(0.0, 10.0),
        ];
        assert!(inside(&quad, egui::pos2(5.0, 5.0)));
        assert!(!inside(&quad, egui::pos2(15.0, 5.0)));
        let mut reversed = quad;
        reversed.reverse();
        assert!(inside(&reversed, egui::pos2(5.0, 5.0)));
    }
}
