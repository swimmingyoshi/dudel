//! Wetness: where the canvas is still wet, and what happens there. Wet
//! brushes leave water with their paint. While painting, a wet dab blends
//! into paint that is still wet under it (wet-on-wet) and stays crisp on dry
//! paper (wet-on-dry). After the stroke, wet areas keep spreading and dry out
//! over a few seconds.
//!
//! Only wet 32 px tiles are stored and processed, so a dry canvas costs
//! nothing and a drying stroke costs in proportion to its wet area. This is
//! stage three of the canvas material plan.
use crate::{document::Document, document::LayerId};
use std::{collections::HashMap, sync::Arc};

pub const TILE: usize = 32;
/// Simulation steps per second while paint dries.
pub const RATE: f32 = 30.0;
/// Seconds for full water to dry on paper of middling absorbency.
const DRY_SECONDS: f32 = 3.0;
/// Below this a pixel counts as dry.
const DRY: f32 = 0.01;

/// When wet paint dries. Saved with the project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drying {
    /// Over a few seconds, by the paper's absorbency, while nothing else is
    /// being done.
    #[default]
    Time,
    /// Only after strokes: each finished stroke dries the paint by a share,
    /// so a fully wet wash stays wet through this many more strokes.
    Strokes(u8),
    /// Not at all, until Dry now.
    Hold,
}

impl Drying {
    /// The most strokes paint can stay wet for.
    pub const MOST_STROKES: u8 = 20;
    pub fn is_time(&self) -> bool {
        *self == Self::Time
    }
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Strokes(n) if !(1..=Self::MOST_STROKES).contains(n) => Err(format!(
                "Paint stays wet for 1 to {} strokes",
                Self::MOST_STROKES
            )),
            _ => Ok(()),
        }
    }
    /// Drying steps one finished stroke allows, on this paper: a full
    /// wash's drying shared over the stroke that laid it and `n` more.
    pub fn steps_per_stroke(&self, paper: Option<crate::paper::Paper>) -> f32 {
        match self {
            Self::Strokes(n) => steps_to_dry(paper) / (f32::from(*n) + 1.0),
            _ => 0.0,
        }
    }
}

/// Wet tiles by tile column and row, each 32 x 32 water values.
type Tiles = HashMap<(u32, u32), Box<[f32]>>;
/// One tile's drying result: its new pixels, its water, whether any water
/// is left, and whether any pixel changed.
type TileStep = (Vec<[u8; 4]>, Box<[f32]>, bool, bool);

/// Everything one drying step reads, copied cheaply (pixels and water are
/// shared until written), so the step can be worked out on another thread.
pub struct Inputs {
    width: usize,
    height: usize,
    evaporation: f32,
    mobility: f32,
    along: (f32, f32),
    layers: Vec<LayerInputs>,
}

/// One wet layer's part of a drying step.
struct LayerInputs {
    layer: LayerId,
    pixels: crate::pixels::Pixels,
    tiles: Arc<Tiles>,
    alpha_locked: bool,
    flow: (f32, f32),
    pigment: bool,
}

/// One drying step worked out from `Inputs`, not yet written: for each wet
/// layer, its tiles and what each became.
pub struct Plan {
    layers: Vec<LayerPlan>,
}

/// A wet layer's part of a `Plan`: its tiles and what each became.
type LayerPlan = (LayerId, Vec<(u32, u32)>, Vec<TileStep>);

/// Water per pixel (0 to 1), in sparse tiles for each wet layer. Several
/// layers can be wet at once, each drying on its own. Cloning shares the
/// tiles until one copy changes.
#[derive(Clone, Default)]
pub struct Field {
    layers: Vec<(LayerId, Arc<Tiles>)>,
    /// The layer water was last added to.
    last: Option<LayerId>,
}

