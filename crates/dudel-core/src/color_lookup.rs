//! 3D color tables for color lookup adjustment layers, read from Photoshop's
//! `clrL` block. Photoshop stores the look twice: as an ICC profile it made
//! from the file, and as the text of the file itself (.cube, .3dl or .look).
//! The profile is what it draws with and leaves no doubt about the order of
//! the axes, so it is read first and the text is the fallback.
use crate::psd_vector::{Descriptor, Value};
use std::sync::Arc;

/// Most entries per axis Dudel keeps; larger tables are resampled to it.
pub const MAX_SIDE: usize = 65;
/// Most entries per axis read from a file.
const MAX_FILE_SIDE: usize = 129;
/// Most base64 text the tables of one file may take in a project, whose
/// metadata holds 64 MiB in all.
pub const MAX_SAVED: usize = 8 << 20;

#[derive(Clone)]
pub struct ColorLookup {
    pub name: String,
    side: usize,
    /// Output color per grid point, red slowest and blue fastest.
    grid: Arc<[[u16; 3]]>,
    /// The grid as projects store it.
    packed: Arc<str>,
    hash: u64,
}
impl PartialEq for ColorLookup {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.side == other.side
            && (Arc::ptr_eq(&self.grid, &other.grid) || self.grid == other.grid)
    }
}
/// Adjustment keys come from this text, so it names the contents by hash.
impl std::fmt::Debug for ColorLookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {}^3 {:016x}", self.name, self.side, self.hash)
    }
}

impl ColorLookup {
    pub fn new(name: &str, side: usize, grid: Vec<[u16; 3]>) -> Result<Self, String> {
        use std::hash::{Hash, Hasher};
        if !(2..=MAX_SIDE).contains(&side) || grid.len() != side.pow(3) {
            return Err("Invalid color table".into());
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        grid.hash(&mut hasher);
        Ok(Self {
            name: name.chars().take(255).collect(),
            side,
            packed: pack(&grid)?.into(),
            hash: hasher.finish(),
            grid: grid.into(),
        })
    }
    /// Entries per axis.
    pub fn side(&self) -> usize {
        self.side
    }
    /// Bytes of project metadata the table takes.
    pub fn saved_len(&self) -> usize {
        self.packed.len()
    }
    /// The color `c` (channels in 0..=255) becomes, blended between the four
    /// grid points of the tetrahedron around it.
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        tetrahedral(self.side, c.map(|v| v / 255.0), |i| {
            self.grid[i].map(f32::from)
        })
        .map(|v| v / 257.0)
    }
}

/// Blend a grid (red slowest) at `c` in 0..=1.
fn tetrahedral(side: usize, c: [f32; 3], at: impl Fn(usize) -> [f32; 3]) -> [f32; 3] {
    let strides = [side * side, side, 1];
    let mut base = 0;
    let mut steps = [(0.0f32, 0usize); 3];
    for i in 0..3 {
        let v = if c[i].is_finite() {
            c[i].clamp(0.0, 1.0)
        } else {
            0.0
        };
        let x = v * (side - 1) as f32;
        let cell = (x as usize).min(side - 2);
        base += cell * strides[i];
        steps[i] = (x - cell as f32, strides[i]);
    }
    steps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut corner = base;
    let mut out = at(corner).map(|v| v * (1.0 - steps[0].0));
    for i in 0..3 {
        corner += steps[i].1;
        let weight = steps[i].0 - steps.get(i + 1).map_or(0.0, |next| next.0);
        let color = at(corner);
        for c in 0..3 {
            out[c] += color[c] * weight;
        }
    }
    out
}

/// Differences from the entry before, high bytes then low bytes, deflated,
/// as base64: smooth tables take about a third of their plain size.
fn pack(grid: &[[u16; 3]]) -> Result<String, String> {
    use std::io::Write;
    let mut previous = [0u16; 3];
    let mut high = Vec::with_capacity(grid.len() * 6);
    let mut low = Vec::with_capacity(grid.len() * 3);
    for color in grid {
        for c in 0..3 {
            let [h, l] = color[c].wrapping_sub(previous[c]).to_be_bytes();
            high.push(h);
            low.push(l);
        }
        previous = *color;
    }
    high.extend(low);
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&high).map_err(|e| e.to_string())?;
    let bytes = encoder.finish().map_err(|e| e.to_string())?;
    Ok(crate::pattern::base64(&bytes))
}
fn unpack(text: &str, side: usize) -> Option<Vec<[u16; 3]>> {
    use std::io::Read;
    if !(2..=MAX_SIDE).contains(&side) {
        return None;
    }
    let count = side.pow(3) * 3;
    let bytes = crate::pattern::unbase64(text)?;
    let mut plain = Vec::new();
    flate2::read::ZlibDecoder::new(&bytes[..])
        .take(count as u64 * 2 + 1)
        .read_to_end(&mut plain)
        .ok()?;
    if plain.len() != count * 2 {
        return None;
    }
    let mut previous = [0u16; 3];
    Some(
        (0..count / 3)
            .map(|i| {
                for (c, value) in previous.iter_mut().enumerate() {
                    let at = i * 3 + c;
                    *value = value.wrapping_add(u16::from_be_bytes([plain[at], plain[count + at]]));
                }
                previous
            })
            .collect(),
    )
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    name: String,
    side: usize,
    grid: String,
}
impl serde::Serialize for ColorLookup {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Saved {
            name: self.name.clone(),
            side: self.side,
            grid: self.packed.to_string(),
        }
        .serialize(serializer)
    }
}
impl<'de> serde::Deserialize<'de> for ColorLookup {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let saved = Saved::deserialize(deserializer)?;
        let grid = unpack(&saved.grid, saved.side)
            .ok_or_else(|| D::Error::custom("Invalid color table"))?;
        Self::new(&saved.name, saved.side, grid).map_err(D::Error::custom)
    }
}

