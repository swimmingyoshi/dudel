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
//! for any stroke. Where the pen crosses a seam (two points of the model far
//! apart on the canvas) or leaves the model, the line breaks instead of
//! drawing across the canvas.
use crate::{Dudel, egui, mesh_render::Placement, tools::Tool};

/// A point painted on the model: where it lands on the canvas, in canvas
/// pixels, or None off the model; and where the stroke starts and ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ModelPoint {
    pub at: Option<[f32; 2]>,
    pub material: Option<u16>,
    pub start: bool,
    pub end: bool,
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
        self.model_view.model_stroke
    }

    /// Paints the points the pen made on the model, on the canvas.
    pub(crate) fn model_paint(&mut self, points: Vec<ModelPoint>) {
        let size = [self.doc.width as f32, self.doc.height as f32];
        let longest = size[0].max(size[1]);
        for point in points {
            if point.start {
                self.finish_painted_stroke();
                self.begin_model_stroke();
            }
            if !self.model_view.model_stroke || !self.stroking {
                self.model_view.model_stroke = false;
                continue;
            }
            match (point.at, point.material) {
                (Some(at), Some(material)) => {
                    // A seam, or another part: the line starts again here.
                    let broken = self.model_view.model_last.is_some_and(|(last, part)| {
                        part != material
                            || (last[0] - at[0]).hypot(last[1] - at[1]) > SEAM * longest
                    });
                    if broken {
                        self.stroke.reset();
                    }
                    let pressure = self.input.diagnostics.pressure.filter(|p| *p > 0.0);
                    let sample = crate::stroke::Sample {
                        x: at[0],
                        y: at[1],
                        pressure: pressure.unwrap_or(1.0),
                        pressure_known: pressure.is_some(),
                        ..Default::default()
                    };
                    let brush = match &self.stroke_settings {
                        Some(settings) => settings.brush.clone(),
                        None => continue,
                    };
                    let dabs = if point.end {
                        self.stroke.finish_at_zoom(sample, &brush, 1.0)
                    } else {
                        self.stroke.sample_at_zoom(sample, &brush, 1.0)
                    };
                    self.deliver_canvas_dabs(dabs);
                    self.last_stroke_end = Some(sample);
                    self.model_view.model_last = Some((at, material));
                }
                _ => {
                    // Off the model: lift until it comes back.
                    self.stroke.reset();
                    self.model_view.model_last = None;
                }
            }
            if point.end {
                self.finish_painted_stroke();
                self.model_view.model_stroke = false;
                self.model_view.model_last = None;
            }
        }
    }

    /// Starts a stroke with the brush in hand (the eraser's while the Eraser
    /// tool is chosen), as a press on the canvas would.
    fn begin_model_stroke(&mut self) {
        if let Some(blocker) = self.vector_stroke_blocker() {
            self.status = blocker.into();
            return;
        }
        let erase = self.tool == Tool::Eraser;
        let settings = crate::stroke_buffer::Settings {
            target: self.input_stroke_target(),
            brush: self.brush.clone(),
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

/// The 3D window's Layout placement controls.
pub(crate) fn placement_ui(
    ui: &mut egui::Ui,
    placement: &mut Placement,
    arranging: &mut bool,
    canvas: [usize; 2],
) {
    ui.horizontal_wrapped(|ui| {
        let label = if *arranging {
            "Done arranging"
        } else {
            "Arrange on canvas"
        };
        if ui
            .add(egui::Button::new(label).selected(*arranging))
            .on_hover_text(
                "Drag the layout's square on the canvas to move it, or a corner to scale it. \
                 The canvas paints nothing meanwhile.",
            )
            .clicked()
        {
            *arranging = !*arranging;
        }
        if ui
            .button("Turn")
            .on_hover_text("A quarter turn clockwise")
            .clicked()
        {
            placement.turns = (placement.turns + 1) % 4;
        }
        if ui.button("Mirror").on_hover_text("Left to right").clicked() {
            placement.mirror = !placement.mirror;
        }
        if ui
            .add_enabled(!placement.is_identity(), egui::Button::new("Reset"))
            .on_hover_text("The layout on the whole canvas again")
            .clicked()
        {
            *placement = Placement::default();
        }
    });
    // Numbers for exact placing: the corner in canvas pixels, the size in
    // percent of the canvas.
    ui.horizontal_wrapped(|ui| {
        let [w, h] = canvas.map(|v| v as f32);
        let mut x = placement.offset[0] * w;
        let mut y = placement.offset[1] * h;
        ui.label("At");
        if ui
            .add(
                egui::DragValue::new(&mut x)
                    .speed(1.0)
                    .fixed_decimals(0)
                    .suffix(" px"),
            )
            .changed()
        {
            placement.offset[0] = x / w;
        }
        if ui
            .add(
                egui::DragValue::new(&mut y)
                    .speed(1.0)
                    .fixed_decimals(0)
                    .suffix(" px"),
            )
            .changed()
        {
            placement.offset[1] = y / h;
        }
        ui.label("Size");
        let mut percent = placement.scale[0] * 100.0;
        if ui
            .add(
                egui::DragValue::new(&mut percent)
                    .range(2.0..=1000.0)
                    .speed(0.5)
                    .fixed_decimals(0)
                    .suffix(" %"),
            )
            .changed()
        {
            let ratio = placement.scale[1] / placement.scale[0];
            placement.scale = [percent / 100.0, percent / 100.0 * ratio];
        }
    });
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
