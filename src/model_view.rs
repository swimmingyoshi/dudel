//! The 3D model window: a model to draw from, a live preview of the canvas
//! as its texture, its texture layout over the canvas, and its view as a
//! layer or a perspective ruler. Models are loaded and drawn by the engine
//! (`mesh`, `mesh_render`) on background workers; nothing here waits for one.
use crate::{
    Dudel,
    background::{self, Handle},
    clipboard::Raster,
    document::Document,
    egui,
    mesh::{self, Mesh, Texture},
    mesh_render::{self, Camera, Look, Paint, Shading},
    rulers::Ruler,
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// Longest side of the picture in the window, in pixels.
const MAX_PICTURE: f32 = 1600.0;
/// Longest side of the canvas as a texture while painting, and when idle.
const QUICK: usize = 512;
const FINE: usize = 2048;
/// The canvas counts as being painted for this long after a change.
const SETTLE: Duration = Duration::from_millis(350);
/// Least time between textures while painting, so dabs keep the cores.
const INTERVAL: Duration = Duration::from_millis(90);
/// More layout lines than this are drawn once as a picture instead.
const MAX_LINES: usize = 3000;
/// The layout's color until one is chosen, and the quick choices.
const LAYOUT_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 143, 191, 190);
const LAYOUT_COLORS: [(&str, [u8; 3]); 5] = [
    ("Blue", [0, 190, 255]),
    ("Magenta", [255, 40, 200]),
    ("Yellow", [255, 220, 0]),
    ("Black", [0, 0, 0]),
    ("White", [255, 255, 255]),
];

/// What dragging on the model does.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Drag {
    #[default]
    Turn,
    Move,
    Light,
    /// Paints the canvas where the pen is on the model.
    Paint,
}

/// Which texture is shown: the canvas's change count and sampling step.
type TextureKey = (u64, usize);

#[derive(Clone, Copy, PartialEq)]
struct ViewKey {
    camera: Camera,
    shading: Shading,
    light: [f32; 2],
    sharp: bool,
    clay: bool,
    /// The material dimmed around, while its folder is being painted.
    focus: Option<u16>,
    /// The canvas as a texture, on this material or on all.
    paint: Option<(TextureKey, Option<u16>)>,
    /// Where the texture layout lies on the canvas.
    placement: mesh_render::Placement,
    size: [usize; 2],
    samples: usize,
}

struct Drawn {
    key: ViewKey,
    rgba: Vec<u8>,
    texture: Option<(TextureKey, Arc<Painted>)>,
}

/// The canvas as the model's textures: one for every part, and one for each
/// part with a folder of its own.
struct Painted {
    base: Arc<Texture>,
    parts: Vec<(u16, Arc<Texture>)>,
}

/// A material's name for its folder: its own, or its number.
fn part_name(mesh: &Mesh, material: u16) -> String {
    let name = mesh.materials[material as usize].name.trim();
    if name.is_empty() {
        format!("Part {}", material + 1)
    } else {
        name.to_string()
    }
}

/// Each material with a folder of its name, and the folder's index; the
/// topmost folder when several share it.
fn part_folders(doc: &Document, mesh: &Mesh) -> Vec<(u16, usize)> {
    (0..mesh.materials.len() as u16)
        .filter_map(|material| {
            let name = part_name(mesh, material);
            doc.layers
                .iter()
                .rposition(|l| l.folder && l.name.trim().eq_ignore_ascii_case(&name))
                .map(|index| (material, index))
        })
        .collect()
}

/// The folders in `links`, each once.
fn folders(links: &[(u16, usize)]) -> Vec<usize> {
    let mut folders: Vec<usize> = links.iter().map(|(_, folder)| *folder).collect();
    folders.sort_unstable();
    folders.dedup();
    folders
}

type Edges = Vec<[[f32; 2]; 2]>;
type LayoutKey = (Option<u16>, [usize; 2]);

struct Layout {
    key: LayoutKey,
    edges: Edges,
    /// The lines as a picture, when there are too many to draw each time.
    picture: Option<([usize; 2], Vec<u8>)>,
    texture: Option<egui::TextureHandle>,
}

struct Model {
    name: String,
    mesh: Arc<Mesh>,
}

#[derive(Default)]
pub(crate) struct ModelView {
    pub open: bool,
    model: Option<Model>,
    camera: Camera,
    look: Look,
    drag: Drag,
    /// Show the canvas as the model's texture.
    paint: bool,
    /// Keep whole pixels; by the canvas size until chosen.
    sharp: Option<bool>,
    show_layout: bool,
    /// The layout lines' color, when chosen.
    layout_color: Option<egui::Color32>,
    /// Keep a perspective ruler matched to the view.
    follow_ruler: bool,
    /// Counts canvas changes, for the texture.
    stamp: u64,
    changed: Option<Instant>,
    textured: Option<Instant>,
    texture: Option<(TextureKey, Arc<Painted>)>,
    picture: Option<(ViewKey, egui::TextureHandle)>,
    /// Materials with folders of their own, and what they were made from.
    links: Vec<(u16, usize)>,
    links_hash: u64,
    /// The material whose folder holds the active layer.
    focus: Option<u16>,
    /// Do not dim the other parts while one is painted.
    no_highlight: bool,
    load: Option<(String, Handle<Result<Mesh, String>>)>,
    draw: Option<Handle<Result<Drawn, String>>>,
    layout: Option<Layout>,
    layout_job: Option<Handle<Layout>>,
    place: Option<Handle<Result<Placed, String>>>,
    /// The placing under way is a shading guide, not the model.
    placing_guide: bool,
    /// Offer Place shading guide (Settings › Optional features).
    shading_guides: bool,
    ruler: Option<Ruler>,
    error: Option<String>,
    /// Screenshots wait for the workers.
    wait: bool,
    /// Where the texture layout lies on the canvas.
    pub(crate) placement: mesh_render::Placement,
    /// Pen input on the canvas moves and scales the layout.
    pub(crate) arranging: bool,
    pub(crate) arrange: Option<crate::model_paint::ArrangeDrag>,
    /// A stroke painted from the model is under way.
    pub(crate) model_stroke: bool,
    /// Its last point on the canvas and the part it was on.
    pub(crate) model_last: Option<([f32; 2], u16)>,
    /// Where the picture was last shown, on screen.
    picture_rect: Option<egui::Rect>,
}

/// The model as it goes onto a layer, cut to its bounds.
struct Placed {
    raster: Raster,
    center: [f32; 2],
    /// The canvas it was drawn for.
    canvas: [usize; 2],
}

/// Darkest a shadow is on the guide.
const GUIDE_SHADOW: f32 = 0.55;

/// Turns a two-tone clay picture (straight alpha) into a shading guide: the
/// lightest tone see-through, darker tones a translucent dark in proportion,
/// so the layer can lie over flat colors and show where shadow falls.
fn shadows_only(rgba: &mut [u8]) {
    let value =
        |p: &[u8]| (u32::from(p[0]) * 2 + u32::from(p[1]) * 5 + u32::from(p[2])) as f32 / 8.0;
    let lit = rgba
        .chunks_exact(4)
        .filter(|p| p[3] > 0)
        .map(value)
        .fold(0.0_f32, f32::max);
    if lit <= 0.0 {
        return;
    }
    for p in rgba.chunks_exact_mut(4) {
        let coverage = f32::from(p[3]) / 255.0;
        let shade = (1.0 - value(p) / lit).clamp(0.0, 1.0);
        // Faint differences inside the lit tone stay clear.
        let shade = if shade < 0.08 { 0.0 } else { shade };
        let alpha = (coverage * (shade * 2.0).min(1.0) * GUIDE_SHADOW * 255.0).round();
        p.copy_from_slice(&[24, 20, 40, alpha as u8]);
    }
}

