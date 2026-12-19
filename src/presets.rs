//! App side of `dudel_core::library`: paper and material presets and canvas
//! templates in the interface, and preset files to share them.
//!
//! Dudel's own presets come first in every list and cannot be removed; the
//! artist's follow, and are deleted from their right-click menu. They are
//! kept with the settings (`Preferences::presets`), shared by every tab.
use crate::{Dudel, egui, paper::Paper};
use dudel_core::library::{self, CanvasTemplate, Library, PaperPreset, Setup};

/// A preset file's extension.
pub(crate) const EXTENSION: &str = "dudelpresets";

/// What kind of preset a name is being typed for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Paper,
    Material,
    /// The open canvas as a template (Canvas › Save as template…).
    Template,
    /// A texture graph, in the texture graph editor.
    Texture,
    /// A gradient, in the Fill tool's Gradient mode.
    Gradient,
}

/// A preset name being typed, and why saving it last failed.
pub(crate) struct Naming {
    kind: Kind,
    text: String,
    error: Option<String>,
}

impl Naming {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            text: String::new(),
            error: None,
        }
    }
}

/// What a row of preset choices asked for.
pub(crate) struct Choice<T> {
    pub(crate) chosen: Option<T>,
    /// One of the artist's presets to delete, by name.
    pub(crate) delete: Option<String>,
}

impl<T> Default for Choice<T> {
    fn default() -> Self {
        Self {
            chosen: None,
            delete: None,
        }
    }
}

/// One preset as a selectable chip; true when clicked. The artist's own can
/// be deleted from its right-click menu, which sets `delete` to its name.
pub(crate) fn chip(
    ui: &mut egui::Ui,
    selected: bool,
    name: &str,
    hover: &str,
    own: bool,
    delete: &mut Option<String>,
) -> bool {
    let mut response = ui.selectable_label(selected, name);
    if own {
        response = response.on_hover_text(if hover.is_empty() {
            "Yours · right-click to delete".to_owned()
        } else {
            format!("{hover}\nYours · right-click to delete")
        });
        response.context_menu(|ui| {
            if ui.button("Delete preset").clicked() {
                *delete = Some(name.to_owned());
                ui.close();
            }
        });
    } else if !hover.is_empty() {
        response = response.on_hover_text(hover);
    }
    response.clicked()
}

/// Smooth, Dudel's papers and the artist's, as chips or menu entries
/// (whatever `ui`'s layout makes of them), and Custom when the paper is
/// none of them.
pub(crate) fn paper_choices(
    ui: &mut egui::Ui,
    current: Option<Paper>,
    mine: &[PaperPreset],
) -> Choice<Option<Paper>> {
    let mut choice = Choice::default();
    if chip(
        ui,
        current.is_none(),
        "Smooth",
        "No paper texture: brushes paint as on a plain canvas",
        false,
        &mut choice.delete,
    ) {
        choice.chosen = Some(None);
    }
    for (name, preset) in Paper::presets() {
        if chip(
            ui,
            current == Some(preset),
            name,
            "",
            false,
            &mut choice.delete,
        ) {
            choice.chosen = Some(Some(preset));
        }
    }
    // Not in `push_id` scopes, which would keep the chips from wrapping.
    for preset in mine {
        if chip(
            ui,
            current == Some(preset.paper),
            &preset.name,
            "",
            true,
            &mut choice.delete,
        ) {
            choice.chosen = Some(Some(preset.paper));
        }
    }
    if let Some(paper) = current
        && paper.preset_name().is_none()
        && !mine.iter().any(|m| m.paper == paper)
    {
        let _ = ui.selectable_label(true, crate::paper::unnamed(&paper));
    }
    choice
}

