//! The texture graph editor: a node canvas, like Brush Studio's graph, for
//! the graph that makes a brush tip, a brush grain or a paper, with a preview
//! of the texture it bakes. See `docs/dev/TEXTURE_GRAPH_PLAN.md`.
//!
//! The editor works on its own copy of the graph and keeps its own undo
//! steps; every change is checked, so the graph is always one that bakes.
//! Apply hands the graph back and the app bakes it into the brush's tip or
//! grain, or the Paper window's paper; the graph is kept with them, so
//! "Edit graph…" opens it again. The preview bakes small while a change is
//! being made and a little larger once it rests. Graphs can be kept as
//! presets, listed under Templates and shared in preset files.
use crate::{
    egui,
    node_canvas::{self as canvas, View},
};
use dudel_core::library::Library;
use dudel_core::texture_graph::{
    self, CellsMode, Direction, GradientKind, KeptGraph, Link, MixMode, Node, NodeId, NodeKind,
    NoiseKind, Profile, TextureGraph, TipSource,
};

/// Side of a paper baked from a graph: the largest a paper picture takes.
const PAPER_SIDE: usize = dudel_core::paper_image::MAX_SIDE;

const UNDO_LIMIT: usize = 100;
/// Preview sides while a change is being made, and once it rests.
const MOVING: usize = 96;
const RESTING: usize = 256;

/// What the texture is for; it decides how the preview shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Tip,
    Grain,
    Paper,
}

impl Target {
    fn noun(self) -> &'static str {
        match self {
            Self::Tip => "brush tip",
            Self::Grain => "brush grain",
            Self::Paper => "paper",
        }
    }
}

/// What the editor asks of whoever opened it.
#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    /// Bake this graph into the target and keep it there.
    Apply(TextureGraph),
    Close,
}

enum Drag {
    Move {
        from: [f32; 2],
        start: Vec<(NodeId, [f32; 2])>,
    },
    Wire {
        from: NodeId,
        moved: bool,
    },
    Pan,
    Select {
        from: egui::Pos2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Output(NodeId),
    Input(NodeId, u8),
    Node(NodeId),
    Empty,
}

/// The texture last shown, and what it was baked from.
struct Preview {
    graph: TextureGraph,
    size: usize,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
}

pub(crate) struct TextureEditor {
    pub(crate) target: Target,
    pub(crate) graph: TextureGraph,
    /// Tips only: fade the texture into a round dab.
    pub(crate) round: bool,
    view: View,
    selected: Vec<NodeId>,
    drag: Option<Drag>,
    undo: Vec<TextureGraph>,
    redo: Vec<TextureGraph>,
    /// Graph position where the context menu opened, and what was there.
    context: Option<([f32; 2], Hit)>,
    /// A wire let go over empty canvas: its source, and where a node added
    /// from the menu then opening goes.
    dropped: Option<(NodeId, [f32; 2], egui::Pos2)>,
    fit: bool,
    /// A node setting is being dragged; it is one undo step.
    editing_setting: bool,
    /// A Formula being typed, kept while it does not parse yet.
    formula: Option<(NodeId, String)>,
    /// The egui pass in which the pointer was last over the canvas.
    hovered_pass: Option<u64>,
    /// Show the preview repeated two by two, to check it tiles.
    tiled: bool,
    /// Preview the selected node rather than the Output.
    show_selected: bool,
    preview: Option<Preview>,
    /// The last edit refused, and why.
    message: Option<String>,
    /// Frames left in which the window is placed in the middle.
    placing: u8,
    /// A preset name being typed (Save as preset…).
    naming: Option<crate::presets::Naming>,
}

impl TextureEditor {
    pub(crate) fn new(target: Target, graph: TextureGraph) -> Self {
        Self {
            target,
            graph,
            round: true,
            view: View::default(),
            selected: Vec::new(),
            drag: None,
            undo: Vec::new(),
            redo: Vec::new(),
            context: None,
            dropped: None,
            fit: true,
            editing_setting: false,
            formula: None,
            hovered_pass: None,
            tiled: target != Target::Tip,
            show_selected: false,
            preview: None,
            message: None,
            placing: 3,
            naming: None,
        }
    }

    /// A new editor starting from the first template.
    pub(crate) fn from_template(target: Target) -> Self {
        let graph = texture_graph::templates()
            .into_iter()
            .next()
            .map_or_else(TextureGraph::empty, |t| t.graph);
        Self::new(target, graph)
    }

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.graph.nodes.iter().find(|n| n.id == id)
    }

    fn wired(&self, id: NodeId, port: u8) -> bool {
        self.graph
            .links
            .iter()
            .any(|l| l.to == id && l.port == port)
    }

    fn node_rect(&self, node: &Node) -> egui::Rect {
        egui::Rect::from_min_size(
            self.view.to_screen(node.at),
            canvas::node_size(node.kind.inputs()) * self.view.zoom(),
        )
    }

    fn hit(&self, pointer: egui::Pos2) -> Hit {
        let reach = self.view.reach();
        for node in self.graph.nodes.iter().rev() {
            if node.kind.has_output_port()
                && self.view.output_at(node.at, 0).distance(pointer) <= reach
            {
                return Hit::Output(node.id);
            }
            for port in 0..node.kind.inputs() {
                if self.view.input_at(node.at, port).distance(pointer) <= reach {
                    return Hit::Input(node.id, port);
                }
            }
            if self.node_rect(node).contains(pointer) {
                return Hit::Node(node.id);
            }
        }
        Hit::Empty
    }

    /// Changes the graph on a copy and keeps it only if it is valid; with
    /// `undo`, the change is an undo step.
    fn edit<R>(
        &mut self,
        undo: bool,
        change: impl FnOnce(&mut TextureGraph) -> Result<R, String>,
    ) -> Option<R> {
        let mut graph = self.graph.clone();
        let result = change(&mut graph).and_then(|r| graph.validate().map(|()| r));
        match result {
            Ok(r) => {
                if undo {
                    self.checkpoint();
                }
                self.graph = graph;
                self.message = None;
                Some(r)
            }
            Err(error) => {
                if !error.is_empty() {
                    self.message = Some(error);
                }
                None
            }
        }
    }

