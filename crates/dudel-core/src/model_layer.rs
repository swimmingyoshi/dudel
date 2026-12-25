//! 3D layers: a layer that keeps a model and how it is seen (camera, light,
//! shading, look). Its pixels are the model drawn at canvas size, as a text
//! layer's pixels are its words, and other pixel edits are refused.
//!
//! Models are embedded in the project once each, however many layers use
//! them, in Dudel's own compact form (`encode_mesh`): points, triangles,
//! materials and their textures as PNG. A model is known by `key`, taken
//! from its encoded bytes.
use crate::{
    document::Document,
    mesh::{Material, Mesh, Texture, Vertex},
    mesh_render::{Camera, Look, Placement, Shading},
    pixels::Pixels,
};
use std::{collections::BTreeMap, io::Read, sync::Arc};

pub const BLOCKER: &str = "This is a 3D layer — change its view with the Pointer tool, or rasterize it (Layer menu) to edit its pixels";

/// Project trailer holding the embedded models, after everything else.
pub const TRAILER: &[u8; 5] = b"MDLS\x01";
const MAGIC: &[u8; 4] = b"DMDL";
const VERSION: u32 = 1;
/// Largest encoded model; the importers take files up to 512 MB.
pub const MAX_ENCODED: usize = 768 << 20;
/// Models in one project.
pub const MAX_MODELS: usize = 64;
const MAX_NAME: usize = 1024;

/// A model embedded in a document.
#[derive(Debug)]
pub struct StoredModel {
    pub name: String,
    pub mesh: Arc<Mesh>,
    /// `encode_mesh` of it, written into the project as is.
    pub bytes: Arc<Vec<u8>>,
    pub key: String,
}

impl StoredModel {
    pub fn new(name: &str, mesh: Arc<Mesh>) -> Result<Self, String> {
        let bytes = encode_mesh(name, &mesh)?;
        Ok(Self {
            name: clip_name(name),
            key: key_of(&bytes),
            mesh,
            bytes: Arc::new(bytes),
        })
    }
    pub fn decode(bytes: Vec<u8>) -> Result<Self, String> {
        let (name, mesh) = decode_mesh(&bytes)?;
        Ok(Self {
            name,
            key: key_of(&bytes),
            mesh: Arc::new(mesh),
            bytes: Arc::new(bytes),
        })
    }
}

/// The document's embedded models by key.
pub type Models = BTreeMap<String, Arc<StoredModel>>;

fn key_of(bytes: &[u8]) -> String {
    let mut hash = crate::sha256::Sha256::new();
    hash.update(bytes);
    hash.finish()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn clip_name(name: &str) -> String {
    let name = name.trim();
    let mut end = name.len().min(MAX_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    if end == 0 {
        "3D model".into()
    } else {
        name[..end].into()
    }
}

/// How a 3D layer is seen.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct View {
    pub camera: Camera,
    pub shading: Shading,
    /// Where the light comes from, turned and raised like the camera.
    pub light: [f32; 2],
    /// Plain light gray instead of the model's colors and textures.
    #[serde(default)]
    pub clay: bool,
    /// Whole texture pixels instead of smoothed ones.
    #[serde(default)]
    pub sharp: bool,
}

impl Default for View {
    fn default() -> Self {
        let look = Look::default();
        Self {
            camera: Camera::default(),
            shading: look.shading,
            light: look.light,
            clay: false,
            sharp: false,
        }
    }
}

impl View {
    pub fn validate(&self) -> Result<(), String> {
        let c = &self.camera;
        let finite = [c.yaw, c.pitch, c.distance, c.field]
            .iter()
            .chain(&c.target)
            .chain(&self.light)
            .all(|v| v.is_finite());
        if !finite
            || !(0.01..=100.0).contains(&c.distance)
            || !(1f32.to_radians()..=170f32.to_radians()).contains(&c.field)
            || c.pitch.abs() > 1.6
            || c.target.iter().any(|v| v.abs() > 100.0)
            || self.light.iter().any(|v| v.abs() > 100.0)
        {
            return Err("Invalid 3D layer view".into());
        }
        Ok(())
    }
    pub fn look(&self) -> Look {
        Look {
            shading: self.shading,
            light: self.light,
            sharp: self.sharp,
            paint: None,
            clay: self.clay,
            focus: None,
        }
    }
}

/// What a 3D layer keeps.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelLayer {
    /// The embedded model's key in `Document::models`.
    pub model: String,
    pub view: View,
}

