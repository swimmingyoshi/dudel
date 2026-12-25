//! Ordered, snapshot-based PNG, PSD and package export. Export never changes
//! project save state.
use crate::{Dudel, document::Document, egui, snapshot_memory::SourceWorker};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ExportKind {
    Png {
        transparent: bool,
        /// What see-through areas become when flattened: None is white paper.
        background: Option<[u8; 3]>,
        /// Each pixel written as a square this many pixels wide.
        scale: u8,
    },
    Raster {
        format: image::ImageFormat,
        transparent: bool,
        /// JPEG quality, 1 to 100.
        quality: u8,
        background: Option<[u8; 3]>,
        scale: u8,
    },
    Psd {
        effects: crate::psd_export::Effects,
        format: crate::psd_export::Format,
    },
    /// An .aseprite file (`aseprite_export`).
    Aseprite,
    /// A .zip project package.
    Package,
    /// The frames of an animation (`animation_export`).
    Animation(crate::animation_export::Settings),
}
impl ExportKind {
    fn label(self) -> &'static str {
        match self {
            Self::Png { .. } => "PNG",
            Self::Raster { format, .. } => match format {
                image::ImageFormat::Jpeg => "JPEG",
                image::ImageFormat::WebP => "WebP",
                image::ImageFormat::Bmp => "BMP",
                _ => "GIF",
            },
            Self::Psd { format, .. } => match format {
                crate::psd_export::Format::Psd => "PSD",
                crate::psd_export::Format::Psb => "PSB",
            },
            Self::Aseprite => "Aseprite sprite",
            Self::Package => "Project package",
            Self::Animation(_) => "Animation",
        }
    }
}
pub(crate) struct QueuedExport {
    pub ticket: u64,
    pub path: PathBuf,
    pub kind: ExportKind,
    pub canceled: bool,
}
pub(crate) struct ExportJob {
    pub worker: SourceWorker<Result<(), String>>,
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    raster_bytes: usize,
    label: &'static str,
    /// What the export left out or changed, shown when it finishes.
    note: String,
}
impl ExportJob {
    pub(crate) fn register_allocations(&self, registry: &mut crate::snapshot_memory::Registry) {
        self.worker.register_source(registry);
        if !self.worker.is_finished() {
            // Conservatively reserve the entire output throughout the job.
            // PNG codec and allocator overhead remain separate.
            registry.add_owned(self.raster_bytes);
        }
    }
}

