//! App side of `reference_stack`: the parts that need the window, the app state or
//! app-only modules. The engine part is `dudel_core::reference_stack`, re-exported
//! here so `crate::reference_stack::…` paths keep working.
use crate::{
    Dudel,
    document::{Document, Layer, MAX_DEPTH},
    egui,
    reference_layers::ReferenceLayer,
};
pub(crate) use dudel_core::reference_stack::*;
use std::sync::Arc;

pub(crate) struct CachedBoard {
    id: u64,
    key: Vec<u64>,
    layer: Layer,
}
impl CachedBoard {
    pub(crate) fn register_allocations(&self, registry: &mut crate::snapshot_memory::Registry) {
        registry.add_buffer(
            self.key.as_ptr() as usize,
            self.key.capacity() * std::mem::size_of::<u64>(),
        );
        if let Some(scene) = &self.layer.display_reference {
            scene.register_allocations(registry);
        }
    }
}
impl crate::reference_layers::State {
    pub(crate) fn bind_positions(&mut self, doc: &Document) {
        for board in &mut self.layers {
            if board.position.is_none() && !board.images.is_empty() {
                board.position = Some(Position::at(
                    doc,
                    if board.above { doc.layers.len() } else { 0 },
                    0,
                ));
            }
            if let Some(p) = &board.position
                && !p.bound
            {
                board.position = Some(Position::at(doc, p.gap, p.depth));
            }
        }
        self.blocked.clear();
        self.hidden.clear();
        let mut order = Vec::new();
        for (i, board) in self.layers.iter().enumerate() {
            let (gap, _, parent) = self.location(board, doc);
            order.push((gap, i, board.id));
            let mut current = parent;
            while let Some(index) = current {
                if !doc.layers[index].visible {
                    self.hidden.push(board.id);
                    self.blocked.push(board.id);
                    break;
                }
                if doc.layers[index].locked {
                    self.blocked.push(board.id);
                }
                current = doc.parent(index);
            }
        }
        order.sort_by_key(|(gap, index, _)| (*gap, *index));
        self.hit_order = order.into_iter().map(|(_, _, id)| id).collect();
        if let Some(target) = self.importing_target() {
            self.blocked.push(target);
        }
    }
    pub(crate) fn location(
        &self,
        board: &ReferenceLayer,
        doc: &Document,
    ) -> (usize, u8, Option<usize>) {
        board.position.as_ref().map_or(
            (if board.above { doc.layers.len() } else { 0 }, 0, None),
            |p| p.resolved(doc),
        )
    }
    pub(crate) fn display_document(&mut self, doc: &Document) -> Option<Document> {
        self.bind_positions(doc);
        if self.layers.iter().all(|r| r.position.is_none()) {
            self.scene_cache.clear();
            return None;
        }
        Some(self.stacked_document(doc, false))
    }
    /// The artwork with every reference board as a layer in its place.
    /// `solid` shows boards at full opacity, for picking their own colors.
    fn stacked_document(&mut self, doc: &Document, solid: bool) -> Document {
        self.scene_cache
            .retain(|c| self.layers.iter().any(|r| r.id == c.id));
        let mut insertions = Vec::new();
        for board in &self.layers {
            let (gap, depth, _) = self.location(board, doc);
            let mut key = vec![doc.width as u64, doc.height as u64];
            for p in board.placements() {
                key.extend([
                    Arc::as_ptr(&p.image) as u64,
                    p.center[0].to_bits() as u64,
                    p.center[1].to_bits() as u64,
                    p.scale.to_bits() as u64,
                    p.rotation.to_bits() as u64,
                    p.opacity.to_bits() as u64,
                    p.visible as u64,
                    p.flip as u64,
                ]);
            }
            let cached = self.scene_cache.iter_mut().find(|c| c.id == board.id);
            let layer = if let Some(cached) = cached.filter(|c| c.key == key) {
                cached.layer.clone()
            } else {
                let mut layer = Layer::raster(board.name.clone(), doc.width, doc.height);
                layer.display_reference = Some(Arc::new(Scene::new(board)));
                self.scene_cache.retain(|c| c.id != board.id);
                self.scene_cache.push(CachedBoard {
                    id: board.id,
                    key,
                    layer: layer.clone(),
                });
                layer
            };
            let mut layer = layer;
            layer.depth = depth;
            layer.opacity = if solid && board.opacity > 0.0 {
                1.0
            } else {
                board.opacity
            };
            layer.visible = board.visible;
            insertions.push((gap, layer));
        }
        let mut scene = doc.clone();
        scene.layers.clear();
        for gap in 0..=doc.layers.len() {
            for (_, layer) in insertions.iter().filter(|(at, _)| *at == gap) {
                scene.layers.push(layer.clone());
            }
            if let Some(layer) = doc.layers.get(gap) {
                if gap == doc.active {
                    scene.active = scene.layers.len();
                }
                scene.layers.push(layer.clone());
            }
        }
        scene
    }
    /// How strongly a board shows beside the canvas, through its folders.
    /// Folder masks end at the canvas, so a masked folder shows none of it.
    fn margin_opacity(
        &self,
        board: &ReferenceLayer,
        doc: &Document,
        excluded: impl Fn(crate::document::LayerId) -> bool,
    ) -> f32 {
        let mut opacity = board.opacity;
        let mut current = self.location(board, doc).2;
        while let Some(index) = current {
            let folder = &doc.layers[index];
            if !folder.visible
                || excluded(folder.id)
                || folder.mask.as_ref().is_some_and(|m| m.enabled)
            {
                return 0.0;
            }
            opacity *= folder.opacity;
            current = doc.parent(index);
        }
        opacity
    }
    /// The artwork with the references' own colors, however faint the boards
    /// are, if one shows at a point of the canvas: what an eyedropper reads.
    fn pick_document(&mut self, doc: &Document, at: egui::Pos2) -> Option<Document> {
        self.bind_positions(doc);
        self.layers
            .iter()
            .any(|board| board.visible && Scene::new(board).color_at(at)[3] > 0)
            .then(|| self.stacked_document(doc, true))
    }
    /// The topmost reference image's color at a point beside the canvas,
    /// averaged over its own pixels `radius` each way.
    fn pick_margin_color(
        &mut self,
        doc: &Document,
        at: egui::Pos2,
        radius: usize,
    ) -> Option<[u8; 3]> {
        self.bind_positions(doc);
        let scenes: Vec<Scene> = self
            .hit_order
            .iter()
            .rev()
            .filter_map(|id| {
                let board = &self.layers[self.index(Some(*id))?];
                let shown = board.visible && self.margin_opacity(board, doc, |_| false) > 0.0;
                shown.then(|| Scene::new(board))
            })
            .collect();
        // What shows at the point itself comes before the neighbors of a
        // see-through one above it.
        scenes
            .iter()
            .find(|scene| scene.color_at(at)[3] > 0)
            .and_then(|scene| scene.average_at(at, radius))
            .or_else(|| scenes.iter().find_map(|scene| scene.average_at(at, radius)))
    }
    pub(crate) fn saved_positions(&mut self, doc: &Document) {
        self.bind_positions(doc);
        let locations: Vec<_> = self.layers.iter().map(|b| self.location(b, doc)).collect();
        for (board, (gap, depth, _)) in self.layers.iter_mut().zip(locations) {
            if let Some(p) = &mut board.position {
                p.gap = gap;
                p.depth = depth;
            }
        }
    }
}
impl Dudel {
    /// The color seen at a document point, on the canvas or on a reference
    /// image beside it. References are left out if the Picker says so, and an
    /// animation gives the frame on screen without its onion skin.
    pub(crate) fn pick_visible_color(&mut self, at: egui::Pos2) -> Option<[u8; 3]> {
        if self.picker_current_layer {
            return self.pick_layer_color(at);
        }
        let references = !self.picker_skips_references;
        let size = egui::vec2(self.doc.width as f32, self.doc.height as f32);
        if at.x < 0.0 || at.y < 0.0 || at.x >= size.x || at.y >= size.y {
            return references
                .then(|| {
                    let radius = self.picker_average.radius();
                    self.reference_layers
                        .pick_margin_color(&self.doc, at, radius)
                })
                .flatten();
        }
        let scene = references
            .then(|| self.reference_layers.pick_document(&self.doc, at))
            .flatten();
        let base = scene.as_ref().unwrap_or(&self.doc);
        let frame = self.animation_frame_document(base);
        frame.as_ref().unwrap_or(base).pick_average(
            at.x as usize,
            at.y as usize,
            self.picker_average.radius(),
        )
    }
    /// The current layer's own color at a document point, ignoring every
    /// other layer and its opacity: None where it is see-through. A folder
    /// gives its contents drawn together.
    pub(crate) fn pick_layer_color(&self, at: egui::Pos2) -> Option<[u8; 3]> {
        let doc = &self.doc;
        if at.x < 0.0 || at.y < 0.0 || at.x >= doc.width as f32 || at.y >= doc.height as f32 {
            return None;
        }
        let (x, y) = (at.x as usize, at.y as usize);
        let layer = doc.layers.get(doc.active)?;
        if layer.adjustment.is_some() || layer.display_reference.is_some() {
            return None;
        }
        // The square sampled, on the canvas.
        let radius = self.picker_average.radius();
        let rect = [
            x.saturating_sub(radius),
            y.saturating_sub(radius),
            (x + radius + 1).min(doc.width),
            (y + radius + 1).min(doc.height),
        ];
        if !layer.folder {
            let pixels = (rect[1]..rect[3]).flat_map(|y| {
                (rect[0]..rect[2]).map(move |x| layer.pixels.rgba_at(doc.width, x, y))
            });
            return covered_average(pixels);
        }
        let block = doc.block(doc.active);
        let depth = layer.depth;
        let mut part = doc.clone();
        part.layers = doc.layers[block.start..block.end - 1]
            .iter()
            .filter(|l| l.display_reference.is_none())
            .cloned()
            .map(|mut l| {
                l.depth -= depth + 1;
                l
            })
            .collect();
        if part.layers.is_empty() {
            return None;
        }
        part.active = 0;
        part.selection = None;
        part.animation = None;
        let rgba = part.composite_bounds_checked(rect, true, || Ok(())).ok()?;
        covered_average(rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]))
    }
    pub(crate) fn reference_margin_shapes(&self, view: crate::view::View) -> Vec<egui::Shape> {
        self.reference_margin_shapes_with(view, |_| false)
    }
    pub(crate) fn reference_margin_shapes_with(
        &self,
        view: crate::view::View,
        excluded: impl Fn(crate::document::LayerId) -> bool,
    ) -> Vec<egui::Shape> {
        let mut shapes = Vec::new();
        let w = self.doc.width as f32;
        let h = self.doc.height as f32;
        if self
            .reference_layers
            .layers
            .iter()
            .all(|b| b.position.is_none())
        {
            return shapes;
        }
        let mut boards: Vec<_> = self
            .reference_layers
            .layers
            .iter()
            .enumerate()
            .filter(|(_, b)| b.visible)
            .collect();
        boards.sort_by_key(|(i, b)| (self.reference_layers.location(b, &self.doc).0, *i));
        for (_, board) in boards {
            let opacity = self
                .reference_layers
                .margin_opacity(board, &self.doc, &excluded);
            if opacity == 0.0 {
                continue;
            }
            for (i, p) in board
                .placements()
                .enumerate()
                .filter(|(i, p)| *i == 0 || p.visible)
            {
                let Some(texture) = self.reference_layers.texture(p.id) else {
                    continue;
                };
                let corners = p.corners();
                if corners
                    .iter()
                    .all(|p| p.x >= 0.0 && p.x <= w && p.y >= 0.0 && p.y <= h)
                {
                    continue;
                }
                let uv = [
                    egui::pos2(0.0, 0.0),
                    egui::pos2(1.0, 0.0),
                    egui::pos2(1.0, 1.0),
                    egui::pos2(0.0, 1.0),
                ];
                let polygon: Vec<_> = corners
                    .into_iter()
                    .zip(uv)
                    .map(|(pos, mut uv)| {
                        if p.flip {
                            uv.x = 1.0 - uv.x;
                        }
                        (pos, uv)
                    })
                    .collect();
                // Four disjoint regions outside the document rectangle. Clip
                // in document space, so rotated and mirrored views also work.
                for region in [
                    vec![(0, 0.0, false)],
                    vec![(0, w, true)],
                    vec![(0, 0.0, true), (0, w, false), (1, 0.0, false)],
                    vec![(0, 0.0, true), (0, w, false), (1, h, true)],
                ] {
                    let mut clipped = polygon.clone();
                    for (axis, edge, greater) in region {
                        clipped = clip_polygon(clipped, axis, edge, greater);
                    }
                    if clipped.len() < 3 {
                        continue;
                    }
                    let mut mesh = egui::Mesh::with_texture(texture.id());
                    let color = egui::Color32::WHITE
                        .gamma_multiply(opacity * if i == 0 { 1.0 } else { p.opacity });
                    for (pos, uv) in clipped {
                        mesh.vertices.push(egui::epaint::Vertex {
                            pos: view.to_screen(pos),
                            uv,
                            color,
                        });
                    }
                    for n in 1..mesh.vertices.len() - 1 {
                        mesh.indices.extend([0, n as u32, n as u32 + 1]);
                    }
                    shapes.push(egui::Shape::mesh(mesh));
                }
            }
        }
        shapes
    }
    pub(crate) fn reorder_reference_board(&mut self, from: u64, to: u64, above: bool) {
        if from == to {
            return;
        }
        let Some(target) = self.reference_layers.index(Some(to)) else {
            return;
        };
        let position = self.reference_layers.layers[target].position.clone();
        let legacy_above = self.reference_layers.layers[target].above;
        let Some(source) = self.reference_layers.index(Some(from)) else {
            return;
        };
        let mut board = self.reference_layers.layers.remove(source);
        board.position = position;
        board.above = legacy_above;
        let target = self.reference_layers.index(Some(to)).unwrap();
        self.reference_layers
            .layers
            .insert(target + usize::from(above), board);
        self.references_edited();
        self.select_reference(from);
    }
    pub(crate) fn place_reference(&mut self, id: u64, gap: usize, depth: u8) {
        let Some(index) = self.reference_layers.index(Some(id)) else {
            return;
        };
        if depth > MAX_DEPTH {
            self.status = "Folder nesting limit reached".into();
            return;
        }
        self.reference_layers.layers[index].position = Some(Position::at(&self.doc, gap, depth));
        self.references_edited();
        self.select_reference(id);
    }
    pub(crate) fn reference_rows_at(&mut self, ui: &mut egui::Ui, gap: usize) {
        let ids = self
            .reference_layers
            .layers
            .iter()
            .rev()
            .filter(|b| {
                let (at, _, parent) = self.reference_layers.location(b, &self.doc);
                if at != gap {
                    return false;
                }
                if self.layer_navigation.active() {
                    return self.layer_navigation.matches_reference(&b.name);
                }
                let mut current = parent;
                while let Some(index) = current {
                    if self.doc.layers[index].collapsed {
                        return false;
                    }
                    current = self.doc.parent(index);
                }
                true
            })
            .map(|b| b.id)
            .collect();
        self.reference_rows_for_ids(ui, ids);
    }
}