/// A table as a file holds it: values are fractions, red slowest.
struct Table {
    side: usize,
    colors: Vec<[f32; 3]>,
    /// The input values of the first and last entry.
    domain: [[f32; 3]; 2],
}
impl Table {
    fn into_lookup(self, name: &str) -> Result<ColorLookup, String> {
        let [low, high] = self.domain;
        if self.side <= MAX_SIDE && low == [0.0; 3] && high == [1.0; 3] {
            return ColorLookup::new(
                name,
                self.side,
                self.colors.into_iter().map(store).collect(),
            );
        }
        let place = |c: [f32; 3]| std::array::from_fn(|i| (c[i] - low[i]) / (high[i] - low[i]));
        resample(name, |c| {
            tetrahedral(self.side, place(c), |i| self.colors[i])
        })
    }
}
fn store(color: [f32; 3]) -> [u16; 3] {
    color.map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)
}
/// The largest table Dudel keeps, filled from a function of 0..=1 colors.
fn resample(name: &str, color: impl Fn([f32; 3]) -> [f32; 3]) -> Result<ColorLookup, String> {
    let side = MAX_SIDE;
    let grid = (0..side.pow(3))
        .map(|i| {
            let at = [i / (side * side), i / side % side, i % side];
            store(color(at.map(|v| v as f32 / (side - 1) as f32)))
        })
        .collect();
    ColorLookup::new(name, side, grid)
}

const DAMAGED: &str = "color lookup with a damaged table";

/// Read a `clrL` block. An error names why the layer is left out; the other
/// layers do not depend on its table, so even damage stops only this one.
pub fn from_psd(data: &[u8]) -> Result<ColorLookup, String> {
    let Some(([0, 1], body)) = data.split_first_chunk::<2>() else {
        return Err(DAMAGED.into());
    };
    let settings = crate::psd_vector::versioned(body).map_err(|_| DAMAGED.to_string())?;
    let name = settings
        .text("Nm  ")
        .or_else(|| settings.text("LUT3DFileName"))
        .unwrap_or_default();
    let mut error = "color lookup without a table".to_string();
    if let Some(profile) = settings.data("profile").filter(|p| !p.is_empty()) {
        match read_profile(profile, name) {
            Ok(lookup) => return Ok(lookup),
            Err(e) => error = e,
        }
    }
    if let Some(text) = settings.data("LUT3DFileData").filter(|t| !t.is_empty()) {
        let text = String::from_utf8_lossy(text);
        let mut table = match settings.enumerated("LUTFormat") {
            Some("LUTFormatCUBE") => cube(&text),
            Some("LUTFormat3DL") => three_dl(&text),
            Some("LUTFormatLOOK") => look(&text),
            _ => return Err("color lookup in an unknown file format".into()),
        }?;
        if settings.enumerated("dataOrder") == Some("bgrOrder") {
            table.colors.iter_mut().for_each(|c| c.reverse());
        }
        return table.into_lookup(name);
    }
    Err(error)
}

/// Rows listed with red changing fastest, as red-slowest.
fn red_fastest(side: usize, rows: &[[f32; 3]]) -> Vec<[f32; 3]> {
    (0..rows.len())
        .map(|i| {
            let [r, g, b] = [i / (side * side), i / side % side, i % side];
            rows[(b * side + g) * side + r]
        })
        .collect()
}
fn numbers(line: &str) -> Option<[f32; 3]> {
    let mut parts = line.split_whitespace().map(|v| v.parse::<f32>());
    let row = [
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ];
    (parts.next().is_none() && row.iter().all(|v| v.is_finite())).then_some(row)
}
fn file_side(side: usize) -> Result<usize, String> {
    if side < 2 {
        Err(DAMAGED.into())
    } else if side > MAX_FILE_SIDE {
        Err(format!(
            "color lookup tables over {MAX_FILE_SIDE} entries a side"
        ))
    } else {
        Ok(side)
    }
}

