//! Flats: every closed area of a line-art layer filled with its own colour,
//! on a new layer under the lines.
//!
//! Each area enclosed by the lines gets one flat colour. The colours then
//! grow under the lines (and into specks too small to be an area) until
//! they meet, so the flats leave no unpainted seam along any line. The
//! largest area touching the canvas edge is taken to be the background and
//! stays empty; it still claims its half of the lines around it, so the
//! flats stop at the lines' middles there too.
use crate::document::{Document, Layer, LayerId};
use crate::fill::{check_cancel, contains, visit};
use std::sync::atomic::AtomicBool;

/// Line pixels at least this opaque are walls between areas.
pub const WALL_ALPHA: u8 = 128;
/// Areas smaller than this many pixels are specks: the flats around them
/// grow over them instead of giving them a colour of their own.
pub const MIN_AREA: usize = 9;
pub const ANIMATION_BLOCKER: &str =
    "In an animation, put the line art inside a frame folder to make flats under it";
pub const VISIBLE_ANIMATION_BLOCKER: &str =
    "In an animation, make flats from the line art layer itself";

/// Where flats read their lines from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Lines {
    /// The selected layer: its opaque pixels are the lines.
    #[default]
    Layer,
    /// Everything shown: whatever looks dark over white paper is a line, so
    /// white paper, light colors and earlier flats don't count.
    Visible,
}

const NONE: u32 = u32::MAX;

/// The area each pixel belongs to after the flats meet under the lines,
/// numbered from 0, and how many areas there are. `background` is the area
/// left empty, if one touches the edge.
pub struct Areas {
    pub labels: Vec<u32>,
    pub count: u32,
    pub background: Option<u32>,
}

/// Divide the canvas into areas from line coverage (`alpha`, one byte per
/// pixel). `close_gap` closes breaks in the lines up to that many pixels.
/// With `selected` (coverage, one byte per pixel), unselected pixels are
/// walls, and an area touching them counts as touching the edge.
pub fn areas(
    alpha: &[u8],
    [width, height]: [usize; 2],
    close_gap: u8,
    selected: Option<&[u8]>,
    cancel: Option<&AtomicBool>,
) -> Result<Areas, String> {
    let total = width * height;
    if selected.is_some_and(|s| s.len() != total) {
        return Err("Flats need the selection of the whole canvas".into());
    }
    let outside = |at: usize| selected.is_some_and(|s| s[at] == 0);
    if alpha.len() != total || total == 0 {
        return Err("Flats need the line coverage of the whole canvas".into());
    }
    if close_gap > 8 {
        return Err("Unsupported flats gap closing".into());
    }
    let mut open = vec![0u64; total.div_ceil(64)];
    for (index, &a) in alpha.iter().enumerate() {
        if a < WALL_ALPHA && !outside(index) {
            visit(&mut open, index);
        }
    }
    if close_gap > 0 {
        let radius = usize::from(close_gap);
        open = crate::fill::morphology(&open, width, height, radius, false, cancel)?;
        open = crate::fill::morphology(&open, width, height, radius, true, cancel)?;
    }
    // Label the open areas, four-connected.
    let mut labels = vec![NONE; total];
    let mut sizes: Vec<usize> = Vec::new();
    let mut edge: Vec<bool> = Vec::new();
    let mut stack = Vec::new();
    for start in 0..total {
        if start & 4095 == 0 {
            check_cancel(cancel)?;
        }
        if labels[start] != NONE || !contains(&open, start) {
            continue;
        }
        let label = sizes.len() as u32;
        let (mut size, mut touches) = (0, false);
        labels[start] = label;
        stack.push(start);
        while let Some(at) = stack.pop() {
            size += 1;
            let (x, y) = (at % width, at / width);
            touches |= x == 0 || y == 0 || x + 1 == width || y + 1 == height;
            touches |= neighbours(at, width, height).any(&outside);
            for next in neighbours(at, width, height) {
                if labels[next] == NONE && contains(&open, next) {
                    labels[next] = label;
                    stack.push(next);
                }
            }
        }
        sizes.push(size);
        edge.push(touches);
    }
    // Specks become part of whatever grows over them.
    let mut renumber = vec![NONE; sizes.len()];
    let mut count = 0u32;
    for (old, &size) in sizes.iter().enumerate() {
        if size >= MIN_AREA {
            renumber[old] = count;
            count += 1;
        }
    }
    let background = (0..sizes.len())
        .filter(|&old| edge[old] && renumber[old] != NONE)
        .max_by_key(|&old| (sizes[old], std::cmp::Reverse(old)))
        .map(|old| renumber[old]);
    for label in labels.iter_mut() {
        if *label != NONE {
            *label = renumber[*label as usize];
        }
    }
    check_cancel(cancel)?;
    // Grow every area at once, one ring per step, until they meet.
    let mut frontier: Vec<usize> = (0..total)
        .filter(|&at| {
            labels[at] != NONE && neighbours(at, width, height).any(|next| labels[next] == NONE)
        })
        .collect();
    let mut next_ring = Vec::new();
    while !frontier.is_empty() {
        check_cancel(cancel)?;
        // Painted areas claim a line first where they tie with the
        // background, so a thin line never shows an empty seam.
        if let Some(background) = background {
            let (mut painted, behind): (Vec<usize>, Vec<usize>) =
                frontier.iter().partition(|&&at| labels[at] != background);
            painted.extend(behind);
            frontier = painted;
        }
        for &at in &frontier {
            let label = labels[at];
            for next in neighbours(at, width, height) {
                if labels[next] == NONE {
                    labels[next] = label;
                    next_ring.push(next);
                }
            }
        }
        std::mem::swap(&mut frontier, &mut next_ring);
        next_ring.clear();
    }
    Ok(Areas {
        labels,
        count,
        background,
    })
}

