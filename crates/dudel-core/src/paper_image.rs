//! Image papers: a paper whose surface comes from a picture, such as a scan
//! of real watercolor paper, a photo of canvas or any texture, instead of a
//! formula.
//!
//! `height_map` turns a picture into heights (light parts raised, dark parts
//! valleys): grayscale, at most `MAX_SIDE` on a side, its lighting evened out
//! so a photo lit from one side does not read as a slope, its edges blended
//! so it repeats without seams, and its contrast stretched so any picture
//! gives a usable range. The result tiles across the canvas.
//!
//! A `PaperImage` is a small handle (`Copy`, compared by content), so a
//! `Paper` stays a plain value. The heights themselves are kept once per
//! distinct picture for the rest of the session. Saved anywhere a paper is
//! saved (projects, settings, preset files), the handle writes the heights
//! as a grayscale PNG, and reading it back checks them whole.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::sync::Mutex;

/// Largest side of a height map; larger pictures are scaled down.
pub const MAX_SIDE: usize = 1024;
/// Smallest side a picture may have.
pub const MIN_SIDE: usize = 16;
/// Largest encoded height map read back (a 1024 px map of noise is about
/// 1.4 MiB as base64 PNG).
const MAX_ENCODED: usize = 4 * 1024 * 1024;

/// What `height_map` does to a picture besides making it gray.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepare {
    /// Take out light that changes across the picture (a photo lit from one
    /// side), keeping the paper's own grain.
    pub even_lighting: bool,
    /// Blend the edges so the picture repeats without visible seams.
    pub seamless: bool,
    /// Dark parts are raised (some textures are drawn that way).
    pub invert: bool,
}

impl Default for Prepare {
    fn default() -> Self {
        Self {
            even_lighting: true,
            seamless: true,
            invert: false,
        }
    }
}

/// Heights from a picture: `rgba` is `width` × `height` pixels. Returns the
/// map's size and its heights, 0 a valley and 255 a peak.
pub fn height_map(
    rgba: &[u8],
    width: usize,
    height: usize,
    prepare: Prepare,
) -> Result<(usize, usize, Vec<u8>), String> {
    if width < MIN_SIDE || height < MIN_SIDE {
        return Err(format!(
            "The picture is too small: use one at least {MIN_SIDE} pixels on each side"
        ));
    }
    if rgba.len() != width * height * 4 {
        return Err("The picture's pixels do not match its size".into());
    }
    let gray: Vec<f32> = rgba
        .chunks_exact(4)
        .map(|p| {
            (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0
        })
        .collect();
    let (w, h, mut values) = shrink(&gray, width, height);
    if prepare.even_lighting {
        even_lighting(&mut values, w, h);
    }
    if prepare.seamless {
        values = seamless(&values, w, h);
    }
    if prepare.invert {
        for value in &mut values {
            *value = -*value;
        }
    }
    Ok((w, h, stretch(&values)))
}

/// The picture averaged down to at most `MAX_SIDE` on its longer side.
fn shrink(gray: &[f32], width: usize, height: usize) -> (usize, usize, Vec<f32>) {
    let longest = width.max(height);
    if longest <= MAX_SIDE {
        return (width, height, gray.to_vec());
    }
    let (w, h) = (
        (width * MAX_SIDE / longest).max(MIN_SIDE),
        (height * MAX_SIDE / longest).max(MIN_SIDE),
    );
    let mut out = vec![0.0; w * h];
    for (y, row) in out.chunks_exact_mut(w).enumerate() {
        let (top, bottom) = (
            y * height / h,
            ((y + 1) * height / h).max(y * height / h + 1),
        );
        for (x, value) in row.iter_mut().enumerate() {
            let (left, right) = (x * width / w, ((x + 1) * width / w).max(x * width / w + 1));
            let mut sum = 0.0;
            for sy in top..bottom {
                sum += gray[sy * width + left..sy * width + right]
                    .iter()
                    .sum::<f32>();
            }
            *value = sum / ((bottom - top) * (right - left)) as f32;
        }
    }
    (w, h, out)
}

/// Subtract the picture's broad light (a wide blur that wraps around, as
/// the paper does), leaving the grain.
fn even_lighting(values: &mut [f32], w: usize, h: usize) {
    let radius = (w.max(h) / 16).max(2);
    let mut broad = values.to_vec();
    for _ in 0..3 {
        broad = box_blur(&broad, w, h, radius);
    }
    for (value, light) in values.iter_mut().zip(&broad) {
        *value -= light;
    }
}

/// A box blur that wraps around at the edges, along rows then columns.
fn box_blur(values: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let pass = |source: &[f32], len: usize, count: usize, at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![0.0; source.len()];
        let span = (2 * radius + 1) as f32;
        for line in 0..count {
            let mut sum: f32 = (0..=2 * radius)
                .map(|i| source[at(line, (i + len * 4 - radius) % len)])
                .sum();
            for i in 0..len {
                out[at(line, i)] = sum / span;
                sum += source[at(line, (i + radius + 1) % len)]
                    - source[at(line, (i + len * 4 - radius) % len)];
            }
        }
        out
    };
    let rows = pass(values, w, h, &|line, i| line * w + i);
    pass(&rows, h, w, &|line, i| i * w + line)
}

