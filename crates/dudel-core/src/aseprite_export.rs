//! Aseprite (.aseprite) export: layers and folders with their names, blend
//! modes, opacity, visibility and locks, and in an animation every frame
//! with its timing. Aseprite keeps one layer list for all frames, so layers
//! are matched across frames by their place and name; a layer that looks
//! the same as in an earlier frame becomes a linked cel.
//!
//! What Aseprite cannot hold is drawn into plain pixels first: masks,
//! effects and clipping into their layer, folders that need them into one
//! layer, and adjustment layers together with what lies below them in their
//! folder. Vector, text and 3D layers are written as the pixels they show.
use crate::animation::{self, Playback};
use crate::blend::BlendMode;
use crate::document::{Document, Layer};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

/// Aseprite's number for a blend mode, and whether it is exact. Modes
/// Aseprite lacks get the nearest one it has.
fn blend_code(mode: BlendMode) -> (u16, bool) {
    use BlendMode::*;
    match mode {
        Normal | PassThrough => (0, true),
        Multiply => (1, true),
        Screen => (2, true),
        Overlay => (3, true),
        Darken => (4, true),
        Lighten => (5, true),
        ColorDodge => (6, true),
        ColorBurn => (7, true),
        HardLight => (8, true),
        SoftLight => (9, true),
        Difference => (10, true),
        Exclusion => (11, true),
        Hue => (12, true),
        Saturation => (13, true),
        Color => (14, true),
        Luminosity => (15, true),
        LinearDodge => (16, true),
        Subtract => (17, true),
        Divide => (18, true),
        Dissolve => (0, false),
        GlowDodge => (6, false),
        AddGlow => (16, false),
        LinearBurn => (1, false),
        DarkerColor => (4, false),
        LighterColor => (5, false),
        VividLight | LinearLight | PinLight | HardMix => (8, false),
    }
}

fn has_effects(layer: &Layer) -> bool {
    layer.effects.iter().any(|e| e.enabled)
}

/// The entries directly inside the folder at `index`, bottom first.
fn children(doc: &Document, index: usize) -> Vec<usize> {
    let block = doc.block(index);
    let depth = doc.layers[index].depth + 1;
    (block.start..block.end - 1)
        .filter(|&i| doc.layers[i].depth == depth)
        .collect()
}

/// The top-level entries, bottom first, without reference boards.
fn roots(doc: &Document) -> Vec<usize> {
    (0..doc.layers.len())
        .filter(|&i| doc.layers[i].depth == 0 && doc.layers[i].display_reference.is_none())
        .collect()
}

/// A layer Aseprite holds as it is.
fn plain_leaf(layer: &Layer) -> bool {
    layer.mask.is_none() && !has_effects(layer) && layer.adjustment.is_none()
}

/// Whether the folder at `index` looks the same drawn on its own first, as
/// Aseprite draws groups: true when everything in it is drawn normally.
fn isolation_safe(doc: &Document, index: usize) -> bool {
    doc.layers[index].opacity >= 1.0
        && children(doc, index).into_iter().all(|child| {
            let layer = &doc.layers[child];
            layer.adjustment.is_none()
                && match layer.blend {
                    BlendMode::Normal => true,
                    BlendMode::PassThrough => layer.folder && isolation_safe(doc, child),
                    _ => false,
                }
        })
}

/// A folder Aseprite holds as a group. Aseprite draws a group on its own
/// first, as Dudel draws every folder but a pass-through one.
fn plain_folder(doc: &Document, index: usize) -> bool {
    let layer = &doc.layers[index];
    layer.mask.is_none()
        && !has_effects(layer)
        && (layer.blend != BlendMode::PassThrough || isolation_safe(doc, index))
}

/// What happens to one entry or run of entries in a sibling list.
enum Step {
    /// Adjustment layers and everything below them, drawn as one layer.
    Merge(Vec<usize>),
    /// A base and the layers clipped to it, drawn as one layer.
    Clip(Vec<usize>),
    /// A folder or layer drawn as one layer.
    Bake(usize),
    /// A folder kept as a group.
    Folder(usize),
    /// A layer kept as it is.
    Leaf(usize),
}

