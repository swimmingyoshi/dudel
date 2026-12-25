//! Composition guides: rule of thirds, golden ratio, golden spiral,
//! diagonals and center lines drawn over the canvas. They are only a way of
//! looking: never part of the artwork, an export or the preview window.

use crate::{Dudel, egui, view::View};
use serde::{Deserialize, Serialize};

/// The lines a guide draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Thirds,
    GoldenRatio,
    GoldenSpiral,
    Diagonals,
    Center,
}
impl Kind {
    pub(crate) const ALL: [Self; 5] = [
        Self::Thirds,
        Self::GoldenRatio,
        Self::GoldenSpiral,
        Self::Diagonals,
        Self::Center,
    ];
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Thirds => "Rule of thirds",
            Self::GoldenRatio => "Golden ratio",
            Self::GoldenSpiral => "Golden spiral",
            Self::Diagonals => "Diagonals",
            Self::Center => "Center",
        }
    }
}

/// The composition guide's settings, kept between sessions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guide {
    pub shown: bool,
    pub kind: Kind,
    /// Which corner the spiral winds into: 0 to 3, a quarter turn each.
    pub turn: u8,
    pub opacity: f32,
    /// Show the custom grid instead of `kind`. Kept apart from it so that
    /// older versions can still read the preferences.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub grid: bool,
    /// The custom grid's columns and rows.
    #[serde(skip_serializing_if = "is_usual_grid")]
    pub grid_size: [u8; 2],
}

/// Most columns or rows of the custom grid.
const MAX_GRID: u8 = 12;
const USUAL_GRID: [u8; 2] = [4, 4];

fn is_usual_grid(size: &[u8; 2]) -> bool {
    *size == USUAL_GRID
}

impl Guide {
    pub(crate) fn name(&self) -> &'static str {
        if self.grid {
            "Custom grid"
        } else {
            self.kind.name()
        }
    }
}
impl Default for Guide {
    fn default() -> Self {
        Self {
            shown: false,
            kind: Kind::Thirds,
            turn: 0,
            opacity: 0.7,
            grid: false,
            grid_size: USUAL_GRID,
        }
    }
}

const PHI: f32 = 1.618_034;

/// The guide's lines in document pixels, each a polyline.
pub(crate) fn lines(guide: &Guide, [width, height]: [f32; 2]) -> Vec<Vec<[f32; 2]>> {
    let (w, h) = (width, height);
    let across = |f: f32| vec![[w * f, 0.0], [w * f, h]];
    let down = |f: f32| vec![[0.0, h * f], [w, h * f]];
    if guide.grid {
        let [columns, rows] = guide.grid_size.map(|n| n.clamp(1, MAX_GRID));
        let share = |n: u8, of: u8| f32::from(n) / f32::from(of);
        return (1..columns)
            .map(|n| across(share(n, columns)))
            .chain((1..rows).map(|n| down(share(n, rows))))
            .collect();
    }
    match guide.kind {
        Kind::Thirds => vec![
            across(1.0 / 3.0),
            across(2.0 / 3.0),
            down(1.0 / 3.0),
            down(2.0 / 3.0),
        ],
        Kind::GoldenRatio => {
            let small = 1.0 - 1.0 / PHI;
            vec![
                across(small),
                across(1.0 / PHI),
                down(small),
                down(1.0 / PHI),
            ]
        }
        Kind::Center => vec![across(0.5), down(0.5)],
        Kind::Diagonals => {
            let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
            let mut out = vec![vec![corners[0], corners[2]], vec![corners[1], corners[3]]];
            // From each other corner, the line meeting a diagonal square on.
            for (a, b, others) in [
                (corners[0], corners[2], [corners[1], corners[3]]),
                (corners[1], corners[3], [corners[0], corners[2]]),
            ] {
                let d = [b[0] - a[0], b[1] - a[1]];
                let length = d[0] * d[0] + d[1] * d[1];
                for c in others {
                    let t = ((c[0] - a[0]) * d[0] + (c[1] - a[1]) * d[1]) / length.max(1e-6);
                    out.push(vec![c, [a[0] + d[0] * t, a[1] + d[1] * t]]);
                }
            }
            out
        }
        Kind::GoldenSpiral => spiral(guide.turn, [w, h]),
    }
}

