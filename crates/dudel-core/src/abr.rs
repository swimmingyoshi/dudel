//! Photoshop brush files (`.abr`): each brush's tip and, where the file
//! keeps them, its name, diameter, spacing, angle, roundness and hardness.
//!
//! Two layouts exist. Versions 1 and 2 (Photoshop 6 and older) list the
//! brushes one after another, each a computed round brush or a sampled
//! tip. Versions 6 and later keep the sampled tips in an `8BIM samp`
//! section and the brushes themselves, with their settings, in an
//! `8BIM desc` action descriptor that names each tip by its id. Dynamics,
//! dual brushes, textures and colour settings are not read.
use crate::brush::{Blend, Brush, Tip, TipImage};

/// Larger tips than Photoshop allows are refused as damaged.
const MAX_SIDE: usize = 5000;
/// At most as many brushes as a Dudel library holds.
pub const MAX_BRUSHES: usize = 512;
/// Dudel tips are at most this wide and high.
const TIP_SIDE: u32 = 128;

/// One brush read from the file, before it becomes a Dudel brush.
#[derive(Clone, Default, PartialEq)]
pub struct AbrBrush {
    pub name: Option<String>,
    /// The tip, scaled to fit Dudel; None for a computed round brush.
    pub tip: Option<TipImage>,
    /// Diameter in pixels.
    pub diameter: Option<f32>,
    /// Spacing as a fraction of the diameter.
    pub spacing: Option<f32>,
    /// 0 soft to 1 hard, for round brushes.
    pub hardness: Option<f32>,
    /// Degrees, counterclockwise as in Photoshop.
    pub angle: Option<f32>,
    /// 0 to 1, how round the tip is.
    pub roundness: Option<f32>,
}

/// Read an `.abr` file's brushes, in the file's order.
pub fn read(bytes: &[u8]) -> Result<Vec<AbrBrush>, String> {
    let mut r = Reader::new(bytes);
    let version = r.u16()?;
    match version {
        1 | 2 => read_v12(&mut r, version),
        6..=10 => read_v6(&mut r),
        _ => Err(format!(
            "This is not a Photoshop brush file Dudel can read (version {version})"
        )),
    }
}

/// Dudel brushes from an `.abr` file; `stem` names brushes the file leaves
/// unnamed.
pub fn brushes(bytes: &[u8], stem: &str) -> Result<Vec<Brush>, String> {
    let found = read(bytes)?;
    if found.is_empty() {
        return Err("The brush file holds no brushes Dudel can use".into());
    }
    let stem = stem.trim();
    let stem = if stem.is_empty() {
        "Photoshop brush"
    } else {
        stem
    };
    Ok(found
        .into_iter()
        .enumerate()
        .map(|(n, abr)| to_brush(abr, &format!("{stem} {}", n + 1)))
        .collect())
}

fn to_brush(abr: AbrBrush, fallback: &str) -> Brush {
    let name: String = abr
        .name
        .as_deref()
        .map(|n| n.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| fallback.to_owned());
    let name = name.chars().take(60).collect();
    let sampled = abr.tip.is_some();
    let natural = abr
        .tip
        .as_ref()
        .map_or(30.0, |t| t.width.max(t.height) as f32);
    let mut brush = Brush {
        name,
        tags: "photoshop".into(),
        size: abr.diameter.unwrap_or(natural).clamp(1.0, 300.0),
        opacity: 1.0,
        flow: 1.0,
        spacing: abr.spacing.unwrap_or(0.25).clamp(0.02, 1.0),
        hardness: if sampled {
            1.0
        } else {
            abr.hardness.unwrap_or(1.0).clamp(0.0, 1.0)
        },
        angle: abr.angle.unwrap_or(0.0).clamp(-180.0, 180.0),
        aspect: abr.roundness.unwrap_or(1.0).clamp(0.05, 1.0),
        blend: Blend::Paint,
        ..Brush::default()
    };
    if let Some(tip) = abr.tip {
        brush.tip = Tip::Image;
        brush.image = Some(tip);
    }
    brush
}

