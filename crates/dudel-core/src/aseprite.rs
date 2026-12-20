//! Aseprite files (`.aseprite`, `.ase`): layers, groups, frames and their
//! timings, read into a Dudel document.
//!
//! A file with one frame becomes a layered picture. With several frames it
//! becomes an animation (`animation`): each frame is a top-level folder
//! holding that frame's cels as layers, in the file's layer tree, and its
//! duration becomes a hold at one frame rate for the whole file. Linked
//! cels share their pixels. Indexed and grayscale pixels become RGBA.
//! Tilemap layers, slices and user data are left out, and tags are listed
//! in the import details.
use crate::blend::BlendMode;
use crate::document::{Document, Layer, MAX_DEPTH, MAX_ENTRIES, MAX_RASTER_LAYERS, MAX_SIDE};
use crate::import_report::Imported;
use std::io::Read;

const HEADER_MAGIC: u16 = 0xA5E0;
const FRAME_MAGIC: u16 = 0xF1FA;
/// More frames than this is refused rather than read for minutes.
const MAX_FRAMES: usize = 4096;

/// Read an Aseprite file from disk.
pub fn import(path: &std::path::Path, cancel: &impl Fn() -> bool) -> Result<Imported, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > 1 << 30 {
        return Err("The Aseprite file is too large (over 1 GB)".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    read(&bytes, cancel)
}

#[derive(Clone, Copy, PartialEq)]
enum Depth {
    Rgba,
    Gray,
    Indexed,
}

struct AseLayer {
    name: String,
    visible: bool,
    /// Aseprite's opaque bottom layer: the transparent index is a color
    /// there.
    background: bool,
    group: bool,
    tilemap: bool,
    level: u16,
    blend: BlendMode,
    opacity: f32,
}

#[derive(Clone)]
struct Cel {
    x: i32,
    y: i32,
    opacity: f32,
    width: usize,
    height: usize,
    /// Straight RGBA, `width` by `height`.
    rgba: std::sync::Arc<Vec<u8>>,
}

/// Read an Aseprite file's bytes.
pub fn read(bytes: &[u8], cancel: &impl Fn() -> bool) -> Result<Imported, String> {
    let mut r = Reader::new(bytes);
    r.skip(4)?;
    if r.u16()? != HEADER_MAGIC {
        return Err("This is not an Aseprite file".into());
    }
    let frame_count = usize::from(r.u16()?);
    let width = usize::from(r.u16()?);
    let height = usize::from(r.u16()?);
    let depth = match r.u16()? {
        32 => Depth::Rgba,
        16 => Depth::Gray,
        8 => Depth::Indexed,
        other => return Err(format!("Aseprite color depth {other} is not supported")),
    };
    let flags = r.u32()?;
    r.skip(2 + 4 + 4)?;
    let transparent = r.u8()?;
    r.skip(3 + 2)?;
    let (pixel_w, pixel_h) = (r.u8()?, r.u8()?);
    r.pos = 128;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err("The Aseprite canvas size is outside what Dudel supports".into());
    }
    if width * height > crate::document::MAX_PIXELS {
        return Err("The Aseprite canvas is larger than Dudel supports".into());
    }
    if frame_count == 0 || frame_count > MAX_FRAMES {
        return Err(damaged());
    }
    let layer_opacity_valid = flags & 1 != 0;
    let mut notes = Vec::new();
    let mut details = Vec::new();
    let mut layers: Vec<AseLayer> = Vec::new();
    let mut palette: Vec<[u8; 4]> = vec![[0, 0, 0, 255]; 256];
    // Cels per frame, by layer index.
    let mut frames: Vec<Vec<Option<Cel>>> = Vec::with_capacity(frame_count);
    let mut durations = Vec::with_capacity(frame_count);
    let mut tags = Vec::new();
    // Tags as frame spans: from, to, direction and repeat count.
    let mut spans: Vec<(u16, u16, u8, u16)> = Vec::new();
    let mut skipped_tilemap_cels = false;
    // Cels drawn out of their layer's order (Aseprite's z-index).
    let mut reordered = false;
    for _ in 0..frame_count {
        if cancel() {
            return Err("Load canceled".into());
        }
        let start = r.pos;
        let size = r.u32()? as usize;
        if r.u16()? != FRAME_MAGIC || size < 16 {
            return Err(damaged());
        }
        let end = start.checked_add(size).ok_or_else(damaged)?;
        if end > bytes.len() {
            return Err(damaged());
        }
        let old_chunks = usize::from(r.u16()?);
        durations.push(r.u16()?);
        r.skip(2)?;
        let new_chunks = r.u32()? as usize;
        // The newer count, unless a file leaves it zero.
        let chunks = if new_chunks != 0 {
            new_chunks
        } else {
            old_chunks
        };
        let mut cels: Vec<Option<Cel>> = vec![None; layers.len()];
        for _ in 0..chunks {
            if r.pos + 6 > end {
                break;
            }
            let chunk_start = r.pos;
            let chunk_size = r.u32()? as usize;
            let kind = r.u16()?;
            let chunk_end = chunk_start.checked_add(chunk_size).ok_or_else(damaged)?;
            if chunk_size < 6 || chunk_end > end {
                return Err(damaged());
            }
            let mut c = Reader::new(&bytes[..chunk_end]);
            c.pos = r.pos;
            match kind {
                0x2004 => {
                    let flags = c.u16()?;
                    let layer_type = c.u16()?;
                    let level = c.u16()?;
                    c.skip(4)?;
                    let blend = blend_mode(c.u16()?);
                    let opacity = c.u8()?;
                    c.skip(3)?;
                    let name = c.string()?;
                    layers.push(AseLayer {
                        name,
                        visible: flags & 1 != 0,
                        background: flags & 8 != 0,
                        group: layer_type == 1,
                        tilemap: layer_type == 2,
                        level,
                        blend,
                        opacity: if layer_opacity_valid {
                            f32::from(opacity) / 255.0
                        } else {
                            1.0
                        },
                    });
                    cels.push(None);
                    if layers.len() > MAX_ENTRIES {
                        return Err(too_many());
                    }
                }
                0x2005 => {
                    let index = usize::from(c.u16()?);
                    let x = i32::from(c.i16()?);
                    let y = i32::from(c.i16()?);
                    let opacity = f32::from(c.u8()?) / 255.0;
                    let cel_type = c.u16()?;
                    reordered |= c.i16()? != 0;
                    c.skip(5)?;
                    if index >= cels.len() {
                        continue;
                    }
                    let cel = match cel_type {
                        0 | 2 => {
                            let w = usize::from(c.u16()?);
                            let h = usize::from(c.u16()?);
                            if w == 0 || h == 0 {
                                continue;
                            }
                            if w > MAX_SIDE || h > MAX_SIDE || w * h > crate::document::MAX_PIXELS {
                                return Err(damaged());
                            }
                            let per = match depth {
                                Depth::Rgba => 4,
                                Depth::Gray => 2,
                                Depth::Indexed => 1,
                            };
                            let expected = w * h * per;
                            let raw = if cel_type == 0 {
                                c.take(expected)?.to_vec()
                            } else {
                                inflate(c.rest(), expected)?
                            };
                            let keyed = !layers.get(index).is_some_and(|l| l.background);
                            let rgba = to_rgba(&raw, depth, &palette, keyed.then_some(transparent));
                            Some(Cel {
                                x,
                                y,
                                opacity,
                                width: w,
                                height: h,
                                rgba: rgba.into(),
                            })
                        }
                        1 => {
                            let from = usize::from(c.u16()?);
                            frames
                                .get(from)
                                .and_then(|cels: &Vec<Option<Cel>>| cels.get(index).cloned())
                                .flatten()
                                .map(|cel| Cel {
                                    x,
                                    y,
                                    opacity,
                                    ..cel
                                })
                        }
                        _ => {
                            skipped_tilemap_cels = true;
                            None
                        }
                    };
                    cels[index] = cel;
                }
                0x2019 => {
                    let size = c.u32()? as usize;
                    let first = c.u32()? as usize;
                    let last = c.u32()? as usize;
                    c.skip(8)?;
                    if size > 256 {
                        palette.resize(size.min(65536), [0, 0, 0, 255]);
                    }
                    for i in first..=last.max(first) {
                        let entry_flags = c.u16()?;
                        let color = [c.u8()?, c.u8()?, c.u8()?, c.u8()?];
                        if entry_flags & 1 != 0 {
                            c.string()?;
                        }
                        if let Some(slot) = palette.get_mut(i) {
                            *slot = color;
                        }
                        if i == last {
                            break;
                        }
                    }
                }
                0x0004 | 0x0011 => {
                    // Old palettes, used by files with no new one.
                    let packets = c.u16()?;
                    let mut i = 0usize;
                    for _ in 0..packets {
                        i += usize::from(c.u8()?);
                        let count = match c.u8()? {
                            0 => 256,
                            n => usize::from(n),
                        };
                        for _ in 0..count {
                            let mut rgb = [c.u8()?, c.u8()?, c.u8()?];
                            if kind == 0x0011 {
                                rgb = rgb.map(|v| (u16::from(v.min(63)) * 255 / 63) as u8);
                            }
                            if let Some(slot) = palette.get_mut(i) {
                                *slot = [rgb[0], rgb[1], rgb[2], 255];
                            }
                            i += 1;
                        }
                    }
                }
                0x2018 => {
                    let count = c.u16()?;
                    c.skip(8)?;
                    for _ in 0..count {
                        let from = c.u16()?;
                        let to = c.u16()?;
                        let direction = c.u8()?;
                        let repeat = c.u16()?;
                        c.skip(6 + 3 + 1)?;
                        let name = c.string()?;
                        spans.push((from, to, direction, repeat));
                        tags.push(format!("“{name}”: frames {}–{}", from + 1, to + 1));
                    }
                }
                _ => {}
            }
            r.pos = chunk_end;
        }
        frames.push(cels);
        r.pos = end;
    }
    if layers.is_empty() {
        return Err("The Aseprite file has no layers".into());
    }
    if layers.iter().any(|l| l.tilemap) || skipped_tilemap_cels {
        notes.push("Tilemap layers were left out: Dudel has no tilemaps".into());
    }
    if reordered {
        notes.push(
            "Some cels were moved in front of or behind other layers in Aseprite (z-index); \
             here they keep their layer's place"
                .into(),
        );
    }
    if depth != Depth::Rgba {
        details.push(
            match depth {
                Depth::Indexed => "Indexed colors were converted to RGB using the file's palette",
                _ => "Grayscale was converted to RGB",
            }
            .into(),
        );
    }
    if pixel_w != pixel_h && pixel_w != 0 && pixel_h != 0 {
        notes.push(format!(
            "The file uses non-square pixels ({pixel_w}:{pixel_h}); Dudel shows them square"
        ));
    }
    if !tags.is_empty() {
        details.push(format!(
            "Animation tags (Dudel has none): {}",
            tags.join(", ")
        ));
    }
    // The layer tree: each entry's parent group, if any.
    let mut parents: Vec<Option<usize>> = Vec::with_capacity(layers.len());
    let mut open: Vec<usize> = Vec::new();
    for (i, layer) in layers.iter().enumerate() {
        open.truncate(usize::from(layer.level));
        parents.push(open.last().copied());
        if layer.group {
            open.push(i);
        }
        if usize::from(layer.level) + 2 > usize::from(MAX_DEPTH) {
            return Err("The Aseprite file nests groups deeper than Dudel supports".into());
        }
    }
    let animated = frames.len() > 1;
    let mut doc = Document::new(width, height);
    doc.layers.clear();
    let (fps, holds) = timing(&durations);
    for (f, cels) in frames.iter().enumerate() {
        let base = u8::from(animated);
        let before = doc.layers.len();
        emit(
            &mut doc.layers,
            &layers,
            &parents,
            None,
            cels,
            base,
            animated,
            [width, height],
        );
        if animated {
            let mut folder = Layer::new_folder(format!("Frame {}", f + 1));
            folder.hold = holds[f];
            if doc.layers.len() == before {
                // An empty frame still takes its place in time.
                let mut empty = Layer::raster(format!("Frame {}", f + 1), width, height);
                empty.hold = holds[f];
                doc.layers.push(empty);
            } else {
                doc.layers.push(folder);
            }
        }
        let rasters = doc.layers.iter().filter(|l| !l.folder).count();
        if rasters > MAX_RASTER_LAYERS || doc.layers.len() > MAX_ENTRIES {
            return Err(too_many());
        }
    }
    if animated {
        // One tag over every frame says how the whole animation plays.
        let last = (frames.len() - 1) as u16;
        let playback = match spans.as_slice() {
            [(0, to, 2 | 3, _)] if *to == last => crate::animation::Playback::PingPong,
            [(0, to, 0, 1)] if *to == last => crate::animation::Playback::Once,
            _ => crate::animation::Playback::Loop,
        };
        doc.animation = Some(crate::animation::Animation {
            fps,
            playback,
            ..Default::default()
        });
        let exact = durations
            .iter()
            .zip(&holds)
            .all(|(d, h)| (f64::from(*h) * 1000.0 / f64::from(fps) - f64::from(*d)).abs() < 1.0);
        if !exact {
            notes.push(format!(
                "Frame durations were rounded to whole frames at {fps} frames per second"
            ));
        }
        details.push(format!(
            "{} frames became top-level folders, one per frame",
            frames.len()
        ));
    }
    if doc.layers.is_empty() {
        doc.layers
            .push(Layer::raster("Layer 1".into(), width, height));
    }
    doc.active = doc.layers.len() - 1;
    doc.validate()?;
    Ok(Imported {
        document: doc,
        notes,
        details,
    })
}

