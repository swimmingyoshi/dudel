//! Comic panel borders: a page divided into rows of panels, drawn on a layer
//! of their own above the artwork. The space around the panels can be covered
//! in the paper's color, so art that runs past a panel's border is hidden.

use crate::document::{Document, Layer, LayerId};
use crate::layer_mask::{LayerMask, Mask};
use std::sync::atomic::AtomicBool;

/// Most rows on a page, and most panels in a row.
pub const MAX_ROWS: usize = 8;
pub const MAX_COLUMNS: u8 = 8;
/// Largest margin, gutter or border, in pixels.
pub const MAX_SIZE: f64 = 2000.0;

pub const ANIMATION_BLOCKER: &str = "Comic panels are for pages, not animations";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Layout {
    /// How many panels each row holds, top to bottom.
    pub columns: Vec<u8>,
    /// Room between the page's edge and the panels.
    pub margin: f64,
    /// Room between panels: across a row, and between rows.
    pub gutter: [f64; 2],
    /// The border's width, inside each panel; 0 leaves it out.
    pub border: f64,
    pub color: [u8; 3],
    /// Paint margins and gutters this color, hiding art outside the panels.
    pub cover: Option<[u8; 3]>,
    /// Each row's share of the page's height; a missing entry is 1.
    pub heights: Vec<f64>,
    /// Each panel's share of its row's width, row by row; a missing entry
    /// is 1.
    pub widths: Vec<Vec<f64>>,
    /// How far each gap between rows leans, in degrees clockwise; a missing
    /// entry is 0, straight.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub row_slants: Vec<f64>,
    /// How far each gap between panels leans, row by row, likewise.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub panel_slants: Vec<Vec<f64>>,
    /// Give each panel a folder whose mask hides art outside the panel.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub folders: bool,
}

/// Most a gap can lean either way, in degrees.
pub const MAX_SLANT: f64 = 60.0;
/// A gap dragged this close to straight, in degrees, becomes straight.
pub const SNAP_SLANT: f64 = 1.0;
/// The least of its straight length a panel's side keeps when gaps lean.
const LEAST_SIDE: f64 = 0.2;

/// Smallest and largest share a row or panel can have.
pub const MIN_WEIGHT: f64 = 0.05;
pub const MAX_WEIGHT: f64 = 100.0;

/// A gap between panels that can be dragged to resize them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gutter {
    /// Between this row and the one below it.
    Rows(usize),
    /// Between panel `after` of row `row` and the panel to its right.
    Panels { row: usize, after: usize },
}

/// A straight line through `at`, running along the unit vector `along`.
#[derive(Clone, Copy, Debug)]
struct Line {
    at: [f64; 2],
    along: [f64; 2],
}

impl Line {
    /// Across the page at `y`, leaning `degrees` about `x`.
    fn across([x, y]: [f64; 2], degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self {
            at: [x, y],
            along: [cos, sin],
        }
    }

    /// Down the page at `x`, leaning `degrees` about `y`.
    fn down([x, y]: [f64; 2], degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self {
            at: [x, y],
            along: [-sin, cos],
        }
    }

    /// The line `by` pixels to the left of this one, facing along it.
    fn beside(self, by: f64) -> Self {
        let [x, y] = self.along;
        Self {
            at: [self.at[0] + y * by, self.at[1] - x * by],
            ..self
        }
    }

    /// Where two lines that aren't parallel meet.
    fn meet(self, other: Self) -> [f64; 2] {
        let cross = self.along[0] * other.along[1] - self.along[1] * other.along[0];
        let off = [other.at[0] - self.at[0], other.at[1] - self.at[1]];
        let t = (off[0] * other.along[1] - off[1] * other.along[0]) / cross;
        [
            self.at[0] + self.along[0] * t,
            self.at[1] + self.along[1] * t,
        ]
    }
}

/// A panel's corners, clockwise from the top left.
pub type Quad = [[f64; 2]; 4];

/// The most of 1 that `fits`, found by halving; 0 always does.
pub(crate) fn furthest(fits: impl Fn(f64) -> bool) -> f64 {
    if fits(1.0) {
        return 1.0;
    }
    let (mut good, mut bad) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = (good + bad) / 2.0;
        if fits(middle) {
            good = middle;
        } else {
            bad = middle;
        }
    }
    good
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            columns: vec![2, 1, 2],
            margin: 60.0,
            gutter: [24.0, 30.0],
            border: 5.0,
            color: [0; 3],
            cover: Some([255; 3]),
            heights: Vec::new(),
            widths: Vec::new(),
            row_slants: Vec::new(),
            panel_slants: Vec::new(),
            folders: false,
        }
    }
}

/// `count` shares, taking missing ones as 1.
fn shares(weights: Option<&Vec<f64>>, count: usize) -> Vec<f64> {
    (0..count)
        .map(|i| weights.and_then(|w| w.get(i)).copied().unwrap_or(1.0))
        .collect()
}

/// Lengths for `shares` of `room` pixels.
fn split(room: f64, shares: &[f64]) -> Vec<f64> {
    let total: f64 = shares.iter().sum();
    shares.iter().map(|s| room * s / total).collect()
}

