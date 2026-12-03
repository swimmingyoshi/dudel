//! A model's texture layout as areas of the canvas: the island of
//! triangles joined in the layout, what the layout covers in pixels, the
//! point of the model a texture point is on, and colors carried past the
//! islands' edges ("bleed") so filtered textures do not pull in what lies
//! around them.
use crate::mesh::Mesh;
use std::collections::HashMap;

/// A texture point, rounded so shared corners compare equal.
fn key(uv: [f32; 2]) -> (i64, i64) {
    let round = |v: f32| (f64::from(v) * 1_000_000.0).round() as i64;
    (round(uv[0]), round(uv[1]))
}

/// The triangles of `triangle`'s island: those of its material joined to it
/// through edges they share in the texture layout. A seam (an edge whose
/// two sides have different texture points) parts islands.
pub fn island(mesh: &Mesh, triangle: u32) -> Vec<u32> {
    let Some(&material) = mesh.material.get(triangle as usize) else {
        return Vec::new();
    };
    let uv = |vertex: u32| key(mesh.vertices[vertex as usize].uv);
    let edge = |a: u32, b: u32| {
        let (a, b) = (uv(a), uv(b));
        if a <= b { (a, b) } else { (b, a) }
    };
    let mut by_edge: HashMap<_, Vec<u32>> = HashMap::new();
    for (index, (corners, &of)) in mesh.triangles.iter().zip(&mesh.material).enumerate() {
        if of != material {
            continue;
        }
        for i in 0..3 {
            let e = edge(corners[i], corners[(i + 1) % 3]);
            by_edge.entry(e).or_default().push(index as u32);
        }
    }
    let mut seen = vec![false; mesh.triangles.len()];
    let mut out = vec![triangle];
    seen[triangle as usize] = true;
    let mut next = 0;
    while next < out.len() {
        let corners = mesh.triangles[out[next] as usize];
        next += 1;
        for i in 0..3 {
            let e = edge(corners[i], corners[(i + 1) % 3]);
            for &other in by_edge.get(&e).into_iter().flatten() {
                if !std::mem::replace(&mut seen[other as usize], true) {
                    out.push(other);
                }
            }
        }
    }
    out
}

/// Which pixels of a canvas of `size` the triangles cover (255) or not
/// (0), their corners given in canvas pixels. The texture repeats, so what
/// lies past one side comes back on the other. Pixel centers decide; the
/// result is then grown by `grow` pixels so thin triangles leave no holes
/// and a filled island reaches under the seam a filtered texture reads.
pub fn cover(size: [usize; 2], triangles: &[[[f32; 2]; 3]], grow: usize) -> Vec<u8> {
    let [w, h] = size;
    let mut out = vec![0u8; w * h];
    if w == 0 || h == 0 {
        return out;
    }
    for &[a, b, c] in triangles {
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if !area.is_finite() || area.abs() < 1e-12 {
            continue;
        }
        let low = [0, 1].map(|i| a[i].min(b[i]).min(c[i]).floor() as i64);
        let high = [0, 1].map(|i| a[i].max(b[i]).max(c[i]).ceil() as i64);
        // A triangle larger than the canvas many times over is a broken one.
        if (high[0] - low[0]) as f64 * (high[1] - low[1]) as f64 > 4.0 * (w * h) as f64 + 4.0 {
            continue;
        }
        let side = |p: [f32; 2], q: [f32; 2], x: f32, y: f32| {
            ((q[0] - p[0]) * (y - p[1]) - (q[1] - p[1]) * (x - p[0])) / area
        };
        for y in low[1]..high[1] {
            let cy = y as f32 + 0.5;
            let row = (y.rem_euclid(h as i64) as usize) * w;
            for x in low[0]..high[0] {
                let cx = x as f32 + 0.5;
                if side(b, c, cx, cy) >= -1e-6
                    && side(c, a, cx, cy) >= -1e-6
                    && side(a, b, cx, cy) >= -1e-6
                {
                    out[row + x.rem_euclid(w as i64) as usize] = 255;
                }
            }
        }
    }
    for _ in 0..grow {
        let before = out.clone();
        for y in 0..h {
            for x in 0..w {
                if before[y * w + x] != 0 {
                    continue;
                }
                let near = neighbors(x, y, size).any(|i| before[i] != 0);
                if near {
                    out[y * w + x] = 255;
                }
            }
        }
    }
    out
}

/// The eight pixels around `x, y`, the canvas repeating at its sides.
fn neighbors(x: usize, y: usize, [w, h]: [usize; 2]) -> impl Iterator<Item = usize> {
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .map(move |(dx, dy): (i64, i64)| {
        let nx = (x as i64 + dx).rem_euclid(w as i64) as usize;
        let ny = (y as i64 + dy).rem_euclid(h as i64) as usize;
        ny * w + nx
    })
}