    fn checkpoint(&mut self) {
        self.undo.push(self.graph.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub(crate) fn undo(&mut self) {
        if let Some(graph) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.graph, graph));
            self.after_history();
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(graph) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.graph, graph));
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.selected
            .retain(|id| self.graph.nodes.iter().any(|n| n.id == *id));
        self.formula = None;
        self.message = None;
    }

    pub(crate) fn add_node(&mut self, kind: NodeKind, at: [f32; 2]) -> Option<NodeId> {
        let id = NodeId(
            self.graph
                .nodes
                .iter()
                .map(|n| n.id.0 + 1)
                .max()
                .unwrap_or(0),
        );
        self.edit(true, |graph| {
            graph.nodes.push(Node { id, kind, at });
            Ok(id)
        })
        .inspect(|id| self.selected = vec![*id])
    }

    /// Wires `from`'s result into input `port` of `to`, replacing what was
    /// wired there.
    pub(crate) fn connect(&mut self, from: NodeId, to: NodeId, port: u8) -> bool {
        self.edit(true, |graph| {
            graph.links.retain(|l| !(l.to == to && l.port == port));
            graph.links.push(Link { from, to, port });
            Ok(())
        })
        .is_some()
    }

    /// Removes nodes and their wires; the Output stays.
    pub(crate) fn remove_nodes(&mut self, ids: &[NodeId]) {
        let ids: Vec<NodeId> = ids
            .iter()
            .copied()
            .filter(|id| self.node(*id).is_some_and(|n| n.kind != NodeKind::Output))
            .collect();
        if ids.is_empty() {
            self.message = Some("The Output stays: the texture is what is wired into it".into());
            return;
        }
        self.edit(true, |graph| {
            graph.nodes.retain(|n| !ids.contains(&n.id));
            graph
                .links
                .retain(|l| !ids.contains(&l.from) && !ids.contains(&l.to));
            Ok(())
        });
        self.selected.retain(|id| !ids.contains(id));
    }

    /// Replaces the graph with a template's (an undo step).
    pub(crate) fn use_template(&mut self, graph: TextureGraph) {
        self.edit(true, |g| {
            *g = graph;
            Ok(())
        });
        self.selected.clear();
        self.fit = true;
    }

    /// The graph the preview shows: the Output's, or with "Show selected"
    /// the selected node's result.
    fn shown_graph(&self) -> TextureGraph {
        let mut graph = self.graph.clone();
        if self.show_selected
            && let Some(&id) = self.selected.last()
            && self.node(id).is_some_and(|n| n.kind.has_output_port())
            && let Some(output) = graph.nodes.iter().find(|n| n.kind == NodeKind::Output)
        {
            let output = output.id;
            graph.links.retain(|l| l.to != output);
            graph.links.push(Link {
                from: id,
                to: output,
                port: 0,
            });
        }
        graph
    }

    /// Bakes the preview again when the graph changed, small while the
    /// pointer is held and larger once it rests.
    fn update_preview(&mut self, ctx: &egui::Context) {
        let held = ctx.input(|i| i.pointer.any_down());
        let size = if held { MOVING } else { RESTING };
        let graph = self.shown_graph();
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.graph == graph && (p.size == size || held))
        {
            return;
        }
        let baked = match self.target {
            Target::Tip => {
                let mut field = graph.bake(size, &|| Ok(()));
                if self.round
                    && let Ok(field) = &mut field
                {
                    texture_graph::round_off(field, size);
                }
                field
            }
            _ => graph.bake(size, &|| Ok(())),
        };
        let preview = self.preview.get_or_insert_with(|| Preview {
            graph: graph.clone(),
            size,
            texture: None,
            error: None,
        });
        preview.graph = graph;
        preview.size = size;
        match baked {
            Ok(field) => {
                let gray: Vec<u8> = field
                    .iter()
                    .map(|v| {
                        let v = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                        // A tip paints where it is white: show it as ink.
                        if self.target == Target::Tip {
                            255 - v
                        } else {
                            v
                        }
                    })
                    .collect();
                let image = egui::ColorImage::from_gray([size, size], &gray);
                match &mut preview.texture {
                    Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        preview.texture = Some(ctx.load_texture(
                            "texture graph preview",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                preview.error = None;
            }
            Err(error) => preview.error = Some(error),
        }
    }

    /// The whole editor. Returns what its owner should do.
    /// The editor; `presets` holds the artist's graph presets, listed under
    /// Templates and added to by Save as preset.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, presets: &mut Library) -> Option<Event> {
        self.update_preview(ui.ctx());
        let event = self.toolbar(ui, presets);
        if let Some(message) = &self.message {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        let height = (ui.available_height() - 4.0).max(240.0);
        ui.horizontal_top(|ui| {
            let width = (ui.available_width() - 272.0).max(200.0);
            self.canvas(ui, egui::vec2(width, height));
            ui.vertical(|ui| {
                ui.set_width(260.0);
                egui::ScrollArea::vertical()
                    .id_salt("texture graph side")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_max_width(248.0);
                        ui.spacing_mut().slider_width = 150.0;
                        self.preview_ui(ui);
                        ui.separator();
                        self.node_settings(ui);
                    });
            });
        });
        if ui.ctx().input(|i| i.pointer.any_released()) {
            self.editing_setting = false;
        }
        event
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, presets: &mut Library) -> Option<Event> {
        let mut event = None;
        ui.horizontal_wrapped(|ui| {
            let center = self.view.to_graph(self.view.canvas.center());
            ui.menu_button("Add node", |ui| {
                if let Some(kind) = catalog_ui(ui) {
                    self.add_node(kind, center);
                    ui.close();
                }
            });
            ui.menu_button("Templates", |ui| {
                ui.weak("Replaces this graph (Undo brings it back)");
                for template in texture_graph::templates() {
                    if ui
                        .button(template.name)
                        .on_hover_text(template.description)
                        .clicked()
                    {
                        self.use_template(template.graph);
                        ui.close();
                    }
                }
                if !presets.textures.is_empty() {
                    ui.separator();
                    ui.weak("Yours");
                }
                let mut delete = None;
                for preset in &presets.textures {
                    if crate::presets::chip(ui, false, &preset.name, "", true, &mut delete) {
                        self.use_template(preset.graph.clone());
                        ui.close();
                    }
                }
                if let Some(name) = delete {
                    presets.textures.retain(|p| p.name != name);
                }
            });
            if ui
                .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo"))
                .on_hover_text("Undo the last graph change (Ctrl+Z)")
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled(!self.redo.is_empty(), egui::Button::new("Redo"))
                .clicked()
            {
                self.redo();
            }
            let selection = self.selected.clone();
            if !selection.is_empty() && ui.button("Delete").clicked() {
                self.remove_nodes(&selection);
            }
            if ui.button("Fit").on_hover_text("Show every node").clicked() {
                self.fit = true;
            }
            // The new preset under Templates is the confirmation.
            let graph = &self.graph;
            crate::presets::save_as(
                ui,
                &mut self.naming,
                crate::presets::Kind::Texture,
                true,
                "Keep this graph to start from again: it is listed under Templates and saved \
                 in preset files (File › Export › Presets and templates…)",
                |name| presets.keep_texture(name, graph.clone()),
            );
            ui.separator();
            if ui
                .button("Apply")
                .on_hover_text(format!("Make the {} from this graph", self.target.noun()))
                .clicked()
            {
                event = Some(Event::Apply(self.graph.clone()));
            }
            if ui
                .button("Close")
                .on_hover_text("Leave without applying")
                .clicked()
            {
                event = Some(Event::Close);
            }
        });
        event
    }

    fn preview_ui(&mut self, ui: &mut egui::Ui) {
        let side = ui.available_width().min(248.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2.0, egui::Color32::from_gray(128));
        if let Some(preview) = &self.preview {
            if let Some(error) = &preview.error {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    error,
                    egui::FontId::proportional(12.0),
                    ui.visuals().error_fg_color,
                );
            } else if let Some(texture) = &preview.texture {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                if self.tiled {
                    let half = rect.size() / 2.0;
                    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                        let min = rect.min + egui::vec2(half.x * x, half.y * y);
                        painter.image(
                            texture.id(),
                            egui::Rect::from_min_size(min, half),
                            uv,
                            egui::Color32::WHITE,
                        );
                    }
                } else {
                    painter.image(texture.id(), rect, uv, egui::Color32::WHITE);
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.tiled, "Tiled")
                .on_hover_text("Show the texture two by two, to check it repeats without a seam");
            ui.checkbox(&mut self.show_selected, "Selected node")
                .on_hover_text("Show what the selected node makes instead of the Output");
            if self.target == Target::Tip {
                ui.checkbox(&mut self.round, "Round")
                    .on_hover_text("Fade the texture out toward a circle, so it paints as a dab");
            }
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        self.view.canvas = rect;
        if response.hovered() || response.dragged() {
            self.hovered_pass = Some(ui.ctx().cumulative_pass_nr());
        }
        if std::mem::take(&mut self.fit) {
            self.fit_view();
        }
        self.canvas_input(ui, &response);
        self.paint(ui, rect, &response);
        self.hover_help(&response);
        self.context_menu(&response);
        self.dropped_wire_ui(ui.ctx());
    }

    fn fit_view(&mut self) {
        let bounds = self
            .graph
            .nodes
            .iter()
            .map(|n| {
                egui::Rect::from_min_size(
                    egui::pos2(n.at[0], n.at[1]),
                    canvas::node_size(n.kind.inputs()),
                )
            })
            .fold(egui::Rect::NOTHING, |a, b| a.union(b));
        self.view.fit(bounds);
    }

    fn canvas_input(&mut self, ui: &egui::Ui, response: &egui::Response) {
        if let Some(pointer) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.view.zoom_at(pointer, scroll);
                ui.ctx()
                    .input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        let modifiers = ui.input(|i| i.modifiers);
        let adding = modifiers.shift || modifiers.command || modifiers.ctrl;
        if response.drag_started_by(egui::PointerButton::Middle) {
            self.drag = Some(Drag::Pan);
        } else if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let drag = match self.hit(origin) {
                Hit::Output(from) => Drag::Wire { from, moved: false },
                Hit::Input(to, port) => {
                    // Pick up the wire there to move it elsewhere.
                    match self.edit(true, |graph| {
                        let at = graph
                            .links
                            .iter()
                            .position(|l| l.to == to && l.port == port)
                            .ok_or_else(String::new)?;
                        Ok(graph.links.remove(at).from)
                    }) {
                        Some(from) => Drag::Wire { from, moved: true },
                        None => Drag::Pan,
                    }
                }
                Hit::Node(id) => {
                    if !self.selected.contains(&id) {
                        if !adding {
                            self.selected.clear();
                        }
                        self.selected.push(id);
                    }
                    self.checkpoint();
                    let start = self
                        .selected
                        .iter()
                        .filter_map(|id| self.node(*id).map(|n| (*id, n.at)))
                        .collect();
                    Drag::Move {
                        from: self.view.to_graph(origin),
                        start,
                    }
                }
                Hit::Empty if modifiers.shift => Drag::Select { from: origin },
                Hit::Empty => Drag::Pan,
            };
            self.drag = Some(drag);
        }
        if response.dragged() {
            let pointer = response.interact_pointer_pos();
            match &self.drag {
                Some(Drag::Pan) => self.view.pan += response.drag_delta(),
                Some(Drag::Move { from, start }) => {
                    if let Some(pointer) = pointer {
                        let now = self.view.to_graph(pointer);
                        let offset = [now[0] - from[0], now[1] - from[1]];
                        for (id, at) in start {
                            if let Some(node) = self.graph.nodes.iter_mut().find(|n| n.id == *id) {
                                node.at = [at[0] + offset[0], at[1] + offset[1]];
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if response.drag_stopped() {
            let pointer = response
                .interact_pointer_pos()
                .or(ui.input(|i| i.pointer.latest_pos()));
            match self.drag.take() {
                Some(Drag::Wire { from, moved }) => match pointer.map(|p| (p, self.hit(p))) {
                    Some((_, Hit::Input(to, port))) => {
                        self.connect(from, to, port);
                    }
                    Some((pointer, Hit::Empty)) if !moved && self.view.canvas.contains(pointer) => {
                        self.dropped = Some((from, self.view.to_graph(pointer), pointer));
                    }
                    _ => {}
                },
                Some(Drag::Select { from }) => {
                    if let Some(pointer) = pointer {
                        let area = egui::Rect::from_two_pos(from, pointer);
                        for node in &self.graph.nodes {
                            if area.intersects(self.node_rect(node))
                                && !self.selected.contains(&node.id)
                            {
                                self.selected.push(node.id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            match self.hit(pointer) {
                Hit::Node(id) | Hit::Output(id) | Hit::Input(id, _) => {
                    if adding {
                        if let Some(index) = self.selected.iter().position(|s| *s == id) {
                            self.selected.remove(index);
                        } else {
                            self.selected.push(id);
                        }
                    } else {
                        self.selected = vec![id];
                    }
                }
                Hit::Empty if !adding => self.selected.clear(),
                Hit::Empty => {}
            }
        }
        if response.secondary_clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let hit = self.hit(pointer);
            if let Hit::Node(id) = hit
                && !self.selected.contains(&id)
            {
                self.selected = vec![id];
            }
            self.context = Some((self.view.to_graph(pointer), hit));
        }
    }

    fn hover_help(&self, response: &egui::Response) {
        if self.drag.is_some() || self.dropped.is_some() {
            return;
        }
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        let help = match self.hit(pointer) {
            Hit::Node(id) => self.node(id).map(|n| n.kind.description().to_owned()),
            Hit::Input(id, port) => self.node(id).map(|n| {
                let name = n
                    .kind
                    .port_names()
                    .get(usize::from(port))
                    .copied()
                    .unwrap_or("Input");
                if self.wired(id, port) {
                    format!("{name} · drag to move this wire, or off to remove it")
                } else {
                    format!("{name} · drag a wire here from an output")
                }
            }),
            Hit::Output(_) => Some(
                "Drag to an input to connect, or onto empty canvas to add a node there".to_owned(),
            ),
            Hit::Empty => None,
        };
        if let Some(help) = help {
            response.clone().on_hover_text_at_pointer(help);
        }
    }

    fn context_menu(&mut self, response: &egui::Response) {
        response.context_menu(|ui| {
            let Some((at, hit)) = self.context else {
                return;
            };
            if let Hit::Node(_) = hit {
                let selection = self.selected.clone();
                let label = if selection.len() == 1 {
                    "Delete node".to_owned()
                } else {
                    format!("Delete {} nodes", selection.len())
                };
                if ui.button(label).clicked() {
                    self.remove_nodes(&selection);
                    ui.close();
                }
                ui.separator();
            }
            ui.label("Add node");
            if let Some(kind) = catalog_ui(ui) {
                self.add_node(kind, at);
                ui.close();
            }
        });
    }

    /// After a wire is let go over empty canvas: the node list there; the
    /// node chosen is added where the wire ended, wired from its source.
    fn dropped_wire_ui(&mut self, ctx: &egui::Context) {
        let Some((from, at, screen)) = self.dropped else {
            return;
        };
        let mut chosen = None;
        let area = egui::Area::new(egui::Id::new("texture graph wire drop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.weak("Connect to a new node");
                    chosen = catalog_ui_wired(ui);
                });
            });
        let pressed_elsewhere = ctx.input(|i| i.pointer.any_pressed())
            && ctx
                .pointer_interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p));
        if let Some(kind) = chosen {
            self.dropped = None;
            if let Some(id) = self.add_node(kind, at) {
                self.connect(from, id, 0);
                // One undo step for the node and its wire.
                if self.undo.len() >= 2 {
                    self.undo.pop();
                }
            }
        } else if pressed_elsewhere || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.dropped = None;
        }
    }

    fn paint(&self, ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
        let painter = ui.painter_at(rect);
        let visuals = ui.visuals();
        canvas::paint_grid(&painter, visuals, rect, &self.view);
        let zoom = self.view.zoom();
        let wire = canvas::wire_stroke(visuals, zoom);
        let position = |id: NodeId| self.node(id).map(|n| n.at);
        for link in &self.graph.links {
            if let (Some(a), Some(b)) = (position(link.from), position(link.to)) {
                canvas::paint_wire(
                    &painter,
                    self.view.output_at(a, 0),
                    self.view.input_at(b, link.port),
                    wire,
                    zoom,
                );
            }
        }
        match &self.drag {
            Some(Drag::Wire { from, .. }) => {
                if let (Some(a), Some(b)) = (position(*from), response.interact_pointer_pos()) {
                    canvas::paint_wire(
                        &painter,
                        self.view.output_at(a, 0),
                        b,
                        egui::Stroke::new(wire.width, visuals.selection.stroke.color),
                        zoom,
                    );
                }
            }
            Some(Drag::Select { from }) => {
                if let Some(pointer) = response.interact_pointer_pos() {
                    canvas::paint_selection_box(
                        &painter,
                        visuals,
                        egui::Rect::from_two_pos(*from, pointer),
                    );
                }
            }
            _ => {}
        }
        for node in &self.graph.nodes {
            let r = self.node_rect(node);
            let is_output = node.kind == NodeKind::Output;
            let border = if self.selected.contains(&node.id) {
                egui::Stroke::new(2.0_f32, visuals.selection.stroke.color)
            } else {
                egui::Stroke::new(1.0_f32, visuals.widgets.noninteractive.bg_stroke.color)
            };
            let header_fill = if is_output {
                visuals.selection.bg_fill
            } else {
                visuals.widgets.inactive.bg_fill
            };
            canvas::paint_frame(
                &painter,
                visuals,
                r,
                zoom,
                border,
                header_fill,
                node.kind.name(),
            );
            for (port, name) in node.kind.port_names().iter().enumerate() {
                let port = port as u8;
                canvas::paint_input(
                    &painter,
                    visuals,
                    self.view.input_at(node.at, port),
                    zoom,
                    name,
                    self.wired(node.id, port),
                );
            }
            if node.kind.has_output_port() {
                canvas::paint_output(&painter, visuals, self.view.output_at(node.at, 0), zoom);
            }
            let unwired = (0..node.kind.inputs()).all(|port| !self.wired(node.id, port));
            let note = if is_output && unwired {
                Some(("Not connected: black".to_owned(), visuals.warn_fg_color))
            } else if node.kind.inputs() > 0
                && unwired
                && !matches!(node.kind, NodeKind::Formula { .. })
            {
                Some(("Needs an input".to_owned(), visuals.warn_fg_color))
            } else {
                setting_label(&node.kind).map(|text| (text, visuals.weak_text_color()))
            };
            if let Some((text, color)) = note {
                canvas::paint_footer(&painter, r, zoom, text, color);
            }
        }
    }

    fn node_settings(&mut self, ui: &mut egui::Ui) {
        let Some(&selected) = self.selected.last() else {
            note(
                ui,
                "Select a node to change its settings. Right-click the canvas to add nodes, \
                 or drag from a node's output onto empty canvas.",
            );
            return;
        };
        if self.selected.len() > 1 {
            ui.strong(format!("{} nodes selected", self.selected.len()));
            return;
        }
        let Some(mut kind) = self.node(selected).map(|n| n.kind.clone()) else {
            self.selected.clear();
            return;
        };
        let before = kind.clone();
        ui.strong(kind.name());
        note(ui, kind.description());
        let mut formula = self.formula.take();
        kind_settings(ui, &mut kind, selected, &mut formula);
        self.formula = formula;
        if kind != before {
            // One undo step per gesture.
            let held = ui.ctx().input(|i| i.pointer.any_down());
            let undo = !held || !self.editing_setting;
            self.editing_setting = held;
            self.edit(undo, |graph| {
                if let Some(node) = graph.nodes.iter_mut().find(|n| n.id == selected) {
                    node.kind = kind;
                }
                Ok(())
            });
        }
    }

    /// Keys while the pointer is over the canvas: Delete, Ctrl+Z, Ctrl+Y or
    /// Ctrl+Shift+Z, Ctrl+A and Esc. Taken before the app's shortcuts, so
    /// they never act on the document. Returns whether one was used.
    pub(crate) fn keys(&mut self, ctx: &egui::Context) -> bool {
        use egui::{Key, Modifiers};
        if ctx.wants_keyboard_input()
            || self
                .hovered_pass
                .is_none_or(|hovered| hovered + 1 < ctx.cumulative_pass_nr())
        {
            return false;
        }
        let key = |modifiers: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || key(Modifiers::COMMAND, Key::Y) {
            self.redo();
        } else if key(Modifiers::COMMAND, Key::Z) {
            self.undo();
        } else if key(Modifiers::COMMAND, Key::A) {
            self.selected = self.graph.nodes.iter().map(|n| n.id).collect();
        } else if key(Modifiers::NONE, Key::Delete) || key(Modifiers::NONE, Key::Backspace) {
            let selection = self.selected.clone();
            if !selection.is_empty() {
                self.remove_nodes(&selection);
            }
        } else if key(Modifiers::NONE, Key::Escape) {
            self.selected.clear();
        } else {
            return false;
        }
        true
    }
}

impl crate::Dudel {
    /// Opens the texture graph editor for `target`, on `graph` or, without
    /// one, on the first template.
    pub(crate) fn open_texture_editor(&mut self, target: Target, graph: Option<TextureGraph>) {
        self.texture_editor = Some(match graph {
            Some(graph) => TextureEditor::new(target, graph),
            None => TextureEditor::from_template(target),
        });
    }

    /// Brush settings › Tip shape › From a graph… (Edit graph… once the tip
    /// was made from one).
    pub(crate) fn open_tip_graph(&mut self) {
        let source = self.brush.tip_graph.clone();
        let round = source.as_ref().is_none_or(|s| s.round);
        self.open_texture_editor(Target::Tip, source.map(|s| s.graph));
        if let Some(editor) = &mut self.texture_editor {
            editor.round = round;
        }
    }

    /// Brush settings › Texture › From a graph…
    pub(crate) fn open_grain_graph(&mut self) {
        let graph = self.brush.grain_graph.clone();
        self.open_texture_editor(Target::Grain, graph);
    }

    /// The editor's window, while it is open.
    pub(crate) fn texture_editor_window(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.texture_editor.as_mut() else {
            return;
        };
        let mut open = true;
        let mut event = None;
        let title = format!("Texture graph · {}", editor.target.noun());
        let screen = ctx.content_rect();
        let place = egui::Rect::from_center_size(
            screen.center(),
            egui::vec2(960.0, 600.0).min(screen.size() * 0.9),
        );
        let mut window = egui::Window::new(title)
            .id(egui::Id::new("texture graph editor"))
            .open(&mut open)
            .default_rect(place);
        // Centered over its first frames, while the screen size settles.
        if editor.placing > 0 {
            editor.placing -= 1;
            window = window.current_pos(place.min);
        }
        window
            .min_size([560.0, 360.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| event = editor.ui(ui, &mut self.presets));
        if !open {
            event = Some(Event::Close);
        }
        match event {
            Some(Event::Close) => self.texture_editor = None,
            Some(Event::Apply(graph)) => {
                let target = editor_target(self.texture_editor.as_ref());
                self.apply_texture_graph(target, graph);
            }
            None => {}
        }
    }

    /// Bakes `graph` into the target and keeps it there. A tip or grain
    /// goes into the current brush and the editor stays open to try it; a
    /// paper goes into the Paper window, which the editor closes to return
    /// to. When baking fails, the editor stays open and says why.
    pub(crate) fn apply_texture_graph(&mut self, target: Target, graph: TextureGraph) {
        let check = || Ok(());
        let result = match target {
            Target::Tip => {
                let round = self.texture_editor.as_ref().is_none_or(|e| e.round);
                graph.tip(round, &check).map(|image| {
                    self.brush.image = Some(image);
                    self.brush.tip = crate::brush::Tip::Image;
                    self.brush.tip_graph = Some(TipSource { graph, round });
                    self.scratchpad.reset_stroke();
                    "Tip made from the graph — try it on the canvas; Save as new to keep this brush"
                })
            }
            Target::Grain => graph.grain(&check).map(|grain| {
                self.brush.grain = Some(grain);
                if self.brush.grain_amount <= 0.0 {
                    self.brush.grain_amount = 0.5;
                }
                self.brush.grain_graph = Some(graph);
                self.scratchpad.reset_stroke();
                "Grain made from the graph — try it on the canvas; Save as new to keep this brush"
            }),
            Target::Paper => self.paper_from_graph(graph).map(|()| {
                self.texture_editor = None;
                "Paper made from the graph — Apply in the Paper window to use it"
            }),
        };
        match result {
            Ok(status) => self.status = status.into(),
            Err(error) => {
                let message = format!("Could not make the {}: {error}", target.noun());
                if let Some(editor) = &mut self.texture_editor {
                    editor.message = Some(message.clone());
                }
                self.status = message;
            }
        }
    }

    /// The Paper window's paper baked from `graph`, keeping the paper's
    /// roughness, size and absorbency when it was already a picture.
    fn paper_from_graph(&mut self, graph: TextureGraph) -> Result<(), String> {
        let Some(form) = &mut self.paper_form else {
            return Err("the Paper window was closed".into());
        };
        let image = graph.paper(PAPER_SIDE, &|| Ok(()))?;
        let kept = KeptGraph::new(graph)?;
        form.use_graph(image, kept);
        Ok(())
    }

    /// Screenshot scene: the editor on the Canvas template, its Mix node
    /// selected.
    pub(crate) fn texture_graph_capture_fixture(&mut self) {
        let template = texture_graph::templates()
            .into_iter()
            .find(|t| t.name == "Canvas")
            .expect("the Canvas template");
        let mut editor = TextureEditor::new(Target::Paper, template.graph);
        editor.selected = editor
            .graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Mix { .. }))
            .map(|n| n.id)
            .collect();
        self.texture_editor = Some(editor);
    }
}

fn editor_target(editor: Option<&TextureEditor>) -> Target {
    editor.map_or(Target::Paper, |e| e.target)
}

/// The node list, grouped, as menus.
fn catalog_ui(ui: &mut egui::Ui) -> Option<NodeKind> {
    let mut chosen = None;
    for (group, kinds) in NodeKind::catalog() {
        ui.menu_button(group, |ui| {
            for kind in kinds {
                if ui
                    .button(kind.name())
                    .on_hover_text(kind.description())
                    .clicked()
                {
                    chosen = Some(kind);
                    ui.close();
                }
            }
        });
    }
    chosen
}

/// The nodes that take an input, in one list.
fn catalog_ui_wired(ui: &mut egui::Ui) -> Option<NodeKind> {
    let mut chosen = None;
    for (_, kinds) in NodeKind::catalog() {
        for kind in kinds.into_iter().filter(|k| k.inputs() > 0) {
            if ui
                .button(kind.name())
                .on_hover_text(kind.description())
                .clicked()
            {
                chosen = Some(kind);
            }
        }
    }
    chosen
}

/// Small wrapped help text.
fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).small()).wrap());
}

