//! Reading glTF 2.0 files, whole (GLB) or in pieces. The other formats have
//! files of their own. Everything in a file is checked before it is used: a
//! damaged one gives an error, never a panic.
mod fbx;
mod files;
mod obj;
mod ply;
mod stl;
mod surface;

use crate::mesh::{MAX_FILE, MAX_TRIANGLES, Material, Mesh, Texture, Vertex, cross, dot, unit};
use files::{data_address, percent_decoded};
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap, sync::Arc};
use surface::push_flat;

pub(crate) use {fbx::fbx, files::Files, obj::obj, ply::ply, stl::stl};

const MAX_NODES: usize = 100_000;
const MAX_VERTICES: usize = 3 * MAX_TRIANGLES;
const MAX_MATERIALS: usize = 10_000;
const MAX_BUFFERS: usize = 1000;
/// Extensions a file may require without changing the shapes read here.
const UNDERSTOOD: [&str; 6] = [
    "KHR_mesh_quantization",
    "KHR_materials_unlit",
    "KHR_materials_emissive_strength",
    "KHR_materials_specular",
    "KHR_materials_ior",
    "EXT_texture_webp",
];

/// Columns, as glTF stores them.
type Matrix = [[f32; 4]; 4];
const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 4];
    for (column, out) in out.iter_mut().enumerate() {
        for (row, out) in out.iter_mut().enumerate() {
            *out = (0..4).map(|k| a[k][row] * b[column][k]).sum();
        }
    }
    out
}
fn transform(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}
/// Normals turn with the inverse transpose, up to a length.
fn transform_normal(m: &Matrix, n: [f32; 3]) -> [f32; 3] {
    let column = |i: usize| [m[i][0], m[i][1], m[i][2]];
    let (a, b, c) = (column(0), column(1), column(2));
    let (x, y, z) = (cross(b, c), cross(c, a), cross(a, b));
    // Mirroring turns the cross products around.
    let side = if dot(a, x) < 0.0 { -1.0 } else { 1.0 };
    unit([0, 1, 2].map(|r| side * (x[r] * n[0] + y[r] * n[1] + z[r] * n[2])))
}

/// A triangle's corners in the order that keeps its front in front: a
/// mirrored place turns it over.
fn turned_out<T>(place: &Matrix, [a, b, c]: [T; 3]) -> [T; 3] {
    let column = |i: usize| [place[i][0], place[i][1], place[i][2]];
    if dot(column(0), cross(column(1), column(2))) < 0.0 {
        [a, c, b]
    } else {
        [a, b, c]
    }
}

fn number(value: &Value, key: &str) -> Option<usize> {
    value
        .get(key)?
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
}
fn floats<const N: usize>(value: &Value, key: &str) -> Option<[f32; N]> {
    let list = value.get(key)?.as_array()?;
    if list.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (out, value) in out.iter_mut().zip(list) {
        *out = value.as_f64()? as f32;
    }
    Some(out)
}
fn short(name: &str) -> String {
    name.chars().take(80).collect()
}
fn too_many() -> String {
    format!("it has more than {MAX_TRIANGLES} triangles")
}

/// Count, number format, bytes and stride.
type Data<'a> = (usize, usize, &'a [u8], Option<usize>);

struct Gltf<'a> {
    json: Value,
    /// Each buffer's bytes, or why they are not there.
    buffers: Vec<Result<Cow<'a, [u8]>, String>>,
}

