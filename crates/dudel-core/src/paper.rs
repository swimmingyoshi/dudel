//! Canvas paper: a surface with tooth that every brush paints on. A paper
//! is a height field computed from the pixel position, or read from a
//! picture the artist chose (`paper_image`):
//! paint lands on the raised parts first and reaches the valleys only when a
//! dab delivers enough. Light or soft strokes break up into grain; firm
//! strokes cover. This is stage one of the canvas material plan: surface
//! profiles, with no fluid simulation.
use serde::{Deserialize, Serialize};

/// The structure of the surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    /// Irregular bumps, like watercolor paper.
    #[default]
    Grain,
    /// Crossing threads, like canvas.
    Weave,
    /// Long fibers lying one way, like washi.
    Fibers,
    /// Sparse sharp peaks, like pastel paper.
    Tooth,
    /// A picture's heights (`Paper::image`), repeated across the canvas.
    Image,
}
impl Pattern {
    pub const ALL: [Pattern; 4] = [Self::Grain, Self::Weave, Self::Fibers, Self::Tooth];
    pub fn name(self) -> &'static str {
        match self {
            Self::Grain => "Grain",
            Self::Weave => "Weave",
            Self::Fibers => "Fibers",
            Self::Tooth => "Tooth",
            Self::Image => "Image",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub pattern: Pattern,
    /// How deep the valleys are: 0 smooth, 1 very rough.
    pub roughness: f32,
    /// Size of one bump, thread or fiber width, in pixels.
    pub scale: f32,
    /// Which way fibers and threads run, in degrees.
    #[serde(default)]
    pub direction: f32,
    /// How readily the surface draws paint into its valleys: 0 keeps paint
    /// on the peaks, 1 lets even light strokes sink in.
    #[serde(default)]
    pub absorbency: f32,
    /// The heights of an Image paper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::paper_image::PaperImage>,
    /// The texture graph `image` was baked from, kept to open it again.
    /// Painting reads only the image; versions without texture graphs
    /// ignore this and paint the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<crate::texture_graph::KeptGraph>,
}

/// An Image paper's `scale` at which one picture pixel covers one canvas
/// pixel: the picture is drawn `scale / IMAGE_SCALE` times its size.
pub const IMAGE_SCALE: f32 = 8.0;

impl Paper {
    /// Built-in papers, by name.
    pub fn presets() -> [(&'static str, Paper); 6] {
        let paper = |pattern, roughness, scale, direction, absorbency| Paper {
            pattern,
            roughness,
            scale,
            direction,
            absorbency,
            image: None,
            graph: None,
        };
        [
            ("Hot-pressed", paper(Pattern::Grain, 0.2, 3.0, 0.0, 0.4)),
            ("Cold-pressed", paper(Pattern::Grain, 0.5, 6.0, 0.0, 0.5)),
            ("Rough", paper(Pattern::Grain, 0.85, 10.0, 0.0, 0.6)),
            ("Canvas", paper(Pattern::Weave, 0.55, 5.0, 0.0, 0.1)),
            ("Washi", paper(Pattern::Fibers, 0.45, 4.0, 20.0, 0.9)),
            ("Pastel paper", paper(Pattern::Tooth, 0.6, 2.5, 0.0, 0.2)),
        ]
    }
    pub fn validate(&self) -> Result<(), String> {
        let ok = self.roughness.is_finite()
            && (0.0..=1.0).contains(&self.roughness)
            && self.scale.is_finite()
            && (1.0..=128.0).contains(&self.scale)
            && self.direction.is_finite()
            && (-180.0..=180.0).contains(&self.direction)
            && self.absorbency.is_finite()
            && (0.0..=1.0).contains(&self.absorbency)
            && (self.pattern == Pattern::Image) == self.image.is_some()
            && (self.graph.is_none() || self.image.is_some());
        if ok {
            Ok(())
        } else {
            Err("Paper setting outside supported range".into())
        }
    }
    /// A paper made from a picture's heights, at its own size (one picture
    /// pixel to a canvas pixel), moderately rough and absorbent.
    pub fn from_image(image: crate::paper_image::PaperImage) -> Self {
        Paper {
            pattern: Pattern::Image,
            roughness: 0.6,
            scale: IMAGE_SCALE,
            direction: 0.0,
            absorbency: 0.4,
            image: Some(image),
            graph: None,
        }
    }
    /// The preset this paper matches, if any.
    pub fn preset_name(&self) -> Option<&'static str> {
        Self::presets()
            .into_iter()
            .find(|(_, paper)| paper == self)
            .map(|(name, _)| name)
    }
    /// Surface height at a pixel: 0 the deepest valley, 1 a peak.
    pub fn height(&self, x: usize, y: usize) -> f32 {
        self.surface().height(x, y)
    }
    /// The paper ready to be asked about many pixels: its direction worked
    /// out once instead of at every pixel.
    pub fn surface(&self) -> Surface {
        let (sin, cos) = self.direction.to_radians().sin_cos();
        Surface {
            paper: *self,
            sin,
            cos,
        }
    }
    /// Granulation: how much more (above 1) or less paint settles at a
    /// pixel of this `height`, valleys collecting it.
    pub fn pool_at(&self, height: f32, granulation: f32) -> f32 {
        (1.0 + granulation * self.roughness.max(0.3) * (0.5 - height) * 3.0).clamp(0.15, 2.0)
    }
    /// The share of a dab's paint that lands at a pixel of this `height`.
    /// `delivery` is how strongly the dab paints there (0 to 1, its alpha
    /// over the brush's opacity); `response` is the brush's Paper texture
    /// setting.
    pub fn hold_at(&self, height: f32, delivery: f32, response: f32) -> f32 {
        let depth = (1.0 - height) * self.roughness * response;
        if depth <= 0.0 {
            return 1.0;
        }
        // Paint reaches as deep as the dab pushes it, plus what the paper
        // draws in; a soft threshold keeps the grain from aliasing.
        let reach = delivery + self.absorbency * 0.35;
        ((reach - depth) / 0.2 + 0.5).clamp(0.0, 1.0)
    }
}

/// A paper's heights over a canvas, each worked out the first time a dab
/// asks and kept: a wet stroke's dabs overlap so much that every pixel was
/// asked dozens of times. The values are exactly `Surface::height`'s.
pub struct Heights {
    surface: Surface,
    size: [usize; 2],
    columns: usize,
    blocks: Vec<std::sync::OnceLock<Box<[f32]>>>,
}

impl Heights {
    const BLOCK: usize = 64;
    /// Larger canvases work heights out each time instead (64 MiB at most).
    const MOST_PIXELS: usize = 16 * 1024 * 1024;

