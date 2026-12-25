//! The Pointer picks a comic panel: a tap inside one selects a layer in its
//! folder, so moving between panels needs no trip to the layer list. Its Cut,
//! Merge and Move modes change the panels of a finished page.
use crate::document::LayerId;
use crate::{Dudel, egui, tools::Tool};
use dudel_core::panel_page::{self, Change};
use std::collections::HashMap;

/// Screen points a press may wander and still be a tap; more is a pan.
const TAP: f32 = 6.0;

#[derive(Default)]
pub(crate) struct PanelPick {
    /// Where a press that may become a tap started, on screen.
    press: Option<egui::Pos2>,
    /// The layer last used in each panel's folder, to come back to.
    last: HashMap<LayerId, LayerId>,
    /// The folder a tap opened. The next tap closes it, or a page of panels
    /// would fill the layer list.
    opened: Option<LayerId>,
    /// What a Pointer drag does to the panels, until turned off.
    mode: Option<Change>,
    /// That drag, in canvas pixels.
    drag: Option<[egui::Pos2; 2]>,
    /// The border width and color being chosen, with those they started from.
    style: Option<[(f64, [u8; 3]); 2]>,
}

impl Dudel {
    /// Follow a Pointer press that nothing else on the canvas took.
    pub(crate) fn panel_tap_packet(
        &mut self,
        pos: egui::Pos2,
        at: egui::Pos2,
        start: bool,
        end: bool,
        allowed: bool,
    ) {
        if start {
            self.panel_pick.press =
                (allowed && self.tool == Tool::Pointer && !self.text_moving).then_some(pos);
        }
        if self
            .panel_pick
            .press
            .is_some_and(|from| (pos - from).length() > TAP)
        {
            self.panel_pick.press = None;
        }
        if end && self.panel_pick.press.take().is_some() && at.x >= 0.0 && at.y >= 0.0 {
            self.pick_panel([at.x as usize, at.y as usize]);
        }
    }
    pub(crate) fn cancel_panel_tap(&mut self) {
        self.panel_pick.press = None;
        self.panel_pick.drag = None;
    }
    /// The panel change Pointer drags make now, if any.
    pub(crate) fn panel_mode(&self) -> Option<Change> {
        self.panel_pick
            .mode
            .filter(|_| self.tool == Tool::Pointer && self.affine_preview.is_none())
    }
    /// Turn a panel change on, with the Pointer, or off again.
    pub(crate) fn toggle_panel_mode(&mut self, change: Change) {
        if self.panel_mode() == Some(change) {
            self.end_panel_mode();
            return;
        }
        if let Some(blocker) = panel_page::blocker(&self.doc) {
            self.status = blocker.into();
            return;
        }
        self.select_tool(Tool::Pointer);
        self.panel_pick.mode = Some(change);
        self.status = match change {
            Change::Cut => "Drag a line across a panel to cut it in two; Esc when done",
            Change::Merge => "Drag from one panel into the next to merge them; Esc when done",
            Change::Move => "Drag a border, or the gap between panels, to move it; Esc when done",
        }
        .into();
    }
    pub(crate) fn end_panel_mode(&mut self) {
        self.panel_pick.mode = None;
        self.panel_pick.drag = None;
    }
    /// Esc: let go of the drag, or else leave the mode. False if neither.
    pub(crate) fn escape_panel_mode(&mut self) -> bool {
        if self.panel_pick.drag.take().is_some() {
            self.status = "Panels unchanged".into();
            return true;
        }
        let on = self.panel_mode().is_some();
        if on {
            self.end_panel_mode();
            self.status = "Done changing panels".into();
        }
        on
    }
    /// Follow a drag that changes panels; true when it took the input.
    pub(crate) fn panel_edit_packet(
        &mut self,
        at: egui::Pos2,
        start: bool,
        end: bool,
        allowed: bool,
    ) -> bool {
        let Some(change) = self.panel_mode() else {
            self.panel_pick.drag = None;
            return false;
        };
        if start {
            self.panel_pick.drag = allowed.then_some([at, at]);
        }
        let Some(drag) = &mut self.panel_pick.drag else {
            return allowed;
        };
        drag[1] = at;
        if !end {
            return true;
        }
        let [from, to] = drag.map(|p| [f64::from(p.x), f64::from(p.y)]);
        self.panel_pick.drag = None;
        self.finish_layer_rename(true);
        self.close_input_gestures();
        self.dispatch_document_edit(
            crate::document_edits::Edit::EditPanels { change, from, to },
            match change {
                Change::Cut => "Cut the panel in two",
                Change::Merge => "Merged the panels",
                Change::Move => "Moved the border",
            },
            "Panels unchanged",
        );
        true
    }
    /// The line being dragged, and the panels it would leave.
    pub(crate) fn paint_panel_edit(&self, painter: &egui::Painter, view: crate::view::View) {
        let (Some(change), Some([from, to])) = (self.panel_mode(), self.panel_pick.drag) else {
            return;
        };
        let Some(page) = panel_page::current(&self.doc) else {
            return;
        };
        let [a, b] = [from, to].map(|p| [f64::from(p.x), f64::from(p.y)]);
        let result = match change {
            Change::Cut => page.cut(a, b).ok().map(|(_, halves)| halves.to_vec()),
            Change::Merge => match (page.panel_at(a), page.panel_at(b)) {
                (Some(a), Some(b)) if a != b => page.merged(a, b).ok().map(|whole| vec![whole]),
                _ => None,
            },
            Change::Move => page
                .moved(a, b)
                .ok()
                .map(|moved| moved.into_iter().map(|(_, panel)| panel).collect()),
        };
        let accent = painter.ctx().style().visuals.selection.bg_fill;
        for panel in result.iter().flatten() {
            let points: Vec<_> = panel
                .iter()
                .map(|&[x, y]| view.to_screen(egui::pos2(x as f32, y as f32)))
                .collect();
            painter.add(egui::Shape::convex_polygon(
                points,
                accent.gamma_multiply(0.25),
                egui::Stroke::new(2.0_f32, accent),
            ));
        }
        // Gray while letting go here would change nothing.
        let line = if result.is_some() {
            accent
        } else {
            egui::Color32::from_gray(150)
        };
        let ends = [from, to].map(|p| view.to_screen(p));
        for (width, color) in [(5.0_f32, egui::Color32::WHITE), (2.5_f32, line)] {
            painter.line_segment(ends, egui::Stroke::new(width, color));
        }
        for end in ends {
            painter.circle(
                end,
                4.0,
                line,
                egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
            );
        }
    }
    /// The Pointer panel's row for a page with comic panels.
    pub(crate) fn panel_edit_ui(&mut self, ui: &mut egui::Ui) {
        if panel_page::page_layer(&self.doc).is_none() {
            return;
        }
        let blocker = panel_page::blocker(&self.doc);
        let mode = self.panel_mode();
        ui.horizontal(|ui| {
            ui.label("Comic panels");
            for (change, name, what) in [
                (
                    Change::Cut,
                    "Cut",
                    "Drag a line across a panel to cut it in two",
                ),
                (
                    Change::Merge,
                    "Merge",
                    "Drag from one panel into the next to make them one",
                ),
                (
                    Change::Move,
                    "Move",
                    "Drag a border, or the gap between panels, to move it",
                ),
            ] {
                let button = egui::Button::new(name).selected(mode == Some(change));
                let response = ui
                    .add_enabled(blocker.is_none(), button)
                    .on_hover_text(what)
                    .on_disabled_hover_text(blocker.unwrap_or_default());
                if response.clicked() {
                    self.toggle_panel_mode(change);
                }
            }
        });
        match mode {
            Some(Change::Cut) => {
                ui.weak("Drag a line across a panel. Esc when done.");
            }
            Some(Change::Merge) => {
                ui.weak("Drag from one panel into the next. Esc when done.");
            }
            Some(Change::Move) => {
                ui.weak("Drag a border or a gap. Esc when done.");
            }
            None => {}
        }
        ui.add_enabled_ui(blocker.is_none(), |ui| self.panel_style_ui(ui));
    }
    /// The borders' width and color. Nothing changes until Apply, so trying
    /// colors leaves one undo step.
    fn panel_style_ui(&mut self, ui: &mut egui::Ui) {
        let Some(page) = panel_page::current(&self.doc) else {
            return;
        };
        let now = (page.border, page.color);
        let most = page.canvas[0].max(page.canvas[1]) as f64 / 10.0;
        // Start over when the page changed under the choice, as after an undo.
        let mut style = self
            .panel_pick
            .style
            .filter(|[_, from]| *from == now)
            .map_or(now, |[style, _]| style);
        let mut apply = false;
        ui.horizontal(|ui| {
            ui.label("Border");
            ui.add(
                egui::DragValue::new(&mut style.0)
                    .range(0.0..=most.max(now.0))
                    .max_decimals(0)
                    .suffix(" px"),
            );
            egui::color_picker::color_edit_button_srgb(ui, &mut style.1);
            apply = ui
                .add_enabled(style != now, egui::Button::new("Apply"))
                .clicked();
        });
        self.panel_pick.style = (style != now).then_some([style, now]);
        if apply {
            self.restyle_panels(style.0, style.1);
        }
    }
    pub(crate) fn restyle_panels(&mut self, border: f64, color: [u8; 3]) {
        self.finish_layer_rename(true);
        self.close_input_gestures();
        self.dispatch_document_edit(
            crate::document_edits::Edit::StylePanels { border, color },
            "Changed the panel borders",
            "Panel borders unchanged",
        );
    }
    /// Select a layer in the folder of the panel at a canvas point.
    fn pick_panel(&mut self, at: [usize; 2]) {
        let Some(folder) = dudel_core::panels::folder_at(&self.doc, at) else {
            return;
        };
        let id = self.doc.layers[folder].id;
        let name = self.doc.layers[folder].name.clone();
        let active = self.input_layer();
        if let Some(active) = active {
            if active != folder && self.doc.block(folder).contains(&active) {
                self.status = format!("Already in {name}");
                return;
            }
            // Remember where the panel being left was drawn on.
            let mut parent = self.doc.parent(active);
            while let Some(i) = parent {
                if dudel_core::panels::is_panel_folder(&self.doc.layers[i]) {
                    self.panel_pick
                        .last
                        .insert(self.doc.layers[i].id, self.doc.layers[active].id);
                }
                parent = self.doc.parent(i);
            }
        }
        let last = self.panel_pick.last.get(&id).copied();
        let target = dudel_core::panels::art_in(&self.doc, folder, last);
        let layer = self.doc.layers[target].id;
        let label = self.doc.layers[target].name.clone();
        self.select_layer_row(target, false, false);
        if self.input_target() != Some(layer) {
            return;
        }
        let was_closed = self.doc.layers[folder].collapsed;
        let close = self.panel_pick.opened.take().filter(|&before| before != id);
        if was_closed {
            self.panel_pick.opened = Some(id);
        }
        self.dispatch_document_edit(
            crate::document_edits::Edit::ShowInFolders { layer, close },
            "Layer selected",
            "Layer selected",
        );
        self.layer_navigation.reveal_requested = true;
        self.status = if target == folder {
            format!("{name}: its folder is empty, so add a layer to draw on")
        } else {
            format!("{name}: {label} selected")
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, Layer};

    /// Press the Pointer at a canvas point and let go at another.
    fn press(app: &mut Dudel, from: [f32; 2], to: [f32; 2]) {
        let at = |p: [f32; 2]| egui::pos2(p[0], p[1]);
        app.panel_tap_packet(at(from), at(from), true, false, true);
        app.panel_tap_packet(at(to), at(to), false, true, true);
        app.flush_render_queue();
    }

    #[test]
    fn a_tap_selects_the_panels_layer_and_comes_back_to_the_last_one() {
        let mut app = Dudel {
            doc: Document::new(300, 100),
            zoom: 1.0,
            ..Default::default()
        };
        let layout = dudel_core::panels::Layout {
            columns: vec![3],
            margin: 0.0,
            gutter: [30.0, 0.0],
            border: 2.0,
            folders: true,
            ..Default::default()
        };
        dudel_core::panels::add(&mut app.doc, &layout, LayerId::new(), None).unwrap();
        app.select_tool(Tool::Pointer);
        let active = |app: &Dudel| app.doc.layers[app.doc.active].name.clone();
        let open = |app: &Dudel| -> Vec<String> {
            let folders = app.doc.layers.iter().filter(|l| l.folder && !l.collapsed);
            folders.map(|l| l.name.clone()).collect()
        };
        assert_eq!(active(&app), "Panel 1 art");
        press(&mut app, [150.0, 50.0], [152.0, 51.0]);
        assert_eq!(active(&app), "Panel 2 art");
        assert_eq!(open(&app), ["Panel 2", "Panel 1"]);
        // A second layer in panel 2, not its topmost, is the one in use.
        let top = app.doc.active;
        let mut ink = Layer::raster("Ink".into(), 300, 100);
        ink.depth = 1;
        app.doc.layers.insert(top + 1, ink);
        press(&mut app, [290.0, 50.0], [290.0, 50.0]);
        assert_eq!(active(&app), "Panel 3 art");
        // Only the folder in use stays open, beside the one already open.
        assert_eq!(open(&app), ["Panel 3", "Panel 1"]);
        press(&mut app, [150.0, 50.0], [150.0, 50.0]);
        assert_eq!(active(&app), "Panel 2 art");
        // Within the panel, in a gap, or as a drag, a press changes nothing.
        press(&mut app, [140.0, 20.0], [140.0, 20.0]);
        assert_eq!(active(&app), "Panel 2 art");
        press(&mut app, [97.0, 50.0], [97.0, 50.0]);
        press(&mut app, [20.0, 50.0], [60.0, 50.0]);
        assert_eq!(active(&app), "Panel 2 art");
        // Picking is not an edit, and other tools never pick.
        assert!(!app.history.can_undo());
        app.select_tool(Tool::Brush);
        press(&mut app, [20.0, 50.0], [20.0, 50.0]);
        assert_eq!(active(&app), "Panel 2 art");
        // A hidden panel is passed over.
        app.select_tool(Tool::Pointer);
        let first = app.doc.layers.iter().position(|l| l.name == "Panel 1");
        app.doc.layers[first.unwrap()].visible = false;
        press(&mut app, [20.0, 50.0], [20.0, 50.0]);
        assert_eq!(active(&app), "Panel 2 art");
    }
}
