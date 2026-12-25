//! View-only reference boards in the artwork stack. Saved positions bind to
//! process-local layer identities on load, so folders/reorders carry boards.
//! Display snapshots share image allocations; exports never receive them.
use crate::{
    document::{Document, LayerId, MAX_DEPTH},
    reference_layers::ReferenceLayer,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize)]
pub struct Position {
    pub gap: usize,
    pub depth: u8,
    #[serde(skip)]
    anchor: Option<LayerId>,
    #[serde(skip)]
    parent: Option<LayerId>,
    #[serde(skip)]
    pub bound: bool,
}
impl Position {
    pub fn validate(&self) -> Result<(), String> {
        if self.gap > crate::document::MAX_ENTRIES || self.depth > MAX_DEPTH {
            Err("Invalid reference stack position".into())
        } else {
            Ok(())
        }
    }
    pub fn at(doc: &Document, gap: usize, depth: u8) -> Self {
        let gap = gap.min(doc.layers.len());
        let parent = if depth > 0 {
            (gap..doc.layers.len())
                .find(|&i| doc.layers[i].folder && doc.layers[i].depth + 1 == depth)
        } else {
            None
        };
        Self {
            gap,
            depth: parent.map_or(0, |_| depth),
            anchor: doc.layers.get(gap).map(|l| l.id),
            parent: parent.map(|i| doc.layers[i].id),
            bound: true,
        }
    }
    pub fn resolved(&self, doc: &Document) -> (usize, u8, Option<usize>) {
        let mut gap = self
            .anchor
            .and_then(|id| doc.layers.iter().position(|l| l.id == id))
            .unwrap_or_else(|| self.gap.min(doc.layers.len()));
        if self.anchor.is_none() && self.bound {
            gap = doc.layers.len();
        }
        let parent = self
            .parent
            .and_then(|id| doc.layers.iter().position(|l| l.id == id && l.folder));
        if let Some(parent) = parent {
            let block = doc.block(parent);
            gap = gap.clamp(block.start, parent);
            let depth = doc.layers[parent].depth + 1;
            (valid_gap(doc, gap, depth), depth, Some(parent))
        } else {
            (valid_gap(doc, gap, 0), 0, None)
        }
    }
}

fn valid_gap(doc: &Document, mut gap: usize, depth: u8) -> usize {
    while let Some(layer) = doc.layers.get(gap) {
        if layer.depth < depth || (layer.depth == depth && !layer.folder) {
            break;
        }
        let index = if layer.depth > depth {
            doc.parent(gap).unwrap_or(gap)
        } else {
            gap
        };
        let start = doc.block(index).start;
        if start == gap {
            break;
        }
        gap = start;
    }
    gap
}

pub struct ReferenceDrag(pub u64);