/// A golden spiral and its squares, stretched to the canvas and turned to
/// wind into the corner `turn` picks.
fn spiral(turn: u8, [w, h]: [f32; 2]) -> Vec<Vec<[f32; 2]>> {
    // Built on a PHI × 1 rectangle, then laid along the canvas's long side.
    let mut out = Vec::new();
    let mut arc = Vec::new();
    let (mut x, mut y, mut rw, mut rh) = (0.0f32, 0.0f32, PHI, 1.0f32);
    let quarter = |arc: &mut Vec<[f32; 2]>, c: [f32; 2], r: f32, from: f32| {
        for i in 0..=40 {
            let a = from + std::f32::consts::FRAC_PI_2 * i as f32 / 40.0;
            arc.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
        }
    };
    use std::f32::consts::PI;
    for step in 0..10 {
        match step % 4 {
            // Square on the left; the rest lies to its right.
            0 => {
                let s = rh;
                out.push(vec![[x + s, y], [x + s, y + rh]]);
                quarter(&mut arc, [x + s, y + s], s, PI);
                x += s;
                rw -= s;
            }
            // Square on top; the rest lies below.
            1 => {
                let s = rw;
                out.push(vec![[x, y + s], [x + rw, y + s]]);
                quarter(&mut arc, [x, y + s], s, 1.5 * PI);
                y += s;
                rh -= s;
            }
            // Square on the right; the rest lies to its left.
            2 => {
                let s = rh;
                out.push(vec![[x + rw - s, y], [x + rw - s, y + rh]]);
                quarter(&mut arc, [x + rw - s, y], s, 0.0);
                rw -= s;
            }
            // Square at the bottom; the rest lies above.
            _ => {
                let s = rw;
                out.push(vec![[x, y + rh - s], [x + rw, y + rh - s]]);
                quarter(&mut arc, [x + rw, y + rh - s], s, 0.5 * PI);
                rh -= s;
            }
        }
    }
    out.push(arc);
    let portrait = h > w;
    let flip_x = turn & 1 == 1;
    let flip_y = turn & 2 == 2;
    for line in &mut out {
        for p in line.iter_mut() {
            // Unit coordinates: u along the long side, v across it.
            let (mut u, mut v) = (p[0] / PHI, p[1]);
            if flip_x {
                u = 1.0 - u;
            }
            if flip_y {
                v = 1.0 - v;
            }
            *p = if portrait {
                [v * w, u * h]
            } else {
                [u * w, v * h]
            };
        }
    }
    out
}

/// Draw the guide over the canvas.
pub(crate) fn paint(painter: &egui::Painter, view: &View, doc: [usize; 2], guide: &Guide) {
    if !guide.shown {
        return;
    }
    let alpha = |a: f32| (a * guide.opacity.clamp(0.05, 1.0) * 255.0).round() as u8;
    let shadow = egui::Stroke::new(3.0_f32, egui::Color32::from_black_alpha(alpha(0.75)));
    let line = egui::Stroke::new(
        1.25_f32,
        egui::Color32::from_rgba_unmultiplied(255, 214, 102, alpha(1.0)),
    );
    for points in lines(guide, [doc[0] as f32, doc[1] as f32]) {
        let points: Vec<egui::Pos2> = points
            .into_iter()
            .map(|[x, y]| view.to_screen(egui::pos2(x, y)))
            .collect();
        for stroke in [shadow, line] {
            painter.add(egui::Shape::line(points.clone(), stroke));
        }
    }
}

