//! View › Mixing palette: a pad to mix paint on before painting with it.
//! Dabs of the current color mix with what is on the pad the way pigment
//! does (blue and yellow make green; see `pigment`), smudging drags paint
//! along, and picking takes a mixed color as the paint color. The pad lasts
//! for the session.
use crate::{Dudel, color_wheel, egui, pigment};

const WIDTH: usize = 192;
const HEIGHT: usize = 120;
/// Points per pad cell on screen.
const SCALE: f32 = 2.0;
/// Bare pad, shown where there is no paint.
const PAD: [u8; 3] = [236, 232, 224];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum Mode {
    #[default]
    Dab,
    Smudge,
    Pick,
}

pub(crate) struct MixingPalette {
    pub open: bool,
    mode: Mode,
    /// Brush radius, in pad cells.
    radius: f32,
    cells: Vec<Option<[u8; 3]>>,
    /// Paint the smudge carries along, picked up from the pad.
    load: Option<[u8; 3]>,
    texture: Option<egui::TextureHandle>,
    dirty: bool,
}

impl Default for MixingPalette {
    fn default() -> Self {
        Self {
            open: false,
            mode: Mode::Dab,
            radius: 9.0,
            cells: vec![None; WIDTH * HEIGHT],
            load: None,
            texture: None,
            dirty: true,
        }
    }
}

impl MixingPalette {
    fn cell(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        self.cells[y * WIDTH + x]
    }

    /// Cells within the brush at `center` (in cells), with how strongly each
    /// is touched: full in the middle, fading to the rim.
    fn footprint(&self, center: egui::Pos2) -> Vec<(usize, f32)> {
        let r = self.radius.max(1.0);
        let (x0, x1) = (
            (center.x - r).floor().max(0.0) as usize,
            ((center.x + r).ceil() as usize).min(WIDTH),
        );
        let (y0, y1) = (
            (center.y - r).floor().max(0.0) as usize,
            ((center.y + r).ceil() as usize).min(HEIGHT),
        );
        let mut out = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let d = egui::pos2(x as f32 + 0.5, y as f32 + 0.5).distance(center) / r;
                if d < 1.0 {
                    out.push((y * WIDTH + x, 1.0 - d * d));
                }
            }
        }
        out
    }

    /// Lays `color` down at `center`, mixing as pigment with paint there.
    pub(crate) fn dab(&mut self, center: egui::Pos2, color: [u8; 3]) {
        for (i, strength) in self.footprint(center) {
            let amount = 0.55 * strength;
            self.cells[i] = Some(match self.cells[i] {
                Some(there) => pigment::mix(there, color, amount),
                // Bare pad takes the paint outright where the brush is firm,
                // and a thin film of it at the rim, so dabs have soft edges.
                None if strength > 0.35 => color,
                None => pigment::mix(PAD, color, strength / 0.35),
            });
        }
        self.dirty = true;
    }

    /// Drags paint along: the brush picks up what it passes and leaves some
    /// of what it carries.
    pub(crate) fn smudge(&mut self, center: egui::Pos2) {
        let footprint = self.footprint(center);
        for (i, strength) in footprint {
            let Some(there) = self.cells[i] else {
                if let Some(load) = self.load
                    && strength > 0.5
                {
                    self.cells[i] = Some(load);
                }
                continue;
            };
            let load = *self.load.get_or_insert(there);
            self.cells[i] = Some(pigment::mix(there, load, 0.45 * strength));
            self.load = Some(pigment::mix(load, there, 0.25 * strength));
        }
        self.dirty = true;
    }

    fn image(&self) -> egui::ColorImage {
        let pixels = self
            .cells
            .iter()
            .map(|cell| {
                let [r, g, b] = cell.unwrap_or(PAD);
                egui::Color32::from_rgb(r, g, b)
            })
            .collect();
        egui::ColorImage::new([WIDTH, HEIGHT], pixels)
    }
}

impl Dudel {
    /// A few colors dabbed and smudged together, for the screenshot.
    pub(crate) fn mixing_capture_fixture(&mut self) {
        let pad = &mut self.mixing;
        for (x, color) in [
            (36.0, [245, 205, 30]),
            (84.0, [30, 70, 190]),
            (132.0, [200, 40, 50]),
        ] {
            for y in [39.0, 60.0, 81.0] {
                pad.dab(egui::pos2(x, y), color);
            }
        }
        for step in 0..40 {
            pad.smudge(egui::pos2(30.0 + step as f32 * 3.0, 60.0));
        }
    }