impl ModelLayer {
    pub fn validate(&self) -> Result<(), String> {
        if self.model.is_empty() || self.model.len() > 64 {
            return Err("Invalid 3D layer model".into());
        }
        self.view.validate()
    }
}

/// The model the 3D window shows for texture painting, kept with the
/// project so it opens as it was left.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WindowModel {
    pub model: String,
    pub view: View,
    /// The canvas worn as the model's texture (Paint), or its own look.
    #[serde(default)]
    pub paint: bool,
    /// Where the texture layout lies on the canvas.
    #[serde(default)]
    pub placement: Placement,
    /// Which way up the model was read, when its file didn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<crate::mesh::Up>,
}

impl WindowModel {
    pub fn validate(&self) -> Result<(), String> {
        let p = &self.placement;
        if !p.offset.iter().chain(&p.scale).all(|v| v.is_finite())
            || p.scale.iter().any(|v| v.abs() > 1e4)
            || p.offset.iter().any(|v| v.abs() > 1e6)
        {
            return Err("Invalid 3D window placement".into());
        }
        ModelLayer {
            model: self.model.clone(),
            view: self.view,
        }
        .validate()
    }
}

/// Samples per pixel for drawing a layer: smooth edges unless the canvas is
/// so large that twice the samples would cost too much memory.
fn samples(size: [usize; 2]) -> usize {
    if size[0] * size[1] <= 40_000_000 {
        2
    } else {
        1
    }
}

/// The model drawn at canvas `size`, transparent around it.
pub fn draw(
    mesh: &Mesh,
    view: &View,
    size: [usize; 2],
    check: &(dyn Fn() -> Result<(), String> + Sync),
) -> Result<Pixels, String> {
    let rgba =
        crate::mesh_render::render(mesh, &view.camera, &view.look(), size, samples(size), check)?;
    Ok(scaled_up(&rgba, size, 1, size))
}

