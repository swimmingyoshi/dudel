//! App side of `paper`: the parts that need the window, the app state or
//! app-only modules. The engine part is `dudel_core::paper`, re-exported
//! here so `crate::paper::…` paths keep working.
use crate::{Dudel, egui};
pub(crate) use dudel_core::paper::*;
use dudel_core::paper_image::{self, PaperImage, Prepare};
use dudel_core::texture_graph::KeptGraph;

/// The Canvas > Paper dialog's state.
pub(crate) struct PaperForm {
    pub(crate) paper: Option<Paper>,
    preview: Preview,
    /// The picture chosen in this dialog, kept to prepare it again.
    picture: Option<crate::clipboard::Raster>,
    prepare: Prepare,
    /// The last picture paper's heights, to go back to after trying a
    /// pattern.
    image: Option<PaperImage>,
    /// The texture graph `image` was made from, if it was.
    graph: Option<KeptGraph>,
    error: Option<String>,
}

impl PaperForm {
    /// The paper becomes `image`, baked from `graph`: an Image paper that
    /// keeps its roughness, size and absorbency if it was one already.
    pub(crate) fn use_graph(&mut self, image: PaperImage, graph: KeptGraph) {
        self.paper = Some(match self.paper {
            Some(paper) if paper.pattern == Pattern::Image => Paper {
                image: Some(image),
                graph: Some(graph),
                ..paper
            },
            _ => Paper {
                graph: Some(graph),
                ..Paper::from_image(image)
            },
        });
        self.image = Some(image);
        self.graph = Some(graph);
        self.picture = None;
        self.error = None;
    }
}

/// A picture's heights as paper.
fn picture_heights(
    picture: &crate::clipboard::Raster,
    prepare: Prepare,
) -> Result<PaperImage, String> {
    let (width, height, heights) =
        paper_image::height_map(&picture.rgba, picture.width, picture.height, prepare)?;
    PaperImage::new(width, height, heights)
}

/// What an unnamed paper is called: Picture for one made from a picture.
pub(crate) fn unnamed(paper: &Paper) -> &'static str {
    if paper.graph.is_some() {
        "Graph"
    } else if paper.pattern == Pattern::Image {
        "Picture"
    } else {
        "Custom"
    }
}

const PREVIEW: [usize; 2] = [320, 110];

/// A preview's texture and the paper it shows.
pub(crate) type Preview = Option<(Option<Paper>, egui::TextureHandle)>;

/// Two strokes on `paper`, `width` wide: redrawn only when the paper changes.
pub(crate) fn paper_preview(
    ui: &mut egui::Ui,
    cache: &mut Preview,
    paper: Option<Paper>,
    width: f32,
) -> Option<egui::Response> {
    if cache.as_ref().is_none_or(|(shown, _)| *shown != paper) {
        let image = preview_image(paper);
        match cache {
            Some((shown, texture)) => {
                texture.set(image, egui::TextureOptions::LINEAR);
                *shown = paper;
            }
            None => {
                let texture =
                    ui.ctx()
                        .load_texture("paper preview", image, egui::TextureOptions::LINEAR);
                *cache = Some((paper, texture));
            }
        }
    }
    let (_, texture) = cache.as_ref()?;
    let size = egui::vec2(width, width * PREVIEW[1] as f32 / PREVIEW[0] as f32);
    Some(ui.add(egui::Image::new((texture.id(), size)).corner_radius(6.0)))
}