/// The picture crossfaded toward a copy moved by half its size, whose own
/// seams lie in the middle: at the edges only the moved copy shows, and it
/// runs on across the wrap without a break.
fn seamless(values: &[f32], w: usize, h: usize) -> Vec<f32> {
    let edge = |i: usize, len: usize| {
        // 0 in the middle, 1 at the edges.
        let t = ((i as f32 + 0.5) / len as f32 - 0.5).abs() * 2.0;
        let t = ((t - 0.5) / 0.5).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            let moved = values[((y + h / 2) % h) * w + (x + w / 2) % w];
            let weight = edge(x, w).max(edge(y, h));
            out[y * w + x] = values[y * w + x] * (1.0 - weight) + moved * weight;
        }
    }
    out
}

/// Heights 0 to 255, the darkest and lightest hundredth of the picture
/// clipped so a few specks do not flatten the rest.
fn stretch(values: &[f32]) -> Vec<u8> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let low = sorted[sorted.len() / 100];
    let high = sorted[sorted.len() - 1 - sorted.len() / 100];
    let range = (high - low).max(1e-6);
    values
        .iter()
        .map(|v| (((v - low) / range).clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

/// A paper's height map, kept once per distinct picture.
pub struct HeightImage {
    width: usize,
    height: usize,
    heights: Box<[u8]>,
    id: u64,
    /// The heights as base64 PNG, made once for every save.
    encoded: String,
}

/// A paper's height map: copied freely, equal when the heights are.
#[derive(Clone, Copy)]
pub struct PaperImage(&'static HeightImage);

impl PartialEq for PaperImage {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl std::fmt::Debug for PaperImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "PaperImage({}×{} #{:016x})",
            self.0.width, self.0.height, self.0.id
        )
    }
}

impl PaperImage {
    /// A height map of this size, kept for the session (once per distinct
    /// map: the same heights give the same handle).
    pub fn new(width: usize, height: usize, heights: Vec<u8>) -> Result<Self, String> {
        if !(MIN_SIDE..=MAX_SIDE).contains(&width) || !(MIN_SIDE..=MAX_SIDE).contains(&height) {
            return Err(format!(
                "A paper image is {MIN_SIDE} to {MAX_SIDE} pixels on each side"
            ));
        }
        if heights.len() != width * height {
            return Err("The paper image's heights do not match its size".into());
        }
        let id = fingerprint(width, height, &heights);
        static KEPT: Mutex<Option<HashMap<u64, &'static HeightImage>>> = Mutex::new(None);
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let kept = kept.get_or_insert_with(HashMap::new);
        if let Some(image) = kept.get(&id) {
            return Ok(Self(image));
        }
        let encoded = base64(&encode_png(width, height, &heights)?);
        // Kept for the session: papers are copied into every dab and edit,
        // and a session meets few distinct pictures (each at most 1 MiB).
        let image: &'static HeightImage = Box::leak(Box::new(HeightImage {
            width,
            height,
            heights: heights.into_boxed_slice(),
            id,
            encoded,
        }));
        kept.insert(id, image);
        Ok(Self(image))
    }

    pub fn width(&self) -> usize {
        self.0.width
    }

    pub fn height(&self) -> usize {
        self.0.height
    }

    pub fn heights(&self) -> &'static [u8] {
        &self.0.heights
    }

    /// The height at a point in map pixels, 0 to 1, between pixels blended
    /// and repeating past the edges.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let image = self.0;
        let (w, h) = (image.width as i64, image.height as i64);
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (x0, y0) = ((fx as i64).rem_euclid(w), (fy as i64).rem_euclid(h));
        let (x1, y1) = ((x0 + 1) % w, (y0 + 1) % h);
        let at = |x: i64, y: i64| f32::from(image.heights[(y * w + x) as usize]);
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
        (top + (bottom - top) * ty) / 255.0
    }
}