/// Append `parent`'s children, bottom first, each group after its
/// contents as Dudel keeps folders. In an animation, layers with no cel in
/// this frame and groups left empty are skipped.
#[allow(clippy::too_many_arguments)]
fn emit(
    out: &mut Vec<Layer>,
    layers: &[AseLayer],
    parents: &[Option<usize>],
    parent: Option<usize>,
    cels: &[Option<Cel>],
    depth: u8,
    skip_empty: bool,
    [width, height]: [usize; 2],
) {
    for (i, layer) in layers.iter().enumerate() {
        if parents[i] != parent || layer.tilemap {
            continue;
        }
        if layer.group {
            let before = out.len();
            emit(
                out,
                layers,
                parents,
                Some(i),
                cels,
                depth + 1,
                skip_empty,
                [width, height],
            );
            if skip_empty && out.len() == before {
                continue;
            }
            let mut folder = Layer::new_folder(layer.name.clone());
            folder.depth = depth;
            folder.visible = layer.visible;
            folder.opacity = layer.opacity;
            folder.blend = layer.blend;
            out.push(folder);
            continue;
        }
        let cel = cels.get(i).cloned().flatten();
        if skip_empty && cel.is_none() {
            continue;
        }
        let mut target = Layer::raster(layer.name.clone(), width, height);
        target.depth = depth;
        target.visible = layer.visible;
        target.blend = layer.blend;
        target.opacity = layer.opacity * cel.as_ref().map_or(1.0, |c| c.opacity);
        if let Some(cel) = cel {
            let mut writer = target.pixels.writer();
            for y in 0..cel.height {
                let ty = cel.y + y as i32;
                if ty < 0 || ty as usize >= height {
                    continue;
                }
                for x in 0..cel.width {
                    let tx = cel.x + x as i32;
                    if tx < 0 || tx as usize >= width {
                        continue;
                    }
                    let p = &cel.rgba[(y * cel.width + x) * 4..][..4];
                    if p[3] == 0 {
                        continue;
                    }
                    writer
                        .rgba_mut(ty as usize * width + tx as usize)
                        .copy_from_slice(p);
                }
            }
        }
        out.push(target);
    }
}

