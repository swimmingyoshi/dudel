//! OBJ files and their MTL materials.
use super::{
    MAX_MATERIALS, MAX_VERTICES,
    files::{Files, MAX_PICTURE, base},
    short,
    surface::{COLORS_HIDDEN, GIVEN, paint_corners, push_flat, smooth, split},
    too_many,
};
use crate::mesh::{MAX_TRIANGLES, Material, Mesh, Vertex};
use std::{borrow::Cow, collections::HashMap};

/// More groups than this are regions of a sculpt, not parts to paint.
const MAX_PARTS: usize = 100;
/// Material files in one model.
const MAX_LIBRARIES: usize = 64;
/// No layout point or normal at a corner.
const NONE: u32 = u32::MAX;

/// What follows a line's first word.
fn rest(line: &str) -> &str {
    line.trim()
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim())
}

/// A file's lines, those ending in `\` joined with the next.
fn lines(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    // Some editors put a mark before the first line.
    let mut raw = text.trim_start_matches('\u{feff}').lines();
    std::iter::from_fn(move || {
        let first = raw.next()?;
        let goes_on = |line: &str| line.trim_end().ends_with('\\');
        if !goes_on(first) || first.trim_start().starts_with('#') {
            return Some(Cow::Borrowed(first));
        }
        let mut whole = String::new();
        let mut line = first;
        loop {
            whole.push_str(line.trim_end().trim_end_matches('\\'));
            whole.push(' ');
            if !goes_on(line) {
                break;
            }
            match raw.next() {
                Some(next) => line = next,
                None => break,
            }
        }
        Some(Cow::Owned(whole))
    })
}

/// The numbers a line starts with after its first word, up to `N`.
fn numbers<const N: usize>(line: &str) -> ([f32; N], usize) {
    let (mut out, mut count) = ([0.0; N], 0);
    for (out, word) in out.iter_mut().zip(line.split_whitespace().skip(1)) {
        match word.parse() {
            Ok(number) => *out = number,
            Err(_) => break,
        }
        count += 1;
    }
    (out, count)
}

/// The file a `map_Kd` line names, after options such as `-s 1 1 1`.
fn map_name(value: &str) -> &str {
    let mut left = value.trim();
    let word = |text: &str| -> usize { text.find(char::is_whitespace).unwrap_or(text.len()) };
    while left.starts_with('-') {
        let end = word(left);
        // How many words follow, and whether they are all numbers.
        let (most, numeric) = match left[..end].to_ascii_lowercase().as_str() {
            "-o" | "-s" | "-t" => (3, true),
            "-mm" => (2, true),
            "-bm" | "-boost" | "-texres" => (1, true),
            "-blendu" | "-blendv" | "-cc" | "-clamp" | "-imfchan" | "-type" | "-colorspace" => {
                (1, false)
            }
            _ => break,
        };
        left = left[end..].trim_start();
        for _ in 0..most {
            let end = word(left);
            // The last word is the name, even when it looks like a number.
            if end == left.len() || (numeric && left[..end].parse::<f32>().is_err()) {
                break;
            }
            left = left[end..].trim_start();
        }
    }
    left.trim_matches('"')
}

/// The materials by name, as faces ask for them.
#[derive(Default)]
struct Names {
    index: HashMap<String, u16>,
    /// Those a material file has described.
    described: Vec<bool>,
    /// How much of a material is there: 1 is solid.
    solid: HashMap<u16, f32>,
}