/// FNV-1a over the size and heights.
fn fingerprint(width: usize, height: usize, heights: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in (width as u32)
        .to_le_bytes()
        .into_iter()
        .chain((height as u32).to_le_bytes())
        .chain(heights.iter().copied())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn encode_png(width: usize, height: usize, heights: &[u8]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(heights)
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn decode_png(bytes: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: MAX_SIDE * MAX_SIDE * 2,
    });
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    if (info.width as usize, info.height as usize) != (width, height)
        || info.color_type != png::ColorType::Grayscale
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err("The paper image is not an 8-bit gray picture of its stated size".into());
    }
    let mut heights = vec![0; reader.output_buffer_size().ok_or("Paper image too large")?];
    let frame = reader.next_frame(&mut heights).map_err(|e| e.to_string())?;
    heights.truncate(frame.buffer_size());
    if heights.len() != width * height {
        return Err("The paper image's heights do not match its size".into());
    }
    Ok(heights)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unbase64(text: &str) -> Result<Vec<u8>, String> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(4) {
        return Err("The paper image is damaged".into());
    }
    let value = |c: u8| -> Result<u32, String> {
        ALPHABET
            .iter()
            .position(|a| *a == c)
            .map(|p| p as u32)
            .ok_or_else(|| "The paper image is damaged".to_owned())
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for (index, chunk) in text.chunks(4).enumerate() {
        let last = index + 1 == text.len() / 4;
        let padding = chunk.iter().rev().take_while(|c| **c == b'=').count();
        if padding > 2 || (padding > 0 && !last) {
            return Err("The paper image is damaged".into());
        }
        let mut n = 0;
        for c in &chunk[..4 - padding] {
            n = n << 6 | value(*c)?;
        }
        n <<= 6 * padding as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - padding]);
    }
    Ok(out)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<'a> {
    width: usize,
    height: usize,
    /// The heights as an 8-bit gray PNG, in base64.
    png: std::borrow::Cow<'a, str>,
}