fn joined<T>(result: std::thread::Result<Result<T, String>>) -> Result<T, String> {
    result.unwrap_or_else(|_| Err("The task stopped unexpectedly".into()))
}

/// The sampling step that brings a canvas within `most` pixels a side.
fn step(canvas: [usize; 2], most: usize) -> usize {
    canvas[0].max(canvas[1]).div_ceil(most).max(1)
}

/// Draw the model, after making the canvas into a texture when asked.
fn draw(
    mesh: &Mesh,
    key: ViewKey,
    canvas: Option<(Document, Vec<(u16, usize)>)>,
    mut texture: Option<(TextureKey, Arc<Painted>)>,
) -> Result<Drawn, String> {
    if let (Some((doc, links)), Some((wanted, _))) = (canvas, key.paint) {
        // The canvas without these folders.
        let without = |hidden: &[usize]| -> Result<Arc<Texture>, String> {
            let mut doc = doc.clone();
            for &index in hidden {
                if let Some(layer) = doc.layers.get_mut(index) {
                    layer.visible = false;
                }
            }
            let (rgba, size) = doc.composite_reduced(wanted.1, false, || Ok(()))?;
            let made = Texture::new(size, rgba).ok_or("The canvas could not be shown")?;
            Ok(Arc::new(made))
        };
        // Every part wears the layers outside the parts' folders; a part
        // with a folder wears its own folder too, and no other.
        let all = folders(&links);
        let base = without(&all)?;
        let mut parts = Vec::new();
        for &folder in &all {
            let others: Vec<usize> = all.iter().copied().filter(|f| *f != folder).collect();
            let worn = without(&others)?;
            for (material, _) in links.iter().filter(|(_, f)| *f == folder) {
                parts.push((*material, worn.clone()));
            }
        }
        texture = Some((wanted, Arc::new(Painted { base, parts })));
    }
    let look = Look {
        shading: key.shading,
        light: key.light,
        sharp: key.sharp,
        clay: key.clay,
        focus: key.focus,
        paint: key.paint.and_then(|(_, material)| {
            let (_, painted) = texture.as_ref()?;
            Some(Paint {
                placement: key.placement,
                texture: painted.base.clone(),
                material,
                parts: painted.parts.clone(),
            })
        }),
    };
    let rgba = mesh_render::render(mesh, &key.camera, &look, key.size, key.samples, &|| Ok(()))?;
    Ok(Drawn { key, rgba, texture })
}

/// Cut a picture to what is not transparent; None when nothing is.
fn cut(rgba: &[u8], size: [usize; 2]) -> Option<Placed> {
    let (mut low, mut high) = (size, [0, 0]);
    for (at, pixel) in rgba.chunks_exact(4).enumerate() {
        if pixel[3] > 0 {
            let at = [at % size[0], at / size[0]];
            for axis in 0..2 {
                low[axis] = low[axis].min(at[axis]);
                high[axis] = high[axis].max(at[axis] + 1);
            }
        }
    }
    if high == [0, 0] {
        return None;
    }
    let (width, height) = (high[0] - low[0], high[1] - low[1]);
    let mut out = Vec::with_capacity(width * height * 4);
    for y in low[1]..high[1] {
        let row = (y * size[0] + low[0]) * 4;
        out.extend_from_slice(&rgba[row..row + width * 4]);
    }
    Some(Placed {
        raster: Raster {
            width,
            height,
            rgba: out,
        },
        center: [0, 1].map(|i| (low[i] + high[i]) as f32 / 2.0),
        canvas: size,
    })
}

fn make_layout(mesh: &Mesh, key: LayoutKey) -> Layout {
    let edges = mesh.uv_edges(key.0);
    let picture = (edges.len() > MAX_LINES).then(|| {
        let step = step(key.1, FINE);
        let size = key.1.map(|side| side.div_ceil(step).max(1));
        // White, tinted to the chosen color when drawn.
        (size, mesh_render::draw_layout(&edges, size, [255; 4]))
    });
    Layout {
        key,
        edges: if picture.is_some() { Vec::new() } else { edges },
        picture,
        texture: None,
    }
}

impl ModelView {
    pub(crate) fn visit_textures(&self, mut visit: impl FnMut(&egui::TextureHandle)) {
        if let Some((_, texture)) = &self.picture {
            visit(texture);
        }
        if let Some(texture) = self.layout.as_ref().and_then(|l| l.texture.as_ref()) {
            visit(texture);
        }
    }
    /// The canvas changed: a texture of it is out of date.
    pub(crate) fn note_damage(&mut self, full: bool, damage: &crate::render_region::Damage) {
        if full || !damage.is_empty() {
            self.stamp = self.stamp.wrapping_add(1);
            self.changed = Some(Instant::now());
        }
    }
    fn show(&mut self, name: String, mesh: Mesh) {
        *self = Self {
            open: true,
            paint: self.paint && mesh.has_uv,
            show_layout: self.show_layout && mesh.has_uv,
            look: Look {
                paint: None,
                ..self.look.clone()
            },
            sharp: self.sharp,
            stamp: self.stamp,
            ruler: self.ruler,
            wait: self.wait,
            model: Some(Model {
                name,
                mesh: Arc::new(mesh),
            }),
            ..Self::default()
        };
    }
    fn sharp(&self, canvas: [usize; 2]) -> bool {
        self.sharp.unwrap_or(canvas[0].max(canvas[1]) <= 256)
    }
    /// Changes to the canvas or to which folders belong to which parts.
    fn texture_stamp(&self) -> u64 {
        self.stamp ^ self.links_hash.rotate_left(17)
    }
    /// Longest side of the textures when idle: smaller as there are more,
    /// so they take about the memory one would.
    fn fine(&self) -> usize {
        let textures = folders(&self.links).len() + 1;
        ((FINE as f32 / (textures as f32).sqrt()) as usize).max(QUICK)
    }
    fn focus(&self) -> Option<u16> {
        self.focus.filter(|_| !self.no_highlight)
    }
    fn key(&self, canvas: [usize; 2], size: [usize; 2], moving: bool) -> ViewKey {
        let busy = self.changed.is_some_and(|at| at.elapsed() < SETTLE);
        let paint = self.paint.then(|| {
            let side = if busy { QUICK } else { self.fine() };
            let wanted = (self.texture_stamp(), step(canvas, side));
            let recent = self.textured.is_some_and(|at| at.elapsed() < INTERVAL);
            let shown = match &self.texture {
                Some((shown, _)) if recent || (shown.0 == wanted.0 && shown.1 <= wanted.1) => {
                    *shown
                }
                _ => wanted,
            };
            (shown, None)
        });
        ViewKey {
            camera: self.camera,
            shading: self.look.shading,
            light: self.look.light,
            sharp: self.sharp(canvas),
            clay: self.look.clay,
            focus: self.focus(),
            paint,
            placement: self.placement,
            size,
            samples: if moving || (busy && self.paint) { 1 } else { 2 },
        }
    }
}

/// Width of the controls beside the picture.
const PANEL: f32 = 340.0;

/// What the window asked for, done once it is closed over.
#[derive(Default)]
struct Asked {
    open: bool,
    place: bool,
    /// Place a shading guide from the light.
    guide: bool,
    ruler: Option<bool>,
    /// Paint this part, or the whole model.
    part: Option<Option<u16>>,
    /// Points painted on the model this frame.
    paint: Vec<crate::model_paint::ModelPoint>,
}

/// A model with parts that can each have a folder.
fn has_parts(mesh: &Mesh) -> bool {
    mesh.has_uv && mesh.materials.len() > 1
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).strong());
}