/// Adobe's .cube text.
fn cube(text: &str) -> Result<Table, String> {
    let damaged = || DAMAGED.to_string();
    let mut side = None;
    let mut domain = [[0.0f32; 3], [1.0; 3]];
    let mut rows = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match word {
            "TITLE" => {}
            "LUT_3D_SIZE" => {
                side = Some(file_side(rest.trim().parse().map_err(|_| damaged())?)?);
            }
            "DOMAIN_MIN" => domain[0] = numbers(rest).ok_or_else(damaged)?,
            "DOMAIN_MAX" => domain[1] = numbers(rest).ok_or_else(damaged)?,
            "LUT_3D_INPUT_RANGE" => {
                let mut ends = rest.split_whitespace().map(str::parse::<f32>);
                for end in &mut domain {
                    let v = ends.next().and_then(Result::ok).ok_or_else(damaged)?;
                    *end = [v; 3];
                }
            }
            _ if word.starts_with("LUT_1D") => {
                return Err("color lookup with a 1D table".into());
            }
            _ => {
                let limit = side.ok_or_else(damaged)?.pow(3);
                if rows.len() == limit {
                    return Err(damaged());
                }
                rows.push(numbers(line).ok_or_else(damaged)?);
            }
        }
    }
    let side = side.ok_or_else(damaged)?;
    let ordered = (0..3).all(|i| {
        let span = domain[1][i] - domain[0][i];
        span.is_finite() && span > 1e-6
    });
    if rows.len() != side.pow(3) || !ordered {
        return Err(damaged());
    }
    Ok(Table {
        side,
        colors: red_fastest(side, &rows),
        domain,
    })
}

/// Autodesk's .3dl text: a line of input levels, then whole-number colors
/// with blue changing fastest.
fn three_dl(text: &str) -> Result<Table, String> {
    let damaged = || DAMAGED.to_string();
    let mut mesh: Option<Vec<f32>> = None;
    let mut depth = None;
    let mut rows: Vec<[f32; 3]> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', '<']) {
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or_default();
        if first.eq_ignore_ascii_case("mesh") {
            // Lustre: "Mesh", input bits, output bits.
            depth = line
                .split_whitespace()
                .nth(2)
                .and_then(|v| v.parse::<u32>().ok());
            continue;
        }
        // Other words: "3DMESH", "LUT8", "gamma 1.0".
        if first.parse::<f32>().is_err() {
            continue;
        }
        match &mesh {
            None => {
                let mut levels = Vec::new();
                for level in line.split_whitespace() {
                    let level = level.parse::<f32>().ok().filter(|v| v.is_finite());
                    levels.push(level.ok_or_else(damaged)?);
                    if levels.len() > MAX_FILE_SIDE {
                        file_side(levels.len())?;
                    }
                }
                file_side(levels.len())?;
                mesh = Some(levels);
            }
            Some(levels) => {
                if rows.len() == levels.len().pow(3) {
                    return Err(damaged());
                }
                rows.push(numbers(line).ok_or_else(damaged)?);
            }
        }
    }
    let mesh = mesh.ok_or_else(damaged)?;
    let side = mesh.len();
    if rows.len() != side.pow(3) {
        return Err(damaged());
    }
    // 0 64 128 ... 1023: even steps, give or take the rounding.
    let last = mesh[side - 1];
    let even = |(i, v): (usize, &f32)| (v - last * i as f32 / (side - 1) as f32).abs() <= 1.5;
    if last <= 0.0 || !mesh.iter().enumerate().all(even) {
        return Err("color lookup with uneven input levels".into());
    }
    // The file does not say how many bits its colors have: the smallest
    // even depth that holds them, with room for values over white.
    let top = rows.iter().flatten().fold(0.0f32, |a, b| a.max(*b));
    let depth = match depth {
        Some(depth @ 8..=16) => depth,
        _ => [8, 10, 12, 14]
            .into_iter()
            .find(|bits| top < (2u32 << bits) as f32)
            .unwrap_or(16),
    };
    let white = ((1u32 << depth) - 1) as f32;
    Ok(Table {
        side,
        colors: rows.into_iter().map(|c| c.map(|v| v / white)).collect(),
        domain: [[0.0; 3], [1.0; 3]],
    })
}

/// Iridas .look: XML whose LUT element holds its size and little-endian
/// floats as hexadecimal text, red changing fastest.
fn look(text: &str) -> Result<Table, String> {
    let damaged = || DAMAGED.to_string();
    let inside = |text: &str, tag: &str| -> Option<String> {
        let start = text.find(&format!("<{tag}>"))? + tag.len() + 2;
        let end = start + text[start..].find(&format!("</{tag}>"))?;
        Some(text[start..end].to_owned())
    };
    let lut = inside(text, "LUT").ok_or_else(damaged)?;
    let size = inside(&lut, "size").ok_or_else(damaged)?;
    let side = size
        .trim_matches(|c: char| c == '"' || c.is_whitespace())
        .parse()
        .map_err(|_| damaged())?;
    let side = file_side(side)?;
    let data = inside(&lut, "data").ok_or_else(damaged)?;
    let digits: Vec<u8> = data
        .chars()
        .filter(|c| *c != '"' && !c.is_whitespace())
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()
        .ok_or_else(damaged)?;
    if digits.len() != side.pow(3) * 24 {
        return Err(damaged());
    }
    let mut values = digits
        .chunks_exact(8)
        .map(|c| f32::from_le_bytes(std::array::from_fn(|i| c[i * 2] << 4 | c[i * 2 + 1])));
    let rows: Vec<[f32; 3]> = (0..side.pow(3))
        .map(|_| std::array::from_fn(|_| values.next().unwrap_or(0.0)))
        .collect();
    if rows.iter().flatten().any(|v| !v.is_finite()) {
        return Err(damaged());
    }
    Ok(Table {
        side,
        colors: red_fastest(side, &rows),
        domain: [[0.0; 3], [1.0; 3]],
    })
}

