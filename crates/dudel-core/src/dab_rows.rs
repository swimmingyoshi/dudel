//! One dab onto the active layer's rows: `Document::paint_dab_rows`.
//!
//! What a dab delivers at a pixel is one function, `Coverage::at`. What is
//! done with it is one function for each way of painting:
//!
//! - `prefix_coverage_rows`: a stroke buffer's first pass with a plain round
//!   tip, which only records coverage, a whole row at a time;
//! - `blend_rows`: smudge, blur and wet dabs, which read what is there;
//! - `paint_rows`: plain paint, erasing, mask painting and every other
//!   first pass.
//!
//! The last two hand a large dab on a layer's tiles to `dab_bands`, which
//! does the same arithmetic in row bands across cores.

use crate::brush::Brush;
use crate::dab_bands::Drawn;
use crate::document::{
    DabRaster, Document, Layer, paint_glaze, paint_pigment, paint_pixel, round_byte, water_lift,
};
use crate::material::Kind;
use crate::paint_target::Target;
use crate::stroke_buffer::StrokeBuffer;

/// What a dab delivers at a pixel: the tip's shape, its grain, the flow
/// compensation, the paper and the selection.
struct Coverage<'a> {
    raster: &'a DabRaster,
    brush: &'a Brush,
    /// The paper this dab feels, if it feels one, and its heights kept
    /// over the canvas (none on the largest canvases).
    paper: Option<(
        crate::paper::Surface,
        Option<std::sync::Arc<crate::paper::Heights>>,
    )>,
    paper_response: f32,
    selection_mask: Option<&'a crate::selection_mask::Mask>,
    /// What the tip's full strength becomes for a dab that stands for
    /// several (`DabRaster::held`): the same for all of a tip's solid
    /// middle, and costly to work out.
    steady: Option<(f32, f32)>,
}

/// `Coverage::steady` for a dab.
fn steady_delivery(raster: &DabRaster, brush: &Brush) -> Option<(f32, f32)> {
    let ratio = raster.held?;
    let mut a = raster.opacity;
    if raster.interval_ratio.is_some() {
        a = brush.opacity * raster.flow_lookup.as_ref()?.evaluate(1.0);
    }
    let from = a / brush.opacity;
    Some((from, crate::brush_edge::compensated_delivery(from, ratio)))
}

impl Coverage<'_> {
    /// The dab's alpha and coverage ceiling at a pixel, if it paints there.
    #[inline]
    fn at(&self, px: i32, py: i32) -> Option<(f32, f32)> {
        let (raster, brush) = (self.raster, self.brush);
        let [x, y] = raster.position;
        let (radius, opacity, map) = (raster.radius, raster.opacity, raster.map);
        let (sin, cos) = (raster.sin, raster.cos);
        let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
        let (dx, dy) = (map[0] * dx + map[1] * dy, map[2] * dx + map[3] * dy);
        let u = (dx * cos + dy * sin) / radius;
        let v = (-dx * sin + dy * cos) / (radius * brush.aspect);
        if brush.tip == crate::brush::Tip::Image && u.abs().max(v.abs()) >= 1.0 {
            return None;
        }
        // Worked out as the dab before worked it out, so a pixel it painted
        // is never painted twice.
        if let Some(before) = raster.covered
            && pixel_inside(raster, brush, before, px, py)
        {
            return None;
        }
        let coverage = if brush.pixel {
            brush.pixel_coverage(u, v, radius)
        } else if brush.tip == crate::brush::Tip::Image {
            brush
                .image
                .as_ref()
                .map_or(0.0, |image| image.coverage(u, v))
        } else if radius <= 1.0 {
            let mut sum = 0.0;
            for sy in 0..8 {
                for sx in 0..8 {
                    let ox = (sx as f32 + 0.5) / 8.0 - 0.5;
                    let oy = (sy as f32 + 0.5) / 8.0 - 0.5;
                    let mx = map[0] * ox + map[1] * oy;
                    let my = map[2] * ox + map[3] * oy;
                    let su = u + (mx * cos + my * sin) / radius;
                    let sv = v + (-mx * sin + my * cos) / (radius * brush.aspect);
                    let d = if brush.tip == crate::brush::Tip::Round {
                        (su * su + sv * sv).sqrt()
                    } else {
                        su.abs().max(sv.abs())
                    };
                    if d < 1.0 {
                        sum += crate::brush_edge::interior(
                            d,
                            brush.hardness,
                            brush.softness_profile,
                            0.001,
                        );
                    }
                }
            }
            sum / 64.0
        } else {
            crate::brush_edge::coverage_with_profile(
                u,
                v,
                radius,
                brush.aspect,
                brush.hardness,
                brush.tip,
                brush.softness_profile,
            )
        };
        if coverage <= 0.0 {
            return None;
        }
        let mut a = opacity * coverage * brush.grain_coverage(px as usize, py as usize);
        if let Some(ratio) = raster.interval_ratio {
            a = brush.opacity
                * raster.flow_lookup.as_ref().map_or_else(
                    || crate::brush_edge::compensated_delivery(a / brush.opacity, ratio),
                    |lookup| lookup.evaluate(a / opacity),
                );
        }
        if let Some((surface, heights)) = &self.paper
            && (self.paper_response > 0.0 || raster.granulation > 0.0)
        {
            // Once per pixel for both.
            let height = match heights {
                Some(heights) => heights.at(px as usize, py as usize),
                None => surface.height(px as usize, py as usize),
            };
            let paper = &surface.paper;
            if self.paper_response > 0.0 {
                a *= paper.hold_at(
                    height,
                    a / brush.opacity.max(f32::MIN_POSITIVE),
                    self.paper_response,
                );
            }
            if raster.granulation > 0.0 {
                a = (a * paper.pool_at(height, raster.granulation)).min(brush.opacity);
            }
        }
        // After the paper, so each of the dabs this one stands for
        // would have met the same tooth.
        if let Some(ratio) = raster.held {
            let delivery = a / brush.opacity;
            a = brush.opacity
                * match self.steady {
                    Some((from, to)) if from == delivery => to,
                    _ => crate::brush_edge::compensated_delivery(delivery, ratio),
                };
        }
        if a <= 0.0 {
            return None;
        }
        let selected = self
            .selection_mask
            .map_or(1.0, |m| f32::from(m.at(px as usize, py as usize)) / 255.0);
        if selected == 0.0 {
            return None;
        }
        Some((a * selected, brush.opacity * selected))
    }
}

