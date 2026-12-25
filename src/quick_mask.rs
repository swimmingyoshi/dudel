//! App side of `quick_mask`: the toggle, keeping brushes on the quick mask
//! while it is open, and keeping it out of files. The engine part is
//! `dudel_core::quick_mask`, re-exported here.
use crate::{Dudel, document::LayerId};
use dudel_core::quick_mask as core;
pub(crate) use dudel_core::quick_mask::*;

/// Tints to choose from with one click. Red hides on red art.
const TINTS: [(&str, [u8; 3]); 5] = [
    ("Red", core::TINT),
    ("Green", [30, 190, 70]),
    ("Blue", [40, 100, 255]),
    ("Magenta", [235, 40, 220]),
    ("Yellow", [250, 215, 0]),
];

/// What leaving quick mask puts back.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Return {
    layer: Option<LayerId>,
    mask_focus: Option<(LayerId, LayerId)>,
    mask_colors: [u8; 2],
}

impl Dudel {
    /// The open quick mask layer, if any.
    pub(crate) fn quick_mask_index(&self) -> Option<usize> {
        if self.quick_masks.is_empty() {
            return None;
        }
        self.doc
            .layers
            .iter()
            .position(|l| self.quick_masks.contains(&l.id))
    }
    pub(crate) fn quick_mask_on(&self) -> bool {
        self.quick_mask_index().is_some()
    }
    /// Whether strokes go to the quick mask now.
    pub(crate) fn painting_quick_mask(&self) -> bool {
        self.mask_focus
            .is_some_and(|(layer, _)| self.quick_masks.contains(&layer))
            && self.quick_mask_on()
    }
    pub(crate) fn toggle_quick_mask(&mut self) {
        if self.quick_mask_on() {
            self.leave_quick_mask();
        } else {
            self.enter_quick_mask();
        }
    }
    pub(crate) fn enter_quick_mask(&mut self) {
        if self.quick_mask_on() || self.render_queue.busy() {
            return;
        }
        if self.doc.animation.is_some() {
            self.status = core::ANIMATION_BLOCKER.into();
            return;
        }
        let layer = LayerId::new();
        let mask = LayerId::new();
        let back = Return {
            layer: self.doc.layers.get(self.doc.active).map(|l| l.id),
            mask_focus: self.mask_focus,
            mask_colors: self.mask_colors,
        };
        if self.dispatch_document_edit(
            crate::document_edits::Edit::QuickMask(core::Step::Enter {
                layer,
                mask,
                tint: self.quick_mask_tint,
            }),
            "Quick mask: paint to select, erase to deselect · Q to finish",
            "Quick mask unchanged",
        ) {
            self.quick_masks.push(layer);
            self.quick_mask_return = Some(back);
            self.mask_focus = Some((layer, mask));
            self.mask_colors = [core::SELECT, core::DESELECT];
            self.last_stroke_end = None;
        }
    }
    pub(crate) fn leave_quick_mask(&mut self) {
        let Some(index) = self.quick_mask_index() else {
            return;
        };
        let layer = self.doc.layers[index].id;
        if !self.dispatch_document_edit(
            crate::document_edits::Edit::QuickMask(core::Step::Leave { layer }),
            "Quick mask finished",
            "Quick mask unchanged",
        ) {
            return;
        }
        let back = self.quick_mask_return.take().unwrap_or_default();
        self.mask_focus = None;
        self.last_stroke_end = None;
        if back.mask_colors != [0, 0] {
            self.mask_colors = back.mask_colors;
        }
        if let Some(id) = back.layer
            && self.doc.layers.iter().any(|l| l.id == id)
        {
            self.dispatch_document_edit(
                crate::document_edits::Edit::SelectTarget(crate::document_edits::Target::Identity(
                    id,
                )),
                "Quick mask finished",
                "Quick mask finished",
            );
            self.mask_focus = back.mask_focus.filter(|(layer, _)| *layer == id);
        }
    }
    /// Once a frame: while quick mask is open (also after undo or redo
    /// brings it back), brushes paint its mask.
    pub(crate) fn quick_mask_frame(&mut self) {
        if self.render_queue.busy() || self.stroke_settings.is_some() {
            return;
        }
        let Some(index) = self.quick_mask_index() else {
            return;
        };
        self.tint_quick_mask(index);
        let layer = &self.doc.layers[index];
        let Some(mask) = layer.mask.as_ref().map(|m| m.id) else {
            return;
        };
        let focus = Some((layer.id, mask));
        if self.doc.active != index {
            self.dispatch_document_edit(
                crate::document_edits::Edit::SelectLayer(index),
                "Quick mask is open: Q to finish it",
                "Quick mask is open: Q to finish it",
            );
        }
        if self.mask_focus != focus {
            self.mask_focus = focus;
            self.last_stroke_end = None;
        }
    }
    /// Show the chosen tint, also on a quick mask that undo brought back in
    /// an older one. The tint is only how the selection looks: no undo step,
    /// and the project does not count as changed.
    fn tint_quick_mask(&mut self, index: usize) {
        let color = self.quick_mask_tint;
        if self.history.has_pending_stroke() || self.doc.layers[index].pixels.rgba(0)[..3] == color
        {
            return;
        }
        // The last action is finished first, so the tint does not join it.
        self.history.settle(&self.doc);
        if core::retint(&mut self.doc, index, color) {
            self.dirty = true;
            self.dirty_region = Default::default();
            self.revision = self.revision.wrapping_add(1);
        }
    }
    fn quick_mask_tints_ui(&mut self, ui: &mut crate::egui::Ui) {
        ui.label("Tint");
        ui.horizontal(|ui| {
            for (name, color) in TINTS {
                let chosen = self.quick_mask_tint == color;
                if crate::workspace::color_swatch(ui, color, chosen)
                    .on_hover_text(format!("{name} tint"))
                    .clicked()
                {
                    self.quick_mask_tint = color;
                }
            }
            ui.color_edit_button_srgb(&mut self.quick_mask_tint)
                .on_hover_text("Any color, to stand out from the artwork");
        });
    }
    /// The color panel while quick mask is open: how strongly to select.
    pub(crate) fn quick_mask_palette_ui(&mut self, ui: &mut crate::egui::Ui) {
        ui.label("Quick mask");
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.mask_colors[0] == core::SELECT, "Select")
                .clicked()
            {
                self.mask_colors[0] = core::SELECT;
            }
            if ui
                .selectable_label(self.mask_colors[0] == core::DESELECT, "Deselect")
                .clicked()
            {
                self.mask_colors[0] = core::DESELECT;
            }
        });
        ui.label("Amount");
        let mut percent = f32::from(core::DESELECT - self.mask_colors[0]) * 100.0 / 255.0;
        if ui
            .add(crate::egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"))
            .on_hover_text(
                "How strongly the brush selects: less than 100% makes a partial, soft selection",
            )
            .changed()
        {
            self.mask_colors[0] = core::DESELECT - (percent * 255.0 / 100.0).round() as u8;
        }
        self.quick_mask_tints_ui(ui);
        ui.label("The brush selects; the eraser deselects. The tinted part is not selected.");
        let finish = self.shortcuts.label(crate::commands::Action::QuickMask);
        if ui
            .button(if finish.is_empty() {
                "Finish quick mask".to_string()
            } else {
                format!("Finish quick mask ({finish})")
            })
            .clicked()
        {
            self.leave_quick_mask();
        }
    }
    /// Take the quick mask out of a copy meant for a file.
    pub(crate) fn strip_quick_mask(&self, document: &mut crate::document::Document) {
        core::strip(document, &self.quick_masks);
    }
}