/// A setting's name above its slider, so it fits the narrow strip.
fn labeled(ui: &mut egui::Ui, label: &str, slider: egui::Slider) -> egui::Response {
    ui.label(label);
    ui.add(slider)
}

fn seed_ui(ui: &mut egui::Ui, seed: &mut u32) {
    ui.horizontal(|ui| {
        ui.label("Seed");
        ui.add(egui::DragValue::new(seed).range(0..=9999));
    });
}

fn count_ui(ui: &mut egui::Ui, label: &str, count: &mut u32) {
    labeled(
        ui,
        label,
        egui::Slider::new(count, 1..=texture_graph::MAX_COUNT).logarithmic(true),
    );
}

/// Choices in a wrapped row of toggles.
fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    ui.horizontal_wrapped(|ui| {
        for (option, name) in options {
            ui.selectable_value(value, *option, *name);
        }
    });
}

/// The settings of one node kind.
fn kind_settings(
    ui: &mut egui::Ui,
    kind: &mut NodeKind,
    id: NodeId,
    formula: &mut Option<(NodeId, String)>,
) {
    match kind {
        NodeKind::Output => note(
            ui,
            "What is wired here is the texture: white is full strength, black none.",
        ),
        NodeKind::Noise {
            kind,
            scale,
            octaves,
            roughness,
            seed,
        } => {
            choice(
                ui,
                kind,
                &[(NoiseKind::Perlin, "Perlin"), (NoiseKind::Value, "Value")],
            );
            count_ui(ui, "Bumps across", scale);
            labeled(ui, "Detail layers", egui::Slider::new(octaves, 1..=8));
            labeled(ui, "Roughness", egui::Slider::new(roughness, 0.0..=1.0))
                .on_hover_text("How strong each finer layer is next to the one before");
            seed_ui(ui, seed);
        }
        NodeKind::Cells {
            mode,
            scale,
            jitter,
            seed,
        } => {
            choice(
                ui,
                mode,
                &[
                    (CellsMode::Edges, "Edges"),
                    (CellsMode::Distance, "Distance"),
                    (CellsMode::Flat, "Flat"),
                ],
            );
            count_ui(ui, "Cells across", scale);
            labeled(ui, "Irregularity", egui::Slider::new(jitter, 0.0..=1.0));
            seed_ui(ui, seed);
        }
        NodeKind::Stripes {
            direction,
            count,
            width,
            profile,
        } => {
            choice(
                ui,
                direction,
                &[
                    (Direction::Vertical, "Vertical"),
                    (Direction::Horizontal, "Horizontal"),
                    (Direction::Rising, "Rising"),
                    (Direction::Falling, "Falling"),
                ],
            );
            choice(
                ui,
                profile,
                &[(Profile::Wave, "Soft"), (Profile::Sharp, "Hard")],
            );
            count_ui(ui, "Stripes across", count);
            if *profile == Profile::Sharp {
                labeled(ui, "Width", egui::Slider::new(width, 0.0..=1.0));
            }
        }
        NodeKind::Dots {
            count,
            radius,
            softness,
            stagger,
        } => {
            if *stagger {
                // Staggered rows tile only with an even count.
                let mut half = (*count / 2).max(1);
                labeled(
                    ui,
                    "Dots across",
                    egui::Slider::new(&mut half, 1..=texture_graph::MAX_COUNT / 2)
                        .custom_formatter(|v, _| format!("{}", v as u32 * 2)),
                );
                *count = half * 2;
            } else {
                count_ui(ui, "Dots across", count);
            }
            labeled(ui, "Size", egui::Slider::new(radius, 0.0..=0.75));
            labeled(ui, "Softness", egui::Slider::new(softness, 0.0..=1.0));
            if ui
                .checkbox(stagger, "Stagger rows")
                .on_hover_text("Move every other row half a dot, like a halftone")
                .changed()
                && *stagger
            {
                *count = (*count + 1).min(texture_graph::MAX_COUNT) & !1;
            }
        }
        NodeKind::Checker { count } => count_ui(ui, "Squares across", count),
        NodeKind::Weave { count, width } => {
            count_ui(ui, "Threads across", count);
            labeled(ui, "Thread width", egui::Slider::new(width, 0.05..=1.0));
        }
        NodeKind::Gradient { kind } => {
            choice(
                ui,
                kind,
                &[
                    (GradientKind::Radial, "Radial"),
                    (GradientKind::Linear, "Linear"),
                ],
            );
            note(
                ui,
                "A gradient does not repeat, so a paper made with it shows seams.",
            );
        }
        NodeKind::Constant { value } => {
            labeled(ui, "Value", egui::Slider::new(value, 0.0..=1.0));
        }
        NodeKind::X | NodeKind::Y => {}
        NodeKind::Transform {
            repeat,
            offset,
            turns,
            mirror,
        } => {
            labeled(ui, "Repeat", egui::Slider::new(repeat, 1..=16));
            labeled(
                ui,
                "Move across",
                egui::Slider::new(&mut offset[0], 0.0..=1.0),
            );
            labeled(
                ui,
                "Move down",
                egui::Slider::new(&mut offset[1], 0.0..=1.0),
            );
            ui.horizontal(|ui| {
                ui.label("Turn");
                for (t, name) in [(0, "0°"), (1, "90°"), (2, "180°"), (3, "270°")] {
                    ui.selectable_value(turns, t, name);
                }
            });
            ui.checkbox(mirror, "Mirror");
        }
        NodeKind::Warp { amount, angle } => {
            labeled(ui, "Amount", egui::Slider::new(amount, 0.0..=0.5));
            labeled(
                ui,
                "Direction",
                egui::Slider::new(angle, -180.0..=180.0).suffix("°"),
            );
            note(
                ui,
                "Where \"by\" is lighter than middle gray the image moves toward the \
                 direction, where darker away.",
            );
        }
        NodeKind::Blur { radius } => {
            labeled(
                ui,
                "Radius",
                egui::Slider::new(radius, 0.0..=0.25)
                    .custom_formatter(|v, _| format!("{:.1}%", v * 100.0)),
            )
            .on_hover_text("A share of the texture's width");
        }
        NodeKind::Levels {
            in_low,
            in_high,
            out_low,
            out_high,
        } => {
            ui.label("From");
            labeled(ui, "Low", egui::Slider::new(in_low, 0.0..=1.0));
            labeled(ui, "High", egui::Slider::new(in_high, 0.0..=1.0));
            ui.label("To");
            labeled(ui, "Low ", egui::Slider::new(out_low, 0.0..=1.0));
            labeled(ui, "High ", egui::Slider::new(out_high, 0.0..=1.0));
            if *in_high <= *in_low {
                if *in_low <= 0.99 {
                    *in_high = *in_low + 0.01;
                } else {
                    *in_low = *in_high - 0.01;
                }
            }
        }
        NodeKind::Curve(curve) => {
            crate::dynamics::curve_ui(ui, curve);
            if ui.small_button("Reset curve").clicked() {
                *curve = Default::default();
            }
        }
        NodeKind::Threshold { at, softness } => {
            labeled(ui, "At", egui::Slider::new(at, 0.0..=1.0));
            labeled(ui, "Softness", egui::Slider::new(softness, 0.0..=1.0));
        }
        NodeKind::Invert => {}
        NodeKind::Mix { mode, amount } => {
            ui.horizontal_wrapped(|ui| {
                for option in MixMode::ALL {
                    ui.selectable_value(mode, option, option.name());
                }
            });
            labeled(ui, "Amount", egui::Slider::new(amount, 0.0..=1.0));
            note(
                ui,
                "Where \"factor\" is wired, it scales the amount at each point, as a mask.",
            );
        }
        NodeKind::Formula { expression } => {
            let mut draft = match formula {
                Some((at, text)) if *at == id => text.clone(),
                _ => expression.clone(),
            };
            ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .font(egui::TextStyle::Monospace)
                    .char_limit(dudel_core::brush_formula::MAX_CHARS)
                    .desired_width(f32::INFINITY),
            );
            match dudel_core::brush_formula::Program::parse(&draft) {
                Ok(_) => *expression = draft.clone(),
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            }
            *formula = Some((id, draft));
            note(
                ui,
                &format!(
                    "a, b and c are the inputs, 0 to 1 (unwired is 0); the result is kept \
                     between 0 and 1. Names: {}.",
                    dudel_core::brush_formula::NAMES
                ),
            );
        }
    }
}

