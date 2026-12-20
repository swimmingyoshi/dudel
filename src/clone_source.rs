//! The Clone brush's source: Alt+click sets where it copies from, and each
//! stroke copies from that far away (`Brush::clone_offset`). With Aligned on
//! the distance stays the same for every stroke after the first, so
//! strokes join up into one copy, as in other painting apps.
use crate::{Dudel, egui, tools::Tool};

#[derive(Clone, Copy, Debug)]
pub(crate) struct CloneSource {
    /// Where the next stroke starts copying from, in canvas pixels.
    source: Option<[f32; 2]>,
    /// From the stroke to its source, once a stroke has started.
    offset: Option<[f32; 2]>,
    pub(crate) aligned: bool,
    /// Copy from every visible layer rather than the one painted, so a
    /// copy or repair can go on an empty layer of its own.
    pub(crate) all_layers: bool,
    /// Where the pen is while a stroke clones, to draw the source beside it.
    painting_at: Option<[f32; 2]>,
}

impl Default for CloneSource {
    fn default() -> Self {
        Self {
            source: None,
            offset: None,
            aligned: true,
            all_layers: false,
            painting_at: None,
        }
    }
}

pub(crate) const NO_SOURCE: &str = "Alt+click where the Clone brush should copy from first";

impl Dudel {
    /// Whether the brush in hand is the Clone brush.
    pub(crate) fn cloning(&self) -> bool {
        self.tool == Tool::Brush && self.brush.blend.copies()
    }
    pub(crate) fn set_clone_source(&mut self, at: [f32; 2]) {
        self.clone_source.source = Some(at);
        self.clone_source.offset = None;
        self.status = "Clone source set: paint where the copy should go".into();
    }
    /// Why the Clone brush cannot paint here, if it cannot.
    pub(crate) fn clone_blocker(&self) -> Option<&'static str> {
        let layer = self.input_layer().map(|i| &self.doc.layers[i])?;
        if layer.vector.is_some() {
            Some("The Clone brush copies pixels: pick a raster layer")
        } else if layer.material.is_some() && self.input_stroke_target().is_raster() {
            Some("The Clone brush works on plain layers for now")
        } else if self.clone_source.source.is_none() {
            Some(NO_SOURCE)
        } else {
            None
        }
    }
    /// The distance from a stroke starting at `start` to what it copies,
    /// remembered for the next stroke when Aligned is on.
    pub(crate) fn begin_clone_stroke(&mut self, start: [f32; 2]) -> [f32; 2] {
        let source = self.clone_source.source.unwrap_or(start);
        let offset = match self.clone_source.offset {
            Some(offset) if self.clone_source.aligned => offset,
            _ => [source[0] - start[0], source[1] - start[1]],
        };
        self.clone_source.offset = Some(offset);
        self.clone_source.painting_at = Some(start);
        offset
    }
    /// What a Clone or Heal stroke copies from when it samples every
    /// visible layer: the picture as it stands when the stroke starts.
    pub(crate) fn clone_sample(&self) -> Option<dudel_core::brush::CloneSample> {
        self.clone_source
            .all_layers
            .then(|| self.doc.clone_sample())
    }
    /// Follow the pen while it clones; None once the stroke ends.
    pub(crate) fn clone_pen_at(&mut self, at: Option<[f32; 2]>) {
        self.clone_source.painting_at = at;
    }
    /// A cross where the Clone brush copies from: at the source before a
    /// stroke, beside the pen during one, the distance away after it.
    pub(crate) fn paint_clone_source(
        &self,
        painter: &egui::Painter,
        view: &crate::view::View,
        pointer: Option<egui::Pos2>,
    ) {
        if !self.cloning() {
            return;
        }
        let at = match (
            self.clone_source.painting_at,
            self.clone_source.offset,
            self.clone_source.source,
        ) {
            (Some(pen), Some(offset), _) => [pen[0] + offset[0], pen[1] + offset[1]],
            (None, Some(offset), _) if self.clone_source.aligned => {
                let Some(pointer) = pointer else {
                    return;
                };
                let pen = view.to_doc(pointer);
                [pen.x + offset[0], pen.y + offset[1]]
            }
            (_, _, Some(source)) => source,
            _ => return,
        };
        let center = view.to_screen(egui::pos2(at[0], at[1]));
        for (a, b) in [
            (egui::vec2(-9.0, 0.0), egui::vec2(9.0, 0.0)),
            (egui::vec2(0.0, -9.0), egui::vec2(0.0, 9.0)),
        ] {
            painter.line_segment(
                [center + a, center + b],
                egui::Stroke::new(3.0_f32, egui::Color32::from_black_alpha(140)),
            );
            painter.line_segment(
                [center + a, center + b],
                egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
            );
        }
        painter.circle_stroke(
            center,
            5.0,
            egui::Stroke::new(1.5_f32, egui::Color32::WHITE),
        );
    }
    /// The Clone brush's options, beside its mode.
    pub(crate) fn clone_options_ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.clone_source.aligned, "Aligned")
            .on_hover_text(
                "On: every stroke copies from the same distance, so strokes join into one copy. \
                 Off: each stroke starts again from the source.",
            );
        ui.checkbox(&mut self.clone_source.all_layers, "All layers")
            .on_hover_text(
                "On: copy from everything you see, so the copy or repair can go on an \
                 empty layer of its own. Off: copy from the layer you paint on.",
            );
        ui.label(
            egui::RichText::new(if self.clone_source.source.is_some() {
                "Alt+click to move the source"
            } else {
                NO_SOURCE
            })
            .small()
            .weak(),
        );
    }
}