impl Layout {
    /// Sizes fitting a page `canvas` pixels large: the defaults are for a
    /// page about 1000 pixels wide.
    pub fn for_canvas(canvas: [usize; 2]) -> Self {
        let scale = (canvas[0].min(canvas[1]) as f64 / 1000.0).max(0.05);
        let size = |v: f64| (v * scale).round().max(1.0);
        let base = Self::default();
        Self {
            margin: size(base.margin),
            gutter: base.gutter.map(size),
            border: size(base.border),
            ..base
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.columns.is_empty() || self.columns.len() > MAX_ROWS {
            return Err(format!("A page holds 1 to {MAX_ROWS} rows of panels"));
        }
        if self.columns.iter().any(|&c| c == 0 || c > MAX_COLUMNS) {
            return Err(format!("A row holds 1 to {MAX_COLUMNS} panels"));
        }
        let size = |v: f64| v.is_finite() && (0.0..=MAX_SIZE).contains(&v);
        if !(size(self.margin) && self.gutter.iter().all(|g| size(*g)) && size(self.border)) {
            return Err("Panel margins, gutters and borders must be 0 to 2000 pixels".into());
        }
        let share = |w: &f64| w.is_finite() && (MIN_WEIGHT..=MAX_WEIGHT).contains(w);
        if !(self.heights.iter().all(share) && self.widths.iter().flatten().all(share)) {
            return Err("Panel sizes are out of range".into());
        }
        let slant = |v: &f64| (-MAX_SLANT..=MAX_SLANT).contains(v);
        if !(self.row_slants.iter().all(slant) && self.panel_slants.iter().flatten().all(slant)) {
            return Err(format!("Gaps can lean up to {MAX_SLANT} degrees"));
        }
        Ok(())
    }

    /// Each row's share of the height, one per row.
    pub fn row_shares(&self) -> Vec<f64> {
        shares(Some(&self.heights), self.columns.len())
    }

    /// Each panel's share of row `row`'s width, one per panel.
    pub fn panel_shares(&self, row: usize) -> Vec<f64> {
        let count = self.columns.get(row).map_or(0, |&c| usize::from(c));
        shares(self.widths.get(row), count)
    }

    /// Whether every row and panel has the same share.
    pub fn even(&self) -> bool {
        let same = |v: &[f64]| v.iter().all(|w| (w - v[0]).abs() < 1e-9);
        same(&self.row_shares()) && (0..self.columns.len()).all(|row| same(&self.panel_shares(row)))
    }

    /// Give every row and panel the same share.
    pub fn make_even(&mut self) {
        self.heights.clear();
        self.widths.clear();
    }

    /// Set how many rows there are, keeping the sizes of those that stay.
    pub fn set_rows(&mut self, rows: usize) {
        self.columns.resize(rows, 2);
        self.heights.truncate(rows);
        self.widths.truncate(rows);
        self.row_slants.truncate(rows.saturating_sub(1));
        self.panel_slants.truncate(rows);
        self.tidy_slants();
    }

    /// Set how many panels row `row` holds; its panels share it evenly again.
    pub fn set_columns(&mut self, row: usize, count: u8) {
        if let Some(c) = self.columns.get_mut(row) {
            *c = count;
        }
        if let Some(w) = self.widths.get_mut(row) {
            w.clear();
        }
        if let Some(s) = self.panel_slants.get_mut(row) {
            s.clear();
        }
        self.tidy_slants();
    }

    /// Whether no gap leans.
    pub fn straight(&self) -> bool {
        let all = |v: &[f64]| v.iter().all(|s| *s == 0.0);
        all(&self.row_slants) && self.panel_slants.iter().all(|row| all(row))
    }

    /// Make every gap straight again, keeping the sizes.
    pub fn straighten(&mut self) {
        self.row_slants.clear();
        self.panel_slants.clear();
    }

    /// Forget slants that are all 0, so a straight layout is saved as one.
    fn tidy_slants(&mut self) {
        if self.straight() {
            self.straighten();
        }
    }

    /// How far `gutter` leans, in degrees clockwise.
    pub fn slant(&self, gutter: Gutter) -> f64 {
        match gutter {
            Gutter::Rows(row) => self.row_slants.get(row),
            Gutter::Panels { row, after } => {
                self.panel_slants.get(row).and_then(|row| row.get(after))
            }
        }
        .copied()
        .unwrap_or(0.0)
    }

    fn put_slant(&mut self, gutter: Gutter, degrees: f64) {
        let (list, at) = match gutter {
            Gutter::Rows(row) => (&mut self.row_slants, row),
            Gutter::Panels { row, after } => {
                if self.panel_slants.len() <= row {
                    self.panel_slants.resize(row + 1, Vec::new());
                }
                (&mut self.panel_slants[row], after)
            }
        };
        if list.len() <= at {
            list.resize(at + 1, 0.0);
        }
        list[at] = degrees.clamp(-MAX_SLANT, MAX_SLANT);
        self.tidy_slants();
    }

    /// Whether `gutter` lies between two panels or rows of this layout.
    fn has(&self, gutter: Gutter) -> bool {
        match gutter {
            Gutter::Rows(row) => row + 1 < self.columns.len(),
            Gutter::Panels { row, after } => {
                let count = self.columns.get(row).map_or(0, |&c| usize::from(c));
                after + 1 < count
            }
        }
    }

    /// Lean `gutter` about its middle, as far toward `degrees` as the panels
    /// beside it have room for.
    pub fn set_slant(&mut self, canvas: [usize; 2], gutter: Gutter, degrees: f64) {
        if !self.has(gutter) || !degrees.is_finite() {
            return;
        }
        let base = self.fitted(canvas);
        let from = base.slant(gutter);
        let to = degrees.clamp(-MAX_SLANT, MAX_SLANT);
        let turned = |t: f64| {
            let mut next = base.clone();
            next.put_slant(gutter, if t == 1.0 { to } else { from + (to - from) * t });
            next
        };
        *self = turned(furthest(|t| turned(t).slants_fit(canvas)));
    }

    /// Move one end of `gutter` by `delta` pixels, right or down, leaving
    /// its other end where it is: the first end is the left or top one. It
    /// stops where the panels beside it run out of room, and close to
    /// straight it becomes straight.
    pub fn drag_end(&mut self, canvas: [usize; 2], gutter: Gutter, second: bool, delta: f64) {
        let base = self.fitted(canvas);
        let line = base.gap_lines(canvas).into_iter().find(|g| g.0 == gutter);
        let Some((_, ends)) = line.filter(|_| delta.is_finite()) else {
            return;
        };
        // Along the gap, and the way it is dragged.
        let (run, aside) = match gutter {
            Gutter::Rows(_) => (0, 1),
            Gutter::Panels { .. } => (1, 0),
        };
        let long = ends[1][run] - ends[0][run];
        if long < 1.0 {
            return;
        }
        let pivot = base.pivot(canvas, gutter)[run];
        let share = (pivot - ends[0][run]) / long;
        let share = if second { share } else { 1.0 - share };
        let turned = |t: f64| {
            let mut next = base.clone();
            next.shift(canvas, gutter, delta * t * share);
            let rise =
                ends[1][aside] - ends[0][aside] + delta * t * if second { 1.0 } else { -1.0 };
            let lean = (rise / long).atan().to_degrees();
            // Clockwise takes a gap's bottom end to the left.
            let lean = if run == 0 { lean } else { -lean };
            next.put_slant(gutter, if lean.abs() < SNAP_SLANT { 0.0 } else { lean });
            next
        };
        *self = turned(furthest(|t| turned(t).slants_fit(canvas)));
    }

    /// This layout with its slants eased, all alike, until no gaps cross:
    /// margins and counts may have changed since they were set.
    fn fitted(&self, canvas: [usize; 2]) -> Self {
        let eased = |t: f64| {
            let mut next = self.clone();
            let slants = next.row_slants.iter_mut();
            slants
                .chain(next.panel_slants.iter_mut().flatten())
                .for_each(|s| *s *= t);
            next
        };
        if self.straight() || self.slants_fit(canvas) {
            return self.clone();
        }
        let mut next = eased(furthest(|t| eased(t).slants_fit(canvas)));
        next.tidy_slants();
        next
    }

    /// Whether every panel keeps some of each side, so gaps don't cross.
    fn slants_fit(&self, canvas: [usize; 2]) -> bool {
        if self.straight() {
            return true;
        }
        let rows = self.row_spans(canvas);
        (0..rows.len()).all(|row| {
            let tall = rows[row].1;
            let panels = self.panel_spans(canvas, row);
            let quads = self.row_quads(canvas, row);
            tall >= 1.0
                && panels.iter().zip(quads).all(|(&(_, wide), [a, b, c, d])| {
                    wide >= 1.0
                        && (b[0] - a[0]).min(c[0] - d[0]) >= wide * LEAST_SIDE
                        && (d[1] - a[1]).min(c[1] - b[1]) >= tall * LEAST_SIDE
                })
        })
    }

    /// The point a gap leans about: its middle while everything is straight.
    fn pivot(&self, canvas: [usize; 2], gutter: Gutter) -> [f64; 2] {
        let rows = self.row_spans(canvas);
        match gutter {
            Gutter::Rows(row) => {
                let (top, tall) = rows[row];
                [canvas[0] as f64 / 2.0, top + tall + self.gutter[1] / 2.0]
            }
            Gutter::Panels { row, after } => {
                let (top, tall) = rows[row];
                let (left, wide) = self.panel_spans(canvas, row)[after];
                [left + wide + self.gutter[0] / 2.0, top + tall / 2.0]
            }
        }
    }

    /// The two edges of a gap, first the one ending the panels before it.
    /// Straight ones lie on whole pixels, as in `panels`.
    fn gap_edges(&self, canvas: [usize; 2], gutter: Gutter) -> [Line; 2] {
        let at = self.pivot(canvas, gutter);
        let slant = self.slant(gutter);
        let (middle, half) = match gutter {
            Gutter::Rows(_) => (Line::across(at, slant), -self.gutter[1] / 2.0),
            Gutter::Panels { .. } => (Line::down(at, slant), self.gutter[0] / 2.0),
        };
        [-half, half].map(|by| {
            let mut line = middle.beside(by);
            if slant == 0.0 {
                line.at = line.at.map(f64::round);
            }
            line
        })
    }

    /// The lines above and below row `row`.
    fn row_edges(&self, canvas: [usize; 2], row: usize) -> [Line; 2] {
        let [_, height] = canvas.map(|v| v as f64);
        let margin = |y: f64| Line::across([0.0, y.round()], 0.0);
        [
            match row.checked_sub(1) {
                Some(above) => self.gap_edges(canvas, Gutter::Rows(above))[1],
                None => margin(self.margin),
            },
            if row + 1 < self.columns.len() {
                self.gap_edges(canvas, Gutter::Rows(row))[0]
            } else {
                margin(height - self.margin)
            },
        ]
    }

    /// The corners of row `row`'s panels.
    fn row_quads(&self, canvas: [usize; 2], row: usize) -> Vec<Quad> {
        let width = canvas[0] as f64;
        let [top, bottom] = self.row_edges(canvas, row);
        let margin = |x: f64| Line::down([x.round(), 0.0], 0.0);
        let count = self.columns.get(row).map_or(0, |&c| usize::from(c));
        let mut left = margin(self.margin);
        (0..count)
            .map(|after| {
                let (right, next) = if after + 1 < count {
                    let [end, start] = self.gap_edges(canvas, Gutter::Panels { row, after });
                    (end, start)
                } else {
                    (margin(width - self.margin), left)
                };
                let quad = [
                    top.meet(left),
                    top.meet(right),
                    bottom.meet(right),
                    bottom.meet(left),
                ];
                left = next;
                quad
            })
            .collect()
    }

    /// Each panel's corners, clockwise from the top left, in reading order;
    /// panels too small to show are left out.
    pub fn quads(&self, canvas: [usize; 2]) -> Vec<Quad> {
        let layout = self.fitted(canvas);
        if layout.straight() {
            return layout
                .panels(canvas)
                .into_iter()
                .map(|p| {
                    let [l, t, r, b] = p.map(|v| v as f64);
                    [[l, t], [r, t], [r, b], [l, b]]
                })
                .collect();
        }
        (0..layout.columns.len())
            .flat_map(|row| layout.row_quads(canvas, row))
            .collect()
    }

    /// The middle line of each gap that can be dragged, from its left or
    /// top end to the other.
    pub fn gap_lines(&self, canvas: [usize; 2]) -> Vec<(Gutter, [[f64; 2]; 2])> {
        let layout = self.fitted(canvas);
        let width = canvas[0] as f64;
        layout
            .gutters(canvas)
            .into_iter()
            .map(|(gutter, _)| {
                let at = layout.pivot(canvas, gutter);
                let slant = layout.slant(gutter);
                let ends = match gutter {
                    Gutter::Rows(_) => {
                        let line = Line::across(at, slant);
                        [layout.margin, width - layout.margin]
                            .map(|x| line.meet(Line::down([x, 0.0], 0.0)))
                    }
                    Gutter::Panels { row, .. } => {
                        let line = Line::down(at, slant);
                        layout.row_edges(canvas, row).map(|edge| line.meet(edge))
                    }
                };
                (gutter, ends)
            })
            .collect()
    }

    /// Room for panels inside the margin, `[width, height]`, and the height
    /// left for rows once the gutters between them are taken.
    fn room(&self, canvas: [usize; 2]) -> ([f64; 2], f64) {
        let [width, height] = canvas.map(|v| v as f64);
        let rows = self.columns.len() as f64;
        let inner = [width - 2.0 * self.margin, height - 2.0 * self.margin];
        (inner, inner[1] - self.gutter[1] * (rows - 1.0))
    }

    /// Each row's top and height, in pixels, before rounding.
    fn row_spans(&self, canvas: [usize; 2]) -> Vec<(f64, f64)> {
        let (_, tall) = self.room(canvas);
        let mut top = self.margin;
        split(tall, &self.row_shares())
            .into_iter()
            .map(|h| {
                let span = (top, h);
                top += h + self.gutter[1];
                span
            })
            .collect()
    }

    /// Each panel's left and width in row `row`, in pixels, before rounding.
    fn panel_spans(&self, canvas: [usize; 2], row: usize) -> Vec<(f64, f64)> {
        let (inner, _) = self.room(canvas);
        let shares = self.panel_shares(row);
        let wide = inner[0] - self.gutter[0] * (shares.len() as f64 - 1.0);
        let mut left = self.margin;
        split(wide, &shares)
            .into_iter()
            .map(|w| {
                let span = (left, w);
                left += w + self.gutter[0];
                span
            })
            .collect()
    }

    /// The gaps that can be dragged, each with the `[left, top, right,
    /// bottom]` area it covers on the page while straight, in pixels.
    pub fn gutters(&self, canvas: [usize; 2]) -> Vec<(Gutter, [f64; 4])> {
        let (inner, _) = self.room(canvas);
        let rows = self.row_spans(canvas);
        let mut out = Vec::new();
        for (row, &(top, tall)) in rows.iter().enumerate() {
            let panels = self.panel_spans(canvas, row);
            for (after, pair) in panels.windows(2).enumerate() {
                let rect = [pair[0].0 + pair[0].1, top, pair[1].0, top + tall];
                out.push((Gutter::Panels { row, after }, rect));
            }
            if let Some(&(below, _)) = rows.get(row + 1) {
                let rect = [self.margin, top + tall, self.margin + inner[0], below];
                out.push((Gutter::Rows(row), rect));
            }
        }
        out
    }

    /// Move `gutter` by `delta` pixels, right or down, growing the panels
    /// on one side of it and shrinking those on the other. Neither shrinks
    /// below a tenth of an even share, and slanted gaps don't cross.
    pub fn drag(&mut self, canvas: [usize; 2], gutter: Gutter, delta: f64) {
        if self.straight() {
            self.shift(canvas, gutter, delta);
            return;
        }
        if !delta.is_finite() {
            return;
        }
        let base = self.fitted(canvas);
        let moved = |t: f64| {
            let mut next = base.clone();
            next.shift(canvas, gutter, delta * t);
            next
        };
        *self = moved(furthest(|t| moved(t).slants_fit(canvas)));
    }

    fn shift(&mut self, canvas: [usize; 2], gutter: Gutter, delta: f64) {
        let (inner, tall) = self.room(canvas);
        let (mut shares, room, at) = match gutter {
            Gutter::Rows(row) => (self.row_shares(), tall, row),
            Gutter::Panels { row, after } => {
                let shares = self.panel_shares(row);
                let wide = inner[0] - self.gutter[0] * (shares.len() as f64 - 1.0);
                (shares, wide, after)
            }
        };
        if at + 1 >= shares.len() || room <= 0.0 || !delta.is_finite() {
            return;
        }
        let total: f64 = shares.iter().sum();
        let pair = shares[at] + shares[at + 1];
        // Each side keeps at least a tenth of an even share.
        let least = (total / shares.len() as f64 * 0.1).max(MIN_WEIGHT);
        if pair < 2.0 * least {
            return;
        }
        let moved = delta * total / room;
        let first = (shares[at] + moved).clamp(least, pair - least);
        shares[at] = first;
        shares[at + 1] = pair - first;
        // Keep the shares in range by scaling them all alike.
        let biggest = shares.iter().copied().fold(0.0, f64::max);
        if biggest > MAX_WEIGHT {
            shares.iter_mut().for_each(|s| *s *= MAX_WEIGHT / biggest);
        }
        shares
            .iter_mut()
            .for_each(|s| *s = s.clamp(MIN_WEIGHT, MAX_WEIGHT));
        match gutter {
            Gutter::Rows(_) => self.heights = shares,
            Gutter::Panels { row, .. } => {
                if self.widths.len() <= row {
                    self.widths.resize(row + 1, Vec::new());
                }
                self.widths[row] = shares;
            }
        }
    }

    /// Each panel as whole-pixel `[left, top, right, bottom]`, right and
    /// bottom exclusive, in reading order, with every gap straight. Rows share the height and panels
    /// their row's width by their shares; panels too small to show are left
    /// out.
    pub fn panels(&self, canvas: [usize; 2]) -> Vec<[usize; 4]> {
        let mut out = Vec::new();
        for (row, (top, tall)) in self.row_spans(canvas).into_iter().enumerate() {
            if tall < 1.0 {
                continue;
            }
            for (left, wide) in self.panel_spans(canvas, row) {
                if wide < 1.0 {
                    continue;
                }
                let edge = |v: f64, size: usize| v.round().clamp(0.0, size as f64) as usize;
                let rect = [
                    edge(left, canvas[0]),
                    edge(top, canvas[1]),
                    edge(left + wide, canvas[0]),
                    edge(top + tall, canvas[1]),
                ];
                if rect[0] < rect[2] && rect[1] < rect[3] {
                    out.push(rect);
                }
            }
        }
        out
    }

    /// The borders, and the cover around the panels, as straight RGBA.
    pub fn render(
        &self,
        canvas: [usize; 2],
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>, String> {
        self.validate()?;
        let layout = self.fitted(canvas);
        if !layout.straight() {
            return layout.render_slanted(canvas, cancel);
        }
        let [width, height] = canvas;
        let panels = self.panels(canvas);
        let border = self.border.round() as usize;
        let mut rgba = vec![0u8; width * height * 4];
        let put = |row: &mut [u8], x: usize, rgb: [u8; 3]| {
            row[x * 4..x * 4 + 3].copy_from_slice(&rgb);
            row[x * 4 + 3] = 255;
        };
        for (y, row) in rgba.chunks_exact_mut(width * 4).enumerate() {
            if y & 255 == 0 {
                crate::fill::check_cancel(cancel)?;
            }
            // Where the panels cross this row, left to right.
            let mut spans: Vec<&[usize; 4]> = panels
                .iter()
                .filter(|p| (p[1]..p[3]).contains(&y))
                .collect();
            spans.sort_by_key(|p| p[0]);
            let mut x = 0;
            for p in spans {
                if let Some(cover) = self.cover {
                    for x in x..p[0].max(x) {
                        put(row, x, cover);
                    }
                }
                let edge_row = y < p[1] + border || y + border >= p[3];
                for x in p[0]..p[2] {
                    let edge = edge_row || x < p[0] + border || x + border >= p[2];
                    if edge && border > 0 {
                        put(row, x, self.color);
                    }
                }
                x = x.max(p[2]);
            }
            if let Some(cover) = self.cover {
                for x in x..width {
                    put(row, x, cover);
                }
            }
        }
        Ok(rgba)
    }

    /// `render` with slanted gaps: the same border width and gutters,
    /// measured square to each edge, with smooth edges.
    fn render_slanted(
        &self,
        canvas: [usize; 2],
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>, String> {
        let panels: Vec<Edges> = self.quads(canvas).iter().map(|q| edges(q)).collect();
        let look = Look {
            border: self.border,
            color: self.color,
            cover: self.cover,
        };
        draw(&panels, look, [0, 0, canvas[0], canvas[1]], cancel)
    }
}

/// How panels' borders and the page around them are painted.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub border: f64,
    pub color: [u8; 3],
    pub cover: Option<[u8; 3]>,
}

/// The borders and cover in `[left, top, right, bottom]` of the page, as
/// straight RGBA.
pub(crate) fn draw(
    panels: &[Edges],
    look: Look,
    [left, top, right, bottom]: [usize; 4],
    cancel: Option<&AtomicBool>,
) -> Result<Vec<u8>, String> {
    let width = right - left;
    let border = look.border.round();
    let mut rgba = vec![0u8; width * (bottom - top) * 4];
    // How much of each pixel panels and their borders take.
    let mut inside = vec![0.0f64; width];
    let mut edge = vec![0.0f64; width];
    for (y, row) in (top..bottom).zip(rgba.chunks_exact_mut(width * 4)) {
        if y & 255 == 0 {
            crate::fill::check_cancel(cancel)?;
        }
        inside.fill(0.0);
        edge.fill(0.0);
        let at = y as f64 + 0.5;
        for panel in panels {
            let open = span(panel, right, at, -border - 0.5);
            let reach = span(panel, right, at, 0.5);
            for x in reach.start.max(left)..reach.end {
                if open.contains(&x) {
                    inside[x - left] = 1.0;
                    continue;
                }
                let out = outside(panel, x as f64 + 0.5, at);
                let whole = (0.5 - out).clamp(0.0, 1.0);
                inside[x - left] += whole;
                edge[x - left] += whole - (0.5 - out - border).clamp(0.0, 1.0);
            }
        }
        for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
            let line = edge[x].min(1.0);
            let cover = look.cover.map_or(0.0, |_| (1.0 - inside[x]).max(0.0));
            let alpha = (line + cover).min(1.0);
            if alpha <= 0.0 {
                continue;
            }
            let paper = look.cover.unwrap_or(look.color);
            for i in 0..3 {
                let mixed = f64::from(look.color[i]) * line + f64::from(paper[i]) * cover;
                pixel[i] = (mixed / (line + cover)).round() as u8;
            }
            pixel[3] = (alpha * 255.0).round() as u8;
        }
    }
    Ok(rgba)
}

/// A panel's edges as `[a, b, c]`: `a x + b y + c` is how far a point lies
/// outside that edge.
pub(crate) type Edges = Vec<[f64; 3]>;

pub(crate) fn edges(corners: &[[f64; 2]]) -> Edges {
    let next = corners.iter().cycle().skip(1);
    corners
        .iter()
        .zip(next)
        .map(|(p, q)| {
            let run = [q[0] - p[0], q[1] - p[1]];
            let long = run[0].hypot(run[1]).max(1e-9);
            let out = [run[1] / long, -run[0] / long];
            [out[0], out[1], -(out[0] * p[0] + out[1] * p[1])]
        })
        .collect()
}

/// How far a point lies outside a panel; negative inside it.
pub(crate) fn outside(panel: &[[f64; 3]], x: f64, y: f64) -> f64 {
    panel
        .iter()
        .map(|[a, b, c]| a * x + b * y + c)
        .fold(f64::MIN, f64::max)
}

/// The pixels of row `y` whose middles lie less than `reach` outside every
/// edge of a panel.
pub(crate) fn span(panel: &[[f64; 3]], width: usize, y: f64, reach: f64) -> std::ops::Range<usize> {
    let (mut from, mut to) = (0.0, width as f64);
    for [a, b, c] in panel {
        let room = reach - (b * y + c);
        if a.abs() < 1e-9 {
            if room <= 0.0 {
                return 0..0;
            }
        } else if *a > 0.0 {
            to = f64::min(to, room / a);
        } else {
            from = f64::max(from, room / a);
        }
    }
    let first = (from - 0.5).ceil().clamp(0.0, width as f64) as usize;
    let last = (to - 0.5).ceil().clamp(0.0, width as f64) as usize;
    first..last.max(first)
}

/// Coverage of one panel, `inset` pixels in from its edges.
pub(crate) fn panel_mask(
    quad: &[[f64; 2]],
    [width, height]: [usize; 2],
    inset: f64,
    cancel: Option<&AtomicBool>,
) -> Result<Mask, String> {
    /// Rows written at once.
    const STRIP: usize = 128;
    let mut mask = Mask::new(width, height, 0)?;
    let panel = edges(quad);
    let ends = |axis: usize, size: usize| {
        let of = |pick: fn(f64, f64) -> f64, start: f64| {
            let v = quad.iter().map(|p| p[axis]).fold(start, pick);
            v.clamp(0.0, size as f64)
        };
        let (low, high) = (of(f64::min, f64::MAX), of(f64::max, f64::MIN));
        // One more pixel each way holds the smooth edge.
        let low = (low.floor() as usize).saturating_sub(1);
        low..(high.ceil() as usize + 1).min(size)
    };
    let (across, down) = (ends(0, width), ends(1, height));
    let mut top = down.start;
    while top < down.end {
        crate::fill::check_cancel(cancel)?;
        let bottom = (top / STRIP * STRIP + STRIP).min(down.end);
        let mut values = vec![0u8; across.len() * (bottom - top)];
        for (y, row) in (top..bottom).zip(values.chunks_exact_mut(across.len())) {
            let at = y as f64 + 0.5;
            let full = span(&panel, width, at, -inset - 0.5);
            for x in span(&panel, width, at, 0.5 - inset) {
                let covered = if full.contains(&x) {
                    1.0
                } else {
                    (0.5 - inset - outside(&panel, x as f64 + 0.5, at)).clamp(0.0, 1.0)
                };
                row[x - across.start] = (covered * 255.0).round() as u8;
            }
        }
        mask.writer()
            .write_region([across.start, top, across.end, bottom], &values);
        top = bottom;
    }
    Ok(mask)
}

/// How far inside a panel its folder's mask ends: under the middle of the
/// border.
pub(crate) fn mask_inset(border: f64) -> f64 {
    (border.round() / 2.0).floor()
}

/// A folder for each panel, first panel on top, each holding an empty layer
/// to draw on. Its mask ends under the middle of the border.
fn panel_folders(
    layout: &Layout,
    canvas: [usize; 2],
    cancel: Option<&AtomicBool>,
) -> Result<Vec<Layer>, String> {
    let middle = mask_inset(layout.border);
    let mut out = Vec::new();
    for (n, quad) in layout.quads(canvas).iter().enumerate().rev() {
        let mut coverage = panel_mask(quad, canvas, middle, cancel)?;
        if coverage.painted_bounds().is_none() {
            // Nothing but border: leave what room there is.
            coverage = panel_mask(quad, canvas, 0.0, cancel)?;
        }
        let mut art = Layer::raster(format!("Panel {} art", n + 1), canvas[0], canvas[1]);
        art.depth = 1;
        let mut folder = Layer::new_folder(format!("Panel {}", n + 1));
        // Only the first is open, or a full page would fill the layer list.
        folder.collapsed = n > 0;
        folder.mask = Some(LayerMask {
            id: LayerId::new(),
            enabled: true,
            // Moving a folder's art must not move its panel.
            linked: false,
            coverage,
        });
        out.extend([art, folder]);
    }
    Ok(out)
}

/// Whether a folder frames its art like a panel's: its mask stays put when the
/// art moves.
pub fn is_panel_folder(layer: &Layer) -> bool {
    layer.folder
        && layer
            .mask
            .as_ref()
            .is_some_and(|mask| mask.enabled && !mask.linked)
}

/// The topmost visible panel folder that shows its art at a canvas point.
pub fn folder_at(doc: &Document, [x, y]: [usize; 2]) -> Option<usize> {
    if x >= doc.width || y >= doc.height {
        return None;
    }
    (0..doc.layers.len()).rev().find(|&i| {
        let layer = &doc.layers[i];
        is_panel_folder(layer)
            && doc.shown(i)
            && layer
                .mask
                .as_ref()
                .is_some_and(|mask| mask.coverage.at(x, y) >= 128)
    })
}

/// The layer to draw on in the folder at index `folder`: `last` if it is
/// still in there, or else the topmost one that takes brush strokes, any
/// layer, or the empty folder itself.
pub fn art_in(doc: &Document, folder: usize, last: Option<LayerId>) -> usize {
    let inside = || {
        doc.block(folder)
            .rev()
            .filter(|&i| i != folder && !doc.layers[i].folder)
    };
    inside()
        .find(|&i| Some(doc.layers[i].id) == last)
        .or_else(|| {
            inside().find(|&i| {
                let layer = &doc.layers[i];
                layer.text.is_none() && layer.model.is_none() && doc.raster_blocker_for(i).is_none()
            })
        })
        .or_else(|| inside().next())
        .unwrap_or(folder)
}

/// Add a "Panels" layer with identity `id` at the top of the document, and
/// the panels' folders under it when the layout asks for them. Selects the
/// first panel's layer then, or else the borders.
pub fn add(
    doc: &mut Document,
    layout: &Layout,
    id: LayerId,
    cancel: Option<&AtomicBool>,
) -> Result<usize, String> {
    if doc.layers.iter().any(|layer| layer.id == id) {
        return Err("Layer identity is already present".into());
    }
    if doc.animation.is_some() {
        return Err(ANIMATION_BLOCKER.into());
    }
    if !doc.has_room(1, 1) {
        return Err("Document layer capacity reached".into());
    }
    let canvas = [doc.width, doc.height];
    let count = layout.quads(canvas).len();
    if count == 0 {
        return Err("The margins and gutters leave no room for panels".into());
    }
    let folders = if layout.folders { count } else { 0 };
    if !doc.has_room(1 + folders, 1 + 2 * folders) {
        return Err("The document has no room for that many layers".into());
    }
    let rgba = layout.render(canvas, cancel)?;
    if layout.folders {
        doc.layers.extend(panel_folders(layout, canvas, cancel)?);
        // Documents with masks are version 2.
        doc.version = 2;
    }
    let taken = doc
        .layers
        .iter()
        .filter(|l| l.name.starts_with("Panels"))
        .count();
    let mut layer = Layer::raster(
        if taken == 0 {
            "Panels".into()
        } else {
            format!("Panels {}", taken + 1)
        },
        doc.width,
        doc.height,
    );
    layer.id = id;
    layer.pixels = rgba.into();
    layer.panels = Some(Box::new(crate::panel_page::Page::new(layout, canvas)));
    doc.layers.push(layer);
    // From the top: the borders, the first panel's folder, its art.
    doc.active = doc.layers.len() - if layout.folders { 3 } else { 1 };
    doc.validate_structure()?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (y * width + x) * 4;
        rgba[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn rows_split_the_page_and_keep_their_gutters() {
        let layout = Layout {
            columns: vec![2, 1],
            margin: 10.0,
            gutter: [6.0, 8.0],
            border: 2.0,
            ..Layout::default()
        };
        let panels = layout.panels([200, 100]);
        // Two rows 36 tall with 8 between; the first split in two with 6
        // between, the second one panel wide.
        assert_eq!(
            panels,
            vec![[10, 10, 97, 46], [103, 10, 190, 46], [10, 54, 190, 90]]
        );
        let rgba = layout.render([200, 100], None).unwrap();
        // The margin and gutters are covered in white, the borders black,
        // and inside a panel the art shows through.
        assert_eq!(alpha(&rgba, 200, 3, 3), [255, 255, 255, 255]);
        assert_eq!(alpha(&rgba, 200, 100, 30), [255, 255, 255, 255]);
        assert_eq!(alpha(&rgba, 200, 50, 50), [255, 255, 255, 255]);
        assert_eq!(alpha(&rgba, 200, 10, 30), [0, 0, 0, 255]);
        assert_eq!(alpha(&rgba, 200, 96, 30), [0, 0, 0, 255]);
        assert_eq!(alpha(&rgba, 200, 50, 45), [0, 0, 0, 255]);
        assert_eq!(alpha(&rgba, 200, 50, 30)[3], 0);
        assert_eq!(alpha(&rgba, 200, 100, 70)[3], 0);
        // Without the cover only the borders are drawn.
        let open = Layout {
            cover: None,
            ..layout.clone()
        };
        let rgba = open.render([200, 100], None).unwrap();
        assert_eq!(alpha(&rgba, 200, 3, 3)[3], 0);
        assert_eq!(alpha(&rgba, 200, 10, 30), [0, 0, 0, 255]);
    }

    #[test]
    fn a_page_gets_a_panels_layer_on_top_and_bad_layouts_are_refused() {
        let mut doc = Document::new(300, 200);
        let id = LayerId::new();
        let layout = Layout::for_canvas([300, 200]);
        assert_eq!(add(&mut doc, &layout, id, None), Ok(5));
        let top = doc.layers.last().unwrap();
        assert_eq!((top.id, top.name.as_str()), (id, "Panels"));
        assert_eq!(doc.active, doc.layers.len() - 1);
        assert_eq!(top.pixels.rgba(0), [255, 255, 255, 255]);
        let second = add(&mut doc, &layout, LayerId::new(), None);
        assert_eq!(second, Ok(5));
        assert_eq!(doc.layers.last().unwrap().name, "Panels 2");
        // Margins that leave no room, empty rows and absurd sizes.
        let crowded = Layout {
            margin: 150.0,
            ..layout.clone()
        };
        assert!(add(&mut doc, &crowded, LayerId::new(), None).is_err());
        for bad in [
            Layout {
                columns: vec![],
                ..layout.clone()
            },
            Layout {
                columns: vec![2, 0],
                ..layout.clone()
            },
            Layout {
                columns: vec![1; MAX_ROWS + 1],
                ..layout.clone()
            },
            Layout {
                border: f64::NAN,
                ..layout.clone()
            },
            Layout {
                gutter: [1e9, 0.0],
                ..layout.clone()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
            assert!(bad.render([300, 200], None).is_err());
        }
        // Animations have no pages.
        let mut animated = Document::new(64, 64);
        animated.animation = Some(Default::default());
        assert_eq!(
            add(&mut animated, &layout, LayerId::new(), None),
            Err(ANIMATION_BLOCKER.into())
        );
    }

    #[test]
    fn panel_folders_keep_art_inside_their_panels() {
        for lean in [false, true] {
            let canvas = [200, 160];
            let mut layout = Layout {
                columns: vec![2, 1],
                margin: 10.0,
                gutter: [12.0, 12.0],
                border: 4.0,
                cover: None,
                ..Layout::default()
            };
            if lean {
                layout.set_slant(canvas, Gutter::Rows(0), 6.0);
                layout.set_slant(canvas, Gutter::Panels { row: 0, after: 0 }, 12.0);
            }
            assert!(!serde_json::to_string(&layout).unwrap().contains("folders"));
            let mut plain = Document::new(200, 160);
            add(&mut plain, &layout, LayerId::new(), None).unwrap();
            layout.folders = true;
            let id = LayerId::new();
            let mut doc = Document::new(200, 160);
            assert_eq!(add(&mut doc, &layout, id, None), Ok(3));
            doc.validate().unwrap();
            let shown: Vec<_> = doc.layers[1..]
                .iter()
                .map(|l| (l.name.as_str(), l.depth, l.collapsed))
                .collect();
            assert_eq!(
                shown,
                [
                    ("Panel 3 art", 1, false),
                    ("Panel 3", 0, true),
                    ("Panel 2 art", 1, false),
                    ("Panel 2", 0, true),
                    ("Panel 1 art", 1, false),
                    ("Panel 1", 0, false),
                    ("Panels", 0, false),
                ]
            );
            assert_eq!(doc.layers[doc.active].name, "Panel 1 art");
            assert_eq!(doc.layers.last().unwrap().id, id);
            // Empty, the page looks the same as without folders.
            assert_eq!(doc.composite(), plain.composite());
            // Each panel's art covers the whole page, and shows only in it.
            let paints = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
            for (n, paint) in paints.iter().enumerate() {
                let art = doc.layers.len() - 3 - 2 * n;
                doc.layers[art].pixels = paint.repeat(200 * 160).into();
            }
            let (drawn, before) = (doc.composite(), plain.composite());
            let quads = layout.quads(canvas);
            for y in 0..160 {
                for x in 0..200 {
                    let i = (y * 200 + x) * 4;
                    let pixel = &drawn[i..i + 4];
                    let far = |n: usize| outside(&edges(&quads[n]), x as f64 + 0.5, y as f64 + 0.5);
                    let nearest = (0..3).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap();
                    if far(nearest) < -4.5 {
                        assert_eq!(pixel, paints[nearest], "{lean} {x} {y}");
                    } else if far(nearest) > -1.5 {
                        // The border's outer half and the gaps have none.
                        assert_eq!(pixel, &before[i..i + 4], "{lean} {x} {y}");
                    }
                }
            }
        }
        // Folders count toward the document's limits.
        let mut full = Document::new(8, 8);
        while full.has_room(4, 4) {
            full.add_layer();
        }
        let layout = Layout {
            columns: vec![4],
            margin: 0.0,
            gutter: [0.0; 2],
            border: 0.0,
            folders: true,
            ..Layout::default()
        };
        let layers = full.layers.len();
        assert!(add(&mut full, &layout, LayerId::new(), None).is_err());
        assert_eq!(full.layers.len(), layers);
    }

    #[test]
    fn rows_and_panels_take_their_shares_and_gutters_drag_them() {
        let mut layout = Layout {
            columns: vec![2, 1],
            margin: 10.0,
            gutter: [6.0, 8.0],
            border: 2.0,
            ..Layout::default()
        };
        assert!(layout.even());
        let canvas = [200, 100];
        // Row heights 72 between them: 1 to 2 gives 24 and 48. Panel widths
        // 174: 1 to 2 gives 58 and 116.
        layout.heights = vec![1.0, 2.0];
        layout.widths = vec![vec![1.0, 2.0]];
        assert!(!layout.even());
        assert_eq!(
            layout.panels(canvas),
            vec![[10, 10, 68, 34], [74, 10, 190, 34], [10, 42, 190, 90]]
        );
        // The gaps lie between the panels.
        let gutters = layout.gutters(canvas);
        assert_eq!(gutters.len(), 2);
        assert_eq!(gutters[0].0, Gutter::Panels { row: 0, after: 0 });
        assert_eq!(gutters[0].1, [68.0, 10.0, 74.0, 34.0]);
        assert_eq!(gutters[1].0, Gutter::Rows(0));
        assert_eq!(gutters[1].1, [10.0, 34.0, 190.0, 42.0]);
        // Dragging the gap between the panels 29 px right evens them.
        layout.drag(canvas, Gutter::Panels { row: 0, after: 0 }, 29.0);
        let p = layout.panels(canvas);
        assert_eq!((p[0][2] - p[0][0], p[1][2] - p[1][0]), (87, 87));
        // Dragging the gap between rows 12 px down evens them too.
        layout.drag(canvas, Gutter::Rows(0), 12.0);
        let p = layout.panels(canvas);
        assert_eq!((p[0][3] - p[0][1], p[2][3] - p[2][1]), (36, 36));
        assert_eq!(
            p,
            Layout {
                heights: vec![],
                widths: vec![],
                ..layout.clone()
            }
            .panels(canvas)
        );
        // A drag far past the end leaves the shrunk side a tenth of an even
        // share, and the result still validates.
        layout.drag(canvas, Gutter::Rows(0), 1e6);
        let p = layout.panels(canvas);
        assert!(p[2][3] - p[2][1] >= 3, "{p:?}");
        assert!(layout.validate().is_ok());
        layout.drag(canvas, Gutter::Rows(0), f64::NAN);
        layout.drag(canvas, Gutter::Rows(5), 10.0);
        assert!(layout.validate().is_ok());
        // Changing a row's panel count evens that row; fewer rows drop the
        // sizes of rows that go; evening clears them all.
        layout.set_columns(0, 3);
        assert_eq!(layout.panel_shares(0), vec![1.0; 3]);
        layout.set_rows(1);
        assert_eq!(layout.row_shares(), vec![layout.heights[0]]);
        layout.make_even();
        assert!(layout.even());
        // Shares out of range are refused.
        for bad in [vec![0.0], vec![f64::INFINITY], vec![1e6]] {
            let wrong = Layout {
                heights: bad,
                ..layout.clone()
            };
            assert!(wrong.validate().is_err());
        }
        // A layout saved before sizes existed reads as even.
        let old: Layout = serde_json::from_str(r#"{"columns":[2,1]}"#).unwrap();
        assert!(old.even());
    }

    #[test]
    fn panels_scale_with_the_page() {
        let small = Layout::for_canvas([1000, 1400]);
        assert_eq!((small.margin, small.border), (60.0, 5.0));
        let large = Layout::for_canvas([3000, 4200]);
        assert_eq!(
            (large.margin, large.gutter, large.border),
            (180.0, [72.0, 90.0], 15.0)
        );
        // Every panel stays on the page.
        for canvas in [[1000, 1400], [3000, 4200], [120, 90]] {
            for p in Layout::for_canvas(canvas).panels(canvas) {
                assert!(p[2] <= canvas[0] && p[3] <= canvas[1] && p[0] < p[2] && p[1] < p[3]);
            }
        }
    }

    /// How far `p` is inside the line from `a` to `b`, walking clockwise.
    fn inside(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
        let run = [b[0] - a[0], b[1] - a[1]];
        let off = [p[0] - a[0], p[1] - a[1]];
        (run[0] * off[1] - run[1] * off[0]) / run[0].hypot(run[1])
    }

    fn slanted() -> Layout {
        Layout {
            columns: vec![2, 3, 1],
            margin: 20.0,
            gutter: [10.0, 12.0],
            border: 4.0,
            row_slants: vec![6.0, -4.0],
            panel_slants: vec![vec![15.0], vec![-12.0, 9.0]],
            ..Layout::default()
        }
    }

    #[test]
    fn straight_panels_are_drawn_as_before_slants() {
        // Checksums taken from the drawing code before gaps could lean.
        let mut uneven = Layout::for_canvas([437, 611]);
        uneven.heights = vec![1.0, 1.7, 0.6];
        uneven.widths = vec![vec![1.6, 1.0], vec![], vec![1.0, 2.3]];
        let mut open = uneven.clone();
        open.cover = None;
        open.color = [200, 30, 90];
        open.gutter = [0.0, 7.5];
        let mut sums = Vec::new();
        for layout in [Layout::for_canvas([437, 611]), uneven, open] {
            let rgba = layout.render([437, 611], None).unwrap();
            sums.push(rgba.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, b| {
                (hash ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
            }));
            // Slants of 0 are no slants.
            let zero = Layout {
                row_slants: vec![0.0; 2],
                panel_slants: vec![vec![0.0], vec![]],
                ..layout.clone()
            };
            assert!(zero.straight());
            assert_eq!(zero.render([437, 611], None).unwrap(), rgba);
        }
        assert_eq!(
            sums,
            [
                0x42ae_1459_f3e9_86cd,
                0xe52e_7d4a_9724_af55,
                0x6278_a698_7475_30d5,
            ]
        );
    }

    #[test]
    fn slanted_gaps_keep_an_even_width_between_convex_panels() {
        let canvas = [400, 600];
        let layout = slanted();
        let quads = layout.quads(canvas);
        assert_eq!(quads.len(), 6);
        for quad in &quads {
            for i in 0..4 {
                // Every other corner lies well inside each side.
                for j in [2, 3] {
                    let depth = inside(quad[(i + j) % 4], quad[i], quad[(i + 1) % 4]);
                    assert!(depth > 5.0, "{quad:?}");
                }
            }
        }
        // Both ends of a panel's side lie one gutter from its neighbour's.
        let far = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| -inside(p, a, b);
        for corner in [0, 3] {
            let gap = far(quads[1][corner], quads[0][1], quads[0][2]);
            assert!((gap - 10.0).abs() < 1e-6, "{gap}");
        }
        for (above, below) in [(0, 2), (1, 4), (3, 5)] {
            for corner in [0, 1] {
                let gap = far(quads[below][corner], quads[above][2], quads[above][3]);
                assert!((gap - 12.0).abs() < 1e-6, "{gap}");
            }
        }
        // The outside stays square to the page.
        assert_eq!(quads[0][0], [20.0, 20.0]);
        assert_eq!(quads[5][2], [380.0, 580.0]);
    }

    #[test]
    fn slanted_borders_are_even_and_smooth_and_the_cover_fills_the_rest() {
        let canvas = [400, 600];
        let layout = slanted();
        let quads = layout.quads(canvas);
        let rgba = layout.render(canvas, None).unwrap();
        let bare = Layout {
            cover: None,
            ..layout.clone()
        };
        let lines = bare.render(canvas, None).unwrap();
        let mut soft = 0;
        for y in 0..600 {
            for x in 0..400 {
                let p = [x as f64 + 0.5, y as f64 + 0.5];
                // How deep the pixel lies in the panel it is deepest in.
                let depth = quads
                    .iter()
                    .map(|q| {
                        (0..4)
                            .map(|i| inside(p, q[i], q[(i + 1) % 4]))
                            .fold(f64::MAX, f64::min)
                    })
                    .fold(f64::MIN, f64::max);
                let [covered, line] = [&rgba, &lines].map(|image| alpha(image, 400, x, y));
                if depth < -0.51 {
                    assert_eq!((covered, line[3]), ([255; 4], 0), "{x} {y}");
                } else if depth > 4.51 {
                    assert_eq!((covered[3], line[3]), (0, 0), "{x} {y}");
                } else if (0.51..3.49).contains(&depth) {
                    assert_eq!((covered, line), ([0, 0, 0, 255], [0, 0, 0, 255]));
                } else {
                    soft += usize::from((1..255).contains(&line[3]));
                    // The outer edge never lets art show through.
                    assert!(depth > 2.0 || covered[3] == 255, "{x} {y} {covered:?}");
                }
            }
        }
        assert!(soft > 1000, "{soft}");
        // With no gutter, neighbours meet without a gap or a double edge.
        let tight = Layout {
            gutter: [0.0; 2],
            border: 0.0,
            ..layout
        };
        let rgba = tight.render(canvas, None).unwrap();
        for y in 25..575 {
            for x in 25..375 {
                assert!(alpha(&rgba, 400, x, y)[3] <= 1, "{x} {y}");
            }
        }
    }

    #[test]
    fn one_end_of_a_gap_drags_alone_and_gaps_never_cross() {
        let canvas = [400, 600];
        let mut layout = Layout {
            row_slants: vec![],
            panel_slants: vec![],
            ..slanted()
        };
        let ends = |layout: &Layout, gutter| {
            let lines = layout.gap_lines(canvas);
            lines.into_iter().find(|g| g.0 == gutter).unwrap().1
        };
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1.0;
        for gutter in [Gutter::Rows(0), Gutter::Panels { row: 0, after: 0 }] {
            for second in [false, true] {
                let before = ends(&layout, gutter);
                layout.drag_end(canvas, gutter, second, 30.0);
                let after = ends(&layout, gutter);
                let mut expected = before;
                let aside = usize::from(matches!(gutter, Gutter::Rows(_)));
                expected[usize::from(second)][aside] += 30.0;
                // A leaning row edge meets the gap a little further along.
                assert!(
                    near(after[0], expected[0]) && near(after[1], expected[1]),
                    "{gutter:?} {second}: {after:?} {expected:?}"
                );
                assert_eq!(layout.straight(), second);
            }
        }
        // A gap leaned back to nearly straight is straight.
        layout.set_slant(canvas, Gutter::Rows(0), 5.0);
        let rise = ends(&layout, Gutter::Rows(0));
        layout.drag_end(canvas, Gutter::Rows(0), true, rise[0][1] - rise[1][1] + 2.0);
        assert_eq!(layout.slant(Gutter::Rows(0)), 0.0);
        // However far they are pulled, no gaps cross and the result is valid.
        for (i, delta) in [1e6, -1e6, 300.0, -250.0, f64::NAN].into_iter().enumerate() {
            for (gutter, _) in layout.gutters(canvas) {
                layout.drag_end(canvas, gutter, i % 2 == 0, delta);
                layout.set_slant(canvas, gutter, delta / 1e4);
                layout.drag(canvas, gutter, -delta);
                assert!(layout.validate().is_ok() && layout.slants_fit(canvas));
                assert_eq!(layout.quads(canvas).len(), 6);
            }
        }
        layout.drag_end(canvas, Gutter::Rows(7), true, 5.0);
        layout.set_slant(canvas, Gutter::Panels { row: 2, after: 0 }, 5.0);
        // Slants set on a tall page ease off on one too short for them.
        let steep = Layout {
            row_slants: vec![30.0],
            columns: vec![1, 1],
            ..slanted()
        };
        assert_eq!(steep.fitted([200, 600]), steep);
        let eased = steep.fitted([600, 200]).slant(Gutter::Rows(0));
        assert!((1.0..15.0).contains(&eased), "{eased}");
        // Too little room for any panel is still refused.
        assert_eq!(steep.quads([30, 30]).len(), 0);
        layout.straighten();
        assert!(layout.straight());
    }

    #[test]
    fn slants_are_saved_only_when_there_are_any() {
        let mut layout = slanted();
        let text = serde_json::to_string(&layout).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&text).unwrap(), layout);
        // Changing counts drops the slants of gaps that go.
        layout.set_columns(1, 2);
        assert_eq!(layout.panel_slants[1], Vec::<f64>::new());
        layout.set_rows(1);
        assert!(layout.row_slants.is_empty());
        layout.set_slant([400, 600], Gutter::Panels { row: 0, after: 0 }, 0.0);
        let text = serde_json::to_string(&layout).unwrap();
        assert!(!text.contains("slant"), "{text}");
        let old: Layout = serde_json::from_str(r#"{"columns":[2,1]}"#).unwrap();
        assert!(old.straight());
        for bad in [61.0, f64::NAN] {
            let wrong = Layout {
                row_slants: vec![bad],
                ..Layout::default()
            };
            assert!(wrong.validate().is_err());
        }
    }
}
