//! Clean shapes painted with the current brush: shapes dragged out with the
//! Brush or Eraser set to Line, Rectangle or Ellipse, and shapes recognized
//! in a freehand stroke the pen holds still at the end of ("hold to snap").
//!
//! Everything here is in document pixels. The app turns a shape into the
//! points of an ordinary stroke, so it paints like any other stroke and is one
//! undo step.

/// What a Brush or Eraser drag draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StrokeShape {
    #[default]
    Freehand,
    Line,
    Rectangle,
    Ellipse,
    /// Straight lines through points tapped one by one.
    Polyline,
}

impl StrokeShape {
    pub const ALL: [Self; 5] = [
        Self::Freehand,
        Self::Line,
        Self::Rectangle,
        Self::Ellipse,
        Self::Polyline,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Freehand => "Freehand",
            Self::Line => "Line",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Polyline => "Polyline",
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            Self::Freehand => "Paint where the pen goes",
            Self::Line => "Drag a straight line · Shift keeps it to 15° steps",
            Self::Rectangle => "Drag a rectangle corner to corner · Shift makes a square",
            Self::Ellipse => "Drag an ellipse inside its box · Shift makes a circle",
            Self::Polyline => {
                "Tap point by point · tap the last point again or press Enter to finish, \
                 tap the first point to close · Backspace takes a point back, Esc cancels · \
                 Shift keeps lines to 15° steps"
            }
        }
    }
}

/// A clean shape in document pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Line([f32; 2], [f32; 2]),
    /// Corners in drawing order; `closed` joins the last one to the first.
    Polygon {
        points: Vec<[f32; 2]>,
        closed: bool,
    },
    /// `start` is the angle, in radians on the ellipse's own axes, where
    /// the stroke begins and ends.
    Ellipse {
        center: [f32; 2],
        radii: [f32; 2],
        angle: f32,
        start: f32,
    },
}

/// Shift steps for dragged lines.
const LINE_STEP: f32 = std::f32::consts::PI / 12.0;

impl Shape {
    /// The shape a drag from `from` to `to` draws. `constrain` keeps lines to
    /// 15° steps and boxes square; `centered` grows boxes from `from`.
    pub fn drag(
        kind: StrokeShape,
        from: [f32; 2],
        to: [f32; 2],
        constrain: bool,
        centered: bool,
    ) -> Option<Self> {
        let mut delta = sub(to, from);
        match kind {
            StrokeShape::Freehand | StrokeShape::Polyline => None,
            StrokeShape::Line => {
                if constrain {
                    let length = len(delta);
                    let angle = (delta[1].atan2(delta[0]) / LINE_STEP).round() * LINE_STEP;
                    delta = [length * angle.cos(), length * angle.sin()];
                }
                Some(Self::Line(from, add(from, delta)))
            }
            StrokeShape::Rectangle | StrokeShape::Ellipse => {
                if constrain {
                    let side = delta[0].abs().max(delta[1].abs());
                    delta = [side.copysign(delta[0]), side.copysign(delta[1])];
                }
                let (a, b) = if centered {
                    (sub(from, delta), add(from, delta))
                } else {
                    (from, add(from, delta))
                };
                Some(if kind == StrokeShape::Rectangle {
                    // Starts at the corner the drag started from.
                    let points = if centered {
                        vec![a, [b[0], a[1]], b, [a[0], b[1]]]
                    } else {
                        vec![
                            from,
                            [from[0] + delta[0], from[1]],
                            add(from, delta),
                            [from[0], from[1] + delta[1]],
                        ]
                    };
                    Self::Polygon {
                        points,
                        closed: true,
                    }
                } else {
                    Self::Ellipse {
                        center: mid(a, b),
                        radii: [(b[0] - a[0]).abs() / 2.0, (b[1] - a[1]).abs() / 2.0],
                        angle: 0.0,
                        // Top of the ellipse, where a hand usually starts one.
                        start: -std::f32::consts::FRAC_PI_2,
                    }
                })
            }
        }
    }

