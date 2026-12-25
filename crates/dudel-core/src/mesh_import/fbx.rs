//! Binary FBX 7 files (2011 and later): shapes where their nodes put them,
//! with colors and textures. Bones, poses, animations and shape keys are
//! passed over.
use super::{
    IDENTITY, MAX_MATERIALS, MAX_NODES, Matrix,
    files::{Files, base},
    multiply, short,
    surface::{COLORS_HIDDEN, GIVEN, paint_corners, push_flat, smooth, split, weld},
    too_many, transform, transform_normal, turned_out,
};
use crate::mesh::{MAX_TRIANGLES, Material, Mesh, Texture, Vertex};
use std::{borrow::Cow, collections::HashMap, io::Read, sync::Arc};

const MAGIC: &[u8] = b"Kaydara FBX Binary  \0\x1a\0";
const CUT: &str = "it is cut short";
const DAMAGED: &str = "it is damaged";
/// Records and their values together, in the parts that are read.
const MAX_RECORDS: usize = 8_000_000;
const MAX_DEPTH: usize = 16;
/// Numbers in one list: four for each corner of every triangle.
const MAX_NUMBERS: usize = MAX_TRIANGLES * 12;
/// Bytes unpacked from one file.
const MAX_UNPACKED: u64 = 4 << 30;

enum Value<'a> {
    Whole(i64),
    Real(f64),
    Bytes(&'a [u8]),
    List {
        kind: u8,
        count: usize,
        packed: bool,
        bytes: &'a [u8],
    },
}

impl Value<'_> {
    fn whole(&self) -> Option<i64> {
        match self {
            Self::Whole(v) => Some(*v),
            Self::Real(v) => Some(*v as i64),
            _ => None,
        }
    }
    fn real(&self) -> Option<f64> {
        match self {
            Self::Whole(v) => Some(*v as f64),
            Self::Real(v) => Some(*v),
            _ => None,
        }
    }
    fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }
    /// Text up to where an object's name ends and its class starts.
    fn text(&self) -> Option<Cow<'_, str>> {
        let bytes = self.bytes()?;
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        Some(String::from_utf8_lossy(&bytes[..end]))
    }
}

struct Node<'a> {
    name: &'a [u8],
    values: Vec<Value<'a>>,
    children: Vec<Node<'a>>,
}

impl<'a> Node<'a> {
    fn child(&self, name: &str) -> Option<&Node<'a>> {
        self.children.iter().find(|c| c.name == name.as_bytes())
    }
    fn text(&self, child: &str) -> Option<Cow<'_, str>> {
        self.child(child)?.values.first()?.text()
    }
    fn id(&self) -> Option<i64> {
        self.values.first()?.whole()
    }
    /// A property's numbers, from the list objects keep them in.
    fn property<const N: usize>(&self, name: &str) -> Option<[f64; N]> {
        let list = self.child("Properties70")?;
        let property = list
            .children
            .iter()
            .find(|p| p.values.first().and_then(Value::bytes) == Some(name.as_bytes()))?;
        let mut out = [0.0; N];
        for (i, out) in out.iter_mut().enumerate() {
            // Name, type, label and flags come first.
            *out = property.values.get(4 + i)?.real()?;
        }
        out.iter().all(|v| v.is_finite()).then_some(out)
    }
}

