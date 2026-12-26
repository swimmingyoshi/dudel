//! Smudge and blur dabs: brushes that move or soften the paint already on
//! the layer instead of laying down a color.
//!
//! Each dab first copies the area it can read into a premultiplied scratch
//! (so pixels it changes are not read back within the same dab), then mixes
//! every covered pixel toward its source by the dab's delivery:
//!
//! - **Smudge** reads the layer where the previous dab was, so paint is
//!   carried along the stroke.
//! - **Blur** reads a box-blurred copy of the area around the dab.
//! - **Liquify** reads where the dab's warp sends each pixel (`warped`),
//!   smoothly between pixels, and takes that outright: the warp fades with
//!   the tip, so a soft tip bends the image without a seam.
//!
//! The stroke buffer records each pixel's original before it first changes,
//! so cancel and undo work as for painting.
use crate::brush::{Blend, Warp};

/// Premultiplied RGBA in 0..=1 for one dab's readable area.
#[derive(Default)]
pub struct Scratch {
    /// Left, top, right, bottom (exclusive) in canvas pixels.
    rect: [usize; 4],
    /// Canvas pixels per side of one value: 1, or more when a wide blur is
    /// worked out on a coarser grid (`coarse`).
    cell: usize,
    /// The cells that hold `rect`: left, top, right, bottom (exclusive), in
    /// cells. Cells sit on the canvas's own grid (cell `c` covers pixels
    /// `c * cell..`), so they do not shift as the dab moves; the ones on
    /// the border may reach past `rect`.
    grid: [usize; 4],
    /// For each column and each row of `rect` of a coarse copy: the two
    /// cells it lies between and how far it is from the first.
    across: Vec<(usize, usize, f32)>,
    down: Vec<(usize, usize, f32)>,
    /// One value per cell of `grid`, row by row.
    values: Vec<[f32; 4]>,
    /// The area blurred along its rows, on the way to blurring its columns.
    line: Vec<[f32; 4]>,
    /// Heal: what to add to the copy's straight color, measured once per
    /// dab before it paints (`measure_heal`): per channel, the amount at
    /// `heal_center` and how it changes per pixel across and down.
    heal: [[f32; 3]; 3],
    heal_center: [f32; 2],
}

/// Weighted sums for fitting each channel's straight color as a plane over
/// a dab: weights are the tip's coverage times the paint's alpha, so
/// premultiplied values carry their own weight.
#[derive(Default)]
struct Plane {
    /// Σw, Σwx, Σwy, Σwx², Σwxy, Σwy².
    moments: [f64; 6],
    /// Per channel Σw·v, Σw·v·x, Σw·v·y.
    values: [[f64; 3]; 3],
}

impl Plane {
    fn add(&mut self, [x, y]: [f64; 2], coverage: f32, premultiplied: [f32; 4]) {
        let a = f64::from(coverage);
        let w = a * f64::from(premultiplied[3]);
        let m = &mut self.moments;
        m[0] += w;
        m[1] += w * x;
        m[2] += w * y;
        m[3] += w * x * x;
        m[4] += w * x * y;
        m[5] += w * y * y;
        for (sums, value) in self.values.iter_mut().zip(premultiplied) {
            let v = a * f64::from(value);
            sums[0] += v;
            sums[1] += v * x;
            sums[2] += v * y;
        }
    }

    /// Per channel the plane's value at the middle and its slopes across
    /// and down; a flat average where the dab is too small or thin to tell
    /// a slope; None with no paint.
    fn fit(&self) -> Option<[[f64; 3]; 3]> {
        let [w, wx, wy, wxx, wxy, wyy] = self.moments;
        if w < 1e-4 {
            return None;
        }
        // The normal equations [w wx wy; wx wxx wxy; wy wxy wyy] b = v,
        // solved by Cramer's rule.
        let m = [[w, wx, wy], [wx, wxx, wxy], [wy, wxy, wyy]];
        let det = |m: [[f64; 3]; 3]| {
            m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
                - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
                + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
        };
        let whole = det(m);
        // Spread over less than about two pixels each way: no slope to trust.
        let spread = (wxx * w - wx * wx).min(wyy * w - wy * wy);
        let flat = |c: usize| [self.values[c][0] / w, 0.0, 0.0];
        if spread < 4.0 * w * w || whole.abs() < 1e-9 {
            return Some(std::array::from_fn(flat));
        }
        Some(std::array::from_fn(|c| {
            let v = self.values[c];
            std::array::from_fn(|k| {
                let mut column = m;
                for (row, value) in column.iter_mut().zip(v) {
                    row[k] = value;
                }
                det(column) / whole
            })
        }))
    }
}

impl Scratch {
    pub fn capacity_bytes(&self) -> usize {
        (self.values.capacity() + self.line.capacity()) * std::mem::size_of::<[f32; 4]>()
    }
    /// Take `rect` in cells of `cell` pixels a side.
    fn lay_out(&mut self, rect: [usize; 4], cell: usize) {
        self.rect = rect;
        self.cell = cell;
        self.grid = [
            rect[0] / cell,
            rect[1] / cell,
            rect[2].div_ceil(cell),
            rect[3].div_ceil(cell),
        ];
        self.across.clear();
        self.down.clear();
        if cell > 1 {
            // 2 and 4 have exact reciprocals.
            let per_pixel = 1.0 / cell as f32;
            let between = |v: usize, first: usize, end: usize| {
                let count = end - first;
                let f = ((v as f32 + 0.5) * per_pixel - 0.5 - first as f32)
                    .clamp(0.0, (count - 1) as f32);
                let low = f as usize;
                (low, (low + 1).min(count - 1), f - low as f32)
            };
            let grid = self.grid;
            self.across
                .extend((rect[0]..rect[2]).map(|x| between(x, grid[0], grid[2])));
            self.down
                .extend((rect[1]..rect[3]).map(|y| between(y, grid[1], grid[3])));
        }
    }
}

/// Pixels per side of a cell for a blur of radius `r`.
///
/// A blur this wide leaves nothing finer than a few pixels, so it is worked
/// out on averages of 2 x 2 or 4 x 4 pixels and read back between them: a
/// sixteenth of the work at 4. It was the largest part of a large wet dab.
/// The radius in cells stays at 4 or more, and narrow blurs keep every
/// pixel.
fn coarse(r: usize) -> usize {
    match r {
        16.. => 4,
        8..16 => 2,
        _ => 1,
    }
}

