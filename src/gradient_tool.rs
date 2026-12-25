//! App side of `gradient_tool`: the parts that need the window, the app state or
//! app-only modules. The engine part is `dudel_core::gradient_tool`, re-exported
//! here so `crate::gradient_tool::…` paths keep working.
pub(crate) use dudel_core::gradient_tool::*;

impl crate::Dudel {
    /// The secondary color, or the secondary mask coverage while a mask is
    /// the painting target.
    pub(crate) fn secondary_paint_color(&self) -> [u8; 3] {
        if self.input_stroke_target().is_raster() {
            self.secondary
        } else {
            [self.mask_colors[1]; 3]
        }
    }

    /// Pointer input while the Fill tool is in Gradient mode: press to start
    /// the line, drag to aim it (Shift snaps to 15°), release to paint.
    pub(crate) fn gradient_packet(
        &mut self,
        point: [f64; 2],
        start: bool,
        end: bool,
        can_start: bool,
        shift: bool,
    ) {
        use crate::selection_ui::Drag;
        if start && can_start {
            if self.canvas_edit_ticket.is_some() {
                self.status = "Wait for the canvas bounds change to finish".into();
                return;
            }
            let paint_target = self.input_stroke_target();
            if let Some(blocker) = self.stroke_target_blocker(paint_target, false) {
                self.status = blocker.into();
                return;
            }
            let Some(target) = self.input_target() else {
                return;
            };
            let layer = self.input_layer().and_then(|i| self.doc.layers.get(i));
            if paint_target.is_raster()
                && layer
                    .is_some_and(|l| l.vector.is_some() || l.text.is_some() || l.model.is_some())
            {
                self.status =
                    "Gradients paint on raster layers — add a new layer, or rasterize this one"
                        .into();
                return;
            }
            self.selection_drag = Some(Drag::Gradient(Box::new(Settings {
                target,
                paint_target,
                start: point,
                end: point,
                style: self.gradient.style,
                reverse: self.gradient.reverse,
                ramp: self
                    .gradient
                    .ramp(self.paint_color(), self.secondary_paint_color()),
                opacity: self.brush.opacity,
            })));
        }
        let Some(Drag::Gradient(settings)) = &mut self.selection_drag else {
            return;
        };
        let mut point = point;
        if shift {
            let (dx, dy) = (point[0] - settings.start[0], point[1] - settings.start[1]);
            let step = 15f64.to_radians();
            let angle = (dy.atan2(dx) / step).round() * step;
            let length = dx.hypot(dy);
            point = [
                settings.start[0] + angle.cos() * length,
                settings.start[1] + angle.sin() * length,
            ];
        }
        settings.end = point;
        if !end {
            return;
        }
        let Some(Drag::Gradient(settings)) = self.selection_drag.take() else {
            return;
        };
        if length(settings.start, settings.end) < 1.0 {
            self.status = "Drag a line to draw a gradient".into();
            return;
        }
        let colored = settings.paint_target.is_raster() && self.gradient.colors != Colors::Custom;
        if self.dispatch_document_edit(
            crate::document_edits::Edit::Gradient(settings),
            "Gradient applied",
            "Gradient made no changes",
        ) && colored
        {
            self.note_recent_color();
        }
    }

