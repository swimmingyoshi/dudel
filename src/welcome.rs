//! The welcome window: how to start, the few keys worth knowing first, and
//! where to find help. It opens at startup until the artist turns it off.
use crate::{Dudel, commands::Action, egui, tools::Tool};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub(crate) const GUIDE: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/master/docs/QUICK_START.md"
);
pub(crate) const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");

/// How many recent projects the welcome window offers.
const RECENT_SHOWN: usize = 5;
/// Width of the Start column, and so of each recent project card.
const START_WIDTH: f32 = 250.0;
/// Side of a recent project's preview on its card.
const THUMB: f32 = 44.0;

/// One recent project as read from disk, off the UI thread.
struct RecentFile {
    /// When it was last saved; None when it cannot be found.
    modified: Option<SystemTime>,
    /// The preview a project carries in its header, when it has one.
    preview: Option<egui::ColorImage>,
}

/// A recent project's card in the welcome window.
struct Card {
    path: PathBuf,
    modified: Option<SystemTime>,
    texture: Option<egui::TextureHandle>,
}

/// The recent projects' cards, read in the background when the welcome
/// window opens: a project on a slow or disconnected drive must not hold
/// up the window.
#[derive(Default)]
pub(crate) struct RecentCards {
    /// The list the cards (or the read under way) were made for.
    read_for: Vec<PathBuf>,
    reading: Option<crate::background::Handle<Vec<RecentFile>>>,
    cards: Vec<Card>,
}

impl RecentCards {
    /// Starts reading `recent` when it differs from what the cards show, and
    /// takes the result in once it is ready.
    fn update(&mut self, ctx: &egui::Context, recent: &[PathBuf]) {
        let wanted = &recent[..recent.len().min(RECENT_SHOWN)];
        if self.read_for != wanted && self.reading.is_none() {
            self.read_for = wanted.to_vec();
            let paths = self.read_for.clone();
            self.reading = Some(crate::background::spawn(move || {
                paths.iter().map(|path| read_recent(path)).collect()
            }));
        }
        if self.reading.as_ref().is_some_and(|r| r.is_finished()) {
            let files = self
                .reading
                .take()
                .and_then(|r| r.join().ok())
                .unwrap_or_default();
            self.cards = self
                .read_for
                .iter()
                .zip(files)
                .map(|(path, file)| Card {
                    path: path.clone(),
                    modified: file.modified,
                    texture: file.preview.map(|image| {
                        ctx.load_texture(
                            "recent project preview",
                            image,
                            egui::TextureOptions::LINEAR,
                        )
                    }),
                })
                .collect();
        } else if self.reading.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    /// Lets go of the previews once the window is closed.
    fn clear(&mut self) {
        if self.reading.is_none() && !self.read_for.is_empty() {
            *self = Self::default();
        }
    }
}

/// Whether `path` is there, when it was saved and its preview.
fn read_recent(path: &Path) -> RecentFile {
    let modified = std::fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
    RecentFile {
        modified,
        preview: modified.and_then(|_| read_preview(path)),
    }
}

/// The preview image in a project's header, read from its first bytes
/// only. A preview larger than a project ever stores is refused undecoded.
fn read_preview(path: &Path) -> Option<egui::ColorImage> {
    use crate::file_preview::{PREFIX_LIMIT, SIDE, stored_preview};
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(PREFIX_LIMIT as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    let encoded = stored_preview(&bytes)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(encoded))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(SIDE as u32);
    limits.max_image_height = Some(SIDE as u32);
    limits.max_alloc = Some(4 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_raw(),
    ))
}

/// How long ago `time` was, in words, for a project's card.
fn edited(time: SystemTime) -> String {
    const DAY: u64 = 86_400;
    let seconds = time.elapsed().map_or(0, |e| e.as_secs());
    match seconds {
        0..60 => "Edited just now".into(),
        60..3600 => format!("Edited {} min ago", seconds / 60),
        3600..DAY => format!("Edited {} h ago", seconds / 3600),
        DAY..172_800 => "Edited yesterday".into(),
        172_800..1_209_600 => format!("Edited {} days ago", seconds / DAY),
        1_209_600..5_184_000 => format!("Edited {} weeks ago", seconds / (7 * DAY)),
        _ => format!("Edited {} months ago", seconds / (30 * DAY)),
    }
}

/// What a card asks for when answered.
enum CardAnswer {
    Open,
    Forget,
}