/// The surface lit from the upper left, with a soft and a firm stroke.
fn preview_image(paper: Option<Paper>) -> egui::ColorImage {
    let [w, h] = PREVIEW;
    let mut doc = crate::document::Document::new(w, h);
    doc.paper = paper;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let shade = paper.map_or(244.0, |p| {
                let slope = p.height(x, y) - p.height(x + 1, y + 1);
                244.0 + slope * p.roughness * 70.0 - p.roughness * 6.0
            });
            let v = shade.clamp(200.0, 255.0) as u8;
            rgba[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v.saturating_sub(4), 255]);
        }
    }
    for (row, brush) in [
        crate::brush::Brush {
            size: 26.0,
            hardness: 0.3,
            opacity: 0.9,
            flow: 0.35,
            spacing: 0.08,
            pressure_size: false,
            pressure_opacity: true,
            ..Default::default()
        },
        crate::brush::Brush {
            size: 14.0,
            hardness: 0.9,
            spacing: 0.06,
            ..Default::default()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let settings = crate::stroke_buffer::Settings {
            target: crate::paint_target::Target::Raster,
            brush: brush.clone(),
            color: [38, 44, 59],
            secondary: [38, 44, 59],
            erase: false,
            layer: 0,
            symmetry: Default::default(),
        };
        let mut stroke = crate::stroke::Stroke::default();
        let mut buffer = crate::stroke_buffer::StrokeBuffer::default();
        for i in 0..=60 {
            let t = i as f32 / 60.0;
            let sample = crate::stroke::Sample {
                x: 20.0 + t * (w as f32 - 40.0),
                y: 34.0 + row as f32 * 44.0 + (t * std::f32::consts::TAU).sin() * 8.0,
                pressure: 0.15 + 0.85 * t,
                pressure_known: true,
                ..Default::default()
            };
            let dabs = if i == 60 {
                stroke.finish(sample, &brush)
            } else {
                stroke.sample(sample, &brush)
            };
            for dab in dabs {
                buffer.paint(&mut doc, dab, &settings);
            }
        }
    }
    for (i, p) in doc.layers[0]
        .pixels
        .region(w, [0, 0, w, h])
        .chunks_exact(4)
        .enumerate()
    {
        let a = f32::from(p[3]) / 255.0;
        for c in 0..3 {
            let under = f32::from(rgba[i * 4 + c]);
            rgba[i * 4 + c] = (f32::from(p[c]) * a + under * (1.0 - a)).round() as u8;
        }
    }
    egui::ColorImage::from_rgba_unmultiplied(PREVIEW, &rgba)
}

impl Dudel {
    /// The canvas's paper by name: Smooth, Dudel's or the artist's preset,
    /// or Custom.
    pub(crate) fn paper_name(&self) -> String {
        match &self.doc.paper {
            None => "Smooth".into(),
            Some(paper) => paper
                .preset_name()
                .or_else(|| self.presets.paper_named(paper))
                .unwrap_or(unnamed(paper))
                .into(),
        }
    }

    fn set_paper(&mut self, paper: Option<Paper>) {
        self.dispatch_document_edit(
            crate::document_edits::Edit::Paper(paper),
            "Paper changed",
            "The canvas already has this paper",
        );
    }

    fn set_drying(&mut self, drying: crate::wet::Drying) {
        self.dispatch_document_edit(
            crate::document_edits::Edit::Drying(drying),
            "Drying changed",
            "Paint already dries this way",
        );
    }