    /// The line being dragged, with its ends marked.
    pub(crate) fn paint_gradient_line(
        &self,
        painter: &crate::egui::Painter,
        view: crate::view::View,
    ) {
        use crate::egui::{Color32, Stroke, pos2};
        let Some(crate::selection_ui::Drag::Gradient(settings)) = &self.selection_drag else {
            return;
        };
        let at = |p: [f64; 2]| view.to_screen(pos2(p[0] as f32, p[1] as f32));
        let (a, b) = (at(settings.start), at(settings.end));
        painter.line_segment([a, b], Stroke::new(3.0_f32, Color32::BLACK));
        painter.line_segment([a, b], Stroke::new(1.0_f32, Color32::WHITE));
        for (point, filled) in [(a, true), (b, false)] {
            painter.circle_filled(point, 5.0, Color32::BLACK);
            painter.circle(
                point,
                3.5,
                if filled {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                Stroke::new(1.5_f32, Color32::WHITE),
            );
        }
    }

    /// Bucket or Gradient, at the top of the Fill tool's options.
    pub(crate) fn fill_mode_ui(&mut self, ui: &mut crate::egui::Ui) {
        let key = self
            .shortcuts
            .label(crate::commands::Action::Tool(crate::tools::Tool::Fill));
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.gradient.active, "Bucket")
                .on_hover_text(format!(
                    "Fill an area of similar color · tap {key} to switch"
                ))
                .clicked()
            {
                self.gradient.active = false;
            }
            if ui
                .selectable_label(self.gradient.active, "Gradient")
                .on_hover_text(format!("Drag to paint a gradient · tap {key} to switch"))
                .clicked()
            {
                self.gradient.active = true;
            }
        });
    }

    /// Dudel's gradients and the artist's as swatches: a click makes it the
    /// Custom gradient, ready to edit; the artist's can be deleted from the
    /// right-click menu. `ramp` is the gradient shown now, for Save as preset.
    fn gradient_presets_ui(
        &mut self,
        ui: &mut crate::egui::Ui,
        ramp: &crate::psd_vector::Gradient,
    ) {
        use crate::egui;
        ui.label("Gradients");
        let mut chosen = None;
        let mut delete = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for preset in dudel_core::library::built_in_gradients() {
                let response = gradient_swatch(ui, &preset.ramp, &preset.name, false);
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new(("gradient swatch", preset.name.as_str())),
                        response.rect,
                    )
                });
                if response.clicked() {
                    chosen = Some(preset.ramp);
                }
            }
            for preset in &self.presets.gradients {
                let response = gradient_swatch(ui, &preset.ramp, &preset.name, true);
                if response.clicked() {
                    chosen = Some(preset.ramp.clone());
                }
                response.context_menu(|ui| {
                    if ui.button("Delete").clicked() {
                        delete = Some(preset.name.clone());
                        ui.close();
                    }
                });
            }
        });
        if let Some(ramp) = chosen {
            self.gradient.custom = ramp;
            self.gradient.colors = Colors::Custom;
        }
        if let Some(name) = delete {
            self.presets.gradients.retain(|p| p.name != name);
        }
        let presets = &mut self.presets;
        let ramp = ramp.clone();
        crate::presets::save_as(
            ui,
            &mut self.preset_name,
            crate::presets::Kind::Gradient,
            true,
            "Keep the gradient shown above: it joins these swatches and is saved in preset \
             files (File › Export › Presets and templates…)",
            |name| presets.keep_gradient(name, ramp),
        );
        if ui
            .button("Import gradients…")
            .on_hover_text(
                "Photoshop (.grd), GIMP (.ggr) or Krita (.svg) gradients join these swatches",
            )
            .clicked()
        {
            self.gradient_import_file();
        }
    }

    /// Choose a Photoshop, GIMP or Krita gradient file to import.
    pub(crate) fn gradient_import_file(&mut self) {
        let dialog = self.dialog_in(
            crate::locations::Kind::Brushes,
            rfd::AsyncFileDialog::new()
                .add_filter("Gradients", &["grd", "ggr", "svg"])
                .add_filter("Photoshop gradients", &["grd"])
                .add_filter("GIMP gradients", &["ggr"])
                .add_filter("Krita gradients", &["svg"]),
        );
        self.ask_open_file(dialog, Self::import_gradients);
    }

    /// Add a gradient file's gradients to the swatches, and show the first.
    pub(crate) fn import_gradients(&mut self, path: std::path::PathBuf) {
        const LIMIT: u64 = 32 << 20;
        let read = std::fs::metadata(&path)
            .map_err(|e| e.to_string())
            .and_then(|meta| {
                if meta.len() > LIMIT {
                    Err("The gradient file is too large (over 32 MB)".to_string())
                } else {
                    std::fs::read(&path).map_err(|e| e.to_string())
                }
            });
        let stem = path
            .file_stem()
            .map_or_else(|| "Imported".into(), |s| s.to_string_lossy().into_owned());
        let imported = match read.and_then(|bytes| dudel_core::gradient_import::read(&bytes, &stem))
        {
            Ok(imported) => imported,
            Err(error) => {
                self.status = format!("Gradient file: {error}");
                return;
            }
        };
        let mut added = 0;
        let mut full = None;
        for preset in &imported.gradients {
            match self
                .presets
                .keep_gradient(&preset.name, preset.ramp.clone())
            {
                Ok(()) => added += 1,
                Err(error) => {
                    full = Some(error);
                    break;
                }
            }
        }
        if let Some(first) = imported.gradients.first().filter(|_| added > 0) {
            self.gradient.custom = first.ramp.clone();
            self.gradient.colors = Colors::Custom;
        }
        let photoshop = crate::image_paste::extension(&path).as_deref() == Some("grd");
        let mut notes = Vec::new();
        if imported.skipped > 0 {
            let why = if photoshop {
                " (noise gradients aren't supported)"
            } else {
                ""
            };
            notes.push(format!("{} couldn't be read{why}", imported.skipped));
        }
        if imported.approximated > 0 {
            notes.push(format!(
                "{} used the editor's colors, now {}",
                imported.approximated,
                if photoshop {
                    "black and white"
                } else {
                    "those in the file"
                }
            ));
        }
        if let Some(error) = full {
            notes.push(format!("stopped early: {error}"));
        }
        let plural = if added == 1 { "" } else { "s" };
        self.status = if notes.is_empty() {
            format!("Imported {added} gradient{plural}")
        } else {
            format!("Imported {added} gradient{plural} · {}", notes.join(" · "))
        };
    }

    /// The Gradient mode's options, in the tool panel or the options bar's
    /// menu (which has its own opacity slider beside it).
    pub(crate) fn gradient_options_ui(&mut self, ui: &mut crate::egui::Ui, opacity: bool) {
        use crate::egui;
        let ramp = self
            .gradient
            .ramp(self.paint_color(), self.secondary_paint_color());
        let reverse = self.gradient.reverse;
        crate::effects_panel::gradient_bar(ui, |t| ramp.sample(if reverse { 1.0 - t } else { t }));
        ui.label("Shape");
        ui.horizontal_wrapped(|ui| {
            for style in Style::ALL {
                ui.selectable_value(&mut self.gradient.style, style, style.name());
            }
        });
        ui.label("Colors");
        egui::ComboBox::from_id_salt("gradient colors")
            .selected_text(self.gradient.colors.name())
            .width(ui.available_width().min(240.0))
            .show_ui(ui, |ui| {
                for colors in Colors::ALL {
                    ui.selectable_value(&mut self.gradient.colors, colors, colors.name());
                }
            });
        self.gradient_presets_ui(ui, &ramp);
        if self.gradient.colors == Colors::Custom {
            crate::effects_panel::gradient_stops_editor(ui, &mut self.gradient.custom);
        }
        ui.checkbox(&mut self.gradient.reverse, "Reverse");
        if opacity {
            ui.label("Opacity");
            let mut percent = (self.brush.opacity * 100.0).round();
            if ui
                .add(
                    egui::Slider::new(&mut percent, 0.0..=100.0)
                        .suffix("%")
                        .integer(),
                )
                .changed()
            {
                self.brush.opacity = percent / 100.0;
            }
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(if self.input_stroke_target().is_raster() {
                "Drag across the canvas: the gradient starts where you press and ends where \
                 you release. Shift snaps the angle. A selection limits it; Lock \
                 transparency recolors only existing paint."
            } else {
                "Drag across the canvas to fade the mask: the colors' brightness becomes \
                 mask coverage, so black conceals and white reveals. Shift snaps the angle."
            })
            .small()
            .weak(),
        );
    }
}

