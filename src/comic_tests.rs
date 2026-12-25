//! Comic and flats gestures through real pen packets and pointer events.
use crate::{Dudel, egui, input::Packet, stroke::Sample};

struct Window {
    ctx: egui::Context,
    app: Dudel,
    time: f64,
}

impl Window {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            app: Dudel::default(),
            time: 0.0,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>, packets: &[Packet]) {
        self.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let _ = self.ctx.run(input, |ctx| {
            crate::workspace::theme(ctx);
            let tool = self.app.tool;
            self.app.workspace(ctx);
            self.app.canvas_after_tool_change(ctx, packets, tool);
            self.app.panels_window(ctx);
        });
    }

    fn pen(&self, at: [f32; 2]) -> Sample {
        let view = self.app.view(self.app.canvas_area);
        let at = view.to_screen(egui::pos2(at[0], at[1]));
        Sample {
            x: at.x,
            y: at.y,
            ..Default::default()
        }
    }

    fn finish(&mut self) {
        crate::workflow_tests::finish_jobs(&mut self.app);
        self.app.flush_render_queue();
    }
}

#[test]
fn a_pen_drag_with_the_fill_tool_merges_flats() {
    let mut w = Window::new();
    w.app.doc = crate::document::Document::new(200, 100);
    let halves: Vec<u8> = (0..200 * 100)
        .flat_map(|i| {
            if i % 200 < 100 {
                [200, 40, 40, 255]
            } else {
                [40, 40, 200, 255]
            }
        })
        .collect();
    w.app.doc.layers[0].pixels = halves.clone().into();
    w.app.doc.layers[0].name = "Flats".into();
    w.app.select_tool(crate::tools::Tool::Fill);
    for _ in 0..4 {
        w.frame(vec![], &[]);
    }
    let [from, to] = [w.pen([20.5, 50.5]), w.pen([180.5, 50.5])];
    w.frame(vec![], &[Packet::Start(from)]);
    w.finish();
    assert!(w.app.flat_drag.is_some(), "the press waits for its end");
    assert!(w.app.doc.layers[0].pixels == halves);
    w.frame(vec![], &[Packet::Move(to)]);
    w.frame(vec![], &[Packet::End(to)]);
    w.finish();
    assert_eq!(
        w.app.doc.layers[0].pixels.rgba(50 * 200 + 180),
        [200, 40, 40, 255],
        "{}",
        w.app.status
    );
    w.app.undo();
    w.finish();
    assert!(w.app.doc.layers[0].pixels == halves);
    // A drag the pen loses does nothing, and the next press starts afresh.
    w.frame(
        vec![],
        &[Packet::Start(from), Packet::Move(to), Packet::Cancel],
    );
    w.finish();
    assert!(w.app.flat_drag.is_none());
    assert!(w.app.doc.layers[0].pixels == halves);
}

#[test]
fn dragging_a_gaps_end_in_the_preview_slants_it() {
    use dudel_core::panels::Gutter;
    let mut w = Window::new();
    w.app.doc = crate::document::Document::new(1000, 1400);
    w.app.open_panels_dialog();
    for _ in 0..4 {
        w.frame(vec![], &[]);
    }
    let canvas = [1000, 1400];
    let page = w
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("panels preview")))
        .expect("the preview says where it is");
    let layout = |w: &Window| w.app.panels_dialog.layout.clone().unwrap();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let drag = |w: &mut Window, gutter, t: f64, by: egui::Vec2| {
        let lines = layout(w).gap_lines(canvas);
        let [a, b] = lines.into_iter().find(|g| g.0 == gutter).unwrap().1;
        let at = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let scale = page.width() / 1000.0;
        let from = page.min + egui::vec2(at[0] as f32, at[1] as f32) * scale;
        w.frame(vec![egui::Event::PointerMoved(from)], &[]);
        w.frame(vec![button(from, true)], &[]);
        for step in 1..=4 {
            let to = from + by * (step as f32 / 4.0);
            w.frame(vec![egui::Event::PointerMoved(to)], &[]);
        }
        w.frame(vec![button(from + by, false)], &[]);
        w.frame(vec![], &[]);
    };
    // The right end of the first gap between rows, down 26 of 260 points:
    // 100 pixels over the 880 between the margins.
    drag(&mut w, Gutter::Rows(0), 0.95, egui::vec2(0.0, 26.0));
    let slant = layout(&w).slant(Gutter::Rows(0));
    let scale = f64::from(page.width() / 1000.0);
    let expected = (26.0 / scale / 880.0).atan().to_degrees();
    assert!((slant - expected).abs() < 0.2, "{slant} {expected}");
    assert_eq!(w.app.panels_dialog.chosen, Some(Gutter::Rows(0)));
    // The top end of a gap between panels, to the right.
    let gap = Gutter::Panels { row: 2, after: 0 };
    drag(&mut w, gap, 0.1, egui::vec2(20.0, 0.0));
    assert!(layout(&w).slant(gap) > 5.0);
    // A gap's middle moves it without changing how it leans.
    let before = layout(&w);
    drag(&mut w, gap, 0.5, egui::vec2(-15.0, 0.0));
    let after = layout(&w);
    assert_eq!(after.slant(gap), before.slant(gap));
    assert!(after.panel_shares(2)[0] < before.panel_shares(2)[0]);
    // Dragged back level, it is straight again.
    drag(&mut w, Gutter::Rows(0), 0.95, egui::vec2(0.0, -26.0));
    assert_eq!(layout(&w).slant(Gutter::Rows(0)), 0.0);
}