/// Reads records in order.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// From version 7.5, places in the file take eight bytes.
    wide: bool,
    left: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(count).ok_or(CUT)?;
        let bytes = self.bytes.get(self.at..end).ok_or(CUT)?;
        self.at = end;
        Ok(bytes)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.take(N)?.try_into().map_err(|_| CUT.into())
    }
    fn word(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.array()?) as usize)
    }
    fn place(&mut self) -> Result<usize, String> {
        if self.wide {
            usize::try_from(u64::from_le_bytes(self.array()?)).map_err(|_| CUT.into())
        } else {
            self.word()
        }
    }
    fn spend(&mut self) -> Result<(), String> {
        self.left = self.left.checked_sub(1).ok_or("it has too many parts")?;
        Ok(())
    }
    fn value(&mut self) -> Result<Value<'a>, String> {
        self.spend()?;
        let [kind] = self.array()?;
        Ok(match kind {
            b'C' | b'B' => Value::Whole(i64::from(self.array::<1>()?[0])),
            b'Y' => Value::Whole(i64::from(i16::from_le_bytes(self.array()?))),
            b'I' => Value::Whole(i64::from(i32::from_le_bytes(self.array()?))),
            b'L' => Value::Whole(i64::from_le_bytes(self.array()?)),
            b'F' => Value::Real(f64::from(f32::from_le_bytes(self.array()?))),
            b'D' => Value::Real(f64::from_le_bytes(self.array()?)),
            b'S' | b'R' => {
                let length = self.word()?;
                Value::Bytes(self.take(length)?)
            }
            b'f' | b'd' | b'l' | b'i' | b'b' | b'c' => {
                let (count, packing, length) = (self.word()?, self.word()?, self.word()?);
                let width = width(kind);
                let length = match packing {
                    0 => count.checked_mul(width).ok_or(CUT)?,
                    1 => length,
                    _ => return Err(DAMAGED.into()),
                };
                Value::List {
                    kind,
                    count,
                    packed: packing == 1,
                    bytes: self.take(length)?,
                }
            }
            _ => return Err(DAMAGED.into()),
        })
    }
    /// The records up to `end`, or to the empty one that closes a list.
    fn nodes(&mut self, end: usize, depth: usize, inside: &[u8]) -> Result<Vec<Node<'a>>, String> {
        if depth > MAX_DEPTH {
            return Err(DAMAGED.into());
        }
        let mut out = Vec::new();
        while self.at < end {
            let (stop, count, _) = (self.place()?, self.place()?, self.place()?);
            let [length] = self.array()?;
            let name = self.take(usize::from(length))?;
            if stop == 0 {
                break;
            }
            if stop < self.at || stop > end {
                return Err(CUT.into());
            }
            // Animations and the like can be most of a file.
            let wanted: &[&[u8]] = match (depth, inside) {
                (0, _) => &[b"Objects", b"Connections", b"GlobalSettings"],
                (1, b"Objects") => &[b"Geometry", b"Model", b"Material", b"Texture", b"Video"],
                _ => &[],
            };
            if wanted.is_empty() || wanted.contains(&name) {
                self.spend()?;
                let mut values = Vec::new();
                for _ in 0..count {
                    values.push(self.value()?);
                }
                if self.at > stop {
                    return Err(DAMAGED.into());
                }
                let children = self.nodes(stop, depth + 1, name)?;
                out.push(Node {
                    name,
                    values,
                    children,
                });
            }
            self.at = stop;
        }
        Ok(out)
    }
}

fn width(kind: u8) -> usize {
    match kind {
        b'd' | b'l' => 8,
        b'f' | b'i' => 4,
        _ => 1,
    }
}

/// Lists of numbers, unpacked within a limit.
struct Lists {
    left: u64,
}

impl Lists {
    fn read<T>(
        &mut self,
        node: Option<&Node>,
        float: impl Fn(f64) -> T,
        whole: impl Fn(i64) -> T,
    ) -> Result<Vec<T>, String> {
        let Some(Value::List {
            kind,
            count,
            packed,
            bytes,
        }) = node.and_then(|n| n.values.first())
        else {
            return Ok(Vec::new());
        };
        if *count > MAX_NUMBERS {
            return Err(too_many());
        }
        let width = width(*kind);
        let needed = count * width;
        let bytes = if *packed {
            self.left = self
                .left
                .checked_sub(needed as u64)
                .ok_or("it is too large")?;
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(*bytes)
                .take(needed as u64)
                .read_to_end(&mut out)
                .map_err(|_| DAMAGED)?;
            Cow::Owned(out)
        } else {
            Cow::Borrowed(*bytes)
        };
        if bytes.len() != needed {
            return Err(DAMAGED.into());
        }
        Ok(bytes
            .chunks_exact(width)
            .map(|b| match (kind, b) {
                (b'd', &[a, b, c, d, e, f, g, h]) => {
                    float(f64::from_le_bytes([a, b, c, d, e, f, g, h]))
                }
                (b'l', &[a, b, c, d, e, f, g, h]) => {
                    whole(i64::from_le_bytes([a, b, c, d, e, f, g, h]))
                }
                (b'f', &[a, b, c, d]) => float(f64::from(f32::from_le_bytes([a, b, c, d]))),
                (_, &[a, b, c, d]) => whole(i64::from(i32::from_le_bytes([a, b, c, d]))),
                _ => whole(i64::from(b[0])),
            })
            .collect())
    }
    fn floats(&mut self, node: Option<&Node>) -> Result<Vec<f32>, String> {
        self.read(node, |v| v as f32, |v| v as f32)
    }
    fn wholes(&mut self, node: Option<&Node>) -> Result<Vec<i32>, String> {
        let whole = |v: i64| i32::try_from(v).unwrap_or(i32::MAX);
        self.read(node, |v| v as i32, whole)
    }
    /// Values given for corners, points or faces. None when the shape has
    /// none of this kind.
    fn layer<const N: usize>(
        &mut self,
        shape: &Node,
        [layer, values, index]: [&str; 3],
    ) -> Result<Option<Layer<N>>, String> {
        let Some(node) = shape.child(layer) else {
            return Ok(None);
        };
        let Some(by) = By::read(node) else {
            return Ok(None);
        };
        let numbers = self.floats(node.child(values))?;
        let values: Vec<[f32; N]> = numbers
            .chunks_exact(N)
            .filter_map(|v| v.try_into().ok())
            .collect();
        let direct = node
            .text("ReferenceInformationType")
            .is_some_and(|t| t == "Direct");
        let index = match node.child(index) {
            Some(index) if !direct => Some(self.wholes(Some(index))?),
            _ => None,
        };
        Ok((!values.is_empty()).then_some(Layer { by, values, index }))
    }
}