/// Dudel's material variations (each kind as it comes is already a choice
/// beside them) and the artist's material presets.
pub(crate) fn material_choices(
    ui: &mut egui::Ui,
    current: Option<crate::material::Settings>,
    mine: &[library::MaterialPreset],
) -> Choice<crate::material::Settings> {
    let mut choice = Choice::default();
    let variations = library::built_in_materials()
        .into_iter()
        .filter(|p| p.settings != crate::material::Settings::new(p.settings.kind));
    for preset in variations {
        if chip(
            ui,
            current == Some(preset.settings),
            &preset.name,
            preset.settings.kind.name(),
            false,
            &mut choice.delete,
        ) {
            choice.chosen = Some(preset.settings);
        }
    }
    for preset in mine {
        if chip(
            ui,
            current == Some(preset.settings),
            &preset.name,
            preset.settings.kind.name(),
            true,
            &mut choice.delete,
        ) {
            choice.chosen = Some(preset.settings);
        }
    }
    choice
}

/// A "Save as preset…" button that, once pressed, becomes a name field with
/// Save and Cancel. `save` keeps the preset under the name typed; true once
/// it did. Its error, if any, shows below the field.
pub(crate) fn save_as(
    ui: &mut egui::Ui,
    naming: &mut Option<Naming>,
    kind: Kind,
    enabled: bool,
    hover: &str,
    save: impl FnOnce(&str) -> Result<(), String>,
) -> bool {
    let Some(name) = naming.as_mut().filter(|n| n.kind == kind) else {
        if ui
            .add_enabled(enabled, egui::Button::new("Save as preset…"))
            .on_hover_text(hover)
            .clicked()
        {
            *naming = Some(Naming::new(kind));
        }
        return false;
    };
    let (saved, close) = name_field(ui, name, save);
    if close {
        *naming = None;
    }
    saved
}

/// The name field with Save and Cancel: (saved, finished).
fn name_field(
    ui: &mut egui::Ui,
    naming: &mut Naming,
    save: impl FnOnce(&str) -> Result<(), String>,
) -> (bool, bool) {
    let (mut saved, mut close) = (false, false);
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut naming.text)
                .id(egui::Id::new(("preset name", naming.kind as u8)))
                .hint_text("Name")
                .char_limit(library::MAX_NAME)
                .desired_width(170.0),
        );
        if naming.text.is_empty() && naming.error.is_none() && !edit.has_focus() {
            edit.request_focus();
        }
        let submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button("Save").clicked() || submit {
            match save(&naming.text) {
                Ok(()) => (saved, close) = (true, true),
                Err(error) => naming.error = Some(error),
            }
        }
        if ui.button("Cancel").clicked() {
            close = true;
        }
    });
    if let Some(error) = &naming.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    (saved, close)
}

/// Dudel's templates, then the artist's.
pub(crate) fn templates(mine: &Library) -> impl Iterator<Item = (CanvasTemplate, bool)> + '_ {
    library::built_in_templates()
        .into_iter()
        .map(|t| (t, false))
        .chain(mine.templates.iter().cloned().map(|t| (t, true)))
}

/// A template's tooltip: its size and what it starts with.
pub(crate) fn describe(template: &CanvasTemplate) -> String {
    let setup = template.setup.describe();
    let size = format!(
        "{} × {} px · {} DPI",
        template.width, template.height, template.dpi
    );
    if setup.is_empty() {
        size
    } else {
        format!("{size}\n{setup}")
    }
}

impl Dudel {
    pub(crate) fn delete_paper_preset(&mut self, name: &str) {
        self.presets.papers.retain(|p| p.name != name);
        self.status = format!("Deleted paper preset “{name}”");
    }

    pub(crate) fn delete_material_preset(&mut self, name: &str) {
        self.presets.materials.retain(|p| p.name != name);
        self.status = format!("Deleted material preset “{name}”");
    }

    pub(crate) fn delete_template(&mut self, name: &str) {
        self.presets.templates.retain(|t| t.name != name);
        self.status = format!("Deleted template “{name}”");
    }

    /// Canvas › Save as template…
    pub(crate) fn open_save_template(&mut self) {
        self.preset_name = Some(Naming::new(Kind::Template));
    }