impl Dudel {
    /// The View menu's Composition guide submenu.
    pub(crate) fn composition_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Composition guide", |ui| {
            self.command_menu_item(ui, crate::commands::Action::CompositionGuide);
            ui.separator();
            for kind in Kind::ALL {
                if ui
                    .radio(
                        !self.composition.grid && self.composition.kind == kind,
                        kind.name(),
                    )
                    .clicked()
                {
                    self.composition.kind = kind;
                    self.composition.grid = false;
                    self.composition.shown = true;
                }
            }
            if ui.radio(self.composition.grid, "Custom grid").clicked() {
                self.composition.grid = true;
                self.composition.shown = true;
            }
            if self.composition.grid {
                let [columns, rows] = &mut self.composition.grid_size;
                ui.add(egui::Slider::new(columns, 1..=MAX_GRID).text("Columns"));
                ui.add(egui::Slider::new(rows, 1..=MAX_GRID).text("Rows"));
            }
            if !self.composition.grid
                && self.composition.kind == Kind::GoldenSpiral
                && ui
                    .button("Turn the spiral")
                    .on_hover_text("Wind the spiral into the next corner")
                    .clicked()
            {
                self.composition.turn = (self.composition.turn + 1) % 4;
                self.composition.shown = true;
            }
            ui.add(egui::Slider::new(&mut self.composition.opacity, 0.1..=1.0).text("Opacity"));
            ui.label(
                egui::RichText::new("Only the view shows it; exports never do.")
                    .small()
                    .weak(),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide(kind: Kind, turn: u8) -> Guide {
        Guide {
            shown: true,
            kind,
            turn,
            ..Default::default()
        }
    }

    #[test]
    fn grid_guides_fall_where_their_names_say() {
        let size = [300.0, 200.0];
        let xs = |kind| -> Vec<f32> {
            lines(&guide(kind, 0), size)
                .iter()
                .filter(|l| l[0][0] == l[1][0])
                .map(|l| l[0][0])
                .collect()
        };
        assert_eq!(xs(Kind::Thirds), [100.0, 200.0]);
        assert_eq!(xs(Kind::Center), [150.0]);
        let golden = xs(Kind::GoldenRatio);
        assert!((golden[0] - 114.59).abs() < 0.1 && (golden[1] - 185.41).abs() < 0.1);
        // The square-on lines from the corners meet their diagonal at right angles.
        let diagonals = lines(&guide(Kind::Diagonals, 0), size);
        assert_eq!(diagonals.len(), 6);
        let foot = diagonals[2][1];
        let along = [size[0], size[1]];
        let to = [foot[0] - diagonals[2][0][0], foot[1] - diagonals[2][0][1]];
        assert!((to[0] * along[0] + to[1] * along[1]).abs() < 1e-2);
    }

    #[test]
    fn a_custom_grid_has_its_columns_and_rows_and_older_versions_can_read_it() {
        let custom = Guide {
            grid: true,
            grid_size: [4, 2],
            ..guide(Kind::Center, 0)
        };
        let found = lines(&custom, [400.0, 200.0]);
        assert_eq!(
            found,
            [
                [[100.0, 0.0], [100.0, 200.0]],
                [[200.0, 0.0], [200.0, 200.0]],
                [[300.0, 0.0], [300.0, 200.0]],
                [[0.0, 100.0], [400.0, 100.0]],
            ]
        );
        let sized = |grid_size| {
            lines(
                &Guide {
                    grid_size,
                    ..custom
                },
                [400.0, 200.0],
            )
            .len()
        };
        assert_eq!((sized([1, 1]), sized([12, 12])), (0, 22));
        // Sizes no slider gives are brought into range.
        assert_eq!(sized([0, 255]), 11);
        // The saved kind stays one that 0.8.5 knows, and guides without a
        // grid are saved as before.
        let saved = serde_json::to_value(custom).unwrap();
        assert_eq!(saved["kind"], "Center");
        assert_eq!(serde_json::from_value::<Guide>(saved).unwrap(), custom);
        let plain = serde_json::to_string(&guide(Kind::Center, 1)).unwrap();
        assert!(!plain.contains("grid"), "{plain}");
        let old: Guide = serde_json::from_str(&plain).unwrap();
        assert_eq!(old, guide(Kind::Center, 1));
    }

    #[test]
    fn the_spiral_stays_on_the_canvas_and_turns_into_each_corner() {
        let size = [320.0, 200.0];
        let mut ends = Vec::new();
        for turn in 0..4 {
            let all = lines(&guide(Kind::GoldenSpiral, turn), size);
            for p in all.iter().flatten() {
                assert!(p[0] >= -0.01 && p[0] <= size[0] + 0.01, "{p:?}");
                assert!(p[1] >= -0.01 && p[1] <= size[1] + 0.01, "{p:?}");
            }
            let arc = all.last().unwrap();
            // The spiral starts at a corner and winds inward.
            let start = arc[0];
            assert!(
                (start[0] < 0.01 || start[0] > size[0] - 0.01)
                    && (start[1] < 0.01 || start[1] > size[1] - 0.01),
                "{start:?}"
            );
            ends.push(*arc.last().unwrap());
        }
        // Each turn winds into a different place.
        for i in 0..4 {
            for j in i + 1..4 {
                let d = (ends[i][0] - ends[j][0]).hypot(ends[i][1] - ends[j][1]);
                assert!(d > 20.0, "{ends:?}");
            }
        }
        // A portrait canvas lays the spiral along its height.
        let tall = lines(&guide(Kind::GoldenSpiral, 0), [200.0, 320.0]);
        assert!(
            tall.iter()
                .flatten()
                .all(|p| p[0] <= 200.01 && p[1] <= 320.01)
        );
    }
}
