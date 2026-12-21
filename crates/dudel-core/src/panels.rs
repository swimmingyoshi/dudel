//! Comic panel borders: a page divided into rows of panels, drawn on a layer
//! of their own above the artwork. The space around the panels can be covered
//! in the paper's color, so art that runs past a panel's border is hidden.

use crate::document::{Document, Layer, LayerId};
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
}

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
    }

    /// Set how many panels row `row` holds; its panels share it evenly again.
    pub fn set_columns(&mut self, row: usize, count: u8) {
        if let Some(c) = self.columns.get_mut(row) {
            *c = count;
        }
        if let Some(w) = self.widths.get_mut(row) {
            w.clear();
        }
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
    /// bottom]` area it covers on the page, in pixels.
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
    /// below a tenth of an even share.
    pub fn drag(&mut self, canvas: [usize; 2], gutter: Gutter, delta: f64) {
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
    /// bottom exclusive, in reading order. Rows share the height and panels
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
}

/// Add a "Panels" layer with identity `id` at the top of the document.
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
    let count = layout.panels(canvas).len();
    if count == 0 {
        return Err("The margins and gutters leave no room for panels".into());
    }
    let rgba = layout.render(canvas, cancel)?;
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
    doc.layers.push(layer);
    doc.active = doc.layers.len() - 1;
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
}