fn read_v12(r: &mut Reader, version: u16) -> Result<Vec<AbrBrush>, String> {
    let count = usize::from(r.u16()?);
    let mut out = Vec::new();
    for _ in 0..count {
        let kind = r.u16()?;
        let size = r.u32()? as usize;
        let next = r.pos.checked_add(size).ok_or_else(damaged)?;
        if next > r.bytes.len() {
            return Err(damaged());
        }
        match kind {
            // Computed: a round brush described by numbers.
            1 => {
                r.skip(4)?;
                let spacing = r.u16()?;
                let diameter = r.u16()?;
                let roundness = r.u16()?;
                let angle = r.i16()?;
                let hardness = r.u16()?;
                out.push(AbrBrush {
                    diameter: Some(f32::from(diameter)),
                    spacing: (spacing > 0).then(|| f32::from(spacing) / 100.0),
                    roundness: Some(f32::from(roundness) / 100.0),
                    angle: Some(f32::from(angle)),
                    hardness: Some(f32::from(hardness) / 100.0),
                    ..AbrBrush::default()
                });
            }
            2 => {
                r.skip(4)?;
                let spacing = r.u16()?;
                let name = if version == 2 {
                    Some(r.unicode()?)
                } else {
                    None
                };
                r.skip(1 + 8)?;
                if let Some(tip) = read_tip(r)? {
                    out.push(AbrBrush {
                        name,
                        tip: Some(tip),
                        spacing: (spacing > 0).then(|| f32::from(spacing) / 100.0),
                        ..AbrBrush::default()
                    });
                }
            }
            _ => {}
        }
        if out.len() == MAX_BRUSHES {
            break;
        }
        r.pos = next;
    }
    Ok(out)
}

fn read_v6(r: &mut Reader) -> Result<Vec<AbrBrush>, String> {
    let subversion = r.u16()?;
    if !matches!(subversion, 1 | 2) {
        return Err(format!(
            "This Photoshop brush file uses a layout Dudel cannot read yet ({subversion})"
        ));
    }
    let (mut samp, mut desc) = (None, None);
    while r.left() >= 12 {
        if r.take(4)? != b"8BIM" {
            break;
        }
        let key: [u8; 4] = r.take(4)?.try_into().unwrap();
        let size = r.u32()? as usize;
        let start = r.pos;
        let end = start.checked_add(size).ok_or_else(damaged)?;
        if end > r.bytes.len() {
            return Err(damaged());
        }
        match &key {
            b"samp" => samp = Some((start, end)),
            b"desc" => desc = Some((start, end)),
            _ => {}
        }
        r.pos = end;
    }
    let Some((start, end)) = samp else {
        return Err("The brush file holds no brush tips".into());
    };
    // Tips by id, in the file's order.
    let mut tips: Vec<(String, Option<TipImage>)> = Vec::new();
    let mut s = Reader::new(&r.bytes[..end]);
    s.pos = start;
    while s.pos + 4 <= end && tips.len() < MAX_BRUSHES {
        let size = s.u32()? as usize;
        let next = s.pos.checked_add((size + 3) & !3).ok_or_else(damaged)?;
        let id_len = usize::from(s.u8()?);
        let id = String::from_utf8_lossy(s.take(id_len)?).into_owned();
        s.skip(if subversion == 1 { 10 } else { 264 })?;
        let tip = read_tip(&mut s)?;
        tips.push((id, tip));
        s.pos = next.min(end);
    }
    let listed = desc
        .and_then(|(start, end)| {
            let mut d = Reader::new(&r.bytes[..end]);
            d.pos = start;
            d.u32().ok()?;
            descriptor(&mut d, 0).ok()
        })
        .map(|top| listed_brushes(&top))
        .unwrap_or_default();
    let mut used = vec![false; tips.len()];
    let mut out = Vec::new();
    for (name, settings, id) in listed {
        let tip = match &id {
            Some(id) => {
                let Some(n) = tips.iter().position(|(t, _)| t == id) else {
                    continue;
                };
                used[n] = true;
                match &tips[n].1 {
                    Some(tip) => Some(tip.clone()),
                    None => continue,
                }
            }
            None => None,
        };
        out.push(AbrBrush {
            name,
            tip,
            ..settings
        });
        if out.len() == MAX_BRUSHES {
            return Ok(out);
        }
    }
    // Tips no listed brush uses still come in, as plain brushes.
    for ((_, tip), used) in tips.into_iter().zip(used) {
        if let (Some(tip), false) = (tip, used) {
            if out.len() == MAX_BRUSHES {
                break;
            }
            out.push(AbrBrush {
                tip: Some(tip),
                ..AbrBrush::default()
            });
        }
    }
    Ok(out)
}

