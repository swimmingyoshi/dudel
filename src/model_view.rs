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
    mesh::{self, Mesh, Texture, Up},
    mesh_render::{self, Camera, Look, Paint, Shading},
    model_layer::{self, StoredModel},
    model_layer_ui::{degrees_slider, room, setting_row},
    rulers::Ruler,
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// Longest side of the picture in the window, in pixels.
const MAX_PICTURE: f32 = 1600.0;
/// Longest side of the canvas as a texture, and the least it is made
/// however many parts' folders share the memory.
const FINE: usize = 2048;
const LEAST: usize = 512;
/// The canvas counts as being painted for this long after a change.
const SETTLE: Duration = Duration::from_millis(350);
/// Least time between texture updates while painting, so dabs keep the
/// cores. An update recomposites only where the canvas changed.
const INTERVAL: Duration = Duration::from_millis(30);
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

/// What dragging on the picture does to the view.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Turn,
    Move,
    Light,
}

/// Looking at the model, or painting it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The pen turns the model: to draw from it.
    #[default]
    Look,
    /// The pen paints the canvas through the model.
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
    /// Keep which triangle each pixel shows, for painting on the model.
    hits: bool,
}

struct Drawn {
    key: ViewKey,
    rgba: Vec<u8>,
    hits: Vec<u32>,
    texture: Option<(TextureKey, Arc<Painted>)>,
    /// How long drawing the model took.
    took: Duration,
}

/// Which triangle each pixel of the picture shows, and the view it was
/// drawn from.
struct HitBuffer {
    camera: Camera,
    size: [usize; 2],
    ids: Vec<u32>,
}

/// Up to this many triangles, a point of the picture is found by trying
/// every one when no hit buffer matches the view.
const SLOW_HITS: usize = 60_000;

/// The brush tip shown on the canvas where the pen is on the model.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ghost {
    pub at: [f32; 2],
    /// Canvas pixels for one of the brush's: its surface and pressure size.
    pub factor: f32,
    pub turn: f32,
    pub frame: u64,
}

/// The canvas as the model's textures: one for every part, and one for each
/// part with a folder of its own.
struct Painted {
    base: Arc<Texture>,
    /// Each part's folder and the texture it makes.
    folders: Vec<(usize, Arc<Texture>)>,
    parts: Vec<(u16, Arc<Texture>)>,
    /// Which folders belong to which parts, when made.
    links_hash: u64,
}

/// The canvas to make textures from, and where it changed since the ones
/// there are, to bring just that part up to date.
struct Canvas {
    doc: Document,
    links: Vec<(u16, usize)>,
    links_hash: u64,
    /// Changed canvas pixels (left, top, right, bottom); None to make the
    /// textures afresh.
    patch: Option<[usize; 4]>,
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
    /// The model as kept in a project, once made.
    stored: Option<Arc<StoredModel>>,
    /// Which way is up in its file, when the format doesn't say: the artist
    /// can choose.
    up: Option<Up>,
}

#[derive(Default)]
pub(crate) struct ModelView {
    pub open: bool,
    /// How finely the picture is drawn while the view moves.
    pace: crate::model_layer_ui::Pace,
    /// The same for a 3D layer turned on the canvas.
    pub(crate) layer_pace: crate::model_layer_ui::Pace,
    /// The picture being drawn was asked for while the view moved.
    draw_moving: bool,
    model: Option<Model>,
    camera: Camera,
    look: Look,
    mode: Mode,
    /// The mode the panel was last shown in, to open its sections on a change.
    shown_mode: Option<Mode>,
    /// Ask what a newly opened model is for.
    chooser: bool,
    /// Brush sizes in canvas pixels on the model, instead of on screen.
    pub(crate) texture_pixels: bool,
    /// The pucks and the chooser over the picture, which the pen never
    /// paints through.
    pub(crate) controls: Vec<egui::Rect>,
    /// Without palettes: where the window was before Side by side, and
    /// where it is to go next frame.
    side_before: Option<egui::Rect>,
    place_window: Option<egui::Rect>,
    window_rect: Option<egui::Rect>,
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
    load: Option<(String, Handle<Result<mesh::Loaded, String>>)>,
    draw: Option<Handle<Result<Drawn, String>>>,
    /// The model being turned to have another axis up.
    turning: Option<(Up, Handle<Mesh>)>,
    layout: Option<Layout>,
    layout_job: Option<Handle<Layout>>,
    place: Option<Handle<Result<Placed, String>>>,
    /// The model being made ready to keep in the project, and what for.
    storing: Option<(Storing, StoringJob)>,
    /// What the placing under way is.
    placing: Placing,
    /// The active layer is a 3D layer of this model: the view can be
    /// given to it.
    layer_match: bool,
    /// How far Bleed edges carries colors past the islands, in pixels;
    /// `BLEED` until chosen.
    bleed: Option<u32>,
    /// Finds the model's point under a canvas point, for the marker.
    uv_index: Option<Arc<dudel_core::uv_islands::UvIndex>>,
    uv_index_job: Option<Handle<dudel_core::uv_islands::UvIndex>>,
    /// The canvas point under the pointer and the frame it was seen, to
    /// mark that point on the model.
    pub(crate) marker: std::cell::Cell<Option<([f32; 2], u64)>>,
    /// Offer Place shading guide (Settings › Optional features).
    shading_guides: bool,
    ruler: Option<Ruler>,
    error: Option<String>,
    /// What of the model could not be read from its file.
    notes: Vec<String>,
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
    /// The pen's last packet on screen while it is down on the picture.
    pub(crate) pen: Option<crate::stroke::Sample>,
    /// The frame the picture last took pen packets.
    pub(crate) pen_frame: u64,
    /// Where the picture was last shown, on screen, and its layer.
    pub(crate) picture_rect: Option<egui::Rect>,
    pub(crate) picture_layer: Option<egui::LayerId>,
    hits: Option<HitBuffer>,
    /// The tip shown on the canvas while the pen is over the model.
    pub(crate) ghost: Option<Ghost>,
    /// Strokes on the far sides of seams the tip covers.
    pub(crate) seams: Vec<crate::model_paint::SeamStroke>,
    /// Canvas pixels changed since the textures were made, or all of them.
    dirty: Option<[usize; 4]>,
    dirty_whole: bool,
    /// Screenshots: the pen hovers here, as a share of the picture.
    pub(crate) capture_hover: Option<[f32; 2]>,
}

type StoringJob = Handle<Result<Arc<StoredModel>, String>>;

/// What a model is being made ready to keep in the project for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Storing {
    /// Only kept, for the project to remember the window's model.
    Keep,
    /// A new 3D layer.
    Layer,
}

/// What a placing makes into a layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Placing {
    #[default]
    Model,
    Guide,
    Bleed,
}

