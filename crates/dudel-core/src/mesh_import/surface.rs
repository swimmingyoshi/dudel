//! What the readers share for making surfaces: polygons cut into triangles,
//! normals where a file has none, and colors kept in the points.
use crate::mesh::{Material, Mesh, Texture, Vertex, add, cross, dot, sub, unit};
use std::sync::Arc;

/// Colors in the points would need a layout of their own to show.
pub(super) const COLORS_HIDDEN: &str = "Its point colors are not shown, as it has a texture layout";
/// `smooth`'s group for corners that have a normal from the file.
pub(super) const GIVEN: u32 = u32::MAX;
/// `smooth`'s group for corners that stay flat.
pub(super) const FLAT: u32 = 0;

/// A triangle with corners of its own, facing straight out.
pub(super) fn push_flat(out: &mut Mesh, corners: [Vertex; 3]) {
    let [a, b, c] = corners.map(|v| v.at);
    let normal = unit(cross(sub(b, a), sub(c, a)));
    let base = out.vertices.len() as u32;
    out.vertices
        .extend(corners.map(|corner| Vertex { normal, ..corner }));
    out.triangles.push([base, base + 1, base + 2]);
}

/// Z-up, as printers and most sculpting tools have it, turned to Y-up.
/// The artist can turn a model that was Y-up back (`Mesh::turn_up`).
pub(super) fn stand_up(p: [f32; 3]) -> [f32; 3] {
    [p[0], p[2], -p[1]]
}

/// The triangles of a polygon as places in `points`, with its winding.
/// Convex ones fan out from the first corner.
pub(super) fn split(points: &[[f32; 3]], out: &mut Vec<[usize; 3]>) {
    out.clear();
    let n = points.len();
    if n < 3 {
        return;
    }
    let fan = |out: &mut Vec<[usize; 3]>, ring: &[usize]| {
        out.extend(ring.windows(2).skip(1).map(|w| [ring[0], w[0], w[1]]));
    };
    let mut ring: Vec<usize> = (0..n).collect();
    let from = |i: usize| sub(points[i], points[0]);
    let normal = (1..n - 1)
        .map(|i| cross(from(i), from(i + 1)))
        .fold([0.0; 3], add);
    let most = normal.map(f32::abs);
    let axis = (0..3).fold(0, |a, b| if most[b] > most[a] { b } else { a });
    if n == 3 || most[axis] <= 0.0 || !most[axis].is_finite() {
        return fan(out, &ring);
    }
    // Seen along the largest direction, turning left.
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let side = normal[axis].signum();
    let flat: Vec<[f32; 2]> = (0..n).map(from).map(|p| [p[u] * side, p[v]]).collect();
    let turn = |a: usize, b: usize, c: usize| {
        let [a, b, c] = [flat[a], flat[b], flat[c]];
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let little = most[axis] * 1e-6;
    let bent = (0..n).any(|i| turn(i, (i + 1) % n, (i + 2) % n) < -little);
    if !bent {
        return fan(out, &ring);
    }
    // Cut off corners no other point lies in. The tries are limited, so a
    // file cannot make this take forever.
    let mut tries = n.saturating_mul(4000);
    let mut at = 0;
    'cut: while ring.len() > 3 {
        let count = ring.len();
        for step in 0..count {
            let i = (at + step) % count;
            let [a, b, c] = [
                ring[(i + count - 1) % count],
                ring[i],
                ring[(i + 1) % count],
            ];
            let area = turn(a, b, c);
            if area < -little {
                continue;
            }
            // A corner on a straight line adds nothing.
            let free = area <= little || {
                tries = tries.saturating_sub(count);
                ring.iter().all(|&p| {
                    [a, b, c].iter().any(|&q| flat[p] == flat[q])
                        || turn(a, b, p) < 0.0
                        || turn(b, c, p) < 0.0
                        || turn(c, a, p) < 0.0
                })
            };
            if free {
                if area > little {
                    out.push([a, b, c]);
                }
                ring.remove(i);
                at = i % ring.len();
                continue 'cut;
            }
            if tries == 0 {
                break 'cut;
            }
        }
        break;
    }
    fan(out, &ring);
}