    /// The open canvas as a template: its size, resolution, paper, drying
    /// and layers with their names and materials (not what is painted).
    pub(crate) fn template_of_canvas(&self, name: &str) -> CanvasTemplate {
        CanvasTemplate {
            name: name.trim().to_owned(),
            width: self.doc.width,
            height: self.doc.height,
            dpi: self.doc.dpi,
            setup: Setup::of(&self.doc),
        }
    }

    pub(crate) fn save_template_dialog(&mut self, ctx: &egui::Context) {
        if self
            .preset_name
            .as_ref()
            .is_none_or(|naming| naming.kind != Kind::Template)
        {
            return;
        }
        let template = self.template_of_canvas("");
        let mut close = false;
        let response = crate::dialogs::modal(ctx, egui::Id::new("save template")).show(ctx, |ui| {
            ui.set_width(360.0);
            close |= crate::dialogs::dialog_title(ui, "Save as template");
            ui.label(
                "New canvases can start from this one: its size, paper, how paint dries and its \
                 layers with their materials. What is painted on them is not kept.",
            );
            ui.add_space(4.0);
            ui.weak(describe(&template));
            ui.add_space(6.0);
            let naming = self.preset_name.as_mut().unwrap();
            let presets = &mut self.presets;
            let (saved, finished) = name_field(ui, naming, |name| {
                presets.keep_template(CanvasTemplate {
                    name: name.to_owned(),
                    ..template.clone()
                })
            });
            if saved {
                self.status = "Saved as a template: choose it in File › New canvas".into();
            }
            close |= finished;
        });
        if close || response.should_close() {
            self.preset_name = None;
        }
    }

    /// File › Import › Presets and templates…
    pub(crate) fn import_presets(&mut self) {
        let dialog = self.dialog_in(
            crate::locations::Kind::Brushes,
            rfd::AsyncFileDialog::new().add_filter("Dudel presets", &[EXTENSION]),
        );
        self.ask_open_file(dialog, Self::import_presets_from);
    }

    pub(crate) fn import_presets_from(&mut self, path: std::path::PathBuf) {
        let result = crate::read_bounded(&path, library::MAX_FILE_BYTES as u64)
            .and_then(|text| Library::decode(text.as_bytes()))
            .and_then(|file| {
                // All or nothing: a full list refuses the file.
                let mut merged = self.presets.clone();
                let taken = merged.merge(file)?;
                self.presets = merged;
                Ok(taken)
            });
        self.status = match result {
            Ok(taken) => format!(
                "Added {taken} preset{} and template{0}",
                if taken == 1 { "" } else { "s" }
            ),
            Err(error) => format!("Preset file: {error}"),
        };
    }

    /// File › Export › Presets and templates…: everything the artist made,
    /// in one file.
    pub(crate) fn export_presets(&mut self) {
        if self.presets.is_empty() {
            self.status = "No presets of your own to export yet".into();
            return;
        }
        let dialog = self.dialog_in(
            crate::locations::Kind::Brushes,
            rfd::AsyncFileDialog::new()
                .add_filter("Dudel presets", &[EXTENSION])
                .set_file_name(format!("My presets.{EXTENSION}")),
        );
        self.ask_save_file(dialog, Self::export_presets_to);
    }

    pub(crate) fn export_presets_to(&mut self, path: std::path::PathBuf) {
        let bytes = self.presets.encode();
        self.status = match crate::storage::atomic_write(&path, &bytes) {
            Ok(()) => format!(
                "Exported {} preset{}",
                self.preset_count(),
                if self.preset_count() == 1 { "" } else { "s" }
            ),
            Err(error) => format!("Preset export: {error}"),
        };
    }

    fn preset_count(&self) -> usize {
        self.presets.papers.len()
            + self.presets.materials.len()
            + self.presets.templates.len()
            + self.presets.textures.len()
            + self.presets.gradients.len()
    }
}