/// Bleed edges' width until one is chosen, in canvas pixels.
const BLEED: u32 = 8;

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
    canvas: Option<Canvas>,
    mut texture: Option<(TextureKey, Arc<Painted>)>,
) -> Result<Drawn, String> {
    let start = Instant::now();
    if let (Some(canvas), Some((wanted, _))) = (canvas, key.paint) {
        let step = wanted.1;
        let before = texture
            .as_ref()
            .map(|(_, painted)| painted.clone())
            .filter(|_| canvas.patch.is_some());
        // The changed pixels on the reduced textures.
        let region = canvas
            .patch
            .map(|[l, t, r, b]| [l / step, t / step, r.div_ceil(step), b.div_ceil(step)]);
        // The canvas without these folders: brought up to date where it
        // changed when there is a texture to patch, else made afresh.
        let without = |hidden: &[usize], old: Option<&Arc<Texture>>| {
            let mut doc = canvas.doc.clone();
            for &index in hidden {
                if let Some(layer) = doc.layers.get_mut(index) {
                    layer.visible = false;
                }
            }
            if let (Some(old), Some(region)) = (old, region) {
                let [w, h] = old.size();
                let rect = [
                    region[0].min(w),
                    region[1].min(h),
                    region[2].min(w),
                    region[3].min(h),
                ];
                if rect[0] >= rect[2] || rect[1] >= rect[3] {
                    return Ok(old.clone());
                }
                let rgba = doc.composite_reduced_region(step, rect, false, || Ok(()))?;
                if let Some(patched) = old.patched(rect, &rgba) {
                    return Ok(Arc::new(patched));
                }
            }
            let (rgba, size) = doc.composite_reduced(step, false, || Ok(()))?;
            let made = Texture::new(size, rgba).ok_or("The canvas could not be shown")?;
            Ok::<_, String>(Arc::new(made))
        };
        // Every part wears the layers outside the parts' folders; a part
        // with a folder wears its own folder too, and no other.
        let all = folders(&canvas.links);
        let base = without(&all, before.as_ref().map(|p| &p.base))?;
        let mut made = Vec::new();
        let mut parts = Vec::new();
        for &folder in &all {
            let others: Vec<usize> = all.iter().copied().filter(|f| *f != folder).collect();
            let old = before
                .as_ref()
                .and_then(|p| p.folders.iter().find(|(f, _)| *f == folder))
                .map(|(_, texture)| texture);
            let worn = without(&others, old)?;
            for (material, _) in canvas.links.iter().filter(|(_, f)| *f == folder) {
                parts.push((*material, worn.clone()));
            }
            made.push((folder, worn));
        }
        let painted = Painted {
            base,
            folders: made,
            parts,
            links_hash: canvas.links_hash,
        };
        texture = Some((wanted, Arc::new(painted)));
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
    let (rgba, hits) = mesh_render::render_hits(
        mesh,
        &key.camera,
        &look,
        key.size,
        key.samples,
        key.hits,
        &|| Ok(()),
    )?;
    Ok(Drawn {
        key,
        rgba,
        hits,
        texture,
        took: start.elapsed(),
    })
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
    /// The canvas changed: a texture of it is out of date. Gives whether
    /// the model wears the canvas and so needs drawing again.
    pub(crate) fn note_damage(
        &mut self,
        full: bool,
        damage: &crate::render_region::Damage,
    ) -> bool {
        let changed = full || !damage.is_empty();
        if changed {
            self.stamp = self.stamp.wrapping_add(1);
            self.changed = Some(Instant::now());
        }
        if full {
            self.dirty_whole = true;
        } else if let Some(bounds) = damage.bounds() {
            self.dirty = Some(match self.dirty {
                Some(was) => [
                    was[0].min(bounds[0]),
                    was[1].min(bounds[1]),
                    was[2].max(bounds[2]),
                    was[3].max(bounds[3]),
                ],
                None => bounds,
            });
        }
        changed && self.paint && self.model.is_some()
    }
    fn show(&mut self, name: String, mesh: Mesh) {
        self.show_shared(name, Arc::new(mesh), None);
    }
    fn show_shared(&mut self, name: String, mesh: Arc<Mesh>, stored: Option<Arc<StoredModel>>) {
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
            chooser: mesh.has_uv,
            texture_pixels: self.texture_pixels,
            side_before: self.side_before,
            window_rect: self.window_rect,
            // A stroke under way still ends as strokes do.
            model_stroke: self.model_stroke,
            pen_frame: self.pen_frame,
            model: Some(Model {
                name,
                mesh,
                stored,
                up: None,
            }),
            ..Self::default()
        };
    }
    /// The model with `up` upward, drawn afresh; everything else in the
    /// window stays, and its texture layout is the same.
    fn turned(&mut self, up: Up, mesh: Mesh) {
        let Some(model) = &mut self.model else {
            return;
        };
        model.mesh = Arc::new(mesh);
        model.up = Some(up);
        model.stored = None;
        // Pictures of it as it was are out of date.
        // The shown one stays until the next is drawn.
        self.draw = None;
        if let Some((key, _)) = &mut self.picture {
            key.samples = 0;
        }
        self.hits = None;
        self.keep_model();
    }
    /// Make the model ready to keep in the project, and to place as a layer.
    fn keep_model(&mut self) {
        if let Some(model) = &self.model {
            let (name, mesh) = (model.name.clone(), model.mesh.clone());
            self.storing = Some((
                Storing::Keep,
                background::spawn(move || StoredModel::new(&name, mesh).map(Arc::new)),
            ));
        }
    }
    /// Turn the model so that `up` of its file is up.
    fn turn_up(&mut self, up: Up) {
        let Some(model) = &self.model else {
            return;
        };
        let Some(from) = model.up.filter(|from| *from != up) else {
            return;
        };
        let mesh = model.mesh.clone();
        self.turning = Some((
            up,
            background::spawn(move || {
                let mut mesh = Mesh::clone(&mesh);
                mesh.turn_up(from, up);
                mesh
            }),
        ));
    }
    /// A 3D layer is waiting for the model to be ready.
    fn placing_layer(&self) -> bool {
        matches!(self.storing, Some((Storing::Layer, _)))
    }
    /// Dragging on the picture paints the model.
    pub(crate) fn painting(&self) -> bool {
        self.mode == Mode::Paint && self.paint && self.can_paint()
    }
    /// The surface under `pos` on screen, if the picture shows the model
    /// there. Quick from the hit buffer when it matches the view.
    pub(crate) fn surface(
        &self,
        pos: egui::Pos2,
        canvas: [usize; 2],
    ) -> Option<crate::model_paint::Surface> {
        let mesh = &self.model.as_ref()?.mesh;
        let rect = self.picture_rect?;
        if !rect.contains(pos) || !mesh.has_uv {
            return None;
        }
        let local = pos - rect.min;
        let (hit, per_point) = match &self.hits {
            Some(hits) if hits.camera == self.camera => {
                let per_point = [
                    hits.size[0] as f32 / rect.width().max(1.0),
                    hits.size[1] as f32 / rect.height().max(1.0),
                ];
                let at = [local.x * per_point[0], local.y * per_point[1]];
                let hit = mesh_render::hit_at(mesh, &self.camera, hits.size, &hits.ids, at)?;
                (hit, per_point)
            }
            _ if mesh.triangles.len() <= SLOW_HITS => {
                let size = [rect.width(), rect.height()].map(|v| v.max(1.0) as usize);
                let hit = mesh_render::hit(mesh, &self.camera, size, [local.x, local.y])?;
                (hit, [1.0, 1.0])
            }
            _ => return None,
        };
        Some(crate::model_paint::Surface::new(
            &self.placement,
            &hit,
            per_point,
            canvas,
        ))
    }
    /// The surface under `pos` for a single click: from the hit buffer
    /// when there is one, else by trying every triangle, however many.
    pub(crate) fn surface_once(
        &self,
        pos: egui::Pos2,
        canvas: [usize; 2],
    ) -> Option<(crate::model_paint::Surface, [f32; 2])> {
        let mesh = &self.model.as_ref()?.mesh;
        let rect = self.picture_rect?;
        if !rect.contains(pos) {
            return None;
        }
        let local = pos - rect.min;
        let (hit, per_point) = match &self.hits {
            Some(hits) if hits.camera == self.camera => {
                let per_point = [
                    hits.size[0] as f32 / rect.width().max(1.0),
                    hits.size[1] as f32 / rect.height().max(1.0),
                ];
                let at = [local.x * per_point[0], local.y * per_point[1]];
                let hit = mesh_render::hit_at(mesh, &self.camera, hits.size, &hits.ids, at)?;
                (hit, per_point)
            }
            _ => {
                let size = [rect.width(), rect.height()].map(|v| v.max(1.0) as usize);
                let hit = mesh_render::hit(mesh, &self.camera, size, [local.x, local.y])?;
                (hit, [1.0, 1.0])
            }
        };
        let surface = crate::model_paint::Surface::new(&self.placement, &hit, per_point, canvas);
        Some((surface, hit.uv))
    }
    /// The color the model shows at `surface` (texture point `uv`), without
    /// light: the canvas where it is the texture, else the model's own
    /// texture or color. None in Clay, which shows no colors.
    pub(crate) fn seen_color(
        &self,
        surface: &crate::model_paint::Surface,
        uv: [f32; 2],
        doc: &Document,
    ) -> Option<[u8; 3]> {
        let mesh = &self.model.as_ref()?.mesh;
        let texel = |texture: &Texture, at: [f32; 2]| {
            let [w, h] = texture.size();
            let [x, y] = [0, 1].map(|i| {
                let side = [w, h][i];
                ((at[i].rem_euclid(1.0) * side as f32) as usize).min(side - 1)
            });
            let [r, g, b, _] = texture.texel(x, y);
            [r, g, b]
        };
        match self.wear() {
            Wear::Clay => None,
            Wear::Canvas => {
                // A part wearing a folder of its own shows that folder.
                let own = self.texture.as_ref().and_then(|(_, painted)| {
                    painted
                        .parts
                        .iter()
                        .find(|(m, _)| *m == surface.material)
                        .map(|(_, t)| t.clone())
                });
                match own {
                    Some(texture) => Some(texel(&texture, self.placement.apply(uv))),
                    None => doc.pick_color(surface.at[0] as usize, surface.at[1] as usize),
                }
            }
            Wear::Own => {
                let material = mesh.materials.get(surface.material as usize)?;
                Some(match &material.texture {
                    Some(texture) => {
                        let seen = texel(texture, uv);
                        let tint = material.color;
                        [0, 1, 2].map(|i| (u16::from(seen[i]) * u16::from(tint[i]) / 255) as u8)
                    }
                    None => material.color,
                })
            }
        }
    }
    /// Which canvas pixels the island of `triangle` covers, as the texture
    /// is placed; grown by a pixel so its edge reaches under the seam.
    pub(crate) fn island_cover(&self, triangle: u32, canvas: [usize; 2]) -> Option<Vec<u8>> {
        let mesh = &self.model.as_ref()?.mesh;
        let size = canvas.map(|v| v as f32);
        let triangles: Vec<[[f32; 2]; 3]> = dudel_core::uv_islands::island(mesh, triangle)
            .into_iter()
            .map(|t| {
                mesh.triangles[t as usize].map(|v| {
                    let at = self.placement.apply(mesh.vertices[v as usize].uv);
                    [at[0] * size[0], at[1] * size[1]]
                })
            })
            .collect();
        Some(dudel_core::uv_islands::cover(canvas, &triangles, 1))
    }
    /// Where the canvas point under the pointer is on the model: each point
    /// of the picture showing it, and whether it is in view there rather
    /// than behind another part of the model.
    fn marker_points(&mut self, frame: u64, canvas: [usize; 2]) -> Vec<(egui::Pos2, bool)> {
        let Some((at, seen)) = self.marker.get() else {
            return Vec::new();
        };
        let (Some(model), Some(rect)) = (&self.model, self.picture_rect) else {
            return Vec::new();
        };
        if seen + 1 < frame || !self.paint || !model.mesh.has_uv {
            return Vec::new();
        }
        let mesh = model.mesh.clone();
        if let Some(job) = self.uv_index_job.take_if(|j| j.is_finished())
            && let Ok(index) = job.join()
        {
            self.uv_index = Some(Arc::new(index));
        }
        let Some(index) = self.uv_index.clone() else {
            if self.uv_index_job.is_none() {
                let for_job = mesh.clone();
                self.uv_index_job = Some(background::spawn(move || {
                    dudel_core::uv_islands::UvIndex::new(&for_job)
                }));
            }
            return Vec::new();
        };
        let size = canvas.map(|v| v as f32);
        let share = [at[0] / size[0], at[1] / size[1]];
        let picture = [rect.width(), rect.height()].map(|v| v.max(1.0) as usize);
        let mut out: Vec<(egui::Pos2, bool)> = Vec::new();
        // The texture repeats: the point may come from a square beside.
        for dy in [0.0, -1.0, 1.0] {
            for dx in [0.0, -1.0, 1.0] {
                let uv = self.placement.invert([share[0] + dx, share[1] + dy]);
                for (triangle, point) in index.find(&mesh, uv) {
                    let Some(p) = self.camera.project(point, picture) else {
                        continue;
                    };
                    if !(0.0..picture[0] as f32).contains(&p[0])
                        || !(0.0..picture[1] as f32).contains(&p[1])
                    {
                        continue;
                    }
                    let visible = self.hits.as_ref().is_none_or(|hits| {
                        if hits.camera != self.camera {
                            return true;
                        }
                        let q = [0, 1].map(|i| p[i] / picture[i] as f32 * hits.size[i] as f32);
                        let [x, y] = [0, 1].map(|i| (q[i] as usize).min(hits.size[i] - 1));
                        let shown = hits.ids[y * hits.size[0] + x];
                        // The same triangle, or one showing the same texture
                        // point (a neighbor in the layout).
                        shown == triangle
                            || (shown != mesh_render::NO_HIT
                                && mesh_render::hit_on(&mesh, &self.camera, hits.size, shown, q)
                                    .is_some_and(|hit| {
                                        (hit.uv[0] - uv[0]).hypot(hit.uv[1] - uv[1]) < 0.01
                                    }))
                    });
                    let pos = rect.min + egui::vec2(p[0], p[1]);
                    if !out.iter().any(|(o, _)| o.distance(pos) < 3.0) {
                        out.push((pos, visible));
                    }
                    if out.len() >= 8 {
                        return out;
                    }
                }
            }
        }
        out
    }
    /// Draws the marker where the canvas point under the pointer is on the
    /// model: a ring with a dot, hollow and faint where the point is turned
    /// away or behind another part.
    pub(crate) fn paint_marker(&mut self, ctx: &egui::Context, canvas: [usize; 2]) {
        let frame = ctx.cumulative_frame_nr();
        let points = self.marker_points(frame, canvas);
        let (Some(rect), Some(layer)) = (self.picture_rect, self.picture_layer) else {
            return;
        };
        if points.is_empty() {
            return;
        }
        let painter = ctx.layer_painter(layer).with_clip_rect(rect);
        let accent = egui::Color32::from_rgb(255, 170, 40);
        for (pos, visible) in points {
            let dark = egui::Stroke::new(3.0_f32, egui::Color32::from_black_alpha(130));
            if visible {
                painter.circle_stroke(pos, 6.0, dark);
                painter.circle_stroke(pos, 6.0, egui::Stroke::new(1.5_f32, accent));
                painter.circle_filled(pos, 1.5, accent);
            } else {
                painter.circle_stroke(
                    pos,
                    5.0,
                    egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.45)),
                );
            }
        }
    }
    /// Where the tip at `pos` also lands across a seam: the surface under
    /// it whose texture continues elsewhere on the canvas. Each triangle the
    /// tip covers (from the hit buffer, on a ring around the pen) is followed
    /// on its own plane to the pen; points far from `main` on the canvas are
    /// another side of a seam, one dab each. `radius` is the tip's on screen.
    fn across_seams(
        &self,
        pos: egui::Pos2,
        main: &crate::model_paint::Surface,
        radius: f32,
        canvas: [usize; 2],
    ) -> Vec<([f32; 2], f32)> {
        let (Some(model), Some(rect), Some(hits)) = (&self.model, self.picture_rect, &self.hits)
        else {
            return Vec::new();
        };
        if hits.camera != self.camera || radius <= 0.0 {
            return Vec::new();
        }
        let per_point = [
            hits.size[0] as f32 / rect.width().max(1.0),
            hits.size[1] as f32 / rect.height().max(1.0),
        ];
        let local = pos - rect.min;
        let at = [local.x * per_point[0], local.y * per_point[1]];
        let reach = (radius * per_point[0]).clamp(1.0, 256.0);
        let mut triangles = Vec::new();
        for ring in [reach, reach * 0.5] {
            for index in 0..12 {
                let (sin, cos) = (index as f32 * std::f32::consts::TAU / 12.0).sin_cos();
                let [x, y] = [at[0] + cos * ring, at[1] + sin * ring];
                if x < 0.0 || y < 0.0 || x >= hits.size[0] as f32 || y >= hits.size[1] as f32 {
                    continue;
                }
                let found = hits.ids[y as usize * hits.size[0] + x as usize];
                if found != mesh_render::NO_HIT
                    && found != main.triangle
                    && !triangles.contains(&found)
                {
                    triangles.push(found);
                }
            }
        }
        // Points closer than this on the canvas are the same side of a seam.
        let apart = (2.0 * radius * main.stretches()[0]).max(6.0);
        let mut found: Vec<([f32; 2], f32)> = Vec::new();
        for triangle in triangles {
            let Some(hit) = mesh_render::hit_on(&model.mesh, &self.camera, hits.size, triangle, at)
            else {
                continue;
            };
            let other = crate::model_paint::Surface::new(&self.placement, &hit, per_point, canvas);
            if !other.paintable() {
                continue;
            }
            let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= apart;
            if near(other.at, main.at) || found.iter().any(|(at, _)| near(*at, other.at)) {
                continue;
            }
            let spread = if self.texture_pixels {
                1.0
            } else {
                other.spread()
            };
            found.push((other.at, spread));
        }
        found
    }
    /// The points a pen packet paints on the model: from the last packet to
    /// this one in steps of at most `PEN_STEP` on screen, each where the
    /// surface under it lands on the canvas. `tip` is the brush's size, to
    /// find where it reaches across a seam.
    pub(crate) fn pen_points(
        &mut self,
        sample: crate::stroke::Sample,
        start: bool,
        end: bool,
        canvas: [usize; 2],
        tip: f32,
    ) -> Vec<crate::model_paint::ModelPoint> {
        let from = if start { None } else { self.pen };
        self.pen = Some(sample);
        let (samples, step) = match from {
            None => (vec![sample], 0.0),
            Some(from) => {
                let length = (sample.x - from.x).hypot(sample.y - from.y);
                let count = (length / crate::model_paint::PEN_STEP)
                    .ceil()
                    .clamp(1.0, 256.0);
                let along = (1..=count as usize)
                    .map(|i| {
                        let t = i as f32 / count;
                        crate::stroke::Sample {
                            x: from.x + (sample.x - from.x) * t,
                            y: from.y + (sample.y - from.y) * t,
                            pressure: from.pressure + (sample.pressure - from.pressure) * t,
                            time: from
                                .time
                                .zip(sample.time)
                                .map(|(a, b)| a + (b - a) * f64::from(t)),
                            ..sample
                        }
                    })
                    .collect();
                (along, length / count)
            }
        };
        let last = samples.len() - 1;
        samples
            .into_iter()
            .enumerate()
            .map(|(index, pen)| {
                let surface = self
                    .surface(egui::pos2(pen.x, pen.y), canvas)
                    .filter(|s| s.paintable());
                let [stretch, _] = surface.map_or([0.0; 2], |s| s.stretches());
                // The tip's reach on screen: in texture pixels it is the
                // brush's size on the canvas, seen through the surface.
                let radius = match surface {
                    Some(s) if self.texture_pixels => tip / 2.0 / s.spread(),
                    _ => tip / 2.0,
                };
                let others = surface.map_or_else(Vec::new, |s| {
                    self.across_seams(egui::pos2(pen.x, pen.y), &s, radius, canvas)
                });
                crate::model_paint::ModelPoint {
                    others,
                    at: surface.map(|s| s.at),
                    material: surface.map(|s| s.material),
                    start: start && index == 0,
                    end: end && index == last,
                    pen,
                    // In texture pixels: the brush's own size on the canvas.
                    spread: match surface {
                        Some(_) if self.texture_pixels => 1.0,
                        Some(s) => s.spread(),
                        None => 0.0,
                    },
                    stretch,
                    step,
                }
            })
            .collect()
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
        ((FINE as f32 / (textures as f32).sqrt()) as usize).max(LEAST)
    }
    fn focus(&self) -> Option<u16> {
        self.focus.filter(|_| !self.no_highlight)
    }
    fn key(&self, canvas: [usize; 2], size: [usize; 2], moving: bool) -> ViewKey {
        let busy = self.changed.is_some_and(|at| at.elapsed() < SETTLE);
        let paint = self.paint.then(|| {
            let wanted = (self.texture_stamp(), step(canvas, self.fine()));
            // While painting, an update at most every `INTERVAL`.
            let recent = self.textured.is_some_and(|at| at.elapsed() < INTERVAL);
            let shown = match &self.texture {
                Some((shown, _)) if recent && shown.1 == wanted.1 => *shown,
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
            // Painting reads the surface under the pen; the canvas's
            // marker on the model, whether its point is in view.
            hits: self.painting() || self.paint,
        }
    }
}

/// Width of the controls beside the picture.
const PANEL: f32 = 320.0;
/// Side of the navigation pucks over the picture, and the gap around them.
const PUCK: f32 = 28.0;
const PUCK_GAP: f32 = 6.0;

/// What the window asked for, done once it is closed over.
#[derive(Default)]
struct Asked {
    open: bool,
    place: bool,
    /// Place the view as plain pixels, wearing what it wears now.
    picture: bool,
    /// Give the active 3D layer this view.
    apply: bool,
    /// Place a shading guide from the light.
    guide: bool,
    ruler: Option<bool>,
    /// Paint this part, or the whole model.
    part: Option<Option<u16>>,
    /// The canvas and the model side by side, or back as they were.
    side_by_side: bool,
    /// Take the color seen at this point of the picture.
    pick: Option<egui::Pos2>,
    /// Carry the texture's colors past the islands' edges on a new layer.
    bleed: bool,
}

/// A model with parts that can each have a folder.
fn has_parts(mesh: &Mesh) -> bool {
    mesh.has_uv && mesh.materials.len() > 1
}

/// What the model wears in the picture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wear {
    /// Its own colors and textures.
    Own,
    /// The canvas, as its texture.
    Canvas,
    /// Plain gray, for light and form.
    Clay,
}