/// Whether a pixel brush dab centered at `center`, otherwise `raster`,
/// paints the pixel: the arithmetic of `Coverage::at`.
#[inline]
fn pixel_inside(raster: &DabRaster, brush: &Brush, center: [f32; 2], px: i32, py: i32) -> bool {
    let (radius, map, sin, cos) = (raster.radius, raster.map, raster.sin, raster.cos);
    let (dx, dy) = (px as f32 + 0.5 - center[0], py as f32 + 0.5 - center[1]);
    let (dx, dy) = (map[0] * dx + map[1] * dy, map[2] * dx + map[3] * dy);
    let u = (dx * cos + dy * sin) / radius;
    let v = (-dx * sin + dy * cos) / (radius * brush.aspect);
    (brush.tip != crate::brush::Tip::Image || u.abs().max(v.abs()) < 1.0)
        && brush.pixel_coverage(u, v, radius) > 0.0
}

/// A solid pixel dab's new pixels row by row, for a tip whose rows are each
/// one run of pixels (all but image tips): from `left` to `right` of each
/// row from `top`, at most two runs (left, right, left, right; empty where
/// left > right) holding every pixel the dab paints and the dab before it
/// did not. A 300 px dab a pixel from the last then visits a few hundred
/// pixels, not 90,000.
fn new_pixel_runs(raster: &DabRaster, brush: &Brush, rect: [i32; 4]) -> Option<Vec<[i32; 4]>> {
    let before = raster.covered?;
    if !brush.pixel || brush.tip == crate::brush::Tip::Image {
        return None;
    }
    let [left, top, right, bottom] = rect;
    let now = raster.position;
    if let Some(runs) = runs_from_shape(raster, brush, before, rect) {
        return Some(runs);
    }
    let inside = |center, x, y| pixel_inside(raster, brush, center, x, y);
    // The first x from `from` toward `to` where `inside` is `want`, if any,
    // given it changes once at most between them.
    let edge = |y: i32, mut from: i32, mut to: i32, center, want: bool| -> i32 {
        // `from` is known not to be `want`, `to` is.
        while (to - from).abs() > 1 {
            let mid = from + (to - from) / 2;
            if inside(center, mid, y) == want {
                to = mid;
            } else {
                from = mid;
            }
        }
        to
    };
    let mut hint = (now[0].floor() as i32).clamp(left, right);
    let mut runs = Vec::with_capacity((bottom - top + 1).max(0) as usize);
    for y in top..=bottom {
        const EMPTY: [i32; 4] = [1, 0, 1, 0];
        // A pixel the dab paints on this row: near the last row's run, or
        // found by looking along the row.
        let found = if inside(now, hint, y) {
            Some(hint)
        } else {
            (left..=right).find(|&x| inside(now, x, y))
        };
        let Some(at) = found else {
            runs.push(EMPTY);
            continue;
        };
        let l = if inside(now, left, y) {
            left
        } else {
            edge(y, left, at, now, true)
        };
        let r = if inside(now, right, y) {
            right
        } else {
            edge(y, right, at, now, true)
        };
        hint = l + (r - l) / 2;
        // Take away what the dab before painted of this run: one run too,
        // so it holds one end or the other, or lies inside.
        let (has_l, has_r) = (inside(before, l, y), inside(before, r, y));
        runs.push(match (has_l, has_r) {
            (true, true) => EMPTY,
            (true, false) => [edge(y, r, l, before, true) + 1, r, 1, 0],
            (false, true) => [l, edge(y, l, r, before, true) - 1, 1, 0],
            (false, false) => {
                // Inside the run, if anywhere: look from the middle.
                let mid = l + (r - l) / 2;
                if l < r && inside(before, mid, y) {
                    [
                        l,
                        edge(y, l, mid, before, true) - 1,
                        edge(y, r, mid, before, true) + 1,
                        r,
                    ]
                } else {
                    [l, r, 1, 0]
                }
            }
        });
    }
    Some(runs)
}

/// The pixel a pixel dab's center is in, and where in it, when the center
/// lies on a pixel's corner or middle (all pixel dabs do). Every difference
/// `pixel_inside` takes from such a center is exact, so it answers the same
/// at the same offset from the pixel wherever the dab is.
fn grid_cell(center: [f32; 2]) -> Option<([i32; 2], f32)> {
    const FAR: f32 = (1 << 21) as f32;
    let cell = [center[0].floor(), center[1].floor()];
    let within = center[0] - cell[0];
    ((within == 0.0 || within == 0.5)
        && center[1] - cell[1] == within
        && center[0].abs() < FAR
        && center[1].abs() < FAR)
        .then_some(([cell[0] as i32, cell[1] as i32], within))
}

/// A pixel tip's rows, worked out once for a stroke: the first and last
/// pixel of each, from the pixel holding the dab's center.
struct Shape {
    key: [u32; 11],
    /// The row `rows[0]` is, from the center's pixel.
    top: i32,
    rows: Vec<Option<[i32; 2]>>,
}

impl Shape {
    fn row(&self, dy: i32) -> Option<[i32; 2]> {
        *usize::try_from(dy - self.top)
            .ok()
            .and_then(|i| self.rows.get(i))?
    }