/// Colors carried out from the covered pixels into up to `width` pixels
/// around them, a ring at a time, each new pixel the average of its covered
/// or already carried neighbors. Gives a picture of `size` (straight RGBA)
/// holding only the carried pixels, and whether there are any.
pub fn bleed(rgba: &[u8], inside: &[u8], size: [usize; 2], width: usize) -> (Vec<u8>, bool) {
    let [w, h] = size;
    let mut out = vec![0u8; w * h * 4];
    if rgba.len() != w * h * 4 || inside.len() != w * h {
        return (out, false);
    }
    // Premultiplied colors of what is filled so far.
    let mut color: Vec<[u32; 4]> = (0..w * h)
        .map(|i| {
            if inside[i] == 0 {
                return [0; 4];
            }
            let p = &rgba[i * 4..i * 4 + 4];
            let a = u32::from(p[3]);
            [
                u32::from(p[0]) * a / 255,
                u32::from(p[1]) * a / 255,
                u32::from(p[2]) * a / 255,
                a,
            ]
        })
        .collect();
    let mut filled: Vec<bool> = inside.iter().map(|v| *v != 0).collect();
    let mut any = false;
    let mut ring: Vec<usize> = (0..w * h)
        .filter(|&i| !filled[i] && neighbors(i % w, i / w, size).any(|n| filled[n]))
        .collect();
    for _ in 0..width {
        if ring.is_empty() {
            break;
        }
        let made: Vec<(usize, [u32; 4])> = ring
            .iter()
            .map(|&i| {
                let mut sum = [0u32; 4];
                let mut count = 0;
                for n in neighbors(i % w, i / w, size) {
                    if filled[n] {
                        for c in 0..4 {
                            sum[c] += color[n][c];
                        }
                        count += 1;
                    }
                }
                (i, sum.map(|v| v / count.max(1)))
            })
            .collect();
        let mut next = Vec::new();
        for &(i, value) in &made {
            color[i] = value;
            filled[i] = true;
            let a = value[3];
            if a > 0 {
                let straight = |c: u32| (c * 255 / a).min(255) as u8;
                out[i * 4..i * 4 + 4].copy_from_slice(&[
                    straight(value[0]),
                    straight(value[1]),
                    straight(value[2]),
                    a as u8,
                ]);
                any = true;
            }
        }
        for &(i, _) in &made {
            for n in neighbors(i % w, i / w, size) {
                if !filled[n] {
                    next.push(n);
                }
            }
        }
        next.sort_unstable();
        next.dedup();
        ring = next;
    }
    (out, any)
}

/// Finds the triangles under a texture point quickly: a grid over the
/// layout, each cell listing the triangles that reach into it.
pub struct UvIndex {
    low: [f32; 2],
    cell: [f32; 2],
    cells: [usize; 2],
    lists: Vec<Vec<u32>>,
}

