//! The Pointer picks a comic panel: a tap inside one selects a layer in its
//! folder, so moving between panels needs no trip to the layer list.
use crate::document::LayerId;
use crate::{Dudel, egui, tools::Tool};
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
