//! App side of `blend_brush`: the parts that need the window, the app state or
//! app-only modules. The engine part is `dudel_core::blend_brush`, re-exported
//! here so `crate::blend_brush::…` paths keep working.
pub(crate) use dudel_core::blend_brush::*;

impl crate::Dudel {
    /// Screenshot scene: a checkerboard warped by each Liquify mode (a push
    /// wave, a twirl, a pinch and a swell), with the Liquify preset and its
    /// Warp choice in the tool panel.
    pub(crate) fn liquify_capture_fixture(&mut self) {
        self.tool_panel_override = Some(true);
        self.select_tool(crate::tools::Tool::Brush);
        let Some(index) = self.brushes.iter().position(|b| b.name == "Liquify") else {
            return;
        };
        self.brush = self.brushes[index].clone();
        self.selected_brush = index;
        let (width, height) = (self.doc.width, self.doc.height);
        let colors = [
            [236, 112, 84],
            [250, 214, 120],
            [86, 170, 150],
            [70, 104, 180],
        ];
        {
            let mut writer = self.doc.layers[self.doc.active].pixels.writer();
            for y in 0..height {
                for x in 0..width {
                    let c = colors[(x / 40 + 2 * (y / 40)) % colors.len()];
                    writer
                        .rgba_mut(y * width + x)
                        .copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
        let (w, h) = (width as f32, height as f32);
        let size = w.min(h) * 0.22;
        let circles = |cx: f32, cy: f32| -> Vec<[f32; 2]> {
            (0..=180)
                .map(|i| {
                    let a = i as f32 / 180.0 * std::f32::consts::TAU * 4.0;
                    [cx + a.cos() * size * 0.08, cy + a.sin() * size * 0.08]
                })
                .collect()
        };
        let wave: Vec<[f32; 2]> = (0..=120)
            .map(|i| {
                let t = i as f32 / 120.0;
                [
                    w * (0.12 + 0.76 * t),
                    h * 0.25 + (t * std::f32::consts::TAU).sin() * h * 0.06,
                ]
            })
            .collect();
        let strokes = [
            (crate::brush::Warp::Push, wave),
            (crate::brush::Warp::TwirlRight, circles(w * 0.25, h * 0.68)),
            (crate::brush::Warp::Pinch, circles(w * 0.5, h * 0.68)),
            (crate::brush::Warp::Swell, circles(w * 0.75, h * 0.68)),
        ];
        for (warp, points) in strokes {
            let mut brush = self.brush.clone();
            brush.warp = warp;
            brush.size = size;
            let settings = crate::stroke_buffer::Settings {
                target: crate::paint_target::Target::Raster,
                brush,
                color: [0, 0, 0],
                secondary: [0, 0, 0],
                erase: false,
                layer: self.doc.active,
                symmetry: Default::default(),
            };
            let mut stroke = crate::stroke::Stroke::default();
            let mut buffer = crate::stroke_buffer::StrokeBuffer::default();
            let last = points.len() - 1;
            for (i, [x, y]) in points.into_iter().enumerate() {
                let sample = crate::stroke::Sample {
                    x,
                    y,
                    pressure: 0.9,
                    pressure_known: true,
                    ..Default::default()
                };
                let dabs = if i == last {
                    stroke.finish(sample, &settings.brush)
                } else {
                    stroke.sample(sample, &settings.brush)
                };
                for dab in dabs {
                    buffer.paint(&mut self.doc, dab, &settings);
                }
            }
            buffer.finish_tail(&mut self.doc, &settings);
        }
        self.brush.warp = crate::brush::Warp::TwirlRight;
        self.changed();
    }

    /// Screenshot scene: color bands with a smudge wave and a blur stroke
    /// across them, and the Smudge preset in the tool panel.
    pub(crate) fn smudge_capture_fixture(&mut self) {
        self.tool_panel_override = Some(true);
        self.select_tool(crate::tools::Tool::Brush);
        if let Some(index) = self.brushes.iter().position(|b| b.name == "Smudge") {
            self.brush = self.brushes[index].clone();
            self.selected_brush = index;
        }
        let (width, height) = (self.doc.width, self.doc.height);
        let bands = [[226, 94, 62], [246, 196, 70], [70, 150, 120], [60, 92, 170]];
        {
            let mut writer = self.doc.layers[self.doc.active].pixels.writer();
            for y in 0..height {
                for x in 0..width {
                    let c = bands[x / 48 % bands.len()];
                    writer
                        .rgba_mut(y * width + x)
                        .copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
        let run =
            |doc: &mut crate::document::Document, brush: crate::brush::Brush, y: f32, wave: f32| {
                let settings = crate::stroke_buffer::Settings {
                    target: crate::paint_target::Target::Raster,
                    brush,
                    color: [0, 0, 0],
                    secondary: [0, 0, 0],
                    erase: false,
                    layer: doc.active,
                    symmetry: Default::default(),
                };
                let mut stroke = crate::stroke::Stroke::default();
                let mut buffer = crate::stroke_buffer::StrokeBuffer::default();
                let steps = 120;
                for i in 0..=steps {
                    let t = i as f32 / steps as f32;
                    let sample = crate::stroke::Sample {
                        x: width as f32 * (0.08 + 0.84 * t),
                        y: y + (t * std::f32::consts::TAU * 1.5).sin() * wave,
                        pressure: 0.9,
                        pressure_known: true,
                        ..Default::default()
                    };
                    let dabs = if i == steps {
                        stroke.finish(sample, &settings.brush)
                    } else {
                        stroke.sample(sample, &settings.brush)
                    };
                    for dab in dabs {
                        buffer.paint(doc, dab, &settings);
                    }
                }
            };
        let smudge = self.brush.clone();
        run(
            &mut self.doc,
            smudge,
            height as f32 * 0.3,
            height as f32 * 0.08,
        );
        if let Some(blur) = self.brushes.iter().find(|b| b.name == "Blur").cloned() {
            run(&mut self.doc, blur, height as f32 * 0.7, 0.0);
        }
        self.changed();
    }
}