#[derive(Clone, Copy)]
enum By {
    Corner,
    Point,
    Face,
    All,
}

impl By {
    fn read(node: &Node) -> Option<Self> {
        Some(match &*node.text("MappingInformationType")? {
            "ByPolygonVertex" => Self::Corner,
            "ByVertice" | "ByVertex" => Self::Point,
            "ByPolygon" => Self::Face,
            "AllSame" => Self::All,
            _ => return None,
        })
    }
    fn pick(self, corner: usize, point: usize, face: usize) -> usize {
        match self {
            Self::Corner => corner,
            Self::Point => point,
            Self::Face => face,
            Self::All => 0,
        }
    }
}

struct Layer<const N: usize> {
    by: By,
    values: Vec<[f32; N]>,
    index: Option<Vec<i32>>,
}

impl<const N: usize> Layer<N> {
    fn get(&self, corner: usize, point: usize, face: usize) -> Option<[f32; N]> {
        let mut at = self.by.pick(corner, point, face);
        if let Some(index) = &self.index {
            at = usize::try_from(*index.get(at)?).ok()?;
        }
        self.values.get(at).copied()
    }
}

fn moved(by: [f64; 3]) -> Matrix {
    let mut out = IDENTITY;
    for axis in 0..3 {
        out[3][axis] = by[axis] as f32;
    }
    out
}
fn sized(by: [f64; 3]) -> Matrix {
    let mut out = IDENTITY;
    for axis in 0..3 {
        out[axis][axis] = by[axis] as f32;
    }
    out
}
/// Turned by degrees about each axis, in one of FBX's orders.
fn turned(by: [f64; 3], order: usize) -> Matrix {
    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 2, 0],
        [1, 0, 2],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let mut out = IDENTITY;
    for &axis in ORDERS.get(order).unwrap_or(&ORDERS[0]) {
        let (sin, cos) = by[axis].to_radians().sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut turn = IDENTITY;
        turn[a][a] = cos as f32;
        turn[a][b] = sin as f32;
        turn[b][a] = -sin as f32;
        turn[b][b] = cos as f32;
        out = multiply(&turn, &out);
    }
    out
}
fn flipped(m: &Matrix) -> Matrix {
    let mut out = *m;
    for (a, column) in out.iter_mut().enumerate() {
        for (b, value) in column.iter_mut().enumerate() {
            *value = m[b][a];
        }
    }
    out
}

/// Where a node puts what is in it, from the parts FBX makes it of.
fn local(model: &Node) -> Matrix {
    let of = |name: &str| model.property::<3>(name).unwrap_or([0.0; 3]);
    let size = |name: &str| model.property::<3>(name).unwrap_or([1.0; 3]);
    let back = |v: [f64; 3]| v.map(|v| -v);
    let order = model
        .property::<1>("RotationOrder")
        .map_or(0, |[order]| order.max(0.0) as usize);
    [
        moved(of("Lcl Translation")),
        moved(of("RotationOffset")),
        moved(of("RotationPivot")),
        turned(of("PreRotation"), 0),
        turned(of("Lcl Rotation"), order),
        flipped(&turned(of("PostRotation"), 0)),
        moved(back(of("RotationPivot"))),
        moved(of("ScalingOffset")),
        moved(of("ScalingPivot")),
        sized(size("Lcl Scaling")),
        moved(back(of("ScalingPivot"))),
    ]
    .iter()
    .fold(IDENTITY, |all, m| multiply(&all, m))
}

/// What only a node's own shape follows, not the nodes below it.
fn own(model: &Node) -> Matrix {
    let of = |name: &str| model.property::<3>(name).unwrap_or([0.0; 3]);
    let size = model.property("GeometricScaling").unwrap_or([1.0; 3]);
    multiply(
        &multiply(
            &moved(of("GeometricTranslation")),
            &turned(of("GeometricRotation"), 0),
        ),
        &sized(size),
    )
}

/// The file's own up and front turned to Y up, facing Z.
fn upright(settings: Option<&Node>) -> Matrix {
    let axis = |name: &str| -> Option<(usize, f32)> {
        let settings = settings?;
        let [axis] = settings.property::<1>(name)?;
        let [sign] = settings.property::<1>(&format!("{name}Sign"))?;
        let axis = [0.0, 1.0, 2.0].iter().position(|a| *a == axis)?;
        Some((axis, if sign < 0.0 { -1.0 } else { 1.0 }))
    };
    let (Some(right), Some(up), Some(front)) =
        (axis("CoordAxis"), axis("UpAxis"), axis("FrontAxis"))
    else {
        return IDENTITY;
    };
    if right.0 == up.0 || up.0 == front.0 || front.0 == right.0 {
        return IDENTITY;
    }
    let mut out = [[0.0; 4]; 4];
    out[3][3] = 1.0;
    for (row, (axis, sign)) in [right, up, front].into_iter().enumerate() {
        out[axis][row] = sign;
    }
    out
}