/// Each brush the descriptor lists: its name, settings and tip id (None
/// for a computed round brush).
fn listed_brushes(top: &[(String, Value)]) -> Vec<(Option<String>, AbrBrush, Option<String>)> {
    let Some(Value::List(list)) = find(top, "Brsh") else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let Value::Desc(item) = item else {
                return None;
            };
            let name = match find(item, "Nm  ") {
                Some(Value::Text(name)) => Some(name.clone()),
                _ => None,
            };
            let Some(Value::Desc(tip)) = find(item, "Brsh") else {
                return None;
            };
            let number = |key: &str| match find(tip, key) {
                Some(Value::Number(v)) => Some(*v as f32),
                _ => None,
            };
            let id = match find(tip, "sampledData") {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            };
            let settings = AbrBrush {
                diameter: number("Dmtr").filter(|v| *v > 0.0),
                spacing: number("Spcn").filter(|v| *v > 0.0).map(|v| v / 100.0),
                hardness: number("Hrdn").map(|v| v / 100.0),
                angle: number("Angl"),
                roundness: number("Rndn").map(|v| v / 100.0),
                ..AbrBrush::default()
            };
            Some((name, settings, id))
        })
        .collect()
}

fn find<'a>(items: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// A sampled tip: bounds, depth, compression and the image, scaled to fit
/// Dudel; None when it holds no ink.
fn read_tip(r: &mut Reader) -> Result<Option<TipImage>, String> {
    let top = r.i32()?;
    let left = r.i32()?;
    let bottom = r.i32()?;
    let right = r.i32()?;
    let depth = r.u16()?;
    let compression = r.u8()?;
    let (width, height) = (
        right.checked_sub(left).ok_or_else(damaged)?,
        bottom.checked_sub(top).ok_or_else(damaged)?,
    );
    if width <= 0 || height <= 0 || width as usize > MAX_SIDE || height as usize > MAX_SIDE {
        return Err(damaged());
    }
    let (width, height) = (width as usize, height as usize);
    let bytes_per = match depth {
        8 => 1,
        16 => 2,
        _ => return Err(format!("Brush tips of depth {depth} are not supported")),
    };
    let row = width * bytes_per;
    let raw = match compression {
        0 => r.take(row * height)?.to_vec(),
        1 => {
            let mut counts = Vec::with_capacity(height);
            for _ in 0..height {
                counts.push(usize::from(r.u16()?));
            }
            let mut out = Vec::with_capacity(row * height);
            for count in counts {
                unpack_row(r.take(count)?, row, &mut out);
            }
            out
        }
        _ => return Err(damaged()),
    };
    // Sixteen-bit tips keep their high bytes.
    let ink: Vec<u8> = raw.chunks_exact(bytes_per).map(|c| c[0]).collect();
    Ok(fit_tip(ink, width, height))
}