impl Field {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }
    pub fn clear(&mut self) {
        self.layers.clear();
        self.last = None;
    }
    /// The layer most recently made wet, if it still is.
    pub fn layer(&self) -> Option<LayerId> {
        self.last
            .filter(|id| self.layers.iter().any(|(l, _)| l == id))
    }
    /// Every wet layer.
    pub fn layers(&self) -> impl Iterator<Item = LayerId> + '_ {
        self.layers.iter().map(|(id, _)| *id)
    }
    /// Wet tiles over all layers.
    pub fn tile_count(&self) -> usize {
        self.layers.iter().map(|(_, t)| t.len()).sum()
    }
    fn tiles(&self, layer: LayerId) -> Option<&Arc<Tiles>> {
        self.layers
            .iter()
            .find(|(id, _)| *id == layer)
            .map(|(_, t)| t)
    }
    /// Water at a pixel: the wettest layer's.
    #[cfg(any(test, feature = "testing"))]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.layers
            .iter()
            .filter_map(|(_, tiles)| {
                tiles
                    .get(&((x / TILE) as u32, (y / TILE) as u32))
                    .map(|tile| tile[(y % TILE) * TILE + x % TILE])
            })
            .fold(0.0, f32::max)
    }
    /// Water along row `y` from `left`, on `layer`.
    pub fn read_row(&self, layer: LayerId, y: usize, left: usize, out: &mut [f32]) {
        out.fill(0.0);
        let Some(tiles) = self.tiles(layer) else {
            return;
        };
        let mut at = 0;
        while at < out.len() {
            let x = left + at;
            let count = (TILE - x % TILE).min(out.len() - at);
            if let Some(tile) = tiles.get(&((x / TILE) as u32, (y / TILE) as u32)) {
                let offset = (y % TILE) * TILE + x % TILE;
                out[at..at + count].copy_from_slice(&tile[offset..offset + count]);
            }
            at += count;
        }
    }
    /// Add water to `layer` along row `y` from `left`. Other wet layers
    /// stay wet.
    pub fn add_row(&mut self, layer: LayerId, y: usize, left: usize, water: &[f32]) {
        if water.iter().all(|w| *w <= 0.0) {
            return;
        }
        self.last = Some(layer);
        let index = match self.layers.iter().position(|(id, _)| *id == layer) {
            Some(index) => index,
            None => {
                self.layers.push((layer, Default::default()));
                self.layers.len() - 1
            }
        };
        let tiles = Arc::make_mut(&mut self.layers[index].1);
        let mut at = 0;
        while at < water.len() {
            let x = left + at;
            let count = (TILE - x % TILE).min(water.len() - at);
            let span = &water[at..at + count];
            if span.iter().any(|w| *w > 0.0) {
                let tile = tiles
                    .entry(((x / TILE) as u32, (y / TILE) as u32))
                    .or_insert_with(|| vec![0.0; TILE * TILE].into_boxed_slice());
                let offset = (y % TILE) * TILE + x % TILE;
                for (cell, add) in tile[offset..offset + count].iter_mut().zip(span) {
                    *cell = (*cell + add.max(0.0)).min(1.0);
                }
            }
            at += count;
        }
    }
}

/// One drying step: paint spreads between wet neighbors, water spreads a
/// little and evaporates. Returns the changed area, or None once dry.
pub fn dry_step(doc: &mut Document) -> Option<[usize; 4]> {
    let inputs = inputs(doc)?;
    let plan = plan(inputs);
    commit(doc, plan)
}