/// What a texture is connected to when it is the surface's color.
fn colors_surface(property: &str) -> bool {
    matches!(
        property,
        "DiffuseColor"
            | "Diffuse"
            | "Maya|baseColor"
            | "Maya|TEX_color_map"
            | "3dsMax|Parameters|base_color_map"
            | "3dsMax|Parameters|diffuse_map"
            | "3dsMax|main|basecolor_map"
    )
}

struct Scene<'a> {
    objects: HashMap<i64, &'a Node<'a>>,
    /// What is connected to an object, in the file's order, and to which of
    /// its properties.
    below: HashMap<i64, Vec<(i64, String)>>,
}

impl<'a> Scene<'a> {
    fn below(&self, id: i64, kind: &str) -> impl Iterator<Item = (i64, &'a Node<'a>, &str)> {
        let kind = kind.as_bytes().to_vec();
        self.below
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(move |(child, property)| {
                let node = *self.objects.get(child)?;
                (node.name == kind).then_some((*child, node, property.as_str()))
            })
    }
    fn texture(&self, material: i64, files: &mut Files) -> Option<Arc<Texture>> {
        let (id, texture, _) = self
            .below(material, "Texture")
            .find(|(_, _, property)| colors_surface(property))?;
        let video = self.below(id, "Video").next().map(|(_, video, _)| video);
        // The picture itself, when the file has it.
        let content = video
            .and_then(|v| v.child("Content")?.values.first()?.bytes())
            .filter(|content| !content.is_empty());
        if let Some(content) = content {
            return match files.decode(content) {
                Ok(texture) => Some(texture),
                Err(_) => {
                    files.note("A texture in it could not be read".into());
                    None
                }
            };
        }
        let name = [Some(texture), video]
            .into_iter()
            .flatten()
            .flat_map(|node| ["RelativeFilename", "FileName", "Filename"].map(|n| node.text(n)))
            .flatten()
            .find(|name| !base(name).is_empty())?;
        files.picture(&name, false)
    }
    fn material(&self, id: i64, node: &Node, files: &mut Files) -> Material {
        let name = node.values.get(1).and_then(Value::text);
        let name = name.filter(|n| !n.is_empty()).unwrap_or("Material".into());
        let mut out = Material::plain(&short(&name));
        let color = [
            "DiffuseColor",
            "Maya|baseColor",
            "3dsMax|Parameters|base_color",
            "3dsMax|main|basecolor",
            "Diffuse",
        ]
        .iter()
        .find_map(|name| node.property::<3>(name));
        if let Some(color) = color {
            out.color = color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        out.texture = self.texture(id, files);
        if out.texture.is_some() {
            out.color = [255; 3];
        }
        out
    }
}

pub(crate) fn fbx(bytes: &[u8], files: &mut Files) -> Result<Mesh, String> {
    if !bytes.starts_with(MAGIC) {
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).into_owned();
        return Err(if start.contains("FBX") {
            "it is a text FBX; export it as binary FBX or as .glb".into()
        } else {
            "not an FBX model".into()
        });
    }
    let mut reader = Reader {
        bytes,
        at: MAGIC.len(),
        wide: false,
        left: MAX_RECORDS,
    };
    let version = reader.word()?;
    if version < 7000 {
        return Err("it is an old FBX; export it as FBX 2011 or later, or as .glb".into());
    }
    reader.wide = version >= 7500;
    let top = reader.nodes(bytes.len(), 0, b"")?;
    let find = |name: &str| top.iter().find(|n| n.name == name.as_bytes());

    let mut scene = Scene {
        objects: HashMap::new(),
        below: HashMap::new(),
    };
    let objects = find("Objects").map_or(&[][..], |n| &n.children);
    for object in objects {
        if let Some(id) = object.id() {
            scene.objects.insert(id, object);
        }
    }
    for link in find("Connections").into_iter().flat_map(|n| &n.children) {
        if let [_, child, parent, property @ ..] = &link.values[..]
            && let (Some(child), Some(parent)) = (child.whole(), parent.whole())
        {
            let property = property.first().and_then(Value::text).unwrap_or_default();
            let list = scene.below.entry(parent).or_default();
            list.push((child, property.into_owned()));
        }
    }

    // Where every node is, from the top down. One in a loop is never met.
    let mut waiting: Vec<(i64, Matrix)> = vec![(0, upright(find("GlobalSettings")))];
    let mut placed: Vec<(i64, i64, Matrix)> = Vec::new();
    let mut met = std::collections::HashSet::new();
    while let Some((parent, place)) = waiting.pop() {
        for (id, model, _) in scene.below(parent, "Model") {
            if !met.insert(id) {
                continue;
            }
            if met.len() > MAX_NODES {
                return Err("it has too many parts".into());
            }
            let here = multiply(&place, &local(model));
            waiting.push((id, here));
            for (shape, ..) in scene.below(id, "Geometry") {
                placed.push((shape, id, multiply(&here, &own(model))));
            }
        }
    }
    let mut places: HashMap<i64, Vec<(i64, Matrix)>> = HashMap::new();
    for (shape, model, place) in placed {
        places.entry(shape).or_default().push((model, place));
    }