/// Paint vertical stripes of `color` across columns `left..right`, so
/// previews of smudge and blur brushes have something to move.
pub fn preview_stripes(
    doc: &mut crate::document::Document,
    color: [u8; 3],
    [left, right]: [usize; 2],
) {
    let (width, height) = (doc.width, doc.height);
    let mut writer = doc.layers[0].pixels.writer();
    for y in 0..height {
        for x in left.min(width)..right.min(width) {
            if (x - left) / 10 % 2 == 0 {
                writer
                    .rgba_mut(y * width + x)
                    .copy_from_slice(&[color[0], color[1], color[2], 255]);
            }
        }
    }
}

/// How far a blur dab reaches, in pixels, for a tip of this radius.
pub fn blur_radius(radius: f32) -> usize {
    (radius * 0.25).round().clamp(1.0, 24.0) as usize
}

#[inline(always)]
fn premultiply(p: [u8; 4]) -> [f32; 4] {
    // Four alike divisions and products, which run as one of each.
    let v = p.map(|v| f32::from(v) / 255.0);
    let a = v[3];
    let by = [a, a, a, 1.0];
    [v[0] * by[0], v[1] * by[1], v[2] * by[2], v[3] * by[3]]
}

/// Rows per band when a large copy is made or blurred across cores.
const BAND: usize = 32;

/// Whether an area is worth splitting across cores.
fn large(w: usize, h: usize) -> bool {
    w * h >= 1 << 14 && h > BAND
}

/// `capture_rows` from a function of single pixels.
#[allow(clippy::too_many_arguments)]
pub fn capture(
    scratch: &mut Scratch,
    read: impl Fn(usize, usize) -> [u8; 4] + Sync,
    size: [usize; 2],
    bounds: [i32; 4],
    blend: Blend,
    smear: [f32; 2],
    radius: f32,
) {
    let read_row = |y: usize, left: usize, row: &mut [[u8; 4]]| {
        for (i, pixel) in row.iter_mut().enumerate() {
            *pixel = read(left + i, y);
        }
    };
    capture_rows(scratch, read_row, size, bounds, blend, smear, radius);
}

/// Copy the area a dab can read: its bounds, widened by how far it reaches.
/// Blur then softens the copy. A large area is copied in row bands across
/// cores. For a wide blur the copy is of cell averages (`coarse`).
/// `read_row(y, left, row)` fills `row` with the pixels from (`left`, `y`).
#[allow(clippy::too_many_arguments)]
pub fn capture_rows(
    scratch: &mut Scratch,
    read_row: impl Fn(usize, usize, &mut [[u8; 4]]) + Sync,
    [width, height]: [usize; 2],
    bounds: [i32; 4],
    blend: Blend,
    smear: [f32; 2],
    radius: f32,
) {
    let reach = match blend {
        Blend::Smudge => smear[0].abs().max(smear[1].abs()).ceil() as i32 + 2,
        Blend::Blur | Blend::Wet => blur_radius(radius) as i32,
        Blend::Liquify => liquify_reach(smear, radius),
        Blend::Paint | Blend::Clone | Blend::Heal => 0,
    };
    let clamp = |v: i32, limit: usize| v.clamp(0, limit as i32) as usize;
    // Clone reads only where its source lies: the dab's bounds moved back
    // by the offset, a pixel wider for reading between pixels.
    let shift = if blend.copies() {
        [-smear[0].floor() as i32, -smear[1].floor() as i32]
    } else {
        [0, 0]
    };
    let grow = i32::from(blend.copies());
    let rect = [
        clamp(bounds[0] - reach + shift[0] - grow, width),
        clamp(bounds[1] - reach + shift[1] - grow, height),
        clamp(bounds[2] + 1 + reach + shift[0] + grow, width),
        clamp(bounds[3] + 1 + reach + shift[1] + grow, height),
    ];
    let blurs = matches!(blend, Blend::Blur | Blend::Wet);
    let r = blur_radius(radius);
    let cell = if blurs { coarse(r) } else { 1 };
    scratch.lay_out(rect, cell);
    let grid = scratch.grid;
    let (w, h) = (grid[2] - grid[0], grid[3] - grid[1]);
    let timed = crate::stage_timer::scope(crate::stage_timer::Stage::Capture);
    // Every value is written below, so what a previous dab left need not
    // be cleared first.
    scratch.values.resize(w * h, [0.0; 4]);
    // Rows of cells from row `first` on.
    let copy = |rows: &mut [[f32; 4]], first: usize| {
        let mut pixels = vec![[0u8; 4]; rect[2] - rect[0]];
        for (row, values) in rows.chunks_exact_mut(w).enumerate() {
            let y = (first + row) * cell;
            if cell == 1 {
                read_row(y, rect[0], &mut pixels);
                for (value, pixel) in values.iter_mut().zip(&pixels) {
                    *value = premultiply(*pixel);
                }
                continue;
            }
            // The average of each cell's pixels inside the copy, summed a
            // row of pixels at a time: each cell still adds its own pixels
            // from left to right, top to bottom.
            let ys = y.max(rect[1])..(y + cell).min(rect[3]);
            values.fill([0.0; 4]);
            // The first cell may start left of the copy.
            let lead = ((grid[0] + 1) * cell).min(rect[2]) - rect[0];
            for y in ys.clone() {
                read_row(y, rect[0], &mut pixels);
                let (start, rest) = pixels.split_at(lead);
                let cells = std::iter::once(start).chain(rest.chunks(cell));
                for (sum, pixels) in values.iter_mut().zip(cells) {
                    for pixel in pixels {
                        let pixel = premultiply(*pixel);
                        for c in 0..4 {
                            sum[c] += pixel[c];
                        }
                    }
                }
            }
            for (column, value) in values.iter_mut().enumerate() {
                let x = (grid[0] + column) * cell;
                let across = (x + cell).min(rect[2]) - x.max(rect[0]);
                let count = (across * ys.len()) as f32;
                *value = value.map(|v| v / count);
            }
        }
    };
    // Bands of the same height in pixels whatever the cell.
    let band = (BAND / cell).max(1);
    if large(rect[2] - rect[0], rect[3] - rect[1]) {
        let bands: Vec<_> = scratch
            .values
            .chunks_mut(w * band)
            .map(std::sync::Mutex::new)
            .collect();
        for result in crate::parallel::run(bands.len(), |i| {
            copy(&mut bands[i].lock().unwrap(), grid[1] + i * band);
        }) {
            result.expect("Capture worker panicked");
        }
    } else if w > 0 {
        copy(&mut scratch.values, grid[1]);
    }
    drop(timed);
    if blurs {
        let _timed = crate::stage_timer::scope(crate::stage_timer::Stage::Blur);
        // Two box passes approximate a smooth (tent) blur.
        for r in pass_radii(r, cell) {
            box_blur(scratch, r);
        }
    }
}