/// What the next drying step needs, or None when nothing is wet. Water on
/// a layer that is gone or cannot take paint dries at once.
pub fn inputs(doc: &mut Document) -> Option<Inputs> {
    if doc.wet.is_empty() {
        return None;
    }
    let (width, height) = (doc.width, doc.height);
    let takes = |doc: &Document, id: LayerId| {
        doc.layers.iter().position(|l| l.id == id).filter(|&i| {
            let layer = &doc.layers[i];
            !layer.folder
                && !layer.locked
                && layer.vector.is_none()
                && layer.text.is_none()
                && layer.model.is_none()
        })
    };
    let gone: Vec<LayerId> = doc
        .wet
        .layers()
        .filter(|id| takes(doc, *id).is_none())
        .collect();
    if !gone.is_empty() {
        doc.wet.layers.retain(|(id, _)| !gone.contains(id));
    }
    if doc.wet.is_empty() {
        doc.wet.clear();
        return None;
    }
    let paper = doc.paper;
    let absorbency = paper.map_or(0.5, |p| p.absorbency);
    // Absorbent paper dries faster and lets paint travel less.
    let evaporation = (0.4 + 1.2 * absorbency) / (DRY_SECONDS * RATE);
    let mobility = 0.24 * (1.0 - 0.5 * absorbency);
    // Fibers carry paint further along their direction.
    let (along_x, along_y) = match paper {
        Some(p) if p.pattern == crate::paper::Pattern::Fibers => {
            let (sin, cos) = p.direction.to_radians().sin_cos();
            (0.6 + 0.8 * cos * cos, 0.6 + 0.8 * sin * sin)
        }
        _ => (1.0, 1.0),
    };
    let layers = doc
        .wet
        .layers
        .iter()
        .filter_map(|(id, tiles)| {
            let index = takes(doc, *id)?;
            let layer = &doc.layers[index];
            // On a watercolor layer, water flowing toward drier parts of a
            // wash carries pigment with it: rims darken as a wash dries, and
            // a sudden rush of fresh water (a large difference) pushes paint
            // into blooms.
            let (carry, push) = layer
                .material
                .as_ref()
                .filter(|m| m.kind() == crate::material::Kind::Watercolor)
                .map_or((0.0, 0.0), |m| {
                    (0.3 * m.settings.edges, 0.3 * m.settings.blooms)
                });
            let pigment = layer.material.as_ref().is_some_and(|m| {
                matches!(
                    m.kind(),
                    crate::material::Kind::Watercolor | crate::material::Kind::Paint
                )
            });
            Some(LayerInputs {
                layer: *id,
                pixels: layer.pixels.clone(),
                tiles: tiles.clone(),
                alpha_locked: layer.alpha_locked,
                flow: (carry, push),
                pigment,
            })
        })
        .collect();
    Some(Inputs {
        width,
        height,
        evaporation,
        mobility,
        along: (along_x, along_y),
        layers,
    })
}

/// Tests: work every tile out in full, to check the quiet shortcut against.
#[cfg(test)]
static FULL_STEPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn full_steps() -> bool {
    #[cfg(test)]
    return FULL_STEPS.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(test))]
    false
}

/// Steps of `RATE` a full wash takes to dry on this paper.
pub fn steps_to_dry(paper: Option<crate::paper::Paper>) -> f32 {
    let absorbency = paper.map_or(0.5, |p| p.absorbency);
    DRY_SECONDS * RATE / (0.4 + 1.2 * absorbency)
}

/// Work out one drying step for every wet layer. Nothing is written;
/// `inputs` is released before returning, so writing the result copies no
/// tile needlessly.
pub fn plan(inputs: Inputs) -> Plan {
    let Inputs {
        width,
        height,
        evaporation,
        mobility,
        along,
        layers,
    } = inputs;
    Plan {
        layers: layers
            .into_iter()
            .map(|layer| {
                let id = layer.layer;
                let (keys, results) =
                    plan_layer(width, height, evaporation, mobility, along, layer);
                (id, keys, results)
            })
            .collect(),
    }
}