impl Serialize for PaperImage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Stored {
            width: self.0.width,
            height: self.0.height,
            png: std::borrow::Cow::Borrowed(&self.0.encoded),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PaperImage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = Stored::deserialize(deserializer)?;
        if stored.png.len() > MAX_ENCODED {
            return Err(serde::de::Error::custom("The paper image is too large"));
        }
        if !(MIN_SIDE..=MAX_SIDE).contains(&stored.width)
            || !(MIN_SIDE..=MAX_SIDE).contains(&stored.height)
        {
            return Err(serde::de::Error::custom("Unsupported paper image size"));
        }
        let heights = unbase64(&stored.png)
            .and_then(|png| decode_png(&png, stored.width, stored.height))
            .map_err(serde::de::Error::custom)?;
        PaperImage::new(stored.width, stored.height, heights).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A photo of grain lit from the left: noise on a strong gradient.
    fn lit_grain(w: usize, h: usize) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 7919 + y * 104_729) ^ (x * y)) % 61;
                let v = (x * 160 / w) as u8 + n as u8;
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        rgba
    }

    #[test]
    fn a_picture_becomes_a_tiling_height_map_without_its_lighting() {
        let (w, h) = (96, 80);
        let rgba = lit_grain(w, h);
        let (mw, mh, map) = height_map(&rgba, w, h, Prepare::default()).unwrap();
        assert_eq!((mw, mh), (w, h));
        assert_eq!(map.iter().min(), Some(&0));
        assert_eq!(map.iter().max(), Some(&255));
        // The left-to-right light is gone: both halves average alike.
        let half = |right: bool| {
            let values: Vec<f32> = (0..mh)
                .flat_map(|y| {
                    let range = if right { mw / 2..mw } else { 0..mw / 2 };
                    range.map(move |x| (y, x))
                })
                .map(|(y, x)| f32::from(map[y * mw + x]))
                .collect();
            values.iter().sum::<f32>() / values.len() as f32
        };
        assert!(
            (half(false) - half(true)).abs() < 20.0,
            "{} {}",
            half(false),
            half(true)
        );
        // Kept as it was, the light would dominate.
        let plain = Prepare {
            even_lighting: false,
            seamless: false,
            invert: false,
        };
        let (_, _, lit) = height_map(&rgba, w, h, plain).unwrap();
        assert!(lit[w - 1] > lit[0]);
        // Across the wrap, neighbours differ no more than inside the map.
        let step = |a: usize, b: usize| (i32::from(map[a]) - i32::from(map[b])).abs();
        let wrap: i32 = (0..mh).map(|y| step(y * mw, y * mw + mw - 1)).sum();
        let inside: i32 = (0..mh)
            .map(|y| step(y * mw + mw / 2, y * mw + mw / 2 - 1))
            .sum();
        assert!(wrap < inside * 2, "wrap {wrap} inside {inside}");
        // Inverted, peaks and valleys trade places.
        let (_, _, inverted) = height_map(
            &rgba,
            w,
            h,
            Prepare {
                invert: true,
                ..plain
            },
        )
        .unwrap();
        assert!(inverted[w - 1] < inverted[0]);
    }

    #[test]
    fn large_pictures_shrink_and_tiny_ones_are_refused() {
        let rgba = lit_grain(3000, 1500);
        let (w, h, map) = height_map(&rgba, 3000, 1500, Prepare::default()).unwrap();
        assert_eq!((w, h), (MAX_SIDE, 512));
        assert_eq!(map.len(), w * h);
        assert!(height_map(&lit_grain(8, 8), 8, 8, Prepare::default()).is_err());
    }

    #[test]
    fn a_paper_image_round_trips_and_damage_is_refused() {
        let heights: Vec<u8> = (0..32 * 20).map(|i| (i * 37 % 256) as u8).collect();
        let image = PaperImage::new(32, 20, heights.clone()).unwrap();
        assert_eq!(PaperImage::new(32, 20, heights.clone()).unwrap(), image);
        let json = serde_json::to_string(&image).unwrap();
        let back: PaperImage = serde_json::from_str(&json).unwrap();
        assert_eq!(back, image);
        assert_eq!(back.heights(), &heights[..]);
        // Wrapping: past the right edge is the left edge again.
        assert_eq!(image.sample(0.5, 0.5), image.sample(32.5, 20.5));
        assert!((image.sample(0.5, 0.5) - f32::from(heights[0]) / 255.0).abs() < 1e-6);
        for bad in [
            json.replace("\"width\":32", "\"width\":33"),
            json.replace("\"png\":\"", "\"png\":\"A"),
            json.replace("\"png\":\"iVBOR", "\"png\":\"iVBOx"),
            json.replace('}', ",\"extra\":1}"),
        ] {
            assert!(serde_json::from_str::<PaperImage>(&bad).is_err(), "{bad}");
        }
        assert_eq!(unbase64(&base64(b"paper")).unwrap(), b"paper");
        assert_eq!(unbase64(&base64(b"pap")).unwrap(), b"pap");
        assert_eq!(unbase64(&base64(b"pa")).unwrap(), b"pa");
    }
}

#[cfg(test)]
mod paper_tests {
    use crate::{document::Document, paper::Paper};

    #[test]
    fn an_image_paper_is_saved_with_the_project_and_brushes_feel_it() {
        // Stripes: raised columns every 8 pixels.
        let heights: Vec<u8> = (0..64 * 64)
            .map(|i| if i % 64 % 8 < 4 { 255 } else { 0 })
            .collect();
        let image = super::PaperImage::new(64, 64, heights).unwrap();
        let paper = Paper::from_image(image);
        assert!(paper.validate().is_ok());
        assert!(
            Paper {
                image: None,
                ..paper
            }
            .validate()
            .is_err()
        );
        assert!(
            Paper {
                image: Some(image),
                ..Paper::presets()[0].1
            }
            .validate()
            .is_err()
        );
        // The surface follows the picture, one picture pixel to a canvas pixel.
        assert!(paper.height(1, 5) > 0.9 && paper.height(5, 5) < 0.1);
        assert_eq!(paper.height(1, 5), paper.height(65, 69));
        let mut doc = Document::new(40, 30);
        doc.paper = Some(paper);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image paper.dudel");
        crate::storage::save_project(&path, &doc).unwrap();
        let back = crate::storage::load_project(&path).unwrap();
        assert_eq!(back.paper, Some(paper));
    }
}