/// The radii of the two box passes, in cells, for a blur of `r` pixels.
///
/// A window of 2r + 1 pixels is seldom a whole number of cells, so the two
/// passes may differ by one: the pair is the one whose blur is as wide as
/// two passes of `r` pixels, counting what averaging into cells and
/// reading between them already soften (a quarter cell squared).
fn pass_radii(r: usize, cell: usize) -> [usize; 2] {
    if cell == 1 {
        return [r; 2];
    }
    let window = (2 * r + 1) as f32 / cell as f32;
    let wanted = 2.0 * window * window - 3.0;
    let low = ((window - 1.0) / 2.0).floor() as usize;
    let width = |r: usize| ((2 * r + 1) * (2 * r + 1)) as f32;
    [[low, low], [low + 1, low], [low + 1, low + 1]]
        .into_iter()
        .min_by(|a, b| {
            let off = |pair: &[usize; 2]| (width(pair[0]) + width(pair[1]) - wanted).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap()
}

/// Separable box blur of the scratch, averaging only pixels inside it so
/// canvas edges do not darken.
///
/// A wet or blur dab blurs its whole area twice, which was most of such a
/// dab's cost. Rows are blurred in bands across cores into a second buffer,
/// then columns back from it in strips across cores, each strip a row at a
/// time so memory is read in order; nothing is copied in between. Every
/// pixel gets the same sums in the same order as blurring line by line.
fn box_blur(scratch: &mut Scratch, r: usize) {
    let grid = scratch.grid;
    let (w, h) = (grid[2] - grid[0], grid[3] - grid[1]);
    if w == 0 || h == 0 {
        return;
    }
    let Scratch { values, line, .. } = scratch;
    // Along each row, from `values` into `line`. Every value of `line` is
    // written, so what a previous dab left need not be cleared first.
    line.resize(values.len(), [0.0; 4]);
    let blur_rows = |from: &[[f32; 4]], to: &mut [[f32; 4]]| {
        for (from, to) in from.chunks_exact(w).zip(to.chunks_exact_mut(w)) {
            let mut sum = [0.0f32; 4];
            for v in from.iter().take(r.min(w - 1) + 1) {
                for c in 0..4 {
                    sum[c] += v[c];
                }
            }
            for i in 0..w {
                // Window [i - r, i + r] clipped to the row.
                let (low, high) = (i.saturating_sub(r), (i + r).min(w - 1));
                let n = (high - low + 1) as f32;
                for c in 0..4 {
                    to[i][c] = sum[c] / n;
                }
                if i + r + 1 < w {
                    let v = from[i + r + 1];
                    for c in 0..4 {
                        sum[c] += v[c];
                    }
                }
                if i >= r {
                    let v = from[i - r];
                    for c in 0..4 {
                        sum[c] -= v[c];
                    }
                }
            }
        }
    };
    if large(w, h) {
        let bands: Vec<_> = line
            .chunks_mut(w * BAND)
            .map(std::sync::Mutex::new)
            .collect();
        let values: &[[f32; 4]] = values;
        for result in crate::parallel::run(bands.len(), |i| {
            let mut band = bands[i].lock().unwrap();
            blur_rows(&values[i * w * BAND..][..band.len()], &mut band);
        }) {
            result.expect("Blur worker panicked");
        }
    } else {
        blur_rows(values, line);
    }
    // Down each column, from `line` back into `values`: one running sum per
    // column, moved a row at a time. A column's sums do not depend on its
    // neighbors, so strips of columns go to different cores.
    let line: &[[f32; 4]] = line;
    let add = |sums: &mut [[f32; 4]], row: &[[f32; 4]], sign: f32| {
        for (sum, v) in sums.iter_mut().zip(row) {
            for c in 0..4 {
                sum[c] += sign * v[c];
            }
        }
    };
    // Columns `first..first + rows[0].len()`, with that strip of every row.
    let blur_columns = |first: usize, rows: &mut [&mut [[f32; 4]]]| {
        let width = rows[0].len();
        let source = |i: usize| &line[i * w + first..][..width];
        let mut sums = vec![[0.0f32; 4]; width];
        for i in 0..=r.min(h - 1) {
            add(&mut sums, source(i), 1.0);
        }
        for (i, row) in rows.iter_mut().enumerate() {
            let (low, high) = (i.saturating_sub(r), (i + r).min(h - 1));
            let n = (high - low + 1) as f32;
            for (out, sum) in row.iter_mut().zip(&sums) {
                for c in 0..4 {
                    out[c] = sum[c] / n;
                }
            }
            if i + r + 1 < h {
                add(&mut sums, source(i + r + 1), 1.0);
            }
            if i >= r {
                add(&mut sums, source(i - r), -1.0);
            }
        }
    };
    let strips = if large(w, h) {
        (w / 32).clamp(1, 16)
    } else {
        1
    };
    // Strip `s` starts at column `start(s)`.
    let start = |s: usize| s * (w / strips) + s.min(w % strips);
    let mut columns: Vec<Vec<&mut [[f32; 4]]>> =
        (0..strips).map(|_| Vec::with_capacity(h)).collect();
    for row in values.chunks_exact_mut(w) {
        let mut rest = row;
        for (s, column) in columns.iter_mut().enumerate() {
            let (strip, after) = rest.split_at_mut(start(s + 1) - start(s));
            column.push(strip);
            rest = after;
        }
    }
    if strips == 1 {
        blur_columns(0, &mut columns[0]);
    } else {
        let columns: Vec<_> = columns.into_iter().map(std::sync::Mutex::new).collect();
        for result in crate::parallel::run(strips, |s| {
            blur_columns(start(s), &mut columns[s].lock().unwrap());
        }) {
            result.expect("Blur worker panicked");
        }
    }
}

impl Scratch {
    fn at(&self, x: usize, y: usize) -> [f32; 4] {
        let w = self.rect[2] - self.rect[0];
        self.values[(y - self.rect[1]) * w + (x - self.rect[0])]
    }
    /// The value at pixel (`x`, `y`) of a coarse copy, read between the
    /// four cells around it. A cell's value belongs to its center.
    fn between_cells(&self, x: usize, y: usize) -> [f32; 4] {
        let w = self.grid[2] - self.grid[0];
        let (x0, x1, tx) = self.across[x - self.rect[0]];
        let (y0, y1, ty) = self.down[y - self.rect[1]];
        let value = |x: usize, y: usize| self.values[y * w + x];
        let (a, b, c, d) = (value(x0, y0), value(x1, y0), value(x0, y1), value(x1, y1));
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bottom = c[i] + (d[i] - c[i]) * tx;
            out[i] = top + (bottom - top) * ty;
        }
        out
    }
    /// Heal: measure how the paint under the dab differs in color from
    /// the paint it copies, so the copy can take the color and light of
    /// where it lands (`healed`). Each side's color is fitted as a plane
    /// across the dab, weighted by the tip's coverage, so a gradient where
    /// it lands (light falling across a cheek, say) carries into the copy
    /// rather than one average. Call once a dab, after `capture` and before
    /// any pixel changes.
    pub fn measure_heal(
        &mut self,
        smear: [f32; 2],
        size: [usize; 2],
        [left, top, right, bottom]: [i32; 4],
        read: impl Fn(usize, usize) -> [u8; 4],
        coverage: impl Fn(i32, i32) -> Option<f32>,
    ) {
        let center = [(left + right) as f64 / 2.0, (top + bottom) as f64 / 2.0];
        let (mut under, mut copied) = (Plane::default(), Plane::default());
        for py in top..=bottom {
            for px in left..=right {
                let Some(a) = coverage(px, py).filter(|a| *a > 0.0) else {
                    continue;
                };
                let (x, y) = (px as usize, py as usize);
                if !self.clone_reaches(smear, size, x, y) {
                    continue;
                }
                let at = [px as f64 - center[0], py as f64 - center[1]];
                under.add(at, a, premultiply(read(x, y)));
                copied.add(at, a, self.source(Blend::Heal, smear, x, y));
            }
        }
        self.heal_center = center.map(|v| v as f32);
        // Clear paint on either side has no color to match.
        self.heal = match (under.fit(), copied.fit()) {
            (Some(here), Some(there)) => {
                std::array::from_fn(|c| std::array::from_fn(|k| (here[c][k] - there[c][k]) as f32))
            }
            _ => [[0.0; 3]; 3],
        };
    }
    /// A Heal dab's copy of `source` at pixel (`x`, `y`), shifted to the
    /// color under the dab there.
    pub fn healed(&self, source: [f32; 4], x: usize, y: usize) -> [f32; 4] {
        let a = source[3];
        let at = [
            x as f32 - self.heal_center[0],
            y as f32 - self.heal_center[1],
        ];
        let mut out = source;
        for c in 0..3 {
            let [shift, across, down] = self.heal[c];
            let shift = shift + across * at[0] + down * at[1];
            out[c] = (source[c] + shift * a).clamp(0.0, a);
        }
        out
    }
    /// Whether a Clone dab has a source for pixel (`x`, `y`): one inside
    /// the canvas. Where it has none the pixel is left as it is.
    pub fn clone_reaches(
        &self,
        smear: [f32; 2],
        [width, height]: [usize; 2],
        x: usize,
        y: usize,
    ) -> bool {
        let (fx, fy) = (x as f32 - smear[0], y as f32 - smear[1]);
        self.rect[0] < self.rect[2]
            && self.rect[1] < self.rect[3]
            && fx >= -0.5
            && fy >= -0.5
            && fx <= width as f32 - 0.5
            && fy <= height as f32 - 0.5
    }
    /// What pixel (`x`, `y`) moves toward.
    pub fn source(&self, blend: Blend, smear: [f32; 2], x: usize, y: usize) -> [f32; 4] {
        if blend != Blend::Smudge && !blend.copies() {
            return if self.cell > 1 {
                self.between_cells(x, y)
            } else {
                self.at(x, y)
            };
        }
        // Bilinear read where this pixel was one dab ago, held inside the copy.
        let fx = (x as f32 - smear[0]).clamp(self.rect[0] as f32, (self.rect[2] - 1) as f32);
        let fy = (y as f32 - smear[1]).clamp(self.rect[1] as f32, (self.rect[3] - 1) as f32);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = (
            (x0 + 1).min(self.rect[2] - 1),
            (y0 + 1).min(self.rect[3] - 1),
        );
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let (a, b, c, d) = (
            self.at(x0, y0),
            self.at(x1, y0),
            self.at(x0, y1),
            self.at(x1, y1),
        );
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bottom = c[i] + (d[i] - c[i]) * tx;
            out[i] = top + (bottom - top) * ty;
        }
        out
    }
}