    /// Points along the shape no further than `step` apart, first to last;
    /// a closed shape ends where it started.
    pub fn outline(&self, step: f32) -> Vec<[f32; 2]> {
        let step = if step.is_finite() && step > 0.01 {
            step
        } else {
            1.0
        };
        match self {
            Self::Line(a, b) => vec![*a, *b],
            Self::Polygon { points, closed } => {
                let mut out = points.clone();
                if *closed && let Some(first) = points.first() {
                    out.push(*first);
                }
                out
            }
            Self::Ellipse {
                center,
                radii,
                angle,
                start,
            } => {
                // Equal angle steps are furthest apart along the long sides,
                // where the curve moves at the larger radius per radian.
                let (a, b) = (radii[0].max(0.0), radii[1].max(0.0));
                let count =
                    ((std::f32::consts::TAU * a.max(b) / step).ceil() as usize).clamp(24, 8192);
                let (sin, cos) = angle.sin_cos();
                (0..=count)
                    .map(|i| {
                        let t = start + std::f32::consts::TAU * i as f32 / count as f32;
                        let (u, v) = (a * t.cos(), b * t.sin());
                        [center[0] + u * cos - v * sin, center[1] + u * sin + v * cos]
                    })
                    .collect()
            }
        }
    }

    /// The shape scaled by `scale` and turned by `turn` radians about `pivot`:
    /// a snapped shape follows the pen this way.
    pub fn transformed(&self, pivot: [f32; 2], scale: f32, turn: f32) -> Self {
        let (sin, cos) = turn.sin_cos();
        let map = |p: [f32; 2]| {
            let d = sub(p, pivot);
            [
                pivot[0] + scale * (d[0] * cos - d[1] * sin),
                pivot[1] + scale * (d[0] * sin + d[1] * cos),
            ]
        };
        match self {
            Self::Line(a, b) => Self::Line(map(*a), map(*b)),
            Self::Polygon { points, closed } => Self::Polygon {
                points: points.iter().map(|p| map(*p)).collect(),
                closed: *closed,
            },
            Self::Ellipse {
                center,
                radii,
                angle,
                start,
            } => Self::Ellipse {
                center: map(*center),
                radii: [radii[0] * scale, radii[1] * scale],
                angle: angle + turn,
                start: *start,
            },
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Line(..) => "line",
            Self::Polygon { points, closed } => match (points.len(), closed) {
                (3, true) => "triangle",
                (4, true) if is_rectangle(points) => "rectangle",
                (_, true) => "polygon",
                _ => "polyline",
            },
            Self::Ellipse { radii, .. } if radii[0] == radii[1] => "circle",
            Self::Ellipse { .. } => "ellipse",
        }
    }
}

fn is_rectangle(points: &[[f32; 2]]) -> bool {
    (0..4).all(|i| {
        let a = sub(points[(i + 1) % 4], points[i]);
        let b = sub(points[(i + 2) % 4], points[(i + 1) % 4]);
        dot(a, b).abs() <= 1e-3 * len(a) * len(b)
    })
}

/// Recognition settings for hold to snap.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// Screen pixels per document pixel, so small shapes on screen are left alone.
    pub zoom: f32,
}

/// Shapes smaller than this on screen stay freehand.
const MIN_SCREEN: f32 = 24.0;
/// Mean distance from a line, as a share of its length, that still reads as
/// a line drawn by hand.
const LINE_ERROR: f32 = 0.035;
/// Mean distance from the outline, as a share of the shape's size, for
/// closed shapes and polylines.
const CLOSED_ERROR: f32 = 0.04;
const POLYLINE_ERROR: f32 = 0.015;
/// Corners turn at least this much, so a curve is not read as corners.
const CORNER_TURN: f32 = 0.6;
/// Rectangles whose sides are this close to the canvas axes line up with them.
const AXIS_SNAP: f32 = 0.09;
/// Ellipses this close to round become circles.
const ROUND: f32 = 0.06;

