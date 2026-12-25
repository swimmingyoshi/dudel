use crate::Dudel;
use eframe::egui;
use std::{path::Path, sync::Arc};

pub struct Reference {
    name: String,
    texture: egui::TextureHandle,
    /// The texture's pixels, for picking colors.
    pixels: Arc<egui::ColorImage>,
}
impl Reference {
    fn new(ctx: &egui::Context, name: String, image: egui::ColorImage) -> Self {
        let pixels = Arc::new(image);
        let texture = ctx.load_texture(
            format!("reference-{name}"),
            pixels.clone(),
            egui::TextureOptions::LINEAR,
        );
        Self {
            name,
            texture,
            pixels,
        }
    }
    /// The color at `uv`, 0 to 1 across the image, averaged over the pixels
    /// `radius` each way, each counted as much as it covers; None where they
    /// are all clear.
    fn color(&self, uv: egui::Vec2, radius: usize) -> Option<[u8; 3]> {
        let [w, h] = self.pixels.size;
        let x = ((uv.x.max(0.0) * w as f32) as usize).min(w - 1);
        let y = ((uv.y.max(0.0) * h as f32) as usize).min(h - 1);
        let across = x.saturating_sub(radius)..(x + radius + 1).min(w);
        crate::reference_stack::covered_average(
            (y.saturating_sub(radius)..(y + radius + 1).min(h)).flat_map(|y| {
                across
                    .clone()
                    .map(move |x| self.pixels[(x, y)].to_srgba_unmultiplied())
            }),
        )
    }
}
pub struct References {
    pub open: bool,
    images: Vec<Reference>,
    active: usize,
    fit: bool,
    zoom: f32,
}
impl Default for References {
    fn default() -> Self {
        Self {
            open: false,
            images: vec![],
            active: 0,
            fit: true,
            zoom: 1.0,
        }
    }
}

impl References {
    pub(crate) fn visit_textures(&self, mut visit: impl FnMut(&egui::TextureHandle)) {
        for reference in &self.images {
            visit(&reference.texture);
        }
    }
}

