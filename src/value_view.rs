//! View › Value check and Squint: the canvas shown in grays, to judge
//! light and dark apart from color, or blurred, to judge the big shapes
//! the way squinting at a painting does. Display only; the artwork is not
//! touched.
//!
//! The visible part of the canvas is composited on a worker at about the
//! screen's resolution, converted, and drawn over the canvas through the
//! view, so rotation and mirroring hold. While the pen is down the overlay
//! steps aside so the stroke shows; it is drawn again from the new artwork
//! after.
use crate::{Dudel, document::Document, egui, view::View};
use egui::{Color32, Pos2, Rect, pos2};

/// Longest side of the converted image, in pixels.
const MAX_SIDE: usize = 2048;
/// Rows composited at once, before reduction, to bound memory.
const BAND: usize = 256;

/// What an overlay was made from; a different one is made when it changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Key {
    revision: u64,
    /// Document pixels covered: left, top, right, bottom.
    region: [usize; 4],
    /// Document pixels per image pixel.
    step: usize,
    gray: bool,
    squint: bool,
}

struct Rendered {
    key: Key,
    image: egui::ColorImage,
}

#[derive(Default)]
pub(crate) struct ValueView {
    /// Show the canvas in grays.
    pub gray: bool,
    /// Show the canvas blurred.
    pub squint: bool,
    job: Option<(Key, crate::background::Handle<Rendered>)>,
    shown: Option<(Key, egui::TextureHandle)>,
}

impl ValueView {
    pub(crate) fn active(&self) -> bool {
        self.gray || self.squint
    }
}

/// The document area visible in `area` under `view`, with room to pan a
/// little, and how many document pixels make one image pixel.
fn region_for(
    doc: [usize; 2],
    area: Rect,
    view: View,
    pixels_per_point: f32,
) -> Option<([usize; 4], usize)> {
    let corners = [
        area.left_top(),
        area.right_top(),
        area.left_bottom(),
        area.right_bottom(),
    ]
    .map(|p| view.to_doc(p));
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in corners {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    let margin = ((x1 - x0).max(y1 - y0) * 0.1).max(16.0);
    let clamp = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
    let region = [
        clamp(x0 - margin, doc[0]),
        clamp(y0 - margin, doc[1]),
        clamp(x1 + margin + 1.0, doc[0]),
        clamp(y1 + margin + 1.0, doc[1]),
    ];
    let (w, h) = (region[2] - region[0], region[3] - region[1]);
    if w == 0 || h == 0 {
        return None;
    }
    // About one image pixel per screen pixel, and never past MAX_SIDE.
    let screen = (view.zoom * pixels_per_point).max(1e-3);
    let mut step = (1.0 / screen).floor().max(1.0) as usize;
    while w.max(h).div_ceil(step) > MAX_SIDE {
        step += 1;
    }
    // Steps in powers of two, so a little zooming does not redo the work.
    let step = step.next_power_of_two();
    Some((region, step))
}

/// Composites `region` of `doc`, averaging each `step` × `step` block, then
/// converts it.
fn render(doc: &Document, key: Key) -> Rendered {
    let [x0, y0, x1, y1] = key.region;
    let step = key.step;
    let width = (x1 - x0).div_ceil(step);
    let height = (y1 - y0).div_ceil(step);
    let mut rgb = vec![0.0_f32; width * height * 3];
    let band = (BAND / step).max(1) * step;
    let mut top = y0;
    while top < y1 {
        let bottom = (top + band).min(y1);
        let pixels = doc.composite_display_region([x0, top, x1, bottom], false);
        let stride = (x1 - x0) * 4;
        for y in top..bottom {
            let row = (y - y0) / step;
            let source = &pixels[(y - top) * stride..(y - top + 1) * stride];
            for (x, p) in source.chunks_exact(4).enumerate() {
                let at = (row * width + x / step) * 3;
                // Over white, as the canvas shows it.
                let a = p[3] as f32 / 255.0;
                for c in 0..3 {
                    rgb[at + c] += p[c] as f32 * a + 255.0 * (1.0 - a);
                }
            }
        }
        top = bottom;
    }
    // Each block's average; edge blocks hold fewer pixels.
    for row in 0..height {
        let rows = (y1 - (y0 + row * step)).min(step) as f32;
        for column in 0..width {
            let columns = (x1 - (x0 + column * step)).min(step) as f32;
            let at = (row * width + column) * 3;
            for c in 0..3 {
                rgb[at + c] /= rows * columns;
            }
        }
    }
    if key.gray {
        for p in rgb.chunks_exact_mut(3) {
            let value = luminance([p[0], p[1], p[2]]);
            p.fill(value);
        }
    }
    if key.squint {
        // A blur about a fortieth of the picture across: details melt, the
        // large masses of light and dark stay.
        let radius = (width.max(height) / 80).max(2);
        for _ in 0..3 {
            box_blur(&mut rgb, width, height, radius);
        }
    }
    let pixels = rgb
        .chunks_exact(3)
        .map(|p| {
            let c = |v: f32| v.round().clamp(0.0, 255.0) as u8;
            Color32::from_rgb(c(p[0]), c(p[1]), c(p[2]))
        })
        .collect();
    Rendered {
        key,
        image: egui::ColorImage::new([width, height], pixels),
    }
}

/// The gray of the same lightness as an sRGB color (0–255 channels), by
/// relative luminance worked out in linear light.
pub(crate) fn luminance(rgb: [f32; 3]) -> f32 {
    let linear = |v: f32| {
        let v = v / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2]);
    let srgb = if y <= 0.003_130_8 {
        y * 12.92
    } else {
        1.055 * y.powf(1.0 / 2.4) - 0.055
    };
    srgb * 255.0
}