/// Turn per Liquify dab at full strength, in radians.
const TWIRL: f32 = 0.2;
/// Scale per Pinch or Swell dab at full strength.
const PINCH: f32 = 0.1;

/// How far a Liquify dab can read from the pixel it changes.
fn liquify_reach(smear: [f32; 2], radius: f32) -> i32 {
    let push = smear[0].hypot(smear[1]);
    // A twirl moves a pixel at most its distance times the angle, a pinch
    // its distance times the scale.
    (push + radius * TWIRL.max(PINCH) * 1.2).ceil() as i32 + 3
}

/// Where a Liquify dab centered at `center` sends the pixel centered at
/// `at` for its look, by `amount` of the full warp.
pub fn warp_source(
    warp: Warp,
    center: [f32; 2],
    smear: [f32; 2],
    amount: f32,
    at: [f32; 2],
) -> [f32; 2] {
    let rel = [at[0] - center[0], at[1] - center[1]];
    let turn = |angle: f32| {
        // A pixel shows what was `angle` back around the center; y runs
        // down, so a positive angle turns the picture clockwise.
        let (sin, cos) = (-angle).sin_cos();
        [
            center[0] + rel[0] * cos - rel[1] * sin,
            center[1] + rel[0] * sin + rel[1] * cos,
        ]
    };
    let scale = |by: f32| [center[0] + rel[0] * by, center[1] + rel[1] * by];
    match warp {
        Warp::Push => [at[0] - smear[0] * amount, at[1] - smear[1] * amount],
        Warp::TwirlRight => turn(TWIRL * amount),
        Warp::TwirlLeft => turn(-TWIRL * amount),
        Warp::Pinch => scale(1.0 + PINCH * amount),
        Warp::Swell => scale(1.0 / (1.0 + PINCH * amount)),
    }
}