    /// The rows of `raster`'s tip with its center at `within` of a pixel;
    /// none if a row is not one run or the tip reaches further than its size
    /// says.
    fn measure(raster: &DabRaster, brush: &Brush, within: f32, key: [u32; 11]) -> Option<Self> {
        let reach = (raster.radius * brush.aspect.max(1.0) * std::f32::consts::SQRT_2).ceil();
        if !reach.is_finite() || reach > 4096.0 {
            return None;
        }
        let reach = reach as i32 + 2;
        let inside = |x, y| pixel_inside(raster, brush, [within; 2], x, y);
        let mut rows = Vec::with_capacity(2 * reach as usize + 1);
        for y in -reach..=reach {
            let painted: Vec<i32> = (-reach..=reach).filter(|&x| inside(x, y)).collect();
            let row = match (painted.first(), painted.last()) {
                (Some(&l), Some(&r)) => {
                    // One run, inside the reach.
                    if r - l + 1 != painted.len() as i32
                        || l == -reach
                        || r == reach
                        || y.abs() == reach
                    {
                        return None;
                    }
                    Some([l, r])
                }
                _ => None,
            };
            rows.push(row);
        }
        Some(Shape {
            key,
            top: -reach,
            rows,
        })
    }
}

thread_local! {
    static SHAPE: std::cell::RefCell<Option<std::rc::Rc<Shape>>> =
        const { std::cell::RefCell::new(None) };
}

/// `new_pixel_runs` from the tip's rows measured once a stroke, when both
/// dabs sit on the pixel grid alike: whole numbers only, where the search
/// asks the tip about a dozen pixels a row. The same runs, a 300 px dab in a
/// few microseconds.
fn runs_from_shape(
    raster: &DabRaster,
    brush: &Brush,
    before: [f32; 2],
    rect: [i32; 4],
) -> Option<Vec<[i32; 4]>> {
    let (now, within) = grid_cell(raster.position)?;
    let (was, within_before) = grid_cell(before)?;
    if within != within_before {
        return None;
    }
    let [m0, m1, m2, m3] = raster.map;
    let key = [
        raster.radius,
        m0,
        m1,
        m2,
        m3,
        raster.sin,
        raster.cos,
        brush.aspect,
        within,
        brush.tip as u8 as f32,
        0.0,
    ]
    .map(f32::to_bits);
    let shape = SHAPE.with(|cell| {
        let mut cached = cell.borrow_mut();
        if let Some(shape) = cached.as_ref().filter(|s| s.key == key) {
            return Some(shape.clone());
        }
        let shape = std::rc::Rc::new(Shape::measure(raster, brush, within, key)?);
        *cached = Some(shape.clone());
        Some(shape)
    })?;
    let [left, top, right, bottom] = rect;
    const EMPTY: [i32; 4] = [1, 0, 1, 0];
    let runs = (top..=bottom)
        .map(|y| {
            let Some([l, r]) = shape
                .row(y - now[1])
                .map(|[l, r]| [(now[0] + l).max(left), (now[0] + r).min(right)])
                .filter(|[l, r]| l <= r)
            else {
                return EMPTY;
            };
            let Some([bl, br]) = shape.row(y - was[1]).map(|[l, r]| [was[0] + l, was[0] + r])
            else {
                return [l, r, 1, 0];
            };
            // This row's run less the one the dab before painted.
            let (a, b) = ([l, r.min(bl - 1)], [l.max(br + 1), r]);
            match (a[0] <= a[1], b[0] <= b[1]) {
                (true, true) => [a[0], a[1], b[0], b[1]],
                (true, false) => [a[0], a[1], 1, 0],
                (false, true) => [b[0], b[1], 1, 0],
                (false, false) => EMPTY,
            }
        })
        .collect();
    Some(runs)
}

/// A dab's pass over its rows, once the layer and the selection allow it:
/// what each way of painting needs to know.
#[derive(Clone, Copy)]
struct Pass<'a> {
    raster: &'a DabRaster,
    brush: &'a Brush,
    target: Target,
    /// Index of the layer painted.
    active: usize,
    /// The canvas's width and height.
    size: [usize; 2],
    /// The pixels to visit: left, top, right and bottom, each included.
    rect: [i32; 4],
    /// The first row asked for, before clipping: a dab painted in slices
    /// copies what a smudge reads once, on its first slice.
    first_row: i32,
    color: [u8; 3],
    erase: bool,
    alpha_locked: bool,
    kind: Option<Kind>,
    /// Watercolor and thick paint mix as pigments where paint meets paint.
    pigment: bool,
    /// A wet brush, not erasing.
    wet: bool,
    /// A brush graph gives this dab its own color, mixed into the stroke
    /// pixel by pixel.
    tracking: bool,
    /// A stroke buffer's first pass: record coverage and write nothing.
    prefix_pass: bool,
    /// Only these runs of each row from the top can change (`new_pixel_runs`).
    runs: Option<&'a [[i32; 4]]>,
}