/// One frame rate for the file and each frame's hold at it.
fn timing(durations: &[u16]) -> (u8, Vec<u16>) {
    let shortest = durations
        .iter()
        .copied()
        .filter(|d| *d > 0)
        .min()
        .unwrap_or(100);
    let fps = (1000.0 / f64::from(shortest)).round().clamp(1.0, 60.0) as u8;
    let period = 1000.0 / f64::from(fps);
    let holds = durations
        .iter()
        .map(|d| {
            (f64::from(*d) / period)
                .round()
                .clamp(1.0, f64::from(crate::animation::MAX_HOLD)) as u16
        })
        .collect();
    (fps, holds)
}

/// Straight RGBA from a cel's pixels; in indexed files the transparent
/// index is see-through.
fn to_rgba(raw: &[u8], depth: Depth, palette: &[[u8; 4]], transparent: Option<u8>) -> Vec<u8> {
    match depth {
        Depth::Rgba => raw.to_vec(),
        Depth::Gray => raw
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        Depth::Indexed => raw
            .iter()
            .flat_map(|&i| {
                if Some(i) == transparent {
                    [0; 4]
                } else {
                    palette
                        .get(usize::from(i))
                        .copied()
                        .unwrap_or([0, 0, 0, 255])
                }
            })
            .collect(),
    }
}

