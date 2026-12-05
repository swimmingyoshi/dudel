//! What the node editors share: the view of a node canvas (pan and zoom),
//! and the look of its grid, wires, nodes and ports. The brush graph editor
//! in Brush Studio and the texture graph editor both draw with these, so
//! their canvases look and move alike.
use crate::egui;

pub(crate) const NODE_WIDTH: f32 = 132.0;
pub(crate) const HEADER: f32 = 22.0;
pub(crate) const ROW: f32 = 20.0;
pub(crate) const PORT: f32 = 5.0;

/// Where a node canvas is on screen and how it is panned and zoomed.
#[derive(Debug)]
pub(crate) struct View {
    pub(crate) pan: egui::Vec2,
    pub(crate) zoom: f32,
    /// Screen rectangle of the canvas, as last drawn.
    pub(crate) canvas: egui::Rect,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pan: egui::Vec2::ZERO,
            zoom: 1.0,
            canvas: egui::Rect::ZERO,
        }
    }
}

impl View {
    pub(crate) fn zoom(&self) -> f32 {
        if self.zoom > 0.0 { self.zoom } else { 1.0 }
    }
    pub(crate) fn to_screen(&self, p: [f32; 2]) -> egui::Pos2 {
        self.canvas.min + self.pan + egui::vec2(p[0], p[1]) * self.zoom()
    }
    pub(crate) fn to_graph(&self, p: egui::Pos2) -> [f32; 2] {
        let v = (p - self.canvas.min - self.pan) / self.zoom();
        [v.x, v.y]
    }
    /// Zooms by a wheel `scroll` about the screen point `pointer`.
    pub(crate) fn zoom_at(&mut self, pointer: egui::Pos2, scroll: f32) {
        let before = self.to_graph(pointer);
        self.zoom = (self.zoom() * (scroll * 0.002).exp()).clamp(0.3, 2.5);
        let after = self.to_screen(before);
        self.pan += pointer - after;
    }
    /// Shows all of `bounds` (graph space), at most at full size.
    pub(crate) fn fit(&mut self, bounds: egui::Rect) {
        if !bounds.is_positive() {
            self.zoom = 1.0;
            self.pan = egui::vec2(16.0, 16.0);
            return;
        }
        let room = self.canvas.size() - egui::vec2(32.0, 32.0);
        self.zoom = (room.x / bounds.width())
            .min(room.y / bounds.height())
            .clamp(0.4, 1.0);
        self.pan = self.canvas.size() / 2.0 - bounds.center().to_vec2() * self.zoom;
    }
    /// Input `port` of the node whose top left is `at`.
    pub(crate) fn input_at(&self, at: [f32; 2], port: u8) -> egui::Pos2 {
        self.to_screen(at) + egui::vec2(0.0, HEADER + (f32::from(port) + 0.5) * ROW) * self.zoom()
    }
    /// Output `index` of the node whose top left is `at`.
    pub(crate) fn output_at(&self, at: [f32; 2], index: u8) -> egui::Pos2 {
        self.to_screen(at)
            + egui::vec2(NODE_WIDTH, HEADER + (f32::from(index) + 0.5) * ROW) * self.zoom()
    }
    /// How near a port the pointer must be to take it.
    pub(crate) fn reach(&self) -> f32 {
        (PORT + 4.0) * self.zoom().max(1.0)
    }
}

/// A node's size with `rows` port rows and a footer line.
pub(crate) fn node_size(rows: u8) -> egui::Vec2 {
    egui::vec2(NODE_WIDTH, HEADER + (f32::from(rows.max(1)) + 1.0) * ROW)
}