impl Document {
    #[allow(clippy::too_many_arguments)]
    pub fn paint_dab_rows(
        &mut self,
        raster: &DabRaster,
        brush: &Brush,
        color: [u8; 3],
        erase: bool,
        buffer: Option<&mut StrokeBuffer>,
        first_row: i32,
        last_row: i32,
    ) -> Option<Vec<[usize; 4]>> {
        let paper = self.paper;
        let [x, y] = raster.position;
        let radius = raster.radius;
        let interval_ratio = raster.interval_ratio;
        let target = buffer
            .as_ref()
            .map_or(crate::paint_target::Target::Raster, |b| b.target);
        let active = self.active;
        let layer = &mut self.layers[self.active];
        if !buffer.as_ref().map_or_else(
            || target.valid(layer, [self.width, self.height]),
            |b| b.target_valid(layer, [self.width, self.height]),
        ) || layer.locked
            || !layer.visible
            || (target.is_raster() && erase && layer.alpha_locked)
        {
            return None;
        }
        // Materials change how paint lands on raster pixels (`material`).
        let material = layer
            .material
            .as_ref()
            .map(|m| m.settings)
            .filter(|_| target.is_raster());
        let kind = material.map(|m| m.kind);
        // Dry media always feels a tooth: the canvas's paper, or its own.
        let dry_tooth = material
            .filter(|m| m.kind == crate::material::Kind::Dry)
            .map(|m| m.tooth);
        let paper = match dry_tooth {
            Some(tooth) => Some(crate::material::dry_paper(paper, tooth)),
            None => paper,
        };
        let paper_response = dry_tooth.map_or(raster.paper_response, |tooth| {
            raster.paper_response.max(tooth.sqrt())
        });
        // Every other case takes the general path below, selections and
        // tips of a pixel or less among them.
        if radius > 1.0
            && brush.tip == crate::brush::Tip::Round
            && !brush.pixel
            && brush.grain.is_none()
            && brush.grain_amount == 0.0
            && interval_ratio.is_none()
            && self.selection.is_none()
            && self.selection_mask.is_none()
            && paper.is_none()
            && kind != Some(crate::material::Kind::Paint)
            && raster.right >= raster.left
            && raster.right - raster.left < 512
            && buffer.as_ref().is_some_and(|b| b.is_prefix_pass())
        {
            prefix_coverage_rows(raster, brush, active, buffer.unwrap(), first_row, last_row);
            return None;
        }
        // The eraser end still erases with a smudge or blur brush.
        let blending = !brush.blend.is_paint() && !erase;
        // Watercolor and thick paint mix as pigments where paint meets paint.
        let pigment = matches!(
            kind,
            Some(crate::material::Kind::Watercolor | crate::material::Kind::Paint)
        );
        let wet = brush.blend == crate::brush::Blend::Wet && !erase;
        // Paper tooth holds back paint laid on artwork, and granulating
        // paint settles in its valleys; erasing, smudging and mask painting
        // ignore the paper.
        let paper = paper
            .filter(|_| target.is_raster() && !erase && !brush.blend.moves_paint())
            .map(|paper| {
                (
                    paper.surface(),
                    crate::paper::Heights::of(paper, [self.width, self.height]),
                )
            });
        // A graph that sets color gives this dab its own color, mixed into
        // the stroke pixel by pixel.
        let tracking = raster.color_shift.is_some() && !erase;
        let color = raster
            .color_shift
            .map_or(color, |shift| shift.apply(color, raster.secondary));
        let (color, erase, alpha_locked) = target.params(color, erase, layer.alpha_locked);
        let prefix_pass = buffer.as_ref().is_some_and(|b| b.is_prefix_pass());
        // Clip the iteration domain before evaluating coverage or touching COW
        // storage. Work outside a rectangular selection cannot affect artwork.
        let (mut left, mut right) = (raster.left, raster.right);
        let (mut top, mut bottom) = (first_row.max(raster.top), last_row.min(raster.bottom));
        if let Some(selection) = self.selection {
            left = left.max(selection.left as i32);
            right = right.min(selection.right as i32 - 1);
            top = top.max(selection.top as i32);
            bottom = bottom.min(selection.bottom as i32 - 1);
        }
        if left > right || top > bottom {
            return None;
        }
        let coverage = Coverage {
            raster,
            brush,
            paper,
            paper_response,
            selection_mask: self.selection_mask.as_ref(),
            steady: steady_delivery(raster, brush),
        };
        let coverage_at = |px: i32, py: i32| coverage.at(px, py);
        // Over the whole dab, for Heal's color match: the bands below hold
        // only the rows painted now.
        let whole_coverage = |px: i32, py: i32| coverage.at(px, py).map(|(a, _)| a);
        // Smudge, blur, wet and thick paint dabs go pixel by pixel on this
        // thread, and thick paint asks for each pixel's coverage twice (the
        // relief, then the paint). For a large dab the coverage, the costly
        // part, is worked out once here, in bands across cores.
        let (span, rows) = ((right - left + 1) as usize, (bottom - top + 1) as usize);
        let blending_now = !brush.blend.is_paint() && !erase && !prefix_pass;
        let thick = kind == Some(crate::material::Kind::Paint) && !prefix_pass;
        let area = [
            left as usize,
            top as usize,
            right as usize + 1,
            bottom as usize + 1,
        ];
        let drawn =
            ((blending_now || thick) && crate::dab_bands::worthwhile(span, rows)).then(|| {
                let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::Coverage);
                crate::dab_bands::Drawn::new(area, |px, py| coverage_at(px as i32, py as i32))
            });
        let coverage_at = |px: i32, py: i32| -> Option<(f32, f32)> {
            match &drawn {
                Some(drawn) => drawn.at(px as usize, py as usize),
                None => coverage_at(px, py),
            }
        };
        // Thick paint already standing, before this dab builds on it: thick
        // paint resists thinner paint mixing into it.
        let standing = (kind == Some(crate::material::Kind::Paint) && wet && !prefix_pass)
            .then(|| layer.material.as_ref()?.relief.as_ref())
            .flatten()
            .and_then(|relief| {
                // Read a row of tiles at a time; none at all where the
                // canvas is still flat.
                let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::Relief);
                if relief.region_is_clear(area) {
                    return None;
                }
                let mut out = vec![0; span * rows];
                relief.read_region(area, &mut out);
                Some(out)
            });
        // Thick paint: the dab builds, wears or carries the relief where it
        // paints (once per dab; a prefix pass repeats dabs already painted).
        if kind == Some(crate::material::Kind::Paint)
            && !prefix_pass
            && let Some(material) = layer.material.as_mut()
        {
            let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::Relief);
            crate::material::touch_relief(
                material,
                [self.width, self.height],
                &crate::material::Touch {
                    rect: [left, top, right, bottom],
                    center: [x, y],
                    radius,
                    // Streaks follow the stroke once it has a direction.
                    heading: raster.heading.map(|h| h.to_radians().sin_cos()),
                    smear: raster.smear,
                    blend: brush.blend,
                    thickness: raster.thickness,
                    erase,
                },
                &coverage_at,
            );
        }
        let runs = (!prefix_pass && !blending)
            .then(|| new_pixel_runs(raster, brush, [left, top, right, bottom]))
            .flatten();
        let pass = Pass {
            runs: runs.as_deref(),
            raster,
            brush,
            target,
            active,
            size: [self.width, self.height],
            rect: [left, top, right, bottom],
            first_row,
            color,
            erase,
            alpha_locked,
            kind,
            pigment,
            wet,
            tracking,
            prefix_pass,
        };
        if blending && !prefix_pass {
            blend_rows(
                &mut self.wet,
                layer,
                &pass,
                &coverage_at,
                &whole_coverage,
                drawn.as_ref(),
                buffer,
                standing.as_deref(),
            );
            None
        } else {
            paint_rows(layer, &pass, &coverage_at, drawn.as_ref(), buffer);
            runs.map(|runs| run_bands(&runs, top))
        }
    }
}