/// An ICC profile that changes colors: a device link from RGB to RGB, or an
/// abstract profile, which works in Lab and is applied to sRGB colors.
fn read_profile(data: &[u8], name: &str) -> Result<ColorLookup, String> {
    use moxcms::{DataColorSpace as Space, LutWarehouse, ProfileClass};
    let unread = || "color lookup profile Dudel cannot read".to_string();
    let profile = moxcms::ColorProfile::new_from_slice(data).map_err(|_| unread())?;
    let lab = match (profile.profile_class, profile.color_space, profile.pcs) {
        (ProfileClass::DeviceLink, Space::Rgb, Space::Rgb) => false,
        (ProfileClass::Abstract, Space::Lab, Space::Lab) => true,
        _ => return Err(unread()),
    };
    let table = profile.lut_a_to_b_perceptual.as_ref().ok_or_else(unread)?;
    // Lab in 16-bit tables of the older kind: 0xFF00 is 100% and 255.
    let old_lab = matches!(table, LutWarehouse::Lut(t) if t.lut_type == moxcms::LutType::Lut16);
    let stages = Stages::new(table).ok_or_else(unread)?;
    if !lab {
        if stages.plain() && stages.side <= MAX_SIDE {
            return ColorLookup::new(
                name,
                stages.side,
                stages.clut.iter().copied().map(store).collect(),
            );
        }
        return resample(name, |c| stages.eval(c));
    }
    let scale = if old_lab { 65280.0 / 65535.0 } else { 1.0 };
    resample(name, |c| {
        let [l, a, b] = crate::adjustment::srgb_to_lab_d50(c);
        let out = stages.eval(
            [l / 100.0, (a + 128.0) / 255.0, (b + 128.0) / 255.0]
                .map(|v| v.clamp(0.0, 1.0 / scale) * scale),
        );
        let [l, a, b] = out.map(|v| v / scale);
        crate::adjustment::lab_d50_to_srgb([l * 100.0, a * 255.0 - 128.0, b * 255.0 - 128.0])
            .map(|v| v / 255.0)
    })
}