fn controls_ui(
    view: &mut ModelView,
    ui: &mut egui::Ui,
    mesh: &Mesh,
    canvas: [usize; 2],
    asked: &mut Asked,
) {
    heading(ui, "View");
    ui.horizontal_wrapped(|ui| {
        ui.label("Dragging");
        for (drag, label, hint) in [
            (Drag::Turn, "turns it", "Dragging on the picture turns the model around"),
            (Drag::Move, "moves it", "Dragging on the picture slides the model; the middle button always does"),
            (Drag::Light, "moves the light", "Dragging on the picture moves where the light comes from; the right button always does"),
        ] {
            ui.selectable_value(&mut view.drag, drag, label).on_hover_text(hint);
        }
        let can_paint = view.paint && mesh.has_uv;
        if ui
            .add_enabled(can_paint, egui::Button::selectable(view.drag == Drag::Paint, "paints it"))
            .on_hover_text("Dragging on the model paints the canvas there, with the brush in hand")
            .on_disabled_hover_text("Turn on Canvas on the model first")
            .clicked()
        {
            view.drag = Drag::Paint;
        }
        if !can_paint && view.drag == Drag::Paint {
            view.drag = Drag::Turn;
        }
    });
    ui.horizontal_wrapped(|ui| {
        let quarter = std::f32::consts::FRAC_PI_2;
        for (label, yaw, pitch) in [
            ("Front", 0.0, 0.0),
            ("Side", quarter, 0.0),
            ("Top", 0.0, 1.55),
        ] {
            if ui
                .button(label)
                .on_hover_text(format!("See the model from the {}", label.to_lowercase()))
                .clicked()
            {
                view.camera.yaw = yaw;
                view.camera.pitch = pitch;
            }
        }
        if ui
            .button("Reset")
            .on_hover_text("The view as it was at first")
            .clicked()
        {
            view.camera = Camera {
                flat: view.camera.flat,
                ..Camera::default()
            };
        }
    });
    // A slider for pens, which have no wheel.
    let mut near = 3.6 / view.camera.distance;
    let zoom = egui::Slider::new(&mut near, 0.1..=20.0).logarithmic(true);
    if ui.add(zoom.show_value(false).text("Zoom")).changed() {
        view.camera.distance = (3.6 / near).clamp(0.05, 40.0);
    }
    egui::CollapsingHeader::new("Perspective and shading").show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("model shading")
                .selected_text(view.look.shading.name())
                .show_ui(ui, |ui| {
                    for shading in Shading::ALL {
                        ui.selectable_value(&mut view.look.shading, shading, shading.name());
                    }
                });
            ui.checkbox(&mut view.look.clay, "Plain gray")
                .on_hover_text("Without the model's own colors and textures");
        });
        ui.checkbox(&mut view.camera.flat, "No perspective");
        if !view.camera.flat {
            let mut degrees = view.camera.field.to_degrees();
            let field = egui::Slider::new(&mut degrees, 10.0..=100.0)
                .integer()
                .suffix("°");
            if ui
                .add(field.text("Field of view"))
                .on_hover_text("Wide exaggerates perspective, narrow flattens it")
                .changed()
            {
                // The model keeps its size while the perspective changes.
                let field = degrees.to_radians();
                let ratio = (view.camera.field / 2.0).tan() / (field / 2.0).tan();
                view.camera.distance = (view.camera.distance * ratio).clamp(0.05, 40.0);
                view.camera.field = field;
            }
        }
    });

    heading(ui, "Texture");
    if !mesh.has_uv {
        ui.weak("This model has no texture coordinates, so the canvas cannot go on it.");
    }
    ui.add_enabled_ui(mesh.has_uv, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut view.paint, "Canvas on the model")
                .on_hover_text("The canvas as the model's texture, updated while you paint");
            if view.paint {
                let mut sharp = view.sharp(canvas);
                if ui.checkbox(&mut sharp, "Sharp pixels").changed() {
                    view.sharp = Some(sharp);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut view.show_layout, "Layout on the canvas")
                .on_hover_text(
                    "The model's UV layout as lines over the canvas; never part of the artwork",
                );
        });
        if view.show_layout {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
                ui.label("Lines");
                let current = view.layout_color.unwrap_or(LAYOUT_COLOR);
                for (name, [r, g, b]) in LAYOUT_COLORS {
                    let color = egui::Color32::from_rgba_unmultiplied(r, g, b, current.a());
                    let chosen = current == color;
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                    ui.painter().rect_filled(
                        rect.shrink(2.0),
                        3.0,
                        egui::Color32::from_rgb(r, g, b),
                    );
                    let outline = if chosen {
                        ui.visuals().selection.stroke
                    } else {
                        ui.visuals().widgets.inactive.bg_stroke
                    };
                    ui.painter().rect_stroke(
                        rect.shrink(1.0),
                        4.0,
                        outline,
                        egui::StrokeKind::Inside,
                    );
                    if response.on_hover_text(format!("{name} lines")).clicked() {
                        view.layout_color = Some(color);
                    }
                }
                let mut color = current;
                if ui
                    .color_edit_button_srgba(&mut color)
                    .on_hover_text("Any color and how strong the lines are")
                    .changed()
                {
                    view.layout_color = Some(color);
                }
            });
        }
        ui.label("Layout placement");
        crate::model_paint::placement_ui(ui, &mut view.placement, &mut view.arranging, canvas);
    });
    if has_parts(mesh) {
        parts_ui(view, ui, mesh, asked);
    }

    heading(ui, "Draw from it");
    ui.horizontal_wrapped(|ui| {
        asked.place = ui
            .add_enabled(view.place.is_none(), egui::Button::new("Place as layer"))
            .on_hover_text("Draws this view on a new layer, framed as here")
            .clicked();
        if view.shading_guides {
            asked.guide = ui
                .add_enabled(view.place.is_none(), egui::Button::new("Place shading guide"))
                .on_hover_text(
                    "A layer of the shadows this light casts on the model, as see-through                      dark over the lit parts, to paint light and shadow from",
                )
                .clicked();
        }
        let mut follow = view.follow_ruler;
        if ui
            .add_enabled(
                !view.camera.flat,
                egui::Checkbox::new(&mut follow, "Draw in its perspective"),
            )
            .on_hover_text(
                "A perspective ruler that matches this view while it is on, so lines \
                 you draw around the model (a floor, a room, a building) share its \
                 vanishing points. Turn it off to remove the ruler.",
            )
            .on_disabled_hover_text("Needs perspective: turn off No perspective")
            .changed()
        {
            asked.ruler = Some(follow);
        }
    });
}

/// Which part is being painted: the whole model, or one part alone in a
/// folder of its name.
fn parts_ui(view: &mut ModelView, ui: &mut egui::Ui, mesh: &Mesh, asked: &mut Asked) {
    heading(ui, "Painting");
    // Full-width rows, names at the left.
    let list = egui::Layout::top_down_justified(egui::Align::Min);
    ui.with_layout(list, |ui| {
        if ui
            .selectable_label(view.focus.is_none(), "Whole model")
            .on_hover_text("Layers outside the parts' folders paint every part")
            .clicked()
        {
            asked.part = Some(None);
        }
        for material in 0..mesh.materials.len() as u16 {
            let name = part_name(mesh, material);
            let linked = view.links.iter().any(|(m, _)| *m == material);
            let hint = if linked {
                format!("Selects the \"{name}\" folder in Layers: what is in it paints only this part")
            } else {
                format!(
                    "Makes a folder named \"{name}\" in Layers and selects it: what is in it paints only this part"
                )
            };
            let text = if linked {
                egui::RichText::new(name)
            } else {
                egui::RichText::new(format!("{name}  (no folder yet)"))
            };
            if ui
                .selectable_label(view.focus == Some(material), text)
                .on_hover_text(hint)
                .clicked()
            {
                asked.part = Some(Some(material));
            }
        }
    });
    let mut dim = !view.no_highlight;
    if ui
        .checkbox(&mut dim, "Dim the other parts")
        .on_hover_text("While one part is painted, the rest step back and only its layout is shown")
        .changed()
    {
        view.no_highlight = !dim;
    }
    ui.label(
        egui::RichText::new(
            "Or click a part on the model. Each part paints from a folder of its name.",
        )
        .small()
        .weak(),
    );
}