    /// The heights of `paper` over a canvas this size, shared with any
    /// earlier caller asking for the same; None for very large canvases.
    pub fn of(paper: Paper, size: [usize; 2]) -> Option<std::sync::Arc<Heights>> {
        use std::sync::{Arc, Mutex};
        static RECENT: Mutex<Vec<Arc<Heights>>> = Mutex::new(Vec::new());
        if size[0] * size[1] > Self::MOST_PIXELS {
            return None;
        }
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(index) = recent
            .iter()
            .position(|h| h.surface.paper == paper && h.size == size)
        {
            let found = recent.remove(index);
            recent.push(found.clone());
            return Some(found);
        }
        let columns = size[0].div_ceil(Self::BLOCK);
        let heights = Arc::new(Heights {
            surface: paper.surface(),
            size,
            columns,
            blocks: (0..columns * size[1].div_ceil(Self::BLOCK))
                .map(|_| std::sync::OnceLock::new())
                .collect(),
        });
        // A few papers: the canvas's and the dry media layers' own.
        if recent.len() >= 3 {
            recent.remove(0);
        }
        recent.push(heights.clone());
        Some(heights)
    }

    /// How high the paper stands at a pixel on the canvas.
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        if x >= self.size[0] || y >= self.size[1] {
            return self.surface.height(x, y);
        }
        let (bx, by) = (x / Self::BLOCK, y / Self::BLOCK);
        let block = &self.blocks[by * self.columns + bx];
        let block = block.get_or_init(|| {
            let (left, top) = (bx * Self::BLOCK, by * Self::BLOCK);
            let mut values = vec![0.0; Self::BLOCK * Self::BLOCK].into_boxed_slice();
            for (i, value) in values.iter_mut().enumerate() {
                let (px, py) = (left + i % Self::BLOCK, top + i / Self::BLOCK);
                if px < self.size[0] && py < self.size[1] {
                    *value = self.surface.height(px, py);
                }
            }
            values
        });
        block[(y % Self::BLOCK) * Self::BLOCK + x % Self::BLOCK]
    }
}