fn clip_polygon(
    input: Vec<(egui::Pos2, egui::Pos2)>,
    axis: usize,
    edge: f32,
    greater: bool,
) -> Vec<(egui::Pos2, egui::Pos2)> {
    let Some(&last) = input.last() else {
        return input;
    };
    let value = |p: egui::Pos2| if axis == 0 { p.x } else { p.y };
    let inside = |p: egui::Pos2| {
        if greater {
            value(p) >= edge
        } else {
            value(p) <= edge
        }
    };
    let mut previous = last;
    let mut out = Vec::new();
    for point in input {
        if inside(previous.0) != inside(point.0) {
            let t = (edge - value(previous.0)) / (value(point.0) - value(previous.0));
            out.push((
                previous.0 + (point.0 - previous.0) * t,
                previous.1 + (point.1 - previous.1) * t,
            ));
        }
        if inside(point.0) {
            out.push(point);
        }
        previous = point;
    }
    out
}

#[cfg(test)]
mod tests {

    use crate::{
        Dudel,
        document::{Document, Layer, LayerId},
        egui,
    };

    use crate::reference_layers::{Image, MAX_IMAGES};
    use std::sync::Arc;
    fn image(color: [u8; 4]) -> Image {
        Image {
            width: 2,
            height: 2,
            rgba: color.repeat(4),
        }
    }
    fn board(app: &mut Dudel) -> u64 {
        app.insert_reference("Hair references".into(), image([0, 255, 0, 255]));
        let b = &mut app.reference_layers.layers[0];
        b.opacity = 1.0;
        b.center = [1.0, 1.0];
        b.scale = 1.0;
        b.id
    }
    #[test]
    fn frozen_reference_accounting_deduplicates_without_retaining_removed_images() {
        let mut app = Dudel {
            doc: Document::new(64, 64),
            ..Default::default()
        };
        app.insert_reference(
            "Study".into(),
            Image {
                width: 256,
                height: 256,
                rgba: [10, 20, 30, 255].repeat(256 * 256),
            },
        );
        let id = app.reference_layers.layers[0].id;
        app.place_reference(id, 0, 0);
        let image = Arc::downgrade(&app.reference_layers.layers[0].image);
        let display = app.reference_layers.display_document(&app.doc).unwrap();
        let strong_before = image.strong_count();
        let descriptor = crate::snapshot_memory::Snapshot::capture(&display);
        assert_eq!(image.strong_count(), strong_before);
        let mut registry = crate::snapshot_memory::Registry::new(&app.doc);
        registry.add_snapshot(&descriptor);
        let first = registry.additional_bytes();
        assert!(
            first >= 256 * 256 * 4,
            "frozen reference pixels must be counted"
        );
        registry.add_snapshot(&descriptor);
        assert!(
            registry.additional_bytes() - first < 256 * 256 * 4,
            "shared image is counted once"
        );
        app.reference_layers.install(Vec::new());
        drop(display);
        assert!(
            image.upgrade().is_none(),
            "descriptors must not keep pixels alive"
        );
    }
    #[test]
    fn reference_boards_composite_in_order_inherit_folder_masks_and_never_change_exports() {
        let mut app = Dudel {
            doc: Document::new(2, 2),
            ..Default::default()
        };
        app.doc.layers[0].pixels = [255, 0, 0, 255].repeat(4).into();
        app.doc.add_layer();
        app.doc.layers[1].pixels = [0, 0, 255, 128].repeat(4).into();
        let id = board(&mut app);
        let artwork = app.doc.composite();
        app.place_reference(id, 1, 0);
        let scene = app.reference_layers.display_document(&app.doc).unwrap();
        assert_eq!(&scene.composite()[..4], &[0, 127, 128, 255]);
        assert_eq!(app.doc.composite(), artwork);
        app.doc.group_active().unwrap();
        app.doc.version = 2;
        app.doc.layers[2].opacity = 0.5;
        app.doc.layers[2].mask = Some(crate::layer_mask::LayerMask {
            id: LayerId::new(),
            enabled: true,
            linked: true,
            coverage: crate::layer_mask::Mask::new(2, 2, 160).unwrap(),
        });
        app.place_reference(id, 1, 1);
        let mut oracle = app.doc.clone();
        let mut expected = Layer::raster("reference oracle".into(), 2, 2);
        expected.depth = 1;
        expected.pixels = [0, 255, 0, 255].repeat(4).into();
        oracle.layers.insert(1, expected);
        let scene = app.reference_layers.display_document(&app.doc).unwrap();
        assert_eq!(scene.composite(), oracle.composite());
        let mut prefix = crate::prefix_cache::PrefixCache::default();
        assert_eq!(
            prefix.composite_region(&scene, [0, 0, 2, 2], false),
            oracle.composite()
        );
        app.doc.layers[2].visible = false;
        let scene = app.reference_layers.display_document(&app.doc).unwrap();
        assert_eq!(scene.composite(), app.doc.composite());
        assert!(app.reference_layers.hidden.contains(&id));
    }
    #[test]
    fn twelve_images_round_trip_with_positions_and_reject_a_thirteenth_without_an_edit() {
        let mut app = Dudel {
            doc: Document::new(8, 8),
            ..Default::default()
        };
        let id = board(&mut app);
        for i in 1..MAX_IMAGES {
            app.insert_reference_image(id, format!("Hair {i}"), image([i as u8, 90, 100, 200]))
                .unwrap();
        }
        let revision = app.revision;
        assert!(
            app.insert_reference_image(id, "overflow".into(), image([1; 4]))
                .is_err()
        );
        assert_eq!(app.revision, revision);
        app.arrange_reference_images(id);
        app.place_reference(id, 0, 0);
        app.reference_layers.saved_positions(&app.doc);
        let artwork = app.doc.composite();
        let mut saved = app.doc.clone();
        saved.references = app.reference_layers.begin_save();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("boards.dudel");
        crate::storage::save_project(&path, &saved).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut payload = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(&bytes[crate::tile_project::MAGIC.len()..]),
            &mut payload,
        )
        .unwrap();
        assert!(
            payload
                .windows(5)
                .any(|tag| tag == crate::reference_layers::STACK_TRAILER),
            "older readers must reject the new board/order payload instead of discarding it"
        );
        let loaded = crate::storage::load_project(&path).unwrap();
        assert_eq!(loaded.references[0].images.len() + 1, MAX_IMAGES);
        assert_eq!(loaded.references[0].name, "Hair references");
        assert_eq!(loaded.references[0].position.as_ref().unwrap().gap, 0);
        for (a, b) in saved.references[0]
            .placements()
            .zip(loaded.references[0].placements())
        {
            assert_eq!(a.center, b.center);
            assert_eq!(a.scale, b.scale);
            assert!(a.image == b.image);
        }
        assert_eq!(loaded.composite(), artwork);
    }
    #[test]
    fn cached_reference_scene_reuses_images_and_invalidates_geometry_and_prefix() {
        let mut app = Dudel {
            doc: Document::new(32, 32),
            ..Default::default()
        };
        let id = board(&mut app);
        app.place_reference(id, 0, 0);
        let a = app.reference_layers.display_document(&app.doc).unwrap();
        let b = app.reference_layers.display_document(&app.doc).unwrap();
        assert_eq!(a.layers[0].display_key(), b.layers[0].display_key());
        assert!(Arc::ptr_eq(
            &app.reference_layers.layers[0].image,
            &a.layers[0].display_reference.as_ref().unwrap().images[0].image
        ));
        let mut prefix = crate::prefix_cache::PrefixCache::default();
        assert_eq!(
            prefix.composite_region(&a, [0, 0, 16, 16], false),
            a.composite_display_region([0, 0, 16, 16], false)
        );
        app.reference_layers.layers[0].center = [8.0, 8.0];
        let c = app.reference_layers.display_document(&app.doc).unwrap();
        assert_ne!(a.layers[0].display_key(), c.layers[0].display_key());
        assert_eq!(
            prefix.composite_region(&c, [0, 0, 16, 16], false),
            c.composite_display_region([0, 0, 16, 16], false)
        );
        assert_ne!(a.composite(), c.composite());
        assert_eq!(a.layers[0].display_region_key([20, 20, 32, 32]), 0);
        assert_eq!(c.layers[0].display_region_key([20, 20, 32, 32]), 0);
        assert!(
            c.validate().is_err(),
            "view-only references must never serialize as artwork layers"
        );
    }
    #[test]
    fn ordered_references_keep_margin_images_outside_rotated_canvas_without_double_drawing_inside()
    {
        let mut app = Dudel {
            doc: Document::new(8, 8),
            ..Default::default()
        };
        let id = board(&mut app);
        app.place_reference(id, 0, 0);
        app.reference_layers.layers[0].center = [0.0, 1.0];
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| app.prepare_reference_layers(ctx));
        let view = crate::view::View {
            origin: egui::pos2(200.0, 200.0),
            zoom: 2.0,
            rotation: 0.4,
            mirror: true,
            half: egui::vec2(4.0, 4.0),
        };
        let shapes = app.reference_margin_shapes(view);
        assert!(!shapes.is_empty());
        let mut area = 0.0;
        for shape in shapes {
            let egui::Shape::Mesh(mesh) = shape else {
                panic!("reference mesh")
            };
            for triangle in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [triangle[0], triangle[1], triangle[2]]
                    .map(|i| view.to_doc(mesh.vertices[i as usize].pos));
                let part = ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0;
                area += part;
                if part > 0.00001 {
                    assert!(
                        a.x <= 0.001 && b.x <= 0.001 && c.x <= 0.001,
                        "margin shape overlaps the canvas interior"
                    );
                }
            }
        }
        assert!((area - 2.0).abs() < 0.01);
    }
    #[test]
    fn folder_identity_carries_reference_position_through_moves_and_reopen() {
        let mut app = Dudel {
            doc: Document::new(8, 8),
            ..Default::default()
        };
        app.doc.group_active().unwrap();
        let folder = app.doc.layers[1].id;
        let id = board(&mut app);
        app.place_reference(id, 1, 1);
        app.doc
            .layers
            .insert(0, Layer::raster("new bottom".into(), 8, 8));
        app.doc.active = 2;
        let (gap, depth, parent) = app
            .reference_layers
            .location(&app.reference_layers.layers[0], &app.doc);
        assert_eq!((gap, depth, parent), (2, 1, Some(2)));
        assert_eq!(app.doc.layers[parent.unwrap()].id, folder);
        app.reference_layers.saved_positions(&app.doc);
        let mut loaded = app.reference_layers.layers.clone();
        loaded = serde_json::from_str(&serde_json::to_string(&loaded).unwrap()).unwrap();
        let mut state = crate::reference_layers::State::default();
        state.install(loaded);
        state.bind_positions(&app.doc);
        assert_eq!(state.location(&state.layers[0], &app.doc), (2, 1, Some(2)));
    }
}
