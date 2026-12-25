//! 3D models to draw from and to preview textures on: what is loaded from a
//! model file (`mesh_import`). Pictures of them come from `mesh_render`.
use std::{path::Path, sync::Arc};

pub const EXTENSIONS: [&str; 6] = ["glb", "gltf", "obj", "fbx", "stl", "ply"];
pub const MAX_FILE: u64 = 512 << 20;
pub const MAX_TRIANGLES: usize = 2_000_000;
const MAX_TEXTURE: u32 = 8192;

/// A picture on a model, with halved copies for showing it smaller.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    levels: Vec<([usize; 2], Vec<u8>)>,
}

impl Texture {
    /// `rgba` holds straight-alpha pixels, the top row first.
    pub fn new(size: [usize; 2], rgba: Vec<u8>) -> Option<Self> {
        if size[0] == 0 || size[1] == 0 || rgba.len() != size[0] * size[1] * 4 {
            return None;
        }
        let mut levels = vec![(size, rgba)];
        while let Some(([w, h], last)) = levels.last()
            && (*w > 1 || *h > 1)
            && levels.len() < 12
        {
            let next = [(w / 2).max(1), (h / 2).max(1)];
            let mut half = vec![0; next[0] * next[1] * 4];
            halve(last, [*w, *h], &mut half, next, [0, 0, next[0], next[1]]);
            levels.push((next, half));
        }
        Some(Self { levels })
    }
    /// A copy with the full-size pixels in `rect` (left, top, right,
    /// bottom) replaced by `rgba`, row by row, and the halved copies redone
    /// there. None when `rgba` doesn't fit `rect`.
    pub fn patched(&self, rect: [usize; 4], rgba: &[u8]) -> Option<Self> {
        let [w, h] = self.size();
        let [left, top, right, bottom] = rect;
        if left >= right || top >= bottom || right > w || bottom > h {
            return None;
        }
        let across = right - left;
        if rgba.len() != across * (bottom - top) * 4 {
            return None;
        }
        let mut out = self.clone();
        let data = &mut out.levels[0].1;
        for (row, y) in (top..bottom).enumerate() {
            let at = (y * w + left) * 4;
            data[at..at + across * 4].copy_from_slice(&rgba[row * across * 4..][..across * 4]);
        }
        let mut changed = rect;
        for level in 1..out.levels.len() {
            let (before, after) = out.levels.split_at_mut(level);
            let (size, last) = &before[level - 1];
            let (next, half) = &mut after[0];
            // A halved pixel reads the two pixels from where it starts.
            let reach = |from: usize, to: usize, side: usize, half: usize| {
                let first = from.saturating_sub(1) * half / side;
                let last = (to * half).div_ceil(side) + 1;
                [first, last.min(half)]
            };
            let [x0, x1] = reach(changed[0], changed[2], size[0], next[0]);
            let [y0, y1] = reach(changed[1], changed[3], size[1], next[1]);
            halve(last, *size, half, *next, [x0, y0, x1, y1]);
            changed = [x0, y0, x1, y1];
        }
        Some(out)
    }
    pub fn size(&self) -> [usize; 2] {
        self.levels[0].0
    }
    /// The full-size picture, straight RGBA rows.
    pub fn rgba(&self) -> &[u8] {
        &self.levels[0].1
    }
    /// The full-size pixel at `x`, `y`, straight RGBA.
    pub fn texel(&self, x: usize, y: usize) -> [u8; 4] {
        let ([w, _], data) = &self.levels[0];
        data[(y * w + x) * 4..][..4].try_into().unwrap()
    }
    /// The level where one pixel covers about `texels` square texels.
    pub(crate) fn level(&self, texels: f32) -> usize {
        if !texels.is_finite() || texels <= 1.0 {
            return 0;
        }
        ((texels.log2() * 0.5).round() as usize).min(self.levels.len() - 1)
    }
    /// The color at `uv`, repeating outside 0 to 1. `sharp` keeps whole
    /// texels, as pixel art needs.
    pub(crate) fn sample(&self, uv: [f32; 2], level: usize, sharp: bool) -> [f32; 4] {
        let ([w, h], data) = &self.levels[level];
        let texel = |x: usize, y: usize| {
            let at = (y * w + x) * 4;
            [0, 1, 2, 3].map(|c| data[at + c] as f32)
        };
        let wrap = |v: f32, n: usize| (v.rem_euclid(n as f32) as usize).min(n - 1);
        let (x, y) = (uv[0] * *w as f32, uv[1] * *h as f32);
        if !x.is_finite() || !y.is_finite() {
            return texel(0, 0);
        }
        if sharp {
            return texel(wrap(x, *w), wrap(y, *h));
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (x0, y0) = (wrap(x.floor(), *w), wrap(y.floor(), *h));
        let (x1, y1) = ((x0 + 1) % w, (y0 + 1) % h);
        let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
        [0, 1, 2, 3].map(|i| {
            (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
        })
    }
}

/// The pixels `rect` of `half` (`next` in size) made from `last` (`size`):
/// each the mean of the four from where it starts.
fn halve(last: &[u8], size: [usize; 2], half: &mut [u8], next: [usize; 2], rect: [usize; 4]) {
    let [w, h] = size;
    for y in rect[1]..rect[3] {
        for x in rect[0]..rect[2] {
            let (x0, y0) = (x * w / next[0], y * h / next[1]);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            for c in 0..4 {
                let at = |x: usize, y: usize| last[(y * w + x) * 4 + c] as u32;
                half[(y * next[0] + x) * 4 + c] =
                    ((at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1) + 2) / 4) as u8;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    /// Multiplies the texture, or is the color without one.
    pub color: [u8; 3],
    pub texture: Option<Arc<Texture>>,
}

impl Material {
    pub fn plain(name: &str) -> Self {
        Self {
            name: name.into(),
            color: [205, 205, 205],
            texture: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    /// The top left of the texture is 0, 0.
    pub uv: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 3]>,
    /// One material index for each triangle.
    pub material: Vec<u16>,
    pub materials: Vec<Material>,
    /// Whether any part of the model has texture coordinates.
    pub has_uv: bool,
}

pub(crate) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|v| v * k)
}
pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// Length 1, whatever the size: a tiny face's normal must not vanish.
pub(crate) fn unit(a: [f32; 3]) -> [f32; 3] {
    let most = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if most > 0.0 && most.is_finite() {
        let a = scale(a, 1.0 / most);
        let length = dot(a, a).sqrt();
        if length.is_finite() && length > 0.0 {
            return scale(a, 1.0 / length);
        }
    }
    [0.0, 1.0, 0.0]
}

/// Which way is up in a model file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Up {
    Y,
    Z,
}

/// A model from a file, and what of it could not be read.
#[derive(Debug)]
pub struct Loaded {
    pub mesh: Mesh,
    /// Which way up it was read, when its format doesn't say.
    pub up: Option<Up>,
    pub notes: Vec<String>,
}

impl Mesh {
    pub fn load(path: &Path) -> Result<Loaded, String> {
        let name = crate::image_paste::file_name(path);
        let size = std::fs::metadata(path)
            .map_err(|e| format!("{name}: {e}"))?
            .len();
        if size > MAX_FILE {
            return Err(format!("{name} is larger than 512 MB"));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        let mut files = crate::mesh_import::Files::new(path.parent());
        let extension = crate::image_paste::extension(path);
        match extension.as_deref() {
            Some("glb") => crate::mesh_import::glb(&bytes, &mut files),
            Some("gltf") => crate::mesh_import::gltf(&bytes, &mut files),
            Some("obj") => crate::mesh_import::obj(&bytes, &mut files),
            Some("fbx") => crate::mesh_import::fbx(&bytes, &mut files),
            Some("stl") => crate::mesh_import::stl(&bytes),
            Some("ply") => crate::mesh_import::ply(&bytes, &mut files),
            _ => Err("not a 3D model; .glb, .gltf, .obj, .fbx, .stl and .ply open".to_owned()),
        }
        .and_then(Mesh::checked)
        .map(|mesh| Loaded {
            mesh,
            // Printing and sculpting tools have Z up, and so has Blender.
            up: matches!(extension.as_deref(), Some("stl" | "ply")).then_some(Up::Z),
            notes: files.notes,
        })
        .map_err(|e| format!("{name}: {e}"))
    }

    /// Turn a model that was read with `from` up to have `to` up instead, as
    /// if its file had been read that way. Nothing is lost: turning it back
    /// gives the same points.
    pub fn turn_up(&mut self, from: Up, to: Up) {
        if from == to {
            return;
        }
        for vertex in &mut self.vertices {
            for [_, y, z] in [&mut vertex.at, &mut vertex.normal] {
                (*y, *z) = match to {
                    Up::Y => (-*z, *y),
                    Up::Z => (*z, -*y),
                };
            }
        }
    }

    pub(crate) fn checked(mut self) -> Result<Self, String> {
        if self.triangles.is_empty() {
            return Err("it has no surfaces".into());
        }
        if self.triangles.len() > MAX_TRIANGLES {
            return Err(format!("it has more than {MAX_TRIANGLES} triangles"));
        }
        if self.vertices.len() > 3 * MAX_TRIANGLES {
            return Err("it has too many points".into());
        }
        if self.materials.is_empty() {
            self.materials.push(Material::plain("Surface"));
        }
        let (vertices, materials) = (self.vertices.len(), self.materials.len());
        if self.material.len() != self.triangles.len()
            || self
                .triangles
                .iter()
                .flatten()
                .any(|i| *i as usize >= vertices)
            || self.material.iter().any(|m| *m as usize >= materials)
        {
            return Err("its surfaces refer to missing data".into());
        }
        for vertex in &mut self.vertices {
            if !vertex.at.iter().all(|v| v.is_finite() && v.abs() < 1e15) {
                return Err("it has a point without a usable position".into());
            }
            if !vertex.uv.iter().all(|v| v.is_finite()) {
                vertex.uv = [0.0; 2];
            }
        }
        // Centered and at one size, so the camera never meets extreme numbers.
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for index in self.triangles.iter().flatten() {
            let at = self.vertices[*index as usize].at;
            for axis in 0..3 {
                low[axis] = low[axis].min(at[axis]);
                high[axis] = high[axis].max(at[axis]);
            }
        }
        let center = scale(add(low, high), 0.5);
        let radius = self
            .triangles
            .iter()
            .flatten()
            .map(|i| sub(self.vertices[*i as usize].at, center))
            .map(|away| dot(away, away).sqrt())
            .fold(0.0, f32::max);
        if radius <= 1e-12 {
            return Err("it has no size".into());
        }
        for vertex in &mut self.vertices {
            vertex.at = scale(sub(vertex.at, center), 1.0 / radius);
            vertex.normal = unit(vertex.normal);
        }
        Ok(self)
    }

    /// The edges of the texture layout, in texture coordinates, each once.
    /// Every triangle is moved into the square its middle is in.
    pub fn uv_edges(&self, material: Option<u16>) -> Vec<[[f32; 2]; 2]> {
        let mut seen = std::collections::HashSet::new();
        let mut edges = Vec::new();
        for (triangle, of) in self.triangles.iter().zip(&self.material) {
            if material.is_some_and(|m| m != *of) {
                continue;
            }
            let uv = triangle.map(|i| self.vertices[i as usize].uv);
            let tile = [0, 1].map(|c| ((uv[0][c] + uv[1][c] + uv[2][c]) / 3.0).floor());
            let uv = uv.map(|p| [p[0] - tile[0], p[1] - tile[1]]);
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let key = |p: [f32; 2]| p.map(|v| (v * 65536.0).round() as i64);
                let (ka, kb) = (key(uv[a]), key(uv[b]));
                if ka != kb && seen.insert(if ka < kb { (ka, kb) } else { (kb, ka) }) {
                    edges.push([uv[a], uv[b]]);
                }
            }
        }
        edges
    }
}

/// Decode a model's picture from a file's bytes, within the size limits.
pub(crate) fn decode_texture(bytes: &[u8]) -> Result<Arc<Texture>, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_TEXTURE);
    limits.max_image_height = Some(MAX_TEXTURE);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|e| format!("a texture could not be read: {e}"))?
        .into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Texture::new(size, image.into_raw())
        .map(Arc::new)
        .ok_or_else(|| "a texture is empty".into())
}