/// One PackBits row, padded or cut to `row` bytes.
fn unpack_row(mut data: &[u8], row: usize, out: &mut Vec<u8>) {
    let end = out.len() + row;
    while let Some((&n, rest)) = data.split_first() {
        data = rest;
        let n = n as i8;
        if n >= 0 {
            let take = (n as usize + 1).min(data.len());
            out.extend_from_slice(&data[..take]);
            data = &data[take..];
        } else if n != -128 {
            let Some((&value, rest)) = data.split_first() else {
                break;
            };
            data = rest;
            out.extend(std::iter::repeat_n(value, (1 - i32::from(n)) as usize));
        }
        if out.len() >= end {
            break;
        }
    }
    out.resize(end, 0);
}

/// Scale a tip to fit 128 × 128, centered in a square as image tips are.
fn fit_tip(ink: Vec<u8>, width: usize, height: usize) -> Option<TipImage> {
    if ink.iter().all(|v| *v == 0) {
        return None;
    }
    let image = image::GrayImage::from_raw(width as u32, height as u32, ink)?;
    let scale = (TIP_SIDE as f32 / width.max(height) as f32).min(1.0);
    let resized = image::imageops::resize(
        &image,
        (width as f32 * scale).round().max(1.0) as u32,
        (height as f32 * scale).round().max(1.0) as u32,
        image::imageops::FilterType::Triangle,
    );
    let side = resized.width().max(resized.height());
    let (ox, oy) = ((side - resized.width()) / 2, (side - resized.height()) / 2);
    let mut alpha = vec![0u8; (side * side) as usize];
    for (x, y, pixel) in resized.enumerate_pixels() {
        alpha[((y + oy) * side + x + ox) as usize] = pixel[0];
    }
    if alpha.iter().all(|v| *v == 0) {
        return None;
    }
    let tip = TipImage {
        width: side as usize,
        height: side as usize,
        alpha: alpha.into(),
    };
    tip.validate().ok()?;
    Some(tip)
}

/// What an action descriptor holds, as far as brushes need.
#[derive(Clone, Debug)]
enum Value {
    Desc(Vec<(String, Value)>),
    List(Vec<Value>),
    Number(f64),
    Text(String),
    Other,
}

/// Deeper nesting is refused as damaged.
const MAX_DEPTH: usize = 32;

fn descriptor(r: &mut Reader, depth: usize) -> Result<Vec<(String, Value)>, String> {
    if depth > MAX_DEPTH {
        return Err(damaged());
    }
    r.unicode()?;
    key(r)?;
    let count = r.u32()? as usize;
    let mut items = Vec::new();
    for _ in 0..count {
        let name = key(r)?;
        let value = value(r, depth)?;
        items.push((name, value));
    }
    Ok(items)
}

fn value(r: &mut Reader, depth: usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err(damaged());
    }
    let kind: [u8; 4] = r.take(4)?.try_into().unwrap();
    Ok(match &kind {
        b"Objc" | b"GlbO" => Value::Desc(descriptor(r, depth + 1)?),
        b"VlLs" => {
            let count = r.u32()? as usize;
            let mut list = Vec::new();
            for _ in 0..count {
                list.push(value(r, depth + 1)?);
            }
            Value::List(list)
        }
        b"doub" => Value::Number(r.f64()?),
        b"UntF" => {
            r.skip(4)?;
            Value::Number(r.f64()?)
        }
        b"long" => Value::Number(f64::from(r.i32()?)),
        b"comp" => {
            r.skip(8)?;
            Value::Other
        }
        b"bool" => {
            r.skip(1)?;
            Value::Other
        }
        b"TEXT" => Value::Text(r.unicode()?),
        b"enum" => {
            key(r)?;
            key(r)?;
            Value::Other
        }
        b"type" | b"GlbC" => {
            r.unicode()?;
            key(r)?;
            Value::Other
        }
        b"tdta" | b"alis" => {
            let size = r.u32()? as usize;
            r.skip(size)?;
            Value::Other
        }
        // References and anything newer: the rest cannot be found again.
        _ => return Err(damaged()),
    })
}