fn plan_layer(
    width: usize,
    height: usize,
    evaporation: f32,
    mobility: f32,
    (along_x, along_y): (f32, f32),
    inputs: LayerInputs,
) -> (Vec<(u32, u32)>, Vec<TileStep>) {
    let LayerInputs {
        ref pixels,
        ref tiles,
        alpha_locked,
        flow: (carry, push),
        pigment,
        ..
    } = inputs;
    let keys: Vec<(u32, u32)> = tiles.keys().copied().collect();
    // Every tile is computed from the state before the step, then written.
    let step = |key: (u32, u32)| -> TileStep {
        let (left, top) = (key.0 as usize * TILE, key.1 as usize * TILE);
        let (right, bottom) = ((left + TILE).min(width), (top + TILE).min(height));
        // The tile with a one-pixel border, premultiplied.
        let (bl, bt) = (left.saturating_sub(1), top.saturating_sub(1));
        let (br, bb) = ((right + 1).min(width), (bottom + 1).min(height));
        let (bw, bh) = (br - bl, bb - bt);
        let bytes = pixels.region(width, [bl, bt, br, bb]);
        // Premultiplied once; every pixel is read up to five times.
        let lifted: Vec<[f32; 4]> = bytes
            .chunks_exact(4)
            .map(|p| {
                let a = f32::from(p[3]) / 255.0;
                [
                    f32::from(p[0]) * a,
                    f32::from(p[1]) * a,
                    f32::from(p[2]) * a,
                    f32::from(p[3]),
                ]
            })
            .collect();
        debug_assert_eq!(lifted.len(), bw * bh);
        let around = |x: usize, y: usize| lifted[(y - bt) * bw + (x - bl)];
        // Water over the same bordered area: a few tile lookups per row
        // instead of one per neighbor.
        let mut damp = vec![0.0f32; bw * bh];
        for y in bt..bb {
            let mut x = bl;
            while x < br {
                let count = (TILE - x % TILE).min(br - x);
                if let Some(t) = tiles.get(&((x / TILE) as u32, (y / TILE) as u32)) {
                    let from = (y % TILE) * TILE + x % TILE;
                    let to = (y - bt) * bw + (x - bl);
                    damp[to..to + count].copy_from_slice(&t[from..from + count]);
                }
                x += count;
            }
        }
        let tile = &tiles[&key];
        // Paint the same everywhere here and in the border has nowhere to
        // move: only the water changes. On a watercolor layer the water must
        // be even too, as its flow carries paint. The middle of a flat wash,
        // and water on bare paper, take this way.
        let quiet = !full_steps() && {
            let first = &bytes[..4];
            bytes.chunks_exact(4).all(|p| p == first)
                && ((carry == 0.0 && push == 0.0) || damp.iter().all(|w| *w == damp[0]))
        };
        let mut out = Vec::with_capacity((right - left) * (bottom - top));
        let mut water = vec![0.0f32; TILE * TILE].into_boxed_slice();
        let mut wet = false;
        let mut changed = false;
        for y in top..bottom {
            for x in left..right {
                let w = tile[(y - top) * TILE + (x - left)];
                let here = around(x, y);
                let mut moved = [0.0f32; 4];
                // Paint arriving from each neighbor, for mixing as pigment.
                let mut arrivals = [[0.0f32; 4]; 8];
                let mut arrived = 0;
                let mut water_flow = 0.0;
                for (dx, dy, weight) in [
                    (-1i64, 0i64, along_x),
                    (1, 0, along_x),
                    (0, -1, along_y),
                    (0, 1, along_y),
                ] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        continue;
                    }
                    let wn = damp[(ny as usize - bt) * bw + (nx as usize - bl)];
                    if quiet {
                        water_flow += 0.04 * weight * (wn - w);
                        continue;
                    }
                    // Paint moves only where both sides are wet, the same
                    // amount each way, so none is made or lost.
                    let rate = mobility * weight * w.min(wn);
                    if rate > 0.0 {
                        let there = around(nx as usize, ny as usize);
                        for c in 0..4 {
                            moved[c] += rate * (there[c] - here[c]);
                        }
                        arrivals[arrived] = there.map(|v| v * rate);
                        arrived += 1;
                        // Carried by the flow: out to a drier wet neighbor,
                        // in from a wetter one. Each pair computes the same
                        // amount from both sides, so paint is conserved.
                        let gap = w - wn;
                        // Capped so a pixel never sends out more than half
                        // its paint in one step, and to what the receiver
                        // has room for (shared by its four neighbors): paint
                        // past full coverage would be lost, thinning paint
                        // under a wash until the canvas showed as a pale rim.
                        let (from, receiver) = if gap > 0.0 {
                            (&here, &there)
                        } else {
                            (&there, &here)
                        };
                        let mut flow = (weight * gap.abs() * (carry + push * gap.abs())).min(0.12);
                        let room = (255.0 - receiver[3]).max(0.0) / 4.0;
                        if flow * from[3] > room {
                            flow = room / from[3];
                        }
                        if flow > 0.0 {
                            let sign = if gap > 0.0 { -1.0 } else { 1.0 };
                            for c in 0..4 {
                                moved[c] += sign * flow * from[c];
                            }
                            if gap < 0.0 {
                                arrivals[arrived] = there.map(|v| v * flow);
                                arrived += 1;
                            }
                        }
                    }
                    water_flow += 0.04 * weight * (wn - w);
                }
                let mut pixel = [0u8; 4];
                let alpha = (here[3] + moved[3]).clamp(0.0, 255.0);
                if quiet {
                    let p = &bytes[((y - bt) * bw + (x - bl)) * 4..][..4];
                    pixel.copy_from_slice(p);
                } else if alpha >= 0.5 {
                    let scale = 255.0 / alpha;
                    for c in 0..3 {
                        pixel[c] = ((here[c] + moved[c]) * scale).round().clamp(0.0, 255.0) as u8;
                    }
                    pixel[3] = alpha.round() as u8;
                    // Different paint running in mixes as pigment does: what
                    // stays here, then each neighbor's paint in turn.
                    let straight = |v: &[f32; 4]| {
                        let a = v[3] / 255.0;
                        [0, 1, 2].map(|c| (v[c] / a).round().clamp(0.0, 255.0) as u8)
                    };
                    let own = (pigment && here[3] >= 0.5).then(|| straight(&here));
                    if let Some(own) = own
                        && arrivals[..arrived].iter().any(|a| {
                            a[3] >= 0.05 && {
                                let theirs = straight(a);
                                (0..3).any(|c| theirs[c].abs_diff(own[c]) > 4)
                            }
                        })
                    {
                        let incoming: f32 = arrivals[..arrived].iter().map(|a| a[3]).sum();
                        let mut held = (alpha - incoming).max(0.0);
                        let mut color = own;
                        for arrival in &arrivals[..arrived] {
                            if arrival[3] < 0.05 {
                                continue;
                            }
                            held += arrival[3];
                            color =
                                crate::pigment::mix(color, straight(arrival), arrival[3] / held);
                        }
                        pixel[..3].copy_from_slice(&color);
                    }
                } else {
                    // Clear: keep the hidden color.
                    let p = &bytes[((y - bt) * bw + (x - bl)) * 4..][..4];
                    pixel = [p[0], p[1], p[2], 0];
                }
                if alpha_locked {
                    pixel[3] = bytes[((y - bt) * bw + (x - bl)) * 4 + 3];
                }
                changed |= pixel[..] != bytes[((y - bt) * bw + (x - bl)) * 4..][..4];
                out.push(pixel);
                let w = (w + water_flow - evaporation).max(0.0);
                let w = if w < DRY { 0.0 } else { w.min(1.0) };
                wet |= w > 0.0;
                water[(y - top) * TILE + (x - left)] = w;
            }
        }
        (out, water, wet, changed)
    };
    // Large wet areas use the worker pool; small ones are not worth the handoff.
    let results: Vec<TileStep> = if keys.len() >= 24 {
        crate::parallel::run(keys.len(), |i| step(keys[i]))
            .into_iter()
            .map(|r| r.expect("a drying tile"))
            .collect()
    } else {
        keys.iter().map(|key| step(*key)).collect()
    };
    (keys, results)
}