/// A recent project as a card: its preview, its name, and where it is and
/// when it was saved, or that it is gone and can be taken off the list.
/// `found` is None while the card is being read, Some(None) when the file
/// is gone.
fn card_ui(
    ui: &mut egui::Ui,
    path: &Path,
    found: Option<Option<SystemTime>>,
    texture: Option<&egui::TextureHandle>,
) -> Option<CardAnswer> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let folder = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let missing = found == Some(None);
    let background = ui.painter().add(egui::Shape::Noop);
    let mut answer = None;
    let inner = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
        ui.set_width(START_WIDTH);
        egui::Frame::new()
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    thumbnail(ui, texture);
                    ui.vertical(|ui| {
                        ui.add_space(3.0);
                        let title = egui::RichText::new(&name);
                        let title = if missing {
                            title.weak()
                        } else {
                            title.strong()
                        };
                        ui.add(egui::Label::new(title).truncate().selectable(false));
                        let detail = match found {
                            Some(None) => "Moved or deleted".to_owned(),
                            Some(Some(modified)) => match &folder {
                                Some(folder) => format!("{folder} · {}", edited(modified)),
                                None => edited(modified),
                            },
                            None => folder.clone().unwrap_or_default(),
                        };
                        ui.horizontal(|ui| {
                            if missing
                                && ui
                                    .small_button("Remove")
                                    .on_hover_text("Take it off the recent list")
                                    .clicked()
                            {
                                answer = Some(CardAnswer::Forget);
                            }
                            ui.add(
                                egui::Label::new(egui::RichText::new(detail).small().weak())
                                    .truncate()
                                    .selectable(false),
                            );
                        });
                    });
                });
            });
    });
    let response = inner.response.on_hover_text(path.display().to_string());
    if response.hovered() || response.has_focus() {
        let fill = ui.style().interact(&response).weak_bg_fill;
        ui.painter().set(
            background,
            egui::Shape::rect_filled(response.rect, 6.0, fill),
        );
    }
    if answer.is_none() && response.clicked() && !missing {
        answer = Some(CardAnswer::Open);
    }
    answer
}