/// A descriptor key: four letters, or a longer name given its length.
fn key(r: &mut Reader) -> Result<String, String> {
    let len = r.u32()? as usize;
    let len = if len == 0 { 4 } else { len };
    if len > 4096 {
        return Err(damaged());
    }
    Ok(String::from_utf8_lossy(r.take(len)?).into_owned())
}

fn damaged() -> String {
    "The brush file is damaged or cut short".into()
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.left() {
            return Err(damaged());
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// A UTF-16 string given its length in characters, ending in a zero
    /// the string leaves out.
    fn unicode(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > 1 << 20 {
            return Err(damaged());
        }
        let units: Vec<u16> = self
            .take(len * 2)?
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Big-endian file builder for tests.
    #[derive(Default)]
    pub(crate) struct Out(pub Vec<u8>);
    impl Out {
        pub fn u8(&mut self, v: u8) -> &mut Self {
            self.0.push(v);
            self
        }
        pub fn u16(&mut self, v: u16) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn i16(&mut self, v: i16) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn u32(&mut self, v: u32) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn i32(&mut self, v: i32) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn f64(&mut self, v: f64) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
            self.0.extend_from_slice(v);
            self
        }
        pub fn unicode(&mut self, s: &str) -> &mut Self {
            let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
            self.u32(units.len() as u32);
            for u in units {
                self.u16(u);
            }
            self
        }
        pub fn key(&mut self, k: &str) -> &mut Self {
            if k.len() == 4 {
                self.u32(0)
            } else {
                self.u32(k.len() as u32)
            }
            .bytes(k.as_bytes())
        }
        /// A tip's bounds, depth and data.
        pub fn tip(&mut self, width: i32, height: i32, rle: bool, ink: &[u8]) -> &mut Self {
            self.i32(0).i32(0).i32(height).i32(width).u16(8);
            if rle {
                self.u8(1);
                // Each row as literal runs of at most 128 bytes.
                let rows: Vec<Vec<u8>> = ink
                    .chunks(width as usize)
                    .map(|row| {
                        let mut packed = Vec::new();
                        for run in row.chunks(128) {
                            packed.push((run.len() - 1) as u8);
                            packed.extend_from_slice(run);
                        }
                        packed
                    })
                    .collect();
                for row in &rows {
                    self.u16(row.len() as u16);
                }
                for row in &rows {
                    self.bytes(row);
                }
            } else {
                self.u8(0).bytes(ink);
            }
            self
        }
    }

    /// A small disc of ink, `side` pixels square.
    fn disc(side: usize) -> Vec<u8> {
        let c = (side as f32 - 1.0) / 2.0;
        (0..side * side)
            .map(|i| {
                let (x, y) = ((i % side) as f32 - c, (i / side) as f32 - c);
                if x.hypot(y) <= c { 255 } else { 0 }
            })
            .collect()
    }

    #[test]
    fn version_2_files_give_named_sampled_and_computed_brushes() {
        let mut body = Out::default();
        body.u32(0).u16(30).unicode("Leaf").u8(1).bytes(&[0; 8]);
        body.tip(20, 20, true, &disc(20));
        let mut file = Out::default();
        file.u16(2).u16(2);
        // A computed brush: 40 px, 25% spacing, 50% round, 30°, 80% hard.
        file.u16(1)
            .u32(14)
            .u32(0)
            .u16(25)
            .u16(40)
            .u16(50)
            .i16(30)
            .u16(80);
        file.u16(2).u32(body.0.len() as u32).bytes(&body.0);
        let found = read(&file.0).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found[0].tip.is_none());
        assert_eq!(found[0].diameter, Some(40.0));
        assert_eq!(found[0].roundness, Some(0.5));
        assert_eq!(found[0].hardness, Some(0.8));
        assert_eq!(found[1].name.as_deref(), Some("Leaf"));
        assert_eq!(found[1].spacing, Some(0.3));
        let tip = found[1].tip.as_ref().unwrap();
        assert_eq!((tip.width, tip.height), (20, 20));
        assert_eq!(tip.alpha[10 * 20 + 10], 255);
        assert_eq!(tip.alpha[0], 0);
        let brushes = brushes(&file.0, "Nature").unwrap();
        assert_eq!(brushes[0].name, "Nature 1");
        assert_eq!(brushes[0].tip, Tip::Round);
        assert_eq!(brushes[0].angle, 30.0);
        assert_eq!(brushes[1].name, "Leaf");
        assert_eq!(brushes[1].tip, Tip::Image);
        for brush in &brushes {
            brush.validate().unwrap();
        }
    }

    /// A version 6 file: two tips in `samp`, and a `desc` listing a
    /// computed brush and one of the tips, by id, with its settings.
    pub(crate) fn version_6_file() -> Vec<u8> {
        let mut samp = Out::default();
        for (id, side) in [("tip-one", 300usize), ("tip-two", 12)] {
            let mut item = Out::default();
            item.u8(id.len() as u8)
                .bytes(id.as_bytes())
                .bytes(&[0; 264]);
            item.tip(side as i32, side as i32, side > 100, &disc(side));
            samp.u32(item.0.len() as u32).bytes(&item.0);
            while samp.0.len() % 4 != 0 {
                samp.u8(0);
            }
        }
        let unit = |o: &mut Out, k: &str, unit: &[u8; 4], v: f64| {
            o.key(k).bytes(b"UntF").bytes(unit).f64(v);
        };
        let mut desc = Out::default();
        desc.u32(16).unicode("").key("null").u32(1);
        desc.key("Brsh").bytes(b"VlLs").u32(2);
        // A computed brush.
        desc.bytes(b"Objc").unicode("").key("brushPreset").u32(2);
        desc.key("Nm  ").bytes(b"TEXT").unicode("Hard round");
        desc.key("Brsh")
            .bytes(b"Objc")
            .unicode("")
            .key("computedBrush")
            .u32(3);
        unit(&mut desc, "Dmtr", b"#Pxl", 19.0);
        unit(&mut desc, "Hrdn", b"#Prc", 100.0);
        desc.key("Intr").bytes(b"bool").u8(1);
        // A sampled brush using the first tip.
        desc.bytes(b"Objc").unicode("").key("brushPreset").u32(3);
        desc.key("Nm  ").bytes(b"TEXT").unicode("Big splatter");
        desc.key("useTipDynamics").bytes(b"bool").u8(0);
        desc.key("Brsh")
            .bytes(b"Objc")
            .unicode("")
            .key("sampledBrush")
            .u32(5);
        unit(&mut desc, "Dmtr", b"#Pxl", 250.0);
        unit(&mut desc, "Spcn", b"#Prc", 40.0);
        unit(&mut desc, "Angl", b"#Ang", -45.0);
        unit(&mut desc, "Rndn", b"#Prc", 70.0);
        desc.key("sampledData").bytes(b"TEXT").unicode("tip-one");
        let mut file = Out::default();
        file.u16(6).u16(2);
        file.bytes(b"8BIMsamp")
            .u32(samp.0.len() as u32)
            .bytes(&samp.0);
        file.bytes(b"8BIMpatt").u32(0);
        file.bytes(b"8BIMdesc")
            .u32(desc.0.len() as u32)
            .bytes(&desc.0);
        file.0
    }

    #[test]
    fn version_6_files_follow_the_descriptor_and_keep_unlisted_tips() {
        let found = read(&version_6_file()).unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].name.as_deref(), Some("Hard round"));
        assert!(found[0].tip.is_none());
        assert_eq!(found[0].diameter, Some(19.0));
        assert_eq!(found[0].hardness, Some(1.0));
        assert_eq!(found[1].name.as_deref(), Some("Big splatter"));
        assert_eq!(found[1].spacing, Some(0.4));
        assert_eq!(found[1].angle, Some(-45.0));
        assert_eq!(found[1].roundness, Some(0.7));
        // The 300 px tip, read from PackBits rows, fits in 128.
        let big = found[1].tip.as_ref().unwrap();
        assert_eq!((big.width, big.height), (128, 128));
        assert!(big.alpha[64 * 128 + 64] > 250);
        assert_eq!(big.alpha[0], 0);
        // The tip no brush lists comes in unnamed.
        assert_eq!(found[2].name, None);
        assert_eq!(found[2].tip.as_ref().unwrap().width, 12);
        let brushes = brushes(&version_6_file(), "Splatters").unwrap();
        assert_eq!(brushes[1].size, 250.0);
        assert_eq!(brushes[1].aspect, 0.7);
        assert_eq!(brushes[2].name, "Splatters 3");
        for brush in &brushes {
            brush.validate().unwrap();
        }
    }

    #[test]
    fn damaged_and_foreign_files_are_refused_without_panicking() {
        assert!(read(b"").is_err());
        assert!(
            read(b"PK\x03\x04")
                .err()
                .is_some_and(|e| e.contains("not a Photoshop brush"))
        );
        let file = version_6_file();
        for cut in [3, 10, 40, 400, file.len() / 2, file.len() - 3] {
            let _ = read(&file[..cut]);
        }
        // Every byte flipped in turn: errors, never a panic.
        for i in (0..file.len()).step_by(7) {
            let mut bad = file.clone();
            bad[i] ^= 0xA5;
            let _ = read(&bad);
        }
        // A tip claiming to be enormous is refused.
        let mut huge = Out::default();
        huge.u16(1)
            .u16(1)
            .u16(2)
            .u32(64)
            .u32(0)
            .u16(25)
            .u8(1)
            .bytes(&[0; 8]);
        huge.i32(0).i32(0).i32(90_000).i32(90_000).u16(8).u8(0);
        assert!(read(&huge.0).is_err());
    }

    /// Read a real `.abr` file named by DUDEL_ABR and list its brushes.
    #[test]
    #[ignore = "needs a Photoshop brush file in DUDEL_ABR"]
    fn reads_a_real_photoshop_brush_file() {
        let path = std::env::var("DUDEL_ABR").expect("DUDEL_ABR");
        let bytes = std::fs::read(&path).unwrap();
        let found = read(&bytes).unwrap();
        for (n, brush) in found.iter().enumerate() {
            let tip = brush.tip.as_ref().map(|t| {
                let ink = t.alpha.iter().filter(|a| **a > 0).count();
                format!("{}x{} ink {ink}", t.width, t.height)
            });
            println!(
                "{n}: {:?} tip {:?} diameter {:?} spacing {:?} angle {:?} round {:?}",
                brush.name, tip, brush.diameter, brush.spacing, brush.angle, brush.roundness
            );
        }
        // DUDEL_ABR_SHEET: every tip on one image, ink dark on white.
        if let Ok(out) = std::env::var("DUDEL_ABR_SHEET") {
            let tips: Vec<&TipImage> = found.iter().filter_map(|b| b.tip.as_ref()).collect();
            let columns = 8u32;
            let rows = (tips.len() as u32).div_ceil(columns).max(1);
            let mut sheet =
                image::GrayImage::from_pixel(columns * 132, rows * 132, image::Luma([255]));
            for (n, tip) in tips.iter().enumerate() {
                let (ox, oy) = ((n as u32 % columns) * 132, (n as u32 / columns) * 132);
                for y in 0..tip.height {
                    for x in 0..tip.width {
                        let a = tip.alpha[y * tip.width + x];
                        sheet.put_pixel(ox + x as u32, oy + y as u32, image::Luma([255 - a]));
                    }
                }
            }
            sheet.save(out).unwrap();
        }
        let brushes = brushes(&bytes, "Real").unwrap();
        for brush in &brushes {
            brush.validate().unwrap();
        }
        assert!(!brushes.is_empty());
    }
}