/// Write a planned step. The plan must come from this document as it is
/// now: nothing may have changed since its inputs were taken.
pub fn commit(doc: &mut Document, plan: Plan) -> Option<[usize; 4]> {
    commit_tiles(doc, plan, &mut |_| {})
}

/// `commit`, also handing each changed tile to `changed`, so the display
/// can redraw those alone rather than the box around them all.
pub fn commit_tiles(
    doc: &mut Document,
    plan: Plan,
    changed_tile: &mut dyn FnMut([usize; 4]),
) -> Option<[usize; 4]> {
    let (width, height) = (doc.width, doc.height);
    let mut damage: Option<[usize; 4]> = None;
    for (layer, keys, results) in plan.layers {
        let Some(index) = doc.layers.iter().position(|l| l.id == layer) else {
            doc.wet.layers.retain(|(id, _)| *id != layer);
            continue;
        };
        let mut next: HashMap<(u32, u32), Box<[f32]>> = HashMap::with_capacity(keys.len());
        {
            let mut writer = doc.layers[index].pixels.writer();
            for (key, (out, water, wet, changed)) in keys.iter().zip(results) {
                let (left, top) = (key.0 as usize * TILE, key.1 as usize * TILE);
                let (right, bottom) = ((left + TILE).min(width), (top + TILE).min(height));
                if changed {
                    writer.write_region(width, [left, top, right, bottom], out.as_flattened());
                    crate::render_region::include(&mut damage, [left, top, right, bottom]);
                    changed_tile([left, top, right, bottom]);
                }
                if wet {
                    next.insert(*key, water);
                }
            }
        }
        if next.is_empty() {
            doc.wet.layers.retain(|(id, _)| *id != layer);
        } else if let Some(entry) = doc.wet.layers.iter_mut().find(|(id, _)| *id == layer) {
            entry.1 = Arc::new(next);
        }
    }
    if doc.wet.layers.is_empty() {
        doc.wet.clear();
    }
    // Still wet with nothing moved this step is not yet dry.
    damage.or((!doc.wet.is_empty()).then_some([0, 0, 0, 0]))
}

