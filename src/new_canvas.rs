//! New-document form; submission always goes through the shared replacement guard.
use crate::{Dudel, document_actions::Action, egui};
use serde::{Deserialize, Serialize};

/// Most saved presets and remembered recent sizes.
const MAX_PRESETS: usize = 12;
const MAX_RECENT: usize = 5;

const BUILT_IN: [(&str, usize, usize, Option<f64>); 7] = [
    ("Sketch", 1024, 1024, None),
    ("Square", 2048, 2048, None),
    ("Portrait", 1600, 2000, None),
    ("Landscape", 2000, 1600, None),
    ("Full HD", 1920, 1080, None),
    ("A4 · 300 dpi", 2480, 3508, Some(300.0)),
    ("4K", 3840, 2160, None),
];

/// Small canvases for pixel art. Creating one turns on the pixel grid and
/// picks a pixel brush.
const PIXEL_ART: [(usize, usize); 6] = [
    (16, 16),
    (32, 32),
    (64, 64),
    (128, 128),
    (256, 256),
    (320, 180),
];

/// A canvas size the artist saved or created recently.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Size {
    #[serde(default)]
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub dpi: f64,
}
impl Size {
    fn valid(&self) -> bool {
        (1..=crate::document::MAX_SIDE).contains(&self.width)
            && (1..=crate::document::MAX_SIDE).contains(&self.height)
            && self.width * self.height <= crate::document::MAX_PIXELS
            && crate::document::validate_dpi(self.dpi).is_ok()
            && self.name.len() <= 40
            && !self.name.chars().any(char::is_control)
    }
    fn label(&self) -> String {
        format!("{} × {}", self.width, self.height)
    }
}

/// New canvas choices that carry between sessions.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Prefs {
    #[serde(default)]
    pub presets: Vec<Size>,
    #[serde(default)]
    pub recent: Vec<Size>,
    /// The paper the last canvas was made on; new canvases start on it.
    #[serde(default)]
    pub paper: Option<crate::paper::Paper>,
}
impl Prefs {
    /// Drops entries an edited or older settings file could make invalid.
    pub(crate) fn sanitized(mut self) -> Self {
        self.presets
            .retain(|p| p.valid() && !p.name.trim().is_empty());
        self.presets.truncate(MAX_PRESETS);
        self.recent.retain(Size::valid);
        self.recent.truncate(MAX_RECENT);
        if self.paper.is_some_and(|paper| paper.validate().is_err()) {
            self.paper = None;
        }
        self
    }
    fn remember(&mut self, width: usize, height: usize, dpi: f64) {
        self.recent
            .retain(|r| (r.width, r.height, r.dpi) != (width, height, dpi));
        self.recent.insert(
            0,
            Size {
                name: String::new(),
                width,
                height,
                dpi,
            },
        );
        self.recent.truncate(MAX_RECENT);
    }
}