pub(crate) fn destination(path: &Path) -> Result<(), String> {
    destination_of(path, "png", b"\x89PNG\r\n\x1a\n", "PNG")
}
fn psd_destination(path: &Path) -> Result<(), String> {
    match crate::psd_export::Format::of(path) {
        crate::psd_export::Format::Psd => destination_of(path, "psd", b"8BPS", "PSD"),
        crate::psd_export::Format::Psb => destination_of(path, "psb", b"8BPS", "PSB"),
    }
}
/// An .aseprite or .ase name, and a file there that is empty or an Aseprite
/// file (its magic number follows the file size).
fn aseprite_destination(path: &Path) -> Result<(), String> {
    if !path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("aseprite") || s.eq_ignore_ascii_case("ase"))
    {
        return Err("Choose a .aseprite filename for Aseprite export".into());
    }
    match std::fs::File::open(path) {
        Ok(mut file) => {
            if file.metadata().map_err(|e| e.to_string())?.len() != 0 {
                let mut header = [0; 6];
                if file.read_exact(&mut header).is_err() || header[4..] != [0xE0, 0xA5] {
                    return Err(
                        "Export destination is not an Aseprite sprite; choose a new filename"
                            .into(),
                    );
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    Ok(())
}
fn destination_of(path: &Path, extension: &str, magic: &[u8], kind: &str) -> Result<(), String> {
    if !path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
        return Err(format!("Choose a .{extension} filename for {kind} export"));
    }
    match std::fs::File::open(path) {
        Ok(mut file) => {
            // A renamed project/source must never be destroyed by image export.
            if file.metadata().map_err(|e| e.to_string())?.len() != 0 {
                let mut signature = vec![0; magic.len()];
                if file.read_exact(&mut signature).is_err() || signature != magic {
                    return Err(format!(
                        "Export destination is not a {kind}; choose a new filename"
                    ));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    Ok(())
}

/// The whole picture, straight RGBA: see-through where `transparent`, else
/// on white paper or flattened onto `background`.
fn picture(
    doc: &Document,
    transparent: bool,
    background: Option<[u8; 3]>,
    check: impl Fn() -> Result<(), String> + Sync,
) -> Result<Vec<u8>, String> {
    let rect = [0, 0, doc.width, doc.height];
    match background.filter(|_| !transparent) {
        Some(color) => {
            let mut rgba = doc.composite_bounds_checked(rect, true, check)?;
            crate::export_options::flatten(&mut rgba, color);
            Ok(rgba)
        }
        None => doc.composite_bounds_checked(rect, transparent, check),
    }
}

/// The exported size of a `width` × `height` picture at a whole-number
/// `scale`, or why it is too large.
pub(crate) fn scaled_size(width: usize, height: usize, scale: u8) -> Result<[usize; 2], String> {
    let scale = usize::from(scale.max(1));
    let size = [width * scale, height * scale];
    if size[0] > crate::document::MAX_SIDE || size[0] * size[1] > crate::document::MAX_PIXELS {
        return Err(format!(
            "{} × {} px at {scale}× is too large: exports are {}",
            size[0],
            size[1],
            crate::document::SIZE_LIMIT
        ));
    }
    Ok(size)
}

/// Each pixel as a `scale` × `scale` square: sharp, for pixel art.
pub(crate) fn upscaled(rgba: Vec<u8>, width: usize, height: usize, scale: u8) -> Vec<u8> {
    let scale = usize::from(scale.max(1));
    if scale == 1 {
        return rgba;
    }
    let row = width * scale * 4;
    let mut out = Vec::with_capacity(row * height * scale);
    for y in 0..height {
        let start = out.len();
        for pixel in rgba[y * width * 4..(y + 1) * width * 4].chunks_exact(4) {
            for _ in 0..scale {
                out.extend_from_slice(pixel);
            }
        }
        for _ in 1..scale {
            out.extend_from_within(start..start + row);
        }
    }
    out
}

fn write_png(
    doc: &Document,
    path: &Path,
    transparent: bool,
    background: Option<[u8; 3]>,
    scale: u8,
    cancel: &AtomicBool,
) -> Result<(), String> {
    write_png_with_hook(doc, path, transparent, background, scale, cancel, || {})
}

fn write_png_with_hook(
    doc: &Document,
    path: &Path,
    transparent: bool,
    background: Option<[u8; 3]>,
    scale: u8,
    cancel: &AtomicBool,
    before_publish: impl FnOnce(),
) -> Result<(), String> {
    doc.validate()?;
    destination(path)?;
    let [width, height] = scaled_size(doc.width, doc.height, scale)?;
    let check = || crate::fill::check_cancel(Some(cancel));
    let rgba = upscaled(
        picture(doc, transparent, background, check)?,
        doc.width,
        doc.height,
        scale,
    );
    crate::storage::atomic_stream(path, |file| {
        check()?;
        let mut encoder = png::Encoder::new(file, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // The printed size stays the document's: more pixels per inch.
        let ppm = (doc.dpi * f64::from(scale.max(1)) / 0.0254).round() as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        // PNG encoding itself is not interruptible; cancel before publication.
        before_publish();
        check()?;
        destination(path)
    })
}

fn raster_destination(path: &Path, format: image::ImageFormat) -> Result<(), String> {
    if image::ImageFormat::from_path(path).ok() != Some(format) {
        return Err("Export filename does not match the selected format".into());
    }
    match std::fs::File::open(path) {
        Ok(mut file) => {
            if file.metadata().map_err(|e| e.to_string())?.len() > 0 {
                let mut header = [0; 32];
                let count = file.read(&mut header).map_err(|e| e.to_string())?;
                if image::guess_format(&header[..count]).ok() != Some(format) {
                    return Err(
                        "Export destination is not the same image format; choose a new filename"
                            .into(),
                    );
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    Ok(())
}

/// How a raster image export is written.
#[derive(Clone, Copy)]
struct Raster {
    format: image::ImageFormat,
    transparent: bool,
    quality: u8,
    background: Option<[u8; 3]>,
    scale: u8,
}

fn write_raster(
    doc: &Document,
    path: &Path,
    raster: Raster,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let Raster {
        format,
        transparent,
        quality,
        background,
        scale,
    } = raster;
    doc.validate()?;
    raster_destination(path, format)?;
    let [width, height] = scaled_size(doc.width, doc.height, scale)?;
    let check = || crate::fill::check_cancel(Some(cancel));
    let opaque = matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Bmp);
    let rgba = upscaled(
        picture(doc, transparent && !opaque, background, check)?,
        doc.width,
        doc.height,
        scale,
    );
    let image = image::RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or("Invalid export dimensions")?;
    crate::storage::atomic_stream(path, |file| {
        check()?;
        let image = image::DynamicImage::ImageRgba8(image);
        if format == image::ImageFormat::Jpeg {
            image::codecs::jpeg::JpegEncoder::new_with_quality(file, quality.clamp(1, 100))
                .encode_image(&image::DynamicImage::ImageRgb8(image.to_rgb8()))
                .map_err(|e| e.to_string())?;
        } else {
            image.write_to(file, format).map_err(|e| e.to_string())?;
        }
        check()?;
        raster_destination(path, format)
    })
}

impl Dudel {
    /// Export with the default settings, keeping transparency or not.
    #[cfg(test)]
    pub(crate) fn export_to(&mut self, path: PathBuf, transparent: bool) {
        let settings = crate::export_options::ExportSettings {
            transparent,
            ..Default::default()
        };
        self.export_image(path, settings);
    }

    /// Start an image export with `settings`. False when it couldn't start.
    pub(crate) fn start_image_export(
        &mut self,
        path: PathBuf,
        settings: crate::export_options::ExportSettings,
    ) -> bool {
        if self.adjustment.is_some() {
            self.status = "Apply or cancel the adjustment before exporting".into();
            return false;
        }
        if self.export_job.is_some() || self.queued_export.is_some() {
            self.status = "An image export is already running".into();
            return false;
        }
        let format = settings.format.image_format();
        if let Err(error) = raster_destination(&path, format)
            .and_then(|()| scaled_size(self.doc.width, self.doc.height, settings.scale).map(|_| ()))
        {
            self.status = format!("Export failed: {error}");
            return false;
        }
        let kind = if format == image::ImageFormat::Png {
            ExportKind::Png {
                transparent: settings.transparent,
                background: settings.background,
                scale: settings.scale,
            }
        } else {
            ExportKind::Raster {
                format,
                transparent: settings.transparent,
                quality: settings.quality,
                background: settings.background,
                scale: settings.scale,
            }
        };
        self.export_snapshot_or_queue(path, kind);
        self.export_job.is_some() || self.queued_export.is_some()
    }
    pub(crate) fn export_psd_to(&mut self, path: PathBuf, effects: crate::psd_export::Effects) {
        if let Err(error) = psd_destination(&path) {
            self.status = format!("Export failed: {error}");
            return;
        }
        let format = crate::psd_export::Format::of(&path);
        self.export_snapshot_or_queue(path, ExportKind::Psd { effects, format });
    }
    pub(crate) fn export_aseprite_to(&mut self, path: PathBuf) {
        if let Err(error) = aseprite_destination(&path) {
            self.status = format!("Export failed: {error}");
            return;
        }
        self.export_snapshot_or_queue(path, ExportKind::Aseprite);
    }
    /// Export now, or after the strokes ahead of it finish rendering.
    pub(crate) fn export_snapshot_or_queue(&mut self, path: PathBuf, kind: ExportKind) {
        if self.adjustment.is_some() {
            self.status = "Apply or cancel the adjustment before exporting".into();
            return;
        }
        if self.export_job.is_some() || self.queued_export.is_some() {
            self.status = "An export is already running".into();
            return;
        }
        self.finish_layer_rename(true);
        self.close_input_gestures();
        if self.render_queue.busy() {
            match self.render_queue.snapshot() {
                Ok(ticket) => {
                    self.queued_export = Some(QueuedExport {
                        ticket,
                        path,
                        kind,
                        canceled: false,
                    });
                    self.status = "Export queued after preceding artwork".into();
                }
                Err(error) => self.status = format!("Export could not be queued: {error}"),
            }
        } else {
            self.start_export_snapshot(path, kind, self.doc.clone());
        }
    }

    pub(crate) fn start_export_snapshot(
        &mut self,
        path: PathBuf,
        kind: ExportKind,
        mut document: Document,
    ) {
        self.strip_quick_mask(&mut document);
        match kind {
            ExportKind::Raster {
                format,
                transparent,
                quality,
                background,
                scale,
            } => {
                let opaque = matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Bmp);
                let note = match background {
                    _ if !opaque => String::new(),
                    None => "Transparency flattened onto white.".into(),
                    Some(_) => "Transparency flattened onto the background color.".into(),
                };
                let raster = Raster {
                    format,
                    transparent,
                    quality,
                    background,
                    scale,
                };
                self.start_export_worker(
                    path,
                    document,
                    kind,
                    note,
                    move |document, path, cancel| write_raster(document, path, raster, cancel),
                )
            }
            ExportKind::Package => self.start_package_snapshot(path, document),
            ExportKind::Animation(settings) => self.start_export_worker(
                path,
                document,
                kind,
                String::new(),
                move |document, path, cancel| {
                    crate::animation_export::write(document, path, settings, cancel)
                },
            ),
            ExportKind::Psd { effects, .. } => {
                let note = crate::psd_export::notes(&document, effects).join(" ");
                self.start_export_worker(
                    path,
                    document,
                    kind,
                    note,
                    move |document, path, cancel| {
                        psd_destination(path)?;
                        crate::psd_export::write(document, effects, path, cancel)
                    },
                );
            }
            ExportKind::Aseprite => {
                let note = crate::aseprite_export::notes(&document).join(" ");
                self.start_export_worker(
                    path,
                    document,
                    kind,
                    note,
                    move |document, path, cancel| {
                        aseprite_destination(path)?;
                        crate::aseprite_export::write(document, path, cancel)
                    },
                );
            }
            ExportKind::Png {
                transparent,
                background,
                scale,
            } => self.start_export_worker(
                path,
                document,
                kind,
                String::new(),
                move |document, path, cancel| {
                    write_png(document, path, transparent, background, scale, cancel)
                },
            ),
        }
    }
    pub(crate) fn start_export_worker(
        &mut self,
        path: PathBuf,
        mut document: Document,
        kind: ExportKind,
        note: String,
        write: impl FnOnce(&Document, &Path, &AtomicBool) -> Result<(), String> + Send + 'static,
    ) {
        self.strip_quick_mask(&mut document);
        // A package also holds one PNG per layer while it encodes, and a PSD
        // its whole file beside the flattened image.
        let copies = if matches!(kind, ExportKind::Png { .. }) {
            1
        } else {
            2
        };
        let scale = match kind {
            ExportKind::Png { scale, .. } | ExportKind::Raster { scale, .. } => {
                usize::from(scale.max(1))
            }
            ExportKind::Animation(settings) => usize::from(settings.scale.max(1)),
            _ => 1,
        };
        // An animation holds every frame's picture while it encodes.
        let pictures = match kind {
            ExportKind::Animation(_) => document
                .animation
                .map_or(1, |a| crate::animation::frames(&document, &a).len().max(1)),
            _ => 1,
        };
        let raster_bytes = document.width * document.height * 4 * copies * scale * scale * pictures;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let worker_path = path.clone();
        let worker = SourceWorker::spawn(document, move |document| {
            write(&document, &worker_path, &worker_cancel)
        });
        let label = kind.label();
        self.export_job = Some(ExportJob {
            worker,
            path,
            cancel,
            raster_bytes,
            label,
            note,
        });
        self.status = format!("Exporting {label} in background…");
    }

    fn cancel_export(&mut self) {
        if let Some(export) = &mut self.queued_export {
            export.canceled = true;
        }
        if let Some(export) = &self.export_job {
            export.cancel.store(true, Ordering::Relaxed);
        }
        self.status = "Export cancellation requested".into();
    }

    pub(crate) fn poll_export(&mut self, ctx: &egui::Context) {
        if self
            .export_job
            .as_ref()
            .is_some_and(|job| job.worker.is_finished())
        {
            let job = self.export_job.take().unwrap();
            let label = job.label;
            self.status = match job.worker.join() {
                Ok(Ok(())) if job.note.is_empty() => {
                    format!("{label} exported: {}", job.path.display())
                }
                Ok(Ok(())) => format!("{label} exported: {}. {}", job.path.display(), job.note),
                Ok(Err(_)) if job.cancel.load(Ordering::Relaxed) => {
                    format!("{label} export canceled")
                }
                Ok(Err(error)) => format!("Export failed: {error}"),
                Err(_) => "Export worker failed; export was not confirmed".into(),
            };
        }
        if self.export_job.is_some() || self.queued_export.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            egui::TopBottomPanel::top("export progress").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(match &self.export_job {
                        Some(job) => format!("Exporting {}…", job.label),
                        None => "Preparing export…".into(),
                    });
                    if ui.button("Cancel export").clicked() {
                        self.cancel_export();
                    }
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn png_export_keeps_resolution_and_exact_pixels_on_reimport() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dpi.png");
        let mut doc = crate::document::Document::new(3, 2);
        doc.layers[0]
            .pixels
            .writer()
            .rgba_mut(0)
            .copy_from_slice(&[23, 74, 156, 255]);
        for dpi in [1.0, 72.0, 300.0, 600.5, 12000.0] {
            doc.dpi = dpi;
            super::write_png(
                &doc,
                &path,
                true,
                None,
                1,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            let loaded = crate::storage::import_png(&path).unwrap();
            assert!((loaded.dpi - dpi).abs() < 0.013, "{dpi}: {}", loaded.dpi);
            assert_eq!(
                loaded.layers[0].pixels.as_slice(),
                doc.layers[0].pixels.as_slice()
            );
        }
    }
    use super::*;

    #[test]
    fn scaled_exports_write_each_pixel_as_a_sharp_square() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(3, 2);
        doc.dpi = 72.0;
        let colors = [[23, 74, 156, 255], [200, 10, 40, 255], [0, 0, 0, 0]];
        for (index, color) in colors.iter().enumerate() {
            doc.layers[0]
                .pixels
                .writer()
                .rgba_mut(index * 2)
                .copy_from_slice(color);
        }
        let cancel = AtomicBool::new(false);
        let png = dir.path().join("big.png");
        write_png(&doc, &png, true, None, 4, &cancel).unwrap();
        let loaded = crate::storage::import_png(&png).unwrap();
        assert_eq!((loaded.width, loaded.height), (12, 8));
        assert!((loaded.dpi - 288.0).abs() < 0.05, "printed size kept");
        let original = doc.composite_transparent();
        let scaled = loaded.composite_transparent();
        for y in 0..8 {
            for x in 0..12 {
                let at = |rgba: &[u8], width: usize, x: usize, y: usize| {
                    rgba[(y * width + x) * 4..(y * width + x) * 4 + 4].to_vec()
                };
                assert_eq!(
                    at(&scaled, 12, x, y),
                    at(&original, 3, x / 4, y / 4),
                    "{x},{y}"
                );
            }
        }
        let gif = dir.path().join("big.gif");
        let raster = Raster {
            format: image::ImageFormat::Gif,
            transparent: true,
            quality: 92,
            background: None,
            scale: 3,
        };
        write_raster(&doc, &gif, raster, &cancel).unwrap();
        assert_eq!(image::open(&gif).unwrap().to_rgba8().dimensions(), (9, 6));
        assert!(scaled_size(2500, 2500, 4).is_ok());
        assert!(scaled_size(2500, 2500, 5).is_err());
        assert!(scaled_size(16384, 1, 2).is_err());
    }

    #[test]
    fn common_formats_roundtrip_and_protect_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(3, 2);
        doc.layers[0]
            .pixels
            .writer()
            .rgba_mut(0)
            .copy_from_slice(&[25, 90, 170, 128]);
        for (ext, format) in [
            ("jpg", image::ImageFormat::Jpeg),
            ("webp", image::ImageFormat::WebP),
            ("bmp", image::ImageFormat::Bmp),
            ("gif", image::ImageFormat::Gif),
        ] {
            let path = dir.path().join(format!("image.{ext}"));
            let cancel = AtomicBool::new(false);
            let raster = |transparent| super::Raster {
                format,
                transparent,
                quality: 92,
                background: None,
                scale: 1,
            };
            write_raster(&doc, &path, raster(true), &cancel).unwrap();
            let decoded = image::open(&path).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), (3, 2));
            if format == image::ImageFormat::WebP {
                assert_eq!(decoded.as_raw(), &doc.composite_transparent());
            }
            if matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Bmp) {
                assert!(decoded.pixels().all(|p| p[3] == 255));
            }
            let before = std::fs::read(&path).unwrap();
            cancel.store(true, Ordering::Relaxed);
            assert!(write_raster(&doc, &path, raster(false), &cancel).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
            std::fs::write(&path, b"DUDL source bytes").unwrap();
            cancel.store(false, Ordering::Relaxed);
            assert!(write_raster(&doc, &path, raster(false), &cancel).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"DUDL source bytes");
        }
    }

    fn queued_taper() -> (Dudel, Document) {
        let (mut app, expected) = crate::edit_order_tests::pending_taper();
        let settings = app.stroke_settings.clone().unwrap();
        app.cancel_painted_stroke();
        assert!(app.begin_canvas_stroke(settings));
        app.deliver_canvas_dabs(vec![crate::stroke::Sample {
            x: 7.5,
            y: 9.5,
            pressure: 1.0,
            ..Default::default()
        }]);
        (app, expected)
    }

    fn finish_export(app: &mut Dudel) {
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.export_job.is_some() || app.queued_export.is_some() {
            assert!(std::time::Instant::now() < deadline);
            let _ = ctx.run(Default::default(), |ctx| {
                app.pump_render_queue(ctx);
                app.poll_export(ctx);
            });
            std::thread::yield_now();
        }
    }

    #[test]
    fn queued_export_includes_finished_taper_and_excludes_later_artwork_without_saving_project() {
        for transparent in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("painting.png");
            let (mut app, expected) = queued_taper();
            app.path = Some(dir.path().join("source.dudel"));
            let project_path = app.path.clone();
            let target = app.doc.layers[app.doc.active].id;
            app.export_to(path.clone(), transparent);
            assert!(app.queued_export.is_some() && app.export_job.is_none());
            app.dispatch_document_edit(
                crate::document_edits::Edit::ClearTarget {
                    target,
                    whole_layer: true,
                },
                "Cleared",
                "Unchanged",
            );
            finish_export(&mut app);
            let image = image::open(&path).unwrap().into_rgba8();
            assert_eq!(
                image.dimensions(),
                (expected.width as u32, expected.height as u32)
            );
            assert_eq!(
                image.as_raw(),
                &if transparent {
                    expected.composite_transparent()
                } else {
                    expected.composite()
                }
            );
            assert_ne!(
                app.doc.layers[app.doc.active].pixels,
                expected.layers[expected.active].pixels
            );
            assert!(app.modified);
            assert_eq!(app.path, project_path);
            app.undo();
            assert_eq!(
                app.doc.layers[app.doc.active].pixels,
                expected.layers[expected.active].pixels
            );
            app.undo();
            assert!(!app.history.can_undo());
        }
    }

    #[test]
    fn export_preserves_saved_state_and_finishes_its_captured_document_after_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.png");
        let mut app = Dudel {
            doc: Document::new(7, 5),
            ..Default::default()
        };
        let before_revision = app.revision;
        let before_path = app.path.clone();
        app.export_to(path.clone(), true);
        assert!(!app.modified && !app.history.can_undo());
        assert_eq!(app.revision, before_revision);
        assert_eq!(app.path, before_path);
        app.apply_action(crate::document_actions::Action::New(9, 3, 300.0));
        finish_export(&mut app);
        assert_eq!(image::open(path).unwrap().into_rgba8().dimensions(), (7, 5));
        assert_eq!((app.doc.width, app.doc.height), (9, 3));
        assert!(!app.modified && app.path.is_none());
    }

    #[test]
    fn cancellation_before_and_after_encoding_preserves_destination_and_cleans_staging() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.png");
        let doc = Document::new(3, 2);
        let cancel = AtomicBool::new(false);
        write_png(&doc, &path, true, None, 1, &cancel).unwrap();
        let before = std::fs::read(&path).unwrap();
        cancel.store(true, Ordering::Relaxed);
        assert!(write_png(&doc, &path, false, None, 1, &cancel).is_err());
        cancel.store(false, Ordering::Relaxed);
        assert!(
            write_png_with_hook(&doc, &path, false, None, 1, &cancel, || cancel
                .store(true, Ordering::Relaxed))
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_export_and_wrong_destinations_preserve_project_and_existing_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = Dudel {
            doc: Document::new(3, 2),
            ..Default::default()
        };
        for name in ["source.dudel", "source.clip", "renamed.png"] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"DUDL source bytes").unwrap();
            app.export_to(path.clone(), false);
            assert!(app.export_job.is_none() && app.queued_export.is_none());
            assert_eq!(std::fs::read(path).unwrap(), b"DUDL source bytes");
        }
        app.export_to(dir.path().join("missing").join("image.png"), false);
        finish_export(&mut app);
        assert!(app.status.starts_with("Export failed:"));
        assert!(!app.modified && app.path.is_none() && !app.history.can_undo());
    }

    #[test]
    fn queued_cancellation_consumes_its_ticket_without_writing_and_close_waits_for_worker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("canceled.png");
        let (mut app, _) = queued_taper();
        app.export_to(path.clone(), true);
        app.cancel_export();
        finish_export(&mut app);
        assert!(!path.exists());
        assert!(!app.status.contains("Unrecognized"));

        // PSD export goes through the same queue and never replaces a file
        // that is not a PSD.
        let psd = dir.path().join("painting.psd");
        let (mut app, expected) = queued_taper();
        std::fs::write(&psd, b"not a psd").unwrap();
        app.export_psd_to(psd.clone(), crate::psd_export::Effects::Editable);
        assert!(app.status.contains("not a PSD"), "{}", app.status);
        std::fs::remove_file(&psd).unwrap();
        app.export_psd_to(psd.clone(), crate::psd_export::Effects::Editable);
        assert!(app.queued_export.is_some());
        finish_export(&mut app);
        assert!(app.status.starts_with("PSD exported"), "{}", app.status);
        let back = crate::psd_import::import(&psd, &|| false).unwrap().document;
        assert_eq!(back.composite(), expected.composite());

        // A .psb filename makes it Photoshop's large document format.
        let large = dir.path().join("painting.psb");
        app.export_psd_to(large.clone(), crate::psd_export::Effects::Editable);
        finish_export(&mut app);
        assert!(app.status.starts_with("PSB exported"), "{}", app.status);
        assert_eq!(&std::fs::read(&large).unwrap()[..6], b"8BPS\0\x02");
        let back = crate::psd_import::import(&large, &|| false)
            .unwrap()
            .document;
        assert_eq!(back.composite(), expected.composite());

        // So does Aseprite export.
        let sprite = dir.path().join("painting.aseprite");
        let (mut app, expected) = queued_taper();
        std::fs::write(&sprite, b"not a sprite").unwrap();
        app.export_aseprite_to(sprite.clone());
        assert!(app.status.contains("not an Aseprite"), "{}", app.status);
        std::fs::remove_file(&sprite).unwrap();
        app.export_aseprite_to(dir.path().join("painting.png"));
        assert!(app.status.contains(".aseprite"), "{}", app.status);
        app.export_aseprite_to(sprite.clone());
        assert!(app.queued_export.is_some());
        finish_export(&mut app);
        assert!(
            app.status.starts_with("Aseprite sprite exported"),
            "{}",
            app.status
        );
        let back = crate::aseprite::import(&sprite, &|| false)
            .unwrap()
            .document;
        assert_eq!(back.composite(), expected.composite());
        // Writing over an earlier export is fine.
        app.export_aseprite_to(sprite.clone());
        assert!(!app.status.starts_with("Export failed"), "{}", app.status);
        finish_export(&mut app);

        // A controlled live worker establishes that close waits rather than
        // detaching an in-flight export at application shutdown.
        let (send, receive) = std::sync::mpsc::channel();
        app.export_job = Some(ExportJob {
            worker: SourceWorker::spawn(app.doc.clone(), move |_| {
                receive.recv().unwrap();
                Ok(())
            }),
            path,
            cancel: Arc::new(AtomicBool::new(false)),
            raster_bytes: 0,
            label: "PNG",
            note: String::new(),
        });
        app.close_ready = true;
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| app.close_viewport_if_ready(ctx));
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        send.send(()).unwrap();
        finish_export(&mut app);
        let output = ctx.run(Default::default(), |ctx| app.close_viewport_if_ready(ctx));
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
    }
}