impl UvIndex {
    pub fn new(mesh: &Mesh) -> Self {
        let corners = |t: &[u32; 3]| t.map(|v| mesh.vertices[v as usize].uv);
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for t in &mesh.triangles {
            for uv in corners(t) {
                if uv.iter().all(|v| v.is_finite()) {
                    for i in 0..2 {
                        low[i] = low[i].min(uv[i]);
                        high[i] = high[i].max(uv[i]);
                    }
                }
            }
        }
        if !low[0].is_finite() || !high[0].is_finite() {
            low = [0.0; 2];
            high = [1.0; 2];
        }
        let side = ((mesh.triangles.len() as f32).sqrt() as usize).clamp(1, 512);
        let cells = [side, side];
        let cell = [0, 1].map(|i| ((high[i] - low[i]) / side as f32).max(1e-6));
        let mut lists = vec![Vec::new(); side * side];
        let to_cell =
            |v: f32, i: usize| (((v - low[i]) / cell[i]).floor().max(0.0) as usize).min(side - 1);
        for (index, t) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = corners(t);
            if [a, b, c].iter().flatten().any(|v| !v.is_finite()) {
                continue;
            }
            let from = [0, 1].map(|i| to_cell(a[i].min(b[i]).min(c[i]), i));
            let to = [0, 1].map(|i| to_cell(a[i].max(b[i]).max(c[i]), i));
            // Triangles spanning much of the layout go in every cell they
            // reach; that is rare and keeps the lookups exact.
            for y in from[1]..=to[1] {
                for x in from[0]..=to[0] {
                    lists[y * side + x].push(index as u32);
                }
            }
        }
        Self {
            low,
            cell,
            cells,
            lists,
        }
    }
    /// Each triangle whose texture covers `uv`, with the point on the model
    /// there (in the model's space).
    pub fn find(&self, mesh: &Mesh, uv: [f32; 2]) -> Vec<(u32, [f32; 3])> {
        let at = [0, 1].map(|i| (uv[i] - self.low[i]) / self.cell[i]);
        if !at.iter().all(|v| v.is_finite())
            || at[0] < 0.0
            || at[1] < 0.0
            || at[0] >= self.cells[0] as f32 + 1e-3
            || at[1] >= self.cells[1] as f32 + 1e-3
        {
            return Vec::new();
        }
        let [x, y] = [0, 1].map(|i| (at[i] as usize).min(self.cells[i] - 1));
        let mut out = Vec::new();
        for &triangle in &self.lists[y * self.cells[0] + x] {
            let corners = mesh.triangles[triangle as usize];
            let [a, b, c] = corners.map(|v| mesh.vertices[v as usize].uv);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-12 {
                continue;
            }
            let side = |p: [f32; 2], q: [f32; 2]| {
                ((q[0] - p[0]) * (uv[1] - p[1]) - (q[1] - p[1]) * (uv[0] - p[0])) / area
            };
            let weight = [side(b, c), side(c, a), side(a, b)];
            if weight.iter().any(|w| *w < -1e-5) {
                continue;
            }
            let [p, q, r] = corners.map(|v| mesh.vertices[v as usize].at);
            let point = [0, 1, 2].map(|i| weight[0] * p[i] + weight[1] * q[i] + weight[2] * r[i]);
            out.push((triangle, point));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ball_is_one_island_and_two_squares_are_two() {
        let ball = crate::mesh::sphere(12);
        assert_eq!(island(&ball, 0).len(), ball.triangles.len());
        // Two squares side by side on the model, apart in the layout.
        let vertex = |at: [f32; 3], uv: [f32; 2]| crate::mesh::Vertex {
            at,
            normal: [0.0, 0.0, 1.0],
            uv,
        };
        let mut mesh = Mesh {
            materials: vec![crate::mesh::Material::plain("A")],
            has_uv: true,
            ..Mesh::default()
        };
        for (x, u) in [(0.0, 0.0), (1.0, 0.6)] {
            let first = mesh.vertices.len() as u32;
            for (at, uv) in [
                ([x, 0.0, 0.0], [u, 0.0]),
                ([x + 1.0, 0.0, 0.0], [u + 0.4, 0.0]),
                ([x + 1.0, 1.0, 0.0], [u + 0.4, 0.4]),
                ([x, 1.0, 0.0], [u, 0.4]),
            ] {
                mesh.vertices.push(vertex(at, uv));
            }
            mesh.triangles.push([first, first + 1, first + 2]);
            mesh.triangles.push([first, first + 2, first + 3]);
            mesh.material.extend([0, 0]);
        }
        assert_eq!(island(&mesh, 0), vec![0, 1]);
        let mut second = island(&mesh, 3);
        second.sort();
        assert_eq!(second, vec![2, 3]);
    }

    #[test]
    fn cover_fills_a_triangle_and_wraps_past_the_edge() {
        let size = [10, 10];
        let square = [
            [[2.0, 2.0], [6.0, 2.0], [6.0, 6.0]],
            [[2.0, 2.0], [6.0, 6.0], [2.0, 6.0]],
        ];
        let inside = cover(size, &square, 0);
        assert_eq!(inside.iter().filter(|v| **v != 0).count(), 16);
        let grown = cover(size, &square, 1);
        assert_eq!(grown.iter().filter(|v| **v != 0).count(), 36);
        // Past the right edge comes back on the left.
        let past = cover(size, &[[[8.0, 0.0], [12.0, 0.0], [12.0, 4.0]]], 0);
        assert_ne!(past[10 + 1], 0);
    }

    #[test]
    fn bleed_carries_the_edge_color_outward_only() {
        let size = [8, 1];
        let mut rgba = vec![0u8; 8 * 4];
        let mut inside = vec![0u8; 8];
        for x in 0..2 {
            inside[x] = 255;
            rgba[x * 4..x * 4 + 4].copy_from_slice(&[200, 10, 30, 255]);
        }
        let (out, any) = bleed(&rgba, &inside, size, 3);
        assert!(any);
        // The covered pixels are left alone; three are carried each way
        // (the row repeats, so the left side reaches round from the right).
        assert_eq!(&out[0..4], &[0, 0, 0, 0]);
        for x in [2, 3, 4, 5, 6, 7] {
            assert_eq!(&out[x * 4..x * 4 + 4], &[200, 10, 30, 255], "pixel {x}");
        }
    }

    #[test]
    fn the_index_finds_the_point_of_the_model_under_a_texture_point() {
        let ball = crate::mesh::sphere(16);
        let index = UvIndex::new(&ball);
        let found = index.find(&ball, [0.3, 0.5]);
        assert!(!found.is_empty());
        for (triangle, point) in found {
            let hit = ball.triangles[triangle as usize];
            let [a, b, c] = hit.map(|v| ball.vertices[v as usize].uv);
            assert!([a, b, c].iter().any(|uv| (uv[0] - 0.3).abs() < 0.1));
            let length = point.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((0.9..=1.01).contains(&length), "on the ball: {length}");
        }
    }
}