pub(crate) struct Form {
    pub width: String,
    pub height: String,
    pub dpi: String,
    pub feedback: Option<String>,
    focus_width: bool,
    pub prefs: Prefs,
    /// The name being typed for a new preset, while saving one.
    saving: Option<String>,
    /// The size came from the Pixel art row and was not changed since.
    pub(crate) pixel_art: bool,
    /// Set up the canvas being created for pixel art (`apply_action`).
    pub(crate) pixel_art_pending: bool,
    /// The template chosen to start from, if any: its layers and drying
    /// come with the canvas (its size and paper are set in the form).
    pub(crate) template: Option<dudel_core::library::CanvasTemplate>,
    /// Paper, drying and layers for the canvas being created
    /// (`apply_action`).
    pub(crate) setup_pending: Option<dudel_core::library::Setup>,
    paper_preview: crate::paper::Preview,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            width: "2048".into(),
            height: "2048".into(),
            dpi: "300".into(),
            feedback: None,
            focus_width: true,
            prefs: Prefs::default(),
            saving: None,
            pixel_art: false,
            pixel_art_pending: false,
            template: None,
            setup_pending: None,
            paper_preview: None,
        }
    }
}
impl Form {
    pub(crate) fn resolution(&self) -> Result<f64, String> {
        let dpi = self
            .dpi
            .trim()
            .parse::<f64>()
            .map_err(|_| "Enter a resolution from 1 to 12,000 DPI".to_owned())?;
        crate::document::validate_dpi(dpi)?;
        Ok(dpi)
    }
    pub(crate) fn dimensions(&self) -> Result<[usize; 2], &'static str> {
        let parse = |value: &str| {
            let value = value.trim();
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Enter a whole number from 1 to 16384 for each dimension.");
            }
            value
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=crate::document::MAX_SIDE).contains(n))
                .ok_or("Each dimension must be from 1 to 16384 pixels.")
        };
        let (width, height) = (parse(&self.width)?, parse(&self.height)?);
        if width * height > crate::document::MAX_PIXELS {
            return Err("Use no more than 100 megapixels in total (for example 10000 × 10000).");
        }
        Ok([width, height])
    }
    fn is(&self, size: &Size) -> bool {
        self.dimensions() == Ok([size.width, size.height]) && self.resolution() == Ok(size.dpi)
    }
    fn set(&mut self, width: usize, height: usize, dpi: Option<f64>) {
        self.pixel_art = false;
        self.width = width.to_string();
        self.height = height.to_string();
        if let Some(dpi) = dpi {
            self.dpi = dpi.to_string();
        }
        self.feedback = None;
    }
    /// Save the current fields under `name`, replacing a preset of that name.
    fn save_preset(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Name the preset".into());
        }
        let [width, height] = self.dimensions()?;
        let size = Size {
            name: name.to_owned(),
            width,
            height,
            dpi: self.resolution()?,
        };
        if !size.valid() {
            return Err("Use a shorter name".into());
        }
        let presets = &mut self.prefs.presets;
        if let Some(existing) = presets.iter_mut().find(|p| p.name == size.name) {
            *existing = size;
        } else if presets.len() >= MAX_PRESETS {
            return Err(format!("At most {MAX_PRESETS} presets; remove one first"));
        } else {
            presets.push(size);
        }
        Ok(())
    }
}

/// Starts naming a preset; true when clicked.
fn save_preset_button(ui: &mut egui::Ui, form: &mut Form) -> bool {
    if form.saving.is_some() {
        return false;
    }
    let clicked = ui
        .add_enabled(
            form.dimensions().is_ok() && form.resolution().is_ok(),
            egui::Button::new("Save as preset…"),
        )
        .on_hover_text("Keep this size and DPI for next time")
        .clicked();
    if clicked {
        form.saving = Some(String::new());
    }
    clicked
}

/// A small heading over each group of choices.
fn group(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    crate::dialogs::section_label(ui, title);
}

/// A size choice drawn as a chip: a small outline of the canvas's shape,
/// then its name, so portrait, landscape and square read at a glance.
fn preset_chip(ui: &mut egui::Ui, selected: bool, label: &str, size: [usize; 2]) -> egui::Response {
    const GLYPH: f32 = 14.0;
    let padding = ui.spacing().button_padding;
    let text = egui::WidgetText::from(label).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let wanted = egui::vec2(
        padding.x * 2.0 + GLYPH + 6.0 + text.size().x,
        (text.size().y + padding.y * 2.0).max(ui.spacing().interact_size.y),
    );
    let (rect, response) = ui.allocate_exact_size(wanted, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        let radius = ui.visuals().widgets.inactive.corner_radius;
        if selected || response.hovered() || response.has_focus() {
            ui.painter().rect(
                rect,
                radius,
                visuals.weak_bg_fill,
                visuals.bg_stroke,
                egui::StrokeKind::Inside,
            );
        }
        // The canvas's shape, fitted in the glyph's square.
        let [w, h] = size.map(|side| side.max(1) as f32);
        let fit = GLYPH / w.max(h);
        let center = egui::pos2(rect.left() + padding.x + GLYPH / 2.0, rect.center().y);
        // Solid, a sheet of paper, so a square does not read as a checkbox.
        let shape = egui::Rect::from_center_size(
            center,
            egui::vec2(w * fit, h * fit).max(egui::vec2(3.0, 3.0)),
        );
        ui.painter()
            .rect_filled(shape, 1.0, visuals.fg_stroke.color.gamma_multiply(0.7));
        let text_pos = egui::pos2(
            rect.left() + padding.x + GLYPH + 6.0,
            rect.center().y - text.size().y / 2.0,
        );
        ui.painter().galley(text_pos, text, visuals.text_color());
    }
    response
}

