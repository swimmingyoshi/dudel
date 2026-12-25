//! PLY files, text and binary. The format does not say which way is up:
//! Blender writes them with Z up, so that is what is read here.
use super::{
    MAX_VERTICES,
    files::Files,
    surface::{COLORS_HIDDEN, paint_corners, push_flat, smooth, split, stand_up, weld},
    too_many,
};
use crate::mesh::{MAX_TRIANGLES, Material, Mesh, Vertex};

const CUT: &str = "it is cut short";
const MAX_PROPERTIES: usize = 256;

#[derive(Clone, Copy, PartialEq)]
enum Number {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Number {
    fn named(name: &str) -> Result<Self, String> {
        Ok(match name {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return Err("unknown number format".into()),
        })
    }
    /// What a full color is in this format.
    fn full(self) -> f64 {
        match self {
            Self::I8 => 127.0,
            Self::U8 => 255.0,
            Self::I16 => 32767.0,
            Self::U16 => 65535.0,
            Self::I32 | Self::U32 => 255.0,
            Self::F32 | Self::F64 => 1.0,
        }
    }
}

struct Property<'a> {
    name: &'a str,
    /// A list's count comes first, in this format.
    list: Option<Number>,
    number: Number,
}

struct Element<'a> {
    name: &'a str,
    count: usize,
    properties: Vec<Property<'a>>,
}

#[derive(Clone, Copy)]
enum Form {
    Text,
    Little,
    Big,
}

/// The numbers after the header, one at a time.
struct Body<'a> {
    form: Form,
    rest: &'a [u8],
}

impl Body<'_> {
    fn next(&mut self, number: Number) -> Result<f64, String> {
        if matches!(self.form, Form::Text) {
            let rest = self.rest.trim_ascii_start();
            let end = rest
                .iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(rest.len());
            let (word, rest) = rest.split_at(end);
            self.rest = rest;
            if word.is_empty() {
                return Err(CUT.into());
            }
            return std::str::from_utf8(word)
                .ok()
                .and_then(|w| w.parse().ok())
                .ok_or_else(|| "a number could not be read".into());
        }
        let big = matches!(self.form, Form::Big);
        macro_rules! read {
            ($type:ty) => {{
                let (bytes, rest) = self.rest.split_first_chunk().ok_or(CUT)?;
                self.rest = rest;
                if big {
                    <$type>::from_be_bytes(*bytes) as f64
                } else {
                    <$type>::from_le_bytes(*bytes) as f64
                }
            }};
        }
        Ok(match number {
            Number::I8 => read!(i8),
            Number::U8 => read!(u8),
            Number::I16 => read!(i16),
            Number::U16 => read!(u16),
            Number::I32 => read!(i32),
            Number::U32 => read!(u32),
            Number::F32 => read!(f32),
            Number::F64 => read!(f64),
        })
    }
    /// How many numbers a list has; each takes a byte at least.
    fn count(&mut self, number: Number) -> Result<usize, String> {
        let count = self.next(number)?;
        if !(0.0..=self.rest.len() as f64).contains(&count) {
            return Err(CUT.into());
        }
        Ok(count as usize)
    }
}

struct Header<'a> {
    form: Form,
    elements: Vec<Element<'a>>,
    picture: Option<&'a str>,
    /// Where the numbers start.
    end: usize,
}

fn header(bytes: &[u8]) -> Result<Header<'_>, String> {
    let (mut form, mut elements, mut picture) = (None, Vec::<Element>::new(), None);
    let mut at = 0;
    let mut first = true;
    loop {
        let left = bytes.get(at..).unwrap_or(&[]);
        // Old files may end their lines with a return alone.
        let end = left
            .iter()
            .take(4096)
            .position(|b| matches!(b, b'\n' | b'\r'))
            .ok_or("it is damaged")?;
        at += end + 1;
        if left[end] == b'\r' && left.get(end + 1) == Some(&b'\n') {
            at += 1;
        }
        // A name in another encoding only matters where it is used.
        let line = std::str::from_utf8(&left[..end]).unwrap_or("comment");
        let words: Vec<&str> = line.split_whitespace().take(5).collect();
        if std::mem::take(&mut first) {
            if words != ["ply"] {
                return Err("not a PLY model".into());
            }
            continue;
        }
        match words[..] {
            ["format", kind, ..] => {
                form = Some(match kind {
                    "ascii" => Form::Text,
                    "binary_little_endian" => Form::Little,
                    "binary_big_endian" => Form::Big,
                    _ => return Err("unknown number format".into()),
                });
            }
            ["comment", "TextureFile", ..] if picture.is_none() => {
                picture = line.split_once("TextureFile").map(|(_, name)| name.trim());
            }
            ["element", name, count] => {
                if elements.len() >= MAX_PROPERTIES {
                    return Err("it is damaged".into());
                }
                elements.push(Element {
                    name,
                    count: count.parse().map_err(|_| "it is damaged")?,
                    properties: Vec::new(),
                });
            }
            ["property", ref kind @ .., name] => {
                let element = elements.last_mut().ok_or("it is damaged")?;
                let (list, number) = match kind {
                    ["list", count, number] => (Some(Number::named(count)?), *number),
                    [number] => (None, *number),
                    _ => return Err("it is damaged".into()),
                };
                if element.properties.len() >= MAX_PROPERTIES {
                    return Err("it is damaged".into());
                }
                element.properties.push(Property {
                    name,
                    list,
                    number: Number::named(number)?,
                });
            }
            ["end_header"] => {
                return Ok(Header {
                    form: form.ok_or("it is damaged")?,
                    elements,
                    picture,
                    end: at,
                });
            }
            _ => {}
        }
    }
}