/// Catmull-Rom weights for the four samples around a point `t` past the
/// second.
fn cubic_weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

impl Scratch {
    /// Liquify: what the pixel at (`x`, `y`) shows after the dab's warp,
    /// read with a cubic (sharper than between-pixels reading, so the
    /// many small warps of a stroke soften the image less), held inside
    /// the copy.
    pub fn warped(
        &self,
        warp: Warp,
        center: [f32; 2],
        smear: [f32; 2],
        amount: f32,
        x: usize,
        y: usize,
    ) -> [f32; 4] {
        let at = [x as f32 + 0.5, y as f32 + 0.5];
        let [sx, sy] = warp_source(warp, center, smear, amount, at);
        let (fx, fy) = (sx - 0.5, sy - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (wx, wy) = (cubic_weights(fx - x0), cubic_weights(fy - y0));
        let clamp = |v: f32, low: usize, high: usize| {
            (v as i64).clamp(low as i64, high as i64 - 1) as usize
        };
        let mut out = [0.0f32; 4];
        for (j, wy) in wy.iter().enumerate() {
            let py = clamp(y0 + j as f32 - 1.0, self.rect[1], self.rect[3]);
            for (i, wx) in wx.iter().enumerate() {
                let px = clamp(x0 + i as f32 - 1.0, self.rect[0], self.rect[2]);
                let value = self.at(px, py);
                let w = wx * wy;
                for c in 0..4 {
                    out[c] += value[c] * w;
                }
            }
        }
        // The cubic overshoots at hard edges: keep a valid premultiplied
        // color.
        out[3] = out[3].clamp(0.0, 1.0);
        for c in 0..3 {
            out[c] = out[c].clamp(0.0, out[3]);
        }
        out
    }
}

/// Move `pixel` toward premultiplied `source` by `amount`. Lock transparency
/// keeps the pixel's alpha and changes only its color. With `pigment`, the
/// colors mix as paint does (`pigment::mix`).
pub fn mix(pixel: &mut [u8], source: [f32; 4], amount: f32, alpha_locked: bool, pigment: bool) {
    let amount = amount.clamp(0.0, 1.0);
    let current = premultiply([pixel[0], pixel[1], pixel[2], pixel[3]]);
    let mut out = [0.0; 4];
    for c in 0..4 {
        out[c] = current[c] + (source[c] - current[c]) * amount;
    }
    if pigment && current[3] > 0.0 && source[3] > 0.0 && out[3] > 0.0 {
        // The share of the result that comes from the source, as paint.
        let share = (source[3] * amount / out[3]).clamp(0.0, 1.0);
        let byte = |v: f32| crate::document::round_byte(v * 255.0);
        let from = [pixel[0], pixel[1], pixel[2]];
        let to = [0, 1, 2].map(|c| byte(source[c] / source[3]));
        let mixed = crate::pigment::mix(from, to, share);
        for c in 0..3 {
            out[c] = f32::from(mixed[c]) / 255.0 * out[3];
        }
    }
    let alpha = if alpha_locked {
        f32::from(pixel[3]) / 255.0
    } else {
        out[3]
    };
    let byte = |v: f32| crate::document::round_byte(v * 255.0);
    if out[3] * 255.0 < 0.5 {
        // Fully clear: keep the hidden color, as erasing does.
        if !alpha_locked {
            pixel[3] = 0;
        }
        return;
    }
    for c in 0..3 {
        pixel[c] = byte(out[c] / out[3]);
    }
    pixel[3] = byte(alpha);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blur as first written: every row, then every column, one line
    /// at a time.
    fn blur_line_by_line(values: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
        let mut pass = |count: usize, lines: usize, at: &dyn Fn(usize, usize) -> usize| {
            for l in 0..lines {
                let line: Vec<[f32; 4]> = (0..count).map(|i| values[at(l, i)]).collect();
                let mut sum = [0.0f32; 4];
                for v in line.iter().take(r.min(count - 1) + 1) {
                    for c in 0..4 {
                        sum[c] += v[c];
                    }
                }
                for i in 0..count {
                    let (low, high) = (i.saturating_sub(r), (i + r).min(count - 1));
                    let n = (high - low + 1) as f32;
                    for c in 0..4 {
                        values[at(l, i)][c] = sum[c] / n;
                    }
                    if i + r + 1 < count {
                        for c in 0..4 {
                            sum[c] += line[i + r + 1][c];
                        }
                    }
                    if i >= r {
                        for c in 0..4 {
                            sum[c] -= line[i - r][c];
                        }
                    }
                }
            }
        };
        pass(w, h, &|row, i| row * w + i);
        pass(h, w, &|column, i| i * w + column);
    }

    #[test]
    fn the_banded_blur_equals_blurring_line_by_line_bit_for_bit() {
        // Small (one thread), large (bands across cores), and a radius
        // wider than the area.
        for (w, h, r) in [(7, 5, 2), (300, 210, 24), (190, 97, 9), (3, 200, 40)] {
            let values: Vec<[f32; 4]> = (0..w * h)
                .map(|i| {
                    let n = (i as u32).wrapping_mul(2_654_435_761);
                    [0, 8, 16, 24].map(|shift| ((n >> shift) & 0xFF) as f32 / 255.0)
                })
                .collect();
            let mut expected = values.clone();
            blur_line_by_line(&mut expected, w, h, r);
            let mut scratch = Scratch {
                values,
                ..Scratch::default()
            };
            scratch.lay_out([10, 20, 10 + w, 20 + h], 1);
            box_blur(&mut scratch, r);
            assert!(scratch.values == expected, "{w} x {h}, radius {r}");
        }
    }

    /// A wide blur worked out on cells of 4 x 4 pixels, against the same
    /// blur of every pixel: how far apart the two are, at most, over the
    /// pixels a 300 px dab reads.
    fn coarse_blur_error(read: impl Fn(usize, usize) -> [u8; 4] + Sync) -> f32 {
        let (size, bounds, radius) = ([640, 600], [150i32, 141, 451, 442], 150.0);
        let mut coarse_copy = Scratch::default();
        capture(
            &mut coarse_copy,
            &read,
            size,
            bounds,
            Blend::Wet,
            [0.0; 2],
            radius,
        );
        assert_eq!(coarse_copy.cell, 4);
        let rect = coarse_copy.rect;
        let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
        let mut exact = Scratch {
            values: (0..w * h)
                .map(|i| premultiply(read(rect[0] + i % w, rect[1] + i / w)))
                .collect(),
            ..Scratch::default()
        };
        exact.lay_out(rect, 1);
        for _ in 0..2 {
            box_blur(&mut exact, blur_radius(radius));
        }
        assert_eq!(pass_radii(blur_radius(radius), 4), [6, 5]);
        let mut worst = 0.0f32;
        for y in bounds[1] as usize..=bounds[3] as usize {
            for x in bounds[0] as usize..=bounds[2] as usize {
                let a = coarse_copy.source(Blend::Wet, [0.0; 2], x, y);
                let b = exact.source(Blend::Wet, [0.0; 2], x, y);
                for c in 0..4 {
                    worst = worst.max((a[c] - b[c]).abs());
                }
            }
        }
        worst
    }

    #[test]
    fn a_wide_blur_on_cells_stays_close_to_the_blur_of_every_pixel() {
        let level = 1.0 / 255.0;
        // One flat color: the same, but for rounding.
        let flat = coarse_blur_error(|_, _| [200, 40, 30, 255]);
        // A smooth ramp.
        let ramp =
            coarse_blur_error(|x, y| [(x * 255 / 640) as u8, (y * 255 / 600) as u8, 90, 255]);
        // Paint ending at a hard, slanted edge, transparent beyond.
        let edge = coarse_blur_error(|x, y| {
            if x + y / 3 < 420 {
                [20, 60, 200, 255]
            } else {
                [0; 4]
            }
        });
        // Stripes 10 px wide, black and white: the harshest paint there is
        // to blur. The wet mix moves a pixel at most 70% of the way to this
        // value, and the dab then paints over it.
        let stripes = coarse_blur_error(|x, _| {
            if x / 10 % 2 == 0 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        });
        eprintln!(
            "coarse blur error in levels: flat {:.4}, ramp {:.3}, edge {:.3}, stripes {:.3}",
            flat * 255.0,
            ramp * 255.0,
            edge * 255.0,
            stripes * 255.0
        );
        assert!(flat < 1e-5, "{flat}");
        assert!(ramp < level, "{ramp}");
        assert!(edge < 4.0 * level, "{edge}");
        assert!(stripes < 8.0 * level, "{stripes}");
    }

    #[test]
    fn mixing_is_premultiplied_and_respects_lock_transparency() {
        // Half way from opaque red to clear stays red, at half alpha.
        let mut pixel = [255, 0, 0, 255];
        mix(&mut pixel, [0.0; 4], 0.5, false, false);
        assert_eq!(pixel, [255, 0, 0, 128]);
        // Locked: alpha kept, color moves toward the opaque source.
        let mut pixel = [255, 0, 0, 255];
        mix(&mut pixel, [0.0, 0.0, 1.0, 1.0], 0.5, true, false);
        assert_eq!(pixel, [128, 0, 128, 255]);
        // Fully clearing keeps the hidden color.
        let mut pixel = [10, 20, 30, 255];
        mix(&mut pixel, [0.0; 4], 1.0, false, false);
        assert_eq!(pixel, [10, 20, 30, 0]);
    }

    use crate::document::Document;
    use crate::stroke_buffer::{Settings, StrokeBuffer};

    /// Stripes 10 px wide across a 120 x 60 layer.
    fn striped() -> Document {
        let mut doc = Document::new(120, 60);
        preview_stripes(&mut doc, [200, 40, 40], [0, 120]);
        doc
    }
    fn settings(blend: Blend) -> Settings {
        Settings {
            target: crate::paint_target::Target::Raster,
            brush: crate::brush::Brush {
                size: 16.0,
                opacity: 0.9,
                hardness: 0.6,
                spacing: 0.05,
                pressure_size: false,
                taper_out: 20.0,
                blend,
                ..Default::default()
            },
            color: [0, 0, 255],
            secondary: [0, 0, 255],
            erase: false,
            layer: 0,
            symmetry: Default::default(),
        }
    }
    /// Dabs of a straight stroke left to right along y = 30.
    fn dabs(settings: &Settings) -> Vec<crate::stroke::Sample> {
        let mut stroke = crate::stroke::Stroke::default();
        let mut dabs = Vec::new();
        for i in 0..=10 {
            let sample = crate::stroke::Sample {
                x: 15.0 + i as f32 * 9.0,
                y: 30.0,
                pressure: 1.0,
                pressure_known: true,
                ..Default::default()
            };
            dabs.extend(if i == 10 {
                stroke.finish(sample, &settings.brush)
            } else {
                stroke.sample(sample, &settings.brush)
            });
        }
        dabs
    }
    fn paint(doc: &mut Document, settings: &Settings) -> StrokeBuffer {
        let mut buffer = StrokeBuffer::default();
        for dab in dabs(settings) {
            buffer.paint(doc, dab, settings);
        }
        buffer.finish_tail(doc, settings);
        buffer
    }

    #[test]
    fn smudge_drags_paint_forward_and_cancel_restores_it() {
        let original = striped();
        let settings = settings(Blend::Smudge);
        let mut doc = original.clone();
        let buffer = paint(&mut doc, &settings);
        // The gap at x 10..20 fills with red dragged from the stripe behind it;
        // the row far from the stroke is untouched. Nothing turns blue.
        let gap = doc.layers[0].pixels.rgba(30 * 120 + 14);
        assert!(gap[3] > 60, "{gap:?}");
        assert!(gap[0] > 150 && gap[2] < 60, "{gap:?}");
        assert_eq!(
            doc.layers[0].pixels.rgba(2 * 120 + 14),
            original.layers[0].pixels.rgba(2 * 120 + 14)
        );
        assert!(buffer.has_visible_changes(&doc));
        buffer.restore(&mut doc);
        assert!(doc.layers[0].pixels == original.layers[0].pixels);
    }

    #[test]
    fn warps_move_pixels_the_way_their_names_say() {
        let center = [50.0, 50.0];
        let at = [60.0, 50.0];
        let distance = |p: [f32; 2]| (p[0] - center[0]).hypot(p[1] - center[1]);
        for warp in Warp::ALL {
            assert_eq!(
                warp_source(warp, center, [3.0, 0.0], 0.0, at),
                at,
                "{warp:?} at no strength"
            );
        }
        // Push: a pixel shows what was behind it along the stroke.
        assert_eq!(
            warp_source(Warp::Push, center, [4.0, -2.0], 0.5, at),
            [58.0, 51.0]
        );
        // Twirls keep the distance; right turns the picture clockwise, so the
        // pixel right of the center shows what was above it (y runs down).
        for (warp, above) in [(Warp::TwirlRight, true), (Warp::TwirlLeft, false)] {
            let from = warp_source(warp, center, [0.0; 2], 1.0, at);
            assert!((distance(from) - 10.0).abs() < 1e-3, "{warp:?}");
            assert_eq!(from[1] < 50.0, above, "{warp:?} {from:?}");
        }
        // Pinch reads from farther out (things shrink), swell from nearer.
        assert!(distance(warp_source(Warp::Pinch, center, [0.0; 2], 1.0, at)) > 10.0);
        assert!(distance(warp_source(Warp::Swell, center, [0.0; 2], 1.0, at)) < 10.0);
    }

    #[test]
    fn liquify_pushes_stripes_along_without_painting_and_cancel_restores_them() {
        let original = striped();
        let settings = settings(Blend::Liquify);
        let mut doc = original.clone();
        let buffer = paint(&mut doc, &settings);
        // Along the stroke the stripes are pushed out of place.
        let moved = (0..120)
            .filter(|&x| {
                let (now, was) = (
                    doc.layers[0].pixels.rgba(30 * 120 + x),
                    original.layers[0].pixels.rgba(30 * 120 + x),
                );
                now[3].abs_diff(was[3]) > 60
            })
            .count();
        assert!(moved > 30, "{moved}");
        // Only the stripes' red moves: nothing turns the brush's blue.
        for at in 0..120 * 60 {
            let pixel = doc.layers[0].pixels.rgba(at);
            assert!(pixel[3] == 0 || pixel[2] < 60, "{at}: {pixel:?}");
        }
        // Far from the stroke, nothing changes.
        assert_eq!(
            doc.layers[0].pixels.rgba(2 * 120 + 31),
            original.layers[0].pixels.rgba(2 * 120 + 31)
        );
        buffer.restore(&mut doc);
        assert!(doc.layers[0].pixels == original.layers[0].pixels);
    }

    #[test]
    fn a_twirl_turns_a_stripe_and_keeps_it_sharp() {
        let original = striped();
        let mut settings = settings(Blend::Liquify);
        settings.brush.warp = Warp::TwirlRight;
        settings.brush.size = 40.0;
        settings.brush.hardness = 0.0;
        let mut doc = original.clone();
        paint(&mut doc, &settings);
        let changed = (0..120 * 60)
            .filter(|&at| doc.layers[0].pixels.rgba(at) != original.layers[0].pixels.rgba(at))
            .count();
        assert!(changed > 300, "{changed}");
        // The cubic keeps most pixels solid or clear rather than smearing
        // every edge into half-covered ones.
        let half = (0..120 * 60)
            .filter(|&at| (40..216).contains(&doc.layers[0].pixels.rgba(at)[3]))
            .count();
        assert!(
            half * 3 < changed,
            "{half} half-covered of {changed} changed"
        );
    }

    #[test]
    fn clone_copies_the_source_and_leaves_pixels_without_one() {
        // A layer with a 10 x 10 red square at (5, 25); the stroke runs
        // along y = 30 from x 15 to 105, its source 50 px to the left.
        let mut doc = Document::new(120, 60);
        {
            let mut writer = doc.layers[0].pixels.writer();
            for y in 25..35 {
                for x in 5..15 {
                    writer
                        .rgba_mut(y * 120 + x)
                        .copy_from_slice(&[220, 20, 20, 255]);
                }
            }
        }
        let original = doc.clone();
        let mut settings = settings(Blend::Clone);
        settings.brush.opacity = 1.0;
        settings.brush.hardness = 1.0;
        settings.brush.clone_offset = [-50.0, 0.0];
        paint(&mut doc, &settings);
        let at = |doc: &Document, x: usize, y: usize| doc.layers[0].pixels.rgba(y * 120 + x);
        // The square shows up again 50 px to its right, solid in the middle.
        assert_eq!(at(&doc, 60, 30), [220, 20, 20, 255]);
        // Where the source is clear, the copy is clear too.
        assert_eq!(at(&doc, 90, 30)[3], 0);
        // Near the left edge the source is off the canvas: untouched.
        assert_eq!(at(&doc, 20, 30), at(&original, 20, 30));
        // Nothing is painted in the current color.
        assert!((0..120 * 60).all(|i| doc.layers[0].pixels.rgba(i)[2] < 30));
        // Live slices give the same result.
        let mut sliced = original.clone();
        let mut buffer = StrokeBuffer::default();
        let shared = std::sync::Arc::new(settings.clone());
        for dab in dabs(&settings) {
            let mut cursor = buffer.begin_dab(&sliced, dab, shared.clone()).unwrap();
            while !cursor.step(&mut buffer, &mut sliced, 1).unwrap().complete {}
        }
        assert!(sliced.layers[0].pixels == doc.layers[0].pixels);
    }

    #[test]
    fn heal_keeps_the_source_texture_in_the_color_where_it_paints() {
        // Left: a blue checker (the texture); right: flat red (the place
        // to repair). The stroke runs through the red, copying from 60 px
        // to its left.
        let mut doc = Document::new(120, 60);
        {
            let mut writer = doc.layers[0].pixels.writer();
            for y in 0..60 {
                for x in 0..120 {
                    let color = if x < 60 {
                        if (x / 2 + y / 2) % 2 == 0 {
                            [40, 40, 200, 255]
                        } else {
                            [80, 80, 240, 255]
                        }
                    } else {
                        [200, 60, 60, 255]
                    };
                    writer.rgba_mut(y * 120 + x).copy_from_slice(&color);
                }
            }
        }
        let original = doc.clone();
        let run = |blend: Blend| {
            let mut doc = original.clone();
            let mut settings = settings(blend);
            settings.brush.opacity = 1.0;
            settings.brush.hardness = 1.0;
            settings.brush.clone_offset = [-60.0, 0.0];
            // Along y = 30 from x 75 to 105, inside the red.
            let mut stroke = crate::stroke::Stroke::default();
            let mut buffer = StrokeBuffer::default();
            for i in 0..=6 {
                let sample = crate::stroke::Sample {
                    x: 75.0 + i as f32 * 5.0,
                    y: 30.0,
                    pressure: 1.0,
                    pressure_known: true,
                    ..Default::default()
                };
                let dabs = if i == 6 {
                    stroke.finish(sample, &settings.brush)
                } else {
                    stroke.sample(sample, &settings.brush)
                };
                for dab in dabs {
                    buffer.paint(&mut doc, dab, &settings);
                }
            }
            buffer.finish_tail(&mut doc, &settings);
            doc
        };
        let at = |doc: &Document, x: usize, y: usize| doc.layers[0].pixels.rgba(y * 120 + x);
        let cloned = run(Blend::Clone);
        let healed = run(Blend::Heal);
        // Clone brings the blue in; Heal stays red...
        let c = at(&cloned, 90, 30);
        assert!(c[2] > c[0] + 80, "{c:?}");
        let (a, b) = (at(&healed, 90, 30), at(&healed, 92, 30));
        for p in [a, b] {
            assert!(p[0] > p[2] + 80 && p[3] == 255, "{p:?}");
        }
        // ...but keeps the checker's light and dark squares.
        let light = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
        assert!(light(a).abs_diff(light(b)) > 60, "{a:?} {b:?}");
        // The texture's average lands on the red.
        let mean: u32 = (88..92)
            .map(|x| u32::from(at(&healed, x, 30)[0]))
            .sum::<u32>()
            / 4;
        assert!(mean.abs_diff(200) < 25, "{mean}");
    }

    #[test]
    fn heal_follows_a_gradient_where_it_paints() {
        // Left: a flat gray texture; right: light growing down the page,
        // 3 levels a pixel. A wide stroke across the right copies from 60 px
        // to its left.
        let mut doc = Document::new(120, 60);
        {
            let mut writer = doc.layers[0].pixels.writer();
            for y in 0..60 {
                for x in 0..120 {
                    let v = if x < 60 {
                        if (x / 2 + y / 2) % 2 == 0 { 110 } else { 130 }
                    } else {
                        (40 + 3 * y) as u8
                    };
                    writer
                        .rgba_mut(y * 120 + x)
                        .copy_from_slice(&[v, v, v, 255]);
                }
            }
        }
        let mut settings = settings(Blend::Heal);
        settings.brush.size = 28.0;
        settings.brush.opacity = 1.0;
        settings.brush.hardness = 1.0;
        settings.brush.taper_out = 0.0;
        settings.brush.clone_offset = [-60.0, 0.0];
        let mut stroke = crate::stroke::Stroke::default();
        let mut buffer = StrokeBuffer::default();
        for i in 0..=6 {
            let sample = crate::stroke::Sample {
                x: 75.0 + i as f32 * 5.0,
                y: 30.0,
                pressure: 1.0,
                pressure_known: true,
                ..Default::default()
            };
            let dabs = if i == 6 {
                stroke.finish(sample, &settings.brush)
            } else {
                stroke.sample(sample, &settings.brush)
            };
            for dab in dabs {
                buffer.paint(&mut doc, dab, &settings);
            }
        }
        buffer.finish_tail(&mut doc, &settings);
        // Above and below the stroke's middle the repair is as light as the
        // page there, give or take the texture's own ±10; one shift for
        // the whole dab would be 30 levels off ten pixels out.
        let light = |x: usize, y: usize| i32::from(doc.layers[0].pixels.rgba(y * 120 + x)[0]);
        for y in [21, 25, 30, 35, 39] {
            let mean = (86..94).map(|x| light(x, y)).sum::<i32>() / 8;
            let expected = 40 + 3 * y as i32;
            assert!(
                (mean - expected).abs() <= 8,
                "row {y}: {mean} vs {expected}"
            );
        }
    }

    #[test]
    fn blur_softens_edges_and_live_slices_match_whole_dabs() {
        for blend in [Blend::Blur, Blend::Smudge, Blend::Liquify] {
            let settings = settings(blend);
            let mut whole = striped();
            paint(&mut whole, &settings);
            // The live path paints each dab in resumable slices.
            let mut sliced = striped();
            let mut buffer = StrokeBuffer::default();
            let shared = std::sync::Arc::new(settings.clone());
            for dab in dabs(&settings) {
                let mut cursor = buffer.begin_dab(&sliced, dab, shared.clone()).unwrap();
                while !cursor.step(&mut buffer, &mut sliced, 1).unwrap().complete {}
            }
            assert!(
                sliced.layers[0].pixels == whole.layers[0].pixels,
                "{blend:?} slices differ"
            );
            if blend == Blend::Blur {
                // The stripe edge at x = 10 is now a ramp.
                let edge = whole.layers[0].pixels.rgba(30 * 120 + 10);
                assert!(edge[3] > 20 && edge[3] < 235, "{edge:?}");
            }
        }
    }

    #[test]
    fn lock_transparency_and_the_eraser_end() {
        let mut settings = settings(Blend::Smudge);
        let mut locked = striped();
        locked.layers[0].alpha_locked = true;
        paint(&mut locked, &settings);
        let original = striped();
        for i in 0..120 * 60 {
            assert_eq!(
                locked.layers[0].pixels.rgba(i)[3],
                original.layers[0].pixels.rgba(i)[3]
            );
        }
        // The eraser end erases as with any brush.
        settings.erase = true;
        let mut erased = striped();
        paint(&mut erased, &settings);
        // Opacity 0.9 is the stroke ceiling, so a tenth remains.
        assert!(erased.layers[0].pixels.rgba(30 * 120 + 24)[3] <= 26);
    }

    #[test]
    fn blur_averages_inside_the_copy_and_smudge_reads_behind() {
        // A 9 x 1 strip: one white pixel in the middle of black.
        let read = |x: usize, _y: usize| {
            if x == 4 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        };
        let mut scratch = Scratch::default();
        capture(
            &mut scratch,
            read,
            [9, 1],
            [4, 0, 4, 0],
            Blend::Blur,
            [0.0; 2],
            4.0,
        );
        let center = scratch.source(Blend::Blur, [0.0; 2], 4, 0);
        assert!(center[0] < 0.6 && center[0] > 0.1, "{center:?}");
        assert!((center[3] - 1.0).abs() < 1e-6, "edges do not darken alpha");
        let mut scratch = Scratch::default();
        capture(
            &mut scratch,
            read,
            [9, 1],
            [4, 0, 6, 0],
            Blend::Smudge,
            [2.0, 0.0],
            4.0,
        );
        // Pixel 6 reads from pixel 4, where the tip was before.
        assert_eq!(scratch.source(Blend::Smudge, [2.0, 0.0], 6, 0)[0], 1.0);
        let half = scratch.source(Blend::Smudge, [1.5, 0.0], 6, 0)[0];
        assert!((half - 0.5).abs() < 1e-6, "{half}");
    }
}