    pub(crate) fn mixing_palette_ui(&mut self, ctx: &egui::Context) {
        if !self.extras.mixing_palette {
            self.mixing.open = false;
        }
        // With palettes, the mixing palette is one of them.
        if self.docked() {
            if std::mem::take(&mut self.mixing.open) {
                self.show_palette(crate::dock::Palette::Mixing);
            }
            return;
        }
        if !self.mixing.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Mixing palette")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(WIDTH as f32 * SCALE)
            .show(ctx, |ui| self.mixing_palette_contents(ctx, ui));
        if !open {
            self.mixing.open = false;
        }
    }

    /// The mixing palette's window or palette contents.
    pub(crate) fn mixing_palette_contents(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let mut picked = None;
        {
            {
                let pad = &mut self.mixing;
                ui.horizontal(|ui| {
                    crate::ui::widgets::segmented(
                        ui,
                        &mut pad.mode,
                        &[
                            (Mode::Dab, "Dab"),
                            (Mode::Smudge, "Smudge"),
                            (Mode::Pick, "Pick"),
                        ],
                    );
                    ui.add(egui::Slider::new(&mut pad.radius, 3.0..=30.0).show_value(false))
                        .on_hover_text("Brush size on the pad");
                    if ui.button("Clear").clicked() {
                        pad.cells.fill(None);
                        pad.dirty = true;
                    }
                });
                if pad.dirty || pad.texture.is_none() {
                    let image = pad.image();
                    match &mut pad.texture {
                        Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                        None => {
                            pad.texture = Some(ctx.load_texture(
                                "mixing palette",
                                image,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                    pad.dirty = false;
                }
                let size = egui::vec2(WIDTH as f32, HEIGHT as f32) * SCALE;
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
                if let Some(texture) = &pad.texture {
                    ui.painter().image(
                        texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    ui.visuals().widgets.noninteractive.bg_stroke,
                    egui::StrokeKind::Outside,
                );
                if response.drag_started() || response.clicked() {
                    pad.load = None;
                }
                if let Some(pointer) = response.interact_pointer_pos()
                    && (response.dragged() || response.clicked() || response.drag_started())
                {
                    let at = ((pointer - rect.min) / SCALE).to_pos2();
                    // Pick, or Alt held in any mode, takes the color under the pen.
                    let pick = pad.mode == Mode::Pick || ui.input(|i| i.modifiers.alt);
                    if pick {
                        let (x, y) = (at.x as usize, at.y as usize);
                        if x < WIDTH && y < HEIGHT {
                            picked = pad.cell(x, y);
                        }
                    } else if pad.mode == Mode::Smudge {
                        pad.smudge(at);
                    } else {
                        pad.dab(at, self.color);
                    }
                }
                // The brush outline under the pointer.
                if let Some(hover) = response.hover_pos() {
                    ui.painter().circle_stroke(
                        hover,
                        pad.radius * SCALE,
                        egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(140)),
                    );
                }
                ui.weak("Dab paints the current color; colors mix like paint. Alt-click or Pick takes a color.");
            }
        }
        if let Some(color) = picked {
            self.color = color;
            self.hsv = color_wheel::rgb_to_hsv(color);
            self.status = format!("Mixed color #{}", color_wheel::hex(color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blue_dabbed_on_yellow_mixes_toward_green_and_picks_back() {
        let mut pad = MixingPalette::default();
        let center = egui::pos2(40.0, 40.0);
        pad.dab(center, [250, 220, 20]);
        pad.dab(center, [20, 60, 200]);
        let [r, g, b] = pad.cell(40, 40).unwrap();
        assert!(g > r && g > b, "a green, not a gray: {:?}", [r, g, b]);
        // Bare pad elsewhere.
        assert!(pad.cell(0, 0).is_none());
    }

    #[test]
    fn smudging_drags_paint_onto_bare_pad() {
        let mut pad = MixingPalette::default();
        pad.dab(egui::pos2(20.0, 40.0), [200, 30, 30]);
        assert!(pad.cell(34, 40).is_none());
        for step in 0..15 {
            pad.smudge(egui::pos2(20.0 + step as f32, 40.0));
        }
        assert!(pad.cell(34, 40).is_some_and(|[r, _, _]| r > 120));
    }
}