/// The canvas background and a dot grid that pans and zooms with the nodes.
pub(crate) fn paint_grid(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    rect: egui::Rect,
    view: &View,
) {
    painter.rect_filled(rect, 4.0, visuals.extreme_bg_color);
    let step = 24.0 * view.zoom();
    if step >= 8.0 {
        let dot = visuals.weak_text_color().gamma_multiply(0.35);
        let offset = egui::vec2(view.pan.x.rem_euclid(step), view.pan.y.rem_euclid(step));
        let mut y = rect.top() + offset.y;
        while y < rect.bottom() {
            let mut x = rect.left() + offset.x;
            while x < rect.right() {
                painter.circle_filled(egui::pos2(x, y), 1.0, dot);
                x += step;
            }
            y += step;
        }
    }
}

/// The stroke wires are drawn with.
pub(crate) fn wire_stroke(visuals: &egui::Visuals, zoom: f32) -> egui::Stroke {
    egui::Stroke::new(
        2.0 * zoom.max(0.6),
        visuals.text_color().gamma_multiply(0.8),
    )
}

/// A wire from an output at `a` to an input at `b`.
pub(crate) fn paint_wire(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    stroke: egui::Stroke,
    zoom: f32,
) {
    let bend = ((b.x - a.x).abs() * 0.5).max(30.0 * zoom);
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [a, a + egui::vec2(bend, 0.0), b - egui::vec2(bend, 0.0), b],
        false,
        egui::Color32::TRANSPARENT,
        stroke,
    ));
}

/// The selection box while it is dragged out.
pub(crate) fn paint_selection_box(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    area: egui::Rect,
) {
    painter.rect(
        area,
        2.0,
        visuals.selection.bg_fill.gamma_multiply(0.25),
        egui::Stroke::new(1.0_f32, visuals.selection.stroke.color),
        egui::StrokeKind::Inside,
    );
}

/// A node's body and title bar; returns the title bar's rectangle.
pub(crate) fn paint_frame(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    r: egui::Rect,
    zoom: f32,
    border: egui::Stroke,
    header_fill: egui::Color32,
    title: &str,
) -> egui::Rect {
    painter.rect(
        r,
        6.0 * zoom,
        visuals.window_fill,
        border,
        egui::StrokeKind::Inside,
    );
    let header = egui::Rect::from_min_size(r.min, egui::vec2(r.width(), HEADER * zoom));
    painter.rect_filled(
        header.shrink(1.0),
        egui::CornerRadius {
            nw: (6.0 * zoom) as u8,
            ne: (6.0 * zoom) as u8,
            sw: 0,
            se: 0,
        },
        header_fill,
    );
    painter.text(
        header.left_center() + egui::vec2(8.0 * zoom, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(12.0 * zoom),
        visuals.strong_text_color(),
    );
    header
}

/// An input dot with its name; filled when a wire comes in.
pub(crate) fn paint_input(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    p: egui::Pos2,
    zoom: f32,
    name: &str,
    linked: bool,
) {
    painter.circle(
        p,
        PORT * zoom,
        if linked {
            visuals.text_color()
        } else {
            visuals.extreme_bg_color
        },
        egui::Stroke::new(1.5_f32, visuals.text_color()),
    );
    painter.text(
        p + egui::vec2(10.0 * zoom, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        small(zoom),
        if linked {
            visuals.text_color()
        } else {
            visuals.weak_text_color()
        },
    );
}

/// An output dot.
pub(crate) fn paint_output(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    p: egui::Pos2,
    zoom: f32,
) {
    painter.circle(p, PORT * zoom, visuals.text_color(), egui::Stroke::NONE);
}

/// A line of text in a node's footer: a setting, or a problem.
pub(crate) fn paint_footer(
    painter: &egui::Painter,
    r: egui::Rect,
    zoom: f32,
    text: String,
    color: egui::Color32,
) {
    painter.text(
        r.left_bottom() + egui::vec2(8.0 * zoom, -ROW * zoom / 2.0),
        egui::Align2::LEFT_CENTER,
        text,
        small(zoom),
        color,
    );
}

/// The small text on nodes.
pub(crate) fn small(zoom: f32) -> egui::FontId {
    egui::FontId::proportional(11.0 * zoom)
}