/// A project's preview fitted in a square, or a page outline without one.
fn thumbnail(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(THUMB, THUMB), egui::Sense::hover());
    let visuals = ui.visuals();
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, visuals.extreme_bg_color);
    match texture {
        Some(texture) => {
            let size = texture.size_vec2();
            let fit = (THUMB / size.x).min(THUMB / size.y);
            painter.image(
                texture.id(),
                egui::Rect::from_center_size(rect.center(), size * fit),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        None => {
            let page = rect.shrink2(egui::vec2(12.0, 9.0));
            let stroke = egui::Stroke::new(1.2_f32, visuals.weak_text_color());
            painter.rect_stroke(page, 2.0, stroke, egui::StrokeKind::Inside);
        }
    }
    painter.rect_stroke(
        rect,
        4.0,
        visuals.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}

impl Dudel {
    /// The first keys to learn, using the artist's own shortcuts.
    fn welcome_basics(&self) -> Vec<(String, &'static str)> {
        // The first binding only: "Ctrl+K / Ctrl+Shift+P" crowds the list.
        let key = |action: Action, fallback: &str| {
            let label = self.shortcuts.label(action);
            match label.split(" / ").next() {
                Some(first) if !first.is_empty() => first.to_owned(),
                _ => fallback.to_owned(),
            }
        };
        vec![
            (
                key(Action::Tool(Tool::Brush), "B"),
                "Paint tools; press again for Pencil, Pen, Brush, Airbrush",
            ),
            (
                key(Action::Tool(Tool::Eraser), "E"),
                "Eraser; hold it, and release to return",
            ),
            (
                format!(
                    "{} / {}",
                    key(Action::SmallerBrush, "["),
                    key(Action::LargerBrush, "]")
                ),
                "Smaller / larger brush",
            ),
            ("Space + drag".into(), "Pan; scroll to zoom"),
            (key(Action::Undo, "Ctrl+Z"), "Undo"),
            ("Pen side button".into(), "Quick menu of brushes and colors"),
            (key(Action::Search, "Ctrl+K"), "Find any command"),
        ]
    }

    pub(crate) fn welcome_ui(&mut self, ctx: &egui::Context) {
        if !self.welcome_open {
            self.recent_cards.clear();
            return;
        }
        self.recent_cards.update(ctx, &self.recent);
        let basics = self.welcome_basics();
        let mut forget = None;
        let mut open = true;
        let mut close = false;
        let mut command = None;
        let mut chosen = None;
        // Several recent projects in a small window: the columns scroll and
        // the rest stays in view.
        let id = egui::Id::new("Welcome to Dudel");
        let room = crate::dialogs::dialog_body_room(ctx, id, 200.0);
        let mut body = 0.0;
        let shown = crate::dialogs::centered(ctx, "Welcome to Dudel", egui::Window::new("Welcome to Dudel"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .min_width(600.0)
            .max_width(600.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    crate::dialogs::app_mark(ui, 44.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("A drawing app made for pen tablets").size(16.0).strong());
                        ui.weak(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    });
                });
                ui.add_space(10.0);
                ui.scope(|ui| {
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                    body = egui::ScrollArea::vertical()
                        .id_salt("welcome columns")
                        .max_height(room)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(START_WIDTH);
                                    crate::dialogs::section_label(ui, "Start");
                                    let wide = egui::vec2(START_WIDTH, 0.0);
                                    if ui
                                        .add(crate::workspace::primary_button(ui, "New canvas…").min_size(wide))
                                        .clicked()
                                    {
                                        command = Some(Action::New);
                                    }
                                    if ui.add(egui::Button::new("Open…").min_size(wide)).clicked() {
                                        command = Some(Action::Open);
                                    }
                                    if ui
                                        .add(egui::Button::new("Draw on this blank canvas").min_size(wide))
                                        .clicked()
                                    {
                                        close = true;
                                    }
                                    if ui
                                        .add(egui::Button::new("Try wet paint").min_size(wide))
                                        .on_hover_text(
                                            "Opens a new canvas with watercolor on it, still wet and ready to mix",
                                        )
                                        .clicked()
                                    {
                                        command = Some(Action::WetSheet);
                                    }
                                    if !self.recent.is_empty() {
                                        ui.add_space(8.0);
                                        crate::dialogs::section_label(ui, "Recent");
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        for (index, path) in self.recent.iter().take(RECENT_SHOWN).enumerate() {
                                            let card = self.recent_cards.cards.iter().find(|c| &c.path == path);
                                            let answer = ui
                                                .push_id(("recent project", index), |ui| {
                                                    card_ui(
                                                        ui,
                                                        path,
                                                        card.map(|c| c.modified),
                                                        card.and_then(|c| c.texture.as_ref()),
                                                    )
                                                })
                                                .inner;
                                            match answer {
                                                Some(CardAnswer::Open) => chosen = Some(path.clone()),
                                                Some(CardAnswer::Forget) => forget = Some(path.clone()),
                                                None => {}
                                            }
                                        }
                                    }
                                });
                                ui.add_space(16.0);
                                ui.vertical(|ui| {
                                    crate::dialogs::section_label(ui, "Basics");
                                    // The key column as wide as its widest key cap, so
                                    // the descriptions keep the room.
                                    let column = basics
                                        .iter()
                                        .map(|(keys, _)| {
                                            egui::WidgetText::from(egui::RichText::new(keys.as_str()).size(12.5))
                                                .into_galley(
                                                    ui,
                                                    Some(egui::TextWrapMode::Extend),
                                                    f32::INFINITY,
                                                    egui::TextStyle::Body,
                                                )
                                                .size()
                                                .x
                                                + 16.0
                                        })
                                        .fold(40.0_f32, f32::max);
                                    for (keys, what) in &basics {
                                        ui.horizontal_top(|ui| {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(column, 0.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.set_width(column);
                                                    crate::dialogs::key_cap(ui, keys);
                                                },
                                            );
                                            ui.add(egui::Label::new(*what).wrap());
                                        });
                                    }
                                });
                            });
                        })
                        .inner_rect
                        .height();
                });
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to("Quick start guide", GUIDE);
                    ui.label("·");
                    if ui
                        .link("Check your pen")
                        .on_hover_text("Pressure test and tablet input diagnostics")
                        .clicked()
                    {
                        self.input_settings = true;
                        close = true;
                    }
                    ui.label("·");
                    if ui.link("All shortcuts").clicked() {
                        command = Some(Action::Shortcuts);
                    }
                    if self.setup.can_install {
                        ui.label("·");
                        if ui
                            .link("Install on this PC")
                            .on_hover_text(
                                "Adds this portable Dudel to the Start menu and opens .dudel projects with it",
                            )
                            .clicked()
                        {
                            self.setup.install_open = true;
                            close = true;
                        }
                    }
                });
                ui.checkbox(&mut self.show_welcome, "Show this window when Dudel starts");
            });
        if let Some(shown) = shown {
            crate::dialogs::measure_dialog(ctx, id, shown.response.rect.height(), body);
        }
        if let Some(path) = forget {
            self.recent.retain(|p| p != &path);
        }
        if !open || close || command.is_some() || chosen.is_some() {
            self.welcome_open = false;
        }
        if let Some(action) = command {
            self.execute_command(action);
        }
        if let Some(path) = chosen {
            self.open_path(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Dudel, egui};

    #[test]
    fn recent_cards_read_a_saved_preview_and_notice_a_missing_project() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Study.dudel");
        let mut doc = crate::document::Document::new(64, 32);
        let pixels = [200, 80, 40, 255].repeat(64 * 32);
        doc.layers[0]
            .pixels
            .writer()
            .write_region(64, [0, 0, 64, 32], &pixels);
        crate::storage::save_project(&path, &doc).unwrap();
        let file = super::read_recent(&path);
        assert!(file.modified.is_some());
        let preview = file.preview.expect("a saved project carries a preview");
        assert_eq!(preview.size[0], 2 * preview.size[1], "{:?}", preview.size);
        let gone = super::read_recent(&folder.path().join("Gone.dudel"));
        assert!(gone.modified.is_none() && gone.preview.is_none());
    }

    #[test]
    fn welcome_starts_closed_outside_a_real_launch_and_stays_until_answered() {
        assert!(!Dudel::default().welcome_open);
        let mut app = Dudel {
            welcome_open: true,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| app.welcome_ui(ctx));
        assert!(app.welcome_open);
        assert_eq!(app.welcome_basics().len(), 7);
    }
}