impl Gltf<'_> {
    fn item(&self, list: &str, index: usize) -> Result<&Value, String> {
        self.json
            .get(list)
            .and_then(|l| l.get(index))
            .ok_or_else(|| format!("{list} {index} is missing"))
    }
    /// A buffer view's bytes and the distance between its items, if given.
    fn view(&self, index: usize) -> Result<(&[u8], Option<usize>), String> {
        let view = self.item("bufferViews", index)?;
        let buffer = number(view, "buffer")
            .and_then(|buffer| self.buffers.get(buffer))
            .ok_or("its data is missing")?
            .as_ref()?;
        let start = number(view, "byteOffset").unwrap_or(0);
        let bytes = number(view, "byteLength")
            .and_then(|length| start.checked_add(length))
            .and_then(|end| buffer.get(start..end))
            .ok_or("its data is cut short")?;
        Ok((bytes, number(view, "byteStride")))
    }
    /// An accessor's count, number format and bytes from its start.
    fn data(&self, accessor: &Value) -> Result<Data<'_>, String> {
        if accessor.get("sparse").is_some() {
            return Err("sparse data is not supported".into());
        }
        let count = number(accessor, "count").unwrap_or(0);
        if count > MAX_VERTICES {
            return Err(too_many());
        }
        let kind = number(accessor, "componentType").unwrap_or(0);
        let view = number(accessor, "bufferView").ok_or("compressed data is not supported")?;
        let (bytes, stride) = self.view(view)?;
        let bytes = bytes
            .get(number(accessor, "byteOffset").unwrap_or(0)..)
            .ok_or("its data is cut short")?;
        Ok((count, kind, bytes, stride))
    }
    /// An accessor's values as `N` numbers each.
    fn accessor<const N: usize>(&self, index: usize) -> Result<Vec<[f32; N]>, String> {
        let accessor = self.item("accessors", index)?;
        let expected = if N == 2 { "VEC2" } else { "VEC3" };
        if accessor.get("type").and_then(Value::as_str) != Some(expected) {
            return Err("unexpected data layout".into());
        }
        let (count, kind, bytes, stride) = self.data(accessor)?;
        let width = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5126 => 4,
            _ => return Err("unknown number format".into()),
        };
        let normalized = accessor.get("normalized").and_then(Value::as_bool) == Some(true);
        let stride = stride.unwrap_or(N * width);
        if stride < N * width {
            return Err("unexpected data layout".into());
        }
        let mut out = Vec::new();
        for item in 0..count {
            let item = item
                .checked_mul(stride)
                .and_then(|at| bytes.get(at..at.checked_add(N * width)?))
                .ok_or("its data is cut short")?;
            let mut value = [0.0f32; N];
            for (value, b) in value.iter_mut().zip(item.chunks_exact(width)) {
                let (number, most) = match kind {
                    5120 => (b[0] as i8 as f32, 127.0),
                    5121 => (b[0] as f32, 255.0),
                    5122 => (i16::from_le_bytes([b[0], b[1]]) as f32, 32767.0),
                    5123 => (u16::from_le_bytes([b[0], b[1]]) as f32, 65535.0),
                    _ => (f32::from_le_bytes([b[0], b[1], b[2], b[3]]), 1.0),
                };
                *value = if normalized {
                    (number / most).max(-1.0)
                } else {
                    number
                };
            }
            out.push(value);
        }
        Ok(out)
    }
    fn indices(&self, index: usize) -> Result<Vec<u32>, String> {
        let accessor = self.item("accessors", index)?;
        let (count, kind, bytes, _) = self.data(accessor)?;
        let width = match kind {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            _ => return Err("unknown number format".into()),
        };
        let bytes = bytes.get(..count * width).ok_or("its data is cut short")?;
        Ok(bytes
            .chunks_exact(width)
            .map(|b| b.iter().rev().fold(0, |n, b| n << 8 | u32::from(*b)))
            .collect())
    }
    /// A texture, or None with a note when its file is missing.
    fn texture(&self, index: usize, files: &mut Files) -> Result<Option<Arc<Texture>>, String> {
        let texture = self.item("textures", index)?;
        let source = number(texture, "source")
            .or_else(|| {
                number(
                    texture.get("extensions")?.get("EXT_texture_webp")?,
                    "source",
                )
            })
            .ok_or("a texture's format is not supported")?;
        let image = self.item("images", source)?;
        if let Some(view) = number(image, "bufferView") {
            return files.decode(self.view(view)?.0).map(Some);
        }
        let uri = image.get("uri").and_then(Value::as_str);
        let uri = uri.ok_or("a texture is missing")?;
        match data_address(uri) {
            Some(data) => files.decode(&data?).map(Some),
            None => Ok(files.picture(&file_name(uri), true)),
        }
    }
    fn local(node: &Value) -> Matrix {
        if let Some(m) = floats::<16>(node, "matrix") {
            let mut out = IDENTITY;
            for (i, v) in m.into_iter().enumerate() {
                out[i / 4][i % 4] = v;
            }
            return out;
        }
        let t = floats::<3>(node, "translation").unwrap_or([0.0; 3]);
        let [x, y, z, w] = floats::<4>(node, "rotation").unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let s = floats::<3>(node, "scale").unwrap_or([1.0; 3]);
        let turned = [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y + z * w),
                2.0 * (x * z - y * w),
            ],
            [
                2.0 * (x * y - z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z + x * w),
            ],
            [
                2.0 * (x * z + y * w),
                2.0 * (y * z - x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ];
        let mut out = IDENTITY;
        for axis in 0..3 {
            for row in 0..3 {
                out[axis][row] = turned[axis][row] * s[axis];
            }
            out[3][axis] = t[axis];
        }
        out
    }
    fn add_mesh(&self, out: &mut Mesh, index: usize, place: &Matrix) -> Result<(), String> {
        let mesh = self.item("meshes", index)?;
        let primitives = mesh.get("primitives").and_then(Value::as_array);
        for primitive in primitives.into_iter().flatten() {
            let mode = number(primitive, "mode").unwrap_or(4);
            if !(4..=6).contains(&mode) {
                continue; // Points and lines have no surface.
            }
            if primitive
                .get("extensions")
                .is_some_and(|e| e.get("KHR_draco_mesh_compression").is_some())
            {
                return Err("compressed (Draco) models are not supported".into());
            }
            let attributes = primitive
                .get("attributes")
                .ok_or("a surface has no points")?;
            let at = self
                .accessor::<3>(number(attributes, "POSITION").ok_or("a surface has no points")?)?;
            let normal = number(attributes, "NORMAL")
                .map(|i| self.accessor::<3>(i))
                .transpose()?;
            let uv = number(attributes, "TEXCOORD_0")
                .map(|i| self.accessor::<2>(i))
                .transpose()?;
            let indices = match number(primitive, "indices") {
                Some(i) => self.indices(i)?,
                None => (0..at.len() as u32).collect(),
            };
            if normal.as_ref().is_some_and(|n| n.len() != at.len())
                || uv.as_ref().is_some_and(|n| n.len() != at.len())
                || indices.iter().any(|i| *i as usize >= at.len())
            {
                return Err("its surfaces refer to missing data".into());
            }
            let triangles: Vec<[u32; 3]> = match mode {
                4 => indices
                    .chunks_exact(3)
                    .map(|t| [t[0], t[1], t[2]])
                    .collect(),
                // Every second triangle of a strip is the other way around.
                5 => indices
                    .windows(3)
                    .enumerate()
                    .map(|(i, t)| {
                        if i % 2 == 0 {
                            [t[0], t[1], t[2]]
                        } else {
                            [t[1], t[0], t[2]]
                        }
                    })
                    .collect(),
                _ => indices
                    .windows(2)
                    .skip(1)
                    .map(|t| [indices[0], t[0], t[1]])
                    .collect(),
            };
            let triangles: Vec<_> = triangles
                .into_iter()
                .map(|t| turned_out(place, t))
                .collect();
            let plain = out.materials.len() - 1;
            let material = number(primitive, "material")
                .filter(|m| *m < plain)
                .unwrap_or(plain);
            let vertex = |i: usize| Vertex {
                at: transform(place, at[i]),
                normal: normal
                    .as_ref()
                    .map_or([0.0; 3], |n| transform_normal(place, n[i])),
                uv: uv.as_ref().map_or([0.0; 2], |uv| uv[i]),
            };
            let corners = if normal.is_some() {
                at.len()
            } else {
                triangles.len() * 3
            };
            if out.vertices.len() + corners > MAX_VERTICES
                || out.triangles.len() + triangles.len() > MAX_TRIANGLES
            {
                return Err(too_many());
            }
            out.has_uv |= uv.is_some();
            let base = out.vertices.len() as u32;
            if normal.is_some() {
                out.vertices.extend((0..at.len()).map(vertex));
                out.triangles
                    .extend(triangles.iter().map(|t| t.map(|i| i + base)));
            } else {
                // Without normals every face is flat, as glTF asks.
                for triangle in &triangles {
                    push_flat(out, triangle.map(|i| vertex(i as usize)));
                }
            }
            out.material
                .extend(std::iter::repeat_n(material as u16, triangles.len()));
        }
        Ok(())
    }
}