type Curves = [Vec<f32>; 3];
/// An ICC table's steps for three channels: curves, grid, then for the newer
/// kind curves and a matrix, and output curves. Empty curves change nothing.
struct Stages {
    input: Curves,
    side: usize,
    clut: Vec<[f32; 3]>,
    middle: Curves,
    matrix: Option<([[f64; 3]; 3], [f64; 3])>,
    output: Curves,
}
impl Stages {
    fn new(table: &moxcms::LutWarehouse) -> Option<Self> {
        use moxcms::{LutStore, LutWarehouse};
        let values = |store: &LutStore| -> Vec<f32> {
            match store {
                LutStore::Store8(v) => v.iter().map(|v| f32::from(*v) / 255.0).collect(),
                LutStore::Store16(v) => v.iter().map(|v| f32::from(*v) / 65535.0).collect(),
            }
        };
        let grid = |store: &LutStore, side: usize| -> Option<Vec<[f32; 3]>> {
            let values = values(store);
            (side >= 2 && values.len() == side.checked_pow(3)?.checked_mul(3)?)
                .then(|| values.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
        };
        match table {
            LutWarehouse::Lut(t) => {
                if (t.num_input_channels, t.num_output_channels) != (3, 3) {
                    return None;
                }
                let curves = |store: &LutStore, entries: u16| -> Option<Curves> {
                    let values = values(store);
                    let entries = usize::from(entries);
                    (entries >= 2 && values.len() == entries * 3).then(|| {
                        std::array::from_fn(|c| {
                            simplify(values[c * entries..(c + 1) * entries].to_vec())
                        })
                    })
                };
                let side = usize::from(t.num_clut_grid_points);
                Some(Self {
                    input: curves(&t.input_table, t.num_input_table_entries)?,
                    side,
                    clut: grid(&t.clut_table, side)?,
                    middle: Default::default(),
                    matrix: None,
                    output: curves(&t.output_table, t.num_output_table_entries)?,
                })
            }
            LutWarehouse::Multidimensional(t) => {
                if (t.num_input_channels, t.num_output_channels) != (3, 3) {
                    return None;
                }
                let curves = |list: &[moxcms::ToneReprCurve]| -> Option<Curves> {
                    if list.is_empty() {
                        return Some(Default::default());
                    }
                    let curves: Vec<Vec<f32>> = list.iter().map(sampled).collect::<Option<_>>()?;
                    curves.try_into().ok()
                };
                let side = usize::from(t.grid_points[0]);
                if t.grid_points[..3] != [t.grid_points[0]; 3] {
                    return None;
                }
                // The matrix without a grid is of no use to a lookup.
                let clut = grid(t.clut.as_ref()?, side)?;
                let matrix = (t.matrix.v, t.bias.v);
                let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
                Some(Self {
                    input: curves(&t.a_curves)?,
                    side,
                    clut,
                    middle: curves(&t.m_curves)?,
                    matrix: (matrix != (identity, [0.0; 3])).then_some(matrix),
                    output: curves(&t.b_curves)?,
                })
            }
        }
    }
    /// Only the grid does anything.
    fn plain(&self) -> bool {
        self.matrix.is_none()
            && [&self.input, &self.middle, &self.output]
                .iter()
                .all(|curves| curves.iter().all(Vec::is_empty))
    }
    fn eval(&self, c: [f32; 3]) -> [f32; 3] {
        let curve =
            |curves: &Curves, c: [f32; 3]| std::array::from_fn(|i| interpolate(&curves[i], c[i]));
        let c = tetrahedral(self.side, curve(&self.input, c), |i| self.clut[i]);
        let mut c: [f32; 3] = curve(&self.middle, c);
        if let Some((matrix, bias)) = &self.matrix {
            c = std::array::from_fn(|row| {
                let sum: f64 = (0..3).map(|k| matrix[row][k] * f64::from(c[k])).sum();
                (sum + bias[row]) as f32
            });
        }
        curve(&self.output, c)
    }
}
/// An empty curve for one that changes nothing.
fn simplify(values: Vec<f32>) -> Vec<f32> {
    let last = (values.len() - 1) as f32;
    let straight = values
        .iter()
        .enumerate()
        .all(|(i, v)| (v - i as f32 / last).abs() < 1e-5);
    if straight { Vec::new() } else { values }
}
fn sampled(curve: &moxcms::ToneReprCurve) -> Option<Vec<f32>> {
    use moxcms::ToneReprCurve::{Lut, Parametric};
    match curve {
        Lut(values) if values.is_empty() => return Some(Vec::new()),
        Parametric(values) if values.is_empty() => return None,
        _ => {}
    }
    let curve = curve.make_linear_evaluator().ok()?;
    let values: Vec<f32> = (0..=1024)
        .map(|i| curve.evaluate_value(i as f32 / 1024.0))
        .collect();
    values
        .iter()
        .all(|v| v.is_finite())
        .then(|| simplify(values))
}
fn interpolate(curve: &[f32], v: f32) -> f32 {
    let v = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if curve.len() < 2 {
        return v;
    }
    let x = v * (curve.len() - 1) as f32;
    let i = (x as usize).min(curve.len() - 2);
    curve[i] + (curve[i + 1] - curve[i]) * (x - i as f32)
}

/// The `clrL` block: the table as a .cube file and as the device link
/// profile Photoshop makes from one.
pub fn to_psd(lookup: &ColorLookup) -> Vec<u8> {
    use std::fmt::Write;
    let side = lookup.side;
    let mut text = format!("LUT_3D_SIZE {side}\n");
    for i in 0..lookup.grid.len() {
        // Red changes fastest in the file, slowest in the grid.
        let [b, g, r] = [i / (side * side), i / side % side, i % side];
        let [r, g, b] = lookup.grid[(r * side + g) * side + b].map(|v| f64::from(v) / 65535.0);
        let _ = writeln!(text, "{r:.6} {g:.6} {b:.6}");
    }
    let name = if lookup.name.is_empty() {
        "Color Lookup.cube"
    } else {
        &lookup.name
    };
    let choice = |kind: &str, value: &str| Value::Enum(kind.into(), value.into());
    let items = [
        ("lookupType", choice("colorLookupType", "3DLUT")),
        ("Nm  ", Value::Text(format!("{name}\0"))),
        ("Dthr", Value::Bool(true)),
        ("profile", Value::Data(device_link(lookup))),
        ("LUTFormat", choice("LUTFormatType", "LUTFormatCUBE")),
        ("dataOrder", choice("colorLookupOrder", "rgbOrder")),
        ("tableOrder", choice("colorLookupOrder", "bgrOrder")),
        ("LUT3DFileData", Value::Data(text.into_bytes())),
        ("LUT3DFileName", Value::Text(format!("{name}\0"))),
    ];
    let mut out = vec![0, 1, 0, 0, 0, 16];
    out.extend(crate::psd_vector::encode(&Descriptor {
        class: "null".into(),
        items: items.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    }));
    out
}

/// An ICC version 4 device link from RGB to RGB holding the table.
fn device_link(lookup: &ColorLookup) -> Vec<u8> {
    let text = |text: &str| -> Vec<u8> {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut out = b"mluc\0\0\0\0".to_vec();
        out.extend(1u32.to_be_bytes());
        out.extend(12u32.to_be_bytes());
        out.extend(b"enUS");
        out.extend((units.len() as u32).to_be_bytes());
        out.extend(28u32.to_be_bytes());
        out.extend(units);
        out
    };
    let mut table = b"mft2\0\0\0\0\x03\x03".to_vec();
    table.extend([lookup.side as u8, 0]);
    for i in 0..9 {
        table.extend((if i % 4 == 0 { 0x10000u32 } else { 0 }).to_be_bytes());
    }
    table.extend([0, 2, 0, 2]);
    let straight = [0, 0, 255, 255].repeat(3);
    table.extend(&straight);
    for color in lookup.grid.iter() {
        color.iter().for_each(|v| table.extend(v.to_be_bytes()));
    }
    table.extend(&straight);
    let tags: [(&[u8; 4], Vec<u8>); 4] = [
        (b"desc", text("Color Lookup")),
        (b"cprt", text("No copyright, use freely")),
        (b"pseq", b"pseq\0\0\0\0\0\0\0\0".to_vec()),
        (b"A2B0", table),
    ];
    let mut index = (tags.len() as u32).to_be_bytes().to_vec();
    let mut body = Vec::new();
    let start = 128 + 4 + tags.len() * 12;
    for (key, data) in &tags {
        index.extend(*key);
        index.extend(((start + body.len()) as u32).to_be_bytes());
        index.extend((data.len() as u32).to_be_bytes());
        body.extend(data);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    let mut out = ((start + body.len()) as u32).to_be_bytes().to_vec();
    out.extend([0; 4]);
    out.extend([4, 0, 0, 0]);
    out.extend(b"linkRGB RGB ");
    // A fixed date (2000-01-01), so exports are repeatable.
    for v in [2000u16, 1, 1, 0, 0, 0] {
        out.extend(v.to_be_bytes());
    }
    out.extend(b"acsp");
    out.resize(68, 0);
    // The D50 white every profile names.
    for v in [0xF6D6u32, 0x10000, 0xD32D] {
        out.extend(v.to_be_bytes());
    }
    out.resize(128, 0);
    out.extend(index);
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Different per channel and axis, so swapped axes or channels show.
    fn mapped([r, g, b]: [f32; 3]) -> [f32; 3] {
        [
            0.5 * r + 0.25 * g,
            0.1 + 0.8 * g,
            0.9 * b - 0.4 * r * b + 0.1 * r,
        ]
    }
    fn close(a: [f32; 3], b: [f32; 3], within: f32) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= within)
    }
    fn table(side: usize) -> ColorLookup {
        let grid = (0..side.pow(3))
            .map(|i| {
                let at = [i / (side * side), i / side % side, i % side];
                store(mapped(at.map(|v| v as f32 / (side - 1) as f32)))
            })
            .collect();
        ColorLookup::new("Test.cube", side, grid).unwrap()
    }
    /// A `clrL` block with these descriptor items.
    fn block(items: Vec<(&str, Value)>) -> Vec<u8> {
        let mut out = vec![0, 1, 0, 0, 0, 16];
        out.extend(crate::psd_vector::encode(&Descriptor {
            class: "null".into(),
            items: items.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        }));
        out
    }
    fn text_block(format: &str, text: String) -> Vec<u8> {
        block(vec![
            (
                "LUTFormat",
                Value::Enum("LUTFormatType".into(), format.into()),
            ),
            ("LUT3DFileData", Value::Data(text.into_bytes())),
        ])
    }
    fn profile_block(profile: Vec<u8>) -> Vec<u8> {
        block(vec![("profile", Value::Data(profile))])
    }
    /// A profile holding only a color table tag.
    fn profile(class: &[u8; 4], space: &[u8; 4], tag: Vec<u8>) -> Vec<u8> {
        let mut out = device_link(&table(2));
        out.truncate(128);
        out[12..16].copy_from_slice(class);
        out[16..20].copy_from_slice(space);
        out[20..24].copy_from_slice(space);
        out.extend(1u32.to_be_bytes());
        out.extend(b"A2B0");
        out.extend(144u32.to_be_bytes());
        out.extend((tag.len() as u32).to_be_bytes());
        out.extend(tag);
        let length = (out.len() as u32).to_be_bytes();
        out[..4].copy_from_slice(&length);
        out
    }