impl ModelView {
    fn wear(&self) -> Wear {
        if self.paint {
            Wear::Canvas
        } else if self.look.clay {
            Wear::Clay
        } else {
            Wear::Own
        }
    }
    fn set_wear(&mut self, wear: Wear) {
        self.paint = wear == Wear::Canvas;
        self.look.clay = wear == Wear::Clay;
        // Painting needs the canvas on the model.
        if wear != Wear::Canvas && self.mode == Mode::Paint {
            self.mode = Mode::Look;
        }
    }
    /// Look at the model, or paint it: painting puts the canvas on it.
    pub(crate) fn set_mode(&mut self, mode: Mode) {
        self.chooser = false;
        if mode == Mode::Paint {
            if !self.model.as_ref().is_some_and(|m| m.mesh.has_uv) {
                return;
            }
            self.paint = true;
            self.look.clay = false;
        }
        self.mode = mode;
    }
    /// Screenshots: ask again what the model is for.
    pub(crate) fn reopen_chooser(&mut self) {
        self.chooser = self.can_paint();
        self.mode = Mode::Look;
    }
    pub(crate) fn mode(&self) -> Mode {
        self.mode
    }
    /// A model with a texture layout is shown, so it can be painted.
    pub(crate) fn can_paint(&self) -> bool {
        self.model.as_ref().is_some_and(|m| m.mesh.has_uv)
    }
}

/// The bar over the picture: Look or Paint, where to see it from, and what
/// it wears.
fn toolbar_ui(view: &mut ModelView, ui: &mut egui::Ui, mesh: &Mesh) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(egui::Button::selectable(view.mode == Mode::Look, "Look"))
            .on_hover_text(
                "Dragging turns the model: to draw from it, light it and place it. \
                 Switches with P.",
            )
            .clicked()
        {
            view.set_mode(Mode::Look);
        }
        if ui
            .add_enabled(
                mesh.has_uv,
                egui::Button::selectable(view.mode == Mode::Paint, "Paint"),
            )
            .on_hover_text(
                "Paint on the model with the brush in hand: the canvas is its texture. \
                 Space or the right button turns it. Switches with P.",
            )
            .on_disabled_hover_text("This model has no texture layout, so it cannot be painted")
            .clicked()
        {
            view.set_mode(Mode::Paint);
        }
        ui.separator();
        let quarter = std::f32::consts::FRAC_PI_2;
        for (label, yaw, pitch) in [
            ("Front", 0.0, 0.0),
            ("Side", quarter, 0.0),
            ("Top", 0.0, 1.55),
        ] {
            if ui
                .small_button(label)
                .on_hover_text(format!("See the model from the {}", label.to_lowercase()))
                .clicked()
            {
                view.camera.yaw = yaw;
                view.camera.pitch = pitch;
            }
        }
        if ui
            .small_button("Reset")
            .on_hover_text("The view as it was at first")
            .clicked()
        {
            view.camera = Camera {
                flat: view.camera.flat,
                ..Camera::default()
            };
        }
        ui.separator();
        for (wear, label, hint) in [
            (Wear::Own, "Own", "The model's own colors and textures"),
            (
                Wear::Canvas,
                "Canvas",
                "The canvas as the model's texture, updated while you paint",
            ),
            (Wear::Clay, "Clay", "Plain gray, to see light and form"),
        ] {
            let enabled = wear != Wear::Canvas || mesh.has_uv;
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::selectable(view.wear() == wear, label),
                )
                .on_hover_text(hint)
                .on_disabled_hover_text("This model has no texture layout for the canvas")
                .clicked()
            {
                view.set_wear(wear);
            }
        }
    });
}

/// A folding section of the panel. `open` opens or closes it this frame.
fn section(
    ui: &mut egui::Ui,
    title: &str,
    first_open: bool,
    open: Option<bool>,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::CollapsingHeader::new(egui::RichText::new(title).strong())
        .id_salt(("model section", title))
        .default_open(first_open)
        .open(open)
        .show(ui, add);
}

/// The panel beside or under the picture, in four folding sections. The
/// one the mode needs opens when the mode changes; each keeps how it was
/// left otherwise.
fn controls_ui(
    view: &mut ModelView,
    ui: &mut egui::Ui,
    mesh: &Mesh,
    canvas: [usize; 2],
    asked: &mut Asked,
) {
    let painting = view.mode == Mode::Paint;
    let changed = view.shown_mode.is_some_and(|m| m != view.mode);
    view.shown_mode = Some(view.mode);
    let when = |open: bool| changed.then_some(open);
    up_ui(view, ui);
    section(ui, "Texture", painting, when(painting), |ui| {
        texture_ui(view, ui, mesh, canvas, asked);
    });
    if has_parts(mesh) {
        let title = format!("Parts ({})", mesh.materials.len());
        section(ui, &title, true, None, |ui| parts_ui(view, ui, mesh, asked));
    }
    section(ui, "Light & camera", false, None, |ui| camera_ui(view, ui));
    section(ui, "Use in drawing", !painting, when(!painting), |ui| {
        drawing_ui(view, ui, asked);
    });
}

/// Which way is up, for a model from a format that doesn't say.
fn up_ui(view: &mut ModelView, ui: &mut egui::Ui) {
    let Some(up) = view.model.as_ref().and_then(|m| m.up) else {
        return;
    };
    // The one being turned to shows at once.
    let mut chosen = view.turning.as_ref().map_or(up, |(up, _)| *up);
    let free = view.turning.is_none() && !view.placing_layer() && !view.model_stroke;
    let changed = setting_row(ui, "Way up", |ui| {
        ui.add_enabled_ui(free, |ui| {
            crate::ui::widgets::segmented(ui, &mut chosen, &[(Up::Z, "Z up"), (Up::Y, "Y up")])
        })
        .inner
    });
    changed.response.on_hover_text(
        "STL and PLY files don't say which way is up. If the model lies on its back or \
         its face, choose the other.",
    );
    if changed.inner {
        view.turn_up(chosen);
    }
    if view.turning.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
}

fn texture_ui(
    view: &mut ModelView,
    ui: &mut egui::Ui,
    mesh: &Mesh,
    canvas: [usize; 2],
    asked: &mut Asked,
) {
    if !mesh.has_uv {
        ui.weak("This model has no texture coordinates, so the canvas cannot go on it.");
        return;
    }
    setting_row(ui, "Brush size", |ui| {
        crate::ui::widgets::segmented(
            ui,
            &mut view.texture_pixels,
            &[(false, "On screen"), (true, "Texture px")],
        );
    })
    .response
    .on_hover_text(
        "On screen: the brush is as wide on the model as it looks, wherever it paints. \
         Texture px: its size in canvas pixels, for exact work on small textures.",
    );
    if view.paint {
        let mut sharp = view.sharp(canvas);
        setting_row(ui, "", |ui| {
            if ui
                .checkbox(&mut sharp, "Sharp pixels")
                .on_hover_text("The texture's pixels stay square on the model, for pixel art")
                .changed()
            {
                view.sharp = Some(sharp);
            }
        });
    }
    setting_row(ui, "Layout", |ui| {
        ui.checkbox(&mut view.show_layout, "Show on canvas")
            .on_hover_text(
                "The model's UV layout as lines over the canvas; never part of the artwork",
            );
    });
    if view.show_layout {
        setting_row(ui, "Line color", |ui| layout_colors_ui(view, ui));
    }
    crate::model_paint::placement_ui(ui, &mut view.placement, &mut view.arranging, canvas);
    setting_row(ui, "Bleed edges", |ui| {
        let mut width = view.bleed.unwrap_or(BLEED);
        if ui
            .add_sized(
                [64.0, ui.spacing().interact_size.y],
                egui::DragValue::new(&mut width).range(1..=64).suffix(" px"),
            )
            .on_hover_text("How far past the islands the colors go")
            .changed()
        {
            view.bleed = Some(width);
        }
        asked.bleed = ui
            .add_enabled(view.place.is_none(), egui::Button::new("Bleed"))
            .on_hover_text(
                "Carries each island's edge colors outward onto a new layer, so a game \
                 engine's smaller texture copies do not pull in what lies around the islands",
            )
            .clicked();
    });
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(
            "Alt + click on the model picks a color; the Fill tool fills the island clicked.",
        )
        .small()
        .weak(),
    );
}

fn layout_colors_ui(view: &mut ModelView, ui: &mut egui::Ui) {
    let current = view.layout_color.unwrap_or(LAYOUT_COLOR);
    for (name, [r, g, b]) in LAYOUT_COLORS {
        let color = egui::Color32::from_rgba_unmultiplied(r, g, b, current.a());
        let chosen = current == color;
        let response = crate::workspace::color_swatch(ui, [r, g, b], chosen);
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
}

fn camera_ui(view: &mut ModelView, ui: &mut egui::Ui) {
    setting_row(ui, "Shading", |ui| {
        egui::ComboBox::from_id_salt("model shading")
            .selected_text(view.look.shading.name())
            .show_ui(ui, |ui| {
                for shading in Shading::ALL {
                    ui.selectable_value(&mut view.look.shading, shading, shading.name());
                }
            });
    });
    let mut degrees = view.camera.field.to_degrees();
    let was = degrees;
    let field = setting_row(ui, "Field of view", |ui| {
        ui.add_enabled_ui(!view.camera.flat, |ui| {
            degrees_slider(ui, &mut degrees, 10.0..=100.0)
        })
        .inner
    })
    .inner
    .on_hover_text("Wide exaggerates perspective, narrow flattens it");
    if crate::model_layer_ui::used(&field, was, degrees) {
        // The model keeps its size while the perspective changes.
        let field = degrees.to_radians();
        let ratio = (view.camera.field / 2.0).tan() / (field / 2.0).tan();
        view.camera.distance = (view.camera.distance * ratio).clamp(0.05, 40.0);
        view.camera.field = field;
    }
    setting_row(ui, "", |ui| {
        ui.checkbox(&mut view.camera.flat, "No perspective")
            .on_hover_text("Parallel lines stay parallel");
    });
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(
            "Move the light with the sparkle at the picture's edge, or the right button in Look.",
        )
        .small()
        .weak(),
    );
}

fn drawing_ui(view: &mut ModelView, ui: &mut egui::Ui, asked: &mut Asked) {
    // The main ways in first, full width, so each reads as a choice.
    let wide = |ui: &egui::Ui| [room(ui), ui.spacing().interact_size.y + 4.0];
    asked.place = ui
        .add_enabled_ui(!view.placing_layer() && view.turning.is_none(), |ui| {
            ui.add_sized(wide(ui), egui::Button::new("Place as 3D layer"))
        })
        .inner
        .on_hover_text(
            "A 3D layer framed as here: the model is kept in the project, and its \
             view, light and look can be changed later with the Pointer tool",
        )
        .clicked();
    if view.layer_match {
        asked.apply = ui
            .add_sized(wide(ui), egui::Button::new("Apply to selected 3D layer"))
            .on_hover_text("Gives the selected 3D layer this view, light and look")
            .clicked();
    }
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        let count = if view.shading_guides { 2.0 } else { 1.0 };
        let size = [
            (room(ui) - gap * (count - 1.0)) / count,
            ui.spacing().interact_size.y,
        ];
        asked.picture = ui
            .add_enabled_ui(view.place.is_none(), |ui| {
                ui.add_sized(size, egui::Button::new("Place as picture"))
            })
            .inner
            .on_hover_text(
                "Draws this view on a new plain layer, as it looks here (wearing the \
                 canvas too, in Paint), to paint over freely",
            )
            .clicked();
        if view.shading_guides {
            asked.guide = ui
                .add_enabled_ui(view.place.is_none(), |ui| {
                    ui.add_sized(size, egui::Button::new("Shading guide"))
                })
                .inner
                .on_hover_text(
                    "A layer of the shadows this light casts on the model, as see-through \
                     dark over the lit parts, to paint light and shadow from",
                )
                .clicked();
        }
    });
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
}

/// One row of the parts list: a chip of the part's color, its name, and
/// whether it has a folder yet.
fn part_row(
    ui: &mut egui::Ui,
    selected: bool,
    chip: Option<[u8; 3]>,
    name: &str,
    folder: Option<bool>,
) -> egui::Response {
    let height = 24.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let visuals = ui.style().interact_selectable(&response, selected);
    let painter = ui.painter().with_clip_rect(rect);
    if selected {
        painter.rect_filled(rect, 4.0, ui.visuals().selection.bg_fill);
    } else if response.hovered() {
        painter.rect_filled(rect, 4.0, visuals.weak_bg_fill);
    }
    let ink = if selected {
        ui.visuals().selection.stroke.color
    } else {
        visuals.text_color()
    };
    let mut x = rect.left() + 8.0;
    if let Some([r, g, b]) = chip {
        let square =
            egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 6.0), egui::vec2(12.0, 12.0));
        painter.rect_filled(square, 3.0, egui::Color32::from_rgb(r, g, b));
        painter.rect_stroke(
            square,
            3.0,
            egui::Stroke::new(1.0_f32, ink.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        x += 20.0;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    painter.text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        font,
        ink,
    );
    if let Some(has) = folder {
        let icon = if has {
            crate::icons::Icon::Folder
        } else {
            crate::icons::Icon::Plus
        };
        let at = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 14.0, rect.center().y),
            egui::vec2(14.0, 14.0),
        );
        crate::icons::paint(&painter, at, icon, ink.gamma_multiply(0.8));
    }
    response
}