/// Corners without normals get smooth ones from their neighbors in the same
/// group, except where they meet at a sharp angle. `groups` has one for each
/// vertex; empty means all are together.
pub(super) fn smooth(mesh: &mut Mesh, groups: &[u32]) {
    let group = |i: u32| groups.get(i as usize).copied().unwrap_or(1);
    // Adding zero makes -0 the same place as 0.
    let place = |i: u32| mesh.vertices[i as usize].at.map(|v| (v + 0.0).to_bits());
    let mut order: Vec<u32> = (0..mesh.vertices.len() as u32)
        .filter(|&i| !matches!(group(i), GIVEN | FLAT))
        .collect();
    order.sort_unstable_by_key(|&i| (place(i), group(i), i));
    let mut normals = Vec::with_capacity(order.len());
    for shared in order.chunk_by(|&a, &b| place(a) == place(b) && group(a) == group(b)) {
        let flat = |i: u32| mesh.vertices[i as usize].normal;
        for &i in shared {
            let own = flat(i);
            // A point with a great many faces keeps its flat ones.
            normals.push(if shared.len() > 64 {
                own
            } else {
                unit(
                    shared
                        .iter()
                        .map(|&j| flat(j))
                        .filter(|n| dot(*n, own) > 0.5)
                        .fold([0.0; 3], add),
                )
            });
        }
    }
    for (i, normal) in order.into_iter().zip(normals) {
        mesh.vertices[i as usize].normal = normal;
    }
}

/// Make vertices that are the same in everything one.
pub(super) fn weld(mesh: &mut Mesh) {
    let key = |i: u32| {
        let v = &mesh.vertices[i as usize];
        (
            v.at.map(f32::to_bits),
            v.normal.map(f32::to_bits),
            v.uv.map(f32::to_bits),
        )
    };
    let mut order: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    order.sort_unstable_by_key(|&i| (key(i), i));
    let mut to = vec![0u32; order.len()];
    for same in order.chunk_by(|&a, &b| key(a) == key(b)) {
        for &i in same {
            to[i as usize] = same[0];
        }
    }
    // The first of each stays, in the file's order.
    let mut kept = Vec::new();
    for i in 0..to.len() {
        if to[i] == i as u32 {
            to[i] = kept.len() as u32;
            kept.push(mesh.vertices[i]);
        } else {
            to[i] = to[to[i] as usize];
        }
    }
    mesh.vertices = kept;
    for i in mesh.triangles.iter_mut().flatten() {
        *i = to[*i as usize];
    }
}