/// A field's label in a column `width` wide, at the left like the others.
fn field_label(ui: &mut egui::Ui, width: f32, label: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 32.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, 32.0));
            ui.label(label);
        },
    );
}

/// Width of the New canvas details column.
const DETAILS: f32 = 300.0;
/// The dialog is laid out in two columns from this width.
const WIDE_FORM: f32 = 640.0;

/// The canvas as it will be: its shape at scale on a backdrop, its size in
/// pixels along its edges, and what it is called if it is a preset.
fn canvas_preview(ui: &mut egui::Ui, width: usize, height: usize, name: Option<&str>) {
    let area_width = ui.available_width();
    let (area, _) = ui.allocate_exact_size(egui::vec2(area_width, 190.0), egui::Sense::hover());
    let visuals = ui.visuals();
    let painter = ui.painter();
    painter.rect_filled(area, 10.0, visuals.extreme_bg_color);
    // Room for the size labels below and beside the sheet.
    let room = egui::vec2(area.width() - 90.0, area.height() - 56.0);
    let scale = (room.x / width as f32).min(room.y / height as f32);
    let size = (egui::vec2(width as f32, height as f32) * scale).max(egui::vec2(4.0, 4.0));
    let sheet = egui::Rect::from_center_size(area.center() - egui::vec2(16.0, 6.0), size);
    painter.rect_filled(
        sheet.translate(egui::vec2(3.0, 4.0)),
        3.0,
        egui::Color32::from_black_alpha(60),
    );
    painter.rect_filled(sheet, 2.0, egui::Color32::WHITE);
    let weak = visuals.weak_text_color();
    let font = egui::FontId::proportional(12.0);
    // A dimension line under the sheet and one beside it.
    let line = egui::Stroke::new(1.0_f32, weak);
    let below = sheet.bottom() + 10.0;
    painter.line_segment(
        [
            egui::pos2(sheet.left(), below),
            egui::pos2(sheet.right(), below),
        ],
        line,
    );
    for x in [sheet.left(), sheet.right()] {
        painter.line_segment(
            [egui::pos2(x, below - 3.0), egui::pos2(x, below + 3.0)],
            line,
        );
    }
    painter.text(
        egui::pos2(sheet.center().x, below + 4.0),
        egui::Align2::CENTER_TOP,
        format!("{width} px"),
        font.clone(),
        visuals.text_color(),
    );
    let beside = sheet.right() + 10.0;
    painter.line_segment(
        [
            egui::pos2(beside, sheet.top()),
            egui::pos2(beside, sheet.bottom()),
        ],
        line,
    );
    for y in [sheet.top(), sheet.bottom()] {
        painter.line_segment(
            [egui::pos2(beside - 3.0, y), egui::pos2(beside + 3.0, y)],
            line,
        );
    }
    painter.text(
        egui::pos2(beside + 6.0, sheet.center().y),
        egui::Align2::LEFT_CENTER,
        format!("{height} px"),
        font,
        visuals.text_color(),
    );
    if let Some(name) = name {
        painter.text(
            area.left_top() + egui::vec2(12.0, 10.0),
            egui::Align2::LEFT_TOP,
            name,
            egui::FontId::proportional(13.0),
            weak,
        );
    }
}

/// New canvas: the paper to paint on, Dudel's and the artist's, with
/// strokes on it to show how it takes paint. Whether a paper was chosen,
/// and a paper preset to delete.
fn paper_ui(
    ui: &mut egui::Ui,
    form: &mut Form,
    mine: &[dudel_core::library::PaperPreset],
) -> (bool, Option<String>) {
    let mut changed = false;
    group(ui, "Paper");
    let delete = ui
        .horizontal_wrapped(|ui| {
            let choice = crate::presets::paper_choices(ui, form.prefs.paper, mine);
            if let Some(paper) = choice.chosen {
                form.prefs.paper = paper;
                changed = true;
            }
            choice.delete
        })
        .inner;
    ui.add_space(2.0);
    let width = ui.available_width().min(240.0);
    if let Some(preview) =
        crate::paper::paper_preview(ui, &mut form.paper_preview, form.prefs.paper, width)
    {
        preview.on_hover_text(
            "A soft and a firm stroke on this paper. Change it any time with the Paper button \
             beside a layer's Material, or Canvas › Paper…",
        );
    }
    (changed, delete)
}