fn inflate(data: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    // A damaged size must not reserve gigabytes up front.
    let mut out = Vec::with_capacity(expected.min(1 << 22));
    flate2::read::ZlibDecoder::new(data)
        .take(expected as u64)
        .read_to_end(&mut out)
        .map_err(|_| damaged())?;
    if out.len() != expected {
        return Err(damaged());
    }
    Ok(out)
}

fn blend_mode(mode: u16) -> BlendMode {
    match mode {
        1 => BlendMode::Multiply,
        2 => BlendMode::Screen,
        3 => BlendMode::Overlay,
        4 => BlendMode::Darken,
        5 => BlendMode::Lighten,
        6 => BlendMode::ColorDodge,
        7 => BlendMode::ColorBurn,
        8 => BlendMode::HardLight,
        9 => BlendMode::SoftLight,
        10 => BlendMode::Difference,
        11 => BlendMode::Exclusion,
        12 => BlendMode::Hue,
        13 => BlendMode::Saturation,
        14 => BlendMode::Color,
        15 => BlendMode::Luminosity,
        16 => BlendMode::LinearDodge,
        17 => BlendMode::Subtract,
        18 => BlendMode::Divide,
        _ => BlendMode::Normal,
    }
}

fn damaged() -> String {
    "The Aseprite file is damaged or cut short".into()
}