/// Show colors given for each triangle's corners on a model without a
/// texture layout: a picture holds a 2 × 2 square for every triangle, which
/// blends between its corners as the colors would.
pub(super) fn paint_corners(mesh: &mut Mesh, colors: &[[[u8; 3]; 3]]) {
    let first = colors.first().map(|c| c[0]);
    if mesh.has_uv
        || colors.len() != mesh.triangles.len()
        || colors.iter().flatten().all(|c| Some(*c) == first)
    {
        return;
    }
    // Triangles of the same colors in a row share a square.
    let mut squares: Vec<[[u8; 3]; 3]> = colors.to_vec();
    squares.dedup();
    let mut side = 1usize;
    while side * side < squares.len() {
        side *= 2;
    }
    let width = side * 2;
    // Neighbors in the file lie together, so the halved copies mix alike
    // colors.
    let corner = |index: usize| {
        let mut at = [0, 0];
        for bit in 0..usize::BITS as usize / 2 {
            at[0] |= (index >> (bit * 2) & 1) << bit;
            at[1] |= (index >> (bit * 2 + 1) & 1) << bit;
        }
        [at[0] * 2, at[1] * 2]
    };
    let mut rgba = vec![205u8; width * width * 4];
    for alpha in rgba.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    for (index, [a, b, c]) in squares.iter().enumerate() {
        let [x, y] = corner(index);
        let last = [0, 1, 2]
            .map(|i| (i32::from(b[i]) + i32::from(c[i]) - i32::from(a[i])).clamp(0, 255) as u8);
        for (x, y, color) in [
            (x, y, a),
            (x + 1, y, b),
            (x, y + 1, c),
            (x + 1, y + 1, &last),
        ] {
            rgba[(y * width + x) * 4..][..3].copy_from_slice(color);
        }
    }
    let Some(texture) = Texture::new([width; 2], rgba).map(Arc::new) else {
        return;
    };
    let mut vertices = Vec::with_capacity(mesh.triangles.len() * 3);
    let mut square = 0;
    for (index, triangle) in mesh.triangles.iter_mut().enumerate() {
        if index > 0 && colors[index] != colors[index - 1] {
            square += 1;
        }
        let [x, y] = corner(square);
        for (i, [right, down]) in triangle.iter_mut().zip([[0, 0], [1, 0], [0, 1]]) {
            let uv = [x + right, y + down].map(|v| (v as f32 + 0.5) / width as f32);
            vertices.push(Vertex {
                uv,
                ..mesh.vertices[*i as usize]
            });
            *i = vertices.len() as u32 - 1;
        }
    }
    mesh.vertices = vertices;
    if mesh.materials.is_empty() {
        mesh.materials.push(Material::plain("Surface"));
    }
    for material in &mut mesh.materials {
        material.color = [255; 3];
        material.texture = Some(texture.clone());
    }
    weld(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(points: &[[f32; 3]], triangles: &[[usize; 3]]) -> (f32, f32) {
        triangles.iter().fold((0.0, 0.0), |(sum, whole), t| {
            let [a, b, c] = t.map(|i| points[i]);
            let z = cross(sub(b, a), sub(c, a))[2] / 2.0;
            (sum + z, whole + z.abs())
        })
    }

    #[test]
    fn polygons_that_bend_inward_are_cut_inside_their_outline() {
        let mut out = Vec::new();
        let shape = |points: &[[f32; 2]]| -> Vec<[f32; 3]> {
            points.iter().map(|p| [p[0], p[1], 5.0]).collect()
        };
        // An arrowhead from every first corner, a U, and a square with a
        // hole joined to the outside by a cut.
        let arrow = [[0.0, 0.0], [2.0, 2.0], [0.0, 1.0], [-2.0, 2.0]];
        let u = [
            [0.0, 0.0],
            [3.0, 0.0],
            [3.0, 3.0],
            [2.0, 3.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 3.0],
            [0.0, 3.0],
        ];
        let hole = [
            [0.0, 0.0],
            [3.0, 0.0],
            [3.0, 3.0],
            [0.0, 3.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [2.0, 2.0],
            [2.0, 1.0],
            [1.0, 1.0],
        ];
        for (points, size) in [(&arrow[..], 2.0), (&u, 7.0), (&hole, 8.0)] {
            for first in 0..points.len() {
                let mut turned = points.to_vec();
                turned.rotate_left(first);
                let points = shape(&turned);
                split(&points, &mut out);
                let (sum, whole) = area(&points, &out);
                assert!(
                    (sum - size).abs() < 1e-3 && (whole - size).abs() < 1e-3,
                    "{turned:?} {out:?}"
                );
                // Clockwise stays clockwise.
                let back: Vec<_> = points.iter().rev().copied().collect();
                split(&back, &mut out);
                let (sum, whole) = area(&back, &out);
                assert!((sum + size).abs() < 1e-3 && (whole - size).abs() < 1e-3);
            }
        }
        split(&shape(&u[..4]), &mut out);
        assert_eq!(out, [[0, 1, 2], [0, 2, 3]]);
        // Nonsense ends too.
        split(&[[f32::NAN; 3]; 9], &mut out);
        split(&[[1.0; 3]; 9], &mut out);
        let wild: Vec<_> = (0..3000)
            .map(|i| [(i * 7919 % 1009) as f32, (i * 104_729 % 997) as f32, 0.0])
            .collect();
        split(&wild, &mut out);
        assert!(out.len() <= 2998 && out.iter().flatten().all(|i| *i < 3000));
    }

    #[test]
    fn corner_colors_show_as_a_texture() {
        let mut mesh = crate::mesh::sphere(6);
        mesh.has_uv = false;
        let color = |i: u32| [(i * 5 % 256) as u8, 40, (i * 3 % 256) as u8];
        let colors: Vec<_> = mesh.triangles.iter().map(|t| t.map(color)).collect();
        let at: Vec<_> = mesh
            .triangles
            .iter()
            .map(|t| t.map(|i| mesh.vertices[i as usize].at))
            .collect();
        paint_corners(&mut mesh, &colors);
        let texture = mesh.materials[0].texture.clone().unwrap();
        for (triangle, (colors, at)) in mesh.triangles.iter().zip(colors.iter().zip(&at)) {
            for k in 0..3 {
                let vertex = mesh.vertices[triangle[k] as usize];
                assert_eq!(vertex.at, at[k]);
                let seen = texture.sample(vertex.uv, 0, false);
                for c in 0..3 {
                    assert!((seen[c] - f32::from(colors[k][c])).abs() < 0.6);
                }
            }
        }
        assert!(!mesh.has_uv && mesh.checked().is_ok());
        // One color everywhere is no painting.
        let mut plain = crate::mesh::sphere(3);
        plain.has_uv = false;
        let same = vec![[[9; 3]; 3]; plain.triangles.len()];
        paint_corners(&mut plain, &same);
        assert!(plain.materials[0].texture.is_none());
    }

    #[test]
    fn welding_keeps_the_shape() {
        let ball = crate::mesh::sphere(5);
        let mut apart = Mesh {
            vertices: Vec::new(),
            triangles: Vec::new(),
            ..ball.clone()
        };
        for t in &ball.triangles {
            let base = apart.vertices.len() as u32;
            apart.vertices.extend(t.map(|i| ball.vertices[i as usize]));
            apart.triangles.push([base, base + 1, base + 2]);
        }
        let before = apart.clone();
        weld(&mut apart);
        assert!(apart.vertices.len() <= ball.vertices.len());
        for (a, b) in apart.triangles.iter().zip(&before.triangles) {
            for k in 0..3 {
                assert_eq!(
                    apart.vertices[a[k] as usize],
                    before.vertices[b[k] as usize]
                );
            }
        }
    }
}
