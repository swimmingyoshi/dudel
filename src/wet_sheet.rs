//! The wet-paint sheet: a new canvas with a few colors already washed onto
//! watercolor paper and still wet, so the first stroke mixes with them. The
//! welcome window and the command search open it. It is painted here by the
//! same engine and built-in brush the artist gets, always the same way.
use crate::{Dudel, brush::Brush, document::Document, document_actions::Action, egui, view};
use dudel_core::library::{Setup, TemplateLayer};

const SIZE: [usize; 2] = [1000, 720];
const DPI: f64 = 150.0;
/// The built-in brush the sheet is painted with and hands to the artist.
const BRUSH: &str = "Watercolor wash";
/// Strokes the paint stays wet for. Paint that dried by the clock would be
/// dry before most people had read the hint.
const STROKES: u8 = 12;
/// Drying steps already run, so the colors have started into each other.
const STEPS: usize = 2;
/// The middle of the dry strip along the bottom, where the hint is.
const HINT_Y: f32 = 630.0;
pub(crate) const HINT: [&str; 2] = [
    "This paint is still wet. Stroke through it to mix the colors.",
    "This paint is still wet. Stroke through it.",
];
pub(crate) const STATUS: &str =
    "Wet-paint sheet · stays wet for about 12 strokes, or until Canvas › Drying › Dry now";

const BLUE: [u8; 3] = [28, 86, 176];
const TEAL: [u8; 3] = [16, 142, 150];
const ROSE: [u8; 3] = [214, 52, 104];
const GOLD: [u8; 3] = [246, 178, 34];

