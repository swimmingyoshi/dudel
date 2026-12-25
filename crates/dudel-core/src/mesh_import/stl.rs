//! STL files, binary and text: loose triangles without colors or a layout.
//! They come from printing and engineering, where up is Z, so they are
//! turned upright here. The normals in the file are often wrong; new ones are
//! made from the faces.
use super::{
    surface::{push_flat, smooth, stand_up, weld},
    too_many,
};
use crate::mesh::{MAX_TRIANGLES, Mesh, Vertex};

fn push(out: &mut Mesh, corners: [[f32; 3]; 3]) {
    let vertex = |at| Vertex {
        at: stand_up(at),
        normal: [0.0; 3],
        uv: [0.0; 2],
    };
    push_flat(out, corners.map(vertex));
    out.material.push(0);
}

pub(crate) fn stl(bytes: &[u8]) -> Result<Mesh, String> {
    let count = bytes
        .get(80..84)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let needed = count.and_then(|count| count.checked_mul(50)?.checked_add(84));
    // Some binary files start with "solid" too; their length tells.
    let text = bytes.trim_ascii_start();
    let text = text
        .get(..5)
        .is_some_and(|w| w.eq_ignore_ascii_case(b"solid"));
    let mut out = Mesh::default();
    match (count, needed) {
        (Some(count), Some(needed)) if needed == bytes.len() || !text => {
            if count > MAX_TRIANGLES {
                return Err(too_many());
            }
            let triangles = bytes.get(84..needed).ok_or("it is cut short")?;
            for triangle in triangles.chunks_exact(50) {
                let float = |i: usize| {
                    let b = &triangle[12 + i * 4..][..4];
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
                };
                push(
                    &mut out,
                    [0, 3, 6].map(|i| [float(i), float(i + 1), float(i + 2)]),
                );
            }
        }
        _ if text => read_text(&String::from_utf8_lossy(bytes), &mut out)?,
        _ => return Err("not an STL model".into()),
    }
    smooth(&mut out, &[]);
    weld(&mut out);
    Ok(out)
}

fn read_text(text: &str, out: &mut Mesh) -> Result<(), String> {
    let mut words = text.split_whitespace();
    let (mut corners, mut count) = ([[0.0f32; 3]; 3], 0);
    while let Some(word) = words.next() {
        // A loop starts over; more than three corners fan out.
        if word.eq_ignore_ascii_case("loop") || word.eq_ignore_ascii_case("endloop") {
            count = 0;
        }
        if !word.eq_ignore_ascii_case("vertex") {
            continue;
        }
        let mut at = [0.0; 3];
        for value in &mut at {
            *value = words
                .next()
                .and_then(|w| w.parse().ok())
                .ok_or("a line could not be read")?;
        }
        if count == 3 {
            corners[1] = corners[2];
            count = 2;
        }
        corners[count] = at;
        count += 1;
        if count == 3 {
            if out.triangles.len() >= MAX_TRIANGLES {
                return Err(too_many());
            }
            push(out, corners);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box standing on its end, 1 × 1 × 2, as triangles.
    fn tower() -> Vec<[[f32; 3]; 3]> {
        let at = |i: usize| {
            [
                (i & 1) as f32,
                (i >> 1 & 1) as f32,
                (i >> 2 & 1) as f32 * 2.0,
            ]
        };
        [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ]
        .iter()
        .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
        .map(|t| t.map(at))
        .collect()
    }
    fn binary(header: &[u8]) -> Vec<u8> {
        let mut out = header.to_vec();
        out.resize(80, 0);
        out.extend((tower().len() as u32).to_le_bytes());
        for triangle in tower() {
            out.extend([0; 12]);
            for v in triangle.iter().flatten() {
                out.extend(v.to_le_bytes());
            }
            out.extend([0; 2]);
        }
        out
    }
    fn ascii() -> String {
        let mut out = String::from("solid the tower\n");
        for triangle in tower() {
            out += "  facet normal 0 0 0\n    outer loop\n";
            for [x, y, z] in triangle {
                out += &format!("      vertex {x:e} {y:e} {z:e}\n");
            }
            out += "    endloop\n  endfacet\n";
        }
        out + "endsolid the tower\n"
    }

    #[test]
    fn both_kinds_are_read_and_stand_up() {
        let mesh = stl(&binary(b"printed")).unwrap();
        assert_eq!(mesh.triangles.len(), 12);
        // Each side of a corner keeps its own edge.
        assert_eq!(mesh.vertices.len(), 24);
        let top = mesh.vertices.iter().map(|v| v.at[1]).fold(0.0, f32::max);
        assert_eq!(top, 2.0);
        for triangle in &mesh.triangles {
            let [a, ..] = triangle.map(|i| mesh.vertices[i as usize]);
            let out: f32 = (0..3)
                .map(|c| a.normal[c] * (a.at[c] - [0.5, 1.0, -0.5][c]))
                .sum();
            assert!(out > 0.4, "{a:?}");
        }
        assert_eq!(stl(&binary(b"solid but binary")).unwrap(), mesh);
        assert_eq!(stl(ascii().as_bytes()).unwrap(), mesh);
        assert_eq!(stl(ascii().replace('\n', "\r\n").as_bytes()).unwrap(), mesh);
        assert!(!mesh.has_uv && mesh.checked().is_ok());
    }

    #[test]
    fn cut_or_damaged_files_give_errors_not_panics() {
        for whole in [binary(b"x"), ascii().into_bytes()] {
            for length in 0..whole.len() {
                let _ = stl(&whole[..length]).and_then(Mesh::checked);
            }
            for at in 0..whole.len() {
                for value in [0, b'9', 0xFF] {
                    let mut damaged = whole.clone();
                    damaged[at] = value;
                    let _ = stl(&damaged).and_then(Mesh::checked);
                }
            }
        }
        let short = binary(b"x");
        assert!(stl(&short[..200]).unwrap_err().contains("cut short"));
        let mut huge = binary(b"x");
        huge[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(stl(&huge).is_err());
        assert!(stl(b"").is_err() && stl(b"hello").is_err());
    }
}