/// Where new pixel runs from row `top` lie: one rectangle (left, top, right,
/// bottom, the last two past the end) per 32-row band of the canvas that
/// has any. A pixel dab a pixel along mostly paints a thin crescent, so the
/// display updates that, not the whole dab.
fn run_bands(runs: &[[i32; 4]], top: i32) -> Vec<[usize; 4]> {
    const BAND: i32 = 32;
    let mut bands: Vec<[usize; 4]> = Vec::new();
    for (i, &[l1, r1, l2, r2]) in runs.iter().enumerate() {
        let y = top + i as i32;
        let (l, r) = match (l1 <= r1, l2 <= r2) {
            (true, true) => (l1.min(l2), r1.max(r2)),
            (true, false) => (l1, r1),
            (false, true) => (l2, r2),
            (false, false) => continue,
        };
        let rect = [l as usize, y as usize, r as usize + 1, y as usize + 1];
        match bands.last_mut() {
            Some(band) if band[1] as i32 / BAND == y / BAND => {
                *band = [band[0].min(rect[0]), band[1], band[2].max(rect[2]), rect[3]];
            }
            _ => bands.push(rect),
        }
    }
    bands
}

/// A stroke buffer's first pass for a plain round tip with nothing else to
/// consider (no grain, paper, selection or thick paint): the coverage of
/// whole rows, kept apart from the stores that depend on one another.
fn prefix_coverage_rows(
    raster: &DabRaster,
    brush: &Brush,
    active: usize,
    buffer: &mut StrokeBuffer,
    first_row: i32,
    last_row: i32,
) {
    let [x, y] = raster.position;
    let (radius, opacity, map) = (raster.radius, raster.opacity, raster.map);
    let (sin, cos) = (raster.sin, raster.cos);
    let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::Prefix);
    let mut delivery = [0.0f32; 512];
    let width = (raster.right - raster.left + 1) as usize;
    for py in first_row.max(raster.top)..=last_row.min(raster.bottom) {
        for (offset, value) in delivery[..width].iter_mut().enumerate() {
            let px = raster.left + offset as i32;
            let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
            let (dx, dy) = (map[0] * dx + map[1] * dy, map[2] * dx + map[3] * dy);
            let u = (dx * cos + dy * sin) / radius;
            let v = (-dx * sin + dy * cos) / (radius * brush.aspect);
            let coverage = crate::brush_edge::coverage_with_profile(
                u,
                v,
                radius,
                brush.aspect,
                brush.hardness,
                brush.tip,
                brush.softness_profile,
            );
            *value = if coverage <= 0.0 {
                0.0
            } else {
                opacity * coverage
            };
        }
        buffer.commit_coverage_row(
            active,
            raster.left as usize,
            py as usize,
            &delivery[..width],
            brush.opacity,
        );
    }
}

/// A wet stroke's pixel that does not glaze (its stroke state's second
/// value; a glazing pixel keeps there how strongly it is glazed, 0 to 1).
pub const NOT_GLAZED: f32 = 2.0;

/// A wash glazing dry paint: the stroke's strength builds there as plain
/// paint's does, and the glaze is worked out afresh from the paint as it was
/// before the stroke, so overlapping dabs neither darken it again and again
/// nor run into it as wet paint.
fn glaze_dry_paint(
    state: &mut crate::stroke_buffer::PixelState,
    pixel: &mut [u8],
    amount: f32,
    color: [u8; 3],
    alpha_locked: bool,
) {
    state.1 += amount.clamp(0.0, 1.0) * (1.0 - state.1);
    pixel.copy_from_slice(&state.0);
    paint_glaze(pixel, state.1, color, alpha_locked);
}