/// The model, in the canvas's shape within `area`: exactly what Place as
/// layer draws. Gives the picture's size in pixels, and whether it is moving.
fn picture_ui(
    view: &mut ModelView,
    ui: &mut egui::Ui,
    mesh: &Mesh,
    canvas: [usize; 2],
    area: egui::Vec2,
    asked: &mut Asked,
) -> ([usize; 2], bool) {
    let shape = egui::vec2(canvas[0] as f32, canvas[1] as f32);
    let fit = (area.x / shape.x).min(area.y / shape.y);
    let (whole, response) = ui.allocate_exact_size(area, egui::Sense::click_and_drag());
    let rect =
        egui::Rect::from_center_size(whole.center(), (shape * fit).max(egui::vec2(1.0, 1.0)));
    ui.painter()
        .rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    view.picture_rect = Some(rect);
    let pixels = rect.size() * ui.ctx().pixels_per_point();
    let scale = (MAX_PICTURE / pixels.max_elem()).min(1.0);
    let size = [pixels.x, pixels.y].map(|v| ((v * scale).round() as usize).max(1));
    if let Some((_, texture)) = &view.picture {
        let all = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), rect, all, egui::Color32::WHITE);
    }
    // Painting on the model: each pen position becomes the texture point
    // under it, on the canvas.
    let painting = view.drag == Drag::Paint && view.paint && mesh.has_uv;
    let primary = |r: &egui::Response| r.dragged_by(egui::PointerButton::Primary);
    if painting
        && (response.drag_started_by(egui::PointerButton::Primary)
            || primary(&response)
            || response.drag_stopped_by(egui::PointerButton::Primary)
            || response.clicked())
    {
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()));
        let size = [
            rect.width().max(1.0) as usize,
            rect.height().max(1.0) as usize,
        ];
        let hit = pointer.and_then(|p| {
            let at = p - rect.min;
            mesh_render::hit(mesh, &view.camera, size, [at.x, at.y])
        });
        let tap = response.clicked();
        asked.paint.push(crate::model_paint::ModelPoint {
            at: hit.map(|h| crate::model_paint::canvas_point(&view.placement, h.uv, canvas)),
            material: hit.map(|h| h.material),
            start: response.drag_started_by(egui::PointerButton::Primary) || tap,
            end: response.drag_stopped_by(egui::PointerButton::Primary) || tap,
        });
    }
    let by = response.drag_delta();
    if by != egui::Vec2::ZERO {
        let drag = if response.dragged_by(egui::PointerButton::Middle) {
            Drag::Move
        } else if response.dragged_by(egui::PointerButton::Secondary) {
            Drag::Light
        } else {
            view.drag
        };
        // Across the picture is half a turn.
        let turn = std::f32::consts::PI / rect.size().min_elem().max(1.0);
        match drag {
            Drag::Turn => view.camera.orbit([by.x * turn, by.y * turn]),
            Drag::Move => view.camera.pan(
                [by.x, by.y],
                [
                    rect.width().max(1.0) as usize,
                    rect.height().max(1.0) as usize,
                ],
            ),
            Drag::Light => {
                let [yaw, pitch] = &mut view.look.light;
                *yaw = (*yaw + by.x * turn).rem_euclid(std::f32::consts::TAU);
                *pitch = (*pitch - by.y * turn).clamp(-1.55, 1.55);
            }
            Drag::Paint => {}
        }
    }
    let parts = has_parts(mesh);
    // A click picks the part under it to paint.
    if parts
        && !painting
        && response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        let at = at - rect.min;
        let size = [
            rect.width().max(1.0) as usize,
            rect.height().max(1.0) as usize,
        ];
        if let Some(part) = mesh_render::pick(mesh, &view.camera, size, [at.x, at.y]) {
            asked.part = Some(Some(part));
        }
    }
    if response.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = (scroll * 0.004).exp() * pinch;
        if factor != 1.0 && factor.is_finite() && factor > 0.0 {
            view.camera.zoom(factor);
        }
    }
    let hint = if painting {
        "Paint on the model with the brush in hand\nMiddle button: move · right button: light · scroll or pinch: zoom"
    } else if parts {
        "Click a part to paint it\nMiddle button: move · right button: light · scroll or pinch: zoom"
    } else {
        "Middle button: move · right button: light · scroll or pinch: zoom"
    };
    ui.painter().text(
        rect.left_bottom() + egui::vec2(6.0, -6.0),
        egui::Align2::LEFT_BOTTOM,
        hint,
        egui::FontId::proportional(11.0),
        ui.visuals().weak_text_color(),
    );
    (size, response.dragged())
}

impl Dudel {
    pub(crate) fn open_model(&mut self, path: PathBuf) {
        self.model_view.open = true;
        let name = crate::image_paste::file_name(&path);
        self.model_view.error = None;
        self.model_view.load = Some((name, background::spawn(move || Mesh::load(&path))));
    }

    fn ask_for_model(&mut self) {
        let dialog = self.dialog_in(
            crate::locations::Kind::Projects,
            rfd::AsyncFileDialog::new().add_filter("3D models", &mesh::EXTENSIONS),
        );
        self.ask_open_file(dialog, |app, path| app.open_model(path));
    }

    /// Take over what the workers have finished.
    fn poll_model(&mut self, ctx: &egui::Context) {
        let view = &mut self.model_view;
        let wait = view.wait;
        if view
            .load
            .as_ref()
            .is_some_and(|(_, j)| wait || j.is_finished())
            && let Some((name, job)) = view.load.take()
        {
            match joined(job.join()) {
                Ok(mesh) => view.show(name, mesh),
                Err(error) => view.error = Some(error),
            }
        }
        if view.draw.as_ref().is_some_and(|j| wait || j.is_finished())
            && let Some(job) = view.draw.take()
        {
            match joined(job.join()) {
                Ok(drawn) => {
                    let image =
                        egui::ColorImage::from_rgba_unmultiplied(drawn.key.size, &drawn.rgba);
                    match &mut view.picture {
                        Some((key, texture)) => {
                            *key = drawn.key;
                            texture.set(image, egui::TextureOptions::LINEAR);
                        }
                        None => {
                            let options = egui::TextureOptions::LINEAR;
                            let texture = ctx.load_texture("3D model", image, options);
                            view.picture = Some((drawn.key, texture));
                        }
                    }
                    if drawn.texture.as_ref().map(|t| t.0) != view.texture.as_ref().map(|t| t.0) {
                        view.textured = Some(Instant::now());
                    }
                    view.texture = drawn.texture;
                }
                Err(error) => view.error = Some(error),
            }
        }
        if view
            .layout_job
            .as_ref()
            .is_some_and(|j| wait || j.is_finished())
            && let Some(job) = view.layout_job.take()
            && let Ok(mut layout) = job.join()
        {
            if let Some((size, rgba)) = layout.picture.take() {
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                let options = egui::TextureOptions::LINEAR;
                layout.texture = Some(ctx.load_texture("texture layout", image, options));
            }
            view.layout = Some(layout);
        }
        if view.place.as_ref().is_some_and(|j| wait || j.is_finished())
            && let Some(job) = view.place.take()
        {
            let name = view.model.as_ref().map(|m| m.name.clone());
            let name = name.unwrap_or_else(|| "3D model".into());
            let name = if std::mem::take(&mut view.placing_guide) {
                format!("Shading guide · {name}")
            } else {
                name
            };
            let placed = joined(job.join()).and_then(|placed| {
                if placed.canvas != [self.doc.width, self.doc.height] {
                    return Err("The canvas size changed; place the model again".into());
                }
                crate::image_paste::validate_incoming(&placed.raster)?;
                self.queue_paste_layer(
                    crate::clipboard::PasteSource::Raster(placed.raster, name),
                    Some(placed.center),
                )
            });
            if let Err(error) = placed {
                self.status = format!("3D model: {error}");
            }
        }
    }