fn steps(doc: &Document, siblings: &[usize]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut rest = siblings;
    // The topmost visible adjustment takes everything below it along.
    if let Some(top) = siblings
        .iter()
        .rposition(|&i| doc.layers[i].adjustment.is_some() && doc.layers[i].visible)
    {
        steps.push(Step::Merge(siblings[..=top].to_vec()));
        rest = &siblings[top + 1..];
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &entry in rest {
        match groups.last_mut() {
            Some(group) if doc.layers[entry].clipped => group.push(entry),
            _ => groups.push(vec![entry]),
        }
    }
    for group in groups {
        let base = group[0];
        let layer = &doc.layers[base];
        steps.push(if group.len() > 1 {
            Step::Clip(group)
        } else if layer.folder {
            if plain_folder(doc, base) {
                Step::Folder(base)
            } else {
                Step::Bake(base)
            }
        } else if plain_leaf(layer) {
            Step::Leaf(base)
        } else {
            Step::Bake(base)
        });
    }
    steps
}

/// `roots` (bottom first, each with its contents) drawn on their own as one
/// picture. With `as_shown` false the first root is drawn shown, at full
/// opacity and in Normal mode, since the layer written in its place
/// carries those settings.
fn drawn(
    doc: &Document,
    roots: &[usize],
    as_shown: bool,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut part = Document::new(1, 1);
    part.version = doc.version;
    part.width = doc.width;
    part.height = doc.height;
    part.selection = None;
    part.models = doc.models.clone();
    part.layers.clear();
    for (n, &root) in roots.iter().enumerate() {
        let block = doc.block(root);
        let depth = doc.layers[root].depth;
        part.layers.extend(doc.layers[block].iter().map(|layer| {
            let mut layer = layer.clone();
            layer.depth -= depth;
            layer.locked = false;
            layer
        }));
        let header = part.layers.last_mut().unwrap();
        if n == 0 {
            header.clipped = false;
            if !as_shown {
                header.opacity = 1.0;
                header.blend = BlendMode::Normal;
                header.visible = true;
            }
        }
    }
    part.active = 0;
    let check = || crate::fill::check_cancel(Some(cancel));
    part.composite_bounds_checked([0, 0, doc.width, doc.height], true, check)
}

/// A raster layer standing in for `source`, with `pixels`.
fn stand_in(source: &Layer, depth: u8, pixels: Vec<u8>) -> Layer {
    let mut layer = Layer::raster(source.name.clone(), 0, 0);
    layer.pixels = pixels.into();
    layer.depth = depth;
    layer.visible = source.visible;
    layer.locked = source.locked;
    layer.opacity = source.opacity;
    layer.blend = match source.blend {
        BlendMode::PassThrough => BlendMode::Normal,
        mode => mode,
    };
    layer
}

/// `siblings` as Aseprite can hold them, appended to `out` in Dudel's order
/// (a folder after its contents) at nesting level `depth`.
fn simplify(
    doc: &Document,
    siblings: &[usize],
    depth: u8,
    out: &mut Vec<Layer>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for step in steps(doc, siblings) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Export canceled".into());
        }
        match step {
            Step::Merge(roots) => {
                let pixels = drawn(doc, &roots, true, cancel)?;
                let top = &doc.layers[*roots.last().unwrap()];
                let mut layer = stand_in(top, depth, pixels);
                layer.name = format!("{} (merged)", top.name);
                layer.opacity = 1.0;
                layer.blend = BlendMode::Normal;
                layer.visible = true;
                out.push(layer);
            }
            Step::Clip(group) => {
                let pixels = drawn(doc, &group, false, cancel)?;
                out.push(stand_in(&doc.layers[group[0]], depth, pixels));
            }
            Step::Bake(entry) => {
                let pixels = drawn(doc, &[entry], false, cancel)?;
                out.push(stand_in(&doc.layers[entry], depth, pixels));
            }
            Step::Folder(entry) => {
                simplify(doc, &children(doc, entry), depth + 1, out, cancel)?;
                let mut header = doc.layers[entry].clone();
                header.depth = depth;
                header.clipped = false;
                if header.blend == BlendMode::PassThrough {
                    header.blend = BlendMode::Normal;
                }
                out.push(header);
            }
            Step::Leaf(entry) => {
                let mut layer = doc.layers[entry].clone();
                layer.depth = depth;
                layer.clipped = false;
                // Fill without effects fades the layer like opacity.
                layer.opacity *= layer.fill;
                layer.fill = 1.0;
                out.push(layer);
            }
        }
    }
    Ok(())
}

/// A layer or group and what it holds, bottom first.
struct Node {
    layer: Layer,
    children: Vec<Node>,
}

/// A stack in Dudel's order (each folder after its contents, depths from
/// 0) as a tree.
fn tree(stack: Vec<Layer>) -> Vec<Node> {
    let mut open: Vec<Vec<Node>> = vec![Vec::new()];
    for layer in stack {
        let depth = usize::from(layer.depth);
        while open.len() < depth + 2 {
            open.push(Vec::new());
        }
        let children = if layer.folder {
            std::mem::take(&mut open[depth + 1])
        } else {
            Vec::new()
        };
        open[depth].push(Node { layer, children });
    }
    std::mem::take(&mut open[0])
}