/// The lowest shown raster layer with a line on it: a pixel at least half
/// opaque that looks dark.
fn lowest_lines(doc: &Document) -> Option<usize> {
    (0..doc.layers.len()).find(|&index| {
        let layer = &doc.layers[index];
        if layer.folder
            || layer.adjustment.is_some()
            || layer.display_reference.is_some()
            || !doc.shown(index)
        {
            return false;
        }
        let mut dark = false;
        let [width, height] = [doc.width, doc.height];
        layer
            .pixels
            .visit_nonzero(width, height, [0, 0, width, height], |_, _, p| {
                let light =
                    0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
                dark |= p[3] >= WALL_ALPHA && light < 128.0;
            });
        dark
    })
}

/// How dark everything shown looks over white paper, one byte per pixel:
/// lines on any layer, panel borders included. Reference images are left
/// out.
fn darkness(doc: &Document, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, String> {
    let mut shown = doc.clone();
    shown.layers.retain(|l| l.display_reference.is_none());
    shown.selection = None;
    shown.selection_mask = None;
    let [width, height] = [doc.width, doc.height];
    let rgba =
        shown.composite_bounds_checked([0, 0, width, height], true, || check_cancel(cancel))?;
    Ok(rgba
        .chunks_exact(4)
        .map(|p| {
            let a = f32::from(p[3]) / 255.0;
            let over_white = |c: u8| f32::from(c) * a + 255.0 * (1.0 - a);
            let light =
                0.299 * over_white(p[0]) + 0.587 * over_white(p[1]) + 0.114 * over_white(p[2]);
            (255.0 - light).round().clamp(0.0, 255.0) as u8
        })
        .collect())
}

fn neighbours(at: usize, width: usize, height: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (at % width, at / width);
    [
        (x > 0).then(|| at - 1),
        (x + 1 < width).then_some(at + 1),
        (y > 0).then(|| at - width),
        (y + 1 < height).then_some(at + width),
    ]
    .into_iter()
    .flatten()
}

/// A colour for area `n`: hues a golden angle apart, light and soft, so
/// neighbouring flats are easy to tell apart and the line art stays legible.
pub fn color(n: u32) -> [u8; 3] {
    let hue = (f64::from(n) * 0.618_033_988_75).fract() * 6.0;
    let saturation = [0.42, 0.58, 0.32][n as usize % 3];
    let value = [0.93, 0.85, 0.97][(n as usize / 3) % 3];
    let c = value * saturation;
    let x = c * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = value - c;
    [r, g, b].map(|v| ((v + m) * 255.0).round() as u8)
}

/// Whether a layer holds flats: they are known by the name they are made
/// with, numbered or not.
pub fn is_flats(layer: &Layer) -> bool {
    !layer.folder && layer.name.starts_with("Flats")
}

/// Give the flat at `to` the color of the flat at `from`, on the selected
/// layer, so that the two read as one.
pub fn merge(
    doc: &mut Document,
    from: [usize; 2],
    to: [usize; 2],
    cancel: Option<&AtomicBool>,
) -> Result<bool, String> {
    let inside = |p: [usize; 2]| p[0] < doc.width && p[1] < doc.height;
    if !inside(from) || !inside(to) {
        return Ok(false);
    }
    let at = |p: [usize; 2]| doc.layers[doc.active].pixels.rgba(p[1] * doc.width + p[0]);
    let [r, g, b, a] = at(from);
    if a == 0 {
        return Err("Start the drag on a flat, not on an empty area".into());
    }
    if at(to) == [r, g, b, a] {
        return Ok(false);
    }
    doc.fill_request(
        crate::fill::Request {
            point: to,
            color: [r, g, b],
            opacity: 1.0,
            tolerance: 0,
            source: crate::fill::Source::Active,
            options: Default::default(),
        },
        cancel,
    )
}

/// Put a "Flats" layer with identity `id` just under the line-art layer
/// `lines`, and select it. Returns the number of flat colours. Made from
/// visible layers, the flats go under the lowest layer with visible lines
/// instead, since lines below opaque flats would be hidden.
pub fn make(
    doc: &mut Document,
    lines: LayerId,
    id: LayerId,
    close_gap: u8,
    from: Lines,
    cancel: Option<&AtomicBool>,
) -> Result<u32, String> {
    let index = doc
        .layers
        .iter()
        .position(|layer| layer.id == lines)
        .ok_or("The line art layer no longer exists")?;
    if doc.layers.iter().any(|layer| layer.id == id) {
        return Err("Layer identity is already present".into());
    }
    let index = match from {
        Lines::Layer => index,
        Lines::Visible => lowest_lines(doc).ok_or("No lines are visible")?,
    };
    let layer = &doc.layers[index];
    if layer.folder || layer.adjustment.is_some() {
        return Err("Choose a layer with line art on it".into());
    }
    if doc.animation.is_some() && layer.depth == 0 {
        return Err(ANIMATION_BLOCKER.into());
    }
    if doc.animation.is_some() && from == Lines::Visible {
        return Err(VISIBLE_ANIMATION_BLOCKER.into());
    }
    if !doc.has_room(1, 1) {
        return Err("Document layer capacity reached".into());
    }
    let [width, height] = [doc.width, doc.height];
    let alpha = match from {
        Lines::Layer => {
            let mut alpha = vec![0u8; width * height];
            layer
                .pixels
                .visit_nonzero(width, height, [0, 0, width, height], |x, y, pixel| {
                    alpha[y * width + x] = pixel[3];
                });
            alpha
        }
        Lines::Visible => darkness(doc, cancel)?,
    };
    // Inside a selection, only what it covers.
    let selected = (doc.selection.is_some() || doc.selection_mask.is_some()).then(|| {
        (0..width * height)
            .map(|at| {
                let (x, y) = (at % width, at / width);
                if doc.selection.is_some_and(|s| !s.contains(x, y)) {
                    0
                } else {
                    doc.selection_mask.as_ref().map_or(255, |m| m.at(x, y))
                }
            })
            .collect::<Vec<u8>>()
    });
    if selected.as_ref().is_some_and(|s| s.iter().all(|&c| c == 0)) {
        return Err("The selection is empty".into());
    }
    let areas = areas(
        &alpha,
        [width, height],
        close_gap,
        selected.as_deref(),
        cancel,
    )?;
    let painted = areas.count - u32::from(areas.background.is_some());
    if painted == 0 {
        return Err("No closed areas found in the line art".into());
    }
    // Number the painted areas in reading order, skipping the background.
    let palette: Vec<Option<[u8; 3]>> = (0..areas.count)
        .scan(0u32, |next, label| {
            Some(if Some(label) == areas.background {
                None
            } else {
                *next += 1;
                Some(color(*next - 1))
            })
        })
        .collect();
    let mut rgba = vec![0u8; width * height * 4];
    for (at, &label) in areas.labels.iter().enumerate() {
        if at & 65535 == 0 {
            check_cancel(cancel)?;
        }
        let cover = selected.as_ref().map_or(255, |s| s[at]);
        if let Some(Some(rgb)) = palette.get(label as usize).filter(|_| cover > 0) {
            rgba[at * 4..at * 4 + 3].copy_from_slice(rgb);
            rgba[at * 4 + 3] = cover;
        }
    }
    let count = doc
        .layers
        .iter()
        .filter(|l| l.name.starts_with("Flats"))
        .count();
    let mut flats = Layer::raster(
        if count == 0 {
            "Flats".into()
        } else {
            format!("Flats {}", count + 1)
        },
        width,
        height,
    );
    flats.id = id;
    flats.depth = doc.layers[index].depth;
    flats.pixels = rgba.into();
    doc.layers.insert(index, flats);
    doc.active = index;
    doc.validate_structure()?;
    Ok(painted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 16;
    /// A 16×16 canvas: a frame at 3 and 12 split into four 3×3 boxes by a
    /// cross of 2-pixel lines at 7 and 8, with a 3-pixel margin outside.
    fn boxes() -> Vec<u8> {
        let (w, h) = (W, W);
        let mut alpha = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let frame = x == 3 || y == 3 || x == 12 || y == 12;
                let inside = (3..=12).contains(&x) && (3..=12).contains(&y);
                let cross = inside && (x == 7 || x == 8 || y == 7 || y == 8);
                if frame && inside || cross {
                    alpha[y * w + x] = 255;
                }
            }
        }
        alpha
    }

    #[test]
    fn closed_areas_get_their_own_flats_meeting_under_the_lines() {
        let areas = areas(&boxes(), [W, W], 0, None, None).unwrap();
        // Four boxes plus the outside ring.
        assert_eq!(areas.count, 5);
        let background = areas.background.unwrap();
        assert_eq!(areas.labels[0], background);
        // Every pixel, lines included, belongs to an area.
        assert!(areas.labels.iter().all(|&l| l < areas.count));
        // The cross is split down its middle between the boxes on each side.
        let at = |x: usize, y: usize| areas.labels[y * W + x];
        assert_eq!(at(7, 5), at(5, 5));
        assert_eq!(at(8, 5), at(10, 5));
        assert_ne!(at(5, 5), at(10, 5));
        assert_ne!(at(5, 5), at(5, 10));
        // Painted areas win ties on the 1-pixel frame; the margin stays empty.
        assert_eq!(at(3, 5), at(5, 5));
        assert_eq!(at(1, 5), background);
    }

    #[test]
    fn one_flat_takes_anothers_color_and_they_become_one_area() {
        let mut doc = Document::new(W, W);
        doc.layers[0].pixels = boxes()
            .iter()
            .flat_map(|&a| [0, 0, 0, a])
            .collect::<Vec<u8>>()
            .into();
        let (lines, id) = (doc.layers[0].id, LayerId::new());
        make(&mut doc, lines, id, 0, Lines::Layer, None).unwrap();
        assert!(is_flats(&doc.layers[doc.active]) && !is_flats(&doc.layers[1]));
        let at = |doc: &Document, x: usize, y: usize| doc.layers[doc.active].pixels.rgba(y * W + x);
        let before = doc.clone();
        let first = at(&doc, 5, 5);
        assert_ne!(at(&doc, 10, 5), first);
        assert_eq!(merge(&mut doc, [5, 5], [10, 5], None), Ok(true));
        for y in 0..W {
            for x in 0..W {
                let old = at(&before, x, y);
                let expected = if old == at(&before, 10, 5) {
                    first
                } else {
                    old
                };
                assert_eq!(at(&doc, x, y), expected, "{x} {y}");
            }
        }
        // Again there is nothing to do, and an empty area has no color to give.
        assert_eq!(merge(&mut doc, [5, 5], [10, 5], None), Ok(false));
        assert_eq!(merge(&mut doc, [5, 5], [99, 5], None), Ok(false));
        assert!(merge(&mut doc, [0, 0], [5, 5], None).is_err());
    }

    #[test]
    fn gaps_close_and_specks_are_absorbed() {
        let mut alpha = boxes();
        // Break the cross between the top two boxes.
        alpha[5 * W + 7] = 0;
        alpha[5 * W + 8] = 0;
        let open = areas(&alpha, [W, W], 0, None, None).unwrap();
        assert_eq!(open.count, 4);
        let closed = areas(&alpha, [W, W], 1, None, None).unwrap();
        assert_eq!(closed.count, 5);
        // A one-pixel hole in a thick line is a speck, not an area.
        let mut thick = vec![255u8; W * W];
        thick[6 * W + 6] = 0;
        let specks = areas(&thick, [W, W], 0, None, None).unwrap();
        assert_eq!(specks.count, 0);
    }

    #[test]
    fn colors_differ_between_neighbouring_areas() {
        let colors: Vec<_> = (0..24).map(color).collect();
        for pair in colors.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
        let unique: std::collections::HashSet<_> = colors.iter().collect();
        assert_eq!(unique.len(), colors.len());
    }

    #[test]
    fn make_puts_flats_under_the_lines_and_selects_them() {
        let mut doc = Document::new(W, W);
        doc.add_layer();
        {
            let mut writer = doc.layers[1].pixels.writer();
            for (at, &a) in boxes().iter().enumerate() {
                if a > 0 {
                    writer.rgba_mut(at).copy_from_slice(&[0, 0, 0, a]);
                }
            }
        }
        let lines = doc.layers[1].id;
        let id = LayerId::new();
        assert_eq!(make(&mut doc, lines, id, 0, Lines::Layer, None).unwrap(), 4);
        assert_eq!(doc.layers.len(), 3);
        assert_eq!(doc.layers[1].id, id);
        assert_eq!(doc.layers[1].name, "Flats");
        assert_eq!(doc.layers[2].id, lines);
        assert_eq!(doc.active, 1);
        let pixel = |x, y| doc.layers[1].pixels.rgba_at(W, x, y);
        assert_eq!(pixel(0, 0)[3], 0, "the background stays empty");
        assert_eq!(pixel(5, 5)[3], 255);
        assert_eq!(pixel(7, 5), pixel(5, 5), "flats run under the lines");
        assert_ne!(pixel(5, 5), pixel(10, 10));
        // A second run is named apart.
        let again = LayerId::new();
        make(&mut doc, lines, again, 0, Lines::Layer, None).unwrap();
        assert_eq!(doc.layers[2].name, "Flats 2");
    }

    #[test]
    fn a_selection_limits_the_flats_to_what_it_covers() {
        let mut doc = Document::new(W, W);
        doc.add_layer();
        {
            let mut writer = doc.layers[1].pixels.writer();
            for (at, &a) in boxes().iter().enumerate() {
                if a > 0 {
                    writer.rgba_mut(at).copy_from_slice(&[0, 0, 0, a]);
                }
            }
        }
        let lines = doc.layers[1].id;
        // Around the top-left box and a little of the margin.
        doc.selection = Some(crate::selection::Selection {
            left: 2,
            top: 2,
            right: 9,
            bottom: 9,
        });
        assert_eq!(
            make(&mut doc, lines, LayerId::new(), 0, Lines::Layer, None).unwrap(),
            1
        );
        let pixel = |x, y| doc.layers[1].pixels.rgba_at(W, x, y);
        assert_eq!(pixel(5, 5)[3], 255);
        assert_eq!(
            pixel(7, 5),
            pixel(5, 5),
            "under the lines, inside the selection"
        );
        // The margin inside the selection touches its edge: background.
        assert_eq!(pixel(2, 5)[3], 0);
        // Nothing outside the selection, not even the other boxes.
        assert_eq!(pixel(10, 10)[3], 0);
        assert_eq!(pixel(10, 5)[3], 0);
        // An empty selection is refused.
        doc.selection = Some(crate::selection::Selection {
            left: 3,
            top: 3,
            right: 3,
            bottom: 3,
        });
        assert!(make(&mut doc, lines, LayerId::new(), 0, Lines::Layer, None).is_err());
    }

    #[test]
    fn visible_layers_give_lines_from_every_layer_but_not_white_paper() {
        // White paper, the frame on one layer and the cross on another.
        let mut doc = Document::new(W, W);
        doc.layers[0].pixels = [255u8; 4].repeat(W * W).into();
        doc.add_layer();
        doc.add_layer();
        let lines = boxes();
        let (frame, cross) = (doc.layers[1].id, doc.layers[2].id);
        {
            let (low, high) = doc.layers.split_at_mut(2);
            let mut frame_writer = low[1].pixels.writer();
            let mut cross_writer = high[0].pixels.writer();
            for (at, &a) in lines.iter().enumerate() {
                if a == 0 {
                    continue;
                }
                let (x, y) = (at % W, at / W);
                let on_frame = x == 3 || y == 3 || x == 12 || y == 12;
                let writer = if on_frame {
                    &mut frame_writer
                } else {
                    &mut cross_writer
                };
                writer.rgba_mut(at).copy_from_slice(&[20, 20, 30, 255]);
            }
        }
        // The cross's layer alone doesn't close the boxes.
        let mut alone = doc.clone();
        let only = make(&mut alone, cross, LayerId::new(), 0, Lines::Layer, None);
        assert!(only.is_err() || only == Ok(1), "{only:?}");
        // Everything shown does, and the paper is no wall.
        let mut shown = doc.clone();
        let id = LayerId::new();
        assert_eq!(
            make(&mut shown, cross, id, 0, Lines::Visible, None).unwrap(),
            4
        );
        let at = shown.layers.iter().position(|l| l.id == id).unwrap();
        assert_eq!(
            shown.layers[at + 1].id,
            frame,
            "under the lowest lines, whichever layer is selected"
        );
        // Earlier flats are light, so they don't count as lines either.
        assert_eq!(
            make(&mut shown, cross, LayerId::new(), 0, Lines::Visible, None).unwrap(),
            4
        );
        // A hidden layer's lines don't count.
        let mut hidden = doc.clone();
        let index = hidden.layers.iter().position(|l| l.id == frame).unwrap();
        hidden.layers[index].visible = false;
        let without = make(&mut hidden, cross, LayerId::new(), 0, Lines::Visible, None);
        assert!(without.is_err() || without == Ok(1), "{without:?}");
        // Not in animations.
        let mut animated = doc.clone();
        animated.animation = Some(Default::default());
        assert!(
            make(
                &mut animated,
                cross,
                LayerId::new(),
                0,
                Lines::Visible,
                None
            )
            .is_err()
        );
    }

    /// Time a 4096×4096 grid of lines: `cargo test --release -p dudel-core
    /// flats_timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn flats_timing() {
        let n = 4096;
        let alpha: Vec<u8> = (0..n * n)
            .map(|i| {
                if (i % n) % 64 < 4 || (i / n) % 64 < 4 {
                    255
                } else {
                    0
                }
            })
            .collect();
        let start = std::time::Instant::now();
        let areas = areas(&alpha, [n, n], 2, None, None).unwrap();
        println!("{} areas in {:?}", areas.count, start.elapsed());
    }

    #[test]
    fn empty_line_art_is_refused() {
        let mut doc = Document::new(8, 8);
        let lines = doc.layers[0].id;
        assert!(make(&mut doc, lines, LayerId::new(), 0, Lines::Layer, None).is_err());
        assert_eq!(doc.layers.len(), 1);
    }
}
