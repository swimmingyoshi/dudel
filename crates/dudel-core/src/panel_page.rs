//! The comic panels of a finished page. The layer with their borders keeps
//! each panel's outline, so a panel can be cut in two, or merged with its
//! neighbor, and the borders and the panels' folders follow.

use crate::document::{Document, Layer, LayerId};
use crate::layer_mask::Mask;
use crate::panels::{Edges, Layout, Look, draw, edges, mask_inset, outside, panel_mask, span};
use std::sync::atomic::AtomicBool;

/// Most panels a page can have, and most corners a panel.
pub const MAX_PANELS: usize = 256;
const MAX_CORNERS: usize = 64;
/// A cut this close to level or upright, in degrees, becomes exactly so.
const SNAP: f64 = 5.0;
/// The least room, in pixels, a cut leaves inside a panel's border, measured
/// from its middle.
const LEAST_ROOM: f64 = 3.0;

type Point = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Change {
    Cut,
    Merge,
    /// Move a border, with the panels across its gap.
    Move,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Page {
    pub canvas: [usize; 2],
    /// Each panel's corners, clockwise; every panel is convex.
    pub panels: Vec<Vec<Point>>,
    pub gutter: [f64; 2],
    pub border: f64,
    pub color: [u8; 3],
    #[serde(default)]
    pub cover: Option<[u8; 3]>,
}

/// Twice the area inside `corners`; positive when they run clockwise.
fn doubled_area(corners: &[Point]) -> f64 {
    let next = corners.iter().cycle().skip(1);
    corners
        .iter()
        .zip(next)
        .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
        .sum()
}

fn center(corners: &[Point]) -> Point {
    let count = corners.len().max(1) as f64;
    let sum = corners
        .iter()
        .fold([0.0, 0.0], |s, p| [s[0] + p[0], s[1] + p[1]]);
    sum.map(|v| v / count)
}

/// The part of a panel where `a x + b y + c` is at most 0.
fn clip(corners: &[Point], [a, b, c]: [f64; 3]) -> Vec<Point> {
    let off = |p: &Point| a * p[0] + b * p[1] + c;
    let mut out = Vec::with_capacity(corners.len() + 1);
    for (i, p) in corners.iter().enumerate() {
        let q = &corners[(i + 1) % corners.len()];
        let (here, there) = (off(p), off(q));
        if here <= 0.0 {
            out.push(*p);
        }
        if (here < 0.0 && there > 0.0) || (here > 0.0 && there < 0.0) {
            let t = here / (here - there);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

/// Whether two panels share more than a sliver.
fn overlap(a: &[Point], b: &[Point]) -> bool {
    // What is left of b inside a.
    let shared = edges(a).iter().fold(b.to_vec(), |rest, side| {
        clip(&rest, [side[0], side[1], side[2] + 0.5])
    });
    shared.len() > 2 && doubled_area(&shared) > 2.0
}

/// The smallest convex outline around points, clockwise, without corners
/// that lie on a straight side.
fn hull(mut points: Vec<Point>) -> Vec<Point> {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let half = |points: &mut dyn Iterator<Item = Point>| {
        let mut out: Vec<Point> = Vec::new();
        for p in points {
            while let [.., a, b] = out[..] {
                let run = [p[0] - a[0], p[1] - a[1]];
                let cross = run[0] * (b[1] - a[1]) - run[1] * (b[0] - a[0]);
                // How far b sticks out of the side from a to p.
                if cross / run[0].hypot(run[1]).max(1e-9) > -0.01 {
                    out.pop();
                } else {
                    break;
                }
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut out = half(&mut points.iter().copied());
    out.extend(half(&mut points.iter().rev().copied()));
    out
}

/// The share of the way from `from` to `to` that lies inside a panel, as its
/// start and end.
fn crossing(panel: &Edges, from: Point, to: Point) -> Option<(f64, f64)> {
    let (mut start, mut end) = (0.0f64, 1.0f64);
    for [a, b, c] in panel {
        let here = a * from[0] + b * from[1] + c;
        let there = a * to[0] + b * to[1] + c;
        let run = there - here;
        if run.abs() < 1e-9 {
            if here > 0.0 {
                return None;
            }
        } else if run > 0.0 {
            end = end.min(-here / run);
        } else {
            start = start.max(-here / run);
        }
    }
    (start < end).then_some((start, end))
}

impl Page {
    pub fn new(layout: &Layout, canvas: [usize; 2]) -> Self {
        Self {
            canvas,
            panels: layout.quads(canvas).iter().map(|q| q.to_vec()).collect(),
            gutter: layout.gutter,
            border: layout.border,
            color: layout.color,
            cover: layout.cover,
        }
    }

    /// Whether a record, which may come from a file, makes sense.
    fn usable(&self) -> bool {
        let size = |v: f64| (0.0..=crate::panels::MAX_SIZE).contains(&v);
        self.panels.len() <= MAX_PANELS
            && size(self.border)
            && self.gutter.iter().all(|&g| size(g))
            && self.panels.iter().all(|panel| {
                (3..=MAX_CORNERS).contains(&panel.len())
                    && panel.iter().flatten().all(|v| v.abs() < 1e6)
                    && doubled_area(panel) > 0.0
            })
    }

    fn edges(&self) -> Vec<Edges> {
        self.panels.iter().map(|p| edges(p)).collect()
    }

    pub fn panel_at(&self, at: Point) -> Option<usize> {
        self.edges()
            .iter()
            .position(|panel| outside(panel, at[0], at[1]) <= 0.0)
    }

    /// The panel a line cuts, the one most of it crosses, and the two halves
    /// it leaves: the upper or left one first.
    pub fn cut(&self, from: Point, to: Point) -> Result<(usize, [Vec<Point>; 2]), String> {
        let long = (to[0] - from[0]).hypot(to[1] - from[1]);
        let hit = self
            .edges()
            .iter()
            .enumerate()
            .filter_map(|(i, panel)| crossing(panel, from, to).map(|(a, b)| (i, a, b)))
            .max_by(|a, b| (a.2 - a.1).total_cmp(&(b.2 - b.1)));
        let Some((index, start, end)) = hit.filter(|_| long >= 1.0) else {
            return Err("Drag a line across a panel to cut it".into());
        };
        if self.panels.len() >= MAX_PANELS {
            return Err("The page can't hold more panels".into());
        }
        let half = (start + end) / 2.0;
        let middle = [0, 1].map(|i| from[i] + (to[i] - from[i]) * half);
        let mut along = [(to[0] - from[0]) / long, (to[1] - from[1]) / long];
        let snap = SNAP.to_radians().sin();
        if along[0].abs() < snap {
            along = [0.0, 1.0];
        } else if along[1].abs() < snap {
            along = [1.0, 0.0];
        }
        let upright = along[1].abs() > along[0].abs();
        // Facing the second half, which is to the right or below.
        let mut square = [-along[1], along[0]];
        if square[usize::from(!upright)] < 0.0 {
            square = square.map(|v| -v);
        }
        let at = square[0] * middle[0] + square[1] * middle[1];
        let gap = self.gutter[usize::from(!upright)].round();
        let mut first = at - gap / 2.0;
        if along.contains(&0.0) {
            // Straight borders stay on whole pixels, or they would blur.
            first = first.round();
        }
        let second = first + gap;
        let panel = &self.panels[index];
        let halves = [
            clip(panel, [square[0], square[1], -first]),
            clip(panel, [-square[0], -square[1], second]),
        ];
        for piece in &halves {
            if !self.roomy(piece) {
                return Err("That cut leaves a panel too small to draw in".into());
            }
        }
        if halves.iter().any(|piece| piece.len() > MAX_CORNERS) {
            return Err("The panel has too many corners to cut".into());
        }
        Ok((index, halves))
    }

    /// The outline of panels `a` and `b` as one.
    pub fn merged(&self, a: usize, b: usize) -> Result<Vec<Point>, String> {
        let points = [&self.panels[a][..], &self.panels[b][..]].concat();
        let whole = hull(points);
        for (i, other) in self.panels.iter().enumerate() {
            if i == a || i == b {
                continue;
            }
            if overlap(&whole, other) {
                return Err(
                    "Those panels don't line up: together they would cover another panel".into(),
                );
            }
        }
        if whole.len() > MAX_CORNERS {
            return Err("The merged panel would have too many corners".into());
        }
        Ok(whole)
    }

    /// Whether a panel has room to draw in inside its border.
    fn roomy(&self, panel: &[Point]) -> bool {
        let [x, y] = center(panel);
        panel.len() > 2 && -outside(&edges(panel), x, y) >= self.border.round() + LEAST_ROOM
    }

    /// The sides, as panel and side, that move together with the one nearest
    /// to a point: those facing it across the gap, and those facing them.
    fn sides_at(&self, at: Point) -> Option<Vec<(usize, usize)>> {
        let gap = self.gutter[0].max(self.gutter[1]);
        let reach = gap + self.canvas[0].max(self.canvas[1]) as f64 * 0.02;
        let shapes = self.edges();
        let ends = |(panel, side): (usize, usize)| {
            let corners = &self.panels[panel];
            [corners[side], corners[(side + 1) % corners.len()]]
        };
        let away = |side| {
            let [p, q] = ends(side);
            let run = [q[0] - p[0], q[1] - p[1]];
            let long = (run[0] * run[0] + run[1] * run[1]).max(1e-9);
            let t = ((at[0] - p[0]) * run[0] + (at[1] - p[1]) * run[1]) / long;
            let t = t.clamp(0.0, 1.0);
            (p[0] + run[0] * t - at[0]).hypot(p[1] + run[1] * t - at[1])
        };
        let all: Vec<(usize, usize)> = (0..self.panels.len())
            .flat_map(|p| (0..self.panels[p].len()).map(move |s| (p, s)))
            .collect();
        let first = *all
            .iter()
            .min_by(|a, b| away(**a).total_cmp(&away(**b)))
            .filter(|side| away(**side) <= reach)?;
        let faces = |a: (usize, usize), b: (usize, usize)| {
            let (m, n) = (shapes[a.0][a.1], shapes[b.0][b.1]);
            // Opposite ways, a gap apart, and beside each other.
            let apart = m[2] + n[2];
            if m[0] * n[0] + m[1] * n[1] > -0.9999 || !(-1.0..=gap + 2.0).contains(&apart) {
                return false;
            }
            let along = |p: Point| p[1] * m[0] - p[0] * m[1];
            let [[p, q], [u, v]] = [ends(a), ends(b)].map(|e| e.map(along));
            p.max(q).min(u.max(v)) - p.min(q).max(u.min(v)) > 1.0
        };
        let mut group = vec![first];
        let mut next = 0;
        while next < group.len() {
            for &side in &all {
                if !group.contains(&side) && faces(group[next], side) {
                    group.push(side);
                }
            }
            next += 1;
        }
        Some(group)
    }

    /// A panel with one side `by` further out along its own direction, or
    /// None when that turns it inside out or drops a corner.
    fn shifted(&self, panel: usize, side: usize, by: f64) -> Option<Vec<Point>> {
        let corners = &self.panels[panel];
        let shape = edges(corners);
        let count = corners.len();
        let meet = |m: [f64; 3], n: [f64; 3]| {
            let cross = m[0] * n[1] - m[1] * n[0];
            (cross.abs() > 1e-6).then(|| {
                [
                    (m[1] * n[2] - n[1] * m[2]) / cross,
                    (n[0] * m[2] - m[0] * n[2]) / cross,
                ]
            })
        };
        let mut line = shape[side];
        line[2] -= by;
        let mut out = corners.clone();
        out[side] = meet(shape[(side + count - 1) % count], line)?;
        out[(side + 1) % count] = meet(line, shape[(side + 1) % count])?;
        let keeps_its_way = (0..count).all(|i| {
            let j = (i + 1) % count;
            let was = [corners[j][0] - corners[i][0], corners[j][1] - corners[i][1]];
            let now = [out[j][0] - out[i][0], out[j][1] - out[i][1]];
            was[0] * now[0] + was[1] * now[1] > 0.0
        });
        keeps_its_way.then_some(out)
    }

    /// The panels a dragged border changes, each with its new outline. The
    /// border stops where a panel would get too small, meet another or leave
    /// the page.
    pub fn moved(&self, from: Point, to: Point) -> Result<Vec<(usize, Vec<Point>)>, String> {
        let nothing = "Drag a border, or the gap between panels, to move it";
        let group = self.sides_at(from).ok_or(nothing)?;
        let (panel, side) = group[0];
        let [a, b, _] = edges(&self.panels[panel])[side];
        let straight = a.abs() < 1e-9 || b.abs() < 1e-9;
        let whole = |v: f64| if straight { v.trunc() } else { v };
        let far = (to[0] - from[0]) * a + (to[1] - from[1]) * b;
        let place = |by: f64| -> Option<Vec<(usize, Vec<Point>)>> {
            let mut out = Vec::with_capacity(group.len());
            for &(p, s) in &group {
                let way = edges(&self.panels[p])[s];
                let with = way[0] * a + way[1] * b > 0.0;
                out.push((p, self.shifted(p, s, if with { by } else { -by })?));
            }
            let size = self.canvas.map(|v| v as f64);
            let fits = out.iter().all(|(i, panel)| {
                self.roomy(panel)
                    && panel.iter().all(|p| {
                        // A panel may already reach past the page.
                        let old = &self.panels[*i];
                        (0..2).all(|k| {
                            let low = old.iter().map(|q| q[k]).fold(0.0, f64::min);
                            let high = old.iter().map(|q| q[k]).fold(size[k], f64::max);
                            (low - 1e-6..=high + 1e-6).contains(&p[k])
                        })
                    })
                    && self.panels.iter().enumerate().all(|(j, other)| {
                        let other = out.iter().find(|(k, _)| *k == j).map_or(other, |o| &o.1);
                        j == *i || !overlap(panel, other)
                    })
            });
            fits.then_some(out)
        };
        let share = crate::panels::furthest(|t| place(whole(far * t)).is_some());
        let by = whole(far * share);
        if by.abs() < 0.5 {
            return Err(if far.abs() < 1.0 {
                nothing.into()
            } else {
                "That border can't move further this way".into()
            });
        }
        place(by).ok_or_else(|| nothing.into())
    }

    fn draw(&self, rect: [usize; 4], cancel: Option<&AtomicBool>) -> Result<Vec<u8>, String> {
        let look = Look {
            border: self.border,
            color: self.color,
            cover: self.cover,
        };
        draw(&self.edges(), look, rect, cancel)
    }
}

/// The top layer with panels that can be changed, if there is one.
pub fn page_layer(doc: &Document) -> Option<usize> {
    (0..doc.layers.len())
        .rev()
        .find(|&i| doc.layers[i].panels.is_some() && doc.shown(i))
}

/// The page whose panels can be changed.
pub fn current(doc: &Document) -> Option<&Page> {
    let page = doc.layers[page_layer(doc)?].panels.as_deref()?;
    page.usable().then_some(page)
}

/// Why the page's panels can't be changed, if they can't.
pub fn blocker(doc: &Document) -> Option<&'static str> {
    if doc.animation.is_some() {
        return Some(crate::panels::ANIMATION_BLOCKER);
    }
    let Some(index) = page_layer(doc) else {
        return Some("Add panels with Layer > New comic panels… first");
    };
    let layer = &doc.layers[index];
    let page = layer.panels.as_ref()?;
    if layer.locked {
        Some("The Panels layer is locked — unlock it to change the panels")
    } else if page.canvas != [doc.width, doc.height] || !page.usable() {
        Some("The page has changed size since its panels were added")
    } else {
        None
    }
}

/// Repaint a borders layer where `after` differs from its record, keeping
/// anything else drawn on it, and take `after` as the new record.
fn repaint(
    layer: &mut Layer,
    after: Page,
    rect: [usize; 4],
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    /// Rows repainted at once, so a large page never needs whole copies.
    const BAND: usize = 256;
    let before = layer.panels.as_ref().ok_or("The panels are gone")?;
    let width = after.canvas[0];
    let mut pixels = layer.pixels.clone();
    // A borders layer that was moved or transformed no longer matches.
    let (mut drawn, mut kept) = (0usize, 0usize);
    let [left, top, right, bottom] = rect;
    for y in (top..bottom).step_by(BAND) {
        let band = [left, y, right, (y + BAND).min(bottom)];
        let old = before.draw(band, cancel)?;
        let new = after.draw(band, cancel)?;
        let mut now = pixels.region(width, band);
        for ((now, old), new) in now
            .chunks_exact_mut(4)
            .zip(old.chunks_exact(4))
            .zip(new.chunks_exact(4))
        {
            if old[3] != 0 {
                drawn += 1;
                kept += usize::from(now == old);
            }
            if old != new {
                now.copy_from_slice(new);
            }
        }
        pixels.writer().write_region(width, band, &now);
    }
    if kept * 10 < drawn * 9 {
        return Err("The borders were moved or painted over since the panels were added".into());
    }
    layer.pixels = pixels;
    layer.panels = Some(Box::new(after));
    Ok(())
}

/// Whole pixels around some panels, with room for smooth edges.
fn bounds<'a>(panels: impl Iterator<Item = &'a Vec<Point>>, canvas: [usize; 2]) -> [usize; 4] {
    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in panels.flatten() {
        for i in 0..2 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    let least = |i: usize| (low[i].floor() - 1.0).clamp(0.0, canvas[i] as f64) as usize;
    let most = |i: usize| (high[i].ceil() + 1.0).clamp(0.0, canvas[i] as f64) as usize;
    [least(0), least(1), most(0), most(1)]
}

/// The folder made for a panel: the one whose mask is still that panel.
fn folder_of(
    doc: &Document,
    mask: &Mask,
    cancel: Option<&AtomicBool>,
) -> Result<Option<usize>, String> {
    for i in (0..doc.layers.len()).rev() {
        let layer = &doc.layers[i];
        if layer.folder
            && let Some(own) = &layer.mask
            && !own.linked
            && own.coverage.equivalent(mask, cancel)?
        {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

fn fresh_ids(layers: &mut [Layer]) {
    for layer in layers {
        layer.id = LayerId::new();
        if let Some(mask) = &mut layer.mask {
            mask.id = LayerId::new();
        }
    }
}

/// Whether any of a layer's pixels show inside a panel.
fn shows_in(doc: &Document, layer: &Layer, panel: &[Point], inset: f64) -> bool {
    let sides = edges(panel);
    let [left, top, right, bottom] = bounds([panel.to_vec()].iter(), [doc.width, doc.height]);
    if layer.folder
        || !layer
            .pixels
            .region_has_coverage(doc.width, [left, top, right, bottom])
    {
        return false;
    }
    (top..bottom).any(|y| {
        let across = span(&sides, doc.width, y as f64 + 0.5, 0.5 - inset);
        layer
            .pixels
            .region_has_coverage(doc.width, [across.start, y, across.end, y + 1])
    })
}

/// A folder's contents, bottom first, as runs that belong together: a layer
/// or folder with the layers clipped to it.
fn runs(doc: &Document, folder: usize) -> Vec<std::ops::Range<usize>> {
    let inside = doc.block(folder);
    let mut items = Vec::new();
    let mut top = folder;
    while top > inside.start {
        let item = doc.block(top - 1);
        top = item.start;
        items.push(item);
    }
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for item in items.into_iter().rev() {
        match out.last_mut() {
            Some(run) if doc.layers[item.end - 1].clipped => run.end = item.end,
            _ => out.push(item),
        }
    }
    out
}

fn empty_art(doc: &Document, folder: &Layer) -> Layer {
    let mut art = Layer::raster(format!("{} art", folder.name), doc.width, doc.height);
    art.depth = folder.depth + 1;
    art
}

/// A raster layer nothing was ever drawn on.
fn untouched(doc: &Document, layer: &Layer) -> bool {
    layer.takes_material()
        && layer.mask.is_none()
        && !layer
            .pixels
            .region_has_coverage(doc.width, [0, 0, doc.width, doc.height])
}

/// Give each half of a cut panel its own folder. Art that shows in one half
/// goes there; art that crosses the cut is copied, so both halves look as
/// they did.
fn cut_folder(
    doc: &mut Document,
    folder: usize,
    halves: &[Vec<Point>; 2],
    masks: [Mask; 2],
    inset: f64,
) {
    let [first_mask, second_mask] = masks;
    let (mut first, mut second) = (Vec::new(), Vec::new());
    for run in runs(doc, folder) {
        let layers = &doc.layers[run];
        let shows = |half: usize| {
            layers
                .iter()
                .any(|l| l.adjustment.is_some() || shows_in(doc, l, &halves[half], inset))
        };
        let there = shows(1);
        if there {
            second.extend_from_slice(layers);
        }
        if !there {
            first.extend_from_slice(layers);
        } else if shows(0) {
            let from = second.len() - layers.len();
            first.extend_from_slice(layers);
            fresh_ids(&mut second[from..]);
        }
    }
    let mut upper = doc.layers[folder].clone();
    let mut lower = upper.clone();
    fresh_ids(std::slice::from_mut(&mut lower));
    let number = |l: &Layer| l.name.strip_prefix("Panel ")?.parse::<usize>().ok();
    let last = doc.layers.iter().filter_map(number).max().unwrap_or(1);
    lower.name = format!("Panel {}", last + 1);
    lower.collapsed = true;
    for (header, mask) in [(&mut upper, first_mask), (&mut lower, second_mask)] {
        if let Some(own) = &mut header.mask {
            own.coverage = mask;
        }
    }
    if first.is_empty() {
        first.push(empty_art(doc, &upper));
    }
    if second.is_empty() {
        second.push(empty_art(doc, &lower));
    }
    second.push(lower);
    second.append(&mut first);
    second.push(upper);
    let block = doc.block(folder);
    doc.layers.splice(block, second);
}

/// Put the art of the panel folder `from` on top of the art in `into`.
fn merge_folders(doc: &mut Document, into: LayerId, from: LayerId) {
    let find = |doc: &Document, id| doc.layers.iter().position(|l| l.id == id);
    let (Some(target), Some(source)) = (find(doc, into), find(doc, from)) else {
        return;
    };
    let depth = doc.layers[target].depth;
    let block = doc.block(source);
    let mut moved: Vec<Layer> = doc.layers.drain(block).collect();
    let was = moved.last().map_or(0, |l| l.depth);
    let own_look = moved.last().is_some_and(|l| {
        !l.visible
            || l.opacity != 1.0
            || l.fill != 1.0
            || l.clipped
            || l.blend != doc.layers[find(doc, into).unwrap_or(0)].blend
            || l.has_effects()
    });
    // A folder with a look of its own stays one, inside the other.
    let shift = if own_look {
        if let Some(header) = moved.last_mut() {
            header.mask = None;
            header.clipped = false;
        }
        1
    } else {
        moved.pop();
        moved.retain(|l| l.depth > was + 1 || l.folder || !untouched(doc, l));
        0
    };
    for layer in &mut moved {
        layer.depth = layer.depth - was + depth + shift;
    }
    if let Some(target) = find(doc, into) {
        doc.layers.splice(target..target, moved);
    }
}

/// Give the page's borders another width and color.
pub fn restyle(
    doc: &mut Document,
    border: f64,
    color: [u8; 3],
    cancel: Option<&AtomicBool>,
) -> Result<bool, String> {
    if let Some(blocker) = blocker(doc) {
        return Err(blocker.into());
    }
    let layer = page_layer(doc).ok_or("The page has no panels")?;
    let page = *doc.layers[layer]
        .panels
        .clone()
        .ok_or("The page has no panels")?;
    let after = Page {
        border,
        color,
        ..page.clone()
    };
    if after == page {
        return Ok(false);
    }
    if !after.usable() || !after.panels.iter().all(|p| after.roomy(p)) {
        return Err("Borders that wide leave a panel no room to draw in".into());
    }
    let insets = [page.border, border].map(mask_inset);
    if insets[0] != insets[1] {
        let mut folders = Vec::new();
        for panel in &page.panels {
            let old = panel_mask(panel, page.canvas, insets[0], cancel)?;
            if let Some(folder) = folder_of(doc, &old, cancel)? {
                folders.push((folder, panel_mask(panel, page.canvas, insets[1], cancel)?));
            }
        }
        for (folder, mask) in folders {
            if let Some(own) = &mut doc.layers[folder].mask {
                own.coverage = mask;
            }
        }
    }
    let rect = [0, 0, page.canvas[0], page.canvas[1]];
    repaint(&mut doc.layers[layer], after, rect, cancel)?;
    Ok(true)
}

/// Cut the panel under the line, merge the panels at its two ends, or move the
/// border at its start, on the page's borders layer and in the panels' folders.
pub fn apply(
    doc: &mut Document,
    change: Change,
    from: Point,
    to: Point,
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    if let Some(blocker) = blocker(doc) {
        return Err(blocker.into());
    }
    let layer = page_layer(doc).ok_or("The page has no panels")?;
    let page = *doc.layers[layer]
        .panels
        .clone()
        .ok_or("The page has no panels")?;
    let canvas = page.canvas;
    let inset = mask_inset(page.border);
    let mask = |panel: &[Point]| panel_mask(panel, canvas, inset, cancel);
    let active = doc.layers[doc.active].id;
    let mut after = page.clone();
    // Where the active layer goes if it was an empty one that is dropped.
    let mut fallback = active;
    let borders = doc.layers[layer].id;
    match change {
        Change::Cut => {
            let (index, halves) = page.cut(from, to)?;
            after
                .panels
                .splice(index..index + 1, halves.iter().cloned());
            if let Some(folder) = folder_of(doc, &mask(&page.panels[index])?, cancel)? {
                let block = doc.block(folder);
                if !doc.has_room(block.len(), block.len() + 1) {
                    return Err("The document has no room for that many layers".into());
                }
                let masks = [mask(&halves[0])?, mask(&halves[1])?];
                cut_folder(doc, folder, &halves, masks, inset);
            }
            let rect = bounds([page.panels[index].clone()].iter(), canvas);
            let layer = doc.layers.iter_mut().find(|l| l.id == borders);
            repaint(layer.ok_or("The panels are gone")?, after, rect, cancel)?;
        }
        Change::Merge => {
            let (Some(a), Some(b)) = (page.panel_at(from), page.panel_at(to)) else {
                return Err("Drag from one panel into the next to merge them".into());
            };
            if a == b {
                return Err("Drag from one panel into the next to merge them".into());
            }
            let whole = page.merged(a, b)?;
            let masks = [mask(&page.panels[a])?, mask(&page.panels[b])?];
            let folders = [
                folder_of(doc, &masks[0], cancel)?,
                folder_of(doc, &masks[1], cancel)?,
            ];
            if let Some(kept) = folders[0].or(folders[1]) {
                if let Some(own) = &mut doc.layers[kept].mask {
                    own.coverage = mask(&whole)?;
                }
                fallback = doc.layers[kept].id;
                if let [Some(into), Some(other)] = folders {
                    let (into, other) = (doc.layers[into].id, doc.layers[other].id);
                    merge_folders(doc, into, other);
                }
            }
            after.panels[a.min(b)] = whole.clone();
            after.panels.remove(a.max(b));
            let rect = bounds(
                [page.panels[a].clone(), page.panels[b].clone(), whole].iter(),
                canvas,
            );
            let layer = doc.layers.iter_mut().find(|l| l.id == borders);
            repaint(layer.ok_or("The panels are gone")?, after, rect, cancel)?;
        }
        Change::Move => {
            let moved = page.moved(from, to)?;
            let mut touched = Vec::new();
            // Find every folder first: a mask that moved could match another.
            let mut folders = Vec::new();
            for (index, panel) in &moved {
                let old = mask(&page.panels[*index])?;
                folders.push((folder_of(doc, &old, cancel)?, mask(panel)?));
                touched.extend([page.panels[*index].clone(), panel.clone()]);
                after.panels[*index] = panel.clone();
            }
            for (folder, mask) in folders {
                if let Some(own) = folder.and_then(|i| doc.layers[i].mask.as_mut()) {
                    own.coverage = mask;
                }
            }
            let rect = bounds(touched.iter(), canvas);
            repaint(&mut doc.layers[layer], after, rect, cancel)?;
        }
    }
    let find = |id| doc.layers.iter().position(|l| l.id == id);
    doc.active = match find(active) {
        Some(index) => index,
        // Its folder's top layer, or the borders when there are none.
        None => find(fallback).map_or(doc.layers.len() - 1, |folder| {
            crate::panels::art_in(doc, folder, None)
        }),
    };
    let mut parent = doc.parent(doc.active);
    while let Some(i) = parent {
        doc.layers[i].collapsed = false;
        parent = doc.parent(i);
    }
    doc.validate_structure()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{Gutter, add};

    const RED: [u8; 4] = [255, 0, 0, 255];

    fn layout(columns: &[u8]) -> Layout {
        Layout {
            columns: columns.to_vec(),
            margin: 10.0,
            gutter: [12.0, 14.0],
            border: 4.0,
            folders: true,
            ..Layout::default()
        }
    }

    fn page_with(layout: &Layout) -> Document {
        let mut doc = Document::new(240, 200);
        add(&mut doc, layout, LayerId::new(), None).unwrap();
        doc
    }

    fn page(doc: &Document) -> &Page {
        doc.layers.last().unwrap().panels.as_ref().unwrap()
    }

    fn named<'a>(doc: &'a mut Document, name: &str) -> &'a mut Layer {
        doc.layers.iter_mut().find(|l| l.name == name).unwrap()
    }

    fn names(doc: &Document) -> Vec<&str> {
        doc.layers.iter().rev().map(|l| l.name.as_str()).collect()
    }

    /// Fill part of a layer.
    fn fill(layer: &mut Layer, [l, t, r, b]: [usize; 4], rgba: [u8; 4]) {
        for y in t..b {
            for x in l..r {
                layer
                    .pixels
                    .writer()
                    .rgba_mut_at(240, x, y)
                    .copy_from_slice(&rgba);
            }
        }
    }

    #[test]
    fn the_record_draws_the_same_borders_as_the_layout() {
        for cover in [None, Some([250, 240, 230])] {
            for border in [0.0, 4.0, 5.0] {
                let mut layout = Layout {
                    border,
                    cover,
                    ..layout(&[2, 1, 3])
                };
                for lean in [false, true] {
                    if lean {
                        layout.set_slant([240, 200], Gutter::Rows(0), 5.0);
                        layout.set_slant([240, 200], Gutter::Panels { row: 0, after: 0 }, 9.0);
                    }
                    let page = Page::new(&layout, [240, 200]);
                    assert!(page.usable());
                    let whole = layout.render([240, 200], None).unwrap();
                    assert!(page.draw([0, 0, 240, 200], None).unwrap() == whole);
                    let part = page.draw([33, 41, 150, 160], None).unwrap();
                    let pixels = crate::pixels::Pixels::from(whole);
                    assert!(part == pixels.region(240, [33, 41, 150, 160]));
                }
            }
        }
    }

    #[test]
    fn cutting_a_panel_splits_its_folder_and_merging_puts_it_back() {
        let mut doc = page_with(&layout(&[1]));
        let plain = doc.layers.last().unwrap().pixels.clone();
        // One layer on the left, one across the whole panel, one on the right.
        *named(&mut doc, "Panel 1 art") = {
            let mut art = doc.layers[1].clone();
            fill(&mut art, [20, 20, 60, 60], RED);
            art
        };
        for (name, rect) in [
            ("Across", [0, 90, 240, 110]),
            ("Right", [180, 120, 220, 160]),
        ] {
            let mut layer = Layer::raster(name.into(), 240, 200);
            layer.depth = 1;
            fill(&mut layer, rect, [0, 90, 200, 255]);
            let at = doc.layers.len() - 2;
            doc.layers.insert(at, layer);
        }
        doc.active = doc.layers.iter().position(|l| l.name == "Right").unwrap();
        doc.validate().unwrap();
        let before = doc.composite();
        // Nearly upright, so it becomes upright.
        apply(&mut doc, Change::Cut, [120.0, 5.0], [124.0, 195.0], None).unwrap();
        doc.validate().unwrap();
        assert_eq!(
            names(&doc)[..7],
            [
                "Panels",
                "Panel 1",
                "Across",
                "Panel 1 art",
                "Panel 2",
                "Right",
                "Across"
            ]
        );
        assert_eq!(doc.layers[doc.active].name, "Right");
        assert!(!named(&mut doc, "Panel 2").collapsed);
        let cut = page(&doc).panels.clone();
        assert_eq!(
            cut[0],
            [[10.0, 10.0], [116.0, 10.0], [116.0, 190.0], [10.0, 190.0]]
        );
        assert_eq!(cut[1][0], [128.0, 10.0]);
        // The page looks the same but for the new gap and its borders.
        let after = doc.composite();
        for y in 0..200 {
            for x in 0..240 {
                let i = (y * 240 + x) * 4;
                if !(112..132).contains(&x) {
                    assert_eq!(after[i..i + 4], before[i..i + 4], "{x} {y}");
                }
            }
        }
        // Ids are never shared, or edits would reach the wrong layer.
        let mut ids: Vec<_> = doc.layers.iter().map(|l| format!("{:?}", l.id)).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), doc.layers.len());

        apply(&mut doc, Change::Merge, [60.0, 100.0], [180.0, 100.0], None).unwrap();
        doc.validate().unwrap();
        assert_eq!(page(&doc).panels.len(), 1);
        assert!(doc.layers.last().unwrap().pixels == plain);
        assert!(doc.composite() == before);
        assert_eq!(doc.layers.iter().filter(|l| l.folder).count(), 1);
    }

    #[test]
    fn fresh_panels_cut_and_merge_without_leaving_empty_layers() {
        let mut doc = page_with(&layout(&[2]));
        apply(&mut doc, Change::Cut, [15.0, 100.0], [110.0, 100.0], None).unwrap();
        assert_eq!(
            names(&doc)[..7],
            [
                "Panels",
                "Panel 1",
                "Panel 1 art",
                "Panel 3",
                "Panel 3 art",
                "Panel 2",
                "Panel 2 art"
            ]
        );
        // From the new lower panel, whose own layer is in use, into the upper.
        doc.active = doc
            .layers
            .iter()
            .position(|l| l.name == "Panel 1 art")
            .unwrap();
        apply(&mut doc, Change::Merge, [50.0, 150.0], [50.0, 50.0], None).unwrap();
        doc.validate().unwrap();
        assert_eq!(names(&doc)[1..3], ["Panel 3", "Panel 3 art"]);
        assert_eq!(doc.layers[doc.active].name, "Panel 3 art");
        let mut whole = page_with(&layout(&[2]));
        assert!(doc.layers.last().unwrap().pixels == whole.layers.last().unwrap().pixels);
        // Slanted cuts keep an even gap and merge back to the same outline.
        apply(&mut whole, Change::Cut, [20.0, 60.0], [100.0, 130.0], None).unwrap();
        whole.validate().unwrap();
        let halves = page(&whole).panels.clone();
        let far = edges(&halves[0]);
        let near = halves[1].iter().map(|p| outside(&far, p[0], p[1]));
        assert!((near.fold(f64::MAX, f64::min) - 14.0).abs() < 1e-6);
        let from = center(&halves[0]);
        apply(&mut whole, Change::Merge, from, center(&halves[1]), None).unwrap();
        assert!(doc.layers.last().unwrap().pixels == whole.layers.last().unwrap().pixels);
    }

    #[test]
    fn changes_that_make_no_sense_are_refused() {
        let refuse = |doc: &Document, change, from, to, why: &str| {
            let mut tried = doc.clone();
            let error = apply(&mut tried, change, from, to, None).unwrap_err();
            assert!(error.contains(why), "{error}");
        };
        let doc = page_with(&layout(&[2, 1]));
        // Upper left and the wide one below would cover the upper right.
        refuse(&doc, Change::Merge, [50.0, 50.0], [120.0, 150.0], "line up");
        refuse(
            &doc,
            Change::Merge,
            [50.0, 50.0],
            [60.0, 60.0],
            "into the next",
        );
        refuse(
            &doc,
            Change::Merge,
            [50.0, 50.0],
            [2.0, 2.0],
            "into the next",
        );
        refuse(&doc, Change::Cut, [2.0, 2.0], [4.0, 90.0], "across");
        refuse(&doc, Change::Cut, [50.0, 50.0], [50.0, 50.0], "across");
        refuse(&doc, Change::Cut, [14.0, 12.0], [14.0, 90.0], "too small");
        // Moved borders no longer match; a hidden page is not found.
        let mut moved = doc.clone();
        let borders = moved.layers.last_mut().unwrap();
        borders.pixels = crate::pixels::Pixels::sparse(240, 200);
        refuse(&moved, Change::Cut, [50.0, 12.0], [50.0, 90.0], "moved");
        moved.layers.last_mut().unwrap().visible = false;
        assert!(blocker(&moved).unwrap().contains("New comic panels"));
        let mut resized = doc.clone();
        resized
            .layers
            .last_mut()
            .unwrap()
            .panels
            .as_mut()
            .unwrap()
            .canvas = [9, 9];
        assert!(blocker(&resized).unwrap().contains("changed size"));
    }

    #[test]
    fn drawing_on_the_borders_survives_and_the_record_is_saved() {
        let mut doc = page_with(&layout(&[2]));
        fill(doc.layers.last_mut().unwrap(), [30, 30, 40, 40], RED);
        let mut file = Vec::new();
        crate::tile_project::encode(&doc, &mut file).unwrap();
        let mut doc =
            crate::tile_project::decode_masked(&file[crate::tile_project::MAGIC.len()..]).unwrap();
        assert_eq!(page(&doc).panels.len(), 2);
        apply(&mut doc, Change::Cut, [20.0, 100.0], [100.0, 100.0], None).unwrap();
        assert_eq!(page(&doc).panels.len(), 3);
        assert_eq!(doc.layers.last().unwrap().pixels.rgba_at(240, 35, 35), RED);
        assert_eq!(doc.layers.iter().filter(|l| l.folder).count(), 3);
        // Other layers and older pages carry no record.
        let plain = serde_json::to_string(&Layer::default()).unwrap();
        assert!(!plain.contains("panels"));
    }

    #[test]
    fn a_dragged_gap_moves_every_panel_beside_it_and_stops_in_time() {
        let mut doc = page_with(&layout(&[2, 1]));
        let was = page(&doc).panels.clone();
        // The gap between the rows: both upper panels and the lower one.
        let row = [60.0, (was[0][2][1] + was[2][0][1]) / 2.0];
        apply(&mut doc, Change::Move, row, [90.0, row[1] + 20.4], None).unwrap();
        doc.validate().unwrap();
        let now = page(&doc).panels.clone();
        for (i, side) in [(0, 2), (1, 2), (2, 0)] {
            assert_eq!(now[i][side][1], was[i][side][1] + 20.0, "{i}");
        }
        assert_eq!((now[0][0], now[2][2]), (was[0][0], was[2][2]));
        // The borders and the folders' masks are those of a fresh page.
        let drawn = page(&doc).draw([0, 0, 240, 200], None).unwrap();
        assert!(doc.layers.last().unwrap().pixels == drawn);
        for panel in &now {
            let mask = panel_mask(panel, [240, 200], 2.0, None).unwrap();
            assert!(folder_of(&doc, &mask, None).unwrap().is_some());
        }
        // The gap in the upper row leaves the lower panel alone.
        let gap = [(now[0][1][0] + now[1][0][0]) / 2.0, 40.0];
        apply(&mut doc, Change::Move, gap, [gap[0] - 15.0, 90.0], None).unwrap();
        assert_eq!(page(&doc).panels[2], now[2]);
        assert_eq!(page(&doc).panels[1][0][0], now[1][0][0] - 15.0);
        // Dragged off the page, it stops while the panel still has room.
        apply(&mut doc, Change::Move, row, [60.0, 900.0], None).unwrap();
        doc.validate().unwrap();
        assert!(page(&doc).panels.iter().all(|p| page(&doc).roomy(p)));
        let stuck = apply(&mut doc, Change::Move, [120.0, 190.0], [120.0, 100.0], None);
        assert!(stuck.unwrap_err().contains("further"));
        let page = page(&doc);
        assert!(
            page.moved([50.0, 50.0], [50.0, 90.0]).is_err(),
            "not on a border"
        );
    }

    #[test]
    fn slanted_gaps_move_without_changing_their_width() {
        let mut slanted = layout(&[2, 2]);
        slanted.set_slant([240, 200], Gutter::Rows(0), 6.0);
        slanted.set_slant([240, 200], Gutter::Panels { row: 0, after: 0 }, 12.0);
        let mut doc = page_with(&slanted);
        let was = page(&doc).panels.clone();
        // Beside the left two panels, away from where all four meet.
        let middle = center(&[was[0][2], was[0][3], was[2][0], was[2][1]]);
        apply(
            &mut doc,
            Change::Move,
            middle,
            [middle[0], middle[1] - 12.0],
            None,
        )
        .unwrap();
        doc.validate().unwrap();
        let now = &page(&doc).panels;
        let apart = |p: &[Vec<Point>], a: usize, b: usize| {
            let shape = edges(&p[a]);
            p[b].iter()
                .map(|c| outside(&shape, c[0], c[1]))
                .fold(f64::MAX, f64::min)
        };
        for (a, b) in [(0, 2), (0, 1)] {
            assert!(
                (apart(now, a, b) - apart(&was, a, b)).abs() < 1e-6,
                "{a} {b}"
            );
        }
        assert!(now[0] != was[0] && now[2] != was[2]);
        // Only the panels facing each other across that stretch move.
        assert_eq!([&now[1], &now[3]], [&was[1], &was[3]]);
    }

    #[test]
    fn borders_take_another_width_and_color_with_their_masks() {
        let mut doc = page_with(&layout(&[2, 1]));
        fill(doc.layers.last_mut().unwrap(), [30, 30, 40, 40], RED);
        let (border, color) = (page(&doc).border, page(&doc).color);
        assert_eq!(restyle(&mut doc, border, color, None), Ok(false));
        assert_eq!(restyle(&mut doc, 9.0, [0, 0, 200], None), Ok(true));
        doc.validate().unwrap();
        let mut expected = page_with(&Layout {
            border: 9.0,
            color: [0, 0, 200],
            ..layout(&[2, 1])
        });
        fill(expected.layers.last_mut().unwrap(), [30, 30, 40, 40], RED);
        assert!(doc.layers.last().unwrap().pixels == expected.layers.last().unwrap().pixels);
        for (a, b) in doc.layers.iter().zip(&expected.layers) {
            let [a, b] = [a, b].map(|l| l.mask.as_ref().map(|m| &m.coverage));
            assert!(a.zip(b).is_none_or(|(a, b)| a.equivalent(b, None).unwrap()));
        }
        let error = restyle(&mut doc, 80.0, [0; 3], None).unwrap_err();
        assert!(error.contains("no room"), "{error}");
    }
}