/// Canvas pixels of `size` from a picture of `small` pixels, each copied to
/// a `step` × `step` square. Only tiles the picture reaches are kept, and
/// they are filled across the cores, so a model on a huge canvas costs what
/// it covers.
pub fn scaled_up(rgba: &[u8], small: [usize; 2], step: usize, size: [usize; 2]) -> Pixels {
    use crate::pixels::SIDE;
    let mut pixels = Pixels::sparse(size[0], size[1]);
    if rgba.len() != small[0] * small[1] * 4 || small[0] == 0 || small[1] == 0 || step == 0 {
        return pixels;
    }
    let (columns, rows) = (size[0].div_ceil(SIDE), size[1].div_ceil(SIDE));
    // The picture's pixels a tile shows, as a range of its columns and rows.
    let source = |tile: usize, limit: usize, of: usize| {
        let start = (tile * SIDE / step).min(of - 1);
        let end = (((tile + 1) * SIDE).min(limit).div_ceil(step)).min(of);
        start..end.max(start + 1)
    };
    let covered: Vec<bool> = crate::parallel::run(columns * rows, |index| {
        let (xs, ys) = (
            source(index % columns, size[0], small[0]),
            source(index / columns, size[1], small[1]),
        );
        ys.into_iter().any(|y| {
            rgba[(y * small[0] + xs.start) * 4..(y * small[0] + xs.end) * 4]
                .iter()
                .any(|byte| *byte != 0)
        })
    })
    .into_iter()
    .map(|covered| covered.unwrap_or(true))
    .collect();
    let tiles: Vec<std::sync::Mutex<(usize, &mut [u8])>> = pixels
        .band_tiles(SIDE, 0..rows, 0..columns, |row, column| {
            covered[row * columns + column]
        })
        .into_iter()
        .enumerate()
        .flat_map(|(row, line)| {
            line.into_iter()
                .enumerate()
                .filter_map(move |(column, tile)| tile.map(|t| (row * columns + column, t)))
        })
        .map(std::sync::Mutex::new)
        .collect();
    for filled in crate::parallel::run(tiles.len(), |at| {
        let mut tile = tiles[at].lock().unwrap_or_else(|e| e.into_inner());
        let (index, ref mut bytes) = *tile;
        let (left, top) = (index % columns * SIDE, index / columns * SIDE);
        let wide = (size[0] - left).min(SIDE);
        let tall = (size[1] - top).min(SIDE);
        let mut y = 0;
        while y < tall {
            let source = ((top + y) / step).min(small[1] - 1);
            // Rows showing the same picture row are copies of the first.
            let same = if source + 1 < small[1] {
                ((source + 1) * step - top).min(tall) - y
            } else {
                tall - y
            };
            let from = source * small[0];
            let (done, rest) = bytes.split_at_mut((y + 1) * SIDE * 4);
            let first = &mut done[y * SIDE * 4..][..wide * 4];
            if step == 1 {
                first.copy_from_slice(&rgba[(from + left) * 4..][..wide * 4]);
            } else {
                for (x, pixel) in first.chunks_exact_mut(4).enumerate() {
                    let at = (from + ((left + x) / step).min(small[0] - 1)) * 4;
                    pixel.copy_from_slice(&rgba[at..at + 4]);
                }
            }
            for copy in 1..same {
                rest[(copy - 1) * SIDE * 4..][..wide * 4].copy_from_slice(first);
            }
            y += same;
        }
    }) {
        // A fill cannot panic on these bounds; a lost tile only shows blank.
        let _ = filled;
    }
    drop(tiles);
    pixels
}

/// Give layer `index` this model and view, drawn afresh. False when nothing
/// changed.
pub fn set(
    doc: &mut Document,
    index: usize,
    layer: ModelLayer,
    check: &(dyn Fn() -> Result<(), String> + Sync),
) -> Result<bool, String> {
    if doc.layers[index].model.as_ref() == Some(&layer) {
        return Ok(false);
    }
    layer.validate()?;
    let stored = doc
        .models
        .get(&layer.model)
        .ok_or("The 3D layer's model is missing")?
        .clone();
    let pixels = draw(&stored.mesh, &layer.view, [doc.width, doc.height], check)?;
    let target = &mut doc.layers[index];
    target.pixels = pixels;
    target.model = Some(layer);
    Ok(true)
}