    /// Start what is wanted and not being made yet.
    /// Which folders belong to which parts, and which part is being painted.
    fn update_part_folders(&mut self) {
        let Some(model) = &self.model_view.model else {
            return;
        };
        let links = part_folders(&self.doc, &model.mesh);
        let mut hasher = std::hash::DefaultHasher::new();
        for (material, folder) in &links {
            std::hash::Hash::hash(
                &(material, folder, self.doc.layers[*folder].id),
                &mut hasher,
            );
        }
        let mut at = (self.doc.active < self.doc.layers.len()).then_some(self.doc.active);
        let focus = loop {
            let Some(index) = at else { break None };
            if let Some((material, _)) = links.iter().find(|(_, folder)| *folder == index) {
                break Some(*material);
            }
            at = self.doc.parent(index);
        };
        let view = &mut self.model_view;
        view.links_hash = std::hash::Hasher::finish(&hasher);
        view.links = links;
        view.focus = focus;
    }

    /// Paint one part alone, in its folder (made when it has none), or the
    /// whole model, on the topmost layer outside the parts' folders.
    fn paint_part(&mut self, part: Option<u16>) {
        let Some(model) = &self.model_view.model else {
            return;
        };
        let mesh = model.mesh.clone();
        let links = part_folders(&self.doc, &mesh);
        let Some(part) = part else {
            let all = folders(&links);
            let outside = |index: usize| {
                let mut at = Some(index);
                while let Some(index) = at {
                    if all.contains(&index) {
                        return false;
                    }
                    at = self.doc.parent(index);
                }
                true
            };
            match (0..self.doc.layers.len())
                .rev()
                .find(|&i| !self.doc.layers[i].folder && outside(i))
            {
                Some(index) => {
                    self.select_layer_target(index);
                }
                None => self.status = "Every layer is in a part's folder".into(),
            }
            return;
        };
        if let Some((_, folder)) = links.iter().find(|(m, _)| *m == part) {
            self.select_layer_target(*folder);
            return;
        }
        if self.render_queue.busy() {
            self.status = "Wait for the canvas to finish, then pick the part again".into();
            return;
        }
        let name = part_name(&mesh, part);
        self.dispatch_document_edit(
            crate::document_edits::Edit::NewFolders(vec![name]),
            "Folder made for the part",
            "No folder made",
        );
    }

    fn pump_model(&mut self, ctx: &egui::Context, size: [usize; 2], moving: bool) {
        self.update_part_folders();
        let canvas = [self.doc.width, self.doc.height];
        let view = &mut self.model_view;
        let Some(model) = &view.model else {
            return;
        };
        let key = view.key(canvas, size, moving);
        let shown = view.picture.as_ref().map(|(key, _)| *key);
        if view.draw.is_none() && view.error.is_none() && shown != Some(key) {
            let mesh = model.mesh.clone();
            let texture = view.texture.clone();
            let fresh = key.paint.is_some_and(|(wanted, _)| {
                texture.as_ref().is_none_or(|(have, _)| *have != wanted)
            });
            let doc = fresh.then(|| (self.doc.clone(), view.links.clone()));
            let repaint = ctx.clone();
            view.draw = Some(background::spawn(move || {
                let drawn = draw(&mesh, key, doc, texture);
                repaint.request_repaint();
                drawn
            }));
        }
        // Painting leaves a quick texture: come back for the fine one.
        if view.paint && view.changed.is_some_and(|at| at.elapsed() < SETTLE) {
            ctx.request_repaint_after(INTERVAL);
        }
    }

    fn pump_layout(&mut self, ctx: &egui::Context) {
        let part = self.model_view.focus();
        let key = (part, [self.doc.width, self.doc.height]);
        let view = &mut self.model_view;
        if view.show_layout
            && view.layout_job.is_none()
            && view.layout.as_ref().is_none_or(|l| l.key != key)
            && let Some(model) = &view.model
        {
            let (mesh, repaint) = (model.mesh.clone(), ctx.clone());
            view.layout_job = Some(background::spawn(move || {
                let layout = make_layout(&mesh, key);
                repaint.request_repaint();
                layout
            }));
        }
    }