    #[test]
    fn colors_blend_between_grid_points() {
        let identity = ColorLookup::new(
            "",
            2,
            (0..8)
                .map(|i| [i >> 2 & 1, i >> 1 & 1, i & 1].map(|v| v * 65535))
                .collect(),
        )
        .unwrap();
        for c in [[0.0; 3], [255.0; 3], [10.0, 200.0, 77.0], [90.0, 90.0, 3.0]] {
            assert!(close(identity.apply(c), c, 1e-3), "{c:?}");
        }
        assert_eq!(identity.apply([-5.0, 300.0, f32::NAN]), [0.0, 255.0, 0.0]);
        let lookup = table(17);
        for c in [[0.2, 0.7, 0.4], [1.0, 0.0, 0.5], [0.33, 0.34, 0.99]] {
            let out = lookup.apply(c.map(|v| v * 255.0)).map(|v| v / 255.0);
            assert!(close(out, mapped(c), 2e-3), "{out:?} {:?}", mapped(c));
        }
    }

    #[test]
    fn file_texts_keep_their_axis_order() {
        let side = 5;
        let at = |r: usize, g: usize, b: usize| mapped([r, g, b].map(|v| v as f32 / 4.0));
        let mut cube = "# comment\r\nTITLE \"A b\"\r\nLUT_3D_SIZE 5\r\n\r\n".to_string();
        let mut look = "<?xml?><look><LUT><size>\"5\"</size><data>\"".to_string();
        let mut lustre = "3DMESH\nMesh 2 12\n0 256 512 767 1023\n".to_string();
        let mut plain = "#x\n0 256 512 767 1023\n".to_string();
        for i in 0..side * side * side {
            let (slow, middle, fast) = (i / 25, i / 5 % 5, i % 5);
            let [r, g, b] = at(fast, middle, slow);
            cube += &format!("{r} {g} {b}\n");
            for v in [r, g, b] {
                v.to_le_bytes()
                    .iter()
                    .for_each(|b| look += &format!("{b:02X}"));
                look += if i % 4 == 0 { "\n" } else { "" };
            }
            let [r, g, b] = at(slow, middle, fast).map(|v| (v * 4095.0).round());
            lustre += &format!("{r} {g} {b}\n");
            plain += &format!("{r} {g} {b}\n");
        }
        look += "\"</data></LUT></look>";
        let expected = table(side);
        for (format, text) in [
            ("LUTFormatCUBE", cube),
            ("LUTFormatLOOK", look),
            ("LUTFormat3DL", lustre),
            ("LUTFormat3DL", plain),
        ] {
            let read = from_psd(&text_block(format, text)).unwrap();
            assert_eq!(read.side(), side);
            for (a, b) in read.grid.iter().zip(expected.grid.iter()) {
                assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= 9), "{format}");
            }
        }
        // Input range other than 0 to 1: resampled to a table over 0 to 1.
        let ranged = "LUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n\
                      0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let read = from_psd(&text_block("LUTFormatCUBE", ranged.into())).unwrap();
        assert!(close(
            read.apply([200.0, 100.0, 50.0]),
            [100.0, 50.0, 25.0],
            0.05
        ));
    }

    #[test]
    fn icc_tables_apply_with_their_curves_and_matrix() {
        // The profile wins over the text.
        let lookup = table(9);
        let read = from_psd(&to_psd(&lookup)).unwrap();
        assert_eq!(read, lookup);

        // lut8: an inverting output curve.
        let mut lut8 = b"mft1\0\0\0\0\x03\x03\x02\0".to_vec();
        lut8.extend([0; 36]);
        (0..3).for_each(|_| lut8.extend(0..=255u8));
        (0..8u8).for_each(|i| lut8.extend([i >> 2 & 1, i >> 1 & 1, i & 1].map(|v| v * 255)));
        (0..3).for_each(|_| lut8.extend((0..=255u8).rev()));
        let read = from_psd(&profile_block(profile(b"link", b"RGB ", lut8))).unwrap();
        assert!(close(
            read.apply([200.0, 100.0, 50.0]),
            [55.0, 155.0, 205.0],
            0.05
        ));

        // lutAToB: gamma 2 going in, identity grid, then red halved.
        let mut mab = b"mAB \0\0\0\0\x03\x03\0\0".to_vec();
        let straight = b"curv\0\0\0\0\0\0\0\0".repeat(3);
        let offsets = [32u32, 68, 116, 152, 196];
        offsets.iter().for_each(|v| mab.extend(v.to_be_bytes()));
        mab.extend(&straight);
        for v in [0x8000u32, 0, 0, 0, 0x10000, 0, 0, 0, 0x10000, 0, 0, 0] {
            mab.extend(v.to_be_bytes());
        }
        mab.extend(&straight);
        mab.extend([2, 2, 2]);
        mab.extend([0; 13]);
        mab.extend([1, 0, 0, 0]);
        (0..8u8).for_each(|i| mab.extend([i >> 2 & 1, i >> 1 & 1, i & 1].map(|v| v * 255)));
        (0..3).for_each(|_| mab.extend(b"curv\0\0\0\0\0\0\0\x01\x02\0\0\0"));
        let read = from_psd(&profile_block(profile(b"link", b"RGB ", mab))).unwrap();
        let square = |v: f32| v * v / 255.0;
        let expected = [square(200.0) / 2.0, square(100.0), square(50.0)];
        assert!(close(read.apply([200.0, 100.0, 50.0]), expected, 0.1));

        // Abstract: Lab in the older 16-bit form, unchanged and then gray.
        let lab = |gray: bool| {
            let mut tag = device_link(&table(2));
            let at = tag.windows(4).rposition(|w| w == b"mft2").unwrap();
            tag.drain(..at);
            for i in 0..8usize {
                let mut color = [i >> 2 & 1, i >> 1 & 1, i & 1].map(|v| v as u16 * 65535);
                if gray {
                    (color[1], color[2]) = (0x8000, 0x8000);
                }
                for (c, v) in color.iter().enumerate() {
                    let at = 64 + (i * 3 + c) * 2;
                    tag[at..at + 2].copy_from_slice(&v.to_be_bytes());
                }
            }
            from_psd(&profile_block(profile(b"abst", b"Lab ", tag))).unwrap()
        };
        let same = lab(false);
        for c in [
            [200.0, 100.0, 50.0],
            [0.0; 3],
            [255.0; 3],
            [20.0, 90.0, 240.0],
        ] {
            assert!(close(same.apply(c), c, 1.0), "{c:?} {:?}", same.apply(c));
        }
        let [r, g, b] = lab(true).apply([200.0, 100.0, 50.0]);
        assert!((r - g).abs() < 1.0 && (g - b).abs() < 1.0 && (90.0..150.0).contains(&g));
    }

    #[test]
    fn unusable_tables_are_named_and_sizes_are_limited() {
        let error =
            |format: &str, text: &str| from_psd(&text_block(format, text.into())).unwrap_err();
        assert!(error("LUTFormatCUBE", "LUT_1D_SIZE 4\n0 0 0\n").contains("1D"));
        for text in [
            "LUT_3D_SIZE 4000000000\n0 0 0\n",
            "LUT_3D_SIZE 99999999999999999999999\n",
            "LUT_3D_SIZE 1\n0 0 0\n",
            "LUT_3D_SIZE 2\n0 0 0\n",
            "LUT_3D_SIZE 2\nnan 0 0\n",
            "0 0 0\n",
        ] {
            let error = error("LUTFormatCUBE", text);
            assert!(
                error.contains("entries a side") || error == DAMAGED,
                "{error}"
            );
        }
        let uneven = format!("0 100 1023\n{}", "0 0 0\n".repeat(27));
        assert!(error("LUTFormat3DL", &uneven).contains("uneven"));
        assert_eq!(error("LUTFormat3DL", "0 1023\n0 0 0\n"), DAMAGED);
        assert_eq!(error("LUTFormatLOOK", "<LUT><size>\"2\"</size>"), DAMAGED);
        // No file chosen yet, and a profile of another kind.
        assert!(from_psd(&block(vec![])).unwrap_err().contains("without"));
        let display = profile(b"mntr", b"RGB ", Vec::new());
        assert!(
            from_psd(&profile_block(display))
                .unwrap_err()
                .contains("profile")
        );
    }

    #[test]
    fn damaged_blocks_never_panic() {
        let whole = to_psd(&table(2));
        for end in 0..whole.len() {
            assert!(from_psd(&whole[..end]).is_err(), "{end}");
        }
        let text = text_block("LUTFormatCUBE", {
            let rows = "0.5 0.25 1\n".repeat(8);
            format!("LUT_3D_SIZE 2\n{rows}")
        });
        for block in [whole, text] {
            for at in 0..block.len() {
                for value in [0, 0x7f, 0xff] {
                    let mut damaged = block.clone();
                    damaged[at] = value;
                    // Either outcome is fine; a finished table is in range.
                    if let Ok(lookup) = from_psd(&damaged) {
                        assert!(lookup.apply([90.0; 3]).iter().all(|v| v.is_finite()));
                    }
                }
            }
        }
    }

    /// Copying a layer copies its table, and the project must still save.
    #[test]
    fn a_project_holds_many_copies_of_the_largest_table() {
        // Noise packs worst.
        let mut state = 1u32;
        let grid = (0..MAX_SIDE.pow(3))
            .map(|_| {
                std::array::from_fn(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 16) as u16
                })
            })
            .collect();
        let lookup = ColorLookup::new("Noise", MAX_SIDE, grid).unwrap();
        assert!(lookup.saved_len() * 12 > 16 << 20);
        let mut doc = crate::document::Document::new(2, 1);
        for n in 0..12 {
            let mut layer = crate::document::Layer::raster(format!("Look {n}"), 2, 1);
            layer.adjustment = Some(crate::adjustment::Adjustment::new(
                crate::adjustment::Settings::ColorLookup(lookup.clone()),
            ));
            doc.layers.push(layer);
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("looks.dudel");
        crate::storage::save_project(&path, &doc).unwrap();
        let back = crate::storage::load_project(&path).unwrap();
        assert_eq!(back.layers.len(), 13);
        assert_eq!(back.layers[12].adjustment, doc.layers[12].adjustment);
    }

    #[test]
    fn projects_keep_tables_and_reject_damaged_ones() {
        let lookup = table(17);
        let json = serde_json::to_string(&lookup).unwrap();
        assert_eq!(serde_json::from_str::<ColorLookup>(&json).unwrap(), lookup);
        assert!(json.len() < 17 * 17 * 17 * 6, "{}", json.len());
        for damaged in [
            json.replace("\"side\":17", "\"side\":16"),
            json.replace("\"side\":17", "\"side\":18"),
            json.replace("\"side\":17", "\"side\":4000000000"),
            r#"{"name":"","side":2,"grid":"AAAA"}"#.into(),
            r#"{"name":"","side":2,"grid":"é"}"#.into(),
        ] {
            assert!(serde_json::from_str::<ColorLookup>(&damaged).is_err());
        }
        // Through a saved project, under the header older builds check.
        let mut doc = crate::document::Document::new(2, 1);
        doc.layers[0]
            .pixels
            .writer()
            .rgba_mut(0)
            .copy_from_slice(&[200, 100, 50, 255]);
        let mut layer = crate::document::Layer::raster("Look".into(), 2, 1);
        layer.adjustment = Some(crate::adjustment::Adjustment::new(
            crate::adjustment::Settings::ColorLookup(lookup.clone()),
        ));
        doc.layers.push(layer);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("look.dudel");
        crate::storage::save_project(&path, &doc).unwrap();
        assert!(
            std::fs::read(&path)
                .unwrap()
                .starts_with(crate::tile_project::STYLE_MAGIC)
        );
        let back = crate::storage::load_project(&path).unwrap();
        assert_eq!(back.layers[1].adjustment, doc.layers[1].adjustment);
        let expected = lookup.apply([200.0, 100.0, 50.0]).map(|v| v.round() as u8);
        assert_eq!(back.composite_transparent()[..3], expected);
    }
}