impl Names {
    /// The material called `name`, made if it is new.
    fn get(&mut self, out: &mut Mesh, name: &str) -> Option<u16> {
        let name = short(if name.is_empty() { "Surface" } else { name });
        if let Some(index) = self.index.get(&name) {
            return Some(*index);
        }
        if out.materials.len() >= MAX_MATERIALS {
            return None;
        }
        let index = out.materials.len() as u16;
        out.materials.push(Material::plain(&name));
        self.described.push(false);
        self.index.insert(name, index);
        Some(index)
    }
    fn read(&mut self, text: &str, files: &mut Files, out: &mut Mesh) {
        let mut current: Option<u16> = None;
        // Fades that count only when nothing says more.
        let (mut see_through, mut masked) = (HashMap::new(), Vec::new());
        for line in lines(text) {
            let line = &*line;
            let value = rest(line);
            let key = line.split_whitespace().next().unwrap_or("");
            if key == "newmtl" {
                // The first of one name counts.
                current = self
                    .get(out, value)
                    .filter(|at| !std::mem::replace(&mut self.described[usize::from(*at)], true));
                continue;
            }
            let Some(at) = current else {
                continue;
            };
            let material = &mut out.materials[usize::from(at)];
            match key.to_ascii_lowercase().as_str() {
                "kd" if material.texture.is_none() => {
                    let color = match numbers::<3>(line) {
                        (color, 3) => color,
                        // One number is a gray.
                        ([gray, ..], 1) => [gray; 3],
                        _ => continue,
                    };
                    material.color = color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                "map_kd" => {
                    if let Some(texture) = files.picture(map_name(value), false) {
                        material.texture = Some(texture);
                        material.color = [255; 3];
                    }
                }
                "d" => {
                    if let Some(d) = value.split_whitespace().last().and_then(|d| d.parse().ok()) {
                        self.solid.insert(at, d);
                    }
                }
                "tr" => {
                    // Some programs write 1 here for solid.
                    if let Some(tr) = value.parse::<f32>().ok().filter(|tr| *tr < 1.0) {
                        see_through.insert(at, 1.0 - tr);
                    }
                }
                "map_d" => masked.push(at),
                _ => {}
            }
        }
        for (at, solid) in see_through {
            self.solid.entry(at).or_insert(solid);
        }
        // What a picture cuts out is not see-through as a whole.
        for at in masked {
            self.solid.remove(&at);
        }
    }
}

/// `point/layout/normal`.
type Corner = [u32; 3];

/// Indices count from 1, or backward from the latest.
fn corner(word: &str, counts: [usize; 3]) -> Option<Corner> {
    let mut parts = word.split('/');
    let mut index = |count: usize| -> Option<u32> {
        let i = parts.next()?.parse::<i64>().ok()?;
        let at = if i < 0 {
            i64::try_from(count).ok()?.checked_add(i)?
        } else {
            i - 1
        };
        usize::try_from(at)
            .ok()
            .filter(|at| *at < count)
            .and_then(|at| u32::try_from(at).ok())
    };
    Some([
        index(counts[0])?,
        index(counts[1]).unwrap_or(NONE),
        index(counts[2]).unwrap_or(NONE),
    ])
}

/// The names after `o` or `g`, and which one each triangle has.
#[derive(Default)]
struct Groups {
    names: Vec<String>,
    index: HashMap<String, u32>,
    now: u32,
    of: Vec<u32>,
}

impl Groups {
    fn start(&mut self, name: &str) {
        let name = short(if name.is_empty() { "Surface" } else { name });
        if let Some(index) = self.index.get(&name) {
            self.now = *index;
        } else if self.names.len() < MAX_MATERIALS {
            self.now = self.names.len() as u32;
            self.names.push(name.clone());
            self.index.insert(name, self.now);
        }
    }
    /// Make them the model's materials, when there are a few.
    fn into_parts(self, out: &mut Mesh) -> bool {
        let mut place = vec![None; self.names.len()];
        let mut used = Vec::new();
        for &group in &self.of {
            let Some(place) = place.get_mut(group as usize) else {
                return false;
            };
            if place.is_none() {
                *place = Some(used.len() as u16);
                used.push(group);
                if used.len() > MAX_PARTS {
                    return false;
                }
            }
        }
        if used.len() < 2 {
            return false;
        }
        out.materials = used
            .iter()
            .map(|&g| Material::plain(&self.names[g as usize]))
            .collect();
        out.material = self.of.iter().filter_map(|&g| place[g as usize]).collect();
        true
    }
}

/// ZBrush keeps its colors in comments: mask, red, green and blue as two
/// digits each, point after point.
fn zbrush_colors(digits: &str, out: &mut Vec<[f32; 3]>) {
    for point in digits.trim().as_bytes().chunks_exact(8) {
        let point = std::str::from_utf8(point).ok();
        let Some(color) = point.and_then(|p| u32::from_str_radix(p, 16).ok()) else {
            return;
        };
        if out.len() < MAX_VERTICES {
            out.push([16, 8, 0].map(|shift| (color >> shift & 255) as f32 / 255.0));
        }
    }
}

pub(crate) fn obj(bytes: &[u8], files: &mut Files) -> Result<Mesh, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Mesh::default();
    let (mut points, mut normals, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
    // Colors after the points, and those in ZBrush's comments.
    let (mut colors, mut zbrush): (Vec<[f32; 3]>, Vec<[f32; 3]>) = (Vec::new(), Vec::new());
    let mut known: HashMap<Corner, u32> = HashMap::new();
    let mut names = Names::default();
    let mut material: Option<u16> = None;
    let mut asked = false;
    let mut libraries: Vec<String> = Vec::new();
    let (mut objects, mut groups) = (Groups::default(), Groups::default());
    objects.start("");
    groups.start("");
    // For `smooth`: each vertex's group.
    let (mut smoothing, mut smoothed) = (0u32, Vec::<u32>::new());
    let mut corners: Vec<Corner> = Vec::new();
    let (mut outline, mut cut) = (Vec::new(), Vec::new());
    // Each triangle's points.
    let mut faces: Vec<[u32; 3]> = Vec::new();
    for line in lines(&text) {
        let line = &*line;
        let mut words = line.split_whitespace();
        match words.next().unwrap_or("") {
            "v" => {
                let (v, count) = numbers::<7>(line);
                if count < 3 {
                    return Err("a line could not be read".into());
                }
                if points.len() >= MAX_VERTICES {
                    return Err(too_many());
                }
                if count >= 6 {
                    colors.resize(points.len(), [0.8; 3]);
                    colors.push([v[3], v[4], v[5]]);
                }
                points.push([v[0], v[1], v[2]]);
            }
            "vn" | "vt" if normals.len().max(uvs.len()) >= MAX_VERTICES => return Err(too_many()),
            "vn" => normals.push(numbers::<3>(line).0),
            "vt" => {
                let ([u, v], _) = numbers::<2>(line);
                uvs.push([u, 1.0 - v]);
            }
            "mtllib" => {
                let mut open = |name: &str, last: bool| {
                    if libraries.iter().any(|l| l == name) || libraries.len() >= MAX_LIBRARIES {
                        return true;
                    }
                    match files.find(name.trim_matches('"'), MAX_PICTURE) {
                        Some(bytes) => {
                            libraries.push(name.into());
                            names.read(&String::from_utf8_lossy(&bytes), files, &mut out);
                            true
                        }
                        None if last && !name.is_empty() => {
                            files.note(format!(
                                "Its material file {} is not with the model",
                                short(base(name))
                            ));
                            false
                        }
                        None => false,
                    }
                };
                // One name with spaces, or several.
                let value = rest(line);
                let several = value.contains(char::is_whitespace);
                if !open(value, !several) && several {
                    for name in value.split_whitespace().take(MAX_LIBRARIES) {
                        open(name, true);
                    }
                }
            }
            "usemtl" => {
                asked = true;
                material = Some(names.get(&mut out, rest(line)).unwrap_or(0));
            }
            "o" => objects.start(rest(line)),
            "g" => groups.start(rest(line)),
            "s" => smoothing = rest(line).parse::<u32>().unwrap_or(0).min(GIVEN - 1),
            "#MRGB" => zbrush_colors(rest(line), &mut zbrush),
            "f" => {
                corners.clear();
                for word in words {
                    corners.push(
                        corner(word, [points.len(), uvs.len(), normals.len()])
                            .ok_or("a face refers to a missing point")?,
                    );
                }
                if corners.len() < 3 {
                    continue;
                }
                if out.triangles.len() + corners.len() - 2 > MAX_TRIANGLES {
                    return Err(too_many());
                }
                let current = match material {
                    Some(material) => material,
                    None => names.get(&mut out, "").unwrap_or(0),
                };
                material = Some(current);
                let make = |&[point, uv, normal]: &Corner| Vertex {
                    at: points[point as usize],
                    normal: normals.get(normal as usize).copied().unwrap_or([0.0; 3]),
                    uv: uvs.get(uv as usize).copied().unwrap_or([0.0; 2]),
                };
                out.has_uv |= corners.iter().any(|c| c[1] != NONE);
                outline.clear();
                outline.extend(corners.iter().map(|c| points[c[0] as usize]));
                split(&outline, &mut cut);
                for triangle in &cut {
                    let face = triangle.map(|i| corners[i]);
                    if face.iter().all(|c| c[2] != NONE) {
                        let triangle = face.map(|corner| {
                            *known.entry(corner).or_insert_with(|| {
                                out.vertices.push(make(&corner));
                                smoothed.push(GIVEN);
                                out.vertices.len() as u32 - 1
                            })
                        });
                        out.triangles.push(triangle);
                    } else {
                        push_flat(&mut out, [0, 1, 2].map(|k| make(&face[k])));
                        smoothed.extend([smoothing; 3]);
                    }
                    out.material.push(current);
                    faces.push(face.map(|c| c[0]));
                    objects.of.push(objects.now);
                    groups.of.push(groups.now);
                }
            }
            _ => {}
        }
    }
    drop(known);
    // Without any groups for smoothing, all faces are together.
    if !smoothed.iter().any(|g| !matches!(*g, 0 | GIVEN)) {
        for group in &mut smoothed {
            if *group == 0 {
                *group = 1;
            }
        }
    }
    smooth(&mut out, &smoothed);
    if !asked {
        // Named pieces are the parts when nothing says what they are made of.
        let _ = objects.into_parts(&mut out) || groups.into_parts(&mut out);
    } else if !libraries.is_empty()
        && out
            .material
            .iter()
            .any(|m| !names.described[usize::from(*m)])
    {
        files.note("Some of its materials are not in its material file".into());
    }
    // Glass and the like would hide what is behind it. As with pictures,
    // what is less than half there is not drawn.
    if asked {
        let faint = |m: u16| names.solid.get(&m).is_some_and(|d| *d < 0.5);
        let shown = out.material.iter().filter(|m| !faint(**m)).count();
        if shown > 0 && shown < out.material.len() {
            let mut keep = out.material.iter().map(|m| !faint(*m));
            out.triangles.retain(|_| keep.next().unwrap_or(true));
            let mut keep = out.material.iter().map(|m| !faint(*m));
            faces.retain(|_| keep.next().unwrap_or(true));
            out.material.retain(|m| !faint(*m));
            files.note("Its see-through parts, such as glass, are left out".into());
        }
    }
    if colors.is_empty() && zbrush.len() == points.len() {
        colors = zbrush;
    }
    if !colors.is_empty() {
        colors.resize(points.len(), [0.8; 3]);
        // From 0 to 1, but some programs count to 255.
        let full = if colors.iter().flatten().any(|v| *v > 1.0) {
            1.0
        } else {
            255.0
        };
        let color = |i: u32| colors[i as usize].map(|v| (v * full).round() as u8);
        let mixed = faces
            .iter()
            .flatten()
            .any(|i| color(*i) != color(faces[0][0]));
        if mixed && out.has_uv && out.materials.iter().all(|m| m.texture.is_none()) {
            files.note(COLORS_HIDDEN.into());
        } else if mixed && !out.has_uv {
            let faces: Vec<_> = faces.iter().map(|t| t.map(color)).collect();
            paint_corners(&mut out, &faces);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn read(text: &str, folder: Option<&Path>) -> Result<(Mesh, Vec<String>), String> {
        let mut files = Files::new(folder);
        obj(text.as_bytes(), &mut files).map(|mesh| (mesh, files.notes))
    }
    fn names(mesh: &Mesh) -> Vec<&str> {
        mesh.materials.iter().map(|m| m.name.as_str()).collect()
    }
    fn png(color: [u8; 4]) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba(color))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }
    const SQUARE: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";

    #[test]
    fn an_obj_is_read_with_polygons_backward_indices_and_its_material() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("paint.mtl"), "newmtl Blue\nKd 0 0 1\n").unwrap();
        let text = "mtllib paint.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl Blue\nf 1/1 2/2 3/3 -1/-1\n";
        // Windows line ends are the same.
        for text in [text.to_owned(), text.replace('\n', "\r\n")] {
            let (mesh, notes) = read(&text, Some(dir.path())).unwrap();
            assert_eq!(mesh.triangles.len(), 2);
            assert_eq!(mesh.materials[mesh.material[0] as usize].color, [0, 0, 255]);
            // OBJ's layout starts at the bottom.
            assert_eq!(mesh.vertices[0].uv, [0.0, 1.0]);
            assert!(mesh.vertices.iter().all(|v| v.normal[2] > 0.99));
            assert!(notes.is_empty(), "{notes:?}");
        }
        let normals = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 1 0\nf 1//1 2//1 3//1\nf 1//1 3//1 2//1\n";
        let (mesh, _) = read(normals, None).unwrap();
        assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (3, 2));
        assert_eq!(mesh.vertices[0].normal, [0.0, 1.0, 0.0]);
        for bad in ["f 1 2 3", "v 0 0", "v 0 0 0\nf 1 2 9", "v a b c"] {
            assert!(read(bad, None).is_err(), "{bad}");
        }
        let extreme = format!("v 0 0 0\nf {} {} 0", i64::MIN, i64::MAX);
        assert!(read(&extreme, None).is_err());
        assert!(read("# nothing", None).unwrap().0.triangles.is_empty());
    }

    #[test]
    fn material_files_are_read_whatever_their_order_and_paths() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("my maps")).unwrap();
        std::fs::write(
            dir.path().join("my maps/red skin.png"),
            png([255, 0, 0, 255]),
        )
        .unwrap();
        std::fs::write(dir.path().join("cloth.png"), png([0, 255, 0, 255])).unwrap();
        std::fs::write(
            dir.path().join("my paint.mtl"),
            "# made by hand\r\nnewmtl Skin Tone\r\n\tKd 0.8 0.8 0.8\r\n\
             \tmap_Kd -s 1 1 1 -o 0.5 0 -bm 0.2 my maps\\red skin.png\r\n\
             newmtl Cloth\r\nmap_Kd C:\\Users\\someone\\Desktop\\cloth.png\r\nKd 0 0 0\r\n\
             newmtl Gray\r\nKd 0.5\r\nnewmtl Gray\r\nKd 1 0 0\r\n\
             newmtl Lost\r\nKd 0 1 0\r\nmap_Kd gone.png\r\n",
        )
        .unwrap();
        // The material is asked for before the file that describes it.
        let text = format!(
            "{SQUARE}usemtl Skin Tone\nf 1 2 3\nmtllib my paint.mtl\nusemtl Cloth\nf 1 3 4\n\
             usemtl Gray\nf 1 2 4\nusemtl Lost\nf 2 3 4\n"
        );
        let (mesh, notes) = read(&text, Some(dir.path())).unwrap();
        assert_eq!(names(&mesh), ["Skin Tone", "Cloth", "Gray", "Lost"]);
        let texel = |m: usize| mesh.materials[m].texture.as_ref().unwrap().texel(0, 0);
        assert_eq!(texel(0), [255, 0, 0, 255]);
        assert_eq!(texel(1), [0, 255, 0, 255]);
        assert_eq!(mesh.materials[1].color, [255; 3]);
        assert_eq!(mesh.materials[2].color, [128; 3]);
        assert_eq!(mesh.materials[3].color, [0, 255, 0]);
        assert_eq!(notes, ["The texture gone.png is not with the model"]);
        assert_eq!(map_name("-clamp on -mm 0 1 a b.png"), "a b.png");
        assert_eq!(map_name("-s 2 2 7"), "7");
        assert_eq!(map_name("\"a b.png\""), "a b.png");
        assert_eq!(map_name("-odd.png"), "-odd.png");
        assert_eq!(map_name("-s"), "");
    }

    #[test]
    fn a_missing_material_file_leaves_a_plain_model_and_a_note() {
        let dir = tempfile::tempdir().unwrap();
        let text = format!("mtllib gone.mtl\n{SQUARE}usemtl Skin\nf 1 2 3 4\n");
        let (mesh, notes) = read(&text, Some(dir.path())).unwrap();
        assert_eq!(names(&mesh), ["Skin"]);
        assert_eq!(notes, ["Its material file gone.mtl is not with the model"]);
        std::fs::write(dir.path().join("a.mtl"), "newmtl A\nKd 1 0 0\n").unwrap();
        std::fs::write(dir.path().join("b.mtl"), "newmtl B\nKd 0 1 0\n").unwrap();
        let text = format!("mtllib a.mtl b.mtl\n{SQUARE}usemtl B\nf 1 2 3\nusemtl C\nf 1 3 4\n");
        let (mesh, notes) = read(&text, Some(dir.path())).unwrap();
        assert_eq!(mesh.materials[mesh.material[0] as usize].color, [0, 255, 0]);
        assert_eq!(
            notes,
            ["Some of its materials are not in its material file"]
        );
    }

    #[test]
    fn named_pieces_are_parts_when_there_are_no_materials() {
        let faces = "o Head\nf 1 2 3\no Body\nf 1 3 4\no Head\nf 2 3 4\n";
        let (mesh, _) = read(&format!("{SQUARE}{faces}"), None).unwrap();
        assert_eq!(names(&mesh), ["Head", "Body"]);
        assert_eq!(mesh.material, [0, 1, 0]);
        let (mesh, _) = read(&format!("{SQUARE}{}", faces.replace("o ", "g ")), None).unwrap();
        assert_eq!(names(&mesh), ["Head", "Body"]);
        // Materials say it better, and one name is no division.
        let (mesh, _) = read(&format!("{SQUARE}usemtl Clay\n{faces}"), None).unwrap();
        assert_eq!(names(&mesh), ["Clay"]);
        let (mesh, _) = read(&format!("{SQUARE}o Only\nf 1 2 3\n"), None).unwrap();
        assert_eq!(names(&mesh), ["Surface"]);
        // A sculpt's many regions are not parts.
        let many: String = (0..300).map(|i| format!("g Group{i}\nf 1 2 3\n")).collect();
        let (mesh, _) = read(&format!("{SQUARE}{many}"), None).unwrap();
        assert_eq!(names(&mesh), ["Surface"]);
    }

    #[test]
    fn point_colors_are_shown() {
        let ones = "v 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 0 1 0 0 0 1\nf 1 2 3\n";
        let bytes = "v 0 0 0 255 0 0\nv 1 0 0 0 255 0\nv 0 1 0 0 0 255\nf 1 2 3\n";
        let zbrush = "v 0 0 0\nv 1 0 0\nv 0 1 0\n#MRGB ffff0000ff00ff00ff0000ff\nf 1 2 3\n";
        for text in [ones, bytes, zbrush] {
            let (mesh, _) = read(text, None).unwrap();
            assert!(!mesh.has_uv);
            let texture = mesh.materials[0].texture.as_ref().unwrap();
            let seen = mesh.triangles[0]
                .map(|i| texture.sample(mesh.vertices[i as usize].uv, 0, false))
                .map(|c| [c[0].round(), c[1].round(), c[2].round()]);
            assert_eq!(
                seen,
                [[255.0, 0.0, 0.0], [0.0, 255.0, 0.0], [0.0, 0.0, 255.0]],
                "{text}"
            );
        }
        // One color for all, or a fourth coordinate, is nothing to show.
        for text in [
            "v 0 0 0 1 1 1\nv 1 0 0 1 1 1\nv 0 1 0 1 1 1\nf 1 2 3\n",
            "v 0 0 0 1\nv 1 0 0 1\nv 0 1 0 1\nf 1 2 3\n",
        ] {
            let (mesh, _) = read(text, None).unwrap();
            assert!(mesh.materials[0].texture.is_none());
        }
        let (mesh, notes) = read(
            &format!("vt 0 0\n{}", ones.replace("f 1 2 3", "f 1/1 2/1 3/1")),
            None,
        )
        .unwrap();
        assert!(mesh.has_uv && notes[0].contains("point colors"));
    }

    #[test]
    fn glass_is_left_out_and_solid_parts_stay() {
        let dir = tempfile::tempdir().unwrap();
        let of = |mtl: &str| {
            std::fs::write(dir.path().join("m.mtl"), mtl).unwrap();
            let text = format!("mtllib m.mtl\n{SQUARE}usemtl A\nf 1 2 3\nusemtl B\nf 1 3 4\n");
            let (mesh, notes) = read(&text, Some(dir.path())).unwrap();
            (mesh.material.clone(), notes.len())
        };
        assert_eq!(of("newmtl A\nd 0.2\nnewmtl B\nd 1\n"), (vec![1], 1));
        assert_eq!(of("newmtl A\nd 1\nnewmtl B\nTr 0.8\n"), (vec![0], 1));
        // `d` goes before `Tr`; all of it faint, or cut by a picture, stays.
        for solid in [
            "newmtl A\nd 1\nTr 0.9\nnewmtl B\nTr 1\n",
            "newmtl A\nd 0\nnewmtl B\nd 0\n",
            "newmtl A\nd 0\nmap_d hair.png\nnewmtl B\n",
        ] {
            assert_eq!(of(solid), (vec![0, 1], 0), "{solid}");
        }
    }

    #[test]
    fn faces_without_normals_smooth_within_their_groups() {
        // Two squares meeting at a low angle.
        let fold = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 2 0 0.3\nv 2 1 0.3\n";
        let shared = |text: String| {
            let (mesh, _) = read(&text, None).unwrap();
            let at_edge: Vec<_> = mesh
                .vertices
                .iter()
                .filter(|v| v.at == [1.0, 0.0, 0.0])
                .map(|v| v.normal[0])
                .collect();
            at_edge.iter().all(|x| (x - at_edge[0]).abs() < 1e-4)
        };
        assert!(shared(format!("{fold}f 1 2 3 4\nf 2 5 6 3\n")));
        assert!(shared(format!("{fold}s off\nf 1 2 3 4\nf 2 5 6 3\n")));
        assert!(shared(format!("{fold}s 1\nf 1 2 3 4\nf 2 5 6 3\n")));
        assert!(!shared(format!("{fold}s 1\nf 1 2 3 4\ns 2\nf 2 5 6 3\n")));
        assert!(!shared(format!("{fold}s 1\nf 1 2 3 4\ns off\nf 2 5 6 3\n")));
        // Also when other faces have theirs.
        let some = format!("{fold}vn 0 0 1\nf 1//1 4//1 3//1\nf 1 2 3 4\nf 2 5 6 3\n");
        let (mesh, _) = read(&some, None).unwrap();
        assert!(
            mesh.vertices[3..]
                .iter()
                .any(|v| v.normal[0] < -0.05 && v.at[0] == 1.0)
        );
    }

    #[test]
    fn lines_go_on_and_odd_ones_are_forgiven() {
        let text = "\u{feff}# a path C:\\\nv 0 0 0\nv 1 0 0\nv 1 \\\n 1 0\nv 0 1 0\n\
                    vt 0.5\nvt 1.#QNAN 0\nf 1/1 2/2 \\\r\n  3/1 \\\n 4/1\nl 1 2\n";
        let (mesh, _) = read(text, None).unwrap();
        assert_eq!(mesh.triangles.len(), 2);
        assert!(mesh.checked().is_ok());
        // An inward quad is cut along its other diagonal.
        let arrow = "v 0 0 0\nv 2 2 0\nv 0 1 0\nv -2 2 0\nf 2 3 4 1\n";
        let (mesh, _) = read(arrow, None).unwrap();
        assert!(mesh.vertices.iter().all(|v| v.normal[2] > 0.99));
    }

    #[test]
    fn cut_or_damaged_files_give_errors_not_panics() {
        let whole = format!(
            "mtllib a b\n{SQUARE}v 1 1 1 1 0 1\nvt 0 0\nvn 0 0 1\no A\ns 1\nusemtl M\n\
             f 1/1/1 2/1/1 3/1/1 4/1/1\nf 1 2 -1\n#MRGB ff00ff00\nf 1 2 \\\n 3"
        );
        let whole = whole.as_bytes();
        let open = |bytes: &[u8]| {
            let _ = obj(bytes, &mut Files::new(None)).and_then(Mesh::checked);
        };
        for length in 0..whole.len() {
            open(&whole[..length]);
        }
        for at in 0..whole.len() {
            for value in [0, b'9', b'-', b'\\', b'\n', 0xFF] {
                let mut damaged = whole.to_vec();
                damaged[at] = value;
                open(&damaged);
            }
        }
    }

    /// Run by hand: `cargo test --release -p dudel-core cost_of_large -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cost_of_large_files() {
        use std::fmt::Write;
        let ball = crate::mesh::sphere(900);
        for normals in [false, true] {
            let mut text = String::new();
            for v in &ball.vertices {
                let ([x, y, z], [u, w]) = (v.at, v.uv);
                writeln!(text, "v {x:.6} {y:.6} {z:.6}\nvt {u:.6} {w:.6}").unwrap();
                if normals {
                    writeln!(text, "vn {x:.4} {y:.4} {z:.4}").unwrap();
                }
            }
            for t in &ball.triangles {
                let [a, b, c] = t.map(|i| i + 1);
                if normals {
                    writeln!(text, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}").unwrap();
                } else {
                    writeln!(text, "f {a}/{a} {b}/{b} {c}/{c}").unwrap();
                }
            }
            let started = std::time::Instant::now();
            let (mesh, _) = read(&text, None).unwrap();
            eprintln!(
                "{} MB, {} triangles, normals {normals}: {:?}",
                text.len() >> 20,
                mesh.triangles.len(),
                started.elapsed()
            );
        }
    }
}