/// What a point's number is for, as a place among the values read.
fn meaning(name: &str) -> Option<usize> {
    Some(match name {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        "nx" => 3,
        "ny" => 4,
        "nz" => 5,
        "s" | "u" | "texture_u" | "texture_s" => 6,
        "t" | "v" | "texture_v" | "texture_t" => 7,
        "red" | "r" | "diffuse_red" => 8,
        "green" | "g" | "diffuse_green" => 9,
        "blue" | "b" | "diffuse_blue" => 10,
        _ => return None,
    })
}

pub(crate) fn ply(bytes: &[u8], files: &mut Files) -> Result<Mesh, String> {
    let header = header(bytes)?;
    let mut body = Body {
        form: header.form,
        rest: &bytes[header.end..],
    };
    let mut points: Vec<Vertex> = Vec::new();
    let mut colors: Vec<[u8; 3]> = Vec::new();
    let (mut normals, mut layout) = (false, false);
    // Faces are kept until the points are there, wherever they stand.
    let (mut outlines, mut ends) = (Vec::<u32>::new(), Vec::<usize>::new());
    // For each face corner and each face, when the file has them.
    let (mut corner_uvs, mut face_colors) = (Vec::<[f32; 2]>::new(), Vec::<[u8; 3]>::new());
    let byte = |value: f64, full: f64| (value / full * 255.0).round().clamp(0.0, 255.0) as u8;
    for element in &header.elements {
        if element.properties.is_empty() {
            continue;
        }
        // Every item takes some of what is left.
        if element.count > body.rest.len() {
            return Err(CUT.into());
        }
        let has = |place: usize| {
            element
                .properties
                .iter()
                .any(|p| p.list.is_none() && meaning(p.name) == Some(place))
        };
        let colored = (8..11).all(has);
        if element.name == "vertex" && points.is_empty() {
            if element.count > MAX_VERTICES {
                return Err(too_many());
            }
            if !(0..3).all(has) {
                return Err("its points have no positions".into());
            }
            normals = (3..6).all(has);
            layout = (6..8).all(has);
            for _ in 0..element.count {
                let mut values = [0.0f64; 11];
                for property in &element.properties {
                    if let Some(count) = property.list {
                        for _ in 0..body.count(count)? {
                            body.next(property.number)?;
                        }
                        continue;
                    }
                    let value = body.next(property.number)?;
                    match meaning(property.name) {
                        Some(place @ 8..) => {
                            values[place] = f64::from(byte(value, property.number.full()));
                        }
                        Some(place) => values[place] = value,
                        None => {}
                    }
                }
                let v = values.map(|v| v as f32);
                points.push(Vertex {
                    at: stand_up([v[0], v[1], v[2]]),
                    normal: stand_up([v[3], v[4], v[5]]),
                    // The layout starts at the bottom.
                    uv: if layout { [v[6], 1.0 - v[7]] } else { [0.0; 2] },
                });
                if colored {
                    colors.push([8, 9, 10].map(|i| values[i] as u8));
                }
            }
        } else if element.name == "face" && ends.is_empty() {
            for _ in 0..element.count {
                let start = outlines.len();
                let mut uvs = 0;
                let mut color = [0; 3];
                for property in &element.properties {
                    let Some(count) = property.list else {
                        let value = body.next(property.number)?;
                        if let Some(place @ 8..) = meaning(property.name) {
                            color[place - 8] = byte(value, property.number.full());
                        }
                        continue;
                    };
                    let count = body.count(count)?;
                    match property.name {
                        "vertex_indices" | "vertex_index" if outlines.len() == start => {
                            if outlines.len() + count > MAX_VERTICES {
                                return Err(too_many());
                            }
                            for _ in 0..count {
                                let index = body.next(property.number)?;
                                if index < 0.0 {
                                    return Err("a face refers to a missing point".into());
                                }
                                outlines.push(index as u32);
                            }
                        }
                        "texcoord" if uvs == 0 && count > 1 => {
                            corner_uvs.resize(start, [0.0; 2]);
                            if corner_uvs.len() + count / 2 > MAX_VERTICES {
                                return Err(too_many());
                            }
                            for _ in 0..count / 2 {
                                let u = body.next(property.number)? as f32;
                                let v = body.next(property.number)? as f32;
                                corner_uvs.push([u, 1.0 - v]);
                                uvs += 1;
                            }
                            if count % 2 == 1 {
                                body.next(property.number)?;
                            }
                        }
                        _ => {
                            for _ in 0..count {
                                body.next(property.number)?;
                            }
                        }
                    }
                }
                // One for each corner, whatever the file had.
                if !corner_uvs.is_empty() {
                    corner_uvs.resize(outlines.len(), [0.0; 2]);
                }
                if colored {
                    face_colors.push(color);
                }
                ends.push(outlines.len());
            }
        } else {
            for _ in 0..element.count {
                for property in &element.properties {
                    let count = match property.list {
                        Some(count) => body.count(count)?,
                        None => 1,
                    };
                    for _ in 0..count {
                        body.next(property.number)?;
                    }
                }
            }
        }
    }
    if outlines.iter().any(|i| *i as usize >= points.len()) {
        return Err("a face refers to a missing point".into());
    }

    let mut out = Mesh {
        has_uv: layout || !corner_uvs.is_empty(),
        materials: vec![Material::plain("Surface")],
        ..Mesh::default()
    };
    let share = normals && corner_uvs.is_empty();
    if share {
        out.vertices.clone_from(&points);
    }
    let (mut outline, mut cut) = (Vec::new(), Vec::new());
    let mut painted: Vec<[[u8; 3]; 3]> = Vec::new();
    let mut start = 0;
    for (face, &end) in ends.iter().enumerate() {
        let corners = &outlines[start..end];
        outline.clear();
        outline.extend(corners.iter().map(|i| points[*i as usize].at));
        split(&outline, &mut cut);
        if out.triangles.len() + cut.len() > MAX_TRIANGLES {
            return Err(too_many());
        }
        for triangle in &cut {
            if share {
                out.triangles.push(triangle.map(|i| corners[i]));
            } else {
                let made = triangle.map(|i| {
                    let mut vertex = points[corners[i] as usize];
                    if let Some(uv) = corner_uvs.get(start + i) {
                        vertex.uv = *uv;
                    }
                    vertex
                });
                push_flat(&mut out, made);
                if normals {
                    let last = out.vertices.len() - 3;
                    out.vertices[last..].copy_from_slice(&made);
                }
            }
            if !colors.is_empty() {
                painted.push(triangle.map(|i| colors[corners[i] as usize]));
            } else if let Some(color) = face_colors.get(face) {
                painted.push([*color; 3]);
            }
        }
        start = end;
    }
    out.material = vec![0; out.triangles.len()];
    if !normals {
        smooth(&mut out, &[]);
    }
    if !share {
        weld(&mut out);
    }
    if out.has_uv
        && let Some(name) = header.picture
        && let Some(texture) = files.picture(name, false)
    {
        out.materials[0].texture = Some(texture);
        out.materials[0].color = [255; 3];
    }
    if !out.has_uv {
        paint_corners(&mut out, &painted);
    } else if out.materials[0].texture.is_none()
        && painted.iter().flatten().any(|c| *c != painted[0][0])
    {
        files.note(COLORS_HIDDEN.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(bytes: &[u8]) -> Result<Mesh, String> {
        ply(bytes, &mut Files::new(None))
    }
    /// A square with colors, in one of the three forms.
    fn square(form: Form) -> Vec<u8> {
        let name = match form {
            Form::Text => "ascii",
            Form::Little => "binary_little_endian",
            Form::Big => "binary_big_endian",
        };
        let mut out = format!(
            "ply\nformat {name} 1.0\ncomment made here\nelement vertex 4\nproperty float x\n\
             property double y\nproperty float z\nproperty uchar red\nproperty uchar green\n\
             property uchar blue\nproperty uchar alpha\nelement edge 1\nproperty int vertex1\n\
             element face 1\nproperty uchar flags\nproperty list uchar int vertex_indices\nend_header\n"
        )
        .into_bytes();
        let points = [[0, 0, 200], [1, 0, 100], [1, 1, 50], [0, 1, 0]];
        for [x, z, red] in points {
            match form {
                Form::Text => out.extend(format!("{x} 5 {z}.0 {red} 10 20 255\n").bytes()),
                Form::Little => {
                    out.extend((x as f32).to_le_bytes());
                    out.extend(5f64.to_le_bytes());
                    out.extend((z as f32).to_le_bytes());
                    out.extend([red as u8, 10, 20, 255]);
                }
                Form::Big => {
                    out.extend((x as f32).to_be_bytes());
                    out.extend(5f64.to_be_bytes());
                    out.extend((z as f32).to_be_bytes());
                    out.extend([red as u8, 10, 20, 255]);
                }
            }
        }
        match form {
            Form::Text => out.extend(b"7\n1 4 0 1 2 3\n"),
            Form::Little => {
                out.extend(7i32.to_le_bytes());
                out.extend([1, 4]);
                out.extend((0..4i32).flat_map(i32::to_le_bytes));
            }
            Form::Big => {
                out.extend(7i32.to_be_bytes());
                out.extend([1, 4]);
                out.extend((0..4i32).flat_map(i32::to_be_bytes));
            }
        }
        out
    }

    #[test]
    fn all_three_forms_are_the_same_model_standing_up() {
        let mesh = open(&square(Form::Text)).unwrap();
        assert_eq!(mesh.triangles.len(), 2);
        let top = mesh.vertices.iter().map(|v| v.at[1]).fold(0.0, f32::max);
        assert_eq!(top, 1.0);
        // Seen from the front, where -Y was.
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.normal[2] > 0.99 && v.at[2] == -5.0)
        );
        let texture = mesh.materials[0].texture.as_ref().unwrap();
        for vertex in &mesh.vertices {
            let red = match [vertex.at[0], vertex.at[1]] {
                [0.0, 0.0] => 200.0,
                [1.0, 0.0] => 100.0,
                [1.0, 1.0] => 50.0,
                _ => 0.0,
            };
            let seen = texture.sample(vertex.uv, 0, false);
            assert!((seen[0] - red).abs() < 0.6 && (seen[1] - 10.0).abs() < 0.6);
        }
        assert_eq!(open(&square(Form::Little)).unwrap(), mesh);
        assert_eq!(open(&square(Form::Big)).unwrap(), mesh);
        assert!(!mesh.has_uv && mesh.checked().is_ok());
    }

    #[test]
    fn layouts_normals_and_the_texture_are_read() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]))
            .save(dir.path().join("my skin.png"))
            .unwrap();
        // At the points, as Blender writes them, or at each corner.
        let points = "ply\r\nformat ascii 1.0\r\ncomment TextureFile my skin.png\r\nelement vertex 3\r\n\
            property float x\r\nproperty float y\r\nproperty float z\r\nproperty float nx\r\n\
            property float ny\r\nproperty float nz\r\nproperty float s\r\nproperty float t\r\n\
            element face 1\r\nproperty list uchar uint vertex_index\r\nend_header\r\n\
            0 0 0 0 0 1 0 0\r\n1 0 0 0 0 1 1 0\r\n0 1 0 0 0 1 0 0.75\r\n3 0 1 2\r\n";
        let corners = "ply\nformat ascii 1.0\ncomment TextureFile my skin.png\nelement vertex 3\n\
            property float x\nproperty float y\nproperty float z\nelement face 1\n\
            property list uchar int vertex_indices\nproperty list uchar float texcoord\nend_header\n\
            0 0 0\n1 0 0\n0 1 0\n3 0 1 2 6 0 0 1 0 0 0.75\n";
        for text in [points, corners] {
            let mut files = Files::new(Some(dir.path()));
            let mesh = ply(text.as_bytes(), &mut files).unwrap();
            assert!(mesh.has_uv && files.notes.is_empty());
            let [a, b, c] = mesh.triangles[0].map(|i| mesh.vertices[i as usize]);
            assert_eq!([a.uv, b.uv, c.uv], [[0.0, 1.0], [1.0, 1.0], [0.0, 0.25]]);
            assert_eq!(a.normal, [0.0, 1.0, 0.0]);
            let texture = mesh.materials[0].texture.as_ref().unwrap();
            assert_eq!(texture.texel(0, 0), [1, 2, 3, 255]);
        }
    }

    #[test]
    fn cut_or_damaged_files_give_errors_not_panics() {
        for form in [Form::Text, Form::Little, Form::Big] {
            let whole = square(form);
            for length in 0..whole.len() {
                let _ = open(&whole[..length]).and_then(Mesh::checked);
            }
            for at in 0..whole.len() {
                for value in [0, b'9', b'-', b'\n', 0xFF] {
                    let mut damaged = whole.clone();
                    damaged[at] = value;
                    let _ = open(&damaged).and_then(Mesh::checked);
                }
            }
        }
        let huge =
            "ply\nformat ascii 1.0\nelement vertex 99999999999\nproperty float x\nend_header\n1";
        assert!(open(huge.as_bytes()).is_err());
        // Items without numbers do not make it count forever.
        let empty = format!(
            "ply\nformat ascii 1.0\nelement odd {}\nend_header\n",
            usize::MAX
        );
        assert!(open(empty.as_bytes()).and_then(Mesh::checked).is_err());
        assert!(open(b"").is_err());
    }
}