/// Smudge, blur and wet dabs: each pixel is mixed with what the dab read
/// from the layer, and a wet dab leaves water in `field`.
#[allow(clippy::too_many_arguments)]
fn blend_rows(
    field: &mut crate::wet::Field,
    layer: &mut Layer,
    pass: &Pass,
    coverage_at: &(impl Fn(i32, i32) -> Option<(f32, f32)> + Sync),
    whole_coverage: &impl Fn(i32, i32) -> Option<f32>,
    drawn: Option<&Drawn>,
    mut buffer: Option<&mut StrokeBuffer>,
    standing: Option<&[u8]>,
) {
    let Pass {
        raster,
        brush,
        target,
        active,
        first_row,
        color,
        alpha_locked,
        kind,
        pigment,
        wet,
        ..
    } = *pass;
    let [left, top, right, bottom] = pass.rect;
    let (width, radius) = (pass.size[0], raster.radius);
    let rows = (bottom - top + 1) as usize;
    let mut scratch = buffer
        .as_deref_mut()
        .map(|b| std::mem::take(&mut b.blend_scratch))
        .unwrap_or_default();
    // Rows of one dab may arrive in slices; the copy is made once.
    if first_row <= raster.top {
        // Clone and Heal may copy from every visible layer instead.
        let sample = brush
            .clone_sample
            .as_ref()
            .filter(|_| brush.blend.copies() && target.is_raster());
        let read = |px: usize, py: usize| match sample {
            Some(sample) => sample.at(px, py),
            None => target.read(layer, width, px, py),
        };
        let bounds = [raster.left, raster.top, raster.right, raster.bottom];
        if sample.is_none() && target.is_raster() {
            // The layer's own pixels, whole runs of a tile at a time.
            let pixels = &layer.pixels;
            crate::blend_brush::capture_rows(
                &mut scratch,
                |y, left, row| pixels.read_row(width, y, left, row),
                pass.size,
                bounds,
                brush.blend,
                raster.smear,
                radius,
            );
        } else {
            crate::blend_brush::capture(
                &mut scratch,
                read,
                pass.size,
                bounds,
                brush.blend,
                raster.smear,
                radius,
            );
        }
        if brush.blend == crate::brush::Blend::Heal {
            scratch.measure_heal(
                raster.smear,
                pass.size,
                [raster.left, raster.top, raster.right, raster.bottom],
                read,
                whole_coverage,
            );
        }
    }
    let healing = brush.blend == crate::brush::Blend::Heal;
    let layer_id = layer.id;
    let liquify = brush.blend == crate::brush::Blend::Liquify;
    let cloning = brush.blend.copies();
    // Dry media stays dry.
    let watering = wet && target.is_raster() && kind != Some(crate::material::Kind::Dry);
    let span = (right - left + 1) as usize;
    // On a watercolor layer, a wash carrying pigment over dry paint glazes
    // it: the colors multiply as filters do instead of covering. Clear water
    // rewets and lifts instead.
    let glazing = kind == Some(crate::material::Kind::Watercolor) && raster.pigment > 0.0;
    // How readily the paint at a pixel takes new paint: thick paint
    // standing there holds its color against thinner paint.
    let (origin_x, origin_y) = (left as usize, top as usize);
    // One entry per height, worked out once per dab rather than per pixel.
    let resists: Option<[f32; 256]> = standing.map(|_| {
        let new = 0.5 + raster.thickness.clamp(0.0, 1.0);
        std::array::from_fn(|v| new / (new + v as f32 / 255.0))
    });
    let held = |px: usize, py: usize| -> f32 {
        match (standing, &resists) {
            (Some(standing), Some(resists)) => standing
                .get((py - origin_y) * span + (px - origin_x))
                .map_or(1.0, |v| resists[usize::from(*v)]),
            _ => 1.0,
        }
    };
    // Water already here, and water this dab leaves, per row.
    let (mut was_wet, mut water) = if wet {
        (vec![0.0f32; span], vec![0.0f32; span])
    } else {
        (Vec::new(), Vec::new())
    };
    // A large dab on a layer's tiles blends in row bands across
    // cores, with the arithmetic of the loop below.
    if let Some(drawn) = drawn
        && target.is_raster()
        && layer.pixels.is_tiled()
        && let Some(buffer) = buffer.as_deref_mut()
    {
        let mut damp = Vec::new();
        if watering {
            let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::WaterRead);
            damp = vec![0.0f32; span * rows];
            for (row, values) in damp.chunks_exact_mut(span).enumerate() {
                field.read_row(layer_id, top as usize + row, left as usize, values);
            }
        }
        let (left, top) = (left as usize, top as usize);
        let load = raster.pigment;
        // Colors that mix as plain color go a run of pixels at a time.
        let plain_wet = (wet && !pigment && !glazing).then_some(crate::wet_row::WetDab {
            color,
            load,
            wetness: raster.wetness,
            alpha_locked,
        });
        let timed = crate::stage_timer::scope(crate::stage_timer::Stage::Blend);
        let left_water =
            crate::dab_bands::apply(&mut layer.pixels, buffer, active, drawn, watering, |run| {
                if let Some(plain) = &plain_wet {
                    let damp = if damp.is_empty() {
                        &[][..]
                    } else {
                        let from = (run.y - top) * span + (run.x - left);
                        &damp[from..from + run.values.len()]
                    };
                    let y = run.y;
                    if plain.paint(run, damp, |x| {
                        scratch.source(brush.blend, raster.smear, x, y)
                    }) {
                        return;
                    }
                }
                run.each(|px, py, a, ceiling, entry, pixel| {
                    let damp = damp
                        .get((py - top) * span + (px - left))
                        .copied()
                        .unwrap_or(0.0);
                    if entry.1 < 0.0 {
                        // Dry paint the stroke reaches first glazes.
                        let glazes = glazing && wet && pixel[3] > 0 && damp <= 0.0;
                        *entry = (
                            (&*pixel).try_into().unwrap(),
                            if glazes { 0.0 } else { NOT_GLAZED },
                        );
                    }
                    if liquify {
                        let source =
                            scratch.warped(brush.warp, raster.position, raster.smear, a, px, py);
                        crate::blend_brush::mix(pixel, source, 1.0, alpha_locked, false);
                        return 0.0;
                    }
                    if cloning {
                        if scratch.clone_reaches(raster.smear, pass.size, px, py) {
                            let mut source = scratch.source(brush.blend, raster.smear, px, py);
                            if healing {
                                source = scratch.healed(source, px, py);
                            }
                            crate::blend_brush::mix(
                                pixel,
                                source,
                                clone_amount(a, ceiling, brush.opacity),
                                alpha_locked,
                                false,
                            );
                        }
                        return 0.0;
                    }
                    if !wet {
                        let source = scratch.source(brush.blend, raster.smear, px, py);
                        crate::blend_brush::mix(pixel, source, a, alpha_locked, pigment);
                        return 0.0;
                    }
                    let strength = a / ceiling.max(f32::MIN_POSITIVE);
                    if entry.1 <= 1.0 {
                        glaze_dry_paint(entry, pixel, a * load, color, alpha_locked);
                        return strength.min(1.0) * raster.wetness;
                    }
                    // Only wet paint mixes, so only there does it matter.
                    let held = if damp > 0.0 { held(px, py) } else { 1.0 };
                    if damp > 0.0 {
                        crate::blend_brush::mix(
                            pixel,
                            scratch.source(brush.blend, raster.smear, px, py),
                            (damp * strength).min(1.0) * 0.7 * held,
                            alpha_locked,
                            pigment,
                        );
                    }
                    if load < 1.0 && !alpha_locked {
                        let lift = water_lift(strength, load);
                        pixel[3] = round_byte(f32::from(pixel[3]) * (1.0 - lift));
                    }
                    if pigment && damp > 0.0 && pixel[3] > 0 {
                        paint_pigment(pixel, a * load * held, color, alpha_locked);
                    } else {
                        paint_pixel(pixel, a * load, color, false, alpha_locked);
                    }
                    strength.min(1.0) * raster.wetness
                });
            });
        drop(timed);
        let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::WaterWrite);
        let rows = left_water.iter().flat_map(|band| band.chunks_exact(span));
        for (row, water) in rows.enumerate() {
            field.add_row(layer_id, top + row, left, water);
        }
        buffer.blend_scratch = scratch;
        return;
    }
    let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::Serial);
    let mut writer = target.writer(layer, width);
    for py in top..=bottom {
        if watering {
            let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::SerialWater);
            field.read_row(layer_id, py as usize, left as usize, &mut was_wet);
            water.fill(0.0);
        }
        for px in left..=right {
            let Some((a, ceiling)) = coverage_at(px, py) else {
                continue;
            };
            let column = (px - left) as usize;
            let (px, py) = (px as usize, py as usize);
            if cloning && !scratch.clone_reaches(raster.smear, pass.size, px, py) {
                continue;
            }
            let (source, amount) = if liquify {
                let warped = scratch.warped(brush.warp, raster.position, raster.smear, a, px, py);
                (warped, 1.0)
            } else if cloning {
                let source = scratch.source(brush.blend, raster.smear, px, py);
                (
                    if healing {
                        scratch.healed(source, px, py)
                    } else {
                        source
                    },
                    clone_amount(a, ceiling, brush.opacity),
                )
            } else {
                (scratch.source(brush.blend, raster.smear, px, py), a)
            };
            writer.edit(px, py, |pixel| {
                let damp = was_wet.get(column).copied().unwrap_or(0.0);
                let state = buffer.as_deref_mut().map(|buffer| {
                    let glazes = glazing && wet && pixel[3] > 0 && damp <= 0.0;
                    buffer.wet_state_at(active, px, py, pixel, glazes)
                });
                if wet {
                    let strength = a / ceiling.max(f32::MIN_POSITIVE);
                    let load = raster.pigment;
                    if let Some(state) = state.filter(|state| state.1 <= 1.0) {
                        glaze_dry_paint(state, pixel, a * load, color, alpha_locked);
                        if watering {
                            water[column] = strength.min(1.0) * raster.wetness;
                        }
                        return;
                    }
                    // Wet-on-wet: paint still wet here runs together
                    // before the new paint lands. Dry paint stays put.
                    // Only wet paint mixes, so only there does it matter.
                    let held = if damp > 0.0 { held(px, py) } else { 1.0 };
                    if damp > 0.0 {
                        crate::blend_brush::mix(
                            pixel,
                            source,
                            (damp * strength).min(1.0) * 0.7 * held,
                            alpha_locked,
                            pigment,
                        );
                    }
                    // Clear water lifts a little of what is there.
                    if load < 1.0 && !alpha_locked {
                        let lift = water_lift(strength, load);
                        pixel[3] = round_byte(f32::from(pixel[3]) * (1.0 - lift));
                    }
                    if pigment && damp > 0.0 && pixel[3] > 0 {
                        paint_pigment(pixel, a * load * held, color, alpha_locked);
                    } else {
                        paint_pixel(pixel, a * load, color, false, alpha_locked);
                    }
                    if watering {
                        water[column] = strength.min(1.0) * raster.wetness;
                    }
                } else {
                    // Liquify takes its source outright, as paint and not
                    // as a pigment mix.
                    crate::blend_brush::mix(
                        pixel,
                        source,
                        amount,
                        alpha_locked,
                        pigment && !liquify,
                    );
                }
            });
        }
        if watering {
            let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::SerialWater);
            field.add_row(layer_id, py as usize, left as usize, &water);
        }
    }
    if let Some(buffer) = buffer {
        buffer.blend_scratch = scratch;
    }
}