/// New canvas: Blank, then Dudel's templates and the artist's. Choosing one
/// sets the size, resolution and paper and keeps its layers and drying for
/// the canvas. Whether one was chosen, and a template to delete.
fn templates_ui(
    ui: &mut egui::Ui,
    form: &mut Form,
    mine: &dudel_core::library::Library,
) -> (bool, Option<String>) {
    let (mut changed, mut delete) = (false, None);
    group(ui, "Templates");
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(form.template.is_none(), "Blank")
            .on_hover_text("One empty layer, nothing else set up")
            .clicked()
        {
            form.template = None;
            changed = true;
        }
        for (template, own) in crate::presets::templates(mine) {
            let selected = form
                .template
                .as_ref()
                .is_some_and(|chosen| *chosen == template);
            // Not in a `push_id` scope: chips in their own scope do not
            // wrap onto the next row.
            let response = preset_chip(
                ui,
                selected,
                &template.name,
                [template.width, template.height],
            );
            let hover = crate::presets::describe(&template);
            let response = response.on_hover_text(if own {
                format!("{hover}\nYours · right-click to delete")
            } else {
                hover
            });
            if own {
                response.context_menu(|ui| {
                    if ui.button("Delete template").clicked() {
                        delete = Some(template.name.clone());
                        ui.close();
                    }
                });
            }
            if response.clicked() {
                changed = true;
                form.set(template.width, template.height, Some(template.dpi));
                form.prefs.paper = template.setup.paper;
                form.template = Some(template);
            }
        }
    });
    if let Some(template) = &form.template {
        let setup = template.setup.describe();
        if !setup.is_empty() {
            ui.label(egui::RichText::new(setup).small().weak());
        }
    }
    (changed, delete)
}