/// One pass of a box blur `radius` wide each way, rows then columns, with
/// the edges held.
fn box_blur(rgb: &mut [f32], width: usize, height: usize, radius: usize) {
    let mut line = Vec::new();
    let mut pass =
        |rgb: &mut [f32], count: usize, length: usize, at: &dyn Fn(usize, usize) -> usize| {
            for i in 0..count {
                line.clear();
                line.extend((0..length).flat_map(|j| {
                    let k = at(i, j);
                    [rgb[k], rgb[k + 1], rgb[k + 2]]
                }));
                let span = (2 * radius + 1) as f32;
                let sample =
                    |j: isize, c: usize| line[j.clamp(0, length as isize - 1) as usize * 3 + c];
                let mut sum = [0.0_f32; 3];
                for (c, total) in sum.iter_mut().enumerate() {
                    for j in -(radius as isize)..=radius as isize {
                        *total += sample(j, c);
                    }
                }
                for j in 0..length {
                    let k = at(i, j);
                    for c in 0..3 {
                        rgb[k + c] = sum[c] / span;
                        sum[c] += sample(j as isize + radius as isize + 1, c)
                            - sample(j as isize - radius as isize, c);
                    }
                }
            }
        };
    pass(rgb, height, width, &|y, x| (y * width + x) * 3);
    pass(rgb, width, height, &|x, y| (y * width + x) * 3);
}

impl Dudel {
    /// Starts drawing the overlay again when the artwork, the visible area
    /// or the choice changed, and takes in a finished one.
    pub(crate) fn update_value_view(&mut self, ctx: &egui::Context, area: Rect, view: View) {
        if !self.value_view.active() || !self.extras.value_views {
            self.value_view.job = None;
            self.value_view.shown = None;
            return;
        }
        if let Some((_, handle)) = &self.value_view.job
            && handle.is_finished()
            && let Some((_, handle)) = self.value_view.job.take()
            && let Ok(rendered) = handle.join()
        {
            let texture =
                ctx.load_texture("value view", rendered.image, egui::TextureOptions::LINEAR);
            self.value_view.shown = Some((rendered.key, texture));
        }
        // The pen is down: the overlay waits for the stroke to land.
        if self.stroking || self.render_queue.busy() {
            return;
        }
        let Some((region, step)) = region_for(
            [self.doc.width, self.doc.height],
            area,
            view,
            ctx.pixels_per_point(),
        ) else {
            return;
        };
        let key = Key {
            revision: self.revision,
            region,
            step,
            gray: self.value_view.gray,
            squint: self.value_view.squint,
        };
        let current = |k: &Key| {
            // The shown region still covers what is in view at this detail.
            k.revision == key.revision
                && k.step == key.step
                && k.gray == key.gray
                && k.squint == key.squint
                && covers(
                    k.region,
                    region,
                    (region[2] - region[0]).max(region[3] - region[1]) / 20,
                )
        };
        let fresh = self
            .value_view
            .shown
            .as_ref()
            .is_some_and(|(k, _)| current(k));
        let working = self
            .value_view
            .job
            .as_ref()
            .is_some_and(|(k, _)| current(k));
        if !fresh && !working && self.value_view.job.is_none() {
            let doc = self.doc.clone();
            self.value_view.job = Some((key, crate::background::spawn(move || render(&doc, key))));
        }
        if self.value_view.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// Draws the overlay over the canvas, unless a stroke is under way.
    pub(crate) fn paint_value_view(&self, painter: &egui::Painter, view: View) {
        if !self.extras.value_views || !self.value_view.active() || self.stroking {
            return;
        }
        let Some((key, texture)) = &self.value_view.shown else {
            return;
        };
        if key.revision != self.revision {
            return;
        }
        let [x0, y0, x1, y1] = key.region.map(|v| v as f32);
        let to = |x: f32, y: f32| view.to_screen(pos2(x, y));
        let mut mesh = egui::Mesh::with_texture(texture.id());
        let uv = |u: f32, v: f32| Pos2::new(u, v);
        // The image's last pixel may reach past the region; map it exactly.
        let [w, h] = texture.size().map(|s| s as f32);
        let (u1, v1) = (
            (x1 - x0) / (w * key.step as f32),
            (y1 - y0) / (h * key.step as f32),
        );
        for (pos, uv) in [
            (to(x0, y0), uv(0.0, 0.0)),
            (to(x1, y0), uv(u1, 0.0)),
            (to(x1, y1), uv(u1, v1)),
            (to(x0, y1), uv(0.0, v1)),
        ] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv,
                color: Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::Shape::mesh(mesh));
    }