/// A ball of `rings` × `rings` × 2 triangles with its layout, for tests and
/// for showing the window before a model is opened.
pub fn sphere(rings: usize) -> Mesh {
    let rings = rings.clamp(3, 900);
    let mut mesh = Mesh {
        materials: vec![Material::plain("Ball")],
        has_uv: true,
        ..Mesh::default()
    };
    for y in 0..=rings {
        for x in 0..=rings {
            let uv = [x as f32 / rings as f32, y as f32 / rings as f32];
            let (around, down) = (uv[0] * std::f32::consts::TAU, uv[1] * std::f32::consts::PI);
            let at = [
                around.sin() * down.sin(),
                down.cos(),
                around.cos() * down.sin(),
            ];
            mesh.vertices.push(Vertex { at, normal: at, uv });
        }
    }
    let row = rings as u32 + 1;
    for y in 0..rings as u32 {
        for x in 0..rings as u32 {
            let a = y * row + x;
            mesh.triangles.push([a, a + row, a + 1]);
            mesh.triangles.push([a + 1, a + row, a + row + 1]);
        }
    }
    mesh.material = vec![0; mesh.triangles.len()];
    mesh.checked().expect("a ball is a usable model")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patched_texture_is_the_texture_of_the_patched_pixels() {
        let size = [37, 23];
        let pixel = |x: usize, y: usize, seed: usize| {
            [0, 1, 2, 3].map(|c| ((x * 31 + y * 17 + c * 7 + seed * 13) % 251) as u8)
        };
        let picture = |seed: &dyn Fn(usize, usize) -> usize| -> Vec<u8> {
            (0..size[1])
                .flat_map(|y| (0..size[0]).flat_map(move |x| pixel(x, y, seed(x, y))))
                .collect()
        };
        let before = Texture::new(size, picture(&|_, _| 0)).unwrap();
        for rect in [
            [0, 0, 37, 23],
            [5, 3, 9, 4],
            [30, 10, 37, 23],
            [0, 22, 1, 23],
        ] {
            let inside =
                |x: usize, y: usize| x >= rect[0] && x < rect[2] && y >= rect[1] && y < rect[3];
            let seed = |x: usize, y: usize| usize::from(inside(x, y));
            let whole = Texture::new(size, picture(&seed)).unwrap();
            let region: Vec<u8> = (rect[1]..rect[3])
                .flat_map(|y| (rect[0]..rect[2]).flat_map(move |x| pixel(x, y, 1)))
                .collect();
            assert_eq!(before.patched(rect, &region).unwrap(), whole, "{rect:?}");
        }
        assert!(before.patched([0, 0, 38, 1], &[0; 38 * 4]).is_none());
        assert!(before.patched([0, 0, 2, 2], &[0; 4]).is_none());
    }

    #[test]
    fn loaded_models_are_centered_one_size_and_never_refer_outside() {
        let mesh = sphere(8);
        let far = mesh
            .vertices
            .iter()
            .map(|v| dot(v.at, v.at).sqrt())
            .fold(0.0, f32::max);
        assert!((far - 1.0).abs() < 0.001);
        let mut broken = mesh.clone();
        broken.triangles[0][0] = 1_000_000;
        assert!(broken.checked().is_err());
        let mut broken = mesh.clone();
        broken.vertices[3].at[0] = f32::NAN;
        assert!(broken.checked().is_err());
        let mut broken = mesh.clone();
        broken.material[0] = 9;
        assert!(broken.checked().is_err());
        assert!(Mesh::default().checked().is_err());
    }

    #[test]
    fn layout_edges_come_once_and_inside_the_square() {
        let mut mesh = sphere(4);
        let edges = mesh.uv_edges(None);
        assert_eq!(edges.len(), 4 * 5 * 2 + 4 * 4);
        for vertex in &mut mesh.vertices {
            vertex.uv[0] += 3.0;
        }
        for edge in mesh.uv_edges(Some(0)) {
            assert!(edge.iter().all(|p| (-0.01..=1.01).contains(&p[0])));
        }
        assert!(mesh.uv_edges(Some(1)).is_empty());
    }

    #[test]
    fn textures_repeat_and_shrink() {
        let texture = Texture::new([2, 1], vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        assert_eq!(texture.sample([0.25, 0.5], 0, true)[0], 255.0);
        assert_eq!(texture.sample([1.25, -3.5], 0, true)[0], 255.0);
        assert_eq!(texture.sample([0.5, 0.5], 0, false)[0], 127.5);
        let level = texture.level(4.0);
        assert_eq!(texture.sample([0.9, 0.5], level, true)[0], 128.0);
        assert!(Texture::new([2, 2], vec![0; 4]).is_none());
    }

    #[test]
    fn turning_a_model_up_is_the_file_read_that_way_and_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        // One triangle leaning on all three axes; an OBJ has Y up.
        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.5], [0.0, 3.0, 1.0]];
        let mut stl = "solid a\nouter loop\n".to_string();
        let mut obj = String::new();
        for [x, y, z] in points {
            stl += &format!("vertex {x} {y} {z}\n");
            obj += &format!("v {x} {y} {z}\n");
        }
        let load = |name: &str, text: String| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            Mesh::load(&path).unwrap()
        };
        let stl = load("a.stl", stl + "endloop\n");
        let obj = load("a.obj", obj + "f 1 2 3\n");
        assert_eq!((stl.up, obj.up), (Some(Up::Z), None));
        let mut turned = stl.mesh.clone();
        turned.turn_up(Up::Z, Up::Y);
        for (a, b) in turned.vertices.iter().zip(&obj.mesh.vertices) {
            for c in 0..3 {
                assert!((a.at[c] - b.at[c]).abs() < 1e-6, "{a:?} {b:?}");
                assert!((a.normal[c] - b.normal[c]).abs() < 1e-6, "{a:?} {b:?}");
            }
        }
        turned.turn_up(Up::Y, Up::Y);
        assert_ne!(turned, stl.mesh);
        turned.turn_up(Up::Y, Up::Z);
        assert_eq!(turned, stl.mesh);
    }

    #[test]
    fn every_format_opens_by_its_name_and_others_say_what_does() {
        let dir = tempfile::tempdir().unwrap();
        let stl = "solid a\nfacet\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";
        for (name, text) in [
            (
                "a.OBJ",
                "mtllib gone.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            ),
            ("a.stl", stl),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let loaded = Mesh::load(&path).unwrap();
            assert_eq!(loaded.mesh.triangles.len(), 1);
            assert_eq!(loaded.notes.len(), usize::from(name == "a.OBJ"));
            assert_eq!(loaded.up, (name == "a.stl").then_some(Up::Z));
        }
        for (name, says) in [
            ("a.glb", "glTF"),
            ("a.gltf", "damaged"),
            ("a.fbx", "FBX"),
            ("a.stl", "STL"),
            ("a.ply", "damaged"),
            ("a.txt", ".glb"),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, "x").unwrap();
            let error = Mesh::load(&path).unwrap_err();
            assert!(error.starts_with(name) && error.contains(says), "{error}");
        }
    }
}