/// A paper with its direction worked out (`Paper::surface`).
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub paper: Paper,
    sin: f32,
    cos: f32,
}

impl Surface {
    /// How high the paper stands at a pixel: 0 a valley, 1 a peak.
    pub fn height(&self, x: usize, y: usize) -> f32 {
        let Self { paper, sin, cos } = *self;
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        // Along and across the paper's direction, in bumps.
        let u = (x * cos + y * sin) / paper.scale;
        let v = (-x * sin + y * cos) / paper.scale;
        match paper.pattern {
            Pattern::Grain => 0.65 * noise(u, v, 1) + 0.35 * noise(u * 2.3, v * 2.3, 2),
            Pattern::Weave => {
                // Threads alternate over and under; each bulges mid-crossing.
                let (cu, cv) = (u.floor() as i64, v.floor() as i64);
                let (fu, fv) = (u - u.floor(), v - v.floor());
                let bulge = |t: f32| (t * std::f32::consts::PI).sin();
                let thread = if (cu + cv).rem_euclid(2) == 0 {
                    bulge(fv) * (0.6 + 0.4 * bulge(fu))
                } else {
                    bulge(fu) * (0.6 + 0.4 * bulge(fv))
                };
                0.85 * thread + 0.15 * noise(u * 3.0, v * 3.0, 3)
            }
            Pattern::Fibers => 0.7 * noise(u / 9.0, v, 4) + 0.3 * noise(u / 3.0, v * 2.0, 5),
            Pattern::Tooth => {
                // Fine, high-contrast relief: sharp peaks and pits.
                let n = 0.6 * noise(u, v, 6) + 0.4 * noise(u * 2.7, v * 2.7, 7);
                (n - 0.5) * 2.4 + 0.5
            }
            Pattern::Image => paper
                .image
                .map_or(0.5, |image| image.sample(u * IMAGE_SCALE, v * IMAGE_SCALE)),
        }
        .clamp(0.0, 1.0)
    }
}