    /// The Paper button's menu (beside a layer's Material): switch paper in
    /// one click, choose when paint dries, or open the paper's settings.
    pub(crate) fn paper_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(210.0);
        ui.label(egui::RichText::new("Paper").strong());
        let choice = crate::presets::paper_choices(ui, self.doc.paper, &self.presets.papers);
        if let Some(paper) = choice.chosen {
            self.set_paper(paper);
            ui.close();
        }
        if let Some(name) = choice.delete {
            self.delete_paper_preset(&name);
        }
        if ui.button("Paper settings…").clicked() {
            self.open_paper_dialog();
            ui.close();
        }
        ui.separator();
        self.drying_menu_items(ui);
    }

    /// When wet paint dries, and Dry now: in the Paper menu and Canvas ›
    /// Drying.
    pub(crate) fn drying_menu_items(&mut self, ui: &mut egui::Ui) {
        use crate::wet::Drying;
        ui.label(egui::RichText::new("Wet paint dries").strong());
        let drying = self.doc.drying;
        if ui
            .radio(drying == Drying::Time, "Over time")
            .on_hover_text(
                "In a few seconds once you stop: faster on absorbent paper (Paper settings › \
                 Absorbency)",
            )
            .clicked()
        {
            self.set_drying(Drying::Time);
        }
        let strokes = match drying {
            Drying::Strokes(n) => Some(n),
            _ => None,
        };
        if ui
            .radio(strokes.is_some(), "After strokes")
            .on_hover_text(
                "Only as you paint: each stroke's paint stays wet through the number of \
                 strokes below, however long you pause. Less water dries sooner.",
            )
            .clicked()
            && strokes.is_none()
        {
            self.set_drying(Drying::Strokes(3));
        }
        if let Some(n) = strokes {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                if ui
                    .add_enabled(n > 1, egui::Button::new("−").small())
                    .on_hover_text("Dries sooner")
                    .clicked()
                {
                    self.set_drying(Drying::Strokes(n - 1));
                }
                ui.label(format!(
                    "Wet for {n} more stroke{}",
                    if n == 1 { "" } else { "s" }
                ));
                if ui
                    .add_enabled(n < Drying::MOST_STROKES, egui::Button::new("+").small())
                    .on_hover_text("Stays wet longer")
                    .clicked()
                {
                    self.set_drying(Drying::Strokes(n + 1));
                }
            });
        }
        if ui
            .radio(drying == Drying::Hold, "Keep wet")
            .on_hover_text("Paint stays wet until you choose Dry now")
            .clicked()
        {
            self.set_drying(Drying::Hold);
        }
        if ui
            .add_enabled(!self.doc.wet.is_empty(), egui::Button::new("Dry now"))
            .on_hover_text("Lets all wet paint dry at once, as it would if left")
            .on_disabled_hover_text("No paint is wet")
            .clicked()
        {
            self.dry_now();
            ui.close();
        }
    }

    /// Canvas > Paper…
    pub(crate) fn open_paper_dialog(&mut self) {
        let paper = self.doc.paper;
        self.paper_form = Some(PaperForm {
            paper,
            preview: None,
            picture: None,
            prepare: Prepare::default(),
            image: paper.and_then(|p| p.image),
            graph: paper.and_then(|p| p.graph),
            error: None,
        });
    }

    /// Paper › From a picture…
    fn choose_paper_picture(&mut self) {
        let dialog = self.dialog_in(
            crate::locations::Kind::Projects,
            rfd::AsyncFileDialog::new().add_filter("Images", &crate::image_paste::EXTENSIONS),
        );
        self.ask_open_file(dialog, Self::paper_picture_from);
    }

    /// Makes the Paper dialog's paper from the picture at `path`: its light
    /// parts become peaks and its dark parts valleys.
    pub(crate) fn paper_picture_from(&mut self, path: std::path::PathBuf) {
        let Some(form) = &mut self.paper_form else {
            return;
        };
        let side = paper_image::MAX_SIDE;
        let made = crate::image_paste::decode(&path)
            .and_then(|picture| crate::image_paste::fit(picture, side, side))
            .and_then(|picture| Ok((picture_heights(&picture, form.prepare)?, picture)));
        match made {
            Ok((image, picture)) => {
                form.paper = Some(match form.paper {
                    Some(paper) if paper.pattern == Pattern::Image => Paper {
                        image: Some(image),
                        graph: None,
                        ..paper
                    },
                    _ => Paper::from_image(image),
                });
                form.picture = Some(picture);
                form.image = Some(image);
                form.graph = None;
                form.error = None;
            }
            Err(error) => form.error = Some(error),
        }
    }

    pub(crate) fn paper_dialog(&mut self, ctx: &egui::Context) {
        // Waits behind the texture graph editor (From a graph…), which it
        // would otherwise cover; the editor's Apply or Close returns to it.
        if self.texture_editor.is_some() {
            return;
        }
        let Some(form) = &mut self.paper_form else {
            return;
        };
        let (mut apply, mut cancel) = (false, false);
        let (mut delete, mut saved, mut choose) = (None, false, false);
        let mut from_graph = None;
        let response = crate::dialogs::modal(ctx, egui::Id::new("paper dialog")).show(ctx, |ui| {
            ui.set_width(PREVIEW[0] as f32 + 16.0);
            cancel |= crate::dialogs::dialog_title(ui, "Paper");
            paper_preview(ui, &mut form.preview, form.paper, PREVIEW[0] as f32);
            ui.horizontal_wrapped(|ui| {
                let choice = crate::presets::paper_choices(ui, form.paper, &self.presets.papers);
                if let Some(paper) = choice.chosen {
                    form.paper = paper;
                }
                delete = choice.delete;
            });
            let editing = form
                .graph
                .filter(|_| form.paper.is_some_and(|p| p.pattern == Pattern::Image));
            ui.horizontal_wrapped(|ui| {
                choose = ui
                    .button("From a picture…")
                    .on_hover_text(
                        "Make the paper from a photo or scan of paper, or any texture: its \
                         light parts become the surface's peaks and its dark parts the valleys",
                    )
                    .clicked();
                if ui
                    .button(if editing.is_some() {
                        "Edit graph…"
                    } else {
                        "From a graph…"
                    })
                    .on_hover_text(
                        "Make the paper from a texture graph: noise, cells, weave and the \
                         like, combined with nodes. It repeats without a seam.",
                    )
                    .clicked()
                {
                    from_graph = Some(editing.map(|g| g.graph().clone()));
                }
            });
            if let Some(error) = &form.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if let Some(paper) = &mut form.paper {
                if paper.image.is_some() {
                    form.image = paper.image;
                    form.graph = paper.graph;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Surface");
                    for pattern in Pattern::ALL {
                        if ui
                            .selectable_label(paper.pattern == pattern, pattern.name())
                            .clicked()
                        {
                            paper.pattern = pattern;
                            paper.image = None;
                            paper.graph = None;
                        }
                    }
                    if let Some(image) = form.image
                        && ui
                            .selectable_label(
                                paper.pattern == Pattern::Image,
                                if form.graph.is_some() {
                                    "Graph"
                                } else {
                                    "Picture"
                                },
                            )
                            .on_hover_text(format!(
                                "The {}'s heights, {} × {} px, repeated",
                                if form.graph.is_some() {
                                    "graph"
                                } else {
                                    "picture"
                                },
                                image.width(),
                                image.height()
                            ))
                            .clicked()
                    {
                        paper.pattern = Pattern::Image;
                        paper.image = Some(image);
                        paper.graph = form.graph;
                    }
                });
                if paper.pattern == Pattern::Image
                    && let Some(picture) = &form.picture
                {
                    let prepare = &mut form.prepare;
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        changed |= ui
                            .checkbox(&mut prepare.even_lighting, "Even out lighting")
                            .on_hover_text(
                                "Take out light that changes across the picture, as in a photo \
                                 lit from one side, keeping the paper's own grain",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(&mut prepare.seamless, "Hide tile edges")
                            .on_hover_text(
                                "Blend the picture's edges so it repeats across the canvas \
                                 without visible seams",
                            )
                            .changed();
                        changed |= ui
                            .checkbox(&mut prepare.invert, "Invert")
                            .on_hover_text("Raise the dark parts instead of the light ones")
                            .changed();
                    });
                    if changed {
                        match picture_heights(picture, *prepare) {
                            Ok(image) => {
                                paper.image = Some(image);
                                form.image = Some(image);
                                form.error = None;
                            }
                            Err(error) => form.error = Some(error),
                        }
                    }
                }
                crate::workspace::labeled_slider(
                    ui,
                    "Roughness",
                    egui::Slider::new(&mut paper.roughness, 0.0..=1.0),
                )
                .on_hover_text(
                    "How deep the valleys are: rougher paper breaks light strokes up more",
                );
                if paper.pattern == Pattern::Image {
                    let percent = 100.0 / f64::from(IMAGE_SCALE);
                    crate::workspace::labeled_slider(
                        ui,
                        "Size",
                        egui::Slider::new(&mut paper.scale, 1.0..=64.0)
                            .logarithmic(true)
                            .custom_formatter(move |v, _| format!("{:.0}%", v * percent))
                            .custom_parser(move |s| {
                                s.trim()
                                    .trim_end_matches('%')
                                    .trim()
                                    .parse::<f64>()
                                    .ok()
                                    .map(|p| p / percent)
                            }),
                    )
                    .on_hover_text(
                        "How large the picture is drawn: at 100% one of its pixels covers one \
                         canvas pixel",
                    );
                } else {
                    crate::workspace::labeled_slider(
                        ui,
                        "Grain size",
                        egui::Slider::new(&mut paper.scale, 1.0..=64.0)
                            .logarithmic(true)
                            .suffix(" px"),
                    );
                }
                crate::workspace::labeled_slider(
                    ui,
                    "Absorbency",
                    egui::Slider::new(&mut paper.absorbency, 0.0..=1.0),
                )
                .on_hover_text(
                    "Absorbent paper draws paint into its valleys, so strokes cover more evenly",
                );
                if matches!(paper.pattern, Pattern::Weave | Pattern::Fibers) {
                    crate::workspace::labeled_slider(
                        ui,
                        "Direction",
                        egui::Slider::new(&mut paper.direction, -90.0..=90.0)
                            .suffix("°")
                            .integer(),
                    );
                }
                let paper = *paper;
                let presets = &mut self.presets;
                if crate::presets::save_as(
                    ui,
                    &mut self.preset_name,
                    crate::presets::Kind::Paper,
                    true,
                    "Keep this paper to choose again: in the Paper button, here and in New canvas",
                    |name| presets.keep_paper(name, paper),
                ) {
                    saved = true;
                }
            }
            ui.small(
                "Paper changes how brushes lay paint down from now on; paint already on the \
                 canvas stays as it is. Each brush's Paper texture setting (Brush settings › \
                 Texture) says how much it feels the paper. The paper is saved with the project.",
            );
            crate::dialogs::dialog_buttons(ui, |ui| {
                apply = ui
                    .add(crate::workspace::primary_button(ui, "Apply"))
                    .clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if let Some(name) = delete {
            self.delete_paper_preset(&name);
        }
        if choose {
            self.choose_paper_picture();
        }
        if let Some(graph) = from_graph {
            self.open_texture_editor(crate::texture_editor::Target::Paper, graph);
        }
        if saved {
            self.status = "Saved the paper preset".into();
        }
        if apply {
            self.preset_name = None;
            let paper = self.paper_form.take().and_then(|form| form.paper);
            self.dispatch_document_edit(
                crate::document_edits::Edit::Paper(paper),
                "Paper changed",
                "The canvas already has this paper",
            );
        } else if cancel || response.should_close() {
            self.paper_form = None;
            self.preset_name = None;
        }
    }
}

/// `DUDEL_PAPER_SHEET=out.png cargo test paper_sheet -- --ignored` draws a
/// soft and a firm stroke on smooth canvas and on every built-in paper.
#[cfg(test)]
#[test]
#[ignore = "writes a picture for review"]
fn paper_sheet() {
    let Ok(path) = std::env::var("DUDEL_PAPER_SHEET") else {
        return;
    };
    let papers: Vec<Option<Paper>> = std::iter::once(None)
        .chain(Paper::presets().into_iter().map(|(_, p)| Some(p)))
        .collect();
    let [w, h] = PREVIEW;
    let mut sheet = Vec::with_capacity(w * h * 4 * papers.len());
    for paper in &papers {
        sheet.extend(preview_image(*paper).as_raw());
    }
    image::save_buffer(
        path,
        &sheet,
        w as u32,
        (h * papers.len()) as u32,
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
}