fn decode(path: &Path) -> Result<egui::ColorImage, String> {
    // Any image format Dudel opens, with its size limits; only a
    // display-sized copy is kept.
    let raster = crate::image_paste::decode(path)?;
    let (width, height) = (raster.width, raster.height);
    let rgba = image::RgbaImage::from_raw(width as u32, height as u32, raster.rgba)
        .ok_or("Invalid reference pixels")?;
    let factor = (1536.0 / width.max(height) as f32).min(1.0);
    let resized = image::imageops::resize(
        &rgba,
        (width as f32 * factor).round().max(1.0) as u32,
        (height as f32 * factor).round().max(1.0) as u32,
        image::imageops::FilterType::Triangle,
    );
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [resized.width() as usize, resized.height() as usize],
        resized.as_raw(),
    ))
}
impl Dudel {
    pub(crate) fn reference_capture_fixture(&mut self, ctx: &egui::Context) {
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [self.doc.width, self.doc.height],
            &self.doc.composite(),
        );
        self.references
            .images
            .push(Reference::new(ctx, "Color study.png".into(), image));
        self.references.open = true;
    }
    pub(crate) fn references_ui(&mut self, ctx: &egui::Context) {
        // With palettes, References is one of them.
        if self.docked() {
            if std::mem::take(&mut self.references.open) {
                self.show_palette(crate::dock::Palette::References);
            }
            return;
        }
        let mut open = self.references.open;
        egui::Window::new("References")
            .open(&mut open)
            .default_width(360.0)
            .default_height(440.0)
            .show(ctx, |ui| {
                self.references_contents(ctx, ui);
            });
        self.references.open = open;
    }
    /// The References window's or palette's contents.
    pub(crate) fn references_contents(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.references.images.len() < 4,
                        egui::Button::new("+ Add image…"),
                    )
                    .clicked()
                {
                    let ctx = ctx.clone();
                    self.ask_open_file(
                        rfd::AsyncFileDialog::new()
                            .add_filter("Images", &crate::image_paste::EXTENSIONS),
                        move |app, path| match decode(&path) {
                            Ok(image) => {
                                let name = path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned();
                                app.references
                                    .images
                                    .push(Reference::new(&ctx, name, image));
                                app.references.active = app.references.images.len() - 1;
                                app.references.fit = true;
                                app.status = "Reference added · artwork unchanged".into();
                            }
                            Err(error) => app.status = format!("Reference: {error}"),
                        },
                    );
                }
                if ui
                    .add_enabled(
                        !self.references.images.is_empty(),
                        egui::Button::new("Remove"),
                    )
                    .clicked()
                {
                    self.references.images.remove(self.references.active);
                    self.references.active = self
                        .references
                        .active
                        .min(self.references.images.len().saturating_sub(1));
                }
            });
            if ui.link("Use a 3D model…").clicked() {
                self.model_view.open = true;
            }
            if self.references.images.is_empty() {
                ui.label("Add a visual reference to keep beside your painting; click it to pick a color. Up to four images (PNG, JPEG, WebP, BMP or GIF) per session; references are separate from the project.");
                return;
            }
            egui::ComboBox::from_id_salt("reference chooser")
                .selected_text(&self.references.images[self.references.active].name)
                .show_ui(ui, |ui| {
                    for (index, image) in self.references.images.iter().enumerate() {
                        if ui
                            .selectable_value(&mut self.references.active, index, &image.name)
                            .changed()
                        {
                            self.references.fit = true;
                        }
                    }
                });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.references.fit, "Fit");
                if ui
                    .add(egui::Slider::new(&mut self.references.zoom, 0.1..=4.0).text("Zoom"))
                    .changed()
                {
                    self.references.fit = false;
                }
            });
            let radius = self.picker_average.radius();
            let reference = &self.references.images[self.references.active];
            let texture = &reference.texture;
            let natural = texture.size_vec2();
            let scale = if self.references.fit {
                (ui.available_width() / natural.x)
                    .min(ui.available_height().max(100.0) / natural.y)
                    .max(0.01)
            } else {
                self.references.zoom
            };
            let picked = egui::ScrollArea::both()
                .id_salt(("reference image", self.references.active))
                .show(ui, |ui| {
                    let response = ui
                        .add(
                            egui::Image::new(texture)
                                .fit_to_exact_size(natural * scale)
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::Crosshair);
                    let at = response
                        .clicked()
                        .then(|| response.interact_pointer_pos())
                        .flatten()?;
                    reference.color((at - response.rect.min) / response.rect.size(), radius)
                })
                .inner;
            if let Some(color) = picked {
                self.color = color;
                self.status = "Color sampled from the reference image".into();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_click_on_the_image_finds_the_pixel_under_it() {
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [2, 2],
            &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 0],
        );
        let reference = Reference::new(&egui::Context::default(), "Study".into(), image);
        assert_eq!(reference.color(egui::vec2(0.0, 0.0), 0), Some([255, 0, 0]));
        assert_eq!(reference.color(egui::vec2(0.9, 0.1), 0), Some([0, 255, 0]));
        assert_eq!(reference.color(egui::vec2(0.1, 1.0), 0), Some([0, 0, 255]));
        assert_eq!(reference.color(egui::vec2(1.0, 1.0), 0), None);
        // Averaged, the clear pixel adds nothing, whichever is clicked.
        for uv in [egui::vec2(0.0, 0.0), egui::vec2(1.0, 1.0)] {
            assert_eq!(reference.color(uv, 1), Some([85, 85, 85]));
        }
    }
    #[test]
    fn reference_decode_bounds_display_size_and_preserves_source() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("reference.png");
        let pixels = vec![128; 2048 * 4];
        image::save_buffer_with_format(
            &path,
            &pixels,
            2048,
            1,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();
        let decoded = decode(&path).unwrap();
        assert_eq!(decoded.size, [1536, 1]);
        assert_eq!(decoded.pixels[0].a(), 128);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(&path, b"not a PNG").unwrap();
        assert!(decode(&path).is_err());
    }

    #[test]
    fn references_open_every_image_format_dudel_reads() {
        let directory = tempfile::tempdir().unwrap();
        let pixels: Vec<u8> = [200u8, 40, 10].repeat(6 * 4);
        for (extension, format) in [
            ("jpg", image::ImageFormat::Jpeg),
            ("webp", image::ImageFormat::WebP),
            ("bmp", image::ImageFormat::Bmp),
            ("gif", image::ImageFormat::Gif),
        ] {
            let path = directory.path().join(format!("reference.{extension}"));
            image::save_buffer_with_format(&path, &pixels, 6, 4, image::ColorType::Rgb8, format)
                .unwrap();
            let decoded = decode(&path).unwrap_or_else(|e| panic!("{extension}: {e}"));
            assert_eq!(decoded.size, [6, 4], "{extension}");
            let p = decoded.pixels[0];
            assert!(p.r() > 150 && p.g() < 90, "{extension}: {p:?}");
        }
    }
}