/// A gradient as a small clickable bar over a checkerboard.
fn gradient_swatch(
    ui: &mut crate::egui::Ui,
    ramp: &crate::psd_vector::Gradient,
    name: &str,
    own: bool,
) -> crate::egui::Response {
    use crate::egui;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(44.0, 18.0), egui::Sense::click());
    let painter = ui.painter_at(rect);
    for i in 0..(rect.width() / 6.0).ceil() as usize {
        for j in 0..3 {
            let shade = if (i + j) % 2 == 0 { 200 } else { 245 };
            let cell = egui::Rect::from_min_size(
                rect.min + egui::vec2(i as f32 * 6.0, j as f32 * 6.0),
                egui::vec2(6.0, 6.0),
            )
            .intersect(rect);
            painter.rect_filled(cell, 0.0, egui::Color32::from_gray(shade));
        }
    }
    let slices = 22;
    let width = rect.width() / slices as f32;
    for i in 0..slices {
        let [r, g, b, a] = ramp.sample((f64::from(i) + 0.5) / f64::from(slices));
        let slice = egui::Rect::from_min_size(
            rect.min + egui::vec2(i as f32 * width, 0.0),
            egui::vec2(width + 0.5, rect.height()),
        );
        painter.rect_filled(
            slice,
            0.0,
            egui::Color32::from_rgba_unmultiplied(r, g, b, a),
        );
    }
    let stroke = if response.hovered() {
        ui.visuals().widgets.hovered.fg_stroke
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    response.on_hover_text(if own {
        format!("{name} · yours · right-click to delete")
    } else {
        name.to_owned()
    })
}