/// The clean shape a hand-drawn stroke looks like, or None to keep it.
pub fn fit(points: &[[f32; 2]], settings: Fit) -> Option<Shape> {
    let points = dedup(points);
    if points.len() < 2 {
        return None;
    }
    let zoom = if settings.zoom.is_finite() && settings.zoom > 0.0 {
        settings.zoom
    } else {
        1.0
    };
    let (low, high) = bounds(&points);
    let size = len(sub(high, low));
    if size * zoom < MIN_SCREEN {
        return None;
    }
    let first = points[0];
    let last = *points.last().unwrap();
    let path = path_length(&points);
    let gap = len(sub(last, first));
    // A loop comes back near its start after going well away from it.
    let closed = gap <= 0.2 * size.max(path / 4.0) && path >= 2.0 * size;
    if !closed {
        // A line from end to end.
        let chord = gap.max(1e-6);
        let error = points
            .iter()
            .map(|p| segment_distance(*p, first, last))
            .sum::<f32>()
            / points.len() as f32;
        if error <= LINE_ERROR * chord && path <= 1.3 * chord {
            return Some(Shape::Line(first, last));
        }
        // A few straight pieces with clear corners.
        let corners = simplify(&points, 0.04 * size);
        if (3..=5).contains(&corners.len())
            && sharp(&corners, false)
            && polyline_error(&points, &corners, false) <= POLYLINE_ERROR * size
        {
            return Some(Shape::Polygon {
                points: corners,
                closed: false,
            });
        }
        return None;
    }
    let polygon = closed_polygon(&points, size);
    let ellipse = fit_ellipse(&points, first);
    let polygon_error = polygon
        .as_ref()
        .map(|corners| polyline_error(&points, corners, true) / size);
    let ellipse_error = ellipse.as_ref().map(|(_, error)| error / size);
    match (polygon, polygon_error, ellipse, ellipse_error) {
        (Some(corners), Some(p), _, e) if p <= CLOSED_ERROR && e.is_none_or(|e| p < e) => {
            Some(Shape::Polygon {
                points: regular(corners),
                closed: true,
            })
        }
        (_, _, Some((shape, _)), Some(e)) if e <= CLOSED_ERROR => Some(shape),
        _ => None,
    }
}

/// Triangle or quadrilateral corners of a closed stroke, starting nearest its
/// first point.
fn closed_polygon(points: &[[f32; 2]], size: f32) -> Option<Vec<[f32; 2]>> {
    // Split the loop at the point furthest from the start; simplify each half.
    let first = points[0];
    let far = (0..points.len())
        .max_by(|a, b| len(sub(points[*a], first)).total_cmp(&len(sub(points[*b], first))))?;
    let mut loop_points = points.to_vec();
    loop_points.push(first);
    let tolerance = 0.06 * size;
    let mut corners = simplify(&loop_points[..=far], tolerance);
    let rest = simplify(&loop_points[far..], tolerance);
    corners.extend_from_slice(&rest[1..]);
    corners.pop(); // the start again
    // The start and end usually sit partway along a side, not on a corner:
    // drop points the outline barely turns at.
    let mut changed = true;
    while changed && corners.len() > 3 {
        changed = false;
        for i in 0..corners.len() {
            let n = corners.len();
            let (a, b, c) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
            if turn(a, b, c) < CORNER_TURN {
                corners.remove(i);
                changed = true;
                break;
            }
        }
    }
    ((3..=4).contains(&corners.len()) && sharp(&corners, true)).then_some(corners)
}