    /// The texture layout over the canvas.
    pub(crate) fn paint_model_layout(&self, painter: &egui::Painter, view: crate::view::View) {
        self.paint_model_arrange(painter, view);
        let model = &self.model_view;
        if !self.model_shown() || !model.show_layout {
            return;
        }
        let Some(layout) = &model.layout else {
            return;
        };
        let color = model.layout_color.unwrap_or(LAYOUT_COLOR);
        let size = [self.doc.width as f32, self.doc.height as f32];
        let placement = model.placement;
        let to_screen = |uv: [f32; 2]| {
            let at = placement.apply(uv);
            view.to_screen(egui::pos2(at[0] * size[0], at[1] * size[1]))
        };
        if let Some(texture) = &layout.texture {
            // The lines' picture spans the texture square, wherever it lies.
            let mut mesh = egui::Mesh::with_texture(texture.id());
            for uv in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: to_screen(uv),
                    uv: egui::pos2(uv[0], uv[1]),
                    color,
                });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3]);
            painter.add(egui::Shape::mesh(mesh));
            return;
        }
        let stroke = egui::Stroke::new(1.0_f32, color);
        let clip = painter.clip_rect();
        for edge in &layout.edges {
            let line = edge.map(to_screen);
            if egui::Rect::from_two_pos(line[0], line[1])
                .expand(1.0)
                .intersects(clip)
            {
                painter.line_segment(line, stroke);
            }
        }
    }

    /// Places the shadows the model's light casts, as a guide to paint from:
    /// the model drawn in plain clay with two tones, the lit tone see-through
    /// and the shadow a translucent dark.
    fn place_shading_guide(&mut self) {
        let canvas = [self.doc.width, self.doc.height];
        let view = &mut self.model_view;
        let Some(model) = &view.model else {
            return;
        };
        let mesh = model.mesh.clone();
        let mut key = view.key(canvas, canvas, false);
        key.samples = if canvas[0] * canvas[1] <= 40_000_000 {
            2
        } else {
            1
        };
        key.shading = Shading::Toon;
        key.clay = true;
        key.paint = None;
        key.focus = None;
        view.placing_guide = true;
        view.place = Some(background::spawn(move || {
            let mut drawn = draw(&mesh, key, None, None)?;
            shadows_only(&mut drawn.rgba);
            cut(&drawn.rgba, canvas).ok_or_else(|| "The model is out of view".into())
        }));
        self.status = "Drawing the shading guide…".into();
    }

    fn place_model(&mut self) {
        let canvas = [self.doc.width, self.doc.height];
        let view = &mut self.model_view;
        let Some(model) = &view.model else {
            return;
        };
        let mesh = model.mesh.clone();
        let mut key = view.key(canvas, canvas, false);
        // Twice the samples costs four times the memory on a huge canvas.
        key.samples = if canvas[0] * canvas[1] <= 40_000_000 {
            2
        } else {
            1
        };
        if let Some((wanted, _)) = &mut key.paint {
            *wanted = (view.texture_stamp(), step(canvas, view.fine()));
        }
        // Placed as it looks, without one part dimmed.
        key.focus = None;
        let doc = key.paint.map(|_| (self.doc.clone(), view.links.clone()));
        view.place = Some(background::spawn(move || {
            let drawn = draw(&mesh, key, doc, None)?;
            cut(&drawn.rgba, canvas).ok_or_else(|| "The model is out of view".into())
        }));
        self.status = "Drawing the model…".into();
    }

    /// Where the ruler made from the model is, while it is unchanged.
    fn model_ruler_index(&self) -> Option<usize> {
        let last = self.model_view.ruler?;
        self.rulers.iter().position(|r| *r == last)
    }

    /// Turns the ruler that follows the model's view on or off.
    fn set_model_ruler(&mut self, on: bool) {
        if on {
            if self.rulers.len() >= crate::rulers::MAX_RULERS {
                self.status = format!("At most {} rulers", crate::rulers::MAX_RULERS);
                return;
            }
            self.model_view.follow_ruler = true;
            self.model_view.ruler = None;
            self.follow_model_ruler();
            if self.model_view.ruler.is_some() {
                self.snapping = true;
                self.status = "Strokes now follow the model's perspective".into();
            }
        } else {
            if let Some(index) = self.model_ruler_index() {
                self.remove_ruler(index);
            }
            self.model_view.follow_ruler = false;
            self.model_view.ruler = None;
            self.status = "Perspective ruler removed".into();
        }
    }

    /// Keeps the model's ruler matched to its view while it follows it.
    fn follow_model_ruler(&mut self) {
        if !self.model_view.follow_ruler {
            return;
        }
        let made = self.model_view.ruler.is_some();
        let index = self.model_ruler_index();
        if made && index.is_none() {
            // Moved by hand or removed: it is the artist's ruler now.
            self.model_view.follow_ruler = false;
            self.model_view.ruler = None;
            return;
        }
        let Some(ruler) = self
            .model_view
            .camera
            .ruler([self.doc.width, self.doc.height])
            .filter(Ruler::usable)
        else {
            if !made {
                self.model_view.follow_ruler = false;
                self.status = "This view has no vanishing points".into();
            }
            return;
        };
        match index {
            Some(index) if self.rulers[index] != ruler => self.rulers[index] = ruler,
            Some(_) => return,
            None => self.push_ruler(ruler),
        }
        self.model_view.ruler = Some(ruler);
    }

    pub(crate) fn model_view_ui(&mut self, ctx: &egui::Context) {
        self.poll_model(ctx);
        // With palettes, the 3D model is one of them.
        if self.docked() {
            if std::mem::take(&mut self.model_view.open) {
                self.show_palette(crate::dock::Palette::Model);
            }
            return;
        }
        if !self.model_view.open {
            return;
        }
        let mut open = true;
        egui::Window::new("3D model")
            .open(&mut open)
            .default_width(780.0)
            .default_height(560.0)
            .min_width(300.0)
            .show(ctx, |ui| self.model_view_contents(ctx, ui));
        self.model_view.open = open;
    }

    /// The 3D model window's or palette's contents, and what they asked for.
    pub(crate) fn model_view_contents(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.model_view.shading_guides = self.extras.shading_guide;
        let mut asked = Asked::default();
        let canvas = [self.doc.width, self.doc.height];
        let mut picture = None;
        (|| {
            {
                let view = &mut self.model_view;
                ui.horizontal_wrapped(|ui| {
                    asked.open = ui
                        .button("Open model…")
                        .on_hover_text("A .glb or .obj file")
                        .clicked();
                    if let Some((name, _)) = &view.load {
                        ui.spinner();
                        ui.label(format!("Opening {name}…"));
                    } else if let Some(model) = &view.model {
                        ui.add(egui::Label::new(&model.name).truncate());
                    }
                });
                if let Some(error) = &view.error {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
                let Some(model) = &view.model else {
                    ui.add_space(4.0);
                    ui.label("Open a 3D model to draw from it, or to see this canvas on it as its texture while you paint.");
                    ui.weak("Models stay separate from the project. You can also drop a .glb or .obj file on the window.");
                    return;
                };
                let mesh = model.mesh.clone();
                // The picture beside the controls when there is room, else
                // below them.
                let wide = ui.available_width() >= PANEL + 220.0;
                if wide {
                    let height = ui.available_height().max(240.0);
                    ui.horizontal_top(|ui| {
                        let across = ui.available_width() - PANEL - ui.spacing().item_spacing.x;
                        picture = Some(picture_ui(
                            view,
                            ui,
                            &mesh,
                            canvas,
                            egui::vec2(across, height),
                            &mut asked,
                        ));
                        ui.vertical(|ui| {
                            ui.set_width(PANEL);
                            egui::ScrollArea::vertical()
                                .max_height(height)
                                .auto_shrink([false, true])
                                .show(ui, |ui| controls_ui(view, ui, &mesh, canvas, &mut asked));
                        });
                    });
                } else {
                    controls_ui(view, ui, &mesh, canvas, &mut asked);
                    let area = ui.available_size().max(egui::vec2(120.0, 160.0));
                    picture = Some(picture_ui(view, ui, &mesh, canvas, area, &mut asked));
                }
            }
        })();
        if let Some((size, moving)) = picture {
            self.pump_model(ctx, size, moving);
            self.pump_layout(ctx);
        }
        if asked.open {
            self.ask_for_model();
        }
        if asked.place {
            self.place_model();
        }
        if asked.guide && self.extras.shading_guide {
            self.place_shading_guide();
        }
        if let Some(part) = asked.part {
            self.paint_part(part);
        }
        if let Some(on) = asked.ruler {
            self.set_model_ruler(on);
        } else {
            self.follow_model_ruler();
        }
        if !asked.paint.is_empty() {
            self.model_paint(std::mem::take(&mut asked.paint));
        }
    }

    /// A ball in two parts wearing the canvas, for screenshots.
    /// The model fixture with its layout placed on part of the canvas, being
    /// arranged, and the picture ready to paint on.
    pub(crate) fn model_arrange_capture_fixture(&mut self) {
        self.model_capture_fixture();
        self.model_view.show_layout = true;
        self.model_view.placement = mesh_render::Placement {
            offset: [0.3, 0.2],
            scale: [0.55, 0.55],
            turns: 1,
            mirror: false,
        };
        self.model_view.arranging = true;
        self.model_view.drag = Drag::Paint;
    }

    /// The model fixture with a shading guide placed from it.
    pub(crate) fn shading_guide_capture_fixture(&mut self) {
        self.model_capture_fixture();
        self.place_shading_guide();
    }

    pub(crate) fn model_capture_fixture(&mut self) {
        self.model_view.wait = true;
        let mut ball = mesh::sphere(24);
        ball.materials[0].name = "Body".into();
        ball.materials.push(mesh::Material::plain("Band"));
        for (index, triangle) in ball.triangles.clone().iter().enumerate() {
            if ball.vertices[triangle[0] as usize].at[1].abs() < 0.25 {
                ball.material[index] = 1;
            }
        }
        self.model_view.show("ball.glb".into(), ball);
        // Something painted to wear: bands of color with a checker, as a
        // texture painted on the canvas would be.
        let (width, height) = (self.doc.width, self.doc.height);
        let bands = [
            [236, 112, 84],
            [250, 214, 120],
            [86, 170, 150],
            [70, 104, 180],
            [150, 96, 170],
        ];
        {
            let mut writer = self.doc.layers[self.doc.active].pixels.writer();
            for y in 0..height {
                for x in 0..width {
                    let [r, g, b] = bands[y * bands.len() / height.max(1)];
                    let shade = if (x * 16 / width.max(1) + y * 8 / height.max(1)) % 2 == 0 {
                        1.0
                    } else {
                        0.82
                    };
                    let c = [r, g, b].map(|v| (v as f32 * shade) as u8);
                    writer
                        .rgba_mut(y * width + x)
                        .copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
        self.changed();
        self.model_view.note_damage(true, &Default::default());
        self.model_view.paint = true;
        self.model_view.show_layout = true;
        self.model_view.layout_color =
            Some(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 120));
        self.model_view.camera.yaw = std::f32::consts::PI;
        self.set_model_ruler(true);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shading_guide_keeps_shadow_and_clears_light() {
        // Lit clay, shadowed clay, and empty canvas.
        let mut rgba = vec![205, 205, 205, 255, 90, 90, 90, 255, 0, 0, 0, 0];
        super::shadows_only(&mut rgba);
        assert_eq!(rgba[3], 0, "lit is see-through");
        assert!(rgba[7] > 100, "shadow is dark: {}", rgba[7]);
        assert_eq!(rgba[11], 0, "nothing where there is no model");
    }

    use super::*;

    fn frame(app: &mut Dudel, ctx: &egui::Context) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            crate::workspace::theme(ctx);
            app.model_view_ui(ctx);
        });
    }

    fn frame_with(app: &mut Dudel, ctx: &egui::Context, events: Vec<egui::Event>, time: f64) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            crate::workspace::theme(ctx);
            app.model_view_ui(ctx);
        });
    }

    #[test]
    fn dragging_on_the_model_paints_the_canvas_where_the_texture_point_is() {
        let mut app = with_ball();
        app.doc = Document::new(256, 256);
        app.model_view.open = true;
        app.model_view.paint = true;
        app.model_view.drag = Drag::Paint;
        app.color = [20, 120, 220];
        app.brush.size = 6.0;
        let ctx = egui::Context::default();
        let mut time = 0.0;
        for _ in 0..6 {
            time += 0.05;
            frame_with(&mut app, &ctx, vec![], time);
        }
        let rect = app.model_view.picture_rect.expect("the picture is shown");
        let center = rect.center();
        // Where the middle of the picture lands on the canvas.
        let mesh = app.model_view.model.as_ref().unwrap().mesh.clone();
        let size = [rect.width() as usize, rect.height() as usize];
        let middle = mesh_render::hit(
            &mesh,
            &app.model_view.camera,
            size,
            [rect.width() / 2.0, rect.height() / 2.0],
        )
        .expect("the ball fills the middle");
        let target =
            crate::model_paint::canvas_point(&app.model_view.placement, middle.uv, [256, 256]);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut events = vec![vec![
            egui::Event::PointerMoved(center),
            button(center, true),
        ]];
        for step in 1..=6 {
            events.push(vec![egui::Event::PointerMoved(
                center + egui::vec2(step as f32 * 2.0, 0.0),
            )]);
        }
        events.push(vec![button(center + egui::vec2(12.0, 0.0), false)]);
        for frame_events in events {
            time += 0.05;
            frame_with(&mut app, &ctx, frame_events, time);
        }
        crate::workflow_tests::finish_jobs(&mut app);
        assert!(
            !app.model_view.model_stroke && !app.stroking,
            "the stroke ended"
        );
        let at = |app: &Dudel, x: f32, y: f32| {
            let layer = &app.doc.layers[app.doc.active];
            let index = y as usize * 256 + x as usize;
            layer.pixels.rgba(index)
        };
        let painted = at(&app, target[0], target[1]);
        assert!(
            painted[3] > 0,
            "paint under the pen: {painted:?} at {target:?}"
        );
        assert!(painted[2] > painted[0], "in the brush's color: {painted:?}");
        // Far from the stroke, nothing.
        let far = [(target[0] + 128.0) % 256.0, (target[1] + 128.0) % 256.0];
        assert_eq!(at(&app, far[0], far[1])[3], 0);
        // One stroke, one undo step.
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        assert_eq!(at(&app, target[0], target[1])[3], 0);
        assert!(!app.history.can_undo());
    }

    #[test]
    fn a_seam_or_leaving_the_model_breaks_the_line_instead_of_crossing_the_canvas() {
        use crate::model_paint::ModelPoint;
        let mut app = Dudel {
            doc: Document::new(256, 256),
            ..Default::default()
        };
        app.brush.size = 4.0;
        let point = |x: f32, start: bool, end: bool| ModelPoint {
            at: Some([x, 128.0]),
            material: Some(0),
            start,
            end,
        };
        // Two short runs at either side of the canvas, joined on the model
        // across a seam: the gap between them stays bare.
        app.model_paint(vec![
            point(10.0, true, false),
            point(20.0, false, false),
            point(236.0, false, false),
            point(246.0, false, true),
        ]);
        crate::workflow_tests::finish_jobs(&mut app);
        let alpha =
            |app: &Dudel, x: usize| app.doc.layers[app.doc.active].pixels.rgba(128 * 256 + x)[3];
        assert!(alpha(&app, 15) > 0 && alpha(&app, 240) > 0);
        assert_eq!(alpha(&app, 128), 0, "no line across the canvas");
        // Off the model, the pen lifts until it comes back.
        let mut app = Dudel {
            doc: Document::new(256, 256),
            ..Default::default()
        };
        app.brush.size = 4.0;
        app.model_paint(vec![
            point(10.0, true, false),
            point(30.0, false, false),
            ModelPoint {
                at: None,
                material: None,
                start: false,
                end: false,
            },
            point(90.0, false, false),
            point(100.0, false, true),
        ]);
        crate::workflow_tests::finish_jobs(&mut app);
        assert!(alpha(&app, 20) > 0 && alpha(&app, 95) > 0);
        assert_eq!(alpha(&app, 60), 0, "lifted while off the model");
        assert!(app.history.can_undo());
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        assert!(!app.history.can_undo(), "one stroke, one undo step");
    }

    fn with_ball() -> Dudel {
        let mut app = Dudel::default();
        app.model_view.wait = true;
        app.model_view.show("ball.glb".into(), mesh::sphere(12));
        app
    }

    #[test]
    fn the_canvas_shows_on_the_model_and_follows_changes() {
        let mut app = with_ball();
        app.doc = Document::new(64, 64);
        app.model_view.paint = true;
        app.model_view.look.shading = Shading::Colors;
        let ctx = egui::Context::default();
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        let shown = |app: &Dudel| {
            let (_, texture) = app.model_view.texture.as_ref().unwrap();
            texture.base.size()
        };
        assert_eq!(shown(&app), [64, 64]);
        let before = app.model_view.texture.clone().unwrap();
        assert!(app.model_view.sharp([64, 64]), "small canvases stay sharp");
        // Paint, and let the change through.
        {
            let mut pixels = app.doc.layers[0].pixels.writer();
            for index in 0..64 * 64 {
                pixels.rgba_mut(index).copy_from_slice(&[200, 10, 10, 255]);
            }
        }
        app.model_view.note_damage(true, &Default::default());
        app.model_view.changed = Some(Instant::now() - SETTLE);
        app.model_view.textured = Some(Instant::now() - INTERVAL);
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        let after = app.model_view.texture.clone().unwrap();
        assert!(before.0 != after.0 && !Arc::ptr_eq(&before.1, &after.1));
        // With nothing to do, nothing is drawn again.
        assert!(app.model_view.draw.is_none());
    }

    /// A ball in two parts: the left half "Body", the right "Eyes".
    fn with_parts() -> Dudel {
        let mut app = Dudel::default();
        app.model_view.wait = true;
        let mut mesh = mesh::sphere(12);
        mesh.materials[0].name = "Body".into();
        mesh.materials.push(mesh::Material::plain(""));
        for (index, triangle) in mesh.triangles.clone().iter().enumerate() {
            if mesh.vertices[triangle[0] as usize].at[0] > 0.0 {
                mesh.material[index] = 1;
            }
        }
        app.model_view.show("ball.glb".into(), mesh);
        app.doc = Document::new(32, 32);
        app
    }

    #[test]
    fn each_part_wears_its_own_folder_and_every_part_the_rest() {
        let mut app = with_parts();
        let ctx = egui::Context::default();
        // Picking a part without a folder makes one for it.
        app.paint_part(Some(1));
        app.paint_part(Some(0));
        let names: Vec<_> = app
            .doc
            .layers
            .iter()
            .filter(|l| l.folder)
            .map(|l| l.name.clone())
            .collect();
        assert_eq!(names, ["Part 2", "Body"], "the newest on top");
        // Picking it again makes none.
        let layers = app.doc.layers.len();
        app.paint_part(Some(0));
        assert_eq!(app.doc.layers.len(), layers);
        // Red in Body's folder, blue in the unnamed part's, green outside.
        let fill = |app: &mut Dudel, index: usize, color: [u8; 4]| {
            let mut pixels = app.doc.layers[index].pixels.writer();
            for at in 0..32 * 16 {
                pixels.rgba_mut(at).copy_from_slice(&color);
            }
        };
        let folder =
            |app: &Dudel, name: &str| app.doc.layers.iter().position(|l| l.name == name).unwrap();
        let body = folder(&app, "Body");
        let other = folder(&app, "Part 2");
        fill(&mut app, body - 1, [255, 0, 0, 255]);
        fill(&mut app, other - 1, [0, 0, 255, 255]);
        fill(&mut app, 0, [0, 0, 0, 0]);
        {
            let mut writer = app.doc.layers[0].pixels.writer();
            for at in 32 * 16..32 * 32 {
                writer.rgba_mut(at).copy_from_slice(&[0, 255, 0, 255]);
            }
        }
        app.model_view.paint = true;
        app.model_view.note_damage(true, &Default::default());
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        let (_, painted) = app.model_view.texture.clone().unwrap();
        let wears = |material: u16| {
            painted
                .parts
                .iter()
                .find(|(m, _)| *m == material)
                .map(|(_, t)| [t.texel(4, 4), t.texel(4, 28)])
        };
        let shared = [painted.base.texel(4, 4), painted.base.texel(4, 28)];
        assert_eq!(
            shared,
            [[255, 255, 255, 255], [0, 255, 0, 255]],
            "no folder's paint"
        );
        assert_eq!(wears(0), Some([[255, 0, 0, 255], [0, 255, 0, 255]]));
        assert_eq!(wears(1), Some([[0, 0, 255, 255], [0, 255, 0, 255]]));
        // Painting in a part's folder dims the others and shows its layout.
        assert_eq!(
            app.model_view.focus,
            Some(0),
            "the top folder's layer is active"
        );
        assert_eq!(app.model_view.key([32, 32], [10, 10], false).focus, Some(0));
        app.paint_part(None);
        frame(&mut app, &ctx);
        assert_eq!(app.doc.active, 0, "the whole model: a layer outside");
        assert_eq!(app.model_view.focus, None);
        app.paint_part(Some(1));
        frame(&mut app, &ctx);
        assert_eq!(app.model_view.focus, Some(1));
        app.model_view.no_highlight = true;
        assert_eq!(app.model_view.key([32, 32], [10, 10], false).focus, None);
        // Each folder made undoes in one step.
        app.undo();
        app.undo();
        assert!(
            app.doc.layers.iter().all(|l| !l.folder),
            "{:?}",
            app.doc.layers.len()
        );
    }

    #[test]
    fn painting_uses_a_quick_texture_and_resting_the_fine_one() {
        let mut app = with_ball();
        app.model_view.paint = true;
        let canvas = [4096, 2048];
        app.model_view.note_damage(true, &Default::default());
        let busy = app.model_view.key(canvas, [100, 100], false);
        assert_eq!(busy.paint.unwrap().0.1, 8);
        assert_eq!(busy.samples, 1);
        app.model_view.changed = Some(Instant::now() - SETTLE);
        let idle = app.model_view.key(canvas, [100, 100], false);
        assert_eq!(idle.paint.unwrap().0.1, 2);
        assert_eq!(idle.samples, 2);
        // A fine texture is not replaced by a coarser one of the same canvas.
        let texture = Texture::new([1, 1], vec![255; 4]).unwrap();
        let painted = Painted {
            base: Arc::new(texture),
            parts: Vec::new(),
        };
        app.model_view.texture = Some(((app.model_view.stamp, 2), Arc::new(painted)));
        app.model_view.changed = Some(Instant::now());
        let again = app.model_view.key(canvas, [100, 100], false);
        assert_eq!(again.paint.unwrap().0.1, 2);
    }

    #[test]
    fn the_view_becomes_one_layer_where_it_is_shown_and_undoes() {
        let mut app = with_ball();
        app.doc = Document::new(200, 120);
        app.model_view.camera = Camera {
            yaw: 0.0,
            pitch: 0.0,
            ..Camera::default()
        };
        let layers = app.doc.layers.len();
        app.place_model();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        let deadline = Instant::now() + Duration::from_secs(15);
        while app.doc.layers.len() == layers || app.render_queue.busy() {
            assert!(Instant::now() < deadline, "{}", app.status);
            let _ = ctx.run(Default::default(), |ctx| {
                app.pump_render_queue(ctx);
                app.poll_paste(ctx);
            });
            std::thread::yield_now();
        }
        assert_eq!(app.doc.layers.len(), layers + 1, "{}", app.status);
        let layer = &app.doc.layers[app.doc.active];
        assert_eq!(layer.name, "ball.glb");
        let alpha = |x: usize, y: usize| app.doc.layers[app.doc.active].pixels.rgba(y * 200 + x)[3];
        assert_eq!(alpha(100, 60), 255);
        assert_eq!((alpha(5, 5), alpha(195, 115)), (0, 0));
        // Centered: as much to the left as to the right.
        let row: Vec<usize> = (0..200).filter(|x| alpha(*x, 60) > 127).collect();
        assert!((row[0] as i32 - (199 - *row.last().unwrap()) as i32).abs() <= 1);
        app.undo();
        assert_eq!(app.doc.layers.len(), layers);
    }

    #[test]
    fn the_ruler_follows_the_view_and_switches_off() {
        let mut app = with_ball();
        app.set_model_ruler(true);
        assert_eq!(app.rulers.len(), 1);
        assert!(app.snapping && app.model_view.follow_ruler);
        let first = app.rulers[0];
        app.model_view.camera.yaw += 0.3;
        app.follow_model_ruler();
        assert_eq!(app.rulers.len(), 1);
        assert!(app.rulers[0] != first, "it follows the view");
        // Off removes it.
        app.set_model_ruler(false);
        assert!(app.rulers.is_empty() && !app.model_view.follow_ruler);
        // One the artist moved is theirs now: it stays, and stops following.
        app.set_model_ruler(true);
        app.rulers[0].set_handle(0, [7.0, 7.0]);
        let moved = app.rulers[0];
        app.model_view.camera.yaw += 0.3;
        app.follow_model_ruler();
        assert_eq!(app.rulers, vec![moved]);
        assert!(!app.model_view.follow_ruler);
        // A view without perspective has no ruler to make.
        app.model_view.camera.flat = true;
        app.set_model_ruler(true);
        assert_eq!(app.rulers.len(), 1);
        assert!(!app.model_view.follow_ruler);
    }

    #[test]
    fn a_file_that_is_not_a_model_says_so_and_keeps_the_one_shown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.glb");
        std::fs::write(&path, "nothing").unwrap();
        let mut app = with_ball();
        app.open_model(path);
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        let error = app.model_view.error.clone().unwrap();
        assert!(error.contains("broken.glb"), "{error}");
        assert!(app.model_view.model.is_some());
        // Dropped models are recognized.
        assert_eq!(
            crate::image_paste::classify("a.GLB".into()),
            crate::image_paste::Dropped::Model("a.GLB".into())
        );
    }

    #[test]
    fn large_layouts_become_one_picture() {
        let few = make_layout(&mesh::sphere(8), (None, [300, 200]));
        assert!(few.picture.is_none() && !few.edges.is_empty());
        let many = make_layout(&mesh::sphere(64), (None, [5000, 2500]));
        assert!(many.edges.is_empty());
        assert_eq!(many.picture.unwrap().0, [1667, 834]);
        assert!(cut(&[0; 16], [2, 2]).is_none());
    }
}