fn too_many() -> String {
    format!(
        "The Aseprite file needs more layers than Dudel holds ({MAX_RASTER_LAYERS}): \
         each frame's cels become layers"
    )
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.bytes.len().saturating_sub(self.pos) {
            return Err(damaged());
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }
    fn rest(&mut self) -> &'a [u8] {
        let out = &self.bytes[self.pos.min(self.bytes.len())..];
        self.pos = self.bytes.len();
        out
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, String> {
        let len = usize::from(self.u16()?);
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Builds Aseprite files for tests.
    struct File {
        frames: Vec<(u16, Vec<Vec<u8>>)>,
        width: u16,
        height: u16,
        depth: u16,
    }

    fn chunk(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((body.len() as u32 + 6).to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(body);
        out
    }
    fn string(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16).to_le_bytes());
        out.extend(s.as_bytes());
    }
    fn layer(
        name: &str,
        group: bool,
        level: u16,
        visible: bool,
        blend: u16,
        opacity: u8,
    ) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(u16::from(visible).to_le_bytes());
        b.extend(u16::from(group).to_le_bytes());
        b.extend(level.to_le_bytes());
        b.extend([0; 4]);
        b.extend(blend.to_le_bytes());
        b.push(opacity);
        b.extend([0; 3]);
        string(&mut b, name);
        chunk(0x2004, &b)
    }
    fn cel_header(layer: u16, x: i16, y: i16, opacity: u8, kind: u16) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(layer.to_le_bytes());
        b.extend(x.to_le_bytes());
        b.extend(y.to_le_bytes());
        b.push(opacity);
        b.extend(kind.to_le_bytes());
        b.extend([0; 7]);
        b
    }
    fn cel(layer: u16, x: i16, y: i16, w: u16, h: u16, pixels: &[u8], compressed: bool) -> Vec<u8> {
        let mut b = cel_header(layer, x, y, 255, if compressed { 2 } else { 0 });
        b.extend(w.to_le_bytes());
        b.extend(h.to_le_bytes());
        if compressed {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            z.write_all(pixels).unwrap();
            b.extend(z.finish().unwrap());
        } else {
            b.extend(pixels);
        }
        chunk(0x2005, &b)
    }
    fn linked(layer: u16, frame: u16) -> Vec<u8> {
        let mut b = cel_header(layer, 0, 0, 255, 1);
        b.extend(frame.to_le_bytes());
        chunk(0x2005, &b)
    }
    impl File {
        fn bytes(&self) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend(0u32.to_le_bytes());
            out.extend(HEADER_MAGIC.to_le_bytes());
            out.extend((self.frames.len() as u16).to_le_bytes());
            out.extend(self.width.to_le_bytes());
            out.extend(self.height.to_le_bytes());
            out.extend(self.depth.to_le_bytes());
            out.extend(1u32.to_le_bytes());
            out.resize(128, 0);
            // Index 0 is transparent in indexed files.
            out[28] = 0;
            out[34] = 1;
            out[35] = 1;
            for (duration, chunks) in &self.frames {
                let body: Vec<u8> = chunks.concat();
                out.extend((16 + body.len() as u32).to_le_bytes());
                out.extend(FRAME_MAGIC.to_le_bytes());
                out.extend((chunks.len() as u16).to_le_bytes());
                out.extend(duration.to_le_bytes());
                out.extend([0; 2]);
                out.extend((chunks.len() as u32).to_le_bytes());
                out.extend(body);
            }
            let size = out.len() as u32;
            out[..4].copy_from_slice(&size.to_le_bytes());
            out
        }
    }
    fn solid(w: usize, h: usize, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat(w * h)
    }
    fn pixel(doc: &Document, layer: usize, x: usize, y: usize) -> [u8; 4] {
        let p = doc.layers[layer].pixels.rgba(y * doc.width + x);
        [p[0], p[1], p[2], p[3]]
    }

    #[test]
    fn a_single_frame_keeps_its_layer_tree_blend_modes_and_opacity() {
        // Bottom: "Paper"; then group "Ink" holding "Lines" (multiply, half
        // opacity) and hidden "Notes".
        let red = [200, 20, 20, 255];
        let file = File {
            width: 8,
            height: 6,
            depth: 32,
            frames: vec![(
                100,
                vec![
                    layer("Paper", false, 0, true, 0, 255),
                    layer("Ink", true, 0, true, 0, 255),
                    layer("Lines", false, 1, true, 1, 128),
                    layer("Notes", false, 1, false, 0, 255),
                    cel(0, 0, 0, 8, 6, &solid(8, 6, [255; 4]), false),
                    cel(2, 2, 1, 3, 2, &solid(3, 2, red), true),
                    cel(3, -2, -2, 4, 4, &solid(4, 4, [0, 0, 255, 255]), true),
                ],
            )],
        };
        let imported = read(&file.bytes(), &|| false).unwrap();
        let doc = imported.document;
        assert!(doc.animation.is_none());
        let names: Vec<_> = doc.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Paper", "Lines", "Notes", "Ink"]);
        assert!(doc.layers[3].folder);
        assert_eq!(
            doc.layers.iter().map(|l| l.depth).collect::<Vec<_>>(),
            [0, 1, 1, 0]
        );
        assert_eq!(doc.layers[1].blend, BlendMode::Multiply);
        assert!((doc.layers[1].opacity - 128.0 / 255.0).abs() < 1e-6);
        assert!(!doc.layers[2].visible);
        // Cels land at their offsets, clipped to the canvas.
        assert_eq!(pixel(&doc, 1, 2, 1), red);
        assert_eq!(pixel(&doc, 1, 4, 2), red);
        assert_eq!(pixel(&doc, 1, 5, 1)[3], 0);
        assert_eq!(pixel(&doc, 2, 0, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(&doc, 2, 2, 2)[3], 0);
        assert!(imported.notes.is_empty(), "{:?}", imported.notes);
    }

    #[test]
    fn frames_become_timed_folders_with_linked_cels_shared() {
        let (a, b) = ([10, 200, 10, 255], [10, 10, 200, 255]);
        let file = File {
            width: 4,
            height: 4,
            depth: 32,
            frames: vec![
                (
                    100,
                    vec![
                        layer("Back", false, 0, true, 0, 255),
                        layer("Hero", false, 0, true, 0, 255),
                        cel(0, 0, 0, 4, 4, &solid(4, 4, a), true),
                        cel(1, 1, 1, 1, 1, &solid(1, 1, b), false),
                    ],
                ),
                (
                    200,
                    vec![linked(0, 0), cel(1, 2, 2, 1, 1, &solid(1, 1, b), false)],
                ),
                // Only the background: the hero is off.
                (100, vec![linked(0, 0)]),
            ],
        };
        let imported = read(&file.bytes(), &|| false).unwrap();
        let doc = &imported.document;
        let animation = doc.animation.as_ref().unwrap();
        assert_eq!(animation.fps, 10);
        let frames = crate::animation::frames(doc, animation);
        assert_eq!(frames.len(), 3);
        let tops: Vec<_> = doc.layers.iter().filter(|l| l.depth == 0).collect();
        assert_eq!(
            tops.iter()
                .map(|l| (l.name.as_str(), l.hold))
                .collect::<Vec<_>>(),
            [("Frame 1", 1), ("Frame 2", 2), ("Frame 3", 1)]
        );
        // Frame 1: Back, Hero, folder; frame 3 has only Back.
        let names: Vec<_> = doc.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Back", "Hero", "Frame 1", "Back", "Hero", "Frame 2", "Back", "Frame 3"
            ]
        );
        assert_eq!(pixel(doc, 1, 1, 1), b);
        assert_eq!(pixel(doc, 4, 2, 2), b);
        assert_eq!(pixel(doc, 4, 1, 1)[3], 0);
        assert_eq!(pixel(doc, 6, 3, 3), a);
        assert!(imported.notes.is_empty(), "{:?}", imported.notes);
    }

    #[test]
    fn indexed_and_grayscale_files_convert_and_odd_timings_are_noted() {
        let mut palette = Vec::new();
        palette.extend(3u32.to_le_bytes());
        palette.extend(0u32.to_le_bytes());
        palette.extend(2u32.to_le_bytes());
        palette.extend([0; 8]);
        for color in [[0, 0, 0, 0], [255, 128, 0, 255], [0, 64, 255, 255]] {
            palette.extend(0u16.to_le_bytes());
            palette.extend(color);
        }
        let file = File {
            width: 3,
            height: 1,
            depth: 8,
            frames: vec![
                (
                    100,
                    vec![
                        chunk(0x2019, &palette),
                        layer("Sprite", false, 0, true, 0, 255),
                        cel(0, 0, 0, 3, 1, &[0, 1, 2], true),
                    ],
                ),
                (130, vec![cel(0, 0, 0, 3, 1, &[2, 2, 0], false)]),
            ],
        };
        let imported = read(&file.bytes(), &|| false).unwrap();
        let doc = &imported.document;
        assert_eq!(pixel(doc, 0, 0, 0)[3], 0);
        assert_eq!(pixel(doc, 0, 1, 0), [255, 128, 0, 255]);
        assert_eq!(pixel(doc, 0, 2, 0), [0, 64, 255, 255]);
        assert!(imported.notes.iter().any(|n| n.contains("rounded")));
        assert!(imported.details.iter().any(|d| d.contains("Indexed")));
        let gray = File {
            width: 2,
            height: 1,
            depth: 16,
            frames: vec![(
                100,
                vec![
                    layer("G", false, 0, true, 0, 255),
                    cel(0, 0, 0, 2, 1, &[90, 255, 200, 100], false),
                ],
            )],
        };
        let doc = read(&gray.bytes(), &|| false).unwrap().document;
        assert_eq!(pixel(&doc, 0, 0, 0), [90, 90, 90, 255]);
        assert_eq!(pixel(&doc, 0, 1, 0), [200, 200, 200, 100]);
    }

    #[test]
    fn damaged_files_are_refused_without_panicking() {
        assert!(read(b"", &|| false).is_err());
        assert!(
            read(&[0; 200], &|| false)
                .err()
                .is_some_and(|e| e.contains("not an Aseprite"))
        );
        let file = File {
            width: 4,
            height: 4,
            depth: 32,
            frames: vec![
                (
                    100,
                    vec![
                        layer("A", false, 0, true, 0, 255),
                        cel(0, 0, 0, 4, 4, &solid(4, 4, [1, 2, 3, 255]), true),
                    ],
                ),
                (100, vec![linked(0, 0)]),
            ],
        }
        .bytes();
        for cut in [10, 127, 130, 150, file.len() - 5] {
            assert!(read(&file[..cut], &|| false).is_err(), "cut at {cut}");
        }
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 0x5A;
            let _ = read(&bad, &|| false);
        }
        assert!(read(&file, &|| true).is_err());
    }

    /// Read every Aseprite file in DUDEL_ASE_DIR and describe it.
    #[test]
    #[ignore = "needs Aseprite files in DUDEL_ASE_DIR"]
    fn reads_real_aseprite_files() {
        let dir = std::env::var("DUDEL_ASE_DIR").expect("DUDEL_ASE_DIR");
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        paths.sort();
        let mut failed = Vec::new();
        for path in paths {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            match import(&path, &|| false) {
                Ok(imported) => {
                    let doc = &imported.document;
                    let layers: Vec<String> = doc
                        .layers
                        .iter()
                        .map(|l| {
                            let mark = if l.folder { "/" } else { "" };
                            format!("{}{}{mark}", "  ".repeat(usize::from(l.depth)), l.name)
                        })
                        .collect();
                    println!(
                        "{name}: {}x{}, {:?} fps, layers [{}]",
                        doc.width,
                        doc.height,
                        doc.animation.as_ref().map(|a| a.fps),
                        layers.join(", ")
                    );
                    for note in imported.notes.iter().chain(&imported.details) {
                        println!("    {note}");
                    }
                    if doc.animation.is_none() && doc.width * doc.height <= 16 {
                        let rgba = doc.composite_transparent();
                        for row in rgba.chunks(doc.width * 4) {
                            let cells: Vec<String> = row
                                .chunks(4)
                                .map(|p| {
                                    format!("{:02x}{:02x}{:02x}{:02x}", p[0], p[1], p[2], p[3])
                                })
                                .collect();
                            println!("    {}", cells.join(" "));
                        }
                    }
                }
                Err(error) => {
                    println!("{name}: ERROR {error}");
                    failed.push(name);
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }
}