/// A quadrilateral with near-right corners becomes a true rectangle, lined
/// up with the canvas when its sides nearly are.
fn regular(corners: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    if corners.len() != 4 {
        return corners;
    }
    let right = (0..4).all(|i| {
        let a = sub(corners[(i + 1) % 4], corners[i]);
        let b = sub(corners[(i + 2) % 4], corners[(i + 1) % 4]);
        (dot(a, b) / (len(a) * len(b)).max(1e-6)).abs() < 0.26 // within 15°
    });
    if !right {
        return corners;
    }
    // Side direction, averaged on a quarter turn so all four sides agree.
    let (mut s, mut c) = (0.0f32, 0.0f32);
    for i in 0..4 {
        let d = sub(corners[(i + 1) % 4], corners[i]);
        let phi = 4.0 * d[1].atan2(d[0]);
        s += len(d) * phi.sin();
        c += len(d) * phi.cos();
    }
    let mut theta = s.atan2(c) / 4.0;
    if theta.abs() < AXIS_SNAP {
        theta = 0.0;
    }
    let (sin, cos) = theta.sin_cos();
    // Into the rectangle's own axes, where each side is a constant x or y.
    let local: Vec<[f32; 2]> = corners
        .iter()
        .map(|p| [p[0] * cos + p[1] * sin, -p[0] * sin + p[1] * cos])
        .collect();
    let mut xs: Vec<f32> = local.iter().map(|p| p[0]).collect();
    let mut ys: Vec<f32> = local.iter().map(|p| p[1]).collect();
    xs.sort_by(f32::total_cmp);
    ys.sort_by(f32::total_cmp);
    let (left, right) = ((xs[0] + xs[1]) / 2.0, (xs[2] + xs[3]) / 2.0);
    let (top, bottom) = ((ys[0] + ys[1]) / 2.0, (ys[2] + ys[3]) / 2.0);
    let back = |p: [f32; 2]| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
    // Each drawn corner moves to the rectangle corner on its side, so the
    // order the hand drew them in is kept.
    let mid_x = (left + right) / 2.0;
    let mid_y = (top + bottom) / 2.0;
    local
        .iter()
        .map(|p| {
            back([
                if p[0] < mid_x { left } else { right },
                if p[1] < mid_y { top } else { bottom },
            ])
        })
        .collect()
}

/// Least-squares ellipse on the stroke's principal axes, with the mean
/// distance of the stroke from it.
fn fit_ellipse(points: &[[f32; 2]], first: [f32; 2]) -> Option<(Shape, f32)> {
    // Weight each point by the path around it, so slow, dense parts of the
    // stroke do not pull the fit.
    let n = points.len();
    let weight = |i: usize| {
        let before = if i > 0 {
            len(sub(points[i], points[i - 1]))
        } else {
            0.0
        };
        let after = if i + 1 < n {
            len(sub(points[i + 1], points[i]))
        } else {
            0.0
        };
        (before + after) / 2.0
    };
    let total: f32 = (0..n).map(weight).sum();
    if total <= 0.0 {
        return None;
    }
    let mut center = [0.0f32; 2];
    for (i, p) in points.iter().enumerate() {
        let w = weight(i) / total;
        center[0] += w * p[0];
        center[1] += w * p[1];
    }
    let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
    for (i, p) in points.iter().enumerate() {
        let w = weight(i) / total;
        let d = sub(*p, center);
        xx += w * d[0] * d[0];
        xy += w * d[0] * d[1];
        yy += w * d[1] * d[1];
    }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let (sin, cos) = angle.sin_cos();
    let local = |p: [f32; 2]| {
        let d = sub(p, center);
        [d[0] * cos + d[1] * sin, -d[0] * sin + d[1] * cos]
    };
    // Solve A·u² + B·v² = 1 for A = 1/a², B = 1/b².
    let (mut suu, mut suv, mut svv, mut su, mut sv) = (0.0f32, 0.0, 0.0, 0.0, 0.0);
    for (i, p) in points.iter().enumerate() {
        let w = weight(i);
        let [u, v] = local(*p);
        let (u2, v2) = (u * u, v * v);
        suu += w * u2 * u2;
        suv += w * u2 * v2;
        svv += w * v2 * v2;
        su += w * u2;
        sv += w * v2;
    }
    let det = suu * svv - suv * suv;
    if det.abs() < f32::EPSILON * suu.max(svv).powi(2) {
        return None;
    }
    let a_inv = (su * svv - sv * suv) / det;
    let b_inv = (sv * suu - su * suv) / det;
    if a_inv <= 0.0 || b_inv <= 0.0 {
        return None;
    }
    let mut radii = [a_inv.sqrt().recip(), b_inv.sqrt().recip()];
    let mut error = 0.0;
    for (i, p) in points.iter().enumerate() {
        let [u, v] = local(*p);
        let r = (u * u * a_inv + v * v * b_inv).sqrt();
        // Distance along the ray from the center, close to the true distance
        // for the near-round shapes a hand draws.
        error += weight(i) * (r - 1.0).abs() * len([u, v]) / r.max(1e-6);
    }
    error /= total;
    let mut angle = angle;
    if (radii[0] - radii[1]).abs() <= ROUND * radii[0].max(radii[1]) {
        let r = (radii[0] + radii[1]) / 2.0;
        radii = [r, r];
        angle = 0.0;
    } else if angle.abs() < AXIS_SNAP {
        angle = 0.0;
    }
    let (sin, cos) = angle.sin_cos();
    let d = sub(first, center);
    let start = ((-d[0] * sin + d[1] * cos) / radii[1].max(1e-6))
        .atan2((d[0] * cos + d[1] * sin) / radii[0].max(1e-6));
    Some((
        Shape::Ellipse {
            center,
            radii,
            angle,
            start,
        },
        error,
    ))
}