/// Plain paint, erasing and mask painting, and the first pass of a stroke
/// buffer for every tip `prefix_coverage_rows` does not take.
fn paint_rows(
    layer: &mut Layer,
    pass: &Pass,
    coverage_at: &(impl Fn(i32, i32) -> Option<(f32, f32)> + Sync),
    drawn: Option<&Drawn>,
    mut buffer: Option<&mut StrokeBuffer>,
) {
    let Pass {
        target,
        active,
        color,
        erase,
        alpha_locked,
        tracking,
        prefix_pass,
        ..
    } = *pass;
    let [left, top, right, bottom] = pass.rect;
    let area = [
        left as usize,
        top as usize,
        right as usize + 1,
        bottom as usize + 1,
    ];
    let _timed = crate::stage_timer::scope(if prefix_pass {
        crate::stage_timer::Stage::Prefix
    } else {
        crate::stage_timer::Stage::Paint
    });
    // Large dabs on raster tiles blend in row bands across cores.
    if !prefix_pass
        && pass.runs.is_none()
        && !tracking
        && target.is_raster()
        && layer.pixels.is_tiled()
        && let Some(buffer) = buffer.as_deref_mut()
        && crate::dab_bands::worthwhile((right - left + 1) as usize, (bottom - top + 1) as usize)
    {
        let made;
        let drawn = match drawn {
            Some(drawn) => drawn,
            None => {
                made =
                    crate::dab_bands::Drawn::new(area, |px, py| coverage_at(px as i32, py as i32));
                &made
            }
        };
        crate::dab_bands::paint(
            &mut layer.pixels,
            buffer,
            active,
            drawn,
            color,
            erase,
            alpha_locked,
        );
        return;
    }
    let mut writer = (!prefix_pass).then(|| target.writer(layer, pass.size[0]));
    let scalar_writes = writer
        .as_ref()
        .is_some_and(|writer| writer.prefers_scalar_dabs((right - left + 1) as usize));
    // Fixed scratch keeps each resumable row bounded without allocating.
    // Separate coverage from writes so tile ownership is checked per span,
    // while retaining pixel order and the existing blending arithmetic.
    let mut delivery = [0.0f32; 1024];
    for py in top..=bottom {
        let [l1, r1, l2, r2] = pass
            .runs
            .map_or([left, right, 1, 0], |runs| runs[(py - top) as usize]);
        let chunks = (l1..=r1)
            .step_by(512)
            .map(move |at| (at, r1))
            .chain((l2..=r2).step_by(512).map(move |at| (at, r2)));
        for (chunk_left, run_right) in chunks {
            let chunk_right = run_right.min(chunk_left + 511);
            let count = (chunk_right - chunk_left + 1) as usize;
            if !prefix_pass && !scalar_writes {
                delivery[..count * 2].fill(0.0);
            }
            for px in chunk_left..=chunk_right {
                let Some((mut a, ceiling)) = coverage_at(px, py) else {
                    continue;
                };
                let (px, py) = (px as usize, py as usize);
                if prefix_pass {
                    if let Some(buffer) = buffer.as_deref_mut() {
                        buffer.commit_coverage_at(active, px, py, a, ceiling);
                    }
                    continue;
                }
                if scalar_writes {
                    writer.as_mut().unwrap().edit(px, py, |pixels| {
                        let mut color = color;
                        if let Some(buffer) = buffer.as_deref_mut() {
                            if tracking {
                                (a, color) = buffer
                                    .accumulate_color_at(active, px, py, pixels, a, ceiling, color);
                            } else {
                                a = buffer.accumulate_at(active, px, py, pixels, a, ceiling);
                            }
                        }
                        paint_pixel(pixels, a, color, erase, alpha_locked);
                    });
                } else {
                    delivery[(px - chunk_left as usize) * 2] = a;
                    delivery[(px - chunk_left as usize) * 2 + 1] = ceiling;
                }
            }
            if prefix_pass || scalar_writes {
                continue;
            }
            let mut at = 0;
            while at < count {
                if delivery[at * 2] <= 0.0 {
                    at += 1;
                    continue;
                }
                let start = at;
                while at < count && delivery[at * 2] > 0.0 {
                    at += 1;
                }
                writer.as_mut().unwrap().edit_span(
                    chunk_left as usize + start,
                    py as usize,
                    at - start,
                    |offset, pixels| {
                        let index = start + offset;
                        let mut a = delivery[index * 2];
                        let mut color = color;
                        if let Some(buffer) = buffer.as_deref_mut() {
                            let (x, ceiling) =
                                (chunk_left as usize + index, delivery[index * 2 + 1]);
                            if tracking {
                                (a, color) = buffer.accumulate_color_at(
                                    active,
                                    x,
                                    py as usize,
                                    pixels,
                                    a,
                                    ceiling,
                                    color,
                                );
                            } else {
                                a = buffer.accumulate_at(
                                    active,
                                    x,
                                    py as usize,
                                    pixels,
                                    a,
                                    ceiling,
                                );
                            }
                        }
                        paint_pixel(pixels, a, color, erase, alpha_locked);
                    },
                );
            }
        }
    }
}