    /// View › Value check / Squint.
    pub(crate) fn value_view_menu(&mut self, ui: &mut egui::Ui) {
        if !self.extras.value_views {
            return;
        }
        self.command_menu_item(ui, crate::commands::Action::ValueCheck);
        self.command_menu_item(ui, crate::commands::Action::Squint);
    }
}

/// Whether `outer` holds `inner`, allowing `slack` pixels short on each side.
fn covers(outer: [usize; 4], inner: [usize; 4], slack: usize) -> bool {
    outer[0] <= inner[0] + slack
        && outer[1] <= inner[1] + slack
        && outer[2] + slack >= inner[2]
        && outer[3] + slack >= inner[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grays_keep_lightness_and_pure_colors_differ_as_the_eye_sees_them() {
        assert!((luminance([255.0; 3]) - 255.0).abs() < 0.5);
        assert!(luminance([0.0; 3]).abs() < 0.5);
        assert!((luminance([128.0; 3]) - 128.0).abs() < 0.5);
        // Yellow is far lighter than blue at full strength.
        assert!(luminance([255.0, 255.0, 0.0]) > 230.0);
        assert!(luminance([0.0, 0.0, 255.0]) < 80.0);
    }

    #[test]
    fn the_overlay_is_the_visible_area_reduced_converted_and_blurred() {
        let mut doc = Document::new(64, 32);
        // Left half pure blue, right half yellow.
        let pixels: Vec<u8> = (0..64 * 32)
            .flat_map(|i| {
                if i % 64 < 32 {
                    [0, 0, 255, 255]
                } else {
                    [255, 255, 0, 255]
                }
            })
            .collect();
        doc.layers[0]
            .pixels
            .writer()
            .write_region(64, [0, 0, 64, 32], &pixels);
        let key = Key {
            revision: 0,
            region: [0, 0, 64, 32],
            step: 2,
            gray: true,
            squint: false,
        };
        let out = render(&doc, key);
        assert_eq!(out.image.size, [32, 16]);
        let left = out.image.pixels[0];
        let right = out.image.pixels[31];
        assert_eq!(left.r(), left.b(), "gray");
        assert!(left.r() < 80 && right.r() > 230, "{left:?} {right:?}");
        // Squint blurs the edge between the halves.
        let blurred = render(
            &doc,
            Key {
                squint: true,
                ..key
            },
        );
        let middle = blurred.image.pixels[15];
        assert!(
            middle.r() > left.r() + 20 && middle.r() < right.r() - 20,
            "{middle:?}"
        );
    }

    #[test]
    fn the_region_follows_the_view_and_shrinks_with_zoom() {
        let doc = [4000, 3000];
        let area = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let fit = View {
            origin: area.center(),
            half: egui::vec2(2000.0, 1500.0),
            zoom: 0.2,
            rotation: 0.0,
            mirror: false,
        };
        let (region, step) = region_for(doc, area, fit, 1.0).unwrap();
        assert_eq!(region, [0, 0, 4000, 3000]);
        assert!(4000 / step <= MAX_SIDE && step.is_power_of_two());
        let close = View { zoom: 2.0, ..fit };
        let (region, step) = region_for(doc, area, close, 1.0).unwrap();
        assert_eq!(step, 1);
        assert!(region[2] - region[0] < 600, "{region:?}");
    }
}