/// One stroke of the painting: its color, brush size and pressure, and the
/// points it runs through.
type Wash = ([u8; 3], f32, f32, &'static [[f32; 2]]);

/// Washes that run into each other along their edges, then two strokes
/// pulled through them that show what a stroke through wet paint does.
const WASHES: &[Wash] = &[
    (
        BLUE,
        230.0,
        1.0,
        &[[245.0, 220.0], [215.0, 320.0], [250.0, 425.0]],
    ),
    (
        ROSE,
        230.0,
        1.0,
        &[[420.0, 205.0], [445.0, 315.0], [405.0, 435.0]],
    ),
    (
        GOLD,
        230.0,
        1.0,
        &[[595.0, 220.0], [575.0, 325.0], [615.0, 430.0]],
    ),
    (
        TEAL,
        230.0,
        1.0,
        &[[760.0, 205.0], [790.0, 315.0], [755.0, 425.0]],
    ),
    (
        GOLD,
        38.0,
        1.0,
        &[
            [150.0, 395.0],
            [285.0, 310.0],
            [400.0, 390.0],
            [495.0, 345.0],
        ],
    ),
    (
        BLUE,
        38.0,
        1.0,
        &[
            [510.0, 265.0],
            [600.0, 320.0],
            [690.0, 250.0],
            [875.0, 315.0],
        ],
    ),
];

fn wash_brush() -> Option<Brush> {
    crate::workspace::default_brushes()
        .into_iter()
        .find(|brush| brush.name == BRUSH)
}

/// Whether paint from this brush goes into wet paint and mixes there.
fn mixes(brush: &Brush) -> bool {
    brush.blend == crate::brush::Blend::Wet && brush.pigment > 0.0 && brush.wetness > 0.0
}

fn paint(doc: &mut Document, brush: &Brush, &(color, size, pressure, points): &Wash) {
    let brush = Brush {
        size,
        ..brush.clone()
    };
    let settings = crate::stroke_buffer::Settings {
        target: crate::paint_target::Target::Raster,
        brush: brush.clone(),
        color,
        secondary: color,
        erase: false,
        layer: doc.active,
        symmetry: Default::default(),
    };
    let mut stroke = crate::stroke::Stroke::default();
    let mut buffer = crate::stroke_buffer::StrokeBuffer::default();
    let last = (points.len() - 1) * 12;
    for i in 0..=last {
        let [x, y] = along(points, i as f32 / 12.0);
        let sample = crate::stroke::Sample {
            x,
            y,
            pressure,
            pressure_known: true,
            ..Default::default()
        };
        let dabs = if i == last {
            stroke.finish(sample, &brush)
        } else {
            stroke.sample(sample, &brush)
        };
        for dab in dabs {
            buffer.paint(doc, dab, &settings);
        }
    }
    buffer.finish_tail(doc, &settings);
}

/// The point at `t` (in points) on a smooth curve through `points`.
fn along(points: &[[f32; 2]], t: f32) -> [f32; 2] {
    let last = points.len() - 1;
    let i = (t.floor() as usize).min(last.saturating_sub(1));
    let f = t - i as f32;
    let at = |i: usize| points[i.min(last)];
    let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
    std::array::from_fn(|k| {
        0.5 * (2.0 * b[k]
            + (c[k] - a[k]) * f
            + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * f * f
            + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * f * f * f)
    })
}

/// The sheet as it opens: watercolor paper with the washes on it, wet.
pub(crate) fn document() -> Document {
    let mut doc = Document::new(SIZE[0], SIZE[1]);
    doc.dpi = DPI;
    Setup {
        paper: crate::paper::Paper::presets()
            .into_iter()
            .find(|(name, _)| *name == "Cold-pressed")
            .map(|(_, paper)| paper),
        drying: crate::wet::Drying::Strokes(STROKES),
        layers: vec![TemplateLayer {
            name: "Wet paint".into(),
            material: Some(crate::material::Settings::new(
                crate::material::Kind::Watercolor,
            )),
            fill: None,
        }],
    }
    .furnish(&mut doc);
    if let Some(brush) = wash_brush() {
        // Laid on more heavily and in fewer dabs than by hand, which opens
        // the sheet several times sooner.
        let brush = Brush {
            spacing: 0.25,
            flow: 0.35,
            hardness: 0.72,
            granulation: 0.4,
            ..brush
        };
        for wash in WASHES {
            paint(&mut doc, &brush, wash);
        }
        for _ in 0..STEPS {
            crate::wet::dry_step(&mut doc);
        }
    }
    doc
}

impl Dudel {
    /// Opens the sheet as New canvas opens a canvas: in its own tab, or in
    /// this one when nothing has been done in it.
    pub(crate) fn open_wet_sheet(&mut self) {
        self.open_in_tab(|app| {
            app.request_replace(Action::WetSheet);
        });
    }

    /// Once the sheet is open: the brush in hand, as a click on it in the
    /// library would put it there. The color stays the artist's own.
    pub(crate) fn set_up_wet_sheet(&mut self) {
        self.wet_sheet = true;
        // The artist may have changed or deleted the built-in brush.
        let index = self
            .brushes
            .iter()
            .position(|brush| brush.name == BRUSH && mixes(brush))
            .or_else(|| self.brushes.iter().position(mixes));
        if let Some(index) = index {
            self.select_brush_group(self.brushes[index].group());
            self.choose_brush(index);
            self.status = STATUS.into();
        } else {
            self.status = "Wet-paint sheet · to mix the colors, choose a Wet brush: \
                           Library › Add built-in brushes"
                .into();
        }
    }

    /// The sheet after a first stroke with the brush and color in hand.
    pub(crate) fn wet_sheet_stroke_capture_fixture(&mut self) {
        // Fewer dabs than by hand: a debug build has 15 seconds to be ready.
        let brush = Brush {
            spacing: 0.2,
            flow: 0.15,
            ..self.brush.clone()
        };
        let points: &[[f32; 2]] = &[
            [90.0, 480.0],
            [330.0, 230.0],
            [610.0, 470.0],
            [930.0, 200.0],
        ];
        self.history.begin_gesture_checkpoint(&self.doc);
        paint(
            &mut self.doc,
            &brush,
            &(self.color, brush.size, 0.8, points),
        );
        let steps = self.doc.drying.steps_per_stroke(self.doc.paper);
        for _ in 0..steps as usize {
            crate::wet::dry_step(&mut self.doc);
        }
        self.changed();
    }

    /// The hint on the sheet's dry strip, until something is done to it.
    pub(crate) fn paint_wet_sheet_hint(&self, painter: &egui::Painter, view: &view::View) {
        if !self.wet_sheet
            || self.modified
            || self.stroking
            || self.path.is_some()
            || self.history.can_undo()
            || self.history.can_redo()
        {
            return;
        }
        let room = (SIZE[0] as f32 - 80.0) * view.zoom;
        let size = (25.0 * view.zoom).clamp(13.0, 28.0);
        let ink = egui::Color32::from_rgb(74, 78, 92);
        let galley = HINT
            .into_iter()
            .map(|text| painter.layout_no_wrap(text.into(), egui::FontId::proportional(size), ink))
            .find(|galley| galley.size().x <= room);
        if let Some(galley) = galley {
            let middle = view.to_screen(egui::pos2(SIZE[0] as f32 / 2.0, HINT_Y));
            painter.galley(middle - galley.size() / 2.0, galley, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worked_on() -> Dudel {
        let mut app = Dudel {
            doc: Document::new(16, 16),
            brushes: crate::workspace::default_brushes(),
            ..Default::default()
        };
        app.doc.layers[0].pixels = vec![[9, 8, 7, 255]; 256].concat().into();
        app.changed();
        app.modified = true;
        app
    }

    #[test]
    fn the_sheet_opens_wet_beside_unsaved_work_and_asks_nothing_when_closed_untouched() {
        let mut app = worked_on();
        let (library, color, secondary) = (app.brushes.clone(), app.color, app.secondary);
        app.recent = vec!["kept.dudel".into()];
        app.select_tool(crate::tools::Tool::Eraser);
        app.execute_command(crate::commands::Action::WetSheet);
        // The work it was opened over is parked in its own tab.
        assert_eq!((app.tabs.len(), app.tabs.active), (2, 1));
        assert!(app.tab_title(0).1, "the first project is still unsaved");
        // Wet, on paper, on a watercolor layer, with a wet brush in hand.
        assert!(app.doc.wet.tile_count() > 150);
        assert!(app.doc.wet.at(230, 320) > 0.4);
        assert!(app.doc.paper.is_some());
        assert_eq!(app.doc.wet.layer(), Some(app.doc.layers[app.doc.active].id));
        assert!(app.tool == crate::tools::Tool::Brush && app.brush.name == BRUSH);
        assert_eq!(app.status, STATUS);
        // Nothing else of the artist's changed.
        assert!(app.brushes == library);
        assert!((app.color, app.secondary) == (color, secondary));
        assert_eq!(app.recent, [std::path::PathBuf::from("kept.dudel")]);
        // Left alone it neither dries nor counts as changed.
        let wet = app.doc.wet.at(230, 320);
        let ctx = egui::Context::default();
        for _ in 0..90 {
            let _ = ctx.run(Default::default(), |ctx| app.dry_tick(ctx));
        }
        assert_eq!(app.doc.wet.at(230, 320), wet);
        assert!(app.wet_sheet && !app.modified && !app.history.can_undo());
        app.close_tab(1);
        assert!(
            app.unsaved_action.is_none(),
            "an untouched sheet asked to be saved"
        );
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.doc.layers[0].pixels.rgba(0), [9, 8, 7, 255]);
        assert!(app.modified && !app.wet_sheet && app.doc.wet.is_empty());
    }

    #[test]
    fn at_the_tab_limit_the_sheet_asks_first_and_cancel_changes_nothing() {
        let mut app = worked_on();
        app.tabs.max = 1;
        let brush = app.brush.clone();
        app.open_wet_sheet();
        assert!(app.unsaved_action.is_some());
        app.answer_unsaved(crate::document_actions::UnsavedChoice::Cancel);
        assert_eq!(app.doc.layers[0].pixels.rgba(0), [9, 8, 7, 255]);
        assert!(app.modified && app.brush == brush && app.doc.wet.is_empty());
        app.open_wet_sheet();
        app.answer_unsaved(crate::document_actions::UnsavedChoice::Discard);
        assert!(app.wet_sheet && !app.doc.wet.is_empty());
        // Any project opened in its place is not the sheet.
        app.apply_action(Action::New(8, 8, 72.0));
        assert!(!app.wet_sheet);
    }

    #[test]
    fn the_sheet_picks_a_brush_that_mixes_whatever_the_library_holds() {
        let mut app = worked_on();
        for brush in &mut app.brushes {
            if brush.name == BRUSH {
                brush.blend = Default::default();
            }
        }
        app.apply_action(Action::WetSheet);
        assert_eq!(app.brush.name, "Watercolor round");
        app.brushes.retain(|brush| !mixes(brush));
        let library = app.brushes.clone();
        app.choose_brush(0);
        app.apply_action(Action::WetSheet);
        assert!(app.brushes == library && app.brush == library[0]);
        assert!(app.status.contains("Add built-in brushes"));
    }

    #[test]
    fn a_first_stroke_mixes_with_the_wet_paint_and_the_sheet_is_always_the_same() {
        let sheet = document();
        assert!(sheet.composite() == document().composite());
        let brush = wash_brush().unwrap();
        let stroke = (BLUE, brush.size, 0.8, &[[520.0, 400.0], [660.0, 400.0]][..]);
        // The same stroke on the gold while wet, and once it is dry.
        let at = |mut doc: Document| {
            paint(&mut doc, &brush, &stroke);
            doc.layers[0].pixels.rgba(400 * SIZE[0] + 590)
        };
        let gold = sheet.layers[0].pixels.rgba(400 * SIZE[0] + 590);
        let wet = at(sheet.clone());
        let mut blank = sheet;
        blank.layers[0].pixels = Document::new(SIZE[0], SIZE[1]).layers[0].pixels.clone();
        blank.wet.clear();
        let alone = at(blank);
        // Yellow and blue make green, which neither has alone.
        let green = |[r, g, b, _]: [u8; 4]| i32::from(g) - i32::from(r.max(b));
        assert!(
            green(wet) > green(gold) && green(wet) > green(alone),
            "gold {gold:?}, blue alone {alone:?}, mixed {wet:?}"
        );
    }

    /// `DUDEL_WET_SHEET=out.png cargo test --profile fast --bin dudel -- --ignored
    /// play_sheet --nocapture` saves the sheet and prints how long it takes.
    #[test]
    #[ignore = "writes a picture and prints timings for review"]
    fn play_sheet() {
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let doc = document();
            println!(
                "{:.1} ms, {} wet tiles",
                start.elapsed().as_secs_f64() * 1000.0,
                doc.wet.tile_count()
            );
        }
        let Ok(path) = std::env::var("DUDEL_WET_SHEET") else {
            return;
        };
        let doc = document();
        let [w, h] = SIZE.map(|v| v as u32);
        image::save_buffer(
            path,
            &doc.composite(),
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
