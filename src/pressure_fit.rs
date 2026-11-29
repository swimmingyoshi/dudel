//! A pressure curve fitted to how the artist presses: from their recent
//! strokes, the light, usual and firm pressures they use become a light,
//! middle and strong response, so the whole range of a brush is within
//! reach of their hand. Offered in the Tablet input window; the result is
//! applied to the current brush or every brush, as each one's own curve.
use crate::{Dudel, egui, input::Packet};

/// Pen samples needed before a fit is offered: a few ordinary strokes.
pub const ENOUGH: usize = 150;
/// Share of each stroke's start and end left out: tapers are not the
/// artist's usual pressure.
const TAPER: f32 = 0.15;
/// Where the light, usual and firm pressures land on the curve.
const TARGETS: [f32; 3] = [0.15, 0.5, 0.9];

/// The pressures of the middle of each stroke in `packets`.
pub fn stroke_pressures<'a>(packets: impl IntoIterator<Item = &'a Packet>) -> Vec<f32> {
    let mut out = Vec::new();
    let mut stroke = Vec::new();
    let finish = |stroke: &mut Vec<f32>, out: &mut Vec<f32>| {
        let skip = (stroke.len() as f32 * TAPER) as usize;
        if stroke.len() > 2 * skip {
            out.extend_from_slice(&stroke[skip..stroke.len() - skip]);
        }
        stroke.clear();
    };
    for packet in packets {
        match packet {
            Packet::Start(s) | Packet::Move(s) if s.pressure_known => stroke.push(s.pressure),
            Packet::End(s) => {
                if s.pressure_known {
                    stroke.push(s.pressure);
                }
                finish(&mut stroke, &mut out);
            }
            Packet::Cancel => stroke.clear(),
            _ => {}
        }
    }
    finish(&mut stroke, &mut out);
    out.retain(|p| p.is_finite() && *p > 0.0);
    out
}

/// A five-point curve (as `Brush::pressure_curve`) taking the 10th, 50th
/// and 90th percentiles of `pressures` to a light, middle and strong
/// response. None with too few samples or too little spread to tell.
pub fn fit(pressures: &[f32]) -> Option<[f32; 5]> {
    if pressures.len() < ENOUGH {
        return None;
    }
    let mut sorted = pressures.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q).round() as usize].clamp(0.0, 1.0);
    let (light, usual, firm) = (at(0.1), at(0.5), at(0.9));
    if firm - light < 0.05 {
        return None;
    }
    // Through (0,0), the three, and (1,1); each kept apart from its
    // neighbours so the line rises everywhere.
    let usual = usual.clamp(light + 0.01, firm - 0.01);
    let points = [
        (0.0, 0.0),
        (light.clamp(0.01, 0.97), TARGETS[0]),
        (usual.clamp(0.02, 0.98), TARGETS[1]),
        (firm.clamp(0.03, 0.99), TARGETS[2]),
        (1.0, 1.0),
    ];
    let through = |x: f32| {
        let i = points.windows(2).position(|w| x <= w[1].0).unwrap_or(3);
        let ((x0, y0), (x1, y1)) = (points[i], points[i + 1]);
        let t = if x1 > x0 { (x - x0) / (x1 - x0) } else { 1.0 };
        y0 + (y1 - y0) * t.clamp(0.0, 1.0)
    };
    let mut curve = [0.0, through(0.25), through(0.5), through(0.75), 1.0];
    for i in 1..5 {
        curve[i] = curve[i].max(curve[i - 1]);
    }
    Some(curve)
}