/// How far a Clone dab moves a pixel toward its source: the tip's coverage
/// at full opacity, so a solid tip at 100% copies exactly.
fn clone_amount(a: f32, ceiling: f32, opacity: f32) -> f32 {
    (a / ceiling.max(f32::MIN_POSITIVE)).min(1.0) * opacity.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runs from a tip measured once hold exactly the pixels the dab
    /// paints and the dab before did not, as asking the tip pixel by pixel.
    #[test]
    fn measured_tip_rows_give_exactly_the_new_pixels() {
        use crate::brush::Tip;
        let mut checked = 0;
        for (size, tip, angle, aspect) in [
            (1.0, Tip::Round, 0.0, 1.0),
            (2.0, Tip::Square, 0.0, 1.0),
            (7.0, Tip::Round, 0.0, 1.0),
            (24.0, Tip::Round, 0.0, 1.0),
            (31.0, Tip::Square, 30.0, 0.6),
            (48.0, Tip::Round, 70.0, 0.4),
            (300.0, Tip::Round, 0.0, 1.0),
        ] {
            let brush = Brush {
                size,
                tip,
                angle,
                aspect,
                pixel: true,
                pressure_size: false,
                ..Brush::default()
            };
            let maps = [
                [1.0, 0.0, 0.0, 1.0],
                [-1.0, 0.0, 0.0, 1.0],
                [0.0, 1.0, -1.0, 0.0],
            ];
            for map in maps {
                for step in [[1, 0], [0, -1], [1, 1], [-1, 1], [0, 0]] {
                    let center = |x: i32, y: i32| {
                        let offset = if size as i32 % 2 == 0 { 0.0 } else { 0.5 };
                        crate::stroke::Sample {
                            x: x as f32 + offset,
                            y: y as f32 + offset,
                            pressure: 1.0,
                            ..Default::default()
                        }
                    };
                    let (x, y) = (400, 380);
                    let before = DabRaster::new(center(x, y), &brush, map, 1000, 1000);
                    let mut raster =
                        DabRaster::new(center(x + step[0], y + step[1]), &brush, map, 1000, 1000);
                    raster.covered = Some(before.position);
                    let rect = [raster.left, raster.top, raster.right, raster.bottom];
                    let runs = runs_from_shape(&raster, &brush, before.position, rect)
                        .expect("pixel dabs sit on the grid");
                    for py in rect[1]..=rect[3] {
                        let [l1, r1, l2, r2] = runs[(py - rect[1]) as usize];
                        for px in rect[0]..=rect[2] {
                            let new = pixel_inside(&raster, &brush, raster.position, px, py)
                                && !pixel_inside(&raster, &brush, before.position, px, py);
                            let listed = (l1..=r1).contains(&px) || (l2..=r2).contains(&px);
                            assert_eq!(listed, new, "{size} {tip:?} {map:?} {step:?} at {px},{py}");
                        }
                    }
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 7 * 3 * 5);
    }
}