/// The file a relative address names.
fn file_name(uri: &str) -> String {
    String::from_utf8_lossy(&percent_decoded(uri)).into_owned()
}

/// A buffer kept in another file or in its address.
fn buffer(uri: &str, files: &mut Files) -> Result<Vec<u8>, String> {
    if let Some(data) = data_address(uri) {
        return data;
    }
    let name = file_name(uri);
    files.read(&name, MAX_FILE).ok_or_else(|| {
        format!(
            "it needs {}, which must be in the same folder",
            short(files::base(&name))
        )
    })
}

fn chunk(bytes: &[u8], at: usize) -> Option<(u32, &[u8])> {
    let word = |at: usize| {
        let b = bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let length = word(at)? as usize;
    let start = at.checked_add(8)?;
    Some((word(at + 4)?, bytes.get(start..start.checked_add(length)?)?))
}

pub(crate) fn glb(bytes: &[u8], files: &mut Files) -> Result<Mesh, String> {
    if bytes.get(..4) != Some(b"glTF") || bytes.get(4..8) != Some(&2u32.to_le_bytes()) {
        return Err("not a glTF 2 model".into());
    }
    let (kind, json) = chunk(bytes, 12).ok_or("it is cut short")?;
    if kind != u32::from_le_bytes(*b"JSON") {
        return Err("not a glTF 2 model".into());
    }
    let binary = chunk(bytes, 20 + json.len())
        .filter(|(kind, _)| *kind == u32::from_le_bytes(*b"BIN\0"))
        .map(|(_, data)| data);
    scene(json, binary, files)
}

/// A glTF whose data and pictures are files of their own, or written in it.
pub(crate) fn gltf(bytes: &[u8], files: &mut Files) -> Result<Mesh, String> {
    if bytes.starts_with(b"glTF") {
        return glb(bytes, files);
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    scene(bytes, None, files)
}

fn scene(json: &[u8], binary: Option<&[u8]>, files: &mut Files) -> Result<Mesh, String> {
    let json: Value = serde_json::from_slice(json).map_err(|e| format!("it is damaged: {e}"))?;
    let version = json.get("asset").and_then(|a| a.get("version"));
    if version
        .and_then(Value::as_str)
        .is_some_and(|v| !v.starts_with("2."))
    {
        return Err("not a glTF 2 model".into());
    }
    let mut gltf = Gltf {
        json,
        buffers: Vec::new(),
    };
    let list = |key: &str| {
        gltf.json
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    for name in list("extensionsRequired").iter().filter_map(Value::as_str) {
        if !UNDERSTOOD.contains(&name) {
            return Err(if name.contains("draco") || name.contains("meshopt") {
                "compressed models are not supported; export it without compression".into()
            } else {
                format!("it needs {name}, which is not supported")
            });
        }
    }
    let buffers = list("buffers").iter().take(MAX_BUFFERS).enumerate();
    let buffers = buffers
        .map(
            |(index, item)| match item.get("uri").and_then(Value::as_str) {
                Some(uri) => buffer(uri, files).map(Cow::Owned),
                None if index == 0 => binary
                    .map(Cow::Borrowed)
                    .ok_or_else(|| "its data is missing".into()),
                None => Err("its data is missing".into()),
            },
        )
        .collect();
    gltf.buffers = buffers;
    let list = |key: &str| {
        gltf.json
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let mut out = Mesh::default();
    let mut textures = HashMap::new();
    for (index, material) in list("materials").iter().enumerate().take(MAX_MATERIALS) {
        let mut read = Material::plain("");
        read.name = material
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("Material {}", index + 1), short);
        let nothing = Value::Null;
        let pbr = material.get("pbrMetallicRoughness").unwrap_or(&nothing);
        let [r, g, b, _] = floats::<4>(pbr, "baseColorFactor").unwrap_or([1.0; 4]);
        read.color = [r, g, b].map(srgb);
        if let Some(texture) = pbr.get("baseColorTexture").and_then(|t| number(t, "index")) {
            // A picture that cannot be read leaves the plain color.
            read.texture = textures
                .entry(texture)
                .or_insert_with(|| match gltf.texture(texture, files) {
                    Ok(texture) => texture,
                    Err(_) => {
                        files.note("A texture in it could not be read".into());
                        None
                    }
                })
                .clone();
        }
        out.materials.push(read);
    }
    // The last is for surfaces that name none.
    out.materials.push(Material::plain("Surface"));
    let children = |node: &Value, key: &str| -> Vec<usize> {
        node.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_u64().and_then(|n| usize::try_from(n).ok()))
            .collect()
    };
    let count = list("nodes").len().min(MAX_NODES);
    let scene = number(&gltf.json, "scene").unwrap_or(0);
    let roots = match gltf.item("scenes", scene) {
        Ok(scene) => children(scene, "nodes"),
        Err(_) => (0..count).collect(),
    };
    let mut waiting: Vec<(usize, Matrix)> = roots.into_iter().map(|n| (n, IDENTITY)).collect();
    waiting.reverse();
    // A node has one parent, so each is visited once at most.
    let mut visited = vec![false; count];
    while let Some((index, parent)) = waiting.pop() {
        match visited.get_mut(index) {
            Some(seen) if !*seen => *seen = true,
            _ => continue,
        }
        let node = gltf.item("nodes", index)?;
        let place = multiply(&parent, &Gltf::local(node));
        if let Some(mesh) = number(node, "mesh") {
            gltf.add_mesh(&mut out, mesh, &place)?;
        }
        waiting.extend(children(node, "children").into_iter().map(|n| (n, place)));
    }
    let plain = out.materials.len() - 1;
    if plain > 0 && !out.material.contains(&(plain as u16)) {
        out.materials.pop();
    }
    Ok(out)
}

fn srgb(linear: f32) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glb(bytes: &[u8]) -> Result<Mesh, String> {
        super::glb(bytes, &mut Files::new(None))
    }

    fn pack(json: &Value, data: &[u8]) -> Vec<u8> {
        let mut json = serde_json::to_vec(json).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend((28 + json.len() as u32 + data.len() as u32).to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(data);
        out
    }

    /// One triangle with normals and a layout, placed by its nodes.
    fn sample(children: Value, normals: bool) -> Vec<u8> {
        let mut data = Vec::new();
        for v in [
            0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, // points
            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // normals
            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // layout
        ] {
            data.extend(v.to_le_bytes());
        }
        for i in [0u16, 1, 2, 0] {
            data.extend(i.to_le_bytes());
        }
        let mut attributes = serde_json::json!({"POSITION": 0, "TEXCOORD_0": 2});
        if normals {
            attributes["NORMAL"] = 1.into();
        }
        let json = serde_json::json!({
            "asset": {"version": "2.0"},
            "scenes": [{"nodes": [0]}],
            "nodes": [
                {"children": children, "scale": [2.0, 2.0, 2.0]},
                {"mesh": 0, "translation": [1.0, 0.0, 0.0]}
            ],
            "meshes": [{"primitives": [{"attributes": attributes, "indices": 3, "material": 0}]}],
            "materials": [
                {"name": "Red", "pbrMetallicRoughness": {"baseColorFactor": [1.0, 0.0, 0.0, 1.0]}}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 0, "byteOffset": 36, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 0, "byteOffset": 72, "componentType": 5126, "count": 3, "type": "VEC2"},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteLength": 96},
                {"buffer": 0, "byteOffset": 96, "byteLength": 8}
            ],
            "buffers": [{"byteLength": data.len()}]
        });
        pack(&json, &data)
    }

    #[test]
    fn a_glb_is_read_with_its_nodes_material_and_layout() {
        for normals in [true, false] {
            let mesh = glb(&sample(serde_json::json!([1]), normals)).unwrap();
            assert_eq!(mesh.triangles, [[0, 1, 2]]);
            assert_eq!(mesh.vertices[0].at, [2.0, 0.0, 0.0]);
            assert_eq!(mesh.vertices[1].at, [4.0, 0.0, 0.0]);
            assert_eq!(mesh.vertices[2].uv, [0.0, 1.0]);
            assert_eq!(mesh.vertices[0].normal, [0.0, 0.0, 1.0]);
            assert_eq!(mesh.materials.len(), 1);
            assert_eq!(mesh.materials[0].color, [255, 0, 0]);
            assert!(mesh.has_uv);
        }
        // A loop in the node tree ends.
        let looped = glb(&sample(serde_json::json!([0, 1, 1]), true)).unwrap();
        assert_eq!(looped.triangles.len(), 1);
    }

    #[test]
    fn mirrored_parts_keep_their_normals_outward() {
        let mut m = IDENTITY;
        m[0][0] = -1.0;
        assert_eq!(transform_normal(&m, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
        assert_eq!(transform_normal(&m, [1.0, 0.0, 0.0]), [-1.0, 0.0, 0.0]);
        // The faces turn over with them, or they would be lit from behind.
        assert_eq!(turned_out(&m, [0, 1, 2]), [0, 2, 1]);
        assert_eq!(turned_out(&IDENTITY, [0, 1, 2]), [0, 1, 2]);
    }

    #[test]
    fn cut_or_damaged_files_give_errors_not_panics() {
        let whole = sample(serde_json::json!([1]), true);
        for length in 0..whole.len() {
            let _ = glb(&whole[..length]).and_then(Mesh::checked);
        }
        for at in 0..whole.len() {
            for value in [0, b'9', b'-', 0xFF] {
                let mut damaged = whole.clone();
                damaged[at] = value;
                let _ = glb(&damaged).and_then(Mesh::checked);
            }
        }
        let compressed = pack(
            &serde_json::json!({"extensionsRequired": ["KHR_draco_mesh_compression"]}),
            &[],
        );
        assert!(glb(&compressed).unwrap_err().contains("compress"));
    }

    /// The sample's JSON and data apart, as other programs write them.
    fn pieces(uri: &str) -> (Value, Vec<u8>) {
        let whole = sample(serde_json::json!([1]), true);
        let (_, json) = chunk(&whole, 12).unwrap();
        let (_, data) = chunk(&whole, 20 + json.len()).unwrap();
        let mut json: Value = serde_json::from_slice(json).unwrap();
        json["buffers"][0]["uri"] = uri.into();
        (json, data.to_vec())
    }
    fn base64(bytes: &[u8]) -> String {
        const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        bytes
            .chunks(3)
            .flat_map(|c| {
                let n = (0..3).fold(0, |n, i| n << 8 | u32::from(*c.get(i).unwrap_or(&0)));
                (0..4).map(move |i| {
                    if i <= c.len() {
                        DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char
                    } else {
                        '='
                    }
                })
            })
            .collect()
    }

    #[test]
    fn a_gltf_is_read_with_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([9, 8, 7, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        std::fs::create_dir(dir.path().join("my maps")).unwrap();
        std::fs::write(dir.path().join("my maps/skin.png"), &png).unwrap();
        let whole =
            super::glb(&sample(serde_json::json!([1]), true), &mut Files::new(None)).unwrap();
        let open = |json: &Value| {
            let mut files = Files::new(Some(dir.path()));
            gltf(&serde_json::to_vec(json).unwrap(), &mut files).map(|mesh| (mesh, files.notes))
        };
        let (_, data) = pieces("");
        std::fs::write(dir.path().join("the scene.bin"), &data).unwrap();
        let inside = format!("data:application/octet-stream;base64,{}", base64(&data));
        for uri in ["the%20scene.bin", &inside] {
            let (mesh, notes) = open(&pieces(uri).0).unwrap();
            assert_eq!(mesh, whole);
            assert!(notes.is_empty());
        }
        let picture = format!("data:image/png;base64,{}", base64(&png));
        for (image, found) in [
            ("my%20maps/skin.png", true),
            (&picture, true),
            ("gone.png", false),
            ("https://example.com/skin.png", false),
            ("data:image/png;base64,AAAA", false),
        ] {
            let (mut json, _) = pieces("the%20scene.bin");
            json["images"] = serde_json::json!([{"uri": image}]);
            json["textures"] = serde_json::json!([{"source": 0}]);
            json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] =
                serde_json::json!({"index": 0});
            let (mesh, notes) = open(&json).unwrap();
            let texture = mesh.materials[0].texture.as_ref();
            assert_eq!(
                texture.map(|t| t.texel(0, 0)),
                found.then_some([9, 8, 7, 255])
            );
            assert_eq!(notes.len(), usize::from(!found), "{notes:?}");
        }
    }

    #[test]
    fn a_gltf_never_reads_outside_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("sub");
        std::fs::create_dir(&inner).unwrap();
        let (_, data) = pieces("");
        std::fs::write(dir.path().join("a.bin"), &data).unwrap();
        let whole = dir.path().join("a.bin").display().to_string();
        for uri in [
            "../a.bin",
            "%2e%2e/a.bin",
            "..%5Ca.bin",
            &whole,
            &format!("file:///{whole}"),
            "http://localhost/a.bin",
            "a.bin",
        ] {
            let json = serde_json::to_vec(&pieces(uri).0).unwrap();
            let error = gltf(&json, &mut Files::new(Some(&inner))).unwrap_err();
            assert!(error.contains("same folder"), "{uri}: {error}");
        }
    }

    #[test]
    fn a_cut_or_damaged_gltf_gives_errors_not_panics() {
        let (_, data) = pieces("");
        let (json, _) = pieces(&format!("data:;base64,{}", base64(&data)));
        let whole = serde_json::to_vec(&json).unwrap();
        let open = |bytes: &[u8]| {
            let _ = gltf(bytes, &mut Files::new(None)).and_then(Mesh::checked);
        };
        for length in 0..whole.len() {
            open(&whole[..length]);
        }
        for at in 0..whole.len() {
            for value in [0, b'9', b'-', 0xFF] {
                let mut damaged = whole.clone();
                damaged[at] = value;
                open(&damaged);
            }
        }
        let old = br#"{"asset": {"version": "1.0"}}"#;
        assert!(
            gltf(old, &mut Files::new(None))
                .unwrap_err()
                .contains("glTF 2")
        );
    }
}