/// Which part is being painted: the whole model, or one part alone in a
/// folder of its name.
fn parts_ui(view: &mut ModelView, ui: &mut egui::Ui, mesh: &Mesh, asked: &mut Asked) {
    if part_row(ui, view.focus.is_none(), None, "Whole model", None)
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
                "Makes a folder named \"{name}\" in Layers and selects it: what is in it \
                 paints only this part"
            )
        };
        let chip = mesh.materials[material as usize].color;
        if part_row(
            ui,
            view.focus == Some(material),
            Some(chip),
            &name,
            Some(linked),
        )
        .on_hover_text(hint)
        .clicked()
        {
            asked.part = Some(Some(material));
        }
    }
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
            "Or click a part on the model in Look. Each part paints from a folder of its name.",
        )
        .small()
        .weak(),
    );
}

/// The pucks at the picture's edge: turn, move, zoom and light by dragging
/// them, so a pen alone needs no other button. Gives whether the view moved.
fn pucks_ui(view: &mut ModelView, ui: &mut egui::Ui, rect: egui::Rect) -> bool {
    use crate::icons::Icon;
    let mut moved = false;
    let x = rect.right() - PUCK - PUCK_GAP;
    let mut y = rect.top() + PUCK_GAP;
    let turn = std::f32::consts::PI / rect.size().min_elem().max(1.0);
    let size = [rect.width(), rect.height()].map(|v| v.max(1.0) as usize);
    for (index, (icon, hint)) in [
        (Icon::RotateRight, "Drag to turn the model"),
        (Icon::Move, "Drag to move the model"),
        (Icon::ZoomIn, "Closer; or drag up and down"),
        (Icon::ZoomOut, "Farther; or drag up and down"),
        (Icon::Effects, "Drag to move the light"),
    ]
    .into_iter()
    .enumerate()
    {
        let at = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(PUCK, PUCK));
        y += PUCK + 4.0;
        if !rect.contains_rect(at) || rect.width() < PUCK * 4.0 {
            break;
        }
        view.controls.push(at);
        let response = ui
            .interact(
                at,
                ui.id().with(("model puck", index)),
                egui::Sense::click_and_drag(),
            )
            .on_hover_text(hint);
        let visuals = ui.style().interact(&response);
        let fill = if response.hovered() || response.dragged() {
            visuals.bg_fill
        } else {
            ui.visuals().window_fill.gamma_multiply(0.85)
        };
        ui.painter().rect_filled(at, 6.0, fill);
        ui.painter().rect_stroke(
            at,
            6.0,
            ui.visuals().widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Inside,
        );
        crate::icons::paint(ui.painter(), at.shrink(7.0), icon, visuals.fg_stroke.color);
        let by = response.drag_delta();
        match index {
            0 if by != egui::Vec2::ZERO => {
                view.camera.orbit([by.x * turn, by.y * turn]);
                moved = true;
            }
            1 if by != egui::Vec2::ZERO => {
                view.camera.pan([by.x, by.y], size);
                moved = true;
            }
            2 | 3 => {
                if response.clicked() {
                    view.camera.zoom(if index == 2 { 1.25 } else { 0.8 });
                }
                if by.y != 0.0 {
                    view.camera.zoom((-by.y * 0.01).exp());
                    moved = true;
                }
            }
            4 if by != egui::Vec2::ZERO => {
                let [yaw, pitch] = &mut view.look.light;
                *yaw = (*yaw + by.x * turn).rem_euclid(std::f32::consts::TAU);
                *pitch = (*pitch - by.y * turn).clamp(-1.55, 1.55);
            }
            _ => {}
        }
    }
    moved
}

/// Asked once when a model with a texture layout opens: what it is for.
fn chooser_ui(view: &mut ModelView, ui: &mut egui::Ui, rect: egui::Rect) {
    let size = egui::vec2((rect.width() - 24.0).min(320.0), 84.0);
    if size.x < 160.0 || rect.height() < size.y + 24.0 {
        return;
    }
    let at = egui::Rect::from_center_size(rect.center(), size);
    view.controls.push(at);
    // A child of its own, so the panel beside keeps its place.
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
    {
        let ui = &mut child;
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(size.x - 16.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("What is this model for?").strong());
                ui.horizontal(|ui| {
                    if ui
                        .button("Draw from it")
                        .on_hover_text("Turn it, light it, place it as a layer")
                        .clicked()
                    {
                        view.set_mode(Mode::Look);
                    }
                    if ui
                        .button("Paint its texture")
                        .on_hover_text("The canvas becomes its texture; paint on it")
                        .clicked()
                    {
                        view.set_mode(Mode::Paint);
                    }
                });
            });
        });
    }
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
    view.picture_layer = Some(ui.layer_id());
    view.controls.clear();
    let pixels = rect.size() * ui.ctx().pixels_per_point();
    let scale = (MAX_PICTURE / pixels.max_elem()).min(1.0);
    let size = [pixels.x, pixels.y].map(|v| ((v * scale).round() as usize).max(1));
    if let Some((_, texture)) = &view.picture {
        let all = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), rect, all, egui::Color32::WHITE);
    }
    // Painting on the model takes the pen's packets (`Dudel::model_pen`);
    // here only the view moves. In Look the pen turns the model, the middle
    // button moves it and the right one moves the light. In Paint, Space or
    // Alt with the pen, or the right button, turns it.
    let painting = view.painting();
    let (space, alt) = ui.input(|i| (i.key_down(egui::Key::Space), i.modifiers.alt));
    let space = space && !ui.ctx().wants_keyboard_input();
    let free = view.pen.is_none() && !view.model_stroke;
    let by = response.drag_delta();
    let mut moved = false;
    if by != egui::Vec2::ZERO {
        let drag = if response.dragged_by(egui::PointerButton::Middle) {
            Some(Drag::Move)
        } else if response.dragged_by(egui::PointerButton::Secondary) {
            Some(if painting { Drag::Turn } else { Drag::Light })
        } else if !painting || ((space || alt) && free) {
            Some(Drag::Turn)
        } else {
            None
        };
        moved = drag.is_some();
        // Across the picture is half a turn.
        let turn = std::f32::consts::PI / rect.size().min_elem().max(1.0);
        match drag {
            Some(Drag::Turn) => view.camera.orbit([by.x * turn, by.y * turn]),
            Some(Drag::Move) => view.camera.pan(
                [by.x, by.y],
                [
                    rect.width().max(1.0) as usize,
                    rect.height().max(1.0) as usize,
                ],
            ),
            Some(Drag::Light) => {
                let [yaw, pitch] = &mut view.look.light;
                *yaw = (*yaw + by.x * turn).rem_euclid(std::f32::consts::TAU);
                *pitch = (*pitch - by.y * turn).clamp(-1.55, 1.55);
            }
            None => {}
        }
    }
    // Alt + click takes the color seen there, as on the canvas.
    if alt
        && response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        asked.pick = Some(at);
    }
    // A click picks the part under it to paint.
    if has_parts(mesh)
        && !painting
        && !alt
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
    moved |= pucks_ui(view, ui, rect);
    if view.chooser {
        chooser_ui(view, ui, rect);
    }
    (size, moved)
}

impl Dudel {
    pub(crate) fn open_model(&mut self, path: PathBuf) {
        self.model_view.open = true;
        let name = crate::image_paste::file_name(&path);
        self.model_view.error = None;
        self.model_view.load = Some((name, background::spawn(move || Mesh::load(&path))));
    }