/// Smooth value noise in 0..=1.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let lattice = |ix: i64, iy: i64| {
        let mut h = (ix as u32).wrapping_mul(0x9E37_79B1)
            ^ (iy as u32).wrapping_mul(0x85EB_CA77)
            ^ seed.wrapping_mul(0xC2B2_AE3D);
        h ^= h >> 16;
        h = h.wrapping_mul(0x7FEB_352D);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846C_A68B);
        h ^= h >> 16;
        (h & 0xFFFF) as f32 / 65535.0
    };
    let (ix, iy) = (x.floor(), y.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (ease(x - ix), ease(y - iy));
    let (ix, iy) = (ix as i64, iy as i64);
    let top = lattice(ix, iy) + (lattice(ix + 1, iy) - lattice(ix, iy)) * tx;
    let bottom = lattice(ix, iy + 1) + (lattice(ix + 1, iy + 1) - lattice(ix, iy + 1)) * tx;
    top + (bottom - top) * ty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    fn coverage(paper: Option<Paper>, brush: &crate::brush::Brush) -> (usize, usize) {
        let mut doc = Document::new(160, 60);
        doc.paper = paper;
        let settings = crate::stroke_buffer::Settings {
            target: crate::paint_target::Target::Raster,
            brush: brush.clone(),
            color: [0, 0, 0],
            secondary: [0, 0, 0],
            erase: false,
            layer: 0,
            symmetry: Default::default(),
        };
        let mut stroke = crate::stroke::Stroke::default();
        let mut buffer = crate::stroke_buffer::StrokeBuffer::default();
        for i in 0..=20 {
            let sample = crate::stroke::Sample {
                x: 20.0 + i as f32 * 6.0,
                y: 30.0,
                pressure: 1.0,
                pressure_known: true,
                ..Default::default()
            };
            let dabs = if i == 20 {
                stroke.finish(sample, brush)
            } else {
                stroke.sample(sample, brush)
            };
            for dab in dabs {
                buffer.paint(&mut doc, dab, &settings);
            }
        }
        buffer.finish_tail(&mut doc, &settings);
        // Pixels in the stroke's core band that got paint, and that are solid.
        let mut painted = 0;
        let mut solid = 0;
        for y in 26..34 {
            for x in 30..130 {
                let a = doc.layers[0].pixels.rgba(y * 160 + x)[3];
                painted += usize::from(a > 0);
                solid += usize::from(a > 200);
            }
        }
        (painted, solid)
    }

    #[test]
    fn heights_are_repeatable_in_range_and_differ_by_pattern() {
        for (name, paper) in Paper::presets() {
            paper.validate().unwrap();
            assert_eq!(paper.preset_name(), Some(name));
            let heights: Vec<f32> = (0..400)
                .map(|i| paper.height(i % 20 * 3, i / 20 * 3))
                .collect();
            assert!(heights.iter().all(|h| (0.0..=1.0).contains(h)), "{name}");
            let (low, high) = heights
                .iter()
                .fold((1.0f32, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!(high - low > 0.4, "{name} has relief: {low}..{high}");
            assert_eq!(paper.height(7, 9), paper.height(7, 9));
        }
        let bad = Paper {
            scale: 0.0,
            ..Paper::presets()[0].1
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn rough_paper_breaks_up_soft_strokes_and_firm_strokes_cover() {
        let rough = Some(Paper::presets()[2].1);
        let soft = crate::brush::Brush {
            size: 16.0,
            hardness: 0.8,
            flow: 0.3,
            spacing: 0.1,
            pressure_size: false,
            ..Default::default()
        };
        let firm = crate::brush::Brush {
            flow: 1.0,
            ..soft.clone()
        };
        let (plain_painted, _) = coverage(None, &soft);
        let (rough_painted, _) = coverage(rough, &soft);
        assert_eq!(plain_painted, 800, "the plain stroke covers its core");
        assert!(
            rough_painted < plain_painted * 9 / 10 && rough_painted > plain_painted / 10,
            "{rough_painted} of {plain_painted}"
        );
        // A firm stroke fills the valleys.
        let (_, firm_solid) = coverage(rough, &firm);
        assert!(firm_solid > 780, "{firm_solid}");
        // A brush that ignores paper paints as on a plain canvas.
        let ignoring = crate::brush::Brush {
            paper_response: 0.0,
            ..soft.clone()
        };
        assert_eq!(coverage(rough, &ignoring), coverage(None, &soft));
        // Absorbent paper lets the same soft stroke sink in further.
        let thirsty = rough.map(|p| Paper {
            absorbency: 1.0,
            ..p
        });
        assert!(coverage(thirsty, &soft).0 > rough_painted);
    }

    #[test]
    fn kept_heights_are_the_papers_own() {
        for (_, paper) in Paper::presets() {
            let surface = paper.surface();
            let heights = Heights::of(paper, [150, 97]).unwrap();
            for (x, y) in [(0, 0), (63, 64), (64, 63), (149, 96), (149, 0), (77, 31)] {
                assert_eq!(heights.at(x, y).to_bits(), surface.height(x, y).to_bits());
            }
            // Outside the canvas: worked out, not a zero from the edge block.
            assert_eq!(
                heights.at(160, 10).to_bits(),
                surface.height(160, 10).to_bits()
            );
            assert!(std::sync::Arc::ptr_eq(
                &heights,
                &Heights::of(paper, [150, 97]).unwrap()
            ));
        }
        assert!(Heights::of(Paper::presets()[0].1, [5000, 5000]).is_none());
    }

    #[test]
    fn paper_is_an_undoable_edit_saved_with_the_project() {
        let paper = Paper::presets()[1].1;
        let source = Document::new(8, 8);
        let (changed, outcome) = crate::document_edits::Edit::Paper(Some(paper))
            .prepare(&source)
            .unwrap();
        assert!(outcome.changed && changed.paper == Some(paper));
        let (_, again) = crate::document_edits::Edit::Paper(Some(paper))
            .prepare(&changed)
            .unwrap();
        assert!(!again.changed);
        assert!(!crate::document::same_snapshot(&source, &changed));
        let bad = Paper {
            roughness: 2.0,
            ..paper
        };
        assert!(
            crate::document_edits::Edit::Paper(Some(bad))
                .prepare(&source)
                .is_err()
        );
        // Project file and package both keep it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paper.dudel");
        crate::storage::save_project(&path, &changed).unwrap();
        assert_eq!(
            crate::storage::load_project(&path).unwrap().paper,
            Some(paper)
        );
        crate::storage::save_project(&path, &source).unwrap();
        assert_eq!(crate::storage::load_project(&path).unwrap().paper, None);
    }
}