impl Dudel {
    /// New canvas: the sizes to start from. True when one was chosen, so
    /// Enter that chose it does not also create the canvas.
    fn new_canvas_sizes_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed_option = false;
        let form = &mut self.new_canvas_form;
        let (chosen, delete_template) = templates_ui(ui, form, &self.presets);
        changed_option |= chosen;
        group(ui, "Presets");
        ui.horizontal_wrapped(|ui| {
            for (label, width, height, dpi) in BUILT_IN {
                let selected = form.dimensions() == Ok([width, height])
                    && dpi.is_none_or(|dpi| form.resolution() == Ok(dpi));
                if preset_chip(ui, selected, label, [width, height])
                    .on_hover_text(format!("{width} × {height} px"))
                    .clicked()
                {
                    changed_option = true;
                    form.set(width, height, dpi);
                }
            }
        });
        group(ui, "Pixel art");
        ui.horizontal_wrapped(|ui| {
            for (width, height) in PIXEL_ART {
                let selected = form.pixel_art && form.dimensions() == Ok([width, height]);
                if ui
                    .add(|ui: &mut egui::Ui| {
                        preset_chip(
                            ui,
                            selected,
                            &format!("{width} × {height}"),
                            [width, height],
                        )
                    })
                    .on_hover_text("Turns on the pixel grid and picks the Pixel pencil")
                    .clicked()
                {
                    changed_option = true;
                    form.set(width, height, None);
                    form.pixel_art = true;
                    form.template = None;
                }
            }
        });
        let mut remove = None;
        group(ui, "Your presets");
        ui.horizontal_wrapped(|ui| {
            for (index, preset) in form.prefs.presets.clone().into_iter().enumerate() {
                // No `push_id` scope around a chip: it would not wrap.
                let response = preset_chip(
                    ui,
                    form.is(&preset),
                    &preset.name,
                    [preset.width, preset.height],
                )
                .on_hover_text(format!(
                    "{} px · {} DPI · right-click to remove",
                    preset.label(),
                    preset.dpi
                ));
                if response.clicked() {
                    changed_option = true;
                    form.set(preset.width, preset.height, Some(preset.dpi));
                }
                response.context_menu(|ui| {
                    if ui.button("Remove preset").clicked() {
                        remove = Some(index);
                        ui.close();
                    }
                });
            }
            changed_option |= save_preset_button(ui, form);
        });
        if let Some(index) = remove {
            form.prefs.presets.remove(index);
        }
        if let Some(mut name) = form.saving.take() {
            let mut keep = true;
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .id(egui::Id::new("new canvas preset name"))
                        .hint_text("Preset name")
                        .char_limit(40)
                        .desired_width(160.0),
                );
                if !edit.has_focus() && name.is_empty() {
                    edit.request_focus();
                }
                let submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Save").clicked() || submit {
                    changed_option = true;
                    match form.save_preset(&name) {
                        Ok(()) => keep = false,
                        Err(error) => form.feedback = Some(error),
                    }
                }
                if ui.button("Cancel").clicked() {
                    changed_option = true;
                    keep = false;
                }
            });
            if keep {
                form.saving = Some(name);
            }
        }
        if !form.prefs.recent.is_empty() {
            group(ui, "Recent");
            ui.horizontal_wrapped(|ui| {
                for recent in form.prefs.recent.clone() {
                    if preset_chip(
                        ui,
                        form.is(&recent),
                        &recent.label(),
                        [recent.width, recent.height],
                    )
                    .on_hover_text(format!("{} DPI", recent.dpi))
                    .clicked()
                    {
                        changed_option = true;
                        form.set(recent.width, recent.height, Some(recent.dpi));
                    }
                }
            });
        }
        let (chosen, delete_paper) = paper_ui(ui, form, &self.presets.papers);
        changed_option |= chosen;
        if let Some(name) = delete_template {
            self.delete_template(&name);
        }
        if let Some(name) = delete_paper {
            self.delete_paper_preset(&name);
        }
        changed_option
    }

    /// New canvas: the canvas as it will be, its size, orientation and
    /// resolution, and whether it records a timelapse.
    fn new_canvas_details_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed_option = false;
        let form = &mut self.new_canvas_form;
        let dimensions = form.dimensions();
        let name = dimensions.ok().and_then(|[w, h]| {
            form.template
                .as_ref()
                .filter(|t| [t.width, t.height] == [w, h])
                .map(|t| t.name.clone())
                .or_else(|| {
                    BUILT_IN
                        .iter()
                        .find(|(_, bw, bh, dpi)| {
                            [*bw, *bh] == [w, h] && dpi.is_none_or(|d| form.resolution() == Ok(d))
                        })
                        .map(|(label, ..)| (*label).to_owned())
                })
                .or_else(|| {
                    form.prefs
                        .presets
                        .iter()
                        .find(|p| form.is(p))
                        .map(|p| p.name.clone())
                })
                .or_else(|| form.pixel_art.then(|| "Pixel art".to_owned()))
        });
        match dimensions {
            Ok([width, height]) => canvas_preview(ui, width, height, name.as_deref()),
            Err(_) => {
                let (area, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 190.0),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(area, 10.0, ui.visuals().extreme_bg_color);
            }
        }
        ui.add_space(6.0);
        // A column as wide as the widest label, so larger text keeps the
        // fields lined up.
        let column = ["Width", "Height", "DPI"]
            .into_iter()
            .map(|label| {
                egui::WidgetText::from(label)
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Body,
                    )
                    .size()
                    .x
                    + 12.0
            })
            .fold(60.0_f32, f32::max);
        for (label, id, height) in [
            ("Width", "new canvas width", false),
            ("Height", "new canvas height", true),
        ] {
            ui.horizontal(|ui| {
                field_label(ui, column, label);
                let value = if height {
                    &mut form.height
                } else {
                    &mut form.width
                };
                let edit = ui.add(
                    egui::TextEdit::singleline(value)
                        .id(egui::Id::new(id))
                        .char_limit(16)
                        .desired_width(110.0),
                );
                if edit.changed() {
                    form.pixel_art = false;
                }
                if !height && form.focus_width {
                    edit.request_focus();
                    form.focus_width = false;
                }
                ui.weak("px");
            });
        }
        ui.horizontal(|ui| {
            field_label(ui, column, "DPI");
            ui.add(
                egui::TextEdit::singleline(&mut form.dpi)
                    .char_limit(16)
                    .desired_width(110.0),
            );
        });
        // Portrait or landscape: turns the canvas without retyping it.
        ui.horizontal(|ui| {
            field_label(ui, column, "");
            if let Ok([width, height]) = form.dimensions() {
                for (portrait, label) in [(true, "Portrait"), (false, "Landscape")] {
                    let selected = width != height && (height > width) == portrait;
                    let shape = if portrait { [3, 4] } else { [4, 3] };
                    if preset_chip(ui, selected, label, shape)
                        .on_hover_text("Switch between landscape and portrait")
                        .clicked()
                        && width != height
                        && !selected
                    {
                        changed_option = true;
                        std::mem::swap(&mut form.width, &mut form.height);
                    }
                }
            }
        });
        if let Err(error) = form.resolution() {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(4.0);
        if let (Ok([width, height]), Ok(dpi)) = (form.dimensions(), form.resolution()) {
            let (w, h) = (width as f64 / dpi, height as f64 / dpi);
            ui.weak(format!(
                "Prints at {:.1} × {:.1} cm ({w:.2} × {h:.2} in)",
                w * 2.54,
                h * 2.54
            ));
            ui.weak(format!(
                "{:.1} MP · {:.0} MiB per fully painted layer",
                width as f64 * height as f64 / 1_000_000.0,
                (width * height * 4) as f64 / (1024.0 * 1024.0)
            ))
            .on_hover_text(
                "Up to 16,384 px per side and 100 megapixels in total. Empty areas use sparse \
                 storage; undo, masks, display textures and timelapse use more memory.",
            );
        }
        ui.add_space(6.0);
        changed_option |= ui
            .checkbox(&mut self.timelapse.prefs.record_new, "Record a timelapse")
            .on_hover_text(
                "Saves a frame as the artwork changes, for speed-paint playback and GIF export in \
                 View > Timelapse. Frames go to the Timelapses folder (View > Settings > Storage & folders).",
            )
            .clicked();
        if let Some(error) = &self.new_canvas_form.feedback {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        changed_option
    }

    pub(crate) fn open_new_canvas(&mut self) {
        if self.unsaved_action.is_some() || self.pending_action.is_some() {
            return;
        }
        self.new_canvas = true;
        self.new_canvas_form.feedback = None;
        self.new_canvas_form.focus_width = true;
        self.new_canvas_form.saving = None;
    }
    pub(crate) fn new_canvas_ui(&mut self, ctx: &egui::Context) {
        if !self.new_canvas || self.unsaved_action.is_some() || self.pending_action.is_some() {
            return;
        }
        let enter=ctx.input(|i|i.events.iter().any(|e|matches!(e,egui::Event::Key{key:egui::Key::Enter,pressed:true,repeat:false,modifiers,..} if modifiers.is_none())));
        let (mut create, mut cancel) = (false, false);
        let mut changed_option = false;
        let id = egui::Id::new("new canvas form");
        let room = crate::dialogs::dialog_body_room(ctx, id, 120.0);
        // Touch-sized buttons take more room, so the dialog may be wider and
        // keep its presets on fewer rows.
        let touch = crate::ui::style::Active::get(ctx).density == crate::ui::style::Density::Touch;
        let widest = if touch { 860.0 } else { 760.0 };
        let mut body = 0.0;
        let response = crate::dialogs::modal(ctx, id).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(240.0, widest));
            cancel |= crate::dialogs::dialog_title(ui, "New canvas");
            // Two columns when there is room: the sizes to start from on the
            // left, the canvas as it will be and its fields on the right.
            // Narrower, the sizes come first and the rest below.
            let wide = ui.available_width() >= WIDE_FORM;
            // When the window is too short for every field, the scroll bar shows.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            body = egui::ScrollArea::vertical()
                .id_salt("new canvas fields")
                .max_height(room)
                .show(ui, |ui| {
                    if wide {
                        ui.horizontal_top(|ui| {
                            let left = ui.available_width() - DETAILS - 33.0;
                            ui.vertical(|ui| {
                                ui.set_width(left);
                                changed_option |= self.new_canvas_sizes_ui(ui);
                            });
                            ui.add_space(32.0);
                            ui.vertical(|ui| {
                                ui.set_width(DETAILS);
                                changed_option |= self.new_canvas_details_ui(ui);
                            });
                        });
                    } else {
                        changed_option |= self.new_canvas_sizes_ui(ui);
                        ui.add_space(8.0);
                        changed_option |= self.new_canvas_details_ui(ui);
                    }
                })
                .inner_rect
                .height();
            let dimensions = self.new_canvas_form.dimensions();
            if let Err(error) = dimensions {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            crate::dialogs::dialog_buttons(ui, |ui| {
                create = ui
                    .add_enabled(
                        dimensions.is_ok()
                            && self.new_canvas_form.resolution().is_ok()
                            && !self.tab_open_pending(),
                        crate::workspace::primary_button(ui, "Create canvas"),
                    )
                    .on_hover_text("Enter")
                    .clicked();
                let button = ui.button("Cancel").on_hover_text("Esc");
                cancel |= button.clicked() || (enter && button.has_focus());
            });
        });
        crate::dialogs::measure_dialog(ctx, id, response.response.rect.height(), body);
        if cancel || response.should_close() {
            self.cancel_pending_tab_change();
            self.new_canvas = false;
            return;
        }
        // Enter in the preset name field saves the preset, not the canvas.
        let naming = self.new_canvas_form.saving.is_some();
        if (create || (enter && !changed_option && !naming))
            && !self.tab_open_pending()
            && let Ok([width, height]) = self.new_canvas_form.dimensions()
            && let Ok(dpi) = self.new_canvas_form.resolution()
        {
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            });
            self.new_canvas_form.prefs.remember(width, height, dpi);
            self.new_canvas_form.saving = None;
            let pixel_art = self.new_canvas_form.pixel_art;
            let setup = dudel_core::library::Setup {
                paper: self.new_canvas_form.prefs.paper,
                ..self
                    .new_canvas_form
                    .template
                    .as_ref()
                    .map(|template| template.setup.clone())
                    .unwrap_or_default()
            };
            // A new canvas gets its own tab unless the current one is untouched.
            self.open_in_tab(move |app| {
                app.new_canvas_form.focus_width = true;
                app.new_canvas_form.feedback = None;
                app.new_canvas_form.pixel_art_pending = pixel_art;
                app.new_canvas_form.setup_pending = Some(setup);
                app.request_replace(Action::New(width, height, dpi));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolution_accepts_print_dpi_and_rejects_invalid_values() {
        assert_eq!(Form::default().resolution(), Ok(300.0));
        for value in ["0", "-1", "NaN", "inf", "12001", ""] {
            assert!(
                Form {
                    dpi: value.into(),
                    ..Default::default()
                }
                .resolution()
                .is_err()
            );
        }
        assert_eq!(
            Form {
                dpi: " 600.5 ".into(),
                ..Default::default()
            }
            .resolution(),
            Ok(600.5)
        );
    }
    #[test]
    fn dimensions_accept_supported_bounds_and_reject_invalid_input_without_overflow() {
        for (width, height) in [
            ("1", "4096"),
            ("2048", "2048"),
            ("4096", "1024"),
            (" 32 ", "16"),
        ] {
            let form = Form {
                width: width.into(),
                height: height.into(),
                ..Default::default()
            };
            assert!(form.dimensions().is_ok());
        }
        for width in [
            "",
            "0",
            "-1",
            "1.5",
            "+32",
            "16385",
            "1e3",
            "184467440737095516160",
            "\u{0661}",
        ] {
            let form = Form {
                width: width.into(),
                height: "1".into(),
                ..Default::default()
            };
            assert!(form.dimensions().is_err());
        }
        assert!(
            Form {
                width: "10001".into(),
                height: "10000".into(),
                ..Default::default()
            }
            .dimensions()
            .is_err()
        );
        // 4K artwork, CSP's 10000 x 10000 and a long webtoon strip fit.
        for (width, height) in [
            ("4096", "4096"),
            ("3840", "2160"),
            ("10000", "10000"),
            ("800", "16384"),
        ] {
            let form = Form {
                width: width.into(),
                height: height.into(),
                ..Default::default()
            };
            assert!(form.dimensions().is_ok(), "{width} x {height}");
        }
    }
    #[test]
    fn a_template_gives_the_new_canvas_its_layers_paper_and_drying() {
        let oil = dudel_core::library::built_in_templates()
            .into_iter()
            .find(|t| t.name == "Oil study")
            .unwrap();
        let mut app = Dudel::default();
        app.new_canvas_form.template = Some(oil.clone());
        app.new_canvas_form
            .set(oil.width, oil.height, Some(oil.dpi));
        app.new_canvas_form.prefs.paper = oil.setup.paper;
        // As Create canvas hands it over.
        app.new_canvas_form.setup_pending = Some(dudel_core::library::Setup {
            paper: app.new_canvas_form.prefs.paper,
            ..oil.setup.clone()
        });
        app.apply_action(Action::New(oil.width, oil.height, oil.dpi));
        assert_eq!(app.doc.paper, oil.setup.paper);
        assert_eq!(app.doc.drying, crate::wet::Drying::Hold);
        let names: Vec<&str> = app.doc.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Toned ground", "Paint"]);
        assert_eq!(app.doc.active, 1);
        assert_eq!(&app.doc.layers[0].pixels[..4], &[168, 132, 98, 255]);
        assert!(app.doc.layers[1].material.is_some());
        assert!(!app.history.can_undo());
    }

    #[test]
    fn a_new_canvas_starts_on_the_paper_chosen_for_it() {
        let rough = crate::paper::Paper::presets()[1].1;
        let mut app = Dudel::default();
        app.new_canvas_form.setup_pending = Some(dudel_core::library::Setup {
            paper: Some(rough),
            ..Default::default()
        });
        app.apply_action(Action::New(16, 16, 300.0));
        assert_eq!(app.doc.paper, Some(rough));
        assert!(
            !app.history.can_undo(),
            "part of the new canvas, not an edit"
        );
        // Only that canvas: the next one made otherwise is smooth.
        app.apply_action(Action::New(16, 16, 300.0));
        assert_eq!(app.doc.paper, None);
        // A paper an edited settings file broke is dropped.
        let prefs = Prefs {
            paper: Some(crate::paper::Paper {
                roughness: 7.0,
                ..rough
            }),
            ..Default::default()
        };
        assert_eq!(prefs.sanitized().paper, None);
    }

    #[test]
    fn opening_shortcut_owns_other_keys_in_the_same_input_frame() {
        let mut app = Dudel {
            doc: crate::document::Document::new(8, 8),
            ..Default::default()
        };
        app.new_layer();
        app.flush_render_queue();
        app.doc.layers[0]
            .pixels
            .writer()
            .rgba_mut(0)
            .copy_from_slice(&[23, 84, 163, 255]);
        let original = serde_json::to_value(&app.doc).unwrap();
        let tool = app.tool;
        let ctx = egui::Context::default();
        let event = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    event(egui::Key::N, egui::Modifiers::COMMAND),
                    event(egui::Key::Z, egui::Modifiers::COMMAND),
                    event(egui::Key::Delete, Default::default()),
                    event(egui::Key::E, Default::default()),
                ],
                ..Default::default()
            },
            |ctx| {
                app.update_tool_shift(ctx);
                app.shortcuts(ctx);
            },
        );
        assert!(app.new_canvas && app.tool == tool);
        assert_eq!(serde_json::to_value(&app.doc).unwrap(), original);
    }
    #[test]
    fn dialog_reserves_tab_and_canvas_shortcuts_even_before_an_editor_has_focus() {
        let mut app = Dudel::default();
        let ctx = egui::Context::default();
        app.open_new_canvas();
        let before = serde_json::to_value(&app.doc).unwrap();
        let panels = app.show_panels;
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut raw = egui::RawInput {
            events: vec![key(egui::Key::Tab, Default::default())],
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
        assert_eq!(raw.events.len(), 1);
        assert_eq!(app.show_panels, panels);
        for event in [
            key(egui::Key::Delete, Default::default()),
            key(
                egui::Key::N,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            ),
            key(egui::Key::A, egui::Modifiers::COMMAND),
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ctx| app.shortcuts(ctx),
            );
        }
        assert_eq!(serde_json::to_value(&app.doc).unwrap(), before);
        assert!(!app.history.can_undo());
    }
}