/// The entries one frame contributes, and whether they come from the
/// frame's own folder opened up (else the frame is one entry).
fn frame_entries(doc: &Document, entry: usize) -> (Vec<usize>, bool) {
    let layer = &doc.layers[entry];
    let opens = layer.folder
        && layer.mask.is_none()
        && !has_effects(layer)
        && layer.opacity >= 1.0
        && (layer.blend == BlendMode::PassThrough
            || (layer.blend == BlendMode::Normal && isolation_safe(doc, entry)));
    if opens {
        (children(doc, entry), true)
    } else {
        (vec![entry], false)
    }
}

/// Name for the layer holding frames that are each a single entry.
const FRAMES: &str = "Frames";

/// One Aseprite layer: its settings, the layers inside it, and its cels.
struct Track {
    name: String,
    group: bool,
    first: Layer,
    children: Vec<Track>,
    /// The layer in each frame it appears in, by frame.
    cels: Vec<(usize, Layer)>,
    /// The frame it was last matched in.
    seen: Option<usize>,
    /// A background or foreground layer: drawn once, linked in every frame.
    fixed: bool,
}
impl Track {
    fn new(layer: &Layer) -> Self {
        Self {
            name: layer.name.clone(),
            group: layer.folder,
            first: Layer {
                pixels: crate::pixels::Pixels::sparse(0, 0),
                ..layer.clone()
            },
            children: Vec::new(),
            cels: Vec::new(),
            seen: None,
            fixed: false,
        }
    }
    fn visible(&self) -> bool {
        if self.group {
            self.first.visible
        } else {
            self.cels.is_empty() || self.cels.iter().any(|(_, l)| l.visible)
        }
    }
    /// The layer opacity: the highest among its cels, each cel holding the
    /// rest.
    fn opacity(&self) -> f32 {
        if self.group {
            self.first.opacity
        } else {
            self.cels.iter().map(|(_, l)| l.opacity).fold(0.0, f32::max)
        }
    }
    fn mark_fixed(&mut self) {
        self.fixed = true;
        self.children.iter_mut().for_each(Track::mark_fixed);
    }
}

/// Add frame `frame`'s `nodes` to `tracks`, matching each to a layer of the
/// same name and kind at or above the last one matched, else adding one.
fn merge(tracks: &mut Vec<Track>, nodes: Vec<Node>, frame: usize) {
    let mut cursor = 0;
    for node in nodes {
        let fits = |t: &Track| {
            t.name == node.layer.name && t.group == node.layer.folder && t.seen != Some(frame)
        };
        let found = tracks[cursor..]
            .iter()
            .position(fits)
            .map(|p| p + cursor)
            .or_else(|| tracks[..cursor].iter().position(fits));
        let index = found.unwrap_or_else(|| {
            tracks.insert(cursor, Track::new(&node.layer));
            cursor
        });
        cursor = cursor.max(index + 1);
        let track = &mut tracks[index];
        track.seen = Some(frame);
        if track.group {
            merge(&mut track.children, node.children, frame);
        } else {
            track.cels.push((frame, node.layer));
        }
    }
}

/// Aseprite's file, built up in memory.
struct Out(Vec<u8>);
impl Out {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn zeros(&mut self, n: usize) {
        self.0.resize(self.0.len() + n, 0);
    }
    fn string(&mut self, s: &str) {
        // Names longer than a WORD can count are cut at a character.
        let mut end = s.len().min(usize::from(u16::MAX));
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        self.u16(end as u16);
        self.0.extend_from_slice(&s.as_bytes()[..end]);
    }
    /// A chunk of `kind` holding what `body` writes.
    fn chunk(&mut self, kind: u16, body: impl FnOnce(&mut Self)) {
        let start = self.0.len();
        self.u32(0);
        self.u16(kind);
        body(self);
        let size = (self.0.len() - start) as u32;
        self.0[start..start + 4].copy_from_slice(&size.to_le_bytes());
    }
}

/// The pixels a cel holds: the smallest rectangle around what is not fully
/// see-through, straight RGBA, see-through pixels zeroed.
struct CelPixels {
    rect: [usize; 4],
    rgba: Vec<u8>,
}
fn cel_pixels(layer: &Layer, width: usize, height: usize) -> Option<CelPixels> {
    if layer.pixels.len() != width * height * 4 {
        return None;
    }
    let mut bounds: Option<[usize; 4]> = None;
    layer
        .pixels
        .visit_nonzero(width, height, [0, 0, width, height], |x, y, p| {
            if p[3] != 0 {
                let b = bounds.get_or_insert([x, y, x + 1, y + 1]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            }
        });
    let rect = bounds?;
    let mut rgba = layer.pixels.region(width, rect);
    for pixel in rgba.chunks_exact_mut(4) {
        if pixel[3] == 0 {
            pixel.copy_from_slice(&[0; 4]);
        }
    }
    Some(CelPixels { rect, rgba })
}

/// A layer as written: its tracks entry, nesting level and index.
struct Row<'a> {
    track: &'a Track,
    level: u16,
}
fn rows<'a>(tracks: &'a [Track], level: u16, out: &mut Vec<Row<'a>>) {
    for track in tracks {
        out.push(Row { track, level });
        if track.group {
            rows(&track.children, level + 1, out);
        }
    }
}