/// The curve drawn small, with the artist's usual pressure marked.
fn plot(ui: &mut egui::Ui, curve: [f32; 5], pressures: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(160.0, 100.0), egui::Sense::hover());
    let plot = rect.shrink(6.0);
    let visuals = ui.visuals();
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, visuals.extreme_bg_color);
    let point = |x: f32, y: f32| {
        egui::pos2(
            plot.left() + x * plot.width(),
            plot.bottom() - y * plot.height(),
        )
    };
    // How often each pressure was used, as faint bars.
    let mut bins = [0usize; 20];
    for p in pressures {
        bins[((p * 20.0) as usize).min(19)] += 1;
    }
    let most = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
    for (i, count) in bins.iter().enumerate() {
        let x = i as f32 / 20.0;
        let h = *count as f32 / most * 0.9;
        painter.rect_filled(
            egui::Rect::from_min_max(point(x, h), point(x + 0.05, 0.0)),
            0.0,
            visuals.selection.bg_fill.gamma_multiply(0.35),
        );
    }
    let line: Vec<egui::Pos2> = (0..5).map(|i| point(i as f32 / 4.0, curve[i])).collect();
    painter.add(egui::Shape::line(
        line,
        egui::Stroke::new(2.0_f32, visuals.text_color()),
    ));
}

impl Dudel {
    /// Tablet input › Fit pressure curve.
    pub(crate) fn pressure_fit_ui(&mut self, ui: &mut egui::Ui) {
        if !self.extras.pressure_fit {
            return;
        }
        ui.separator();
        ui.strong("Pressure curve from your strokes");
        let pressures = stroke_pressures(self.input.diagnostics.recent_packets());
        let Some(curve) = fit(&pressures) else {
            ui.weak(format!(
                "Draw a few ordinary strokes on the canvas with your pen, pressing as you \
                 usually do ({} of {ENOUGH} samples so far, with some light and some firm).",
                pressures.len().min(ENOUGH)
            ));
            return;
        };
        ui.horizontal(|ui| {
            plot(ui, curve, &pressures);
            ui.vertical(|ui| {
                ui.weak("Your usual pressure lands in the middle of each brush's range; light and firm reach the ends.");
                if ui
                    .button("Apply to this brush")
                    .on_hover_text("Gives the current brush this pressure curve")
                    .clicked()
                {
                    self.brush.custom_pressure = true;
                    self.brush.pressure_curve = curve;
                    self.status = format!("Pressure curve fitted to your strokes for {}", self.brush.name);
                }
                if ui
                    .button("Apply to every brush…")
                    .on_hover_text("Gives every brush in the library this pressure curve")
                    .clicked()
                {
                    self.confirm(
                        "Pressure curve for every brush",
                        "Every brush in the library gets this pressure curve, replacing its own. \
                         Brushes made later keep theirs.",
                        "Apply",
                        move |app| {
                            for brush in app.brushes.iter_mut().chain(std::iter::once(&mut app.brush)) {
                                brush.custom_pressure = true;
                                brush.pressure_curve = curve;
                            }
                            app.status = "Pressure curve fitted to your strokes for every brush".into();
                        },
                    );
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stroke::Sample;

    fn sample(pressure: f32) -> Sample {
        Sample {
            pressure,
            pressure_known: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_light_hand_gets_a_curve_that_reaches_full_strength_early() {
        // Pressing between 0.1 and 0.4, as a light hand does.
        let pressures: Vec<f32> = (0..300).map(|i| 0.1 + 0.3 * (i as f32 / 299.0)).collect();
        let curve = fit(&pressures).unwrap();
        assert_eq!(curve[0], 0.0);
        assert_eq!(curve[4], 1.0);
        assert!(curve.windows(2).all(|w| w[0] <= w[1]), "{curve:?}");
        // At 0.25 (their usual) the brush is already at about half.
        assert!((curve[1] - 0.5).abs() < 0.1, "{curve:?}");
        let brush = crate::brush::Brush {
            custom_pressure: true,
            pressure_curve: curve,
            ..Default::default()
        };
        assert!(brush.validate().is_ok());
    }

    #[test]
    fn too_few_or_too_even_strokes_give_no_curve() {
        assert!(fit(&[0.5; 40]).is_none());
        assert!(fit(&[0.5; 400]).is_none());
    }

    #[test]
    fn stroke_tapers_are_left_out() {
        let mut packets = vec![Packet::Start(sample(0.05))];
        for _ in 0..18 {
            packets.push(Packet::Move(sample(0.6)));
        }
        packets.push(Packet::End(sample(0.02)));
        let pressures = stroke_pressures(&packets);
        assert!(pressures.iter().all(|p| *p == 0.6), "{pressures:?}");
        assert_eq!(pressures.len(), 14);
    }
}