/// Dry completely, for previews: at most ten seconds' worth of steps.
pub fn settle(doc: &mut Document) {
    for _ in 0..(10.0 * RATE) as usize {
        if dry_step(doc).is_none() {
            break;
        }
    }
    doc.wet.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::{Blend, Brush};

    fn wash() -> Brush {
        Brush {
            size: 24.0,
            hardness: 0.9,
            flow: 0.5,
            spacing: 0.1,
            pressure_size: false,
            blend: Blend::Wet,
            wetness: 1.0,
            ..Default::default()
        }
    }

    fn stroke(doc: &mut Document, brush: &Brush, color: [u8; 3], y: f32) {
        let settings = crate::stroke_buffer::Settings {
            target: crate::paint_target::Target::Raster,
            brush: brush.clone(),
            color,
            secondary: color,
            erase: false,
            layer: 0,
            symmetry: Default::default(),
        };
        let mut path = crate::stroke::Stroke::default();
        let mut buffer = crate::stroke_buffer::StrokeBuffer::default();
        for i in 0..=20 {
            let sample = crate::stroke::Sample {
                x: 30.0 + i as f32 * 5.0,
                y,
                pressure: 1.0,
                pressure_known: true,
                ..Default::default()
            };
            let dabs = if i == 20 {
                path.finish(sample, brush)
            } else {
                path.sample(sample, brush)
            };
            for dab in dabs {
                buffer.paint(doc, dab, &settings);
            }
        }
        buffer.finish_tail(doc, &settings);
    }

    /// Total paint on the layer: alpha summed over every pixel.
    fn paint(doc: &Document) -> f64 {
        let (w, h) = (doc.width, doc.height);
        doc.layers[0]
            .pixels
            .region(w, [0, 0, w, h])
            .chunks_exact(4)
            .map(|p| f64::from(p[3]))
            .sum()
    }

    #[test]
    fn wet_strokes_leave_water_that_spreads_paint_and_dries() {
        let mut doc = Document::new(160, 80);
        stroke(&mut doc, &wash(), [200, 30, 30], 34.0);
        assert!(doc.wet.at(80, 34) > 0.9, "the stroke's core is wet");
        assert_eq!(doc.wet.at(80, 5), 0.0);
        // A blue stroke beside it, overlapping a little while both are wet.
        stroke(&mut doc, &wash(), [30, 30, 200], 54.0);
        // In the red just above the blue's edge, blue creeps in as it dries.
        let blue = |doc: &Document| doc.layers[0].pixels.rgba(40 * 160 + 80)[2];
        let before = (blue(&doc), paint(&doc));
        let mut steps = 0;
        while dry_step(&mut doc).is_some() {
            steps += 1;
            assert!(steps < 600, "drying ends");
        }
        assert!(doc.wet.is_empty());
        assert!(steps > 30, "drying takes a while: {steps}");
        assert!(
            blue(&doc) > before.0 + 5,
            "{} then {}",
            before.0,
            blue(&doc)
        );
        // Spreading moves paint; it does not make or lose it (within rounding).
        let after = paint(&doc);
        assert!(
            (after - before.1).abs() / before.1 < 0.02,
            "{} {after}",
            before.1
        );
        // Far from the stroke nothing changed.
        assert_eq!(doc.layers[0].pixels.rgba(5 * 160 + 80)[3], 0);
    }

    #[test]
    fn wet_on_wet_blends_and_wet_on_dry_stays_crisp() {
        // Blue over red: while the red is wet the overlap mixes more red in.
        let overlap = |dry_first: bool| {
            let mut doc = Document::new(160, 80);
            stroke(&mut doc, &wash(), [200, 30, 30], 34.0);
            if dry_first {
                settle(&mut doc);
            }
            let light = Brush {
                flow: 0.15,
                ..wash()
            };
            stroke(&mut doc, &light, [30, 30, 200], 52.0);
            // Just inside the blue stroke's upper edge, over red's lower edge.
            doc.layers[0].pixels.rgba(42 * 160 + 80)
        };
        let (wet, dry) = (overlap(false), overlap(true));
        assert_ne!(wet, dry, "wet paint underneath changes the result");
        // A plain brush leaves no water.
        let mut doc = Document::new(160, 80);
        stroke(&mut doc, &Brush::default(), [0, 0, 0], 40.0);
        assert!(doc.wet.is_empty());
    }

    #[test]
    fn water_follows_one_layer_and_locked_layers_do_not_dry() {
        let mut doc = Document::new(160, 80);
        stroke(&mut doc, &wash(), [200, 30, 30], 40.0);
        assert!(!doc.wet.is_empty());
        doc.layers[0].locked = true;
        let before = doc.layers[0].pixels.clone();
        assert!(dry_step(&mut doc).is_none());
        assert!(doc.wet.is_empty() && doc.layers[0].pixels == before);
        // Saved documents carry no water.
        let mut doc = Document::new(64, 64);
        stroke(&mut doc, &wash(), [200, 30, 30], 30.0);
        let json = serde_json::to_string(&doc).unwrap();
        assert!(!json.contains("wet"));
    }

    #[test]
    fn several_layers_stay_wet_and_dry_together() {
        let mut doc = Document::new(64, 64);
        doc.add_layer();
        let (a, b) = (doc.layers[0].id, doc.layers[1].id);
        for y in 0..20 {
            doc.wet.add_row(a, y, 0, &[1.0; 20]);
        }
        // Wetting another layer leaves the first wet.
        for y in 30..50 {
            doc.wet.add_row(b, y, 30, &[1.0; 20]);
        }
        assert_eq!(doc.wet.layers().count(), 2);
        assert!(doc.wet.at(5, 5) > 0.5 && doc.wet.at(40, 40) > 0.5);
        assert!(dry_step(&mut doc).is_some());
        assert_eq!(doc.wet.layers().count(), 2, "both dry at once");
        settle(&mut doc);
        assert!(doc.wet.is_empty());
    }

    #[test]
    fn the_drying_mode_is_saved_with_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drying.dudel");
        let mut doc = Document::new(8, 8);
        assert!(doc.drying.is_time());
        crate::storage::save_project(&path, &doc).unwrap();
        assert!(
            crate::storage::load_project(&path)
                .unwrap()
                .drying
                .is_time()
        );
        for drying in [Drying::Strokes(4), Drying::Hold] {
            let (changed, outcome) = crate::document_edits::Edit::Drying(drying)
                .prepare(&doc)
                .unwrap();
            assert!(outcome.changed);
            doc = changed;
            crate::storage::save_project(&path, &doc).unwrap();
            assert_eq!(crate::storage::load_project(&path).unwrap().drying, drying);
        }
        for bad in [
            Drying::Strokes(0),
            Drying::Strokes(Drying::MOST_STROKES + 1),
        ] {
            assert!(
                crate::document_edits::Edit::Drying(bad)
                    .prepare(&doc)
                    .is_err()
            );
        }
    }

    #[test]
    fn a_full_wash_dries_in_the_steps_set_for_it() {
        // More strokes, a smaller share each; together a full drying.
        for paper in [None, Some(crate::paper::Paper::presets()[1].1)] {
            let full = steps_to_dry(paper);
            for n in [1u8, 3, 20] {
                let share = Drying::Strokes(n).steps_per_stroke(paper);
                assert!((share * f32::from(n + 1) - full).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn quiet_tiles_dry_exactly_as_worked_out_in_full() {
        use crate::material::{Kind, Material, Settings};
        let washes = |kind: Option<Kind>, paper: bool| {
            let mut doc = Document::new(240, 160);
            doc.layers[0].material = kind.map(|k| Material::new(Settings::new(k)));
            if paper {
                doc.paper = Some(crate::paper::Paper::presets()[1].1);
            }
            // A big flat block of paint, wet, and strokes across it.
            {
                let mut writer = doc.layers[0].pixels.writer();
                for y in 20..140 {
                    for x in 20..220 {
                        writer
                            .rgba_mut(y * 240 + x)
                            .copy_from_slice(&[40, 90, 170, 255]);
                    }
                }
            }
            let id = doc.layers[0].id;
            for y in 10..150 {
                doc.wet.add_row(id, y, 10, &[0.8; 220]);
            }
            let brush = Brush {
                size: 40.0,
                ..wash()
            };
            stroke(&mut doc, &brush, [200, 30, 30], 60.0);
            doc
        };
        for kind in [None, Some(Kind::Watercolor), Some(Kind::Paint)] {
            for paper in [false, true] {
                let mut quick = washes(kind, paper);
                let mut full = quick.clone();
                for _ in 0..40 {
                    dry_step(&mut quick);
                }
                FULL_STEPS.store(true, std::sync::atomic::Ordering::Relaxed);
                for _ in 0..40 {
                    dry_step(&mut full);
                }
                FULL_STEPS.store(false, std::sync::atomic::Ordering::Relaxed);
                let id = quick.layers[0].id;
                assert!(
                    quick.layers[0].pixels.region(240, [0, 0, 240, 160])
                        == full.layers[0].pixels.region(240, [0, 0, 240, 160]),
                    "{kind:?} paper {paper}"
                );
                for y in 0..160 {
                    let (mut a, mut b) = (vec![0.0; 240], vec![0.0; 240]);
                    quick.wet.read_row(id, y, 0, &mut a);
                    full.wet.read_row(id, y, 0, &mut b);
                    assert!(a == b, "water, {kind:?} paper {paper}");
                }
            }
        }
    }
}