/// Douglas–Peucker: the points a polyline keeps within `tolerance`.
fn simplify(points: &[[f32; 2]], tolerance: f32) -> Vec<[f32; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((from, to)) = spans.pop() {
        let mut far = (0.0, 0);
        for i in from + 1..to {
            let d = segment_distance(points[i], points[from], points[to]);
            if d > far.0 {
                far = (d, i);
            }
        }
        if far.0 > tolerance {
            keep[far.1] = true;
            spans.push((from, far.1));
            spans.push((far.1, to));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// Every corner turns clearly (closed: including the corners at the join).
fn sharp(corners: &[[f32; 2]], closed: bool) -> bool {
    let n = corners.len();
    let range = if closed { 0..n } else { 1..n - 1 };
    range.into_iter().all(|i| {
        let a = corners[(i + n - 1) % n];
        let c = corners[(i + 1) % n];
        turn(a, corners[i], c) >= CORNER_TURN
    })
}

/// How far the path turns at `b`, in radians.
fn turn(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let (u, v) = (sub(b, a), sub(c, b));
    let (lu, lv) = (len(u), len(v));
    if lu < 1e-6 || lv < 1e-6 {
        return 0.0;
    }
    (dot(u, v) / (lu * lv)).clamp(-1.0, 1.0).acos()
}

/// Mean distance of `points` from the polyline through `corners`.
fn polyline_error(points: &[[f32; 2]], corners: &[[f32; 2]], closed: bool) -> f32 {
    let n = corners.len();
    let segments = if closed { n } else { n - 1 };
    points
        .iter()
        .map(|p| {
            (0..segments)
                .map(|i| segment_distance(*p, corners[i], corners[(i + 1) % n]))
                .fold(f32::INFINITY, f32::min)
        })
        .sum::<f32>()
        / points.len() as f32
}

fn dedup(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(points.len());
    for p in points {
        if !(p[0].is_finite() && p[1].is_finite()) {
            continue;
        }
        if out.last().is_none_or(|last| len(sub(*p, *last)) > 1e-3) {
            out.push(*p);
        }
    }
    out
}

fn bounds(points: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for p in points {
        low = [low[0].min(p[0]), low[1].min(p[1])];
        high = [high[0].max(p[0]), high[1].max(p[1])];
    }
    (low, high)
}

fn path_length(points: &[[f32; 2]]) -> f32 {
    points.windows(2).map(|w| len(sub(w[1], w[0]))).sum()
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = sub(b, a);
    let length = dot(ab, ab);
    let t = if length > 0.0 {
        (dot(sub(p, a), ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    len(sub(p, add(a, [ab[0] * t, ab[1] * t])))
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}
fn mid(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}
fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: [f32; 2]) -> f32 {
    a[0].hypot(a[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{PI, TAU};

    const FIT: Fit = Fit { zoom: 1.0 };

    /// Repeatable hand wobble: a few slow waves, as a real hand makes,
    /// rather than noise.
    fn wobble(t: f32, amount: f32) -> [f32; 2] {
        [
            amount * ((t * 7.3).sin() + 0.5 * (t * 17.9 + 1.0).sin()),
            amount * ((t * 5.1 + 2.0).cos() + 0.5 * (t * 13.7).sin()),
        ]
    }
    fn hand(points: impl Iterator<Item = [f32; 2]>, amount: f32) -> Vec<[f32; 2]> {
        points
            .enumerate()
            .map(|(i, p)| add(p, wobble(i as f32 * 0.05, amount)))
            .collect()
    }
    fn along(corners: &[[f32; 2]], each: usize) -> impl Iterator<Item = [f32; 2]> + '_ {
        corners.windows(2).flat_map(move |w| {
            (0..each).map(move |i| {
                let t = i as f32 / each as f32;
                [
                    w[0][0] + (w[1][0] - w[0][0]) * t,
                    w[0][1] + (w[1][1] - w[0][1]) * t,
                ]
            })
        })
    }
    fn circle(center: [f32; 2], radii: [f32; 2], turns: f32) -> impl Iterator<Item = [f32; 2]> {
        let n = (240.0 * turns) as usize;
        (0..=n).map(move |i| {
            let t = -PI / 2.0 + TAU * turns * i as f32 / 240.0;
            [
                center[0] + radii[0] * t.cos(),
                center[1] + radii[1] * t.sin(),
            ]
        })
    }

    #[test]
    fn a_shaky_straight_stroke_becomes_a_line_from_end_to_end() {
        let points = hand(along(&[[100.0, 100.0], [500.0, 300.0]], 200), 3.0);
        let Some(Shape::Line(a, b)) = fit(&points, FIT) else {
            panic!("{:?}", fit(&points, FIT));
        };
        assert_eq!(a, points[0]);
        assert_eq!(b, *points.last().unwrap());
    }

    #[test]
    fn a_curve_and_a_scribble_stay_freehand() {
        let arc: Vec<_> = circle([300.0, 300.0], [200.0, 200.0], 0.4).collect();
        assert_eq!(fit(&arc, FIT), None, "an open arc");
        let scribble = hand(
            (0..400).map(|i| {
                let t = i as f32 * 0.05;
                [200.0 + t * 30.0, 200.0 + 80.0 * (t * 3.0).sin()]
            }),
            1.0,
        );
        assert_eq!(fit(&scribble, FIT), None, "a wave");
    }

    #[test]
    fn small_strokes_on_screen_stay_freehand() {
        let points: Vec<_> = along(&[[10.0, 10.0], [30.0, 10.0]], 20).collect();
        assert_eq!(fit(&points, FIT), None);
        // The same stroke zoomed in is big enough on screen.
        assert!(matches!(
            fit(&points, Fit { zoom: 4.0 }),
            Some(Shape::Line(..))
        ));
    }

    #[test]
    fn a_rough_loop_becomes_a_circle_or_an_ellipse() {
        let points = hand(circle([400.0, 300.0], [150.0, 150.0], 1.02), 3.0);
        let Some(Shape::Ellipse { center, radii, .. }) = fit(&points, FIT) else {
            panic!("{:?}", fit(&points, FIT));
        };
        assert!(len(sub(center, [400.0, 300.0])) < 6.0, "{center:?}");
        assert_eq!(radii[0], radii[1], "close to round is a circle");
        assert!((radii[0] - 150.0).abs() < 6.0, "{radii:?}");

        let points = hand(circle([400.0, 300.0], [220.0, 110.0], 1.0), 3.0);
        let shape = fit(&points, FIT).unwrap();
        let Shape::Ellipse { radii, angle, .. } = shape else {
            panic!("{shape:?}");
        };
        assert_eq!(angle, 0.0, "lined up with the canvas");
        assert!(
            (radii[0] - 220.0).abs() < 8.0 && (radii[1] - 110.0).abs() < 8.0,
            "{radii:?}"
        );
        assert_eq!(shape.name(), "ellipse");
    }

    #[test]
    fn a_rough_box_becomes_a_rectangle_lined_up_with_the_canvas() {
        // Starts partway along the top side, as hands do.
        let corners = [
            [250.0, 102.0],
            [400.0, 98.0],
            [404.0, 300.0],
            [98.0, 303.0],
            [101.0, 100.0],
            [250.0, 102.0],
        ];
        let points = hand(along(&corners, 80), 2.0);
        let shape = fit(&points, FIT).unwrap();
        assert_eq!(shape.name(), "rectangle", "{shape:?}");
        let Shape::Polygon { points: got, .. } = &shape else {
            unreachable!()
        };
        for p in got {
            assert!(
                [100.0, 400.0].iter().any(|x| (p[0] - x).abs() < 6.0)
                    && [100.0, 300.0].iter().any(|y| (p[1] - y).abs() < 6.0),
                "{got:?}"
            );
        }
        // Exactly square corners.
        assert!(is_rectangle(got));
    }

    #[test]
    fn a_turned_box_stays_turned_and_a_triangle_keeps_three_corners() {
        let turn = 0.5f32;
        let (s, c) = turn.sin_cos();
        let corners: Vec<[f32; 2]> = [
            [-150.0, -80.0],
            [150.0, -80.0],
            [150.0, 80.0],
            [-150.0, 80.0],
            [-150.0, -80.0],
        ]
        .iter()
        .map(|p| [400.0 + p[0] * c - p[1] * s, 300.0 + p[0] * s + p[1] * c])
        .collect();
        let shape = fit(&hand(along(&corners, 80), 2.0), FIT).unwrap();
        assert_eq!(shape.name(), "rectangle", "{shape:?}");
        let Shape::Polygon { points, .. } = &shape else {
            unreachable!()
        };
        let side = sub(points[1], points[0]);
        let angle = side[1].atan2(side[0]);
        assert!((angle - turn).abs() < 0.05, "{angle}");

        let triangle = [
            [300.0, 100.0],
            [500.0, 400.0],
            [100.0, 400.0],
            [300.0, 100.0],
        ];
        let shape = fit(&hand(along(&triangle, 100), 2.0), FIT).unwrap();
        assert_eq!(shape.name(), "triangle", "{shape:?}");
    }

    #[test]
    fn an_open_zigzag_becomes_a_polyline() {
        let corners = [
            [100.0, 300.0],
            [250.0, 100.0],
            [400.0, 300.0],
            [550.0, 100.0],
        ];
        let shape = fit(&hand(along(&corners, 100), 1.0), FIT).unwrap();
        assert_eq!(shape.name(), "polyline", "{shape:?}");
    }

    #[test]
    fn drags_make_lines_boxes_and_ellipses() {
        let line = Shape::drag(StrokeShape::Line, [0.0, 0.0], [100.0, 8.0], true, false).unwrap();
        let Shape::Line(_, end) = line else {
            unreachable!()
        };
        assert!(
            end[1].abs() < 1e-3 && (end[0] - 100.32).abs() < 0.01,
            "{end:?}"
        );

        let square = Shape::drag(
            StrokeShape::Rectangle,
            [10.0, 10.0],
            [50.0, 30.0],
            true,
            false,
        )
        .unwrap();
        assert_eq!(
            square,
            Shape::Polygon {
                points: vec![[10.0, 10.0], [50.0, 10.0], [50.0, 50.0], [10.0, 50.0]],
                closed: true
            }
        );
        assert_eq!(square.outline(1.0).last(), Some(&[10.0, 10.0]));

        let ellipse = Shape::drag(
            StrokeShape::Ellipse,
            [100.0, 100.0],
            [140.0, 120.0],
            false,
            true,
        )
        .unwrap();
        let Shape::Ellipse { center, radii, .. } = ellipse else {
            unreachable!()
        };
        assert_eq!((center, radii), ([100.0, 100.0], [40.0, 20.0]));
        assert_eq!(
            Shape::drag(StrokeShape::Freehand, [0.0; 2], [1.0; 2], false, false),
            None
        );
    }

    #[test]
    fn ellipse_outlines_are_closed_and_finely_spaced() {
        let shape = Shape::Ellipse {
            center: [0.0, 0.0],
            radii: [100.0, 50.0],
            angle: 0.3,
            start: 1.0,
        };
        let points = shape.outline(2.0);
        let first = points[0];
        let last = *points.last().unwrap();
        assert!(len(sub(first, last)) < 1e-3);
        assert!(points.windows(2).all(|w| len(sub(w[1], w[0])) <= 2.1));
    }
}