pub struct Sample {
    pub image: Arc<crate::reference_layers::Image>,
    pub center: [f32; 2],
    pub x: [f32; 2],
    pub y: [f32; 2],
    pub bounds: emath::Rect,
    pub flip: bool,
    pub opacity: f32,
}
impl Sample {
    /// The image's pixel under a document point, before any flip.
    fn pixel_at(&self, p: emath::Pos2) -> Option<[usize; 2]> {
        let (dx, dy) = (p.x - self.center[0], p.y - self.center[1]);
        let [w, h] = [self.image.width, self.image.height];
        let x = dx * self.x[0] + dy * self.x[1] + w as f32 / 2.0;
        let y = dx * self.y[0] + dy * self.y[1] + h as f32 / 2.0;
        (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then_some([x as usize, y as usize])
    }
    /// Where the middle of a pixel from `pixel_at` is in the document.
    fn middle_of(&self, [x, y]: [usize; 2]) -> emath::Pos2 {
        let u = x as f32 + 0.5 - self.image.width as f32 / 2.0;
        let v = y as f32 + 0.5 - self.image.height as f32 / 2.0;
        let turned = self.x[0] * self.y[1] - self.x[1] * self.y[0];
        emath::pos2(
            self.center[0] + (self.y[1] * u - self.x[1] * v) / turned,
            self.center[1] + (self.x[0] * v - self.y[0] * u) / turned,
        )
    }
    fn alpha(&self, [x, y]: [usize; 2]) -> u8 {
        let x = if self.flip {
            self.image.width - 1 - x
        } else {
            x
        };
        self.image.rgba[(y * self.image.width + x) * 4 + 3]
    }
}

/// The color of straight RGBA pixels, each counted as much as it covers:
/// None where all of them are see-through.
pub fn covered_average(pixels: impl Iterator<Item = [u8; 4]>) -> Option<[u8; 3]> {
    let mut sum = [0.0f64; 3];
    let mut cover = 0.0;
    for [r, g, b, a] in pixels {
        let a = f64::from(a);
        for (total, c) in sum.iter_mut().zip([r, g, b]) {
            *total += f64::from(c) * a;
        }
        cover += a;
    }
    (cover > 0.0).then(|| sum.map(|v| (v / cover).round().clamp(0.0, 255.0) as u8))
}

pub struct Scene {
    pub images: Vec<Sample>,
    pub key: usize,
}
impl Scene {
    pub fn register_allocations(&self, registry: &mut crate::snapshot_memory::Registry) {
        self.visit_allocations(|id, bytes| registry.add_buffer(id, bytes));
    }
    pub fn visit_allocations(&self, mut visit: impl FnMut(usize, usize)) {
        visit(
            self.images.as_ptr() as usize,
            self.images.capacity() * std::mem::size_of::<Sample>(),
        );
        for sample in &self.images {
            visit(
                sample.image.rgba.as_ptr() as usize,
                sample.image.rgba.capacity(),
            );
        }
    }
    pub fn new(board: &ReferenceLayer) -> Self {
        let images = board
            .placements()
            .enumerate()
            .filter(|(i, p)| *i == 0 || p.visible)
            .map(|(i, p)| {
                let (s, c) = p.rotation.to_radians().sin_cos();
                Sample {
                    image: p.image.clone(),
                    center: p.center,
                    x: [c / p.scale, s / p.scale],
                    y: [-s / p.scale, c / p.scale],
                    bounds: emath::Rect::from_points(&p.corners()),
                    flip: p.flip,
                    opacity: if i == 0 { 1.0 } else { p.opacity },
                }
            })
            .collect();
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        Self {
            images,
            key: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }
    pub fn intersects(&self, area: [usize; 4]) -> bool {
        let rect = emath::Rect::from_min_max(
            emath::pos2(area[0] as f32, area[1] as f32),
            emath::pos2(area[2] as f32, area[3] as f32),
        );
        self.images.iter().any(|i| i.bounds.intersects(rect))
    }
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        self.color_at(emath::pos2(x as f32 + 0.5, y as f32 + 0.5))
    }
    /// The board's average color around a document point: over the square of
    /// the image's own pixels `radius` each way from the one there, each
    /// counted as much as it covers. 0 is the color at the point itself.
    /// None where the board shows nothing.
    pub fn average_at(&self, p: emath::Pos2, radius: usize) -> Option<[u8; 3]> {
        if radius == 0 {
            return covered_average(std::iter::once(self.color_at(p)));
        }
        let under = |shown: bool| {
            self.images
                .iter()
                .rev()
                .filter(|sample| sample.opacity > 0.0)
                .find_map(|sample| {
                    let at = sample.pixel_at(p)?;
                    (!shown || sample.alpha(at) > 0).then_some((sample, at))
                })
        };
        // The topmost image that shows there; else one whose see-through
        // part it is, as its neighbors may show.
        let (sample, [x, y]) = under(true).or_else(|| under(false))?;
        let [w, h] = [sample.image.width, sample.image.height];
        covered_average(
            (y.saturating_sub(radius)..(y + radius + 1).min(h)).flat_map(|y| {
                (x.saturating_sub(radius)..(x + radius + 1).min(w))
                    .map(move |x| self.color_at(sample.middle_of([x, y])))
            }),
        )
    }
    /// The board's color at a document point, which may lie off the canvas.
    pub fn color_at(&self, p: emath::Pos2) -> [u8; 4] {
        let mut out = [0.0_f32; 4];
        for sample in &self.images {
            if !sample.bounds.contains(p) {
                continue;
            }
            let dx = p.x - sample.center[0];
            let dy = p.y - sample.center[1];
            let mut sx = dx * sample.x[0] + dy * sample.x[1] + sample.image.width as f32 / 2.0;
            let sy = dx * sample.y[0] + dy * sample.y[1] + sample.image.height as f32 / 2.0;
            if sx < 0.0
                || sy < 0.0
                || sx >= sample.image.width as f32
                || sy >= sample.image.height as f32
            {
                continue;
            }
            if sample.flip {
                sx = sample.image.width as f32 - sx;
            }
            // Bilinear filtering in premultiplied space avoids colored halos
            // at transparent image edges when scaled or rotated.
            let x = (sx - 0.5).clamp(0.0, (sample.image.width - 1) as f32);
            let y = (sy - 0.5).clamp(0.0, (sample.image.height - 1) as f32);
            let ix = x as usize;
            let iy = y as usize;
            let fx = x - ix as f32;
            let fy = y - iy as f32;
            let mut rgba = [0.0_f32; 4];
            for (px, py, weight) in [
                (ix, iy, (1.0 - fx) * (1.0 - fy)),
                ((ix + 1).min(sample.image.width - 1), iy, fx * (1.0 - fy)),
                (ix, (iy + 1).min(sample.image.height - 1), (1.0 - fx) * fy),
                (
                    (ix + 1).min(sample.image.width - 1),
                    (iy + 1).min(sample.image.height - 1),
                    fx * fy,
                ),
            ] {
                let pixel = &sample.image.rgba[(py * sample.image.width + px) * 4..][..4];
                let a = pixel[3] as f32 / 255.0 * weight;
                for c in 0..3 {
                    rgba[c] += pixel[c] as f32 * a;
                }
                rgba[3] += a;
            }
            let a = rgba[3] * sample.opacity;
            for c in 0..3 {
                out[c] = out[c] * (1.0 - a) + rgba[c] * sample.opacity;
            }
            out[3] = out[3] * (1.0 - a) + a;
        }
        if out[3] == 0.0 {
            [0; 4]
        } else {
            [
                (out[0] / out[3]).round() as u8,
                (out[1] / out[3]).round() as u8,
                (out[2] / out[3]).round() as u8,
                (out[3] * 255.0).round() as u8,
            ]
        }
    }
}