fn opacity_byte(opacity: f32) -> u8 {
    (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The top-level steps of the stack, and per frame which roots it holds:
/// one frame of everything for a still picture.
struct Plan {
    background: Option<usize>,
    foreground: Option<usize>,
    frames: Vec<(Vec<usize>, bool, u16)>,
    fps: u8,
    playback: Playback,
    hidden_frames: usize,
}
fn plan(doc: &Document) -> Plan {
    match &doc.animation {
        Some(animation) => {
            let frames = animation::frames(doc, animation);
            let (background, foreground) = animation::fixed(doc, animation);
            let all = roots(doc)
                .into_iter()
                .filter(|&r| Some(r) != background && Some(r) != foreground)
                .count();
            Plan {
                background,
                foreground,
                hidden_frames: all.saturating_sub(frames.len()),
                frames: frames
                    .iter()
                    .map(|f| {
                        let (entries, opened) = frame_entries(doc, f.entry);
                        (entries, opened, f.hold)
                    })
                    .collect(),
                fps: animation.fps.max(1),
                playback: animation.playback,
            }
        }
        None => Plan {
            background: None,
            foreground: None,
            frames: vec![(roots(doc), true, 1)],
            fps: 10,
            playback: Playback::Loop,
            hidden_frames: 0,
        },
    }
}

/// What the export leaves out or changes, one line per kind.
pub fn notes(doc: &Document) -> Vec<String> {
    let plan = plan(doc);
    let mut lists: Vec<Vec<usize>> = plan.frames.iter().map(|f| f.0.clone()).collect();
    lists.extend(plan.background.map(|b| vec![b]));
    lists.extend(plan.foreground.map(|f| vec![f]));
    let mut merged = Vec::new();
    let mut drawn = Vec::new();
    let mut inexact = Vec::new();
    let mut as_pixels = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while let Some(list) = lists.pop() {
        for step in steps(doc, &list) {
            let (roots, kind): (Vec<usize>, _) = match step {
                Step::Merge(r) => (r, 0),
                Step::Clip(r) => (r, 1),
                Step::Bake(r) => (vec![r], 1),
                Step::Folder(r) => {
                    lists.push(children(doc, r));
                    (vec![r], 2)
                }
                Step::Leaf(r) => (vec![r], 2),
            };
            for &root in &roots {
                if !seen.insert(root) {
                    continue;
                }
                let name = doc.layers[root].name.clone();
                match kind {
                    0 if doc.layers[root].adjustment.is_some() => merged.push(name.clone()),
                    1 if root == roots[0] => drawn.push(name.clone()),
                    _ => {}
                }
                if root == roots[0] && !blend_code(doc.layers[root].blend).1 {
                    inexact.push(name.clone());
                }
                let layer = &doc.layers[root];
                if layer.vector.is_some() || layer.text.is_some() || layer.model.is_some() {
                    as_pixels.push(name);
                }
            }
        }
    }
    let list = crate::clip_metadata::name_list;
    let mut notes = Vec::new();
    if !merged.is_empty() {
        notes.push(format!(
            "Aseprite has no adjustment layers; each was merged with the layers below it in its folder: {}.",
            list(&merged)
        ));
    }
    if !drawn.is_empty() {
        notes.push(format!(
            "Masks, layer effects and clipping were drawn into these layers' pixels: {}.",
            list(&drawn)
        ));
    }
    if !inexact.is_empty() {
        notes.push(format!(
            "Aseprite lacks these layers' blend modes; the nearest ones were used: {}.",
            list(&inexact)
        ));
    }
    if !as_pixels.is_empty() {
        notes.push(format!(
            "Vector, text and 3D layers were written as pixels: {}.",
            list(&as_pixels)
        ));
    }
    if plan.hidden_frames > 0 {
        notes.push(format!(
            "Hidden frames were left out ({}).",
            plan.hidden_frames
        ));
    }
    notes
}

/// The document as an Aseprite file.
pub fn encode(doc: &Document, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    doc.validate()?;
    let (width, height) = (doc.width, doc.height);
    let (Ok(w16), Ok(h16)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err("The canvas is too large for an Aseprite file".into());
    };
    let plan = plan(doc);
    let count = plan.frames.len().max(1);
    let Ok(frame_count) = u16::try_from(count) else {
        return Err("Too many frames for an Aseprite file (at most 65,535)".into());
    };
    // The layers, matched across frames.
    let simplified = |list: &[usize]| -> Result<Vec<Node>, String> {
        let mut stack = Vec::new();
        simplify(doc, list, 0, &mut stack, cancel)?;
        Ok(tree(stack))
    };
    let mut below = Vec::new();
    let mut middle = Vec::new();
    let mut above = Vec::new();
    if let Some(entry) = plan.background {
        merge(&mut below, simplified(&[entry])?, 0);
        below.iter_mut().for_each(Track::mark_fixed);
    }
    if let Some(entry) = plan.foreground {
        merge(&mut above, simplified(&[entry])?, 0);
        above.iter_mut().for_each(Track::mark_fixed);
    }
    for (index, (entries, opened, _)) in plan.frames.iter().enumerate() {
        let mut nodes = simplified(entries)?;
        if !opened {
            for node in &mut nodes {
                node.layer.name = FRAMES.into();
            }
        }
        merge(&mut middle, nodes, index);
    }
    let mut tracks = below;
    tracks.append(&mut middle);
    tracks.append(&mut above);
    if tracks.is_empty() {
        tracks.push(Track::new(&Layer::raster("Layer 1".into(), 0, 0)));
    }
    let mut list = Vec::new();
    rows(&tracks, 0, &mut list);
    if list.len() > usize::from(u16::MAX) {
        return Err("Too many layers for an Aseprite file".into());
    }

    let mut out = Out(Vec::new());
    // Header (128 bytes).
    out.u32(0);
    out.u16(0xA5E0);
    out.u16(frame_count);
    out.u16(w16);
    out.u16(h16);
    out.u16(32);
    // Layer opacity is valid; groups are drawn on their own first and
    // their opacity and blend mode count.
    out.u32(1 | 2);
    let durations: Vec<u16> = if plan.frames.is_empty() {
        vec![100]
    } else {
        plan.frames
            .iter()
            .map(|(_, _, hold)| {
                let ms = f64::from(*hold) * 1000.0 / f64::from(plan.fps);
                ms.round().clamp(1.0, f64::from(u16::MAX)) as u16
            })
            .collect()
    };
    out.u16(durations[0]);
    out.u32(0);
    out.u32(0);
    out.u8(0); // transparent index
    out.zeros(3);
    out.u16(1); // colors
    out.u8(1); // pixel width
    out.u8(1); // pixel height
    out.i16(0);
    out.i16(0);
    out.u16(16);
    out.u16(16);
    out.zeros(84);
    debug_assert_eq!(out.0.len(), 128);

    // Cels already written, per layer row: frame, rectangle and pixels.
    let mut written: Vec<Vec<(usize, CelPixels)>> = (0..list.len()).map(|_| Vec::new()).collect();
    for (frame, &duration) in durations.iter().enumerate().take(count) {
        let start = out.0.len();
        out.u32(0);
        out.u16(0xF1FA);
        out.u16(0); // old chunk count, filled in below
        out.u16(duration);
        out.zeros(2);
        out.u32(0); // chunk count, filled in below
        let mut chunks: u32 = 0;
        if frame == 0 {
            // sRGB.
            out.chunk(0x2007, |o| {
                o.u16(1);
                o.u16(0);
                o.u32(0);
                o.zeros(8);
            });
            // A one-color palette, which RGBA sprites still carry.
            out.chunk(0x2019, |o| {
                o.u32(1);
                o.u32(0);
                o.u32(0);
                o.zeros(8);
                o.u16(0);
                o.0.extend_from_slice(&[0, 0, 0, 255]);
            });
            chunks += 2;
            for row in &list {
                let track = row.track;
                let (blend, _) = blend_code(track.first.blend);
                let opacity = if track.group {
                    track.first.opacity
                } else {
                    track.opacity()
                };
                out.chunk(0x2004, |o| {
                    let mut flags = 0u16;
                    if track.visible() {
                        flags |= 1;
                    }
                    if !track.first.locked {
                        flags |= 2;
                    }
                    o.u16(flags);
                    o.u16(u16::from(track.group));
                    o.u16(row.level);
                    o.u16(0);
                    o.u16(0);
                    o.u16(blend);
                    o.u8(opacity_byte(opacity));
                    o.zeros(3);
                    o.string(&track.name);
                });
                chunks += 1;
            }
            if plan.frames.len() > 1 && plan.playback != Playback::Loop {
                out.chunk(0x2018, |o| {
                    o.u16(1);
                    o.zeros(8);
                    o.u16(0);
                    o.u16(frame_count - 1);
                    o.u8(if plan.playback == Playback::PingPong {
                        2
                    } else {
                        0
                    });
                    // Repeat: 0 plays forever, 1 once.
                    o.u16(u16::from(plan.playback == Playback::Once));
                    o.zeros(6);
                    o.zeros(3);
                    o.u8(0);
                    o.string("Animation");
                });
                chunks += 1;
            }
        }
        for (index, row) in list.iter().enumerate() {
            let track = row.track;
            if track.group {
                continue;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("Export canceled".into());
            }
            let layer_index = index as u16;
            if track.fixed && frame > 0 {
                if written[index].iter().any(|(f, _)| *f == 0) {
                    out.chunk(0x2005, |o| {
                        o.u16(layer_index);
                        o.i16(0);
                        o.i16(0);
                        o.u8(255);
                        o.u16(1);
                        o.i16(0);
                        o.zeros(5);
                        o.u16(0);
                    });
                    chunks += 1;
                }
                continue;
            }
            let Some((_, layer)) = track.cels.iter().find(|(f, _)| *f == frame) else {
                continue;
            };
            if track.visible() && !layer.visible {
                continue;
            }
            let Some(cel) = cel_pixels(layer, width, height) else {
                continue;
            };
            let track_opacity = track.opacity();
            let cel_opacity = if track_opacity > 0.0 {
                layer.opacity / track_opacity
            } else {
                1.0
            };
            let opacity = opacity_byte(cel_opacity);
            let linked = written[index]
                .iter()
                .find(|(_, c)| c.rect == cel.rect && c.rgba == cel.rgba)
                .map(|(f, _)| *f);
            let [left, top, right, bottom] = cel.rect;
            match linked {
                Some(to) => out.chunk(0x2005, |o| {
                    o.u16(layer_index);
                    o.i16(left as i16);
                    o.i16(top as i16);
                    o.u8(opacity);
                    o.u16(1);
                    o.i16(0);
                    o.zeros(5);
                    o.u16(to as u16);
                }),
                None => {
                    let mut z =
                        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                    z.write_all(&cel.rgba).map_err(|e| e.to_string())?;
                    let data = z.finish().map_err(|e| e.to_string())?;
                    out.chunk(0x2005, |o| {
                        o.u16(layer_index);
                        o.i16(left as i16);
                        o.i16(top as i16);
                        o.u8(opacity);
                        o.u16(2);
                        o.i16(0);
                        o.zeros(5);
                        o.u16((right - left) as u16);
                        o.u16((bottom - top) as u16);
                        o.0.extend_from_slice(&data);
                    });
                    written[index].push((frame, cel));
                }
            }
            chunks += 1;
        }
        let size = (out.0.len() - start) as u32;
        out.0[start..start + 4].copy_from_slice(&size.to_le_bytes());
        let old = chunks.min(0xFFFF) as u16;
        out.0[start + 6..start + 8].copy_from_slice(&old.to_le_bytes());
        out.0[start + 12..start + 16].copy_from_slice(&chunks.to_le_bytes());
    }
    let size = u32::try_from(out.0.len()).map_err(|_| "The Aseprite file would be over 4 GB")?;
    out.0[0..4].copy_from_slice(&size.to_le_bytes());
    Ok(out.0)
}

/// Write the document to `path` as an Aseprite file.
pub fn write(doc: &Document, path: &std::path::Path, cancel: &AtomicBool) -> Result<(), String> {
    let bytes = encode(doc, cancel)?;
    crate::storage::atomic_stream(path, |file| {
        crate::fill::check_cancel(Some(cancel))?;
        std::io::Write::write_all(file, &bytes).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer_mask::{LayerMask, Mask};

    fn paint(layer: &mut Layer, width: usize, rect: [usize; 4], rgba: [u8; 4]) {
        let mut writer = layer.pixels.writer();
        for y in rect[1]..rect[3] {
            for x in rect[0]..rect[2] {
                writer.rgba_mut(y * width + x).copy_from_slice(&rgba);
            }
        }
    }

    fn back(doc: &Document) -> Document {
        let bytes = encode(doc, &AtomicBool::new(false)).unwrap();
        crate::aseprite::read(&bytes, &|| false).unwrap().document
    }

    /// The largest difference between two RGBA pictures, ignoring the
    /// color of fully see-through pixels.
    fn difference(a: &[u8], b: &[u8]) -> u8 {
        assert_eq!(a.len(), b.len());
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .map(|(p, q)| {
                if p[3] == 0 && q[3] == 0 {
                    0
                } else {
                    (0..4).map(|i| p[i].abs_diff(q[i])).max().unwrap()
                }
            })
            .max()
            .unwrap_or(0)
    }

    /// Every frame of `doc` as it plays (the whole picture when still).
    fn pictures(doc: &Document) -> Vec<Vec<u8>> {
        match &doc.animation {
            None => vec![doc.composite_transparent()],
            Some(animation) => {
                let frames = animation::frames(doc, animation);
                (0..frames.len())
                    .map(|f| {
                        animation::frame_view(doc, animation, &frames, Some(f), false)
                            .composite_transparent()
                    })
                    .collect()
            }
        }
    }

    /// The cel types in the file, frame by frame.
    fn cel_types(bytes: &[u8]) -> Vec<Vec<u16>> {
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let dword = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let mut frames = Vec::new();
        let mut at = 128;
        for _ in 0..word(6) {
            let end = at + dword(at);
            let mut chunk = at + 16;
            let mut types = Vec::new();
            while chunk < end {
                if word(chunk + 4) == 0x2005 {
                    types.push(word(chunk + 6 + 7));
                }
                chunk += dword(chunk);
            }
            frames.push(types);
            at = end;
        }
        frames
    }

    #[test]
    fn layers_folders_and_settings_survive_a_round_trip() {
        let (w, h) = (40, 30);
        let mut doc = Document::new(w, h);
        let paper = &mut doc.layers[0];
        paper.name = "Paper".into();
        paint(paper, w, [0, 0, w, h], [250, 245, 230, 255]);
        let mut lines = Layer::raster("Lines ✒".into(), w, h);
        paint(&mut lines, w, [5, 5, 30, 20], [10, 20, 200, 255]);
        lines.blend = BlendMode::Multiply;
        lines.opacity = 0.6;
        lines.depth = 1;
        let mut hidden = Layer::raster("Hidden".into(), w, h);
        paint(&mut hidden, w, [0, 0, 10, 10], [255, 0, 0, 255]);
        hidden.visible = false;
        hidden.locked = true;
        hidden.depth = 1;
        let mut folder = Layer::new_folder("Character".into());
        folder.opacity = 0.8;
        let mut top = Layer::raster("Glow".into(), w, h);
        paint(&mut top, w, [20, 10, 40, 30], [255, 200, 0, 255]);
        top.blend = BlendMode::Screen;
        doc.layers.extend([lines, hidden, folder, top]);
        doc.validate().unwrap();
        assert!(notes(&doc).is_empty());

        let back = back(&doc);
        let shape = |d: &Document| -> Vec<_> {
            d.layers
                .iter()
                .map(|l| (l.name.clone(), l.folder, l.depth, l.blend, l.visible))
                .collect()
        };
        assert_eq!(shape(&back), shape(&doc));
        for (a, b) in doc.layers.iter().zip(&back.layers) {
            assert!((a.opacity - b.opacity).abs() <= 0.5 / 255.0, "{}", a.name);
        }
        assert!(difference(&pictures(&doc)[0], &pictures(&back)[0]) <= 1);
    }

    #[test]
    fn masks_clipping_effects_and_adjustments_are_drawn_into_pixels() {
        let (w, h) = (24, 24);
        let mut doc = Document::new(w, h);
        paint(&mut doc.layers[0], w, [0, 0, w, h], [200, 100, 50, 255]);
        doc.layers[0].name = "Base".into();
        let mut masked = Layer::raster("Masked".into(), w, h);
        paint(&mut masked, w, [2, 2, 20, 20], [0, 0, 255, 255]);
        let mut coverage = Mask::new(w, h, 255).unwrap();
        for y in 0..h {
            for x in 0..w / 2 {
                coverage.writer().set(x, y, 0);
            }
        }
        masked.mask = Some(LayerMask {
            id: crate::document::LayerId::new(),
            enabled: true,
            linked: true,
            coverage,
        });
        let mut clip = Layer::raster("Shade".into(), w, h);
        paint(&mut clip, w, [0, 0, w, 8], [0, 0, 0, 128]);
        clip.clipped = true;
        clip.blend = BlendMode::Multiply;
        let mut vivid = Layer::raster("Vivid".into(), w, h);
        paint(&mut vivid, w, [0, 16, w, h], [30, 200, 30, 255]);
        vivid.blend = BlendMode::VividLight;
        vivid.opacity = 0.0;
        doc.layers.extend([masked, clip, vivid]);
        // An adjustment in a folder merges with what is below it there.
        let mut inside = Layer::raster("Inside".into(), w, h);
        paint(&mut inside, w, [4, 4, 12, 12], [255, 255, 255, 255]);
        inside.depth = 1;
        let mut invert = Layer::raster("Invert".into(), w, h);
        invert.adjustment = Some(crate::adjustment::Adjustment::new(
            crate::adjustment::Settings::Invert,
        ));
        invert.depth = 1;
        let mut above = Layer::raster("Above".into(), w, h);
        paint(&mut above, w, [14, 14, 16, 16], [9, 9, 9, 255]);
        above.depth = 1;
        let mut folder = Layer::new_folder("Folder".into());
        folder.blend = BlendMode::Normal;
        doc.layers.extend([inside, invert, above, folder]);
        doc.version = 2;
        doc.validate().unwrap();

        let notes = notes(&doc).join("\n");
        assert!(
            notes.contains("adjustment") && notes.contains("Invert"),
            "{notes}"
        );
        assert!(
            notes.contains("Masked") && !notes.contains("Shade"),
            "{notes}"
        );
        assert!(
            notes.contains("nearest") && notes.contains("Vivid"),
            "{notes}"
        );
        let back = back(&doc);
        let names: Vec<_> = back.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Base",
                "Masked",
                "Vivid",
                "Invert (merged)",
                "Above",
                "Folder"
            ]
        );
        // Vivid Light is invisible here, so the picture is exact.
        assert!(difference(&pictures(&doc)[0], &pictures(&back)[0]) <= 1);
    }

    #[test]
    fn animations_keep_frames_timing_and_link_repeated_cels() {
        let (w, h) = (16, 12);
        let mut doc = Document::new(w, h);
        doc.layers.clear();
        let mut sky = Layer::raster("Sky".into(), w, h);
        paint(&mut sky, w, [0, 0, w, h], [120, 180, 255, 255]);
        doc.layers.push(sky);
        for (f, hold) in [1u16, 2, 1].into_iter().enumerate() {
            let mut shadow = Layer::raster("Shadow".into(), w, h);
            paint(&mut shadow, w, [2, 9, 14, 11], [0, 0, 0, 90]);
            shadow.depth = 1;
            let mut body = Layer::raster("Body".into(), w, h);
            paint(
                &mut body,
                w,
                [2 + f * 3, 2, 6 + f * 3, 8],
                [200, 40, 40, 255],
            );
            body.depth = 1;
            let mut frame = Layer::new_folder(format!("Frame {}", f + 1));
            frame.hold = hold;
            doc.layers.extend([shadow, body, frame]);
        }
        doc.animation = Some(animation::Animation {
            fps: 12,
            playback: Playback::PingPong,
            background: true,
            ..Default::default()
        });
        doc.validate().unwrap();
        assert!(notes(&doc).is_empty());

        let bytes = encode(&doc, &AtomicBool::new(false)).unwrap();
        // Sky and Shadow are written once; later frames link to them.
        assert_eq!(
            cel_types(&bytes),
            [vec![2, 2, 2], vec![1, 1, 2], vec![1, 1, 2]]
        );
        let imported = crate::aseprite::read(&bytes, &|| false).unwrap();
        assert!(
            imported.details.iter().any(|d| d.contains("Animation")),
            "{:?}",
            imported.details
        );
        let back = imported.document;
        let animation = back.animation.as_ref().unwrap();
        assert_eq!(animation.fps, 12);
        assert_eq!(animation.playback, Playback::PingPong);
        let holds: Vec<u16> = animation::frames(&back, animation)
            .iter()
            .map(|f| f.hold)
            .collect();
        assert_eq!(holds, [1, 2, 1]);
        let (before, after) = (pictures(&doc), pictures(&back));
        assert_eq!(before.len(), after.len());
        for (a, b) in before.iter().zip(&after) {
            assert!(difference(a, b) <= 1);
        }
    }

    #[test]
    fn hidden_frames_are_left_out_and_cancel_stops() {
        let (w, h) = (8, 8);
        let mut doc = Document::new(w, h);
        doc.layers.clear();
        for n in 0..3 {
            let mut frame = Layer::raster(format!("F{n}"), w, h);
            paint(&mut frame, w, [n, n, n + 1, n + 1], [0, 0, 0, 255]);
            frame.visible = n != 1;
            doc.layers.push(frame);
        }
        doc.animation = Some(animation::Animation::default());
        doc.validate().unwrap();
        assert!(notes(&doc).iter().any(|n| n.contains("Hidden frames")));
        let bytes = encode(&doc, &AtomicBool::new(false)).unwrap();
        assert_eq!(cel_types(&bytes).len(), 2);
        let back = back(&doc);
        assert_eq!(pictures(&back).len(), 2);
        assert!(encode(&doc, &AtomicBool::new(true)).is_err());
    }

    /// Imports every sprite in DUDEL_ASE_DIR, writes it back out and reads
    /// that again: every frame must look the same.
    #[test]
    #[ignore]
    fn real_sprites_survive_a_round_trip() {
        let dir = std::env::var("DUDEL_ASE_DIR").expect("set DUDEL_ASE_DIR");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !matches!(ext, "aseprite" | "ase") {
                continue;
            }
            let doc = crate::aseprite::import(&path, &|| false).unwrap().document;
            let bytes = encode(&doc, &AtomicBool::new(false)).unwrap();
            let again = crate::aseprite::read(&bytes, &|| false).unwrap().document;
            let (a, b) = (pictures(&doc), pictures(&again));
            assert_eq!(a.len(), b.len(), "{}", path.display());
            for (n, (a, b)) in a.iter().zip(&b).enumerate() {
                let d = difference(a, b);
                assert!(d <= 1, "{} frame {n}: off by {d}", path.display());
            }
            println!(
                "{}: {} frames, {} bytes",
                path.display(),
                a.len(),
                bytes.len()
            );
            checked += 1;
        }
        assert!(checked > 0);
    }
}