    pub(crate) fn ask_for_model(&mut self) {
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
                Ok(loaded) => {
                    view.show(name, loaded.mesh);
                    view.notes = loaded.notes;
                    if let Some(model) = &mut view.model {
                        model.up = loaded.up;
                    }
                    view.keep_model();
                }
                Err(error) => view.error = Some(error),
            }
        }
        if view
            .turning
            .as_ref()
            .is_some_and(|(_, j)| wait || j.is_finished())
            && let Some((up, job)) = view.turning.take()
        {
            match job.join() {
                Ok(mesh) => view.turned(up, mesh),
                Err(_) => view.error = Some("The model could not be turned".into()),
            }
        }
        if view.draw.as_ref().is_some_and(|j| wait || j.is_finished())
            && let Some(job) = view.draw.take()
        {
            match joined(job.join()) {
                Ok(drawn) => {
                    // Only pictures drawn while moving set the pace.
                    if view.draw_moving {
                        view.pace.note(drawn.took);
                    }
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
                    view.hits = drawn.key.hits.then_some(HitBuffer {
                        camera: drawn.key.camera,
                        size: drawn.key.size,
                        ids: drawn.hits,
                    });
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
        if view
            .storing
            .as_ref()
            .is_some_and(|(_, j)| wait || j.is_finished())
            && let Some((storing, job)) = view.storing.take()
        {
            match joined(job.join()) {
                Ok(stored) => {
                    let same = view
                        .model
                        .as_mut()
                        .filter(|m| Arc::ptr_eq(&m.mesh, &stored.mesh));
                    if let Some(model) = same {
                        model.stored = Some(stored.clone());
                        match storing {
                            Storing::Keep => {}
                            Storing::Layer => self.add_model_layer(stored),
                        }
                    }
                }
                Err(error) => self.status = format!("3D model: {error}"),
            }
        }
        let view = &mut self.model_view;
        if view.place.as_ref().is_some_and(|j| wait || j.is_finished())
            && let Some(job) = view.place.take()
        {
            let name = view.model.as_ref().map(|m| m.name.clone());
            let name = name.unwrap_or_else(|| "3D model".into());
            let name = match std::mem::take(&mut view.placing) {
                Placing::Guide => format!("Shading guide · {name}"),
                Placing::Bleed => format!("Bleed edges · {name}"),
                Placing::Model => name,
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
        // Moving, the picture is drawn at the pace a slow computer keeps up
        // with; still, in full.
        let size = if moving { view.pace.size(size) } else { size };
        let key = view.key(canvas, size, moving);
        let shown = view.picture.as_ref().map(|(key, _)| *key);
        if view.draw.is_none() && view.error.is_none() && shown != Some(key) {
            let mesh = model.mesh.clone();
            let texture = view.texture.clone();
            let fresh = key.paint.and_then(|(wanted, _)| {
                texture
                    .as_ref()
                    .is_none_or(|(have, _)| *have != wanted)
                    .then_some(wanted)
            });
            let doc = fresh.map(|wanted| {
                // Only canvas pixels changed, on textures of the same size
                // and folders: just those pixels are made again. Effects
                // reach past what changed, so they make it all.
                let patch = match (&texture, view.dirty) {
                    (Some((have, painted)), Some(rect))
                        if !view.dirty_whole
                            && have.1 == wanted.1
                            && painted.links_hash == view.links_hash
                            && !self.doc.needs_expansion() =>
                    {
                        Some(rect)
                    }
                    _ => None,
                };
                view.dirty = None;
                view.dirty_whole = false;
                Canvas {
                    doc: self.doc.clone(),
                    links: view.links.clone(),
                    links_hash: view.links_hash,
                    patch,
                }
            });
            let repaint = ctx.clone();
            // Drawing the canvas onto the model is not the model's pace.
            view.draw_moving = moving && doc.is_none();
            view.draw = Some(background::spawn(move || {
                let drawn = draw(&mesh, key, doc, texture);
                repaint.request_repaint();
                drawn
            }));
        }
        // While painting, come back for the next update.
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
        self.note_model_marker(painter, view);
        self.paint_model_arrange(painter, view);
        self.paint_model_ghost(painter, view, painter.ctx().cumulative_frame_nr());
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

    /// Notes the canvas point under the pointer, for the marker on the model
    /// that shows where it is there.
    fn note_model_marker(&self, painter: &egui::Painter, view: crate::view::View) {
        let model = &self.model_view;
        if !model.paint || model.ghost.is_some() || !self.model_shown() {
            return;
        }
        let ctx = painter.ctx();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        if !painter.clip_rect().contains(pos) || ctx.layer_id_at(pos) != Some(painter.layer_id()) {
            return;
        }
        let at = view.to_doc(pos);
        if at.x >= 0.0
            && at.y >= 0.0
            && at.x < self.doc.width as f32
            && at.y < self.doc.height as f32
        {
            model
                .marker
                .set(Some(([at.x, at.y], ctx.cumulative_frame_nr())));
        }
    }

    /// Takes the color the model shows at `pos` on its picture.
    fn pick_on_model(&mut self, pos: egui::Pos2) {
        let canvas = [self.doc.width, self.doc.height];
        let Some((surface, uv)) = self.model_view.surface_once(pos, canvas) else {
            self.status = "No model there to pick a color from".into();
            return;
        };
        match self.model_view.seen_color(&surface, uv, &self.doc) {
            Some(color) => {
                self.color = color;
                self.status = "Color sampled from the model".into();
            }
            None => self.status = "Clay shows no colors; choose Own or Canvas to pick".into(),
        }
    }

    /// Carries the texture's colors past its islands' edges, on a new layer:
    /// game engines' smaller copies of a texture then find the island's
    /// colors around it, not the background.
    fn bleed_edges(&mut self) {
        let canvas = [self.doc.width, self.doc.height];
        let view = &mut self.model_view;
        let Some(model) = &view.model else {
            return;
        };
        if !model.mesh.has_uv {
            return;
        }
        let mesh = model.mesh.clone();
        let placement = view.placement;
        let width = view.bleed.unwrap_or(BLEED) as usize;
        let doc = self.doc.clone();
        view.placing = Placing::Bleed;
        view.place = Some(background::spawn(move || {
            let size = canvas.map(|v| v as f32);
            let triangles: Vec<[[f32; 2]; 3]> = mesh
                .triangles
                .iter()
                .map(|t| {
                    t.map(|v| {
                        let at = placement.apply(mesh.vertices[v as usize].uv);
                        [at[0] * size[0], at[1] * size[1]]
                    })
                })
                .collect();
            let inside = dudel_core::uv_islands::cover(canvas, &triangles, 0);
            let (rgba, _) = doc.composite_reduced(1, false, || Ok(()))?;
            let (carried, any) = dudel_core::uv_islands::bleed(&rgba, &inside, canvas, width);
            if !any {
                return Err("The layout leaves no room around its islands".into());
            }
            cut(&carried, canvas).ok_or_else(|| "Nothing to carry past the edges".into())
        }));
        self.status = "Carrying colors past the islands' edges…".into();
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
        key.hits = false;
        view.placing = Placing::Guide;
        view.place = Some(background::spawn(move || {
            let mut drawn = draw(&mesh, key, None, None)?;
            shadows_only(&mut drawn.rgba);
            cut(&drawn.rgba, canvas).ok_or_else(|| "The model is out of view".into())
        }));
        self.status = "Drawing the shading guide…".into();
    }

    /// Records the window's model, view and texture placement in a copy of
    /// the document being saved, so the project opens with it.
    pub(crate) fn model_window_record(&self, document: &mut Document) {
        let view = &self.model_view;
        let kept = view.model.as_ref().and_then(|m| m.stored.clone());
        document.model_window = kept.as_ref().map(|stored| model_layer::WindowModel {
            model: stored.key.clone(),
            view: self.layer_view([document.width, document.height]),
            paint: view.paint,
            placement: view.placement,
            up: view.model.as_ref().and_then(|m| m.up),
        });
        if let Some(stored) = kept {
            document.models.entry(stored.key.clone()).or_insert(stored);
        }
    }

    /// Brings back the window's model as the project last kept it.
    pub(crate) fn restore_model_window(&mut self) {
        let Some(window) = self.doc.model_window.clone() else {
            return;
        };
        let Some(stored) = self.doc.models.get(&window.model).cloned() else {
            return;
        };
        let view = &mut self.model_view;
        let has_uv = stored.mesh.has_uv;
        view.show_shared(stored.name.clone(), stored.mesh.clone(), Some(stored));
        if let Some(model) = &mut view.model {
            model.up = window.up;
        }
        view.open = true;
        view.chooser = false;
        view.camera = window.view.camera;
        view.look.shading = window.view.shading;
        view.look.light = window.view.light;
        view.look.clay = window.view.clay;
        view.sharp = Some(window.view.sharp);
        view.paint = window.paint && has_uv;
        view.mode = if view.paint { Mode::Paint } else { Mode::Look };
        view.placement = window.placement;
    }

    /// Shows a 3D layer's model in the window, seen as the layer sees it.
    pub(crate) fn open_model_layer_in_window(&mut self, index: usize) {
        let Some(record) = self.doc.layers.get(index).and_then(|l| l.model.clone()) else {
            return;
        };
        let Some(stored) = self.doc.models.get(&record.model).cloned() else {
            return;
        };
        let name = self.doc.layers[index].name.clone();
        let same = self
            .model_view
            .model
            .as_ref()
            .and_then(|m| m.stored.as_ref())
            .is_some_and(|s| s.key == stored.key);
        let view = &mut self.model_view;
        if !same {
            view.show_shared(name, stored.mesh.clone(), Some(stored));
        }
        view.open = true;
        view.chooser = false;
        view.mode = Mode::Look;
        view.camera = record.view.camera;
        view.look.shading = record.view.shading;
        view.look.light = record.view.light;
        view.look.clay = record.view.clay;
        view.sharp = Some(record.view.sharp);
        view.paint = false;
    }

    /// The window's view as a 3D layer's.
    fn layer_view(&self, canvas: [usize; 2]) -> model_layer::View {
        let view = &self.model_view;
        model_layer::View {
            camera: view.camera,
            shading: view.look.shading,
            light: view.look.light,
            clay: view.look.clay,
            sharp: view.sharp(canvas),
        }
    }

    /// Places the model as a 3D layer, once it is ready to keep.
    fn place_model_layer(&mut self) {
        let view = &mut self.model_view;
        let Some(model) = &view.model else {
            return;
        };
        if let Some(stored) = model.stored.clone() {
            self.add_model_layer(stored);
            return;
        }
        if let Some((storing, _)) = &mut view.storing {
            // Made ready already: placed as soon as it is.
            *storing = Storing::Layer;
            self.status = "Making the model ready to keep in the project…".into();
            return;
        }
        let (name, mesh) = (model.name.clone(), model.mesh.clone());
        view.storing = Some((
            Storing::Layer,
            background::spawn(move || StoredModel::new(&name, mesh).map(Arc::new)),
        ));
        self.status = "Making the model ready to keep in the project…".into();
    }

    fn add_model_layer(&mut self, stored: Arc<StoredModel>) {
        let view = self.layer_view([self.doc.width, self.doc.height]);
        let name = self
            .model_view
            .model
            .as_ref()
            .map_or_else(|| stored.name.clone(), |m| m.name.clone());
        self.finish_layer_rename(true);
        self.close_input_gestures();
        self.dispatch_document_edit(
            crate::document_edits::Edit::NewModel {
                id: crate::document::LayerId::new(),
                name,
                model: model_layer::Shared(stored),
                view,
            },
            "New 3D layer: change its view with the Pointer tool (O)",
            "No 3D layer created",
        );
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
        key.hits = false;
        // Made afresh: the placed layer never wears a texture mid-update.
        let doc = key.paint.map(|_| Canvas {
            doc: self.doc.clone(),
            links: view.links.clone(),
            links_hash: view.links_hash,
            patch: None,
        });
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
    pub(crate) fn set_model_ruler(&mut self, on: bool) {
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
        self.poll_model_turn(ctx);
        self.wake_for_model_edits(ctx);
        let key = self
            .active_model_layer()
            .and_then(|i| self.doc.layers[i].model.as_ref().map(|m| m.model.clone()));
        self.model_view.layer_match = key.is_some_and(|key| {
            self.model_view
                .model
                .as_ref()
                .and_then(|m| m.stored.as_ref())
                .is_some_and(|s| s.key == key)
        });
        self.end_stale_model_stroke(ctx);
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
        let mut window = egui::Window::new("3D model")
            .open(&mut open)
            .default_width(780.0)
            .default_height(560.0)
            .min_width(300.0);
        // Side by side, or back: placed once, then the artist's again.
        if let Some(rect) = self.model_view.place_window.take() {
            window = window.current_pos(rect.min).fixed_size(rect.size());
            ctx.request_repaint();
        }
        let shown = window.show(ctx, |ui| self.model_view_contents(ctx, ui));
        self.model_view.window_rect = shown.map(|s| s.response.rect);
        self.model_view.open = open;
    }

    /// Whether the canvas and the model are side by side.
    pub(crate) fn model_side_by_side(&self) -> bool {
        if self.docked() {
            self.ui_layout.docks.side_by_side(self.interface.layout)
        } else {
            self.model_view.side_before.is_some()
        }
    }

    /// The canvas and the 3D model as two halves, the model on the right;
    /// again, everything back as it was.
    pub(crate) fn toggle_model_side_by_side(&mut self) {
        let on = !self.model_side_by_side();
        if self.docked() {
            self.ui_layout
                .docks
                .set_side_by_side(self.interface.layout, on);
        } else if on {
            let area = self.canvas_area;
            if area.width() < 200.0 {
                return;
            }
            let view = &mut self.model_view;
            view.open = true;
            view.side_before = Some(view.window_rect.unwrap_or(egui::Rect::from_min_size(
                area.center(),
                egui::vec2(780.0, 560.0),
            )));
            // The canvas's right half. The window is placed by its outer
            // corner and sized by its contents: less its title and margins.
            let half = egui::Rect::from_min_max(egui::pos2(area.center().x, area.top()), area.max)
                .shrink(8.0);
            let frame = egui::vec2(28.0, 76.0);
            view.place_window = Some(egui::Rect::from_min_size(
                half.min,
                (half.size() - frame).max(egui::vec2(300.0, 200.0)),
            ));
        } else {
            self.model_view.place_window = self.model_view.side_before.take();
        }
        self.status = if on {
            "The canvas and the 3D model side by side"
        } else {
            "The 3D model back where it was"
        }
        .into();
    }

    /// P: look at the model, or paint it.
    pub(crate) fn toggle_model_mode(&mut self) {
        let view = &mut self.model_view;
        let mode = match view.mode() {
            Mode::Look => Mode::Paint,
            Mode::Paint => Mode::Look,
        };
        view.set_mode(mode);
        self.status = match mode {
            Mode::Paint => "3D model: Paint — the pen paints the model",
            Mode::Look => "3D model: Look — the pen turns the model",
        }
        .into();
    }

    /// The 3D model window's or palette's contents, and what they asked for.
    pub(crate) fn model_view_contents(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.model_view.shading_guides = self.extras.shading_guide;
        let side_by_side = self.model_side_by_side();
        let mut asked = Asked::default();
        let canvas = [self.doc.width, self.doc.height];
        let mut picture = None;
        (|| {
            {
                let view = &mut self.model_view;
                ui.horizontal(|ui| {
                    asked.open = ui
                        .button("Open model…")
                        .on_hover_text("A .glb, .gltf, .obj, .fbx, .stl or .ply file")
                        .clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let more =
                            crate::icons::button(ui, crate::icons::Icon::More, 24.0, false, true)
                                .on_hover_text("Side by side with the canvas");
                        egui::Popup::menu(&more).show(|ui| {
                            let mut on = side_by_side;
                            if ui
                                .checkbox(&mut on, "Side by side")
                                .on_hover_text(
                                    "The canvas and the model as two halves, the model on the \
                                     right. Again to put everything back.",
                                )
                                .clicked()
                            {
                                asked.side_by_side = true;
                            }
                        });
                        if let Some((name, _)) = &view.load {
                            ui.spinner();
                            ui.label(format!("Opening {name}…"));
                        } else if let Some(model) = &view.model {
                            ui.add(egui::Label::new(&model.name).truncate());
                        }
                    });
                });
                if let Some(error) = &view.error {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
                if !view.notes.is_empty() {
                    let mut seen = false;
                    ui.horizontal_top(|ui| {
                        seen = ui.small_button("OK").clicked();
                        ui.add(egui::Label::new(view.notes.join("\n")).wrap());
                    });
                    if seen {
                        view.notes.clear();
                    }
                }
                let Some(model) = &view.model else {
                    ui.add_space(4.0);
                    ui.label("Open a 3D model to draw from it, or to see this canvas on it as its texture while you paint.");
                    ui.weak("Models stay separate from the project. You can also drop a .glb, .gltf, .obj, .fbx, .stl or .ply file on the window.");
                    return;
                };
                let mesh = model.mesh.clone();
                toolbar_ui(view, ui, &mesh);
                // The picture beside the controls when there is room, else
                // the controls under it.
                let wide = ui.available_width() >= PANEL + 240.0;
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
                                .id_salt("model controls")
                                .max_height(height)
                                .auto_shrink([false, true])
                                .show(ui, |ui| controls_ui(view, ui, &mesh, canvas, &mut asked));
                        });
                    });
                } else {
                    let height = (ui.available_height() * 0.6).max(160.0);
                    let area = egui::vec2(ui.available_width().max(120.0), height);
                    picture = Some(picture_ui(view, ui, &mesh, canvas, area, &mut asked));
                    egui::ScrollArea::vertical()
                        .id_salt("model controls")
                        .auto_shrink([false, true])
                        .show(ui, |ui| controls_ui(view, ui, &mesh, canvas, &mut asked));
                }
            }
        })();
        if let Some((size, moving)) = picture {
            self.model_pen(ctx);
            self.paint_model_tip(ctx);
            let canvas = [self.doc.width, self.doc.height];
            self.model_view.paint_marker(ctx, canvas);
            self.pump_model(ctx, size, moving);
            self.pump_layout(ctx);
        } else {
            self.model_view.picture_rect = None;
            self.model_view.ghost = None;
        }
        if asked.open {
            self.ask_for_model();
        }
        if asked.side_by_side {
            self.toggle_model_side_by_side();
        }
        if asked.place {
            self.place_model_layer();
        }
        if asked.picture {
            self.place_model();
        }
        if asked.apply
            && let Some(index) = self.active_model_layer()
        {
            let view = self.layer_view([self.doc.width, self.doc.height]);
            let id = self.doc.layers[index].id;
            self.set_model_view(id, view, "Gave the 3D layer the window's view");
        }
        if asked.guide && self.extras.shading_guide {
            self.place_shading_guide();
        }
        if let Some(part) = asked.part {
            self.paint_part(part);
        }
        if let Some(at) = asked.pick {
            self.pick_on_model(at);
        }
        if asked.bleed {
            self.bleed_edges();
        }
        if let Some(on) = asked.ruler {
            self.set_model_ruler(on);
        } else {
            self.follow_model_ruler();
        }
        self.wake_for_model_edits(ctx);
    }

    /// A 3D layer's edit sent this frame, from this window, the Pointer's
    /// panel or the canvas, after the queue was looked at: come back for it,
    /// or the canvas and the Navigator keep the old picture until something
    /// else asks for a frame.
    fn wake_for_model_edits(&self, ctx: &egui::Context) {
        if self.render_queue.busy() {
            ctx.request_repaint_after(Duration::from_millis(8));
        }
    }

    /// A ball in two parts wearing the canvas, for screenshots.
    /// The model fixture with its layout placed on part of the canvas, being
    /// arranged, and the picture ready to paint on.
    /// The model fixture ready to paint on, the pen hovering on the ball
    /// where it turns away, so the tip lies on the surface.
    pub(crate) fn model_paint_capture_fixture(&mut self) {
        self.model_capture_fixture();
        self.set_model_ruler(false);
        self.model_view.set_mode(Mode::Paint);
        self.model_view.capture_hover = Some([0.36, 0.42]);
        self.brush.size = 48.0;
    }

    /// A tower from an STL file, which doesn't say which way is up.
    pub(crate) fn model_up_capture_fixture(&mut self) {
        self.model_view.wait = true;
        let mut tower = mesh::sphere(24);
        tower.has_uv = false;
        for vertex in &mut tower.vertices {
            vertex.at[0] *= 0.5;
            vertex.at[2] *= 0.5;
        }
        self.model_view.show("statue.stl".into(), tower);
        if let Some(model) = &mut self.model_view.model {
            model.up = Some(Up::Z);
        }
    }

    /// A model whose files were not all found.
    pub(crate) fn model_notes_capture_fixture(&mut self) {
        self.model_capture_fixture();
        self.model_view.notes = vec![
            "Missing material file \u{201c}robot.mtl\u{201d}".into(),
            "Missing texture \u{201c}robot_color.png\u{201d}".into(),
        ];
    }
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
        self.model_view.set_mode(Mode::Paint);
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
        self.model_view.chooser = false;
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
            events: events.clone(),
            ..Default::default()
        };
        // The pen's packets for the frame, as the app makes them.
        app.frame_packets = app.input.packets(&events);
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
        app.model_view.set_mode(Mode::Paint);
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
            ..Default::default()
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
            ModelPoint::default(),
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

    /// A ball ready to paint on a square canvas, its picture shown.
    fn painting_ball(side: usize) -> (Dudel, egui::Context, f64) {
        let mut app = with_ball();
        app.doc = Document::new(side, side);
        app.model_view.open = true;
        app.model_view.paint = true;
        app.model_view.set_mode(Mode::Paint);
        app.brush.pressure_size = false;
        app.brush.size = 24.0;
        let ctx = egui::Context::default();
        let mut time = 0.0;
        for _ in 0..6 {
            time += 0.05;
            frame_with(&mut app, &ctx, vec![], time);
        }
        (app, ctx, time)
    }

    /// A mouse stroke across the picture, `by` points from its middle.
    fn stroke_from_middle(app: &mut Dudel, ctx: &egui::Context, time: &mut f64, by: egui::Vec2) {
        let center = app.model_view.picture_rect.unwrap().center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let events = [
            vec![egui::Event::PointerMoved(center), button(center, true)],
            vec![egui::Event::PointerMoved(center + by)],
            vec![button(center + by, false)],
        ];
        for events in events {
            *time += 0.05;
            frame_with(app, ctx, events, *time);
        }
        crate::workflow_tests::finish_jobs(app);
    }

    #[test]
    fn the_brush_keeps_its_size_on_screen_however_large_the_texture() {
        let mut widths = Vec::new();
        for side in [512, 1024] {
            let (mut app, ctx, mut time) = painting_ball(side);
            assert!(
                app.model_view.hits.is_some(),
                "the picture keeps a hit buffer"
            );
            let center = app.model_view.picture_rect.unwrap().center();
            let surface = app
                .model_view
                .surface(center, [side, side])
                .expect("the ball is under the middle");
            stroke_from_middle(&mut app, &ctx, &mut time, egui::vec2(16.0, 0.0));
            assert!(!app.model_view.model_stroke && !app.stroking);
            // Across the line, at the middle's column on the canvas.
            let [x, y] = surface.at.map(|v| v as usize);
            let layer = &app.doc.layers[app.doc.active];
            let painted = |y: usize| layer.pixels.rgba(y * side + x)[3] > 0;
            assert!(painted(y), "paint under the pen");
            let mut width = 1;
            while y >= width && painted(y - width) {
                width += 1;
            }
            let mut below = 1;
            while y + below < side && painted(y + below) {
                below += 1;
            }
            let width = (width + below - 1) as f32;
            // About the brush's 24 points on screen.
            let on_screen = width / surface.spread();
            assert!(
                (20.0..=28.0).contains(&on_screen),
                "{on_screen} points wide"
            );
            widths.push(width);
        }
        // Twice the texture, twice the canvas pixels for the same line.
        let ratio = widths[1] / widths[0];
        assert!((1.6..=2.4).contains(&ratio), "{widths:?}");
    }

    #[test]
    fn a_dab_on_a_seam_paints_both_sides_of_it() {
        let (mut app, ctx, mut time) = painting_ball(512);
        // Facing the ball's seam: its texture's left and right edges meet
        // down the middle of the picture.
        app.model_view.camera.yaw = 0.0;
        app.model_view.camera.pitch = 0.0;
        for _ in 0..4 {
            time += 0.05;
            frame_with(&mut app, &ctx, vec![], time);
        }
        let center = app.model_view.picture_rect.unwrap().center();
        let main = app.model_view.surface(center, [512, 512]).unwrap();
        let points = app.model_view.pen_points(
            crate::stroke::Sample {
                x: center.x,
                y: center.y,
                pressure: 1.0,
                ..Default::default()
            },
            true,
            true,
            [512, 512],
            24.0,
        );
        assert_eq!(
            points[0].others.len(),
            1,
            "one other side: {:?}",
            points[0].others
        );
        let other = points[0].others[0].0;
        assert!(
            (other[0] - main.at[0]).abs() > 400.0 && (other[1] - main.at[1]).abs() < 8.0,
            "the other edge of the canvas, the same row: {other:?} {:?}",
            main.at
        );
        app.model_view.pen = None;
        // A tap on the seam: both edges of the canvas get paint, and the
        // middle of the canvas none.
        app.model_paint(points);
        crate::workflow_tests::finish_jobs(&mut app);
        let y = main.at[1] as usize;
        let layer = &app.doc.layers[app.doc.active];
        let alpha = |x: usize| layer.pixels.rgba(y * 512 + x)[3];
        assert!(
            alpha(1) > 0 && alpha(510) > 0,
            "{} {}",
            alpha(1),
            alpha(510)
        );
        assert_eq!(alpha(256), 0);
        assert!(app.history.can_undo());
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        assert!(!app.history.can_undo(), "one stroke, one undo step");
    }

    #[test]
    fn a_quick_pen_movement_follows_the_surface_in_short_steps() {
        let (mut app, _ctx, _) = painting_ball(256);
        let center = app.model_view.picture_rect.unwrap().center();
        let sample = |x: f32| crate::stroke::Sample {
            x,
            y: center.y,
            pressure: 0.5,
            pressure_known: true,
            ..Default::default()
        };
        let first =
            app.model_view
                .pen_points(sample(center.x - 20.0), true, false, [256, 256], 8.0);
        assert_eq!(first.len(), 1);
        assert!(first[0].start && first[0].at.is_some() && first[0].spread > 0.0);
        // 40 points in one packet: twenty steps of two, each on the surface.
        let next = app
            .model_view
            .pen_points(sample(center.x + 20.0), false, true, [256, 256], 8.0);
        assert_eq!(next.len(), 20);
        assert!(
            next.iter()
                .all(|p| p.at.is_some() && (p.step - 2.0).abs() < 1e-4)
        );
        assert!(next.last().unwrap().end && !next[0].end);
        assert!(next.iter().all(|p| p.pen.pressure_known));
    }

    #[test]
    fn space_turns_the_model_instead_of_painting() {
        let (mut app, ctx, mut time) = painting_ball(256);
        let yaw = app.model_view.camera.yaw;
        let center = app.model_view.picture_rect.unwrap().center();
        let space = |pressed| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let frames = [
            vec![
                space(true),
                egui::Event::PointerMoved(center),
                button(center, true),
            ],
            vec![egui::Event::PointerMoved(center + egui::vec2(20.0, 0.0))],
            vec![egui::Event::PointerMoved(center + egui::vec2(40.0, 0.0))],
            vec![button(center + egui::vec2(40.0, 0.0), false), space(false)],
        ];
        for events in frames {
            time += 0.05;
            frame_with(&mut app, &ctx, events, time);
        }
        crate::workflow_tests::finish_jobs(&mut app);
        assert_ne!(app.model_view.camera.yaw, yaw, "the model turned");
        assert!(!app.history.can_undo(), "nothing was painted");
        assert!(app.model_view.pen.is_none() && !app.model_view.model_stroke);
    }

    #[test]
    fn a_new_model_asks_what_it_is_for_and_p_paints_it_at_once() {
        let mut app = with_ball();
        app.doc = Document::new(256, 256);
        app.model_view.open = true;
        assert!(app.model_view.chooser, "a model with a layout asks");
        assert_eq!(app.model_view.mode(), Mode::Look);
        let ctx = egui::Context::default();
        let mut time = 0.0;
        for _ in 0..4 {
            time += 0.05;
            frame_with(&mut app, &ctx, vec![], time);
        }
        // P: nothing else to turn on first.
        app.execute_command(crate::commands::Action::ModelMode);
        assert_eq!(app.model_view.mode(), Mode::Paint);
        assert!(app.model_view.paint && !app.model_view.chooser);
        for _ in 0..4 {
            time += 0.05;
            frame_with(&mut app, &ctx, vec![], time);
        }
        stroke_from_middle(&mut app, &ctx, &mut time, egui::vec2(12.0, 0.0));
        assert!(app.history.can_undo(), "the stroke painted");
        // Wearing its own look again goes back to Look.
        app.model_view.set_wear(Wear::Own);
        assert_eq!(app.model_view.mode(), Mode::Look);
        assert!(!app.model_view.paint);
        // A model without a layout cannot be painted.
        let mut flat = mesh::sphere(8);
        flat.has_uv = false;
        app.model_view.show("flat.obj".into(), flat);
        assert!(!app.model_view.chooser);
        app.model_view.set_mode(Mode::Paint);
        assert_eq!(app.model_view.mode(), Mode::Look);
        assert!(
            app.command_disabled(crate::commands::Action::ModelMode)
                .is_some()
        );
    }

    #[test]
    fn the_turn_puck_turns_the_model_while_painting_and_paints_nothing() {
        let (mut app, ctx, mut time) = painting_ball(256);
        let puck = *app
            .model_view
            .controls
            .first()
            .expect("pucks over the picture");
        let yaw = app.model_view.camera.yaw;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let at = puck.center();
        let frames = [
            vec![egui::Event::PointerMoved(at), button(at, true)],
            vec![egui::Event::PointerMoved(at + egui::vec2(-20.0, 0.0))],
            vec![egui::Event::PointerMoved(at + egui::vec2(-40.0, 0.0))],
            vec![button(at + egui::vec2(-40.0, 0.0), false)],
        ];
        for events in frames {
            time += 0.05;
            frame_with(&mut app, &ctx, events, time);
        }
        crate::workflow_tests::finish_jobs(&mut app);
        assert_ne!(app.model_view.camera.yaw, yaw, "the model turned");
        assert!(!app.history.can_undo(), "nothing was painted");
    }

    #[test]
    fn in_texture_pixels_the_brush_keeps_its_canvas_size() {
        let (mut app, _ctx, _) = painting_ball(1024);
        let center = app.model_view.picture_rect.unwrap().center();
        let pen = crate::stroke::Sample {
            x: center.x,
            y: center.y,
            pressure: 1.0,
            ..Default::default()
        };
        let on_screen = app
            .model_view
            .pen_points(pen, true, false, [1024, 1024], 8.0)
            .remove(0);
        assert!(on_screen.spread > 0.0 && on_screen.spread != 1.0);
        app.model_view.texture_pixels = true;
        let in_texture = app
            .model_view
            .pen_points(pen, true, false, [1024, 1024], 8.0)
            .remove(0);
        assert_eq!(in_texture.spread, 1.0);
        assert_eq!(in_texture.at, on_screen.at);
    }

    #[test]
    fn side_by_side_puts_the_model_beside_the_canvas_and_back() {
        use crate::{dock::Palette, ui::style::Layout};
        let mut docks = crate::dock::Docks::default();
        docks.set_arrangement(Layout::Slate, crate::dock::preset(Layout::Slate));
        let before = docks
            .arrangement(Layout::Slate)
            .map(|s| crate::dock::encode(&s));
        assert!(before.is_some());
        docks.set_side_by_side(Layout::Slate, true);
        assert!(docks.side_by_side(Layout::Slate));
        let state = docks.arrangement(Layout::Slate).unwrap();
        let (surface, _, _) = state
            .find_tab(&Palette::Model)
            .expect("the model is docked");
        assert_eq!(
            surface,
            egui_dock::SurfaceIndex::main(),
            "beside the canvas, not floating"
        );
        assert!(state.find_main_surface_tab(&Palette::Canvas).is_some());
        docks.set_side_by_side(Layout::Slate, false);
        assert!(!docks.side_by_side(Layout::Slate));
        let after = docks
            .arrangement(Layout::Slate)
            .map(|s| crate::dock::encode(&s));
        if before.is_some() {
            assert_eq!(after, before, "everything back as it was");
        }
        assert!(
            docks
                .arrangement(Layout::Slate)
                .is_none_or(|s| s.find_tab(&Palette::Model).is_none())
        );
    }

    /// A press and release at `pos` on the picture, with `modifiers` held.
    fn click(
        app: &mut Dudel,
        ctx: &egui::Context,
        time: &mut f64,
        pos: egui::Pos2,
        modifiers: egui::Modifiers,
    ) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        for events in [
            vec![egui::Event::PointerMoved(pos), button(true)],
            vec![button(false)],
            vec![],
        ] {
            *time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                time: Some(*time),
                events: events.clone(),
                modifiers,
                ..Default::default()
            };
            app.frame_packets = app.input.packets(&events);
            let _ = ctx.run(input, |ctx| {
                crate::workspace::theme(ctx);
                app.model_view_ui(ctx);
            });
        }
        crate::workflow_tests::finish_jobs(app);
    }

    #[test]
    fn alt_click_on_the_model_picks_the_color_seen_there() {
        let (mut app, ctx, mut time) = painting_ball(64);
        app.color = [0, 0, 0];
        let center = app.model_view.picture_rect.unwrap().center();
        click(&mut app, &ctx, &mut time, center, egui::Modifiers::ALT);
        // The canvas is the texture: its white paper.
        assert_eq!(app.color, [255, 255, 255], "{}", app.status);
        assert!(!app.history.can_undo(), "picking paints nothing");
        // In Clay there is no color to take.
        app.model_view.set_wear(Wear::Clay);
        app.color = [0, 0, 0];
        click(&mut app, &ctx, &mut time, center, egui::Modifiers::ALT);
        assert_eq!(app.color, [0, 0, 0]);
    }

    #[test]
    fn the_fill_tool_fills_the_island_clicked_and_nothing_else() {
        let mut app = with_parts();
        app.doc = Document::new(128, 128);
        app.model_view.open = true;
        app.model_view.paint = true;
        app.model_view.set_mode(Mode::Paint);
        app.tool = crate::tools::Tool::Fill;
        app.color = [200, 40, 10];
        let ctx = egui::Context::default();
        let mut time = 0.0;
        for _ in 0..6 {
            time += 0.05;
            frame_with(&mut app, &ctx, vec![], time);
        }
        let center = app.model_view.picture_rect.unwrap().center();
        let (surface, _) = app
            .model_view
            .surface_once(center, [128, 128])
            .expect("the ball is under the middle");
        let island = app
            .model_view
            .island_cover(surface.triangle, [128, 128])
            .unwrap();
        click(&mut app, &ctx, &mut time, center, Default::default());
        let layer = &app.doc.layers[app.doc.active];
        let (mut inside, mut outside) = (0, 0);
        for (index, covered) in island.iter().enumerate() {
            let pixel = layer.pixels.rgba(index);
            if *covered != 0 {
                assert_eq!(pixel, [200, 40, 10, 255], "filled at {index}");
                inside += 1;
            } else {
                assert_eq!(pixel[3], 0, "left alone at {index}");
                outside += 1;
            }
        }
        assert!(inside > 0 && outside > 0, "{inside} filled, {outside} not");
        assert!(!app.stroking && !app.model_view.model_stroke, "no stroke");
        // One undo step.
        app.undo();
        crate::workflow_tests::finish_jobs(&mut app);
        assert!(!app.history.can_undo());
    }

    #[test]
    fn the_canvas_point_under_the_pointer_is_marked_on_the_model() {
        let (mut app, _ctx, _) = painting_ball(256);
        let center = app.model_view.picture_rect.unwrap().center();
        let (surface, _) = app.model_view.surface_once(center, [256, 256]).unwrap();
        let mut points = Vec::new();
        for frame in 0..200 {
            app.model_view.marker.set(Some((surface.at, frame)));
            points = app.model_view.marker_points(frame, [256, 256]);
            if !points.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            points
                .iter()
                .any(|(pos, visible)| *visible && pos.distance(center) < 3.0),
            "marked where the point is: {points:?} near {center:?}"
        );
        // The ball's far side shows nothing over its middle.
        assert!(
            points
                .iter()
                .all(|(pos, visible)| !*visible || pos.distance(center) < 3.0)
        );
        // An old pointer position marks nothing.
        assert!(app.model_view.marker_points(500, [256, 256]).is_empty());
    }

    #[test]
    fn bleed_edges_carries_colors_past_the_islands_on_a_new_layer() {
        let (mut app, ctx, mut time) = painting_ball(64);
        // The layout in the top-left quarter; the rest is around it.
        app.model_view.placement.scale = [0.5, 0.5];
        let before = app.doc.layers.len();
        app.bleed_edges();
        time += 0.05;
        frame_with(&mut app, &ctx, vec![], time);
        let deadline = Instant::now() + Duration::from_secs(15);
        while app.doc.layers.len() == before || app.render_queue.busy() {
            assert!(Instant::now() < deadline, "{}", app.status);
            let _ = ctx.run(Default::default(), |ctx| {
                app.pump_render_queue(ctx);
                app.poll_paste(ctx);
            });
            std::thread::yield_now();
        }
        assert_eq!(app.doc.layers.len(), before + 1, "{}", app.status);
        let layer = &app.doc.layers[app.doc.active];
        assert!(layer.name.starts_with("Bleed edges"), "{}", layer.name);
        // Carried just past the square's right edge, not far beyond it nor
        // inside it.
        let at = |x: usize, y: usize| layer.pixels.rgba(y * 64 + x);
        assert_eq!(at(34, 10)[3], 255, "beside the island");
        assert_eq!(at(50, 10)[3], 0, "beyond the bleed");
        assert_eq!(at(10, 10)[3], 0, "inside the island");
    }

    fn with_ball() -> Dudel {
        let mut app = Dudel::default();
        app.model_view.wait = true;
        app.model_view.show("ball.glb".into(), mesh::sphere(12));
        app
    }

    #[test]
    #[ignore = "timing; run with --ignored --nocapture"]
    fn cost_of_a_texture_update_while_painting() {
        let mesh = mesh::sphere(224);
        let mut doc = Document::new(2048, 2048);
        {
            let mut pixels = doc.layers[0].pixels.writer();
            for index in (0..2048 * 2048).step_by(7) {
                pixels.rgba_mut(index).copy_from_slice(&[90, 140, 200, 255]);
            }
        }
        let key = ViewKey {
            camera: Camera::default(),
            shading: Shading::Smooth,
            light: [0.2, 0.8],
            sharp: false,
            clay: false,
            focus: None,
            paint: Some(((1, 1), None)),
            placement: Default::default(),
            size: [800, 800],
            samples: 1,
            hits: true,
        };
        let canvas = |patch| {
            Some(Canvas {
                doc: doc.clone(),
                links: Vec::new(),
                links_hash: 0,
                patch,
            })
        };
        let first = draw(&mesh, key, canvas(None), None).unwrap();
        let texture = first.texture.clone();
        let time = |patch: Option<[usize; 4]>| {
            let mut times: Vec<f64> = (0..9)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(draw(&mesh, key, canvas(patch), texture.clone()).unwrap());
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            times[4]
        };
        let only_draw = {
            let mut times: Vec<f64> = (0..9)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(draw(&mesh, key, None, texture.clone()).unwrap());
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            times[4]
        };
        println!(
            "{} triangles, 2048 px canvas, 800 px picture: model alone {only_draw:.1} ms; \
             texture made afresh + model {:.1} ms; a 64 px dab's patch + model {:.1} ms; \
             a 400 px stroke's patch + model {:.1} ms",
            mesh.triangles.len(),
            time(None),
            time(Some([1000, 1000, 1064, 1064])),
            time(Some([800, 900, 1200, 1100])),
        );
    }

    #[test]
    fn a_change_to_the_canvas_redoes_only_that_part_of_the_texture() {
        let mut app = with_ball();
        app.doc = Document::new(300, 200);
        app.model_view.paint = true;
        let ctx = egui::Context::default();
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        assert!(app.model_view.texture.is_some());
        let paint = |app: &mut Dudel, rect: [usize; 4], color: [u8; 4]| {
            let mut pixels = app.doc.layers[0].pixels.writer();
            for y in rect[1]..rect[3] {
                for x in rect[0]..rect[2] {
                    pixels.rgba_mut(y * 300 + x).copy_from_slice(&color);
                }
            }
        };
        // Two changes, only one of them told: the texture takes just that.
        let told = [20, 30, 60, 50];
        paint(&mut app, told, [200, 10, 10, 255]);
        paint(&mut app, [200, 100, 220, 120], [10, 10, 200, 255]);
        let mut damage = crate::render_region::Damage::default();
        damage.include(told);
        app.model_view.note_damage(false, &damage);
        app.model_view.textured = Some(Instant::now() - INTERVAL);
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        let (_, painted) = app.model_view.texture.clone().unwrap();
        let texel = |x, y| painted.base.texel(x, y);
        assert_eq!(
            texel(40, 40),
            [200, 10, 10, 255],
            "the change told is there"
        );
        assert_ne!(
            texel(210, 110),
            [10, 10, 200, 255],
            "only that part was made again"
        );
        // What was made is what making it all would give, where it changed.
        let (whole, _) = app.doc.composite_reduced(1, false, || Ok(())).unwrap();
        for (x, y) in [(20, 30), (59, 49), (19, 29), (60, 50), (5, 5)] {
            let at = (y * 300 + x) * 4;
            assert_eq!(texel(x, y).to_vec(), whole[at..at + 4].to_vec(), "{x} {y}");
        }
        // A change to the whole canvas makes it all.
        app.model_view.note_damage(true, &Default::default());
        app.model_view.textured = Some(Instant::now() - INTERVAL);
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        let (_, painted) = app.model_view.texture.clone().unwrap();
        assert_eq!(painted.base.texel(210, 110), [10, 10, 200, 255]);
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
    fn a_change_the_canvas_takes_after_the_model_was_drawn_asks_for_another_frame() {
        let mut app = with_ball();
        app.doc = Document::new(64, 64);
        app.model_view.open = true;
        app.model_view.paint = true;
        let ctx = egui::Context::default();
        let mut time = 0.0;
        // The app's order: the model's window, then the canvas.
        let mut run = |app: &mut Dudel| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                time: Some(time),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                crate::workspace::theme(ctx);
                app.model_view_ui(ctx);
                let tool = app.tool;
                app.canvas_after_tool_change(ctx, &[], tool);
            });
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        for _ in 0..8 {
            run(&mut app);
        }
        let stamp = app.model_view.texture_stamp();
        // A fill finishing: the canvas takes its change after the model's
        // window was drawn this frame.
        app.dirty_region.include([0, 0, 8, 8]);
        let delay = run(&mut app);
        assert_ne!(app.model_view.texture_stamp(), stamp, "the model was told");
        assert_eq!(delay, Duration::ZERO, "the model is drawn again at once");
    }

    #[test]
    fn a_change_inside_a_parts_folder_reaches_that_parts_texture() {
        let mut app = with_parts();
        app.doc = Document::new(64, 64);
        let ctx = egui::Context::default();
        app.paint_part(Some(1));
        app.paint_part(Some(0));
        app.model_view.paint = true;
        app.model_view.note_damage(true, &Default::default());
        for _ in 0..6 {
            frame(&mut app, &ctx);
        }
        assert!(app.model_view.texture.is_some());
        // Paint in Body's folder, telling only where.
        let body = app
            .doc
            .layers
            .iter()
            .position(|l| l.name == "Body")
            .unwrap();
        let rect = [10, 12, 30, 40];
        {
            let mut pixels = app.doc.layers[body - 1].pixels.writer();
            for y in rect[1]..rect[3] {
                for x in rect[0]..rect[2] {
                    pixels
                        .rgba_mut(y * 64 + x)
                        .copy_from_slice(&[150, 90, 30, 255]);
                }
            }
        }
        let mut damage = crate::render_region::Damage::default();
        damage.include(rect);
        app.model_view.note_damage(false, &damage);
        for _ in 0..40 {
            frame(&mut app, &ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let (_, painted) = app.model_view.texture.clone().unwrap();
        let worn = painted
            .parts
            .iter()
            .find(|(m, _)| *m == 0)
            .map(|(_, t)| t.clone())
            .expect("Body wears its folder");
        assert_eq!(worn.texel(20, 20), [150, 90, 30, 255], "Body shows it");
        assert_eq!(painted.base.texel(20, 20), [255, 255, 255, 255]);
        // And the picture was drawn from that texture.
        let shown = app.model_view.picture.as_ref().unwrap().0;
        assert_eq!(
            shown.paint.map(|(key, _)| key),
            app.model_view.texture.as_ref().map(|(key, _)| *key)
        );
        assert_eq!(
            shown.paint.map(|(key, _)| key.0),
            Some(app.model_view.texture_stamp()),
            "the picture is up to date"
        );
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
    fn painting_keeps_the_full_texture_and_settles_to_smooth_edges() {
        let mut app = with_ball();
        app.model_view.paint = true;
        let canvas = [4096, 2048];
        app.model_view.note_damage(true, &Default::default());
        let busy = app.model_view.key(canvas, [100, 100], false);
        assert_eq!(busy.paint.unwrap().0.1, 2, "never a blurry stand-in");
        assert_eq!(busy.samples, 1);
        app.model_view.changed = Some(Instant::now() - SETTLE);
        let idle = app.model_view.key(canvas, [100, 100], false);
        assert_eq!(idle.paint.unwrap().0.1, 2);
        assert_eq!(idle.samples, 2);
        // Changes are kept as one box until the textures take them.
        let mut damage = crate::render_region::Damage::default();
        damage.include([10, 20, 30, 40]);
        app.model_view.dirty_whole = false;
        app.model_view.note_damage(false, &damage);
        let mut more = crate::render_region::Damage::default();
        more.include([100, 5, 110, 25]);
        app.model_view.note_damage(false, &more);
        assert_eq!(app.model_view.dirty, Some([10, 5, 110, 40]));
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
    fn a_3d_layer_keeps_its_view_refuses_brushes_and_rasterizes() {
        let mut app = with_ball();
        app.doc = Document::new(200, 120);
        app.model_view.camera = Camera {
            yaw: 0.0,
            pitch: 0.0,
            ..Camera::default()
        };
        let layers = app.doc.layers.len();
        app.model_view.wait = true;
        app.place_model_layer();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        app.flush_render_queue();
        assert_eq!(app.doc.layers.len(), layers + 1, "{}", app.status);
        let index = app.doc.active;
        let layer = &app.doc.layers[index];
        assert_eq!(layer.name, "ball.glb");
        let model = layer.model.clone().expect("a 3D layer");
        assert_eq!(model.view.camera, app.model_view.camera);
        assert_eq!(app.doc.models.len(), 1);
        let alpha = |app: &Dudel, x: usize, y: usize| {
            app.doc.layers[app.doc.active].pixels.rgba(y * 200 + x)[3]
        };
        assert_eq!(alpha(&app, 100, 60), 255);
        assert_eq!(alpha(&app, 5, 5), 0);
        // Brushes stop before a stroke begins.
        assert_eq!(app.doc.paint_blocker(), Some(model_layer::BLOCKER));

        // A new view draws the layer again, and undoes.
        let mut view = model.view;
        view.camera.zoom(0.5);
        app.dispatch_document_edit(
            crate::document_edits::Edit::SetModel {
                target: app.doc.layers[index].id,
                view,
            },
            "Changed",
            "Not changed",
        );
        app.flush_render_queue();
        assert_eq!(app.doc.layers[index].model.as_ref().unwrap().view, view);
        let covered = |app: &Dudel| {
            (0..200 * 120)
                .filter(|p| app.doc.layers[app.doc.active].pixels.rgba(*p)[3] > 0)
                .count()
        };
        let smaller = covered(&app);
        app.undo();
        app.flush_render_queue();
        assert!(covered(&app) > smaller, "farther away is smaller");
        assert_eq!(app.doc.layers[index].model, Some(model));

        // Rasterized, it is plain pixels that brushes may paint.
        let before = covered(&app);
        app.rasterize_layer();
        app.flush_render_queue();
        assert!(app.doc.layers[index].model.is_none());
        assert!(app.doc.models.is_empty(), "the model is let go");
        assert_eq!(covered(&app), before);
        assert_eq!(app.doc.paint_blocker(), None);
        app.undo();
        app.flush_render_queue();
        assert!(app.doc.layers[index].model.is_some());
        assert_eq!(app.doc.models.len(), 1);
    }

    #[test]
    fn applying_the_windows_view_redraws_the_layer_off_the_frame_and_wakes_the_canvas() {
        let mut app = with_ball();
        app.doc = Document::new(200, 120);
        app.place_model_layer();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        app.flush_render_queue();
        let index = app.doc.active;
        let id = app.doc.layers[index].id;
        let before = app.doc.layers[index].pixels.clone();
        app.model_view.camera.yaw += 1.0;
        let view = app.layer_view([200, 120]);
        app.model_view.open = false;
        // A new context asks for its first frames by itself.
        for _ in 0..4 {
            let _ = ctx.run(Default::default(), |ctx| app.model_view_ui(ctx));
        }
        app.set_model_view(id, view, "Gave the 3D layer the window's view");
        // Drawn by the queue, not on the frame that asked.
        assert!(app.render_queue.busy());
        assert!(app.doc.layers[index].pixels.shares(&before));
        // Asked after the queue was looked at, a frame still comes to show
        // it, with the window closed too (the Pointer's panel and the canvas
        // send the same edit).
        app.model_view.open = false;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| app.model_view_ui(ctx));
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(8)
        );
        app.flush_render_queue();
        assert_eq!(app.doc.layers[index].model.as_ref().unwrap().view, view);
        assert!(
            app.doc.layers[index]
                .pixels
                .changed_rect(&before, 200, 120)
                .is_some()
        );
        assert!(
            !app.dirty_region.is_empty() || app.dirty,
            "the canvas redraws"
        );
    }

    #[test]
    fn the_pointer_turns_a_3d_layer_in_one_undoable_step() {
        let mut app = with_ball();
        app.doc = Document::new(200, 120);
        app.model_view.wait = true;
        app.place_model_layer();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        app.flush_render_queue();
        let index = app.doc.active;
        let before = app.doc.layers[index].model.clone().unwrap();
        app.select_tool(crate::tools::Tool::Pointer);
        app.zoom = 1.0;
        // A Pointer drag on the canvas turns the layer instead of panning.
        assert!(app.pointer_grabs_model(egui::pos2(100.0, 60.0)));
        assert!(
            !app.pointer_grabs_model(egui::pos2(-5.0, 60.0)),
            "off the canvas pans"
        );
        let at = |x: f32| egui::pos2(x, 60.0);
        assert!(app.model_layer_packet(
            at(100.0),
            at(100.0),
            true,
            false,
            true,
            false,
            false,
            false
        ));
        assert!(app.model_layer_packet(
            at(130.0),
            at(130.0),
            false,
            false,
            true,
            false,
            false,
            false
        ));
        // A preview takes the layer's place while the pen moves.
        let deadline = Instant::now() + Duration::from_secs(15);
        while app.model_turn_display(&app.doc).is_none() {
            assert!(Instant::now() < deadline);
            let _ = ctx.run(Default::default(), |ctx| app.poll_model_turn(ctx));
            std::thread::yield_now();
        }
        let shown = app.model_turn_display(&app.doc).unwrap();
        assert!(
            shown.layers[index]
                .pixels
                .changed_rect(&app.doc.layers[index].pixels, 200, 120)
                .is_some()
        );
        assert!(app.model_layer_packet(
            at(160.0),
            at(160.0),
            false,
            true,
            true,
            false,
            false,
            false
        ));
        app.flush_render_queue();
        let after = app.doc.layers[index].model.clone().unwrap();
        assert_ne!(after.view.camera.yaw, before.view.camera.yaw, "turned");
        assert_eq!(after.view.camera.distance, before.view.camera.distance);
        let _ = ctx.run(Default::default(), |ctx| app.poll_model_turn(ctx));
        assert!(
            app.model_turn.is_none(),
            "drawn in full, the preview is gone"
        );
        app.undo();
        app.flush_render_queue();
        assert_eq!(app.doc.layers[index].model, Some(before));
        // Shift moves, Ctrl zooms.
        let moved = |app: &mut Dudel, shift: bool, ctrl: bool| {
            let before = app.doc.layers[index].model.clone().unwrap().view.camera;
            assert!(app.model_layer_packet(
                at(100.0),
                at(100.0),
                true,
                false,
                true,
                shift,
                ctrl,
                false
            ));
            assert!(app.model_layer_packet(
                at(140.0),
                egui::pos2(140.0, 90.0),
                false,
                true,
                true,
                shift,
                ctrl,
                false
            ));
            app.flush_render_queue();
            let after = app.doc.layers[index].model.clone().unwrap().view.camera;
            (before, after)
        };
        let (before, after) = moved(&mut app, true, false);
        assert_ne!(after.target, before.target, "Shift moves");
        assert_eq!(after.yaw, before.yaw);
        let (before, after) = moved(&mut app, false, true);
        assert!(after.distance != before.distance, "Ctrl zooms");
        assert_eq!(after.target, before.target);
        // Holding Space pans: no turn starts.
        assert!(!app.model_layer_packet(
            at(100.0),
            at(100.0),
            true,
            false,
            true,
            false,
            false,
            true
        ));
        // A locked view stays put, and the Pointer pans over it.
        let id = app.doc.layers[index].id;
        app.set_canvas_property(id, crate::document_edits::Property::Locked(true));
        app.flush_render_queue();
        assert!(!app.pointer_grabs_model(egui::pos2(100.0, 60.0)));
        assert!(!app.model_layer_packet(
            at(100.0),
            at(100.0),
            true,
            false,
            true,
            false,
            false,
            false
        ));
        app.set_canvas_property(id, crate::document_edits::Property::Locked(false));
        app.flush_render_queue();
        // Other tools leave the layer alone.
        app.select_tool(crate::tools::Tool::Brush);
        assert!(!app.pointer_grabs_model(egui::pos2(100.0, 60.0)));
        assert!(!app.model_layer_packet(
            at(100.0),
            at(100.0),
            true,
            false,
            true,
            false,
            false,
            false
        ));
    }

    #[test]
    fn showing_the_3d_layer_panel_changes_nothing() {
        let mut app = crate::Dudel {
            doc: Document::new(120, 90),
            ..Default::default()
        };
        app.model_layer_capture_fixture();
        // Odd angles, whose degrees the sliders show rounded.
        let index = app.doc.active;
        let mut record = app.doc.layers[index].model.clone().unwrap();
        record.view.light = [1.234_567, 0.345_678];
        record.view.camera.field = 0.712_345;
        app.doc.layers[index].model = Some(record.clone());
        let steps = app.history.steps();
        let ctx = egui::Context::default();
        for _ in 0..4 {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.model_layer_panel_ui(ui));
            });
        }
        app.flush_render_queue();
        assert_eq!(app.history.steps(), steps);
        assert_eq!(app.doc.layers[index].model, Some(record.clone()));
        // Space with a control focused (as after clicking Front) presses
        // nothing: it pans the canvas. Tab moves the focus through every
        // control, and Space is pressed on each.
        let key = |key: egui::Key, pressed: bool| egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        };
        let mut focused = 0;
        for _ in 0..30 {
            for input in [
                key(egui::Key::Tab, true),
                key(egui::Key::Tab, false),
                key(egui::Key::Space, true),
                key(egui::Key::Space, false),
            ] {
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.model_layer_panel_ui(ui));
                });
                focused += ctx.memory(|m| m.focused()).is_some() as usize;
            }
        }
        assert!(focused > 0, "the controls took the focus");
        app.flush_render_queue();
        assert_eq!(app.history.steps(), steps);
        assert_eq!(app.doc.layers[index].model, Some(record));
        assert!(!app.doc.layers[index].locked);
    }

    #[test]
    fn the_project_reopens_with_the_windows_model_and_view() {
        let mut app = with_ball();
        app.doc = Document::new(64, 64);
        app.model_view.camera.orbit([0.4, 0.2]);
        app.model_view.look.clay = true;
        app.model_view.placement.offset = [0.25, 0.0];
        let (name, mesh) = {
            let model = app.model_view.model.as_ref().unwrap();
            (model.name.clone(), model.mesh.clone())
        };
        app.model_view.model.as_mut().unwrap().stored =
            Some(Arc::new(StoredModel::new(&name, mesh).unwrap()));
        let mut kept = app.doc.clone();
        app.model_window_record(&mut kept);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("window.dudel");
        crate::storage::save_project(&path, &kept).unwrap();

        let mut opened = crate::Dudel {
            doc: crate::storage::load_project(&path).unwrap(),
            ..Default::default()
        };
        opened.restore_model_window();
        let view = &opened.model_view;
        let model = view.model.as_ref().expect("the window's model is back");
        assert_eq!(model.name, "ball.glb");
        assert_eq!(
            model.mesh.triangles,
            app.model_view.model.as_ref().unwrap().mesh.triangles
        );
        assert_eq!(view.camera, app.model_view.camera);
        assert!(view.look.clay);
        assert_eq!(view.placement, app.model_view.placement);
        assert!(view.open);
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
    fn opening_a_model_as_a_document_shows_it_in_its_window_with_its_notes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plain.obj");
        let text = "mtllib gone.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        std::fs::write(&path, text).unwrap();
        let mut app = Dudel::default();
        app.model_view.wait = true;
        let tabs = app.tabs.list.len();
        app.open_path(path);
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        assert!(app.model_view.open && app.load_job.is_none());
        assert_eq!(app.tabs.list.len(), tabs);
        assert_eq!(app.model_view.model.as_ref().unwrap().name, "plain.obj");
        assert_eq!(app.model_view.notes.len(), 1);
        // The next model starts without them.
        app.model_view.show("ball.glb".into(), mesh::sphere(8));
        assert!(app.model_view.notes.is_empty());
        for name in ["a.stl", "a.PLY", "a.fbx", "a.gltf", "a.obj"] {
            let dropped = crate::image_paste::classify(name.into());
            assert_eq!(dropped, crate::image_paste::Dropped::Model(name.into()));
        }
    }

    #[test]
    fn a_model_whose_format_does_not_say_can_be_turned_the_other_way_up() {
        let dir = tempfile::tempdir().unwrap();
        // A tall, thin sail standing on Y, so read with Z up it lies down.
        let path = dir.path().join("sail.ply");
        let text = "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\n\
             property float z\nproperty float s\nproperty float t\nelement face 1\n\
             property list uchar int vertex_indices\nend_header\n\
             0 0 0 0 0\n1 0 0 1 0\n0 4 0 0 1\n3 0 1 2\n";
        std::fs::write(&path, text).unwrap();
        let tall = |mesh: &Mesh| {
            let reach = |c: usize| {
                let of = mesh.vertices.iter().map(|v| v.at[c]);
                of.clone().fold(f32::MIN, f32::max) - of.fold(f32::MAX, f32::min)
            };
            reach(1) > reach(2)
        };
        let mut app = Dudel {
            doc: Document::new(96, 96),
            ..Dudel::default()
        };
        app.model_view.wait = true;
        app.open_model(path);
        let ctx = egui::Context::default();
        frame(&mut app, &ctx);
        frame(&mut app, &ctx);
        let model = |app: &Dudel| app.model_view.model.as_ref().unwrap().mesh.clone();
        assert!(!tall(&model(&app)), "Z up until chosen");
        app.place_model_layer();
        app.flush_render_queue();
        let lying = app.doc.layers[app.doc.active].model.clone().unwrap();

        // Everything set in the window stays as it is.
        app.model_view.camera.yaw = 0.3;
        app.model_view.set_mode(Mode::Paint);
        let layout = model(&app).uv_edges(None);
        app.model_view.turn_up(Up::Y);
        frame(&mut app, &ctx);
        frame(&mut app, &ctx);
        assert!(tall(&model(&app)));
        assert_eq!(app.model_view.camera.yaw, 0.3);
        assert!(app.model_view.painting(), "it can still be painted");
        assert_eq!(model(&app).uv_edges(None), layout);
        assert!(app.model_view.hits.is_some() && app.model_view.picture.is_some());
        app.place_model_layer();
        app.flush_render_queue();
        let standing = app.doc.layers[app.doc.active].model.clone().unwrap();
        assert_ne!(standing.model, lying.model);

        // Both layers and the window come back the way they were.
        let mut kept = app.doc.clone();
        app.model_window_record(&mut kept);
        let project = dir.path().join("sail.dudel");
        crate::storage::save_project(&project, &kept).unwrap();
        let mut opened = Dudel {
            doc: crate::storage::load_project(&project).unwrap(),
            ..Default::default()
        };
        assert!(tall(&opened.doc.models[&standing.model].mesh));
        assert!(!tall(&opened.doc.models[&lying.model].mesh));
        opened.model_view.wait = true;
        opened.restore_model_window();
        assert_eq!(opened.model_view.model.as_ref().unwrap().up, Some(Up::Y));
        opened.model_view.turn_up(Up::Z);
        frame(&mut opened, &ctx);
        assert!(!tall(&model(&opened)));
        // A format that says has nothing to choose.
        app.model_view.show("ball.glb".into(), mesh::sphere(8));
        app.model_view.turn_up(Up::Y);
        assert!(app.model_view.turning.is_none());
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