/// A short summary of a node's setting, shown on the node.
fn setting_label(kind: &NodeKind) -> Option<String> {
    Some(match kind {
        NodeKind::Noise {
            kind,
            scale,
            octaves,
            ..
        } => format!(
            "{} · {scale} · {octaves} layers",
            if *kind == NoiseKind::Perlin {
                "Perlin"
            } else {
                "Value"
            }
        ),
        NodeKind::Cells { scale, .. } => format!("{scale} across"),
        NodeKind::Stripes { count, .. }
        | NodeKind::Dots { count, .. }
        | NodeKind::Checker { count }
        | NodeKind::Weave { count, .. } => format!("{count} across"),
        NodeKind::Constant { value } => format!("{value:.2}"),
        NodeKind::Transform { repeat, turns, .. } => {
            format!("×{repeat} · {}°", u32::from(*turns) * 90)
        }
        NodeKind::Blur { radius } => format!("{:.1}%", radius * 100.0),
        NodeKind::Threshold { at, .. } => format!("At {at:.2}"),
        NodeKind::Mix { mode, amount } => format!("{} · {:.0}%", mode.name(), amount * 100.0),
        NodeKind::Formula { expression } => {
            let short: String = expression.chars().take(18).collect();
            if expression.chars().count() > 18 {
                format!("{short}…")
            } else {
                short
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> TextureEditor {
        TextureEditor::new(Target::Paper, TextureGraph::empty())
    }

    fn output(editor: &TextureEditor) -> NodeId {
        editor
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Output)
            .unwrap()
            .id
    }

    #[test]
    fn edits_keep_the_graph_valid_and_undo_step_by_step() {
        let mut editor = editor();
        let out = output(&editor);
        let invert = editor.add_node(NodeKind::Invert, [0.0, 0.0]).unwrap();
        let other = editor.add_node(NodeKind::Invert, [0.0, 0.0]).unwrap();
        assert!(editor.connect(invert, out, 0));
        assert!(editor.connect(other, invert, 0));
        // A loop is refused with a reason and changes nothing.
        let before = editor.graph.clone();
        assert!(!editor.connect(invert, other, 0));
        assert_eq!(editor.graph, before);
        assert!(editor.message.as_deref().unwrap().contains("loop"));
        // A second wire into one input replaces the first.
        let constant = editor
            .add_node(NodeKind::Constant { value: 0.5 }, [0.0, 0.0])
            .unwrap();
        assert!(editor.connect(constant, out, 0));
        assert_eq!(editor.graph.links.iter().filter(|l| l.to == out).count(), 1);
        // The Output cannot be removed; other nodes take their wires along.
        editor.remove_nodes(&[out]);
        assert!(editor.node(out).is_some());
        editor.remove_nodes(&[invert]);
        assert!(
            editor
                .graph
                .links
                .iter()
                .all(|l| l.from != invert && l.to != invert)
        );
        editor.graph.validate().unwrap();
        // Undo walks back each step to the start, and redo forward again.
        let after = editor.graph.clone();
        while !editor.undo.is_empty() {
            editor.undo();
        }
        assert_eq!(editor.graph, TextureGraph::empty());
        while !editor.redo.is_empty() {
            editor.redo();
        }
        assert_eq!(editor.graph, after);
    }

    #[test]
    fn templates_replace_the_graph_and_the_preview_can_show_one_node() {
        let mut editor = editor();
        let template = texture_graph::templates().remove(1);
        editor.use_template(template.graph.clone());
        assert_eq!(editor.graph, template.graph);
        let noise = editor
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::Noise { .. }))
            .unwrap()
            .id;
        editor.selected = vec![noise];
        assert_eq!(editor.shown_graph(), editor.graph);
        editor.show_selected = true;
        let shown = editor.shown_graph();
        shown.validate().unwrap();
        let out = output(&editor);
        assert_eq!(
            shown.links.iter().find(|l| l.to == out).map(|l| l.from),
            Some(noise)
        );
        editor.undo();
        assert_eq!(editor.graph, TextureGraph::empty());
    }

    /// Runs one frame of the editor in a 1000 × 640 window with `events`.
    fn frame(ctx: &egui::Context, editor: &mut TextureEditor, events: Vec<egui::Event>) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 640.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = editor.ui(ui, &mut Library::default());
                });
            },
        );
    }

    #[test]
    fn dragging_from_an_output_to_an_input_wires_them_and_ctrl_z_undoes_it() {
        let ctx = egui::Context::default();
        let mut editor = editor();
        let constant = editor
            .add_node(NodeKind::Constant { value: 0.7 }, [0.0, 0.0])
            .unwrap();
        let out = output(&editor);
        editor
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == out)
            .unwrap()
            .at = [260.0, 40.0];
        editor.selected.clear();
        editor.fit = true;
        for _ in 0..2 {
            frame(&ctx, &mut editor, vec![]);
        }
        let from = editor.view.output_at(editor.node(constant).unwrap().at, 0);
        let to = editor.view.input_at(editor.node(out).unwrap().at, 0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from)]);
        frame(&ctx, &mut editor, vec![button(from, true)]);
        for step in 1..=6 {
            let at = from + (to - from) * (step as f32 / 6.0);
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        }
        frame(&ctx, &mut editor, vec![button(to, false)]);
        frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            editor.graph.links,
            vec![Link {
                from: constant,
                to: out,
                port: 0
            }]
        );
        // The preview shows the wired value once the pointer rests.
        frame(&ctx, &mut editor, vec![]);
        assert_eq!(editor.preview.as_ref().unwrap().graph, editor.graph);
        // Ctrl+Z over the canvas undoes the wire, and only that.
        let undo = egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![undo],
                modifiers: egui::Modifiers::COMMAND,
                ..Default::default()
            },
            |ctx| {
                assert!(editor.keys(ctx));
            },
        );
        assert!(editor.graph.links.is_empty());
        assert!(editor.node(constant).is_some());
    }

    #[test]
    fn the_editor_draws_and_previews_every_template() {
        let ctx = egui::Context::default();
        for template in texture_graph::templates() {
            for target in [Target::Tip, Target::Grain, Target::Paper] {
                let mut editor = TextureEditor::new(target, template.graph.clone());
                editor.selected = vec![editor.graph.nodes[0].id];
                for _ in 0..2 {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1000.0, 640.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                assert_eq!(editor.ui(ui, &mut Library::default()), None);
                            });
                        },
                    );
                }
                let preview = editor.preview.as_ref().unwrap();
                assert!(preview.error.is_none(), "{}", template.name);
                assert_eq!(preview.size, RESTING);
                assert!(preview.texture.is_some());
            }
        }
    }
}