/// Keys of the models the document uses, each once.
pub fn used(doc: &Document) -> Vec<&str> {
    let mut keys: Vec<&str> = doc
        .layers
        .iter()
        .filter_map(|l| l.model.as_ref().map(|m| m.model.as_str()))
        .chain(doc.model_window.as_ref().map(|w| w.model.as_str()))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Let go of models nothing uses any more.
pub fn prune(doc: &mut Document) {
    let used: Vec<String> = used(doc).into_iter().map(String::from).collect();
    doc.models.retain(|key, _| used.contains(key));
}

/// Every used model is embedded, and no more of them than allowed.
pub fn validate(doc: &Document) -> Result<(), String> {
    for layer in &doc.layers {
        if let Some(model) = &layer.model {
            if layer.folder || layer.text.is_some() || layer.vector.is_some() {
                return Err("A 3D layer cannot also be a folder, text or vector layer".into());
            }
            model.validate()?;
        }
    }
    if let Some(window) = &doc.model_window {
        window.validate()?;
    }
    let used = used(doc);
    if used.len() > MAX_MODELS {
        return Err(format!("A project holds up to {MAX_MODELS} 3D models"));
    }
    Ok(())
}

/// The used models are all there (after loading, or before saving).
pub fn validate_present(doc: &Document) -> Result<(), String> {
    validate(doc)?;
    if used(doc).iter().any(|key| !doc.models.contains_key(*key)) {
        return Err("A 3D model the project uses is missing".into());
    }
    Ok(())
}

/// Append the used models after the artwork payload; nothing when none.
pub fn encode_trailer(
    doc: &Document,
    writer: &mut impl std::io::Write,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let used = used(doc);
    if used.is_empty() {
        return Ok(());
    }
    validate_present(doc)?;
    writer.write_all(TRAILER).map_err(|e| e.to_string())?;
    writer
        .write_all(&(used.len() as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    for key in used {
        check()?;
        let bytes = &doc.models[key].bytes;
        writer
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .map_err(|e| e.to_string())?;
        for chunk in bytes.chunks(1 << 20) {
            check()?;
            writer.write_all(chunk).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Read the models after the trailer tag.
pub fn decode_trailer(doc: &mut Document, reader: &mut impl Read) -> Result<(), String> {
    let count = read_u32(reader)? as usize;
    if count == 0 || count > MAX_MODELS {
        return Err("Invalid 3D model records".into());
    }
    let mut total = 0usize;
    for _ in 0..count {
        let length = read_u32(reader)? as usize;
        total = total.saturating_add(length);
        if length == 0 || length > MAX_ENCODED || total > MAX_ENCODED * 2 {
            return Err("Invalid 3D model record".into());
        }
        let mut bytes = Vec::new();
        reader
            .take(length as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Damaged 3D model: {e}"))?;
        if bytes.len() != length {
            return Err("Damaged 3D model: the record is cut short".into());
        }
        let stored = StoredModel::decode(bytes)?;
        doc.models.insert(stored.key.clone(), Arc::new(stored));
    }
    validate_present(doc)?;
    if doc.models.len() != used(doc).len() {
        return Err("The project holds a 3D model it does not use".into());
    }
    Ok(())
}

fn read_u32(reader: &mut impl Read) -> Result<u32, String> {
    let mut word = [0; 4];
    reader
        .read_exact(&mut word)
        .map_err(|e| format!("Damaged 3D model: {e}"))?;
    Ok(u32::from_le_bytes(word))
}

/// A model in Dudel's own form: its name, points, triangles and materials,
/// textures as PNG (each once, however many materials share it).
pub fn encode_mesh(name: &str, mesh: &Mesh) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    let u32_of = |n: usize| -> Result<[u8; 4], String> {
        u32::try_from(n)
            .map(u32::to_le_bytes)
            .map_err(|_| "The 3D model is too large".to_string())
    };
    let string = |out: &mut Vec<u8>, text: &str| -> Result<(), String> {
        let text = &text[..floor_boundary(text, MAX_NAME)];
        out.extend(u32_of(text.len())?);
        out.extend(text.as_bytes());
        Ok(())
    };
    out.extend(MAGIC);
    out.extend(VERSION.to_le_bytes());
    string(&mut out, &clip_name(name))?;
    out.push(mesh.has_uv as u8);
    out.extend(u32_of(mesh.vertices.len())?);
    for v in &mesh.vertices {
        for value in v.at.iter().chain(&v.normal).chain(&v.uv) {
            out.extend(value.to_le_bytes());
        }
    }
    out.extend(u32_of(mesh.triangles.len())?);
    for (triangle, material) in mesh.triangles.iter().zip(&mesh.material) {
        for index in triangle {
            out.extend(index.to_le_bytes());
        }
        out.extend(material.to_le_bytes());
    }
    let mut textures: Vec<&Arc<Texture>> = Vec::new();
    for texture in mesh.materials.iter().filter_map(|m| m.texture.as_ref()) {
        if !textures.iter().any(|t| Arc::ptr_eq(t, texture)) {
            textures.push(texture);
        }
    }
    out.extend(u32_of(textures.len())?);
    for texture in &textures {
        let [w, h] = texture.size();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new_with_quality(
            &mut png,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(
            texture.rgba(),
            w as u32,
            h as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("A model texture could not be stored: {e}"))?;
        out.extend(u32_of(png.len())?);
        out.extend(png);
    }
    out.extend(u32_of(mesh.materials.len())?);
    for material in &mesh.materials {
        string(&mut out, &material.name)?;
        out.extend(material.color);
        let texture = material
            .texture
            .as_ref()
            .and_then(|t| textures.iter().position(|o| Arc::ptr_eq(o, t)));
        out.extend(texture.map_or(u32::MAX, |i| i as u32).to_le_bytes());
    }
    if out.len() > MAX_ENCODED {
        return Err("The 3D model is too large to keep in a project".into());
    }
    Ok(out)
}

fn floor_boundary(text: &str, most: usize) -> usize {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

/// Reads `encode_mesh` records in order.
struct Cursor<'a>(&'a [u8]);

const DAMAGED: &str = "Damaged 3D model";

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err(DAMAGED.to_string());
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn count(&mut self) -> Result<usize, String> {
        self.word().map(|n| n as usize)
    }
    fn string(&mut self) -> Result<String, String> {
        let length = self.count()?;
        if length > MAX_NAME {
            return Err(DAMAGED.to_string());
        }
        String::from_utf8(self.take(length)?.to_vec()).map_err(|_| DAMAGED.to_string())
    }
}

/// Read `encode_mesh`, checking every count and index.
pub fn decode_mesh(bytes: &[u8]) -> Result<(String, Mesh), String> {
    let mut at = Cursor(bytes);
    if at.take(4)? != MAGIC {
        return Err("Not a Dudel 3D model".into());
    }
    if at.word()? != VERSION {
        return Err("This 3D model was stored by a newer Dudel".into());
    }
    let float = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
    let name = at.string()?;
    let has_uv = at.take(1)?[0] != 0;
    let vertices = at.count()?;
    if vertices > crate::mesh::MAX_TRIANGLES * 3 {
        return Err(DAMAGED.into());
    }
    let mut mesh = Mesh {
        has_uv,
        ..Default::default()
    };
    mesh.vertices = at
        .take(vertices * 32)?
        .chunks_exact(32)
        .map(|v| {
            let f = |i: usize| float(&v[i * 4..i * 4 + 4]);
            Vertex {
                at: [f(0), f(1), f(2)],
                normal: [f(3), f(4), f(5)],
                uv: [f(6), f(7)],
            }
        })
        .collect();
    let triangles = at.count()?;
    if triangles == 0 || triangles > crate::mesh::MAX_TRIANGLES {
        return Err(DAMAGED.into());
    }
    for t in at.take(triangles * 14)?.chunks_exact(14) {
        let word = |i: usize| u32::from_le_bytes(t[i * 4..i * 4 + 4].try_into().unwrap());
        mesh.triangles.push([word(0), word(1), word(2)]);
        mesh.material.push(u16::from_le_bytes([t[12], t[13]]));
    }
    let texture_count = at.count()?;
    if texture_count > u16::MAX as usize {
        return Err(DAMAGED.into());
    }
    let mut textures = Vec::with_capacity(texture_count);
    for _ in 0..texture_count {
        let length = at.count()?;
        textures.push(crate::mesh::decode_texture(at.take(length)?)?);
    }
    let materials = at.count()?;
    if materials == 0 || materials > u16::MAX as usize + 1 {
        return Err(DAMAGED.into());
    }
    for _ in 0..materials {
        let name = at.string()?;
        let color: [u8; 3] = at.take(3)?.try_into().unwrap();
        let texture = match at.word()? {
            u32::MAX => None,
            i => Some(textures.get(i as usize).ok_or(DAMAGED)?.clone()),
        };
        mesh.materials.push(Material {
            name,
            color,
            texture,
        });
    }
    if !at.0.is_empty() {
        return Err(DAMAGED.into());
    }
    let (count, parts) = (mesh.vertices.len(), mesh.materials.len());
    if mesh
        .triangles
        .iter()
        .flatten()
        .any(|i| *i as usize >= count)
        || mesh.material.iter().any(|m| *m as usize >= parts)
        || mesh.vertices.iter().any(|v| {
            !v.at
                .iter()
                .chain(&v.normal)
                .chain(&v.uv)
                .all(|x| x.is_finite())
        })
    {
        return Err(DAMAGED.into());
    }
    Ok((clip_name(&name), mesh))
}

/// A model in an edit: written as its encoded bytes, so an edit stays
/// serializable like every other.
#[derive(Clone, Debug)]
pub struct Shared(pub Arc<StoredModel>);

impl serde::Serialize for Shared {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0.bytes)
    }
}

impl<'de> serde::Deserialize<'de> for Shared {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes: Vec<u8> = serde::Deserialize::deserialize(deserializer)?;
        StoredModel::decode(bytes)
            .map(|m| Shared(Arc::new(m)))
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn textured_ball() -> Mesh {
        let mut mesh = crate::mesh::sphere(12);
        let rgba: Vec<u8> = (0..16 * 8).flat_map(|i| [i as u8, 40, 200, 255]).collect();
        let texture = Arc::new(Texture::new([16, 8], rgba).unwrap());
        mesh.materials[0].texture = Some(texture.clone());
        mesh.materials.push(Material {
            name: "Second".into(),
            color: [10, 20, 30],
            texture: Some(texture),
        });
        mesh.material[0] = 1;
        mesh
    }

    #[test]
    fn scaling_up_copies_each_picture_pixel_to_its_square() {
        for (small, step, size) in [
            ([7, 5], 1, [7, 5]),
            ([70, 50], 1, [70, 50]),
            ([40, 30], 7, [280, 205]),
            ([90, 60], 3, [600, 300]),
            ([3, 2], 300, [700, 600]),
        ] {
            // A few clear areas, so some tiles stay absent.
            let rgba: Vec<u8> = (0..small[0] * small[1])
                .flat_map(|i| {
                    let (x, y) = (i % small[0], i / small[0]);
                    if (x + y) % 5 == 0 || x < small[0] / 3 {
                        [0; 4]
                    } else {
                        [x as u8, y as u8, (x * y) as u8, 255]
                    }
                })
                .collect();
            let pixels = scaled_up(&rgba, small, step, size);
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let (sx, sy) = ((x / step).min(small[0] - 1), (y / step).min(small[1] - 1));
                    let at = (sy * small[0] + sx) * 4;
                    assert_eq!(
                        pixels.rgba_at(size[0], x, y),
                        rgba[at..at + 4],
                        "{small:?} ×{step} at {x},{y}"
                    );
                }
            }
        }
        // A blank picture keeps no tiles.
        let blank = scaled_up(&[0; 40 * 30 * 4], [40, 30], 20, [800, 600]);
        assert_eq!(blank.payload_bound(), 0);
    }

    #[test]
    fn models_come_back_as_stored() {
        let mesh = textured_ball();
        let bytes = encode_mesh("Ball.glb", &mesh).unwrap();
        let (name, back) = decode_mesh(&bytes).unwrap();
        assert_eq!(name, "Ball.glb");
        assert_eq!(back.vertices, mesh.vertices);
        assert_eq!(back.triangles, mesh.triangles);
        assert_eq!(back.material, mesh.material);
        assert_eq!(back.materials.len(), 2);
        let (a, b) = (
            back.materials[0].texture.as_ref().unwrap(),
            back.materials[1].texture.as_ref().unwrap(),
        );
        assert!(Arc::ptr_eq(a, b), "a shared texture is stored once");
        assert_eq!(a.rgba(), mesh.materials[0].texture.as_ref().unwrap().rgba());
        assert_eq!(back.materials[1].color, [10, 20, 30]);
        // The same model gives the same key.
        assert_eq!(
            key_of(&bytes),
            key_of(&encode_mesh("Ball.glb", &back).unwrap())
        );
    }

    #[test]
    fn damaged_models_are_refused_not_trusted() {
        let bytes = encode_mesh("Ball", &textured_ball()).unwrap();
        for cut in [0, 3, 8, 20, bytes.len() / 2, bytes.len() - 1] {
            assert!(decode_mesh(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode_mesh(&longer).is_err());
        // A triangle pointing past the points.
        let mut bad = bytes.clone();
        let mesh = textured_ball();
        let at = 4 + 4 + 4 + 4 + 1 + 4 + mesh.vertices.len() * 32 + 4;
        bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_mesh(&bad).is_err());
    }

    fn with_layer() -> Document {
        let mut doc = Document::new(64, 48);
        let stored = Arc::new(StoredModel::new("Ball", Arc::new(textured_ball())).unwrap());
        let key = stored.key.clone();
        doc.models.insert(key.clone(), stored);
        let layer = ModelLayer {
            model: key,
            view: View::default(),
        };
        set(&mut doc, 0, layer, &|| Ok(())).unwrap();
        doc
    }

    #[test]
    fn a_3d_layer_is_the_model_drawn_at_canvas_size() {
        let doc = with_layer();
        let pixels = &doc.layers[0].pixels;
        assert!(
            pixels.rgba_at(64, 32, 24)[3] > 0,
            "the ball covers the middle"
        );
        assert_eq!(pixels.rgba_at(64, 0, 0)[3], 0, "transparent around it");
        let mut turned = doc.clone();
        let mut layer = turned.layers[0].model.clone().unwrap();
        layer.view.camera.orbit([1.0, 0.0]);
        assert!(set(&mut turned, 0, layer.clone(), &|| Ok(())).unwrap());
        assert!(!set(&mut turned, 0, layer, &|| Ok(())).unwrap());
        assert!(
            turned.layers[0]
                .pixels
                .changed_rect(&doc.layers[0].pixels, 64, 48)
                .is_some()
        );
    }

    #[test]
    fn projects_keep_their_3d_layers_and_models() {
        let mut doc = with_layer();
        doc.model_window = Some(WindowModel {
            model: doc.layers[0].model.as_ref().unwrap().model.clone(),
            view: View::default(),
            paint: true,
            placement: Placement::default(),
            up: Some(crate::mesh::Up::Y),
        });
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("model.dudel");
        crate::storage::save_project(&path, &doc).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(crate::tile_project::MODEL_MAGIC));
        let loaded = crate::storage::load_project(&path).unwrap();
        assert_eq!(loaded.layers[0].model, doc.layers[0].model);
        assert_eq!(loaded.model_window, doc.model_window);
        assert_eq!(loaded.models.len(), 1);
        let (key, stored) = loaded.models.iter().next().unwrap();
        assert_eq!(stored.mesh.triangles, doc.models[key].mesh.triangles);
        assert!(
            loaded.layers[0]
                .pixels
                .changed_rect(&doc.layers[0].pixels, 64, 48)
                .is_none()
        );
        // Unused models are left out.
        let mut spare = doc.clone();
        let extra = Arc::new(StoredModel::new("Other", Arc::new(crate::mesh::sphere(5))).unwrap());
        spare.models.insert(extra.key.clone(), extra);
        crate::storage::save_project(&path, &spare).unwrap();
        assert_eq!(crate::storage::load_project(&path).unwrap().models.len(), 1);
        // A 3D layer whose model is gone is refused, not opened blank.
        let mut missing = doc.clone();
        missing.models.clear();
        assert!(crate::storage::save_project(&path, &missing).is_err());
    }

    #[test]
    fn edits_carry_their_model_as_bytes() {
        let stored = Arc::new(StoredModel::new("Ball", Arc::new(textured_ball())).unwrap());
        let json = serde_json::to_vec(&Shared(stored.clone())).unwrap();
        let back: Shared = serde_json::from_slice(&json).unwrap();
        assert_eq!(back.0.key, stored.key);
    }
}