    let mut lists = Lists { left: MAX_UNPACKED };
    let mut out = Mesh::default();
    let mut groups = Vec::new();
    let mut painted: Vec<[[u8; 3]; 3]> = Vec::new();
    let mut colorful = false;
    let mut known: HashMap<Option<i64>, u16> = HashMap::new();
    for shape in objects.iter().filter(|o| o.name == b"Geometry") {
        let Some(places) = shape.id().and_then(|id| places.remove(&id)) else {
            continue;
        };
        let points: Vec<[f32; 3]> = lists
            .floats(shape.child("Vertices"))?
            .chunks_exact(3)
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        let corners = lists.wholes(shape.child("PolygonVertexIndex"))?;
        if points.is_empty() || corners.is_empty() {
            continue;
        }
        let normals = lists.layer::<3>(shape, ["LayerElementNormal", "Normals", "NormalsIndex"])?;
        let layout = lists.layer::<2>(shape, ["LayerElementUV", "UV", "UVIndex"])?;
        let colors = lists.layer::<4>(shape, ["LayerElementColor", "Colors", "ColorIndex"])?;
        out.has_uv |= layout.is_some();
        colorful |= colors
            .as_ref()
            .is_some_and(|c| c.values.iter().any(|v| v[..3] != c.values[0][..3]));
        let made_of = match shape.child("LayerElementMaterial") {
            Some(node) => By::read(node).map(|by| (by, lists.wholes(node.child("Materials")))),
            None => None,
        };
        let made_of = match made_of {
            Some((by, list)) => Some((by, list?)),
            None => None,
        };
        for (model, place) in places {
            let materials: Vec<_> = scene.below(model, "Material").collect();
            let (mut start, mut face) = (0, 0);
            let (mut outline, mut cut) = (Vec::new(), Vec::new());
            while start < corners.len() {
                // A face's last corner is written as minus its index less one.
                let Some(count) = corners[start..].iter().position(|c| *c < 0) else {
                    break;
                };
                let point = |corner: usize| {
                    let index = corners[corner];
                    (if index < 0 { !index } else { index }) as usize
                };
                outline.clear();
                for corner in start..=start + count {
                    let at = points.get(point(corner));
                    let at = at.ok_or("a face refers to a missing point")?;
                    outline.push(transform(&place, *at));
                }
                split(&outline, &mut cut);
                if out.triangles.len() + cut.len() > MAX_TRIANGLES {
                    return Err(too_many());
                }
                let index = made_of
                    .as_ref()
                    .and_then(|(by, list)| list.get(by.pick(start, 0, face)))
                    .map_or(0, |i| usize::try_from(*i).unwrap_or(0));
                let material = materials.get(index);
                let key = material.map(|(id, ..)| *id);
                let number = match known.get(&key) {
                    Some(number) => *number,
                    None if out.materials.len() < MAX_MATERIALS => {
                        out.materials.push(match material {
                            Some((id, node, _)) => scene.material(*id, node, files),
                            None => Material::plain("Surface"),
                        });
                        let number = (out.materials.len() - 1) as u16;
                        known.insert(key, number);
                        number
                    }
                    None => 0,
                };
                for triangle in &cut {
                    let mut given = [true; 3];
                    let made = [0, 1, 2].map(|k| {
                        let corner = start + triangle[k];
                        let point = point(corner);
                        let normal = normals
                            .as_ref()
                            .and_then(|n| n.get(corner, point, face))
                            .filter(|n| *n != [0.0; 3]);
                        given[k] = normal.is_some();
                        let uv = layout.as_ref().and_then(|l| l.get(corner, point, face));
                        Vertex {
                            at: outline[triangle[k]],
                            normal: normal.map_or([0.0; 3], |n| transform_normal(&place, n)),
                            // The layout starts at the bottom.
                            uv: uv.map_or([0.0; 2], |[u, v]| [u, 1.0 - v]),
                        }
                    });
                    let made = turned_out(&place, made);
                    push_flat(&mut out, made);
                    if given == [true; 3] {
                        let last = out.vertices.len() - 3;
                        out.vertices[last..].copy_from_slice(&made);
                        groups.extend([GIVEN; 3]);
                    } else {
                        groups.extend([1; 3]);
                    }
                    out.material.push(number);
                    let plain = out.materials[usize::from(number)].color;
                    painted.push(turned_out(
                        &place,
                        triangle.map(|i| {
                            let color = colors
                                .as_ref()
                                .and_then(|c| c.get(start + i, point(start + i), face));
                            color.map_or(plain, |[r, g, b, _]| {
                                [r, g, b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
                            })
                        }),
                    ));
                }
                start += count + 1;
                face += 1;
            }
        }
    }
    smooth(&mut out, &groups);
    weld(&mut out);
    if colorful && !out.has_uv {
        paint_corners(&mut out, &painted);
    } else if colorful && out.materials.iter().all(|m| m.texture.is_none()) {
        files.note(COLORS_HIDDEN.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    enum Is {
        I(i32),
        L(i64),
        D(f64),
        S(&'static str),
        R(Vec<u8>),
        Reals(Vec<f64>),
        Floats(Vec<f32>),
        Wholes(Vec<i32>),
    }
    use Is::*;

    /// A record as it stands in a file, starting at `at`.
    fn record(at: usize, wide: bool, node: &Built) -> Vec<u8> {
        let mut values = Vec::new();
        let list = |out: &mut Vec<u8>, kind: u8, count: usize, bytes: Vec<u8>| {
            out.push(kind);
            out.extend((count as u32).to_le_bytes());
            // As exporters do: only long lists are packed.
            let packed = bytes.len() > 40;
            let bytes = if packed {
                use std::io::Write;
                let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
                zip.write_all(&bytes).unwrap();
                zip.finish().unwrap()
            } else {
                bytes
            };
            out.extend(u32::from(packed).to_le_bytes());
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend(bytes);
        };
        for value in &node.values {
            let out = &mut values;
            match value {
                I(v) => {
                    out.push(b'I');
                    out.extend(v.to_le_bytes());
                }
                L(v) => {
                    out.push(b'L');
                    out.extend(v.to_le_bytes());
                }
                D(v) => {
                    out.push(b'D');
                    out.extend(v.to_le_bytes());
                }
                S(v) => {
                    out.push(b'S');
                    out.extend((v.len() as u32).to_le_bytes());
                    out.extend(v.bytes());
                }
                R(v) => {
                    out.push(b'R');
                    out.extend((v.len() as u32).to_le_bytes());
                    out.extend(v);
                }
                Reals(v) => {
                    let bytes = v.iter().flat_map(|v| v.to_le_bytes()).collect();
                    list(out, b'd', v.len(), bytes);
                }
                Floats(v) => {
                    let bytes = v.iter().flat_map(|v| v.to_le_bytes()).collect();
                    list(out, b'f', v.len(), bytes);
                }
                Wholes(v) => {
                    let bytes = v.iter().flat_map(|v| v.to_le_bytes()).collect();
                    list(out, b'i', v.len(), bytes);
                }
            }
        }
        let size = if wide { 8 } else { 4 };
        let head = size * 3 + 1 + node.name.len();
        let mut body = values.clone();
        for child in &node.children {
            body.extend(record(at + head + body.len(), wide, child));
        }
        if !node.children.is_empty() {
            body.extend(vec![0; size * 3 + 1]);
        }
        let mut out = Vec::new();
        for place in [at + head + body.len(), node.values.len(), values.len()] {
            out.extend(&(place as u64).to_le_bytes()[..size]);
        }
        out.push(node.name.len() as u8);
        out.extend(node.name.bytes());
        out.extend(body);
        out
    }

    struct Built {
        name: &'static str,
        values: Vec<Is>,
        children: Vec<Built>,
    }
    fn node(name: &'static str, values: Vec<Is>, children: Vec<Built>) -> Built {
        Built {
            name,
            values,
            children,
        }
    }
    fn property(name: &'static str, values: Vec<Is>) -> Built {
        let mut all = vec![S(name), S(""), S(""), S("A")];
        all.extend(values);
        node("P", all, vec![])
    }
    fn vector(name: &'static str, [x, y, z]: [f64; 3]) -> Built {
        property(name, vec![D(x), D(y), D(z)])
    }
    fn layer(name: &'static str, by: &'static str, how: &'static str, rest: Vec<Built>) -> Built {
        let mut children = vec![
            node("MappingInformationType", vec![S(by)], vec![]),
            node("ReferenceInformationType", vec![S(how)], vec![]),
        ];
        children.extend(rest);
        node(name, vec![I(0)], children)
    }
    fn file(version: u32, nodes: &[Built]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(version.to_le_bytes());
        for node in nodes {
            let at = out.len();
            out.extend(record(at, version >= 7500, node));
        }
        out.extend([0; 25]);
        out
    }
    fn png(color: [u8; 4]) -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba(color))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    }

    /// A square with two triangles' worth of points and a triangle beside
    /// it, Z up, in a node that turns, sizes and moves it below another.
    fn sample(content: Vec<u8>) -> Vec<Built> {
        let settings = node(
            "Properties70",
            vec![],
            vec![
                property("UpAxis", vec![I(2)]),
                property("UpAxisSign", vec![I(1)]),
                property("FrontAxis", vec![I(1)]),
                property("FrontAxisSign", vec![I(-1)]),
                property("CoordAxis", vec![I(0)]),
                property("CoordAxisSign", vec![I(1)]),
            ],
        );
        let shape = vec![
            node(
                "Vertices",
                vec![Reals(vec![
                    0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0., 2., 0., 0.,
                ])],
                vec![],
            ),
            node(
                "PolygonVertexIndex",
                vec![Wholes(vec![0, 1, 2, !3, 1, 4, !2])],
                vec![],
            ),
            layer(
                "LayerElementNormal",
                "ByPolygonVertex",
                "Direct",
                vec![node("Normals", vec![Reals([0., 0., 1.].repeat(7))], vec![])],
            ),
            layer(
                "LayerElementUV",
                "ByPolygonVertex",
                "IndexToDirect",
                vec![
                    node(
                        "UV",
                        vec![Reals(vec![0., 0., 1., 0., 1., 1., 0., 0.25])],
                        vec![],
                    ),
                    node("UVIndex", vec![Wholes(vec![0, 1, 2, 3, 0, 1, 2])], vec![]),
                ],
            ),
            layer(
                "LayerElementMaterial",
                "ByPolygon",
                "IndexToDirect",
                vec![node("Materials", vec![Wholes(vec![1, 0])], vec![])],
            ),
        ];
        let link = |child, parent| node("C", vec![S("OO"), L(child), L(parent)], vec![]);
        vec![
            node("GlobalSettings", vec![], vec![settings]),
            // Not looked at, whatever is in it.
            node("Takes", vec![S("")], vec![node("Odd", vec![], vec![])]),
            node(
                "Objects",
                vec![],
                vec![
                    node(
                        "Geometry",
                        vec![L(10), S("Shape\0\x01Geometry"), S("Mesh")],
                        shape,
                    ),
                    node(
                        "Model",
                        vec![L(20), S("Parent\0\x01Model"), S("Null")],
                        vec![node(
                            "Properties70",
                            vec![],
                            vec![vector("Lcl Translation", [0.0, 0.0, 10.0])],
                        )],
                    ),
                    node(
                        "Model",
                        vec![L(21), S("Child\0\x01Model"), S("Mesh")],
                        vec![node(
                            "Properties70",
                            vec![],
                            vec![
                                // Stands the square on its edge.
                                vector("Lcl Rotation", [90.0, 0.0, 0.0]),
                                vector("Lcl Scaling", [2.0, 2.0, 2.0]),
                                vector("Lcl Translation", [1.0, 0.0, 0.0]),
                            ],
                        )],
                    ),
                    node(
                        "Material",
                        vec![L(30), S("Red\0\x01Material"), S("")],
                        vec![node(
                            "Properties70",
                            vec![],
                            vec![vector("DiffuseColor", [1.0, 0.0, 0.0])],
                        )],
                    ),
                    node(
                        "Material",
                        vec![L(31), S("Skin\0\x01Material"), S("")],
                        vec![],
                    ),
                    node(
                        "Texture",
                        vec![L(40), S("T\0\x01Texture"), S("")],
                        vec![node(
                            "RelativeFilename",
                            vec![S("..\\somewhere\\the skin.png")],
                            vec![],
                        )],
                    ),
                    node(
                        "Video",
                        vec![L(41), S("V\0\x01Video"), S("Clip")],
                        vec![node("Content", vec![R(content)], vec![])],
                    ),
                    node("AnimationCurve", vec![L(50), S("")], vec![]),
                ],
            ),
            node(
                "Connections",
                vec![],
                vec![
                    link(20, 0),
                    link(21, 20),
                    link(10, 21),
                    link(30, 21),
                    link(31, 21),
                    node("C", vec![S("OP"), L(40), L(31), S("DiffuseColor")], vec![]),
                    link(41, 40),
                    // A loop off the tree.
                    link(20, 21),
                ],
            ),
        ]
    }
    fn open(bytes: &[u8]) -> Result<Mesh, String> {
        fbx(bytes, &mut Files::new(None))
    }

    #[test]
    fn shapes_are_read_with_their_nodes_materials_and_layout() {
        for version in [7400, 7700] {
            let bytes = file(version, &sample(png([5, 6, 7, 255])));
            let mut files = Files::new(None);
            let mesh = fbx(&bytes, &mut files).unwrap();
            assert!(files.notes.is_empty() && mesh.has_uv);
            assert_eq!(mesh.triangles.len(), 3);
            // The square and the triangle share a corner.
            assert_eq!(mesh.vertices.len(), 6);
            let names: Vec<_> = mesh.materials.iter().map(|m| m.name.as_str()).collect();
            assert_eq!(names, ["Skin", "Red"]);
            assert_eq!(mesh.material, [0, 0, 1]);
            assert_eq!(mesh.materials[1].color, [255, 0, 0]);
            let texture = mesh.materials[0].texture.as_ref().unwrap();
            assert_eq!(texture.texel(0, 0), [5, 6, 7, 255]);
            // Standing up ten above the ground, facing the viewer.
            let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|c| (a[c] - b[c]).abs() < 1e-5);
            let [a, b, c] = mesh.triangles[0].map(|i| mesh.vertices[i as usize]);
            assert!(near(a.at, [1.0, 10.0, 0.0]), "{a:?}");
            assert!(near(b.at, [3.0, 10.0, 0.0]), "{b:?}");
            assert!(near(c.at, [3.0, 12.0, 0.0]), "{c:?}");
            assert!(near(a.normal, [0.0, 0.0, 1.0]), "{a:?}");
            assert_eq!([a.uv, b.uv, c.uv], [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
            assert!(mesh.checked().is_ok());
        }
    }

    #[test]
    fn a_texture_beside_the_model_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = file(7400, &sample(Vec::new()));
        let mut files = Files::new(Some(dir.path()));
        let mesh = fbx(&bytes, &mut files).unwrap();
        assert!(mesh.materials[0].texture.is_none());
        assert_eq!(
            files.notes,
            ["The texture the skin.png is not with the model"]
        );
        std::fs::write(dir.path().join("the skin.png"), png([1, 1, 1, 255])).unwrap();
        let mut files = Files::new(Some(dir.path()));
        let mesh = fbx(&bytes, &mut files).unwrap();
        assert!(mesh.materials[0].texture.is_some() && files.notes.is_empty());
    }

    #[test]
    fn turns_follow_their_order_and_pivots() {
        let at = |m: &Matrix, p| transform(m, p).map(|v| (v * 1000.0).round() / 1000.0 + 0.0);
        // X first: Y goes to Z, which the turn about Y brings to X.
        let turn = turned([90.0, 90.0, 0.0], 0);
        assert_eq!(at(&turn, [0.0, 1.0, 0.0]), [1.0, 0.0, 0.0]);
        // Y first leaves Y, which then goes to Z.
        let turn = turned([90.0, 90.0, 0.0], 3);
        assert_eq!(at(&turn, [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
        let model = |list: Vec<Built>| {
            let bytes = file(
                7400,
                &[node(
                    "Objects",
                    vec![],
                    vec![node(
                        "Model",
                        vec![L(1)],
                        vec![node("Properties70", vec![], list)],
                    )],
                )],
            );
            let mut reader = Reader {
                bytes: &bytes,
                at: 27,
                wide: false,
                left: 1000,
            };
            let top = reader.nodes(bytes.len(), 0, b"").unwrap();
            local(&top[0].children[0])
        };
        // Turned about a point beside it.
        let pivot = model(vec![
            vector("RotationPivot", [1.0, 0.0, 0.0]),
            vector("Lcl Rotation", [0.0, 0.0, 180.0]),
        ]);
        assert_eq!(at(&pivot, [0.0; 3]), [2.0, 0.0, 0.0]);
        let undone = model(vec![
            vector("PreRotation", [0.0, 30.0, 10.0]),
            vector("PostRotation", [0.0, 30.0, 10.0]),
        ]);
        assert_eq!(at(&undone, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn colors_at_points_and_missing_normals() {
        let mut nodes = sample(Vec::new());
        let shape = &mut nodes[2].children[0];
        shape
            .children
            .retain(|c| matches!(c.name, "Vertices" | "PolygonVertexIndex"));
        shape.children.push(layer(
            "LayerElementColor",
            "ByVertice",
            "Direct",
            vec![node(
                "Colors",
                vec![Floats((0..20).map(|i| (i % 7) as f32 / 7.0).collect())],
                vec![],
            )],
        ));
        let mesh = open(&file(7400, &nodes)).unwrap();
        assert!(!mesh.has_uv && mesh.materials[0].texture.is_some());
        assert!(mesh.vertices.iter().all(|v| v.normal[2] > 0.99));
    }

    #[test]
    fn a_mirrored_node_keeps_faces_and_normals_together() {
        let mut nodes = sample(Vec::new());
        nodes[2].children[2].children[0].children[1] = vector("Lcl Scaling", [-2.0, 2.0, 2.0]);
        let mesh = open(&file(7400, &nodes)).unwrap();
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
            let face =
                crate::mesh::cross(crate::mesh::sub(b.at, a.at), crate::mesh::sub(c.at, a.at));
            assert!(face[2] > 0.0 && a.normal[2] > 0.99);
        }
    }

    #[test]
    fn cut_damaged_and_other_files_give_errors_not_panics() {
        for version in [7400, 7700] {
            let whole = file(version, &sample(png([1, 2, 3, 255])));
            for length in 0..whole.len() {
                let _ = open(&whole[..length]).and_then(Mesh::checked);
            }
            for at in 0..whole.len() {
                for value in [0, 1, b'd', 0x7F, 0xFF] {
                    let mut damaged = whole.clone();
                    damaged[at] = value;
                    let _ = open(&damaged).and_then(Mesh::checked);
                }
            }
        }
        // A list that says it is far longer than its data unpacks to.
        let mut lists = Lists { left: MAX_UNPACKED };
        let list = |count| Node {
            name: b"Vertices",
            values: vec![Value::List {
                kind: b'd',
                count,
                packed: true,
                bytes: &[],
            }],
            children: Vec::new(),
        };
        assert!(lists.floats(Some(&list(1000))).is_err());
        assert!(lists.floats(Some(&list(usize::MAX))).is_err());
        assert!(
            open(b"; FBX 7.3.0 project file")
                .unwrap_err()
                .contains("text FBX")
        );
        assert!(open(&file(6100, &[])).unwrap_err().contains("2011"));
        assert!(open(b"hello").unwrap_err().contains("not an FBX"));
    }
}
