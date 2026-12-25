//! Application workflows through actual egui hit testing and public app actions.
use crate::{Dudel, egui};

struct Workspace {
    modifiers: egui::Modifiers,
    ctx: egui::Context,
    app: Dudel,
    output: egui::FullOutput,
    time: f64,
    size: [f32; 2],
    viewport: egui::ViewportInfo,
}

#[test]
fn batch_layer_ui_toggles_selection_applies_one_edit_and_clears_to_active() {
    for size in [[1280., 800.], [960., 640.]] {
        let mut w = Workspace::sized(size);
        for _ in 0..2 {
            w.app.doc.add_layer();
        }
        for (i, layer) in w.app.doc.layers.iter_mut().enumerate() {
            layer.name = format!("Batch ink {i}");
        }
        w.app.inspector_override = Some(true);
        w.settle();
        w.click(w.text("Batch ink 2"));
        w.modifiers = egui::Modifiers::CTRL;
        w.click(w.text("Batch ink 1"));
        w.modifiers = Default::default();
        w.settle();
        assert!(w.app.multiple_layers());
        w.text("2 selected");
        w.click(w.text("Batch"));
        w.click(w.text("Hide selected"));
        assert!(!w.app.doc.layers[1].visible && !w.app.doc.layers[2].visible);
        assert!(w.app.doc.layers[0].visible);
        w.app.undo();
        finish_jobs(&mut w.app);
        assert!(w.app.doc.layers.iter().all(|l| l.visible));
        assert!(!w.app.history.can_undo());
        w.settle();
        w.click(w.text("Only active"));
        assert!(!w.app.multiple_layers());
    }
}

#[test]
fn shortcut_capture_rejects_clipboard_and_clears_previous_candidate() {
    use crate::{commands::Action, shortcuts::Chord};
    let mut w = Workspace::sized([640., 400.]);
    w.app.shortcut_editor.capture = Some(Action::NewLayer);
    w.app.shortcut_editor.candidate = Some(Chord::new(egui::Key::F2, Default::default()));
    let before = w.app.doc.clone();
    w.settle();
    w.frame(vec![egui::Event::Paste("clipboard text".into())]);
    w.settle();
    assert!(w.app.shortcut_editor.candidate.is_none());
    w.text("Clipboard shortcuts keep their standard behavior");
    w.click(w.text("Apply shortcut"));
    assert!(w.app.shortcut_editor.capture.is_some());
    w.key(egui::Key::Escape, Default::default());
    w.settle();
    assert!(crate::document::same_snapshot(&before, &w.app.doc));
}

#[test]
fn shortcut_search_respects_text_focus_and_new_canvas_owns_its_frame() {
    use crate::{commands::Action, shortcuts::Chord, tools::Tool};
    let mut w = Workspace::new();
    w.app.shortcuts = w
        .app
        .shortcuts
        .changed(
            Action::Search,
            Some(vec![Chord::new(egui::Key::J, Default::default())]),
        )
        .unwrap()
        .changed(
            Action::New,
            Some(vec![Chord::new(egui::Key::F2, Default::default())]),
        )
        .unwrap();
    w.app.settings_open = true;
    w.app.settings_section = crate::settings_ui::page::SHORTCUTS;
    w.settle();
    w.click(w.text("Find a command or shortcut"));
    assert!(w.ctx.wants_keyboard_input());
    w.key(egui::Key::J, Default::default());
    w.frame(vec![egui::Event::Text("j".into())]);
    assert!(!w.app.command_search.open);
    assert_eq!(w.app.shortcut_editor.filter, "j");
    w.app.settings_open = false;
    w.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    w.settle();
    w.key(egui::Key::N, egui::Modifiers::CTRL);
    assert!(!w.app.new_canvas);
    w.frame(
        [egui::Key::E, egui::Key::F2, egui::Key::Tab]
            .into_iter()
            .map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            })
            .collect(),
    );
    assert!(w.app.new_canvas);
    assert!(w.app.tool == Tool::Brush);
}

#[test]
fn shortcut_queued_selection_and_shifted_zoom_are_dispatched() {
    let mut w = Workspace::new();
    w.key(egui::Key::A, egui::Modifiers::CTRL);
    w.key(egui::Key::D, egui::Modifiers::CTRL);
    finish_jobs(&mut w.app);
    assert!(w.app.doc.selection.is_none() && w.app.doc.selection_mask.is_none());
    w.app.undo();
    finish_jobs(&mut w.app);
    assert!(w.app.doc.selection.is_some());
    let zoom = w.app.zoom;
    w.key(
        egui::Key::Plus,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    );
    assert!(w.app.zoom > zoom);
}

#[test]
fn shortcut_editor_captures_conflicts_without_executing_then_rebinds_and_resets() {
    use crate::{commands::Action, shortcuts::Chord};
    let mut w = Workspace::sized([960., 640.]);
    w.app.settings_open = true;
    w.app.settings_section = crate::settings_ui::page::SHORTCUTS;
    w.app.shortcut_editor.filter = "New raster".into();
    w.settle();
    let default = w.app.shortcuts.label(Action::NewLayer);
    w.click(w.text(&default));
    w.settle();
    w.text("Assign shortcut");
    let before = w.app.doc.clone();
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.settle();
    w.text("Ctrl+Z is already assigned to Undo");
    assert!(crate::document::same_snapshot(&before, &w.app.doc));
    assert_eq!(w.app.shortcuts.label(Action::NewLayer), default);
    w.key(egui::Key::L, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    w.settle();
    w.click(w.text("Apply shortcut"));
    assert!(w.app.shortcut_editor.capture.is_none());
    assert_eq!(
        w.app.shortcuts.effective(Action::NewLayer),
        vec![Chord::new(
            egui::Key::L,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT
        )]
    );
    w.app.settings_open = false;
    w.settle();
    w.key(egui::Key::N, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    assert_eq!(w.app.doc.layers.len(), 1, "The old binding no longer runs");
    w.key(egui::Key::L, egui::Modifiers::CTRL);
    assert_eq!(w.app.doc.layers.len(), 1, "Modifiers match exactly");
    w.key(egui::Key::L, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    finish_jobs(&mut w.app);
    assert_eq!(w.app.doc.layers.len(), 2);
    w.click(w.text("Layer"));
    w.settle();
    w.text("Ctrl+Shift+L");
    w.key(egui::Key::Escape, Default::default());
    w.app.settings_open = true;
    w.settle();
    w.click(w.text("Default"));
    assert_eq!(w.app.shortcuts.label(Action::NewLayer), default);
}

#[test]
fn the_layer_menu_merges_visible_layers_and_flattens() {
    let mut w = Workspace::new();
    for _ in 0..3 {
        w.app.new_layer();
    }
    finish_jobs(&mut w.app);
    w.app.doc.layers[1].visible = false;
    w.settle();
    w.click(w.text("Layer"));
    w.settle();
    w.click(w.text("Merge"));
    w.settle();
    w.click(w.text("Merge visible layers"));
    finish_jobs(&mut w.app);
    assert_eq!(w.app.doc.layers.len(), 2, "the hidden layer stays");
    assert!(!w.app.doc.layers[0].visible);
    w.app.undo();
    finish_jobs(&mut w.app);
    assert_eq!(w.app.doc.layers.len(), 4);
    w.settle();
    w.click(w.text("Layer"));
    w.settle();
    w.click(w.text("Merge"));
    w.settle();
    w.click(w.text("Flatten image"));
    finish_jobs(&mut w.app);
    assert_eq!(w.app.doc.layers.len(), 1);
    assert!(w.app.status.contains("1 hidden layer was left out"));
    assert!(
        w.app
            .command_disabled(crate::commands::Action::Flatten)
            .is_some()
    );
}

#[test]
fn shortcut_custom_tool_taps_holds_and_capture_escape_preserve_canvas_state() {
    use crate::{commands::Action, shortcuts::Chord, tools::Tool};
    let mut w = Workspace::new();
    w.app.shortcuts = w
        .app
        .shortcuts
        .changed(
            Action::Tool(Tool::Eraser),
            Some(vec![Chord::new(egui::Key::F2, egui::Modifiers::NONE)]),
        )
        .unwrap();
    w.key(egui::Key::E, Default::default());
    assert!(w.app.tool == Tool::Brush);
    w.key(egui::Key::F2, Default::default());
    assert!(w.app.tool == Tool::Eraser);
    w.app.select_tool(Tool::Brush);
    let event = |pressed| egui::Event::Key {
        key: egui::Key::F2,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    w.frame(vec![event(true)]);
    assert!(w.app.tool == Tool::Eraser);
    w.time += 0.8;
    w.frame(vec![event(false)]);
    assert!(w.app.tool == Tool::Brush);
    w.frame(vec![event(true)]);
    w.app.shortcut_editor.capture = Some(Action::NewLayer);
    w.frame(vec![event(false)]);
    assert!(!w.ctx.input(|i| i.key_down(egui::Key::F2)));
    w.key(egui::Key::Escape, Default::default());
    w.key(egui::Key::F2, Default::default());
    assert!(
        w.app.tool == Tool::Eraser,
        "Capture must not leave a tool key stuck"
    );
    w.app.select_all();
    finish_jobs(&mut w.app);
    let before = w.app.doc.clone();
    w.app.shortcut_editor.capture = Some(Action::NewLayer);
    w.settle();
    let at = w.app.canvas_area.center();
    let sample = crate::stroke::Sample {
        x: at.x,
        y: at.y,
        pressure: 1.0,
        ..Default::default()
    };
    w.frame_packets(
        vec![],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    w.key(egui::Key::Tab, egui::Modifiers::CTRL);
    w.key(egui::Key::Escape, Default::default());
    assert!(w.app.shortcut_editor.capture.is_none());
    assert!(crate::document::same_snapshot(&before, &w.app.doc));
}

#[test]
fn shortcut_custom_search_and_panel_bindings_replace_defaults() {
    use crate::{commands::Action, shortcuts::Chord};
    let mut w = Workspace::new();
    w.app.shortcuts = w
        .app
        .shortcuts
        .changed(
            Action::Search,
            Some(vec![Chord::new(egui::Key::F3, egui::Modifiers::NONE)]),
        )
        .unwrap()
        .changed(
            Action::Panels,
            Some(vec![Chord::new(egui::Key::F4, egui::Modifiers::NONE)]),
        )
        .unwrap();
    let panels = w.app.show_panels;
    w.key(egui::Key::Tab, Default::default());
    assert_eq!(w.app.show_panels, panels);
    w.key(egui::Key::F4, Default::default());
    assert_eq!(w.app.show_panels, !panels);
    w.key(egui::Key::K, egui::Modifiers::CTRL);
    assert!(!w.app.command_search.open);
    w.key(egui::Key::F3, Default::default());
    assert!(w.app.command_search.open);
    w.key(egui::Key::Escape, Default::default());
}

#[test]
fn ux_command_search_runs_actions_and_preserves_selection_on_escape() {
    for size in [[1280., 800.], [640., 400.]] {
        let mut w = Workspace::sized(size);
        w.app.select_all();
        finish_jobs(&mut w.app);
        w.key(egui::Key::K, egui::Modifiers::CTRL);
        w.settle();
        assert!(w.app.command_search.open);
        let before = w.app.doc.clone();
        let at = w.app.canvas_area.center();
        let sample = crate::stroke::Sample {
            x: at.x,
            y: at.y,
            pressure: 1.0,
            ..Default::default()
        };
        w.frame_packets(
            vec![],
            &[
                crate::input::Packet::Start(sample),
                crate::input::Packet::End(sample),
            ],
        );
        finish_jobs(&mut w.app);
        assert!(
            crate::document::same_snapshot(&before, &w.app.doc),
            "Command search blocks pen packets"
        );
        w.frame(vec![egui::Event::Text("new raster".into())]);
        w.settle();
        w.text("New raster layer");
        w.key(egui::Key::Enter, Default::default());
        finish_jobs(&mut w.app);
        assert!(!w.app.command_search.open);
        assert_eq!(w.app.doc.layers.len(), 2);
        w.app.undo();
        finish_jobs(&mut w.app);
        assert_eq!(w.app.doc.layers.len(), 1);
        w.key(egui::Key::P, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
        w.settle();
        assert!(w.app.command_search.open);
        w.frame(vec![egui::Event::Text("no such command".into())]);
        w.settle();
        w.text("No matching commands. Try a tool name or action.");
        w.key(egui::Key::Escape, Default::default());
        assert!(!w.app.command_search.open);
        assert!(
            w.app.doc.selection.is_some(),
            "Escape closes search, not the selection"
        );
        w.settle();
        assert!(!w.ctx.wants_keyboard_input());
    }
}

#[test]
fn ux_command_search_keyboard_navigation_and_disabled_actions() {
    let mut w = Workspace::new();
    w.key(egui::Key::K, egui::Modifiers::CTRL);
    w.settle();
    w.frame(vec![egui::Event::Text("undo".into())]);
    w.settle();
    w.key(egui::Key::Enter, Default::default());
    assert!(w.app.command_search.open);
    assert!(w.ctx.wants_keyboard_input());
    w.text("Nothing to undo");
    w.key(egui::Key::Escape, Default::default());
    w.key(egui::Key::K, egui::Modifiers::CTRL);
    w.settle();
    w.frame(vec![egui::Event::Text("mirror".into())]);
    w.settle();
    w.key(egui::Key::ArrowDown, Default::default());
    w.key(egui::Key::ArrowUp, Default::default());
    w.key(egui::Key::Enter, Default::default());
    assert!(w.app.mirror, "First mirror result flips only the view");
    assert!(!w.app.history.can_undo());
}

#[test]
fn ux_layer_filter_finds_collapsed_children_and_reveals_active() {
    for size in [[1280., 800.], [640., 400.]] {
        let mut w = Workspace::sized(size);
        w.app.inspector_override = Some(true);
        w.app.tool_panel_override = Some(false);
        w.app.doc.layers[0].name = "Blue ink".into();
        w.app.doc.group_active().unwrap();
        w.app.doc.layers[1].name = "Sketch folder".into();
        w.app.doc.layers[1].collapsed = true;
        w.app.doc.active = 0;
        let original = w.app.doc.clone();
        w.app.layer_navigation.query = "INK blue".into();
        w.settle();
        w.text("Blue ink");
        assert!(crate::document::same_snapshot(&w.app.doc, &original));
        w.app.layer_navigation.kind = crate::layer_navigation::Kind::Vector;
        w.settle();
        w.text("No matching layers");
        assert_eq!(w.app.doc.active, 0);
        w.click(w.text("Reveal"));
        finish_jobs(&mut w.app);
        w.settle();
        assert!(!w.app.layer_navigation.active());
        assert!(!w.app.doc.layers[1].collapsed);
        assert_eq!(w.app.doc.active, 0);
        w.text("Blue ink");
        w.click(w.text("Types"));
        w.click(w.text("Compact rows"));
        w.key(egui::Key::Escape, Default::default());
        w.settle();
        assert!(w.app.layer_navigation.compact);
        w.text("Blue ink");
    }
}

#[test]
fn ux_target_feedback_unlocks_and_deselects_through_undoable_actions() {
    for size in [[1280., 800.], [640., 400.]] {
        let mut w = Workspace::sized(size);
        w.app.doc.layers[0].locked = true;
        w.settle();
        w.text("Layer locked");
        w.click(w.text("Unlock layer"));
        finish_jobs(&mut w.app);
        assert!(!w.app.doc.layers[0].locked);
        w.app.undo();
        finish_jobs(&mut w.app);
        assert!(w.app.doc.layers[0].locked);
        w.app.select_all();
        finish_jobs(&mut w.app);
        w.settle();
        w.click(w.text("Deselect"));
        finish_jobs(&mut w.app);
        assert!(w.app.doc.selection.is_none());
    }
}

#[test]
fn layer_effects_window_adds_toggles_and_undoes_effects() {
    let mut w = Workspace::sized([1280., 800.]);
    w.app.inspector_override = Some(true);
    w.settle();
    w.app.effects_window_open = true;
    w.settle();
    let height = |w: &Workspace| {
        w.ctx
            .memory(|m| m.area_rect(egui::Id::new("Layer Effects")))
            .unwrap()
            .height()
    };
    let empty = height(&w);
    w.click(w.text("Add effect"));
    w.settle();
    w.click(w.text("Drop Shadow"));
    w.settle();
    // The window grows to show the new effect's settings.
    assert!(height(&w) > empty + 100.0, "{} -> {}", empty, height(&w));
    let active = w.app.doc.active;
    assert_eq!(w.app.doc.layers[active].effects.len(), 1);
    assert!(w.app.effects_edit.is_none(), "a click commits at once");
    assert!(w.app.history.can_undo());
    // The effect's checkbox switches it off without removing it.
    w.click(w.text("Drop Shadow"));
    w.settle();
    assert!(!w.app.doc.layers[active].effects[0].enabled);
    w.app.undo();
    finish_jobs(&mut w.app);
    assert!(w.app.doc.layers[active].effects[0].enabled);
    w.app.undo();
    finish_jobs(&mut w.app);
    assert!(w.app.doc.layers[active].effects.is_empty());
    w.settle();
}

#[test]
fn mask_view_shows_the_targeted_mask_in_grays() {
    let mut app = Dudel {
        doc: crate::document::Document::new(3, 1),
        ..Default::default()
    };
    app.doc.version = 2;
    let mut coverage = crate::layer_mask::Mask::new(3, 1, 255).unwrap();
    coverage.writer().set(1, 0, 0);
    coverage.writer().set(2, 0, 128);
    let mask = crate::layer_mask::LayerMask {
        id: crate::document::LayerId::new(),
        enabled: true,
        linked: true,
        coverage,
    };
    let id = mask.id;
    app.doc.layers[0].mask = Some(mask);
    assert!(app.mask_view_document().is_none());
    app.select_paint_target(0, Some(id));
    assert!(app.mask_view_document().is_none(), "view is off");
    app.mask_view = true;
    let view = app.mask_view_document().unwrap();
    let pixels = view.composite_transparent();
    assert_eq!(
        pixels,
        vec![255, 255, 255, 255, 0, 0, 0, 255, 128, 128, 128, 255]
    );
    // Targeting the artwork again shows the artwork.
    app.select_paint_target(0, None);
    assert!(app.mask_view_document().is_none());
}

#[test]
fn guides_reopen_after_override_with_mouse_and_same_frame_taps() {
    for size in [[1280., 800.], [640., 400.]] {
        let mut w = Workspace::sized(size);
        w.app.inspector_override = Some(true);
        w.app.tool_panel_override = Some(false);
        w.settle();
        for tap in [false, true, false] {
            let at = w.text("Guides");
            if tap {
                w.frame(vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ]);
                w.settle();
            } else {
                w.click(at);
            }
            w.click(w.text("Layer symmetry override"));
            w.key(egui::Key::Escape, Default::default());
            w.settle();
        }
    }
}

#[test]
fn selection_transform_button_clears_previous_mirror_mode() {
    for sidebar in [true, false] {
        let mut w = Workspace::sized([1280., 800.]);
        w.app.tool_panel_override = Some(sidebar);
        w.app.doc.selection = Some(crate::selection::Selection {
            left: 8,
            top: 8,
            right: 24,
            bottom: 24,
        });
        w.app.affine_settings.mirror = Some(crate::affine::Mirror {
            center: [16., 16.],
            angle_degrees: 0.,
        });
        w.app.select_tool(crate::tools::Tool::Select);
        w.settle();
        w.click(w.text("Transform selection…"));
        assert!(w.app.affine_preview.is_some());
        assert!(w.app.affine_settings.mirror.is_none());
    }
}

#[test]
fn extension_panel_opens_and_runs_its_command_through_ui() {
    let mut w = Workspace::sized([1280., 800.]);
    w.app.extensions.push(crate::extensions::Installed {
        package: serde_json::from_str(include_str!("../plugins/example-studio-kit.dudelplugin"))
            .unwrap(),
        enabled: true,
    });
    w.app.extension_manager = true;
    w.settle();
    w.click(w.text("Studio kit…"));
    assert!(w.app.extension_panels.contains("dudel-studio-kit/drawing"));
    w.click(w.text("New layer"));
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.layers.len(), 2);
}

#[test]
fn mirrored_pair_is_reachable_from_selection_and_transform_toolbar() {
    for sidebar in [true, false] {
        let mut w = Workspace::sized([1280., 800.]);
        w.app.inspector_override = Some(false);
        w.app.tool_panel_override = Some(sidebar);
        w.app.doc = crate::document::Document::new(64, 32);
        w.app.doc.selection = Some(crate::selection::Selection {
            left: 8,
            top: 10,
            right: 14,
            bottom: 16,
        });
        w.app.select_tool(crate::tools::Tool::Select);
        w.settle();
        if sidebar {
            w.click(w.text("Transform mirrored pair…"));
        } else {
            w.key(egui::Key::T, egui::Modifiers::CTRL);
            w.click(w.text("Mirror"));
            w.click(w.text("Mirror pair"));
        }
        assert!(w.app.affine_preview.is_some());
        assert_eq!(w.app.affine_settings.mirror.unwrap().center, [32., 16.]);
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        w.settle();
        if w.app.affine_preview.is_some() {
            w.key(egui::Key::Escape, egui::Modifiers::NONE);
        }
        assert!(w.app.affine_preview.is_none());
        assert!(!w.app.history.can_undo());
    }
}

#[test]
fn transform_properties_scroll_above_color_in_short_windows() {
    fn check(shape: &egui::Shape, clip: egui::Rect, bottom: f32) {
        match shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("Drag inside to move") => {
                let visible = text
                    .galley
                    .rect
                    .translate(text.pos.to_vec2())
                    .intersect(clip);
                assert!(
                    !visible.is_positive() || visible.bottom() < bottom,
                    "Transform help overlaps Color: {visible:?}"
                );
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    check(shape, clip, bottom);
                }
            }
            _ => {}
        }
    }
    for size in [[1280.0, 800.0], [640.0, 400.0], [480.0, 320.0]] {
        let mut w = Workspace::sized(size);
        w.app.inspector_override = Some(false);
        w.app.tool_panel_override = Some(true);
        w.app.doc = crate::document::Document::new(8, 8);
        w.app.select_tool(crate::tools::Tool::Move);
        w.app.start_affine_preview();
        w.settle();
        for scroll in [false, true] {
            let bottom = w.text("COLOR").y;
            if scroll {
                w.frame(vec![
                    egui::Event::PointerMoved(egui::pos2(150.0, bottom - 30.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -2000.0),
                        modifiers: Default::default(),
                    },
                ]);
                w.settle();
            }
            for shape in &w.output.shapes {
                check(&shape.shape, shape.clip_rect, bottom);
            }
        }
        // The fixed toolbar still supplies Apply/Cancel even when properties scroll.
        w.text("Cancel");
        w.key(egui::Key::Escape, Default::default());
        assert!(w.app.affine_preview.is_none());
    }
}

#[test]
fn fill_edge_controls_remain_reachable_without_a_sidebar_in_small_windows() {
    for size in [[1280.0, 800.0], [640.0, 400.0], [480.0, 320.0]] {
        let mut w = Workspace::sized(size);
        w.app.select_tool(crate::tools::Tool::Fill);
        w.app.tool_panel_override = Some(false);
        w.app.inspector_override = Some(false);
        w.settle();
        assert!(w.app.fill_options.fill_edges);
        w.click(w.text("Fill options"));
        w.settle();
        w.click(w.text("Fill to edges"));
        assert!(!w.app.fill_options.fill_edges);
        w.text("Close gaps (px)");
        w.text("Expand (px)");
        w.key(egui::Key::Escape, Default::default());
        w.app.tool_panel_override = Some(true);
        w.settle();
        let color_top = w.text("COLOR").y;
        // Too short for both, the settings and color are tabs.
        if size[1] < 640.0 {
            let tab = w.text("TOOL SETTINGS");
            assert!((tab.y - color_top).abs() < 1.0);
            w.text("FILL");
            w.click(w.text("COLOR"));
            w.settle();
            assert!(w.app.tool_panel_color);
            w.click(tab);
            w.settle();
            w.text("FILL");
            continue;
        }
        fn check(shape: &egui::Shape, clip: egui::Rect, bottom: f32) {
            match shape {
                egui::Shape::Text(text)
                    if [
                        "Reference",
                        "Tolerance",
                        "Fill to edges",
                        "Close gaps (px)",
                        "Expand (px)",
                    ]
                    .contains(&text.galley.text()) =>
                {
                    let visible = text
                        .galley
                        .rect
                        .translate(text.pos.to_vec2())
                        .intersect(clip);
                    assert!(
                        !visible.is_positive() || visible.bottom() < bottom,
                        "Fill settings overlap Color: {visible:?}"
                    );
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        check(shape, clip, bottom);
                    }
                }
                _ => {}
            }
        }
        for shape in &w.output.shapes {
            check(&shape.shape, shape.clip_rect, color_top);
        }
    }
}

#[test]
fn layer_badges_edit_local_and_global_symmetry_without_changing_artwork() {
    use crate::symmetry::{Mode, Symmetry};
    let mut w = Workspace::sized([1280.0, 950.0]);
    w.app.inspector_override = Some(true);
    w.app.tool_panel_override = Some(false);
    w.app.layers_height = Some(600.0);
    let id = w.app.doc.layers[0].id;
    w.app.symmetry.mode = Mode::LeftRight;
    w.app.layer_symmetry.insert(
        id,
        Symmetry {
            mode: Mode::Radial,
            ..Default::default()
        },
    );
    w.app.push_ruler(crate::rulers::Ruler::Line {
        a: [10.0, 20.0],
        b: [80.0, 40.0],
    });
    *w.app.ruler_owners.last_mut().unwrap() = Some(id);
    let pixels = w.app.doc.layers[0].pixels.clone();
    w.settle();
    let badge = egui::Id::new(("layer symmetry", id));
    w.click(w.ctx.read_response(badge).unwrap().rect.center());
    w.click(w.text("Top / bottom"));
    assert_eq!(w.app.layer_symmetry[&id].mode, Mode::TopBottom);
    assert_eq!(w.app.symmetry.mode, Mode::LeftRight);
    w.key(egui::Key::Escape, Default::default());
    w.settle();
    w.click(w.text("Global"));
    w.click(w.text("Four-way"));
    assert_eq!(w.app.symmetry.mode, Mode::FourWay);
    assert_eq!(w.app.layer_symmetry[&id].mode, Mode::TopBottom);
    w.key(egui::Key::Escape, Default::default());
    w.settle();
    w.click(w.ctx.read_response(badge).unwrap().rect.center());
    w.click(w.text("Layer symmetry override"));
    assert!(!w.app.layer_symmetry.contains_key(&id));
    assert_eq!(w.app.active_symmetry().mode, Mode::FourWay);
    w.click(w.text("Disable symmetry on this layer"));
    assert_eq!(w.app.active_symmetry().mode, Mode::Off);
    assert!(
        w.ctx.read_response(badge).is_some(),
        "disabled override stays identifiable"
    );
    w.key(egui::Key::Escape, Default::default());
    w.settle();
    let guide_badge = egui::Id::new(("layer guides", id));
    w.click(w.ctx.read_response(guide_badge).unwrap().rect.center());
    w.click(w.text("Layer only"));
    assert_eq!(w.app.ruler_owner(0), None);
    assert_eq!(w.app.doc.layers[0].pixels, pixels);
    assert!(
        !w.app.history.can_undo(),
        "guide edits do not create artwork undo steps"
    );
}

#[test]
fn status_message_and_controls_fit_narrow_and_wide_windows() {
    fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => out.push((
                text.galley.text().to_owned(),
                text.galley.rect.translate(text.pos.to_vec2()),
            )),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    texts(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut w = Workspace::sized([1280.0, 640.0]);
    w.app.inspector_override = Some(false);
    w.app.tool_panel_override = Some(false);
    w.app.pressure_seen = true;
    w.app.pressure = Some(1.0);
    w.app.zoom = 8.75;
    w.app.rotation = (-179.0_f32).to_radians();
    let message = "Status with a deliberately long message that must remain accessible without pushing controls outside the window";
    for width in [1920.0, 1280.0, 1100.0, 1099.0, 800.0, 640.0, 480.0] {
        w.size[0] = width;
        w.app.status = message.into();
        w.settle();
        let at = w.text(message);
        let mut labels = Vec::new();
        for shape in &w.output.shapes {
            texts(&shape.shape, &mut labels);
        }
        let screen =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 640.0)).expand(1.0);
        for (label, rect) in labels
            .iter()
            .filter(|(_, rect)| rect.center().y >= at.y - 12.0)
        {
            assert!(
                screen.contains_rect(*rect),
                "Bottom bar {label} at {rect:?} exceeds {screen:?}"
            );
        }
        assert!(
            labels
                .iter()
                .any(|(label, rect)| label.ends_with('°') && rect.center().y >= at.y - 12.0),
            "rotation control missing"
        );
    }
    // Existing extended-distance presets remain readable until the user edits.
    w.app.brush.stabilizer_mode = crate::brush::StabilizerMode::Rope;
    w.app.brush.rope_distance = Some(350.0);
    let _ = w.ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| w.app.rope_distance_ui(ui));
    });
    assert_eq!(w.app.brush.rope_distance, Some(350.0));
}

#[test]
fn reference_board_drag_into_artwork_folder_and_select_individual_images() {
    let mut w = Workspace::sized([1280.0, 950.0]);
    w.app.doc = crate::document::Document::new(32, 32);
    w.app.doc.group_active().unwrap();
    w.app.doc.layers[1].name = "Reference folder".into();
    w.app.inspector_override = Some(true);
    w.app.tool_panel_override = Some(false);
    w.app.layers_height = Some(600.0);
    let image = || crate::reference_layers::Image {
        width: 4,
        height: 4,
        rgba: [90, 120, 180, 255].repeat(16),
    };
    w.app.insert_reference("Hair references".into(), image());
    let id = w.app.reference_layers.active.unwrap();
    w.app
        .insert_reference_image(id, "Boots".into(), image())
        .unwrap();
    w.app.arrange_reference_images(id);
    w.settle();
    let source = w
        .ctx
        .read_response(egui::Id::new(("reference row", id)))
        .unwrap()
        .rect;
    let from = egui::pos2(source.left() + 75.0, source.center().y);
    let target = w.text("Reference folder") + egui::vec2(0.0, 10.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
    w.frame(vec![egui::Event::PointerMoved(
        from + egui::vec2(10.0, 0.0),
    )]);
    w.frame(vec![egui::Event::PointerMoved(target)]);
    w.frame(vec![button(target, false)]);
    w.settle();
    assert_eq!(
        w.app.reference_layers.layers[0]
            .position
            .as_ref()
            .unwrap()
            .depth,
        1
    );
    let thumb = w
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("reference image button", id, 0usize))))
        .unwrap();
    w.click(thumb.center());
    assert_eq!(
        w.app.reference_layers.active_image, 0,
        "primary thumbnail {thumb:?}"
    );
    let thumb = w
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("reference image button", id, 1usize))))
        .unwrap();
    w.click(thumb.center());
    assert_eq!(w.app.reference_layers.active_image, 1);
    w.app.doc.layers[1].collapsed = true;
    w.settle();
    assert!(
        w.ctx
            .read_response(egui::Id::new(("reference row", id)))
            .is_none()
    );
    assert_eq!(w.app.reference_layers.active, Some(id));
}

#[test]
fn a_selected_reference_gives_its_color_to_alt_click_and_is_deleted_by_button_or_key() {
    let mut w = Workspace::sized([1280.0, 950.0]);
    w.app.doc = crate::document::Document::new(32, 32);
    w.app.inspector_override = Some(true);
    w.app.add_reference_image_layer(
        "Pose".into(),
        crate::reference_layers::Image {
            width: 4,
            height: 4,
            rgba: [90, 120, 180, 255].repeat(16),
        },
    );
    w.settle();
    let center = w.app.reference_layers.layers[0].center;
    let at = w
        .app
        .view(w.app.canvas_area)
        .to_screen(egui::pos2(center[0], center[1]));
    let sample = crate::stroke::Sample {
        x: at.x,
        y: at.y,
        ..Default::default()
    };
    w.modifiers = egui::Modifiers::ALT;
    w.frame_packets(
        vec![egui::Event::PointerMoved(at)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    w.modifiers = egui::Modifiers::NONE;
    assert_eq!(w.app.color, [90, 120, 180]);
    assert_eq!(w.app.reference_layers.layers[0].center, center);
    let trash = w
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("delete reference")))
        .expect("the delete button shows without opening any section");
    w.click(trash.center());
    assert!(w.app.reference_layers.layers.is_empty());
    w.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(w.app.reference_layers.layers.len(), 1);
    w.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert!(w.app.reference_layers.layers.is_empty());
}

impl Workspace {
    /// Alt+click on a document point, as a pen would.
    fn alt_click(&mut self, at: [f32; 2]) {
        let at = self
            .app
            .view(self.app.canvas_area)
            .to_screen(egui::pos2(at[0], at[1]));
        let sample = crate::stroke::Sample {
            x: at.x,
            y: at.y,
            ..Default::default()
        };
        self.modifiers = egui::Modifiers::ALT;
        self.frame_packets(
            vec![egui::Event::PointerMoved(at)],
            &[
                crate::input::Packet::Start(sample),
                crate::input::Packet::End(sample),
            ],
        );
        self.modifiers = egui::Modifiers::NONE;
        self.settle();
    }
}

#[test]
fn every_kind_of_layer_gives_its_color_and_is_deleted_and_restored() {
    use crate::{
        document::{Document, LayerId, same_snapshot},
        document_edits::Edit,
        tools::Tool,
    };
    // The same artwork, whether or not it shares memory.
    let same = |a: &Document, b: &Document| {
        let mut b = b.clone();
        a.layers.len() == b.layers.len()
            && a.layers.iter().zip(&mut b.layers).all(|(a, b)| {
                let equal = a.pixels == b.pixels;
                b.pixels = a.pixels.clone();
                equal
            })
            && same_snapshot(a, &b)
    };
    const BASE: [u8; 3] = [200, 40, 10];
    const OWN: [u8; 3] = [20, 90, 160];
    let solid = |c: [u8; 3]| [c[0], c[1], c[2], 255].repeat(64 * 64);
    for kind in [
        "raster",
        "vector",
        "text",
        "3D",
        "adjustment",
        "folder",
        "material",
        "masked",
        "clipped",
    ] {
        let mut w = Workspace::new();
        w.app.doc = Document::new(64, 64);
        w.app.doc.layers[0].pixels = solid(BASE).into();
        let app = &mut w.app;
        let id = LayerId::new();
        match kind {
            "vector" => app.create_vector_layer(),
            "text" => {
                let text = Box::new(crate::text_layer::TextLayer {
                    string: "Hi".into(),
                    font: crate::text_render::TEST_FONT.into(),
                    size: 20.0,
                    color: OWN,
                    align: crate::text_render::Align::Left,
                    vertical: false,
                    rightward: false,
                    letters: Default::default(),
                    format: Default::default(),
                    wrap: None,
                    box_height: None,
                    line_spacing: 1.0,
                    start: [4.0, 4.0],
                    along: [1.0, 0.0],
                    down: [0.0, 1.0],
                    csp: None,
                    spans: Vec::new(),
                    balloon: None,
                });
                app.dispatch_document_edit(Edit::NewText { id, text }, "", "");
            }
            "3D" => {
                app.dispatch_document_edit(
                    Edit::NewModel {
                        id,
                        name: "Ball".into(),
                        model: crate::model_layer::Shared(std::sync::Arc::new(
                            crate::model_layer::StoredModel::new(
                                "Ball",
                                std::sync::Arc::new(crate::mesh::sphere(8)),
                            )
                            .unwrap(),
                        )),
                        view: Default::default(),
                    },
                    "",
                    "",
                );
            }
            "adjustment" => app.create_adjustment_layer(crate::adjustment::Settings::Invert),
            "material" => app.new_material_layer(crate::material::Kind::Watercolor),
            _ => app.new_layer(),
        }
        app.flush_render_queue();
        assert_eq!(app.doc.layers.len(), 2, "{kind}: {}", app.status);
        let expected = if kind == "adjustment" {
            BASE.map(|c| 255 - c)
        } else {
            app.doc.layers[1].pixels = solid(OWN).into();
            OWN
        };
        match kind {
            "folder" => app.group_into_folder(),
            "masked" => {
                app.doc.version = 2;
                app.doc.layers[1].mask = Some(crate::layer_mask::LayerMask {
                    id: LayerId::new(),
                    enabled: true,
                    linked: true,
                    coverage: crate::layer_mask::Mask::new(64, 64, 255).unwrap(),
                })
            }
            "clipped" => app.doc.layers[1].clipped = true,
            _ => {}
        }
        app.flush_render_queue();
        app.dirty = true;
        w.settle();
        let before = w.app.doc.clone();
        for tool in [Tool::Brush, Tool::Pointer, Tool::Picker] {
            w.app.select_tool(tool);
            w.app.color = [1, 2, 3];
            w.alt_click([32.5, 32.5]);
            if kind != "material" {
                assert_eq!(w.app.color, expected, "{kind} with {}", w.app.status);
            } else {
                assert_eq!(Some(w.app.color), before.pick_color(32, 32), "{kind}");
            }
            w.app.flush_render_queue();
            assert!(same(&before, &w.app.doc), "{kind}: picking edited");
        }
        // The Delete key empties pixels, and leaves layers without their own
        // pixels as they are; either way Undo returns to the same artwork.
        w.app.select_tool(Tool::Pointer);
        w.settle();
        let steps = w.app.history_position().0;
        w.key(egui::Key::Delete, egui::Modifiers::NONE);
        w.app.flush_render_queue();
        let cleared = matches!(kind, "raster" | "material" | "masked" | "clipped");
        assert_eq!(
            !same(&before, &w.app.doc),
            cleared,
            "{kind}: {}",
            w.app.status
        );
        assert_eq!(w.app.doc.layers.len(), before.layers.len(), "{kind}");
        if w.app.history_position().0 > steps {
            w.app.undo();
            w.app.flush_render_queue();
        }
        assert!(same(&before, &w.app.doc), "{kind}: Delete key");
        w.app.delete_layer();
        w.app.flush_render_queue();
        assert_eq!(w.app.doc.layers.len(), 1, "{kind}: {}", w.app.status);
        assert_eq!(w.app.doc.pick_color(32, 32), Some(BASE), "{kind}");
        w.app.undo();
        w.app.flush_render_queue();
        assert!(same(&before, &w.app.doc), "{kind}: undone deletion");
    }
}

#[test]
fn each_reference_image_has_its_own_remove_button_and_rows_do_not_overlap() {
    let mut w = Workspace::sized([1280.0, 950.0]);
    w.app.doc = crate::document::Document::new(32, 32);
    w.app.inspector_override = Some(true);
    w.app.layers_height = Some(600.0);
    // A tall picture: its thumbnail is narrow, and its button still fits.
    let image = |width, height| crate::reference_layers::Image {
        width,
        height,
        rgba: [90, 120, 180, 255].repeat(width * height),
    };
    w.app
        .add_reference_image_layer("First".into(), image(4, 12));
    let id = w.app.reference_layers.active.unwrap();
    for (name, size) in [("Second", 5), ("Third", 6)] {
        w.app
            .insert_reference_image(id, name.into(), image(size, 12))
            .unwrap();
    }
    w.settle();
    let widths = |w: &Workspace| {
        w.app.reference_layers.layers[0]
            .placements()
            .map(|p| p.image.width)
            .collect::<Vec<_>>()
    };
    let remove = |w: &mut Workspace, image: usize| {
        let button = egui::Id::new(("remove reference image", id, image));
        let at = w.ctx.read_response(button).expect("a button").rect.center();
        w.click(at);
        w.settle();
    };
    // Removing another image leaves the selected one selected.
    assert_eq!(w.app.reference_layers.active_image, 2);
    remove(&mut w, 1);
    assert_eq!(widths(&w), [4, 6]);
    assert_eq!(w.app.reference_layers.active_image, 1);
    w.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(widths(&w), [4, 5, 6]);
    w.settle();
    remove(&mut w, 0);
    assert_eq!(widths(&w), [5, 6]);
    remove(&mut w, 1);
    assert_eq!(widths(&w), [5]);
    // The artwork row starts below the whole reference row.
    let row = w
        .ctx
        .read_response(egui::Id::new(("reference row", id)))
        .unwrap()
        .rect;
    let name = w.app.doc.layers[0].name.clone();
    let area = egui::Rect::from_min_max(
        egui::pos2(row.left(), row.top()),
        egui::pos2(row.right(), 950.0),
    );
    let below = w.text_in(&name, area);
    assert!(below.y > row.bottom() + 8.0, "{below:?} under {row:?}");
}

#[test]
fn the_layers_and_color_stay_usable_at_every_window_height() {
    use crate::ui::style::Layout;
    fn texts(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect, bool)>) {
        match shape {
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                let whole = clip.expand(1.0).contains_rect(rect);
                out.push((text.galley.text().into(), rect, whole));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, clip, out)),
            _ => {}
        }
    }
    for layout in [Layout::Classic, Layout::Slate, Layout::Atelier] {
        for height in [640.0, 680.0, 720.0, 800.0, 900.0, 1080.0] {
            for (reference, tool_panel) in [(false, false), (true, false), (true, true)] {
                let mut w = Workspace::sized([1280.0, height]);
                w.app.interface.layout = layout;
                w.app.inspector_override = Some(true);
                w.app.tool_panel_override = Some(tool_panel);
                w.app.doc = crate::document::Document::new(32, 32);
                if reference {
                    w.app.add_reference_image_layer(
                        "Pose".into(),
                        crate::reference_layers::Image {
                            width: 4,
                            height: 4,
                            rgba: [90, 120, 180, 255].repeat(16),
                        },
                    );
                }
                for _ in 0..12 {
                    w.frame(vec![]);
                }
                let case = format!("{layout:?} {height} reference {reference} tools {tool_panel}");
                let seen = |w: &Workspace| {
                    let mut all = Vec::new();
                    for shape in &w.output.shapes {
                        texts(&shape.shape, shape.clip_rect, &mut all);
                    }
                    all
                };
                // The layer list shows, wherever it is, and a row of it.
                let all = seen(&w);
                let row = if reference { "Pose" } else { "Layer 1" };
                assert!(
                    all.iter().any(|(t, _, whole)| t == row && *whole),
                    "{case}: no row"
                );
                // Where the swatches show as well, they end above the layers.
                let swatches = |all: &[(String, egui::Rect, bool)]| {
                    all.iter()
                        .find(|(t, ..)| t == "Swatches")
                        .map(|(_, rect, whole)| (*rect, *whole))
                };
                let guides = all
                    .iter()
                    .find(|(t, rect, _)| t == "Guides" && rect.left() > 640.0)
                    .unwrap_or_else(|| panic!("{case}: layer guides"))
                    .1;
                match swatches(&all) {
                    Some((rect, whole)) => {
                        assert!(whole, "{case}: swatches cut off");
                        assert!(
                            rect.left() < 640.0 || rect.bottom() < guides.top(),
                            "{case}: {rect:?} over {guides:?}"
                        );
                    }
                    // Otherwise color is a tab away.
                    None => {
                        let tab = if layout == Layout::Classic {
                            "COLOR"
                        } else {
                            "Color"
                        };
                        w.click(w.text(tab));
                        w.settle();
                        let (_, whole) =
                            swatches(&seen(&w)).unwrap_or_else(|| panic!("{case}: no color"));
                        assert!(whole, "{case}: swatches cut off in the tab");
                    }
                }
            }
        }
    }
}

#[test]
fn the_colors_in_hand_stay_in_view_however_short_the_tool_rail_is() {
    use crate::ui::style::Layout;
    for layout in [Layout::Classic, Layout::Slate, Layout::Atelier] {
        for height in [480.0, 600.0, 1000.0] {
            let mut w = Workspace::sized([1280.0, height]);
            w.app.interface.layout = layout;
            w.settle();
            let chips = |w: &Workspace| {
                w.ctx
                    .data(|d| {
                        d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::new("rail color chips"))
                    })
                    .expect("color chips")
            };
            let (rect, clip) = chips(&w);
            assert!(
                clip.contains_rect(rect),
                "{layout:?} {height}: {rect:?} in {clip:?}"
            );
            // Scrolling the tools leaves them where they are.
            let over = egui::pos2(rect.center().x, rect.top() - 60.0);
            w.frame(vec![
                egui::Event::PointerMoved(over),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -200.0),
                    modifiers: Default::default(),
                },
            ]);
            w.settle();
            assert_eq!(chips(&w).0, rect, "{layout:?} {height}");
            let colors = (w.app.color, w.app.secondary);
            w.click(rect.center());
            assert_eq!((w.app.secondary, w.app.color), colors, "{layout:?}");
        }
    }
}

#[test]
fn the_picker_takes_the_animation_frame_on_screen() {
    let mut w = Workspace::new();
    w.app.doc = crate::document::Document::new(32, 32);
    w.app.toggle_animation();
    w.app.flush_render_queue();
    w.app.new_frame();
    w.app.flush_render_queue();
    let colors = [[200, 40, 10], [20, 90, 160]];
    for (layer, c) in w.app.doc.layers.iter_mut().zip(colors) {
        layer.pixels = [c[0], c[1], c[2], 255].repeat(32 * 32).into();
    }
    w.app.dirty = true;
    for (frame, color) in colors.into_iter().enumerate() {
        w.app.doc.active = frame;
        w.settle();
        w.alt_click([16.5, 16.5]);
        assert_eq!(w.app.color, color, "frame {}", frame + 1);
    }
}

#[test]
fn window_controls_and_file_exit_preserve_unsaved_artwork() {
    for size in [[800.0, 700.0], [960.0, 640.0], [1600.0, 900.0]] {
        let mut w = Workspace::sized(size);
        for name in ["Minimize", "Maximize", "Close"] {
            let response = w
                .ctx
                .read_response(egui::Id::new(("window-control", name)))
                .unwrap();
            assert!(w.ctx.content_rect().contains_rect(response.rect));
            assert!(response.rect.left() > w.text("Help").x);
        }
        let source = w.app.doc.clone();
        w.app.modified = true;
        w.settle();
        let close = w
            .ctx
            .read_response(egui::Id::new(("window-control", "Close")))
            .unwrap()
            .rect
            .center();
        w.click(close);
        w.text("Save your painting?");
        assert!(!w.app.close_ready);
        w.click(w.text("Cancel"));
        assert!(w.app.unsaved_action.is_none());
        assert!(w.app.modified);
        w.click(w.text("File"));
        w.text("Minimize window");
        w.text("Maximize window");
        w.click(w.text("Exit"));
        w.text("Save your painting?");
        assert!(!w.app.close_ready);
        assert!(crate::document::same_snapshot(&source, &w.app.doc));
        w.click(w.text("Don't save"));
        assert!(w.app.close_ready);
    }
}

#[test]
fn window_controls_send_native_commands_without_changing_artwork() {
    let mut w = Workspace::new();
    let source = w.app.doc.clone();
    for (name, expected) in [
        ("Minimize", egui::ViewportCommand::Minimized(true)),
        ("Maximize", egui::ViewportCommand::Maximized(true)),
    ] {
        let pos = w
            .ctx
            .read_response(egui::Id::new(("window-control", name)))
            .unwrap()
            .rect
            .center();
        for pressed in [true, false] {
            w.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                },
            ]);
        }
        assert!(
            w.output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&expected)
        );
        w.settle();
    }
    let pos = egui::pos2(w.size[0] - 2.0, w.size[1] / 2.0);
    w.frame(vec![egui::Event::PointerMoved(pos)]);
    w.frame(vec![egui::Event::PointerButton {
        pos,
        pressed: true,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    }]);
    assert!(
        w.output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::BeginResize(
                egui::ResizeDirection::East
            ))
    );
    assert!(crate::document::same_snapshot(&source, &w.app.doc));
    assert!(!w.app.modified);
}

#[test]
fn window_title_moves_and_restores_and_fullscreen_disables_resize() {
    let mut w = Workspace::new();
    let pos = w
        .ctx
        .read_response(egui::Id::new("window-title-drag"))
        .unwrap()
        .rect
        .center();
    let title_rect = w
        .ctx
        .read_response(egui::Id::new("window-title-drag"))
        .unwrap()
        .rect;
    assert!(title_rect.width() > 80.0);
    assert!(title_rect.left() < w.text("Help").x + 60.0);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
    let moved = pos + egui::vec2(20.0, 0.0);
    w.frame(vec![egui::Event::PointerMoved(moved)]);
    assert!(
        w.output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::StartDrag)
    );
    w.frame(vec![pointer(moved, false)]);
    w.viewport.maximized = Some(true);
    w.settle();
    let pos = w
        .ctx
        .read_response(egui::Id::new(("window-control", "Restore")))
        .unwrap()
        .rect
        .center();
    w.frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
    w.frame(vec![pointer(pos, false)]);
    assert!(
        w.output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::Maximized(false))
    );
    let pos = w
        .ctx
        .read_response(egui::Id::new("window-title-drag"))
        .unwrap()
        .rect
        .center();
    // Start a distinct click sequence after the restore-button interaction.
    w.time += 1.0;
    for _ in 0..2 {
        w.frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
        w.frame(vec![pointer(pos, false)]);
    }
    assert!(
        w.output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::Maximized(false))
    );
    w.viewport.fullscreen = Some(true);
    w.viewport.maximized = Some(false);
    w.settle();
    assert!(
        !w.ctx
            .read_response(egui::Id::new(("window-control", "Maximize")))
            .unwrap()
            .enabled()
    );
    let pos = egui::pos2(w.size[0] - 2.0, w.size[1] / 2.0);
    w.frame(vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
    assert!(
        !w.output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::BeginResize(_)))
    );
    assert!(!w.app.modified);
}

#[test]
fn compact_brush_pages_keep_common_controls_and_color_visible() {
    fn fully_visible(w: &Workspace, label: &str) -> bool {
        fn found(shape: &egui::Shape, clip: egui::Rect, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => clip
                    .expand(0.5)
                    .contains_rect(text.galley.rect.translate(text.pos.to_vec2())),
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| found(s, clip, label)),
                _ => false,
            }
        }
        w.output
            .shapes
            .iter()
            .any(|s| found(&s.shape, s.clip_rect, label))
    }
    for size in [[1280.0, 800.0], [1600.0, 900.0]] {
        let mut w = Workspace::sized(size);
        w.app.tool_panel_override = Some(true);
        w.app.inspector_override = Some(true);
        w.app.sidebar_widths[0] = Some(260.0);
        w.settle();
        let art = w.app.doc.clone();
        for label in [
            "Size",
            "Opacity",
            "Stabilizer",
            "Paint & pressure",
            "Swatches",
            "Studio",
        ] {
            let _ = w.text(label);
        }
        for label in ["Size", "Opacity", "Stabilizer", "Paint & pressure"] {
            assert!(fully_visible(&w, label), "{label} is clipped at {size:?}");
        }
        w.click(w.text("Paint & pressure"));
        w.settle();
        // Advanced delivery controls remain reachable in the settings scroller
        // without displacing the color section below it.
        let bottom = w.text("COLOR").y;
        w.frame(vec![
            egui::Event::PointerMoved(egui::pos2(150.0, bottom - 30.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -1000.0),
                modifiers: Default::default(),
            },
        ]);
        w.settle();
        for label in ["Flow", "Hardness", "Pressure", "Swatches"] {
            assert!(
                fully_visible(&w, label),
                "{label} is unreachable at {size:?}"
            );
        }
        w.click(w.text("Tip"));
        let _ = w.text("Aspect");
        w.click(w.text("Texture"));
        let _ = w.text("Amount");
        w.click(w.text("Advanced"));
        let _ = w.text("Pen pressure");
        w.click(w.text("Basic"));
        let _ = w.text("Flow");
        w.click(w.text("Swatches"));
        let _ = w.text("+ Save color");
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(crate::document::same_snapshot(&art, &w.app.doc));
        assert!(!w.app.modified);
    }
}

#[test]
fn keyboard_enters_actual_workspace_controls_and_opens_a_menu() {
    let mut w = Workspace::new();
    assert!(w.ctx.memory(|m| m.focused()).is_none());
    let panels = w.app.show_panels;
    w.key(egui::Key::F6, egui::Modifiers::NONE);
    let first = w
        .ctx
        .memory(|m| m.focused())
        .expect("F6 enters control focus");
    let response = w.ctx.read_response(first).unwrap();
    assert!(response.rect.contains(w.text("File")));
    w.key(egui::Key::Tab, egui::Modifiers::NONE);
    assert_ne!(w.ctx.memory(|m| m.focused()), Some(first));
    w.key(egui::Key::Tab, egui::Modifiers::SHIFT);
    assert_eq!(w.ctx.memory(|m| m.focused()), Some(first));
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    let _ = w.text("New canvas…");
    assert_eq!(w.app.show_panels, panels);
    assert!(!w.app.modified);
}

#[test]
fn about_shows_license_and_source_without_changing_artwork() {
    let mut w = Workspace::new();
    let source = w.app.doc.clone();
    let revision = w.app.revision;
    w.click(w.text("Help"));
    w.click(w.text("About Dudel"));
    assert!(w.app.about_window);
    w.text("License: GPL-3.0-only");
    w.text("Source and build instructions");
    assert!(crate::document::same_snapshot(&source, &w.app.doc));
    assert_eq!(w.app.revision, revision);
}

#[test]
fn dragging_tool_settings_closed_and_clicking_a_tool_reopens_them_at_their_width() {
    let mut w = Workspace::sized([1600.0, 900.0]);
    w.app.tool_panel_override = Some(true);
    w.settle();
    let panel = |w: &Workspace, id: &str| {
        egui::containers::panel::PanelState::load(&w.ctx, egui::Id::new(id)).map(|s| s.rect)
    };
    let before = panel(&w, "tool property").expect("tool settings are shown");
    let doc = w.app.doc.clone();
    let drag = |w: &mut Workspace, from: egui::Pos2, to: egui::Pos2| {
        let button = |pressed, pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        w.frame(vec![egui::Event::PointerMoved(from)]);
        w.frame(vec![button(true, from)]);
        for step in 1..=6 {
            let at = from + (to - from) * (step as f32 / 6.0);
            w.frame(vec![egui::Event::PointerMoved(at)]);
        }
        w.frame(vec![button(false, to)]);
        w.settle();
    };
    // A small drag only resizes; dragging far past the minimum closes it.
    let edge = egui::pos2(before.right(), before.center().y);
    drag(&mut w, edge, edge - egui::vec2(10.0, 0.0));
    assert_eq!(w.app.tool_panel_override, Some(true));
    let resized = w.app.sidebar_widths[0];
    drag(
        &mut w,
        egui::pos2(before.left() + resized.unwrap(), edge.y),
        egui::pos2(before.left() + 8.0, edge.y),
    );
    assert_eq!(w.app.tool_panel_override, Some(false));
    assert!(!w.app.tool_panel_visible(&w.ctx));
    assert_eq!(w.app.sidebar_widths[0], resized);
    // Clicking a tool in the rail opens the settings again at that width.
    let rail = panel(&w, "tools").unwrap();
    w.click(egui::pos2(rail.center().x, rail.top() + 22.0));
    assert_eq!(w.app.tool_panel_override, Some(true));
    let reopened = panel(&w, "tool property").unwrap();
    assert!((reopened.width() - resized.unwrap()).abs() < 1.5);
    assert_eq!(w.app.doc.composite(), doc.composite());
}

#[test]
fn laptop_color_area_resizes_past_the_old_limit_persists_and_resets() {
    let mut w = Workspace::sized([1280.0, 720.0]);
    w.app.tool_panel_override = Some(true);
    w.settle();
    let area = |w: &Workspace| {
        egui::containers::panel::PanelState::load(&w.ctx, egui::Id::new("color area"))
            .unwrap()
            .rect
    };
    let before = area(&w);
    let handle = egui::pos2(before.center().x, before.top() + 5.0);
    let button = |pressed, pos| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(handle)]);
    w.frame(vec![button(true, handle)]);
    for step in 1..=8 {
        w.frame(vec![egui::Event::PointerMoved(
            handle - egui::vec2(0.0, 30.0 * step as f32),
        )]);
    }
    w.frame(vec![button(false, handle - egui::vec2(0.0, 240.0))]);
    w.settle();
    let grown = area(&w);
    // The old layout capped color at total - 330 (about 270 px here).
    assert!(grown.height() > 300.0, "color area {}", grown.height());
    assert!(grown.height() > before.height() + 100.0);
    let height = w.app.color_height;
    let prefs = serde_json::from_str(&w.app.encode_preferences().unwrap()).unwrap();
    let mut restored = crate::Dudel::default();
    restored.apply_preferences(prefs);
    assert_eq!(restored.color_height, height);
    // Double-clicking the handle returns to the automatic size.
    let handle = egui::pos2(grown.center().x, grown.top() + 5.0);
    w.click(handle);
    w.frame(vec![
        egui::Event::PointerMoved(handle),
        button(true, handle),
        button(false, handle),
    ]);
    w.settle();
    assert_eq!(w.app.color_height, None);
    assert!((area(&w).height() - before.height()).abs() < 1.0);
}

#[test]
fn status_bar_shows_recovery_backup_only_for_unsaved_changes() {
    fn shown(w: &Workspace) -> bool {
        fn found(shape: &egui::Shape) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text().starts_with("Backup saved"),
                egui::Shape::Vec(shapes) => shapes.iter().any(found),
                _ => false,
            }
        }
        w.output.shapes.iter().any(|s| found(&s.shape))
    }
    for size in [[960.0, 700.0], [1600.0, 900.0]] {
        let mut w = Workspace::sized(size);
        assert!(!shown(&w));
        w.app.modified = true;
        w.app.recovery_saved = Some(std::time::Instant::now());
        w.settle();
        w.text("Backup saved just now");
        // A saved project has nothing to recover.
        w.app.modified = false;
        w.settle();
        assert!(!shown(&w), "{size:?}");
        // Retiring the snapshot (save, replace) clears the cue.
        w.app.modified = true;
        w.app.clear_recovery_snapshot();
        w.settle();
        assert!(!shown(&w), "{size:?}");
        assert_eq!(w.app.recovery_saved, None);
    }
}

#[test]
fn save_progress_stays_inside_the_status_bar_without_resizing_it_or_the_canvas() {
    for size in [[960.0, 700.0], [1280.0, 720.0], [1920.0, 1080.0]] {
        let mut w = Workspace::sized(size);
        let status = |w: &Workspace| {
            egui::containers::panel::PanelState::load(&w.ctx, egui::Id::new("status"))
                .unwrap()
                .rect
        };
        let (bar, canvas) = (status(&w), w.app.canvas_area);
        w.app.queued_save = Some(crate::save_jobs::QueuedSave {
            ticket: 0,
            path: "progress.dudel".into(),
            canceled: false,
        });
        w.settle();
        w.text("Waiting for preceding artwork…");
        w.text("Cancel save");
        assert_eq!(status(&w), bar, "{size:?}: status bar moved while saving");
        assert_eq!(
            w.app.canvas_area, canvas,
            "{size:?}: canvas resized while saving"
        );
        w.app.queued_save = None;
        w.settle();
        assert_eq!(status(&w), bar, "{size:?}: status bar moved after saving");
        assert_eq!(
            w.app.canvas_area, canvas,
            "{size:?}: canvas resized after saving"
        );
    }
}

#[test]
fn clicking_a_tool_shows_settings_the_automatic_layout_hid_on_a_laptop_screen() {
    // 1920x1080 at 150% Windows scaling: automatic layout hides Brush settings.
    let mut w = Workspace::sized([1280.0, 720.0]);
    assert!(w.app.tool == crate::tools::Tool::Brush);
    assert_eq!(w.app.tool_panel_override, None);
    assert!(!w.app.tool_panel_visible(&w.ctx));
    // Keyboard-style tool switches leave the panel as it is.
    w.app.select_tool(crate::tools::Tool::Eraser);
    w.settle();
    assert_eq!(w.app.tool_panel_override, None);
    assert!(!w.app.tool_panel_visible(&w.ctx));
    let doc = w.app.doc.clone();
    let rail = egui::containers::panel::PanelState::load(&w.ctx, egui::Id::new("tools"))
        .unwrap()
        .rect;
    w.click(egui::pos2(rail.center().x, rail.top() + 22.0));
    assert!(w.app.tool == crate::tools::Tool::Brush);
    assert_eq!(w.app.tool_panel_override, Some(true));
    assert!(w.app.tool_panel_visible(&w.ctx));
    assert!(
        egui::containers::panel::PanelState::load(&w.ctx, egui::Id::new("tool property")).is_some()
    );
    // The opened settings still leave most of the window for drawing.
    assert!(
        w.app.canvas_area.width() >= 1280.0 * 0.5,
        "canvas {}",
        w.app.canvas_area.width()
    );
    assert_eq!(w.app.doc.composite(), doc.composite());
}

#[test]
fn wheel_over_an_effect_blend_box_steps_it_without_scrolling_the_window() {
    use crate::blend::BlendMode;
    use crate::layer_effects::{Effect, LayerEffect};
    // A short window, so the effects list scrolls.
    let mut w = Workspace::sized([1280.0, 600.0]);
    w.app.inspector_override = Some(true);
    let active = w.app.doc.active;
    w.app.doc.layers[active].effects = ["Drop Shadow", "Outer Glow", "Stroke"]
        .into_iter()
        .map(|name| LayerEffect::new(Effect::preset(name).unwrap()))
        .collect();
    w.app.effects_window_open = true;
    w.settle();
    // The top entry (listed first) is the stroke, blend Normal; the layer's
    // own blend box elsewhere also reads Normal, so find the one in the window.
    let window = w
        .ctx
        .memory(|m| m.area_rect(egui::Id::new("Layer Effects")))
        .unwrap();
    let combo = w.text_in("Normal", window);
    let marker = w.text_in("Opacity", window);
    w.frame(vec![
        egui::Event::PointerMoved(combo),
        egui::Event::MouseWheel {
            // One notch of a mouse wheel, as Windows reports it.
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -1.0),
            modifiers: Default::default(),
        },
    ]);
    w.settle();
    finish_jobs(&mut w.app);
    let stroke = w.app.doc.layers[active].effects.last().unwrap();
    assert_eq!(stroke.effect.blend, BlendMode::Dissolve);
    assert_eq!(w.text_in("Opacity", window), marker, "the window scrolled");
}

#[test]
fn blend_modes_step_with_wheel_and_arrows_and_the_full_list_fits_without_scrolling() {
    use crate::blend::BlendMode;
    let mut w = Workspace::sized([1920.0, 1080.0]);
    let active = w.app.doc.active;
    let combo = w.text("Normal");
    let wheel = |w: &mut Workspace, notches: f32| {
        w.frame(vec![
            egui::Event::PointerMoved(combo),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, notches),
                modifiers: Default::default(),
            },
        ]);
        w.settle();
    };
    // Wheel down moves down the list one mode per notch.
    wheel(&mut w, -1.0);
    assert_eq!(w.app.doc.layers[active].blend, BlendMode::Dissolve);
    // Arrow keys step while the box is hovered; up returns.
    w.key(egui::Key::ArrowDown, Default::default());
    assert_eq!(w.app.doc.layers[active].blend, BlendMode::Darken);
    w.key(egui::Key::ArrowUp, Default::default());
    w.key(egui::Key::ArrowUp, Default::default());
    assert_eq!(w.app.doc.layers[active].blend, BlendMode::Normal);
    // Wheel up past the first mode stays there.
    wheel(&mut w, 2.0);
    assert_eq!(w.app.doc.layers[active].blend, BlendMode::Normal);
    // Notch by notch, down the whole list and back, no mode is skipped:
    // each notch is exactly one step, with nothing left over to add up.
    for (index, mode) in BlendMode::ALL.iter().enumerate().skip(1) {
        wheel(&mut w, -1.0);
        assert_eq!(w.app.doc.layers[active].blend, *mode, "down to {index}");
    }
    for (index, mode) in BlendMode::ALL.iter().enumerate().rev().skip(1) {
        wheel(&mut w, 1.0);
        assert_eq!(w.app.doc.layers[active].blend, *mode, "up to {index}");
    }
    // The open list shows every mode on screen at once.
    w.click(combo);
    for mode in BlendMode::ALL {
        let at = w.text(mode.name());
        assert!(at.y > 0.0 && at.y < 1080.0, "{} at {at:?}", mode.name());
    }
    w.click(w.text("Luminosity"));
    assert_eq!(w.app.doc.layers[active].blend, BlendMode::Luminosity);
}

#[test]
fn automatic_layout_restores_hidden_workspace_and_survives_preferences_roundtrip() {
    for size in [
        [480.0, 320.0],
        [960.0, 700.0],
        [1280.0, 800.0],
        [2560.0, 1000.0],
    ] {
        let mut w = Workspace::sized(size);
        w.app.set_layer_opacity(0, 0.5);
        w.app.finish_opacity_edit();
        w.settle();
        assert!(w.app.history.can_undo());
        let doc = w.app.doc.clone();
        let revision = w.app.revision;
        let modified = w.app.modified;
        w.app.tool_panel_override = Some(true);
        w.app.inspector_override = Some(false);
        w.app.show_panels = false;
        w.settle();
        w.click(w.text("View"));
        w.click(w.text("Automatic panel layout"));
        assert!(w.app.show_panels);
        assert!(w.app.tool_panel_override.is_none() && w.app.inspector_override.is_none());
        assert!(crate::document::same_snapshot(&doc, &w.app.doc));
        assert_eq!(w.app.revision, revision);
        assert_eq!(w.app.modified, modified);
        assert!(w.app.history.can_undo());
        assert_eq!(w.app.inspector_visible(&w.ctx), size[0] >= 1000.0);
        assert_eq!(w.app.tool_panel_visible(&w.ctx), size[0] >= 2000.0);

        let prefs = serde_json::from_str(&w.app.encode_preferences().unwrap()).unwrap();
        let mut restored = Dudel::default();
        restored.apply_preferences(prefs);
        assert!(restored.show_panels);
        assert!(restored.tool_panel_override.is_none() && restored.inspector_override.is_none());
        assert_eq!(restored.inspector_visible(&w.ctx), size[0] >= 1000.0);
        assert_eq!(restored.tool_panel_visible(&w.ctx), size[0] >= 2000.0);
        w.app.undo();
        assert_eq!(w.app.doc.layers[0].opacity, 1.0);
    }
}

#[test]
fn brush_studio_compact_creation_revert_and_sections_fit_after_viewport_resize() {
    fn assert_actions(workspace: &Workspace) {
        fn find(shape: &egui::Shape, wanted: &str, clip: egui::Rect, screen: egui::Rect) -> bool {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    assert!(
                        clip.contains_rect(rect) && screen.contains_rect(rect),
                        "Clipped studio action {wanted}: {rect:?}, clip {clip:?}, screen {screen:?}"
                    );
                    true
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| find(s, wanted, clip, screen)),
                _ => false,
            }
        }
        let screen = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(workspace.size[0], workspace.size[1]),
        );
        let state = workspace.app.brush.validate().err().unwrap_or_else(|| {
            if workspace.app.brush_preset_modified() {
                "Unsaved preset changes".into()
            } else {
                "Saved preset".into()
            }
        });
        for text in ["Save as new", "Update preset…", "Revert", state.as_str()] {
            assert!(
                workspace.output.shapes.iter().rev().any(|s| find(
                    &s.shape,
                    text,
                    s.clip_rect,
                    screen
                )),
                "Missing studio action: {text}"
            );
        }
    }
    for size in [[960.0, 700.0], [640.0, 400.0], [480.0, 320.0]] {
        let mut w = Workspace::sized(size);
        // This test is about the floating window fitting small screens.
        w.app.studio_as_tab = false;
        w.app.brush_studio = true;
        w.app.brush_studio_section = crate::brush_studio::Section::Stabilizer;
        w.app.brush.stabilization = 12.0;
        w.settle();
        assert_actions(&w);
        assert!(w.app.brush_preset_modified());
        w.click(w.text("Revert"));
        w.settle();
        assert!(!w.app.brush_preset_modified());
        w.app.brush.stabilization = 12.0;
        let before = w.app.brushes.len();
        w.settle();
        w.click(w.text("Save as new"));
        w.settle();
        assert_eq!(w.app.brushes.len(), before + 1);
        assert_eq!(w.app.brushes[w.app.selected_brush].stabilization, 12.0);
        assert!(!w.app.brush_preset_modified());
        w.size = [480.0, 320.0];
        w.settle();
        assert_actions(&w);
        w.click(w.text("Stabilizer"));
        w.settle();
        assert!(
            egui::Popup::is_any_open(&w.ctx),
            "Studio section chooser did not open at {size:?}"
        );
        let at = w.text("Stabilizer");
        w.frame(vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -320.0),
                modifiers: Default::default(),
            },
        ]);
        for _ in 0..20 {
            w.frame(vec![]);
        }
        w.click(w.text("Name and tags"));
        w.settle();
        assert_eq!(
            w.app.brush_studio_section,
            crate::brush_studio::Section::Tags
        );
        assert_actions(&w);
        w.app.brush.name.clear();
        w.settle();
        assert_actions(&w);
        let count = w.app.brushes.len();
        w.click(w.text("Save as new"));
        assert_eq!(w.app.brushes.len(), count);
        w.click(w.text("Revert"));
        w.settle();
        assert_actions(&w);
    }
}
#[test]
fn the_title_never_covers_the_menus_of_a_narrow_window() {
    use dudel_ui::style::Layout;
    fn find(shape: &egui::Shape, wanted: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == wanted => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, wanted)),
            _ => None,
        }
    }
    for width in [960.0, 1000.0, 1040.0, 1100.0, 1200.0, 1600.0] {
        let mut w = Workspace::sized([width, 700.0]);
        w.app.interface.layout = Layout::Atelier;
        w.app.modified = true;
        w.settle();
        let export = w
            .output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, "Export"))
            .expect("Export");
        let state = w
            .output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, "Unsaved changes"));
        assert!(
            state.is_none_or(|state| state.left() >= export.right()),
            "{width}: {state:?} over {export:?}"
        );
        assert!(width < 1600.0 || state.is_some(), "room for the words");
    }
}
#[test]
fn window_buttons_stay_reachable_when_the_title_bar_runs_out_of_room() {
    use dudel_ui::style::Layout;
    // The floating Close button, if it was drawn on the last frame.
    let floating = |w: &Workspace| {
        w.ctx
            .read_response(
                egui::Id::new("floating window controls").with(("window-control", "Close")),
            )
            .map(|close| close.rect)
    };
    let mut overflowed = 0;
    for layout in [
        Layout::Classic,
        Layout::Slate,
        Layout::Float,
        Layout::Atelier,
    ] {
        let mut w = Workspace::sized([1920.0, 1080.0]);
        w.app.interface.layout = layout;
        for _ in 0..8 {
            w.frame(vec![]);
        }
        assert!(
            floating(&w).is_none(),
            "{layout:?}: room for the title bar's own"
        );
        // A small window at a large interface scale: the menus fill the row.
        w.size = [700.0, 700.0];
        w.ctx.set_zoom_factor(1.6);
        for _ in 0..8 {
            w.frame(vec![]);
        }
        let fitted = w
            .ctx
            .data(|d| d.get_temp::<(u64, bool)>(egui::Id::new("window-controls-fit")))
            .is_some_and(|(_, fitted)| fitted);
        if !fitted {
            overflowed += 1;
            let rect = floating(&w).unwrap_or_else(|| panic!("{layout:?}: buttons shown"));
            assert!(
                w.ctx.content_rect().contains_rect(rect),
                "{layout:?}: {rect:?} on screen"
            );
        }
        // Minimized (0 x 0) and back: nothing breaks.
        w.size = [0.0, 0.0];
        for _ in 0..3 {
            w.frame(vec![]);
        }
        w.size = [1920.0, 1080.0];
        w.ctx.set_zoom_factor(1.0);
        for _ in 0..8 {
            w.frame(vec![]);
        }
        assert!(
            floating(&w).is_none(),
            "{layout:?}: gone once there is room"
        );
    }
    // At least one layout's title bar runs out of room here (Atelier's).
    assert!(overflowed > 0);
}

#[test]
fn minimizing_and_restoring_keeps_the_layout_and_lays_nothing_out_at_nan() {
    use dudel_ui::style::Layout;
    for layout in [
        Layout::Classic,
        Layout::Slate,
        Layout::Float,
        Layout::Atelier,
    ] {
        let mut w = Workspace::sized([1920.0, 1080.0]);
        w.app.interface.layout = layout;
        for _ in 0..12 {
            w.frame(vec![]);
        }
        let columns = |w: &Workspace| {
            w.app
                .ui_layout
                .docks
                .states
                .get(&layout)
                .map(|state| {
                    state
                        .main_surface()
                        .iter()
                        .filter_map(|node| match node {
                            egui_dock::Node::Horizontal(split)
                            | egui_dock::Node::Vertical(split) => Some(split.fraction),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let broken = |w: &Workspace| {
            w.ctx.viewport(|v| {
                v.prev_pass
                    .widgets
                    .layers()
                    .flat_map(|(_, rects)| rects.iter())
                    .filter(|r| r.rect.any_nan() || r.interact_rect.any_nan())
                    .count()
            })
        };
        let before = columns(&w);
        // Windows reports 0 x 0 while minimized.
        w.size = [0.0, 0.0];
        for _ in 0..4 {
            w.frame(vec![]);
            assert_eq!(broken(&w), 0, "{layout:?} while minimized");
        }
        w.size = [1920.0, 1080.0];
        for _ in 0..4 {
            w.frame(vec![]);
            assert_eq!(broken(&w), 0, "{layout:?} after restoring");
        }
        let after = columns(&w);
        assert_eq!(before.len(), after.len(), "{layout:?}");
        for (a, b) in before.iter().zip(&after) {
            assert!(
                (a - b).abs() < 0.002,
                "{layout:?}: {before:?} became {after:?}"
            );
        }
    }
}
impl Workspace {
    fn new() -> Self {
        Self::sized([960.0, 700.0])
    }
    fn sized(size: [f32; 2]) -> Self {
        let mut workspace = Self {
            modifiers: Default::default(),
            ctx: egui::Context::default(),
            app: Dudel::default(),
            output: Default::default(),
            time: 0.0,
            size,
            viewport: Default::default(),
        };
        workspace.settle();
        workspace
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        self.frame_packets(events, &[]);
    }
    fn frame_packets(&mut self, events: Vec<egui::Event>, packets: &[crate::input::Packet]) {
        self.time += 0.05;
        let mut raw_input = egui::RawInput {
            modifiers: self.modifiers,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.size[0], self.size[1]),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        raw_input
            .viewports
            .insert(egui::ViewportId::ROOT, self.viewport.clone());
        eframe::App::raw_input_hook(&mut self.app, &self.ctx, &mut raw_input);
        self.output = self.ctx.run(raw_input, |ctx| {
            crate::workspace::theme(ctx);
            self.app.apply_touch_gestures();
            self.app.poll_adjustment(ctx);
            let previous_tool = self.app.tool;
            self.app.update_tool_shift(ctx);
            self.app.shortcuts(ctx);
            self.app.workspace(ctx);
            self.app
                .canvas_after_tool_change(ctx, packets, previous_tool);
            self.app.brush_studio_ui(ctx);
            self.app.texture_editor_window(ctx);
            self.app.brush_share_ui(ctx);
            self.app.paper_dialog(ctx);
            self.app.material_dialog(ctx);
            self.app.save_template_dialog(ctx);
            self.app.effects_window(ctx);
            self.app.adjustment_window(ctx);
            self.app.unsaved_dialog(ctx);
        });
    }
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
    /// The middle of the visible rectangle filled with `color`.
    fn filled(&self, color: egui::Color32) -> egui::Pos2 {
        fn find(shape: &egui::Shape, color: egui::Color32, clip: egui::Rect) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Rect(rect) if rect.fill == color => {
                    let visible = rect.rect.intersect(clip);
                    visible.is_positive().then(|| visible.center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, color, clip)),
                _ => None,
            }
        }
        self.output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, color, shape.clip_rect))
            .unwrap_or_else(|| panic!("nothing is filled with {color:?}"))
    }
    /// The topmost visible `wanted` text inside `area`.
    fn text_in(&self, wanted: &str, area: egui::Rect) -> egui::Pos2 {
        fn collect(shape: &egui::Shape, wanted: &str, clip: egui::Rect, out: &mut Vec<egui::Pos2>) {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    let visible = text
                        .galley
                        .rect
                        .translate(text.pos.to_vec2())
                        .intersect(clip);
                    if visible.is_positive() {
                        out.push(visible.center());
                    }
                }
                egui::Shape::Vec(shapes) => shapes
                    .iter()
                    .for_each(|shape| collect(shape, wanted, clip, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for shape in &self.output.shapes {
            collect(&shape.shape, wanted, shape.clip_rect, &mut found);
        }
        found
            .into_iter()
            .filter(|at| area.contains(*at))
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("{wanted} not shown in {area:?}"))
    }
    fn text(&self, wanted: &str) -> egui::Pos2 {
        fn find(shape: &egui::Shape, wanted: &str, clip: egui::Rect) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    // Right-aligned galleys have a negative local x origin.
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    let visible = rect.intersect(clip);
                    visible.is_positive().then(|| visible.center())
                }
                egui::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| find(shape, wanted, clip))
                }
                _ => None,
            }
        }
        self.output
            .shapes
            .iter()
            .rev()
            .find_map(|shape| find(&shape.shape, wanted, shape.clip_rect))
            .unwrap_or_else(|| {
                fn rendered(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
                    match shape {
                        egui::Shape::Text(text) => out.push(format!(
                            "{} {:?} clip {clip:?}",
                            text.galley.text(),
                            text.galley.rect.translate(text.pos.to_vec2())
                        )),
                        egui::Shape::Vec(shapes) => {
                            for s in shapes {
                                rendered(s, clip, out);
                            }
                        }
                        _ => {}
                    }
                }
                let mut labels = Vec::new();
                for s in &self.output.shapes {
                    rendered(&s.shape, s.clip_rect, &mut labels);
                }
                panic!("Visible workspace text missing: {wanted}. Rendered: {labels:#?}")
            })
    }
    fn click(&mut self, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![egui::Event::PointerMoved(at), button(true)]);
        self.frame(vec![button(false)]);
        self.settle();
    }
    fn texture_rect(&self, id: egui::TextureId) -> egui::Rect {
        self.visible_texture_rect(id)
            .expect("Visible thumbnail texture")
    }
    fn visible_texture_rect(&self, id: egui::TextureId) -> Option<egui::Rect> {
        fn find(shape: &egui::Shape, id: egui::TextureId) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == id => Some(egui::Rect::from_points(
                    &mesh.vertices.iter().map(|v| v.pos).collect::<Vec<_>>(),
                )),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, id)),
                _ => None,
            }
        }
        self.output.shapes.iter().find_map(|s| {
            find(&s.shape, id)
                .map(|r| r.intersect(s.clip_rect))
                .filter(|r| r.is_positive())
        })
    }
    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        // eframe reports Ctrl as the platform command key everywhere but macOS.
        let modifiers = egui::Modifiers {
            command: modifiers.command || (!cfg!(target_os = "macos") && modifiers.ctrl),
            ..modifiers
        };
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
    }
    fn paint_shape(&mut self, tool: crate::tools::Tool, points: &[[f32; 2]]) {
        self.app.select_tool(tool);
        self.settle();
        let samples = points
            .iter()
            .map(|p| {
                let at = self
                    .app
                    .view(self.app.canvas_area)
                    .to_screen(egui::pos2(p[0], p[1]));
                crate::stroke::Sample {
                    x: at.x,
                    y: at.y,
                    pressure: 0.1,
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>();
        let packets = samples
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if i == 0 {
                    crate::input::Packet::Start(*s)
                } else if i + 1 == samples.len() {
                    crate::input::Packet::End(*s)
                } else {
                    crate::input::Packet::Move(*s)
                }
            })
            .collect::<Vec<_>>();
        let last = samples.last().unwrap();
        self.frame_packets(
            vec![egui::Event::PointerMoved(egui::pos2(last.x, last.y))],
            &packets,
        );
        self.app.flush_render_queue();
    }
}

#[test]
fn short_inspector_keeps_layers_masks_and_navigator_reachable_without_overlap() {
    fn text_rect(shape: &egui::Shape, wanted: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == wanted => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_rect(s, wanted)),
            _ => None,
        }
    }
    fn visible(w: &Workspace, wanted: &str) -> egui::Rect {
        w.output
            .shapes
            .iter()
            .find_map(|shape| {
                text_rect(&shape.shape, wanted).filter(|rect| shape.clip_rect.contains_rect(*rect))
            })
            .unwrap_or_else(|| panic!("{wanted} clipped at {:?}", w.size))
    }
    for size in [[480.0, 320.0], [640.0, 400.0], [960.0, 500.0]] {
        let mut w = Workspace::sized(size);
        w.app.doc = crate::document::Document::new(32, 32);
        w.app.inspector_override = Some(true);
        w.app.tool_panel_override = Some(false);
        w.app.layers_height = Some(600.0);
        w.app.navigator_height = Some(600.0);
        w.settle();
        // Too short for both: the layers and the navigator are tabs.
        let navigator = visible(&w, "NAVIGATOR");
        let layers = visible(&w, "LAYERS");
        assert!((navigator.center().y - layers.center().y).abs() < 1.0);
        for label in ["Global", "Guides"] {
            visible(&w, label);
        }
        let layer = w.app.layer_thumbnails[&w.app.doc.layers[0].id].id();
        let thumbnail = w.texture_rect(layer);
        assert!(thumbnail.height() >= 39.0, "{size:?}: {thumbnail:?}");
        let compact = !w
            .output
            .shapes
            .iter()
            .any(|s| text_rect(&s.shape, "Normal").is_some());
        if compact {
            w.click(w.text("Layer"));
            w.settle();
        }
        visible(&w, "Normal");
        // The mask target row appears only once the layer has a mask.
        let shows = |w: &Workspace, label: &str| {
            w.output
                .shapes
                .iter()
                .any(|s| text_rect(&s.shape, label).is_some())
        };
        assert!(!shows(&w, "Artwork") && !shows(&w, "Mask actions"));
        // Adding a mask (the toolbar's mask button) paints on it at once.
        assert!(w.app.add_mask());
        w.app.flush_render_queue();
        w.settle();
        assert!(!w.app.input_stroke_target().is_raster());
        assert!(w.app.doc.layers[w.app.doc.active].mask.is_some());
        for label in ["Artwork", "Mask", "Mask actions"] {
            visible(&w, label);
        }
        if compact {
            // So small a window puts the menu's own submenu over it, opened
            // by the resting pointer; opened again it is clear.
            w.key(egui::Key::Escape, Default::default());
            w.key(egui::Key::Escape, Default::default());
            w.settle();
            if !shows(&w, "Artwork") {
                w.click(w.text("Layer"));
                w.settle();
            }
            assert!(!shows(&w, "Remove mask"));
        }
        w.click(w.text("Artwork"));
        assert!(w.app.input_stroke_target().is_raster());
        assert!(w.app.doc.layers[0].mask.is_some());
        w.settle();
        if compact && !shows(&w, "Mask") {
            w.click(w.text("Layer"));
            w.settle();
        }
        w.click(w.text("Mask"));
        assert!(!w.app.input_stroke_target().is_raster());
        w.key(egui::Key::Escape, Default::default());
        w.click(w.text("NAVIGATOR"));
        w.settle();
        if shows(&w, "Flip canvas") {
            w.click(w.text("Flip canvas"));
        } else {
            w.click(w.text("View options"));
            w.settle();
            w.click(w.text("Flip canvas"));
        }
        assert!(w.app.mirror);
        assert_eq!(w.app.layers_height, Some(600.0));
        assert_eq!(w.app.navigator_height, Some(600.0));
        w.key(egui::Key::Escape, Default::default());
        // With room again the layers are back below, whatever tab was chosen.
        w.size = [1280.0, 800.0];
        w.settle();
        let (navigator, layers) = (visible(&w, "NAVIGATOR"), visible(&w, "LAYERS"));
        assert!(navigator.bottom() < layers.top());
        visible(&w, "Mask actions");
    }
}

#[test]
fn layer_list_reveals_selected_mask_on_resize_and_preserves_manual_scroll() {
    let directory = tempfile::tempdir().unwrap();
    let mut ui = Workspace::sized([1280.0, 700.0]);
    ui.app = Dudel::for_capture(directory.path().join("not-requested.png"));
    ui.app.doc.active = 0;
    ui.app.inspector_override = Some(true);
    assert!(
        ui.app
            .create_canvas_mask(crate::layer_mask_edits::Seed::RevealAll)
    );
    ui.app.flush_render_queue();
    ui.settle();
    let id = ui.app.mask_thumbnails[&ui.app.doc.layers[0].id].id();
    ui.size[1] = 500.0;
    for _ in 0..20 {
        ui.frame(vec![]);
    }
    let rect = ui.texture_rect(id);
    assert!(rect.height() >= 39.0, "Selected mask was clipped: {rect:?}");
    ui.frame(vec![
        egui::Event::PointerMoved(rect.center()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 400.0),
            modifiers: Default::default(),
        },
    ]);
    for _ in 0..20 {
        ui.frame(vec![]);
    }
    assert!(
        ui.visible_texture_rect(id)
            .is_none_or(|r| r.height() < 39.0),
        "Manual scroll was overridden"
    );
    ui.size[1] = 620.0;
    for _ in 0..20 {
        ui.frame(vec![]);
    }
    assert!(ui.texture_rect(id).height() >= 39.0);
}

#[test]
fn long_layer_lists_paint_only_visible_rows_and_still_reveal_the_selection() {
    let directory = tempfile::tempdir().unwrap();
    let mut ui = Workspace::sized([1280.0, 700.0]);
    ui.app = Dudel::for_capture(directory.path().join("not-requested.png"));
    ui.app.inspector_override = Some(true);
    while ui.app.doc.layers.len() < 200 {
        ui.app.doc.insert_layer_above().unwrap();
    }
    ui.app.changed();
    for _ in 0..300 {
        if ui.app.thumbnail_revision == Some(ui.app.revision) {
            break;
        }
        ui.frame(vec![]);
    }
    assert_eq!(ui.app.layer_thumbnails.len(), 200);
    let thumbnail =
        |ui: &Workspace, index: usize| ui.app.layer_thumbnails[&ui.app.doc.layers[index].id].id();
    for (selected, hidden) in [(199, 0), (0, 199)] {
        ui.app.doc.active = selected;
        for _ in 0..20 {
            ui.frame(vec![]);
        }
        let id = thumbnail(&ui, selected);
        assert!(
            ui.texture_rect(id).height() >= 39.0,
            "layer {selected} was not revealed"
        );
        // Rows far outside the list are not laid out at all, not even as
        // shapes clipped away.
        let painted = |id: egui::TextureId| {
            fn find(shape: &egui::Shape, id: egui::TextureId) -> bool {
                match shape {
                    egui::Shape::Mesh(mesh) => mesh.texture_id == id,
                    egui::Shape::Vec(shapes) => shapes.iter().any(|s| find(s, id)),
                    _ => false,
                }
            }
            ui.output.shapes.iter().any(|s| find(&s.shape, id))
        };
        assert!(painted(thumbnail(&ui, selected)));
        assert!(!painted(thumbnail(&ui, hidden)));
        assert!(!painted(thumbnail(&ui, 100)));
    }
}

#[test]
fn navigator_reserves_controls_and_compact_view_options_remain_clickable() {
    let mut ui = Workspace::sized([1280.0, 700.0]);
    ui.app.inspector_override = Some(true);
    ui.app.tool_panel_override = Some(false);
    ui.app.inspector_navigator = true;
    ui.app.navigator_height = Some(600.0);
    ui.app.layers_height = Some(260.0);
    ui.settle();
    fn fully_visible(shape: &egui::Shape, wanted: &str, clip: egui::Rect) -> bool {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == wanted => {
                clip.contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()))
            }
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| fully_visible(s, wanted, clip)),
            _ => false,
        }
    }
    assert!(
        ui.output
            .shapes
            .iter()
            .any(|s| fully_visible(&s.shape, "Flip canvas", s.clip_rect))
    );
    assert_eq!(ui.app.navigator_height, Some(600.0)); // Fit without losing the preferred height.
    ui.app.layers_height = Some(440.0);
    for _ in 0..8 {
        ui.frame(vec![]);
    }
    let options = ui.text("View options");
    assert!(
        ui.output
            .shapes
            .iter()
            .any(|s| fully_visible(&s.shape, "View options", s.clip_rect))
    );
    ui.click(options);
    ui.click(ui.text("Flip canvas"));
    assert!(ui.app.mirror);
    ui.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }]);
    ui.app.layers_height = Some(260.0);
    ui.settle();
    assert!(
        ui.output
            .shapes
            .iter()
            .any(|s| fully_visible(&s.shape, "Flip canvas", s.clip_rect))
    );
    assert_eq!(ui.app.navigator_height, Some(600.0));
}

#[test]
fn mask_focus_thumbnails_actions_and_canvas_packets_keep_artwork_separate() {
    let directory = tempfile::tempdir().unwrap();
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.app = Dudel::for_capture(directory.path().join("not-requested.png"));
    ui.app.doc = crate::document::Document::new(32, 32);
    ui.app.symmetry = Default::default();
    ui.app.doc.layers[0].pixels = [17, 83, 201, 255].repeat(32 * 32).into();
    ui.app.doc.layers[0].alpha_locked = true;
    let pixels = ui.app.doc.layers[0].pixels.clone();
    assert!(
        ui.app
            .create_canvas_mask(crate::layer_mask_edits::Seed::RevealAll)
    );
    ui.app.flush_render_queue();
    ui.app.show_panels = true;
    ui.app.inspector_override = Some(true);
    ui.app.tool_panel_override = Some(false);
    ui.app.color = [0; 3];
    ui.app.brush = crate::brush::Brush {
        size: 8.0,
        hardness: 1.0,
        pressure_size: false,
        ..Default::default()
    };
    ui.settle();
    let mask = ui.app.doc.layers[0].mask.as_ref().unwrap().id;
    let mask_image = ui.app.mask_thumbnails[&ui.app.doc.layers[0].id].id();
    let raster_image = ui.app.layer_thumbnails[&ui.app.doc.layers[0].id].id();
    ui.click(ui.texture_rect(raster_image).center());
    assert!(ui.app.input_stroke_target().is_raster() && ui.app.renaming.is_none());
    // A mask replaced between pointer press and release must not inherit the click.
    let at = ui.texture_rect(mask_image).center();
    ui.frame(vec![
        egui::Event::PointerMoved(at),
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    assert!(
        ui.app
            .edit_canvas_mask(crate::layer_mask_edits::Command::Remove(mask))
    );
    assert!(
        ui.app
            .create_canvas_mask(crate::layer_mask_edits::Seed::RevealAll)
    );
    ui.app.flush_render_queue();
    ui.app.focus_current_mask(false);
    ui.frame(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    ui.settle();
    assert!(ui.app.input_stroke_target().is_raster());
    let mask = ui.app.doc.layers[0].mask.as_ref().unwrap().id;
    ui.click(ui.texture_rect(mask_image).center());
    assert_eq!(
        ui.app.input_stroke_target(),
        crate::paint_target::Target::Mask(mask)
    );
    assert!(ui.app.renaming.is_none());
    let screen = ui
        .app
        .view(ui.app.canvas_area)
        .to_screen(egui::pos2(16.5, 16.5));
    let sample = crate::stroke::Sample {
        x: screen.x,
        y: screen.y,
        pressure: 1.0,
        ..Default::default()
    };
    ui.frame_packets(
        vec![egui::Event::PointerMoved(screen)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    ui.app.flush_render_queue();
    assert!(ui.app.doc.layers[0].pixels.shares(&pixels));
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        0
    );
    assert!(!ui.ctx.wants_keyboard_input() && !egui::Popup::is_any_open(&ui.ctx));
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    ui.app.flush_render_queue();
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        255
    );
    ui.settle();
    ui.click(ui.text("Mask actions"));
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.app.select_tool(crate::tools::Tool::Fill);
    ui.app.brush.opacity = 0.5;
    ui.settle();
    let screen = ui
        .app
        .view(ui.app.canvas_area)
        .to_screen(egui::pos2(16.5, 16.5));
    let sample = crate::stroke::Sample {
        x: screen.x,
        y: screen.y,
        ..sample
    };
    ui.frame_packets(
        vec![egui::Event::PointerMoved(screen)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    ui.app.flush_render_queue();
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        128
    );
    ui.key(egui::Key::Delete, egui::Modifiers::NONE);
    ui.app.flush_render_queue();
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        255
    );
    assert!(ui.app.doc.layers[0].pixels.shares(&pixels));
    ui.app.lasso.erase = false;
    ui.paint_shape(
        crate::tools::Tool::Lasso,
        &[[4.0, 4.0], [28.0, 4.0], [28.0, 28.0], [4.0, 28.0]],
    );
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        128
    );
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(0, 0),
        255
    );
    ui.app.brush.opacity = 1.0;
    ui.app.lasso.erase = true;
    ui.paint_shape(
        crate::tools::Tool::Lasso,
        &[[4.0, 4.0], [28.0, 4.0], [28.0, 28.0], [4.0, 28.0]],
    );
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        255
    );
    assert!(ui.app.doc.layers[0].pixels.shares(&pixels));
    ui.app.select_tool(crate::tools::Tool::Brush);
    ui.settle();
    ui.click(ui.text("Edit"));
    ui.text("Copy mask");
    ui.text("Cut mask");
    ui.text("Paste into mask");
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.click(ui.text("Mask actions"));
    ui.click(ui.text("Enable mask"));
    ui.app.flush_render_queue();
    assert!(!ui.app.doc.layers[0].mask.as_ref().unwrap().enabled);
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.click(ui.text("Artwork"));
    assert!(ui.app.input_stroke_target().is_raster());
    assert!(ui.app.doc.layers[0].pixels.shares(&pixels));
    assert!(ui.app.doc.layers[0].alpha_locked);
    // The toolbar target chooser remains reachable with the inspector hidden.
    ui.size = [768.0, 420.0];
    ui.app.inspector_override = Some(false);
    ui.settle();
    // The target menu is labeled with the paint group, such as Pen.
    let label = ui.app.tool_label().0;
    ui.click(ui.text(label));
    ui.click(ui.text("Edit mask"));
    assert_eq!(
        ui.app.input_stroke_target(),
        crate::paint_target::Target::Mask(mask)
    );
    ui.click(ui.text("Mask"));
    ui.click(ui.text("Edit artwork"));
    assert!(ui.app.input_stroke_target().is_raster());
}

#[test]
fn mask_coverage_popup_paint_picker_and_shortcuts_preserve_artwork_colors() {
    let directory = tempfile::tempdir().unwrap();
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.app = Dudel::for_capture(directory.path().join("unused.png"));
    ui.app.doc = crate::document::Document::new(32, 32);
    ui.app.symmetry = Default::default();
    ui.app.color = [201, 17, 83];
    ui.app.secondary = [17, 201, 83];
    let colors = (ui.app.color, ui.app.secondary);
    ui.app.doc.layers[0].pixels = [17, 83, 201, 255].repeat(32 * 32).into();
    let pixels = ui.app.doc.layers[0].pixels.clone();
    assert!(
        ui.app
            .create_canvas_mask(crate::layer_mask_edits::Seed::RevealAll)
    );
    ui.app.flush_render_queue();
    ui.app.mask_colors = [64, 0];
    ui.app.brush = crate::brush::Brush {
        size: 8.0,
        hardness: 1.0,
        pressure_size: false,
        ..Default::default()
    };
    ui.settle();
    ui.click(ui.text("Coverage"));
    ui.text("Mask coverage");
    ui.click(ui.text("Reveal"));
    assert_eq!(ui.app.mask_colors[0], 255);
    assert_eq!((ui.app.color, ui.app.secondary), colors);
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.key(egui::Key::X, egui::Modifiers::NONE);
    assert_eq!(ui.app.mask_colors, [0, 255]);
    ui.app.mask_colors[0] = 64;
    let screen = ui
        .app
        .view(ui.app.canvas_area)
        .to_screen(egui::pos2(16.5, 16.5));
    let sample = crate::stroke::Sample {
        x: screen.x,
        y: screen.y,
        pressure: 1.0,
        ..Default::default()
    };
    ui.frame_packets(
        vec![egui::Event::PointerMoved(screen)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    ui.app.flush_render_queue();
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        64
    );
    ui.app.select_tool(crate::tools::Tool::Picker);
    let slot = ui.app.doc.layers[0].mask.as_ref().unwrap().id;
    ui.app
        .edit_canvas_mask(crate::layer_mask_edits::Command::Enabled {
            id: slot,
            value: false,
        });
    finish_jobs(&mut ui.app);
    ui.app.mask_colors[0] = 255;
    ui.settle();
    let screen = ui
        .app
        .view(ui.app.canvas_area)
        .to_screen(egui::pos2(16.5, 16.5));
    let sample = crate::stroke::Sample {
        x: screen.x,
        y: screen.y,
        ..sample
    };
    ui.frame_packets(
        vec![egui::Event::PointerMoved(screen)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    assert_eq!(ui.app.mask_colors[0], 64);
    assert!(ui.app.status.contains("mask coverage"));
    assert_eq!((ui.app.color, ui.app.secondary), colors);
    assert!(ui.app.doc.layers[0].pixels.shares(&pixels));
    ui.app.select_tool(crate::tools::Tool::Select);
    ui.app.selection_shape = crate::selection_ui::Shape::Wand;
    ui.app.tool_panel_override = Some(true);
    ui.settle();
    ui.text("Active mask");
    let screen = ui
        .app
        .view(ui.app.canvas_area)
        .to_screen(egui::pos2(16.5, 16.5));
    let sample = crate::stroke::Sample {
        x: screen.x,
        y: screen.y,
        ..sample
    };
    ui.frame_packets(
        vec![egui::Event::PointerMoved(screen)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    finish_jobs(&mut ui.app);
    assert_eq!(ui.app.doc.selection_mask.as_ref().unwrap().at(16, 16), 255);
    ui.app.focus_current_mask(false);
    assert_eq!(ui.app.paint_color(), colors.0);
}

#[test]
fn rope_mode_keeps_the_inline_brush_bar_fixed_and_moves_distance_to_its_menu() {
    let mut ui = Workspace::sized([1600.0, 700.0]);
    ui.app.select_tool(crate::tools::Tool::Brush);
    ui.app.inspector_override = Some(false);
    ui.app.tool_panel_override = Some(false);
    ui.settle();
    let shows = |ui: &Workspace, wanted: &str| {
        fn find(shape: &egui::Shape, wanted: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text() == wanted,
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| find(s, wanted)),
                _ => false,
            }
        }
        ui.output.shapes.iter().any(|s| find(&s.shape, wanted))
    };
    let smooth = (ui.text("Snap"), ui.text("Smooth"));
    ui.app.toggle_rope_stabilizer();
    ui.settle();
    assert_eq!(
        ui.text("Snap"),
        smooth.0,
        "switching to Rope must not move the bar"
    );
    assert_eq!(
        ui.text("Rope"),
        smooth.1,
        "the follow-mode button keeps its place"
    );
    assert!(
        !shows(&ui, "Distance"),
        "Rope distance stays out of the inline bar"
    );
    ui.click(ui.text("Rope"));
    ui.text("Distance");
    ui.text("Less smoothing on fast strokes");
}

#[test]
fn narrow_mask_toolbar_keeps_stroke_options_fully_visible_and_clickable() {
    for width in [840.0, 768.0, 640.0, 480.0] {
        let mut ui = Workspace::sized([width, 420.0]);
        ui.app.inspector_override = Some(false);
        ui.app.tool_panel_override = Some(false);
        assert!(
            ui.app
                .create_canvas_mask(crate::layer_mask_edits::Seed::RevealAll)
        );
        finish_jobs(&mut ui.app);
        ui.settle();
        fn visible(shape: &egui::Shape, clip: egui::Rect) -> bool {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == "Stroke options" => {
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size())
                        .expand2(egui::vec2(10.0, 7.0));
                    assert!(
                        clip.contains_rect(rect),
                        "Stroke options bounds {rect:?} exceed {clip:?}"
                    );
                    true
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| visible(s, clip)),
                _ => false,
            }
        }
        assert!(
            ui.output
                .shapes
                .iter()
                .any(|s| visible(&s.shape, s.clip_rect))
        );
        ui.click(ui.text("Stroke options"));
        ui.text("Stabilizer");
        if width < 700.0 {
            ui.text("Size");
            ui.text("Opacity");
        }
    }
}

#[test]
fn compact_header_keeps_menus_and_document_state_separate() {
    let mut w = Workspace::sized([1920.0, 800.0]);
    let name = format!("{}.dudel", "Long illustration name ".repeat(8));
    w.app.path = Some(std::path::PathBuf::from(&name));
    for width in [1920.0, 960.0, 840.0, 768.0, 640.0, 480.0] {
        w.size = [width, 320.0];
        for modified in [false, true] {
            w.app.modified = modified;
            w.settle();
            let y = w.text("DUDEL").y;
            let menu_y = w.text("File").y;
            fn header(shape: &egui::Shape, y: f32, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let r = text.galley.rect.translate(text.pos.to_vec2());
                        if (r.center().y - y).abs() < 2.0 {
                            out.push((text.galley.text().to_owned(), r));
                        }
                    }
                    egui::Shape::Vec(shapes) => {
                        for s in shapes {
                            header(s, y, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut labels = Vec::new();
            for s in &w.output.shapes {
                header(&s.shape, y, &mut labels);
                if (menu_y - y).abs() > 2.0 {
                    header(&s.shape, menu_y, &mut labels);
                }
            }
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 320.0));
            for (i, (label, rect)) in labels.iter().enumerate() {
                assert!(
                    screen.contains_rect(*rect),
                    "Clipped header {label}: {rect:?} at {width}"
                );
                for (other, bounds) in labels.iter().skip(i + 1) {
                    assert!(
                        !rect.intersects(*bounds),
                        "Overlapping header {label}/{other} at {width}"
                    );
                }
            }
            w.text(if modified { "Unsaved changes" } else { "Saved" });
        }
        w.click(w.text("File"));
        w.click(w.text("New canvas\u{2026}"));
        assert!(w.app.new_canvas);
        w.click(w.text("Cancel"));
        assert!(!w.app.new_canvas);
        w.settle();
    }
}

#[test]
fn new_canvas_keyboard_presets_and_orientation_do_not_submit_the_form() {
    let mut w = Workspace::new();
    let original = w.app.doc.clone();
    w.app.open_new_canvas();
    w.settle();
    // Width has initial focus; the preceding controls are the papers
    // (Smooth and each preset), Save as preset, the six Pixel art sizes and
    // 4K.
    let papers = 1 + crate::paper::Paper::presets().len();
    for _ in 0..papers + 8 {
        w.key(egui::Key::Tab, egui::Modifiers::SHIFT);
    }
    w.key(egui::Key::Enter, Default::default());
    assert!(w.app.new_canvas);
    assert_eq!(w.app.new_canvas_form.dimensions(), Ok([3840, 2160]));
    // On past the Pixel art sizes, Save as preset, the papers, Width, Height
    // and DPI to Portrait.
    for _ in 0..papers + 11 {
        w.key(egui::Key::Tab, Default::default());
    }
    w.key(egui::Key::Enter, Default::default());
    assert!(w.app.new_canvas);
    assert_eq!(w.app.new_canvas_form.dimensions(), Ok([2160, 3840]));
    assert!(crate::document::same_snapshot(&w.app.doc, &original));
    w.key(egui::Key::Escape, Default::default());
    assert!(!w.app.new_canvas);
    assert!(crate::document::same_snapshot(&w.app.doc, &original));
}

#[test]
fn new_canvas_keyboard_submission_uses_current_field_text_and_blocks_artwork_shortcuts() {
    let mut w = Workspace::new();
    w.app.set_selection(Some(crate::selection::Selection {
        left: 1,
        top: 1,
        right: 3,
        bottom: 3,
    }));
    w.app.modified = false; // A saved document can retain its selection.
    let old = w.app.doc.clone();
    let tool = w.app.tool;
    w.key(egui::Key::N, egui::Modifiers::CTRL);
    assert!(w.app.new_canvas);
    w.key(egui::Key::A, egui::Modifiers::CTRL);
    w.frame(vec![egui::Event::Text("32".into())]);
    w.key(egui::Key::Tab, Default::default());
    w.key(egui::Key::A, egui::Modifiers::CTRL);
    w.frame(vec![egui::Event::Text("16".into())]);
    w.key(egui::Key::Tab, Default::default());
    w.key(egui::Key::A, egui::Modifiers::CTRL);
    w.frame(vec![egui::Event::Text("600".into())]);
    assert_eq!(w.app.new_canvas_form.dimensions().unwrap(), [32, 16]);
    assert!(crate::document::same_snapshot(&w.app.doc, &old));
    assert!(w.app.tool == tool);
    w.key(egui::Key::Enter, Default::default());
    assert!(!w.app.new_canvas);
    assert_eq!([w.app.doc.width, w.app.doc.height], [32, 16]);
    assert_eq!(w.app.doc.dpi, 600.0);
    assert!(w.app.path.is_none() && !w.app.modified && !w.app.history.can_undo());
    let created = w.app.doc.clone();
    w.app.open_new_canvas();
    w.settle();
    // Tab on to Cancel (the order follows the dialog's layout) and press it
    // with Enter.
    let cancel = w.text("Cancel");
    let mut reached = false;
    for _ in 0..60 {
        w.key(egui::Key::Tab, Default::default());
        reached = w
            .ctx
            .memory(|m| m.focused())
            .and_then(|id| w.ctx.read_response(id))
            .is_some_and(|focused| focused.rect.contains(cancel));
        if reached {
            break;
        }
    }
    assert!(reached, "Tab reaches Cancel");
    w.key(egui::Key::Enter, Default::default());
    assert!(!w.app.new_canvas && crate::document::same_snapshot(&w.app.doc, &created));
}

#[test]
fn new_canvas_cancel_and_invalid_dimensions_preserve_the_document_at_small_sizes() {
    for size in [[960.0, 700.0], [640.0, 400.0], [480.0, 320.0]] {
        let mut w = Workspace::sized(size);
        w.app.doc = crate::document::Document::new(8, 8);
        w.app.doc.layers[0]
            .pixels
            .writer()
            .rgba_mut(0)
            .copy_from_slice(&[23, 84, 163, 255]);
        w.app.modified = true;
        w.app.set_selection(Some(crate::selection::Selection {
            left: 1,
            top: 1,
            right: 3,
            bottom: 3,
        }));
        let original = serde_json::to_value(&w.app.doc).unwrap();
        w.app.open_new_canvas();
        w.settle();
        for label in ["Create canvas", "Cancel"] {
            let p = w.text(label);
            assert!(p.x > 0.0 && p.x < size[0] && p.y > 0.0 && p.y < size[1]);
        }
        for (width, height) in [
            ("", "8"),
            ("0", "8"),
            ("16385", "8"),
            ("10001", "10000"),
            ("9999999999999999", "8"),
            ("12.5", "8"),
        ] {
            w.app.new_canvas_form.width = width.into();
            w.app.new_canvas_form.height = height.into();
            w.settle();
            w.click(w.text("Create canvas"));
            w.key(egui::Key::Enter, Default::default());
            assert!(w.app.new_canvas && w.app.unsaved_action.is_none());
            assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), original);
        }
        w.key(egui::Key::Escape, Default::default());
        assert!(!w.app.new_canvas);
        assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), original);
        w.app.open_new_canvas();
        w.settle();
        w.click(w.text("Cancel"));
        assert!(!w.app.new_canvas && w.app.modified);
        assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), original);
    }
}

#[test]
fn new_canvas_unsaved_cancel_returns_to_draft_and_discard_replaces_only_after_confirmation() {
    let mut w = Workspace::new();
    // Single-project mode: a new canvas replaces the open one.
    w.app.tabs.max = 1;
    w.app.doc = crate::document::Document::new(8, 8);
    w.paint_shape(crate::tools::Tool::Brush, &[[1.0, 1.0], [5.0, 5.0]]);
    assert!(w.app.modified && w.app.history.can_undo());
    let original = serde_json::to_value(&w.app.doc).unwrap();
    let brush = w.app.brush.clone();
    w.app.open_new_canvas();
    w.app.new_canvas_form.width = "12".into();
    w.app.new_canvas_form.height = "7".into();
    w.settle();
    w.click(w.text("Create canvas"));
    w.text("Save your painting?");
    assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), original);
    w.click(w.text("Cancel"));
    w.settle();
    assert!(w.app.new_canvas && w.app.unsaved_action.is_none() && w.app.history.can_undo());
    assert_eq!(w.app.new_canvas_form.dimensions().unwrap(), [12, 7]);
    w.click(w.text("Create canvas"));
    w.click(w.text("Don't save"));
    w.settle();
    assert!(!w.app.new_canvas && !w.app.modified && !w.app.history.can_undo());
    assert_eq!([w.app.doc.width, w.app.doc.height], [12, 7]);
    assert!(w.app.path.is_none());
    assert!(w.app.brush == brush);
}

#[test]
fn new_canvas_saves_the_old_painting_before_creating_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Original.dudel");
    let mut w = Workspace::new();
    // Single-project mode: a new canvas replaces the open one.
    w.app.tabs.max = 1;
    w.app.doc = crate::document::Document::new(8, 8);
    w.paint_shape(crate::tools::Tool::Brush, &[[1.0, 1.0], [5.0, 5.0]]);
    let original = w.app.doc.composite_transparent();
    w.app.path = Some(path.clone());
    w.app.open_new_canvas();
    w.app.new_canvas_form.width = "6".into();
    w.app.new_canvas_form.height = "9".into();
    w.settle();
    w.click(w.text("Create canvas"));
    w.click(w.text("Save"));
    finish_jobs(&mut w.app);
    w.settle();
    assert_eq!([w.app.doc.width, w.app.doc.height], [6, 9]);
    assert!(!w.app.new_canvas && !w.app.modified);
    let saved = crate::storage::load_project(&path).unwrap();
    assert_eq!(saved.composite_transparent(), original);
}

#[test]
fn new_canvas_failed_save_returns_to_form_without_losing_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Blocked.dudel");
    std::fs::create_dir(&path).unwrap();
    let mut w = Workspace::new();
    // Single-project mode: a new canvas replaces the open one.
    w.app.tabs.max = 1;
    w.app.doc = crate::document::Document::new(8, 8);
    w.paint_shape(crate::tools::Tool::Brush, &[[1.0, 1.0], [5.0, 5.0]]);
    let original = serde_json::to_value(&w.app.doc).unwrap();
    w.app.path = Some(path.clone());
    w.app.open_new_canvas();
    w.app.new_canvas_form.width = "12".into();
    w.app.new_canvas_form.height = "7".into();
    w.settle();
    w.click(w.text("Create canvas"));
    w.click(w.text("Save"));
    finish_jobs(&mut w.app);
    w.settle();
    assert!(w.app.new_canvas && w.app.modified && w.app.pending_action.is_none());
    assert!(
        w.app
            .new_canvas_form
            .feedback
            .as_ref()
            .unwrap()
            .contains("could not be saved")
    );
    assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), original);
    assert!(w.app.history.can_undo());
    assert_eq!(w.app.path.as_ref(), Some(&path));
    assert!(path.is_dir());
    w.click(w.text("Cancel"));
    assert!(!w.app.new_canvas);
}

#[test]
fn new_canvas_waits_for_an_existing_save_and_recovers_the_form_if_it_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Blocked.dudel");
    std::fs::create_dir(&path).unwrap();
    let mut w = Workspace::new();
    // Single-project mode: a new canvas replaces the open one.
    w.app.tabs.max = 1;
    w.app.doc = crate::document::Document::new(8, 8);
    w.paint_shape(crate::tools::Tool::Brush, &[[1.0, 1.0], [5.0, 5.0]]);
    let original = serde_json::to_value(&w.app.doc).unwrap();
    w.app.path = Some(path);
    w.app.save(false);
    assert!(w.app.save_job.is_some());
    w.app.open_new_canvas();
    w.app.new_canvas_form.width = "12".into();
    w.app.new_canvas_form.height = "7".into();
    w.settle();
    w.click(w.text("Create canvas"));
    assert!(
        w.app.new_canvas
            && matches!(
                w.app.pending_action,
                Some(crate::document_actions::Action::New(12, 7, 300.0))
            )
    );
    finish_jobs(&mut w.app);
    w.settle();
    assert!(
        w.app.new_canvas
            && w.app.pending_action.is_none()
            && w.app.new_canvas_form.feedback.is_some()
    );
    assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), original);
    assert!(w.app.modified && w.app.history.can_undo());
    w.click(w.text("Cancel"));
    assert!(!w.app.new_canvas);
}

#[test]
fn new_canvas_canceled_by_newer_edits_explains_why_and_preserves_the_latest_drawing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Original.dudel");
    let mut w = Workspace::new();
    // Single-project mode: a new canvas replaces the open one.
    w.app.tabs.max = 1;
    w.app.doc = crate::document::Document::new(8, 8);
    w.paint_shape(crate::tools::Tool::Brush, &[[1.0, 1.0], [5.0, 5.0]]);
    w.app.path = Some(path);
    w.app.save(false);
    w.app.open_new_canvas();
    w.app.new_canvas_form.width = "12".into();
    w.app.new_canvas_form.height = "7".into();
    w.settle();
    w.click(w.text("Create canvas"));
    assert!(w.app.pending_action.is_some());
    // An edit worker can finish after the save snapshot was captured.
    w.app.doc.layers[0]
        .pixels
        .writer()
        .rgba_mut(0)
        .copy_from_slice(&[210, 54, 97, 255]);
    w.app.changed();
    let latest = serde_json::to_value(&w.app.doc).unwrap();
    finish_jobs(&mut w.app);
    w.settle();
    assert!(w.app.new_canvas && w.app.modified && w.app.pending_action.is_none());
    assert!(
        w.app
            .new_canvas_form
            .feedback
            .as_ref()
            .unwrap()
            .contains("changed during saving")
    );
    assert_eq!(serde_json::to_value(&w.app.doc).unwrap(), latest);
    w.click(w.text("Cancel"));
}

#[test]
fn stroke_options_and_symmetry_remain_usable_in_minimum_scaled_viewport() {
    let mut w = Workspace::sized([480.0, 320.0]);
    w.app.inspector_override = Some(false);
    w.app.tool_panel_override = Some(false);
    w.settle();
    w.click(w.text("Stroke options"));
    for label in ["Size", "Opacity", "Stabilizer", "Snap", "Symmetry"] {
        let at = w.text(label);
        assert!(
            at.x >= 0.0 && at.x < 480.0 && at.y >= 0.0 && at.y < 320.0,
            "Offscreen stroke option {label}: {at:?}"
        );
    }
    w.click(w.text("Symmetry"));
    let anchor = w.text("Snap");
    w.frame(vec![
        egui::Event::PointerMoved(anchor),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -180.0),
            modifiers: Default::default(),
        },
    ]);
    for _ in 0..20 {
        w.frame(vec![]);
    }
    w.click(w.text("Radial"));
    assert_eq!(w.app.active_symmetry().mode, crate::symmetry::Mode::Radial);
    w.settle();
    let anchor = w.text("Symmetry: Radial");
    w.frame(vec![
        egui::Event::PointerMoved(anchor),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -80.0),
            modifiers: Default::default(),
        },
    ]);
    for _ in 0..20 {
        w.frame(vec![]);
    }
    // Copies now sits at the popup's bottom edge; scroll over a mode button.
    w.text("Copies");
    let anchor = w.text("Radial");
    w.frame(vec![
        egui::Event::PointerMoved(anchor),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -260.0),
            modifiers: Default::default(),
        },
    ]);
    for _ in 0..20 {
        w.frame(vec![]);
    }
    let locked = w.app.guides_locked;
    w.click(w.text("Lock guides"));
    assert_eq!(w.app.guides_locked, !locked);
}

#[test]
fn long_brush_toolbar_fits_and_controls_work_across_resizes_and_targets() {
    fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => out.push((
                text.galley.text().to_owned(),
                text.galley.rect.translate(text.pos.to_vec2()),
            )),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    texts(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut w = Workspace::sized([1920.0, 800.0]);
    assert!(
        w.app
            .create_canvas_mask(crate::layer_mask_edits::Seed::RevealAll)
    );
    finish_jobs(&mut w.app);
    w.app.inspector_override = Some(false);
    w.app.tool_panel_override = Some(false);
    w.app.symmetry.mode = crate::symmetry::Mode::TopBottom;
    for width in [
        1920.0, 1600.0, 1440.0, 1280.0, 1100.0, 1050.0, 1049.0, 960.0, 840.0, 768.0, 700.0, 699.0,
        640.0, 480.0,
    ] {
        w.size = [width, 420.0];
        for tool in [crate::tools::Tool::Brush, crate::tools::Tool::Eraser] {
            w.app.select_tool(tool);
            for mask in [false, true] {
                w.app.focus_current_mask(mask);
                let name = if mask {
                    "\u{7b46}".repeat(64)
                } else {
                    "Long brush name ".repeat(12)
                };
                w.app.brush.name = name.clone();
                w.settle();
                let row = w.text(if mask { "Coverage" } else { "Color" });
                let mut labels = Vec::new();
                for shape in &w.output.shapes {
                    texts(&shape.shape, &mut labels);
                }
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 420.0));
                for (label, rect) in &labels {
                    if (rect.center().y - row.y).abs() < 2.0 {
                        assert!(
                            screen.contains_rect(*rect),
                            "Toolbar {label} at {rect:?} exceeds {screen:?}, tool {}, mask {mask}",
                            tool.name()
                        );
                    }
                }
                let picker = labels
                    .iter()
                    .find(|(label, _)| label == &name)
                    .expect("Truncated brush button retains full accessible text")
                    .1;
                assert!(
                    picker.width() <= 192.0,
                    "Unbounded brush picker: {picker:?}"
                );
                if [480.0, 768.0, 1280.0, 1920.0].contains(&width) {
                    if let Some((_, options)) =
                        labels.iter().find(|(label, _)| label == "Stroke options")
                    {
                        w.click(options.center());
                    }
                    let before = w.app.snapping;
                    w.click(w.text("Snap"));
                    assert_eq!(w.app.snapping, !before);
                    w.key(egui::Key::Escape, Default::default());
                    w.settle();
                    w.click(w.text(&name));
                    w.text("Brush settings\u{2026}");
                    let preset = w.app.brushes[0].name.clone();
                    w.click(w.text(&preset));
                    assert_eq!(w.app.selected_brush, 0);
                    assert_eq!(w.app.brush.name, preset);
                    assert!(!egui::Popup::is_any_open(&w.ctx));
                    w.click(w.text(if mask { "Coverage" } else { "Color" }));
                    assert!(egui::Popup::is_any_open(&w.ctx));
                    w.key(egui::Key::Escape, Default::default());
                    w.settle();
                }
            }
        }
    }
}

#[test]
fn normal_mask_workflow_creates_paints_selects_duplicates_transforms_saves_reopens_recovers_and_exports()
 {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("Masked illustration.dudel");
    let png = directory.path().join("Masked illustration.png");
    let recovery = directory.path().join("masked-recovery.gz");
    let mut ui = Workspace::sized([1280.0, 800.0]);
    assert!(ui.app.capture.is_none());
    ui.app.doc = crate::document::Document::new(32, 32);
    ui.app.doc.layers[0].pixels = [17, 83, 201, 200].repeat(32 * 32).into();
    ui.app.inspector_override = Some(true);
    ui.app.tool_panel_override = Some(false);
    ui.app.brush = crate::brush::Brush {
        size: 8.0,
        hardness: 1.0,
        pressure_size: false,
        ..Default::default()
    };
    ui.settle();
    ui.click(ui.text("Layer"));
    ui.click(ui.text("Layer mask"));
    ui.click(ui.text("Add mask showing all"));
    finish_jobs(&mut ui.app);
    let first_mask = ui.app.doc.layers[0].mask.as_ref().unwrap().id;
    assert_eq!(
        ui.app.input_stroke_target(),
        crate::paint_target::Target::Mask(first_mask)
    );
    ui.app.mask_colors[0] = 64;
    let screen = ui
        .app
        .view(ui.app.canvas_area)
        .to_screen(egui::pos2(16.5, 16.5));
    let sample = crate::stroke::Sample {
        x: screen.x,
        y: screen.y,
        pressure: 1.0,
        ..Default::default()
    };
    ui.frame_packets(
        vec![egui::Event::PointerMoved(screen)],
        &[
            crate::input::Packet::Start(sample),
            crate::input::Packet::End(sample),
        ],
    );
    finish_jobs(&mut ui.app);
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        64
    );
    let painted = ui.app.doc.clone();
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    finish_jobs(&mut ui.app);
    assert_eq!(
        ui.app.doc.layers[0]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(16, 16),
        255
    );
    ui.key(egui::Key::Z, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    finish_jobs(&mut ui.app);
    assert!(crate::document::same_snapshot(&ui.app.doc, &painted));
    ui.settle();
    ui.click(ui.text("Mask actions"));
    ui.click(ui.text("Enable mask"));
    finish_jobs(&mut ui.app);
    assert!(!ui.app.doc.layers[0].mask.as_ref().unwrap().enabled);
    assert_eq!(
        ui.app.doc.composite_transparent(),
        [17, 83, 201, 200].repeat(32 * 32)
    );
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.click(ui.text("Select"));
    ui.click(ui.text("From mask coverage"));
    finish_jobs(&mut ui.app);
    assert_eq!(ui.app.doc.selection_mask.as_ref().unwrap().at(16, 16), 64);
    ui.key(egui::Key::D, egui::Modifiers::CTRL);
    finish_jobs(&mut ui.app);
    ui.settle();
    ui.click(ui.text("Mask actions"));
    ui.click(ui.text("Enable mask"));
    finish_jobs(&mut ui.app);
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.key(egui::Key::J, egui::Modifiers::CTRL);
    finish_jobs(&mut ui.app);
    assert_eq!(ui.app.doc.layers.len(), 2);
    let active = ui.app.doc.active;
    let copied = ui.app.doc.layers[active].mask.as_ref().unwrap().id;
    assert_ne!(copied, first_mask);
    ui.app.focus_current_mask(true);
    let before_transform = ui.app.doc.clone();
    ui.key(egui::Key::T, egui::Modifiers::CTRL);
    ui.app.affine_settings = crate::affine::Settings {
        translation: [2.0, 1.0],
        sampling: crate::affine::Sampling::Nearest,
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while crate::document::same_snapshot(&ui.app.doc, &before_transform) {
        ui.app.poll_affine_preview();
        assert!(std::time::Instant::now() < deadline, "{}", ui.app.status);
        std::thread::yield_now();
    }
    ui.settle();
    ui.click(ui.text("Apply"));
    finish_jobs(&mut ui.app);
    assert_eq!(
        ui.app.doc.layers[active]
            .mask
            .as_ref()
            .unwrap()
            .coverage
            .at(18, 17),
        64
    );
    assert_eq!(
        ui.app.doc.layers[active].pixels,
        before_transform.layers[active].pixels
    );
    let expected = serde_json::to_value(&ui.app.doc).unwrap();
    let composite = ui.app.doc.composite_transparent();
    ui.app.path = Some(project.clone());
    ui.app.save(false);
    ui.app.export_to(png.clone(), true);
    finish_jobs(&mut ui.app);
    assert!(!ui.app.modified);
    assert_eq!(image::open(&png).unwrap().into_rgba8().as_raw(), &composite);
    crate::storage::save_recovery(
        &recovery,
        &crate::storage::Recovery {
            document: ui.app.doc.clone(),
            original_path: Some(project.clone()),
        },
    )
    .unwrap();
    assert!(
        ui.app
            .request_replace(crate::document_actions::Action::New(3, 2, 300.0))
    );
    ui.app.load_document(project.clone(), false);
    finish_jobs(&mut ui.app);
    assert_eq!(serde_json::to_value(&ui.app.doc).unwrap(), expected);
    assert_eq!(ui.app.doc.composite_transparent(), composite);
    assert!(!ui.app.modified && !ui.app.history.can_undo());
    assert!(ui.app.input_stroke_target().is_raster());
    assert!(
        ui.app
            .request_replace(crate::document_actions::Action::New(3, 2, 300.0))
    );
    ui.app.load_recovery(recovery);
    finish_jobs(&mut ui.app);
    assert_eq!(serde_json::to_value(&ui.app.doc).unwrap(), expected);
    assert!(ui.app.modified && ui.app.path.is_none());
    assert_eq!(ui.app.doc.composite_transparent(), composite);
}

#[test]
fn adjustment_menu_preview_apply_cancel_and_short_workspace() {
    let mut ui = Workspace::sized([768.0, 420.0]);
    ui.app.doc = crate::document::Document::new(8, 8);
    ui.app.doc.layers[0]
        .pixels
        .writer()
        .rgba_mut(0)
        .copy_from_slice(&[120, 40, 20, 255]);
    let original = ui.app.doc.clone();
    ui.settle();
    ui.click(ui.text("Filter"));
    ui.click(ui.text("Brightness / contrast…"));
    ui.app.adjustment.as_mut().unwrap().settings =
        crate::adjustments::Settings::BrightnessContrast {
            brightness: 30.0,
            contrast: 0.0,
        };
    finish_jobs(&mut ui.app);
    ui.settle();
    ui.text("Brightness");
    ui.text("Contrast");
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    assert!(ui.app.adjustment.is_some() && !ui.app.history.can_undo());
    ui.click(ui.text("Cancel"));
    assert!(ui.app.adjustment.is_none());
    assert!(crate::document::same_snapshot(&ui.app.doc, &original));
    ui.click(ui.text("Filter"));
    ui.click(ui.text("Hue / saturation…"));
    ui.app.adjustment.as_mut().unwrap().settings = crate::adjustments::Settings::HueSaturation {
        hue: 120.0,
        saturation: 0.0,
        lightness: 0.0,
    };
    finish_jobs(&mut ui.app);
    ui.settle();
    let expected = ui.app.doc.composite_transparent();
    ui.click(ui.text("Apply"));
    finish_jobs(&mut ui.app);
    assert!(ui.app.adjustment.is_none() && ui.app.history.can_undo());
    assert_eq!(ui.app.doc.composite_transparent(), expected);
    ui.app.undo();
    finish_jobs(&mut ui.app);
    assert_eq!(
        ui.app.doc.composite_transparent(),
        original.composite_transparent()
    );
    // A tall Levels panel must scroll above its pinned footer on a short screen.
    ui.size = [480.0, 320.0];
    ui.app.start_adjustment(crate::adjustments::Kind::Levels);
    finish_jobs(&mut ui.app);
    ui.settle();
    let cancel = ui.text("Cancel");
    assert!(cancel.y < 320.0);
    ui.click(cancel);
    assert!(ui.app.adjustment.is_none());
}

#[test]
fn brush_settings_remain_visible_in_short_scaled_workspace() {
    let mut ui = Workspace::sized([768.0, 420.0]);
    ui.click(ui.text("Round ink"));
    let at = ui.text("Brush settings…");
    assert!(at.y > 0.0 && at.y < 414.0);
    ui.click(at);
    assert!(ui.app.tool_panel_visible(&ui.ctx));
    assert!(!egui::Popup::is_any_open(&ui.ctx));
}

#[test]
fn canvas_size_dialog_supports_cancel_and_applies_dimensions_from_keyboard() {
    let mut ui = Workspace::sized([960.0, 700.0]);
    let before = serde_json::to_value(&ui.app.doc).unwrap();
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Canvas size…"));
    assert!(ui.app.canvas_resize.is_some());
    ui.click(ui.text("Cancel"));
    assert!(ui.app.canvas_resize.is_none());
    assert_eq!(serde_json::to_value(&ui.app.doc).unwrap(), before);
    assert!(!ui.app.history.can_undo());

    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Canvas size…"));
    ui.click(ui.text("1024 px"));
    ui.key(egui::Key::A, egui::Modifiers::CTRL);
    ui.frame(vec![egui::Event::Text("800".into())]);
    ui.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(ui.app.canvas_resize.unwrap().width, 800);
    ui.click(ui.text("Apply"));
    finish_jobs(&mut ui.app);
    assert_eq!([ui.app.doc.width, ui.app.doc.height], [800, 768]);
    assert!(ui.app.canvas_resize.is_none() && ui.app.canvas_edit_ticket.is_none());
    assert!(ui.app.history.can_undo());
    ui.app.undo();
    assert_eq!(serde_json::to_value(&ui.app.doc).unwrap(), before);
}

#[test]
fn selection_cropped_out_by_resize_can_be_deselected_from_the_menu() {
    let mut ui = Workspace::new();
    ui.app
        .request_replace(crate::document_actions::Action::New(5, 5, 300.0));
    ui.app.set_selection(Some(crate::selection::Selection {
        left: 3,
        top: 3,
        right: 5,
        bottom: 5,
    }));
    ui.app
        .dispatch_canvas_size(crate::document_edits::Edit::CanvasSize(
            crate::canvas_size::Settings {
                dpi: None,
                width: 1,
                height: 1,
                anchor: [0, 0],
            },
        ));
    finish_jobs(&mut ui.app);
    assert!(ui.app.doc.selection.is_none() && ui.app.doc.selection_mask.is_some());
    assert!(ui.app.status.contains("selection is empty"));
    ui.settle();
    ui.click(ui.text("Select"));
    ui.click(ui.text("Deselect"));
    finish_jobs(&mut ui.app);
    assert!(ui.app.doc.selection.is_none() && ui.app.doc.selection_mask.is_none());
}

#[test]
fn canvas_size_dialog_keeps_cancel_visible_on_a_short_scaled_viewport() {
    let mut ui = Workspace::sized([480.0, 320.0]);
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Canvas size…"));
    let at = ui.text("Cancel");
    assert!(at.x > 0.0 && at.x < 480.0 && at.y > 0.0 && at.y < 320.0);
    ui.click(at);
    assert!(ui.app.canvas_resize.is_none());
    assert!(!ui.app.modified && !ui.app.history.can_undo());
}

#[test]
fn compact_workspace_brush_and_hex_color_work_without_sidebars_or_artwork_shortcuts() {
    let mut ui = Workspace::new();
    assert!(!ui.app.tool_panel_visible(&ui.ctx));
    assert!(!ui.app.inspector_visible(&ui.ctx));
    ui.click(ui.text("Round ink"));
    ui.click(ui.text("G-pen"));
    assert_eq!(ui.app.brush.name, "G-pen");
    assert_eq!(ui.app.selected_brush, 1);
    assert!(!egui::Popup::is_any_open(&ui.ctx));
    ui.click(ui.text("G-pen"));
    ui.click(ui.text("Search names or tags"));
    assert!(ui.ctx.wants_keyboard_input());
    ui.key(egui::Key::A, egui::Modifiers::CTRL);
    ui.frame(vec![egui::Event::Text("pencil".into())]);
    ui.settle();
    assert!(egui::Popup::is_any_open(&ui.ctx));
    ui.click(ui.text("Pencil"));
    assert_eq!(ui.app.brush.name, "Pencil");
    assert!(!egui::Popup::is_any_open(&ui.ctx));
    ui.app.brush.size = 29.0;
    ui.click(ui.text("Pencil"));
    ui.click(ui.text("Pencil"));
    assert_eq!(ui.app.brush.size, ui.app.brushes[2].size);
    assert!(!egui::Popup::is_any_open(&ui.ctx));
    ui.click(ui.text("Color"));
    let _ = ui.text("Swatches");
    ui.click(ui.text("262C3B"));
    assert!(egui::Popup::is_any_open(&ui.ctx));
    assert!(ui.ctx.wants_keyboard_input());
    ui.key(egui::Key::A, egui::Modifiers::CTRL);
    ui.frame(vec![egui::Event::Text("F34".into())]);
    ui.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(ui.app.color, [255, 51, 68]);
    assert!(
        ui.app.doc.selection.is_none(),
        "Ctrl+A in a color field must not select artwork"
    );
    assert!(!ui.app.modified && !ui.app.history.can_undo());
    // The popup owns Escape and tool keys, rather than editing the canvas.
    ui.app.select_all();
    let selection = ui.app.doc.selection;
    ui.key(egui::Key::E, egui::Modifiers::NONE);
    assert!(ui.app.tool == crate::tools::Tool::Brush);
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!egui::Popup::is_any_open(&ui.ctx));
    assert_eq!(ui.app.doc.selection, selection);
}

pub(crate) fn finish_jobs(app: &mut Dudel) {
    let ctx = egui::Context::default();
    // Generous: a full test run keeps every core busy for minutes.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while app.adjustment_ticket.is_some()
        || app.retired_adjustment.is_some()
        || app.adjustment.as_ref().is_some_and(|p| !p.ready())
        || app.render_queue.busy()
        || app.save_job.is_some()
        || app.queued_save.is_some()
        || app.export_job.is_some()
        || app.queued_export.is_some()
        || app.load_job.is_some()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "Workflow did not settle: {}",
            app.status
        );
        let _ = ctx.run(Default::default(), |ctx| {
            app.pump_render_queue(ctx);
            app.poll_save(ctx);
            app.poll_export(ctx);
            app.poll_load(ctx);
            app.poll_adjustment(ctx);
        });
        std::thread::yield_now();
    }
}

fn draw(app: &mut Dudel, point: [f32; 2]) {
    assert!(app.begin_canvas_stroke(crate::stroke_buffer::Settings {
        target: crate::paint_target::Target::Raster,
        brush: app.brush.clone(),
        color: app.color,
        secondary: app.color,
        erase: false,
        layer: app.doc.active,
        symmetry: Default::default(),
    }));
    app.deliver_canvas_dabs(vec![crate::stroke::Sample {
        x: point[0],
        y: point[1],
        pressure: 1.0,
        ..Default::default()
    }]);
    app.finish_painted_stroke();
}

#[test]
fn layered_illustration_selection_move_undo_save_reopen_and_export_preserve_artwork() {
    use crate::document_edits::{Edit, Property, Target};
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("Illustration.dudel");
    let png = directory.path().join("Illustration.png");
    let mut app = Dudel::default();
    assert!(app.request_replace(crate::document_actions::Action::New(96, 80, 300.0)));
    app.choose_brush(2);
    app.brush.size = 6.0;
    app.color = [75, 80, 110];
    draw(&mut app, [22.0, 18.0]);
    // Creating and painting another layer must work before the first settles.
    app.new_layer();
    app.choose_brush(0);
    app.brush.size = 8.0;
    app.color = [20, 25, 35];
    draw(&mut app, [40.0, 35.0]);
    finish_jobs(&mut app);
    assert_eq!(app.doc.layers.len(), 2);
    assert_eq!(app.doc.active, 1);
    assert_ne!(app.doc.layers[0].pixels, app.doc.layers[1].pixels);
    app.renaming = Some(1);
    app.rename_draft = "Ink and color".into();
    app.finish_layer_rename(true);

    assert!(app.dispatch_document_edit(
        Edit::SelectionPolygon {
            points: vec![[30.0, 26.0], [68.0, 30.0], [59.0, 61.0], [33.0, 55.0]],
            mode: crate::selection_mask::Combine::Replace,
        },
        "Selected",
        "Unchanged"
    ));
    finish_jobs(&mut app);
    assert!(app.doc.selection_mask.is_some());
    let target = app.doc.layers[app.doc.active].id;
    assert!(app.dispatch_document_edit(
        Edit::FillTarget {
            target,
            source: crate::fill::Source::Active,
            point: [50, 43],
            color: [100, 170, 205],
            opacity: 1.0,
            tolerance: 0,
            options: Default::default(),
        },
        "Colored",
        "Unchanged"
    ));
    finish_jobs(&mut app);
    let before_move = app.doc.clone();
    assert!(app.dispatch_document_edit(
        Edit::MoveTarget {
            target,
            offset: [4, 3]
        },
        "Moved",
        "Unchanged"
    ));
    finish_jobs(&mut app);
    let after_move = app.doc.clone();
    assert_ne!(before_move.layers[1].pixels, after_move.layers[1].pixels);
    app.undo();
    finish_jobs(&mut app);
    assert_eq!(app.doc.layers[1].pixels, before_move.layers[1].pixels);
    assert_eq!(app.doc.selection_mask, before_move.selection_mask);
    app.redo();
    finish_jobs(&mut app);
    assert_eq!(app.doc.layers[1].pixels, after_move.layers[1].pixels);
    assert!(app.dispatch_document_edit(
        Edit::Property {
            target: Target::Identity(target),
            property: Property::Opacity(0.7),
        },
        "Opacity changed",
        "Unchanged"
    ));
    let before_group = app.doc.composite_transparent();
    app.group_into_folder();
    finish_jobs(&mut app);
    assert!(app.doc.layers.iter().any(|layer| layer.folder));
    assert_eq!(app.doc.composite_transparent(), before_group);

    app.grid.visible = true;
    app.guide_lines.push(crate::guides::GuideLine {
        vertical: true,
        position: 24.0,
    });
    app.track_guide_changes();
    let expected_guides = app.guides_record(&app.doc);
    let expected_document = serde_json::to_value(&app.doc).unwrap();
    let expected_png = app.doc.composite_transparent();
    app.path = Some(project.clone()); // Native save dialog's chosen destination.
    app.save(false);
    app.export_to(png.clone(), true);
    finish_jobs(&mut app);
    assert!(!app.modified);
    assert_eq!(app.path.as_ref(), Some(&project));
    assert_eq!(
        image::open(&png).unwrap().into_rgba8().as_raw(),
        &expected_png
    );

    assert!(app.request_replace(crate::document_actions::Action::New(3, 2, 300.0)));
    app.load_document(project.clone(), false);
    finish_jobs(&mut app);
    assert!(app.unsaved_action.is_none());
    assert_eq!(serde_json::to_value(&app.doc).unwrap(), expected_document);
    assert_eq!(app.guides_record(&app.doc), expected_guides);
    assert_eq!(app.path.as_ref(), Some(&project));
    assert!(!app.modified);
    assert!(
        !app.history.can_undo(),
        "A reopened project starts a new editing history"
    );
    app.export_to(directory.path().join("Reopened.png"), false);
    finish_jobs(&mut app);
    assert_eq!(
        image::open(directory.path().join("Reopened.png"))
            .unwrap()
            .into_rgba8()
            .as_raw(),
        &app.doc.composite()
    );
    assert!(!app.modified && app.path.as_ref() == Some(&project));
}

#[test]
fn text_survives_save_reopen_editing_again_and_every_export() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("Poster.dudel");
    let mut app = Dudel::default();
    assert!(app.request_replace(crate::document_actions::Action::New(240, 120, 300.0)));
    app.text_style.font = crate::text_render::TEST_FONT.into();
    app.text_style.size = 32.0;
    app.tool = crate::tools::Tool::Text;
    app.color = [30, 60, 120];
    app.begin_new_text([20.0, 20.0], Some(200.0), None);
    app.text_edit.as_mut().unwrap().draft.string = "Hemlo there".into();
    app.settle_text_draft();
    app.set_text_outline(Some((3.0, [255, 255, 255])));
    app.finish_text_edit();
    let index = app.doc.active;
    let record = app.doc.layers[index].text.clone().unwrap();
    let effects = app.doc.layers[index].effects.clone();
    assert!(!effects.is_empty(), "the outline is a layer effect");

    app.path = Some(project.clone());
    app.save(false);
    finish_jobs(&mut app);
    assert!(app.request_replace(crate::document_actions::Action::New(3, 2, 300.0)));
    app.load_document(project.clone(), false);
    finish_jobs(&mut app);
    assert_eq!(app.doc.layers[index].text.as_ref(), Some(&record));
    assert_eq!(app.doc.layers[index].effects, effects);

    // Still text: it opens, takes more typing, and finishes as one step.
    app.begin_text_edit(index);
    let edit = app.text_edit.as_mut().unwrap();
    edit.draft.string.push('!');
    app.settle_text_draft();
    app.finish_text_edit();
    assert_eq!(
        app.doc.layers[index].text.as_ref().unwrap().string,
        "Hemlo there!"
    );
    assert_eq!(app.doc.layers[index].effects, effects);
    let edited = app.doc.clone();
    app.undo();
    assert_eq!(app.doc.layers[index].text.as_ref(), Some(&record));
    app.redo();
    assert_eq!(app.doc.composite(), edited.composite());

    // Every export shows the text as drawn.
    let shown = app.doc.composite_transparent();
    let png = directory.path().join("Poster.png");
    app.export_to(png.clone(), true);
    finish_jobs(&mut app);
    assert_eq!(image::open(&png).unwrap().into_rgba8().as_raw(), &shown);
    for name in ["Poster.jpg", "Poster.webp", "Poster.bmp", "Poster.gif"] {
        let path = directory.path().join(name);
        app.export_to(path.clone(), false);
        finish_jobs(&mut app);
        let image = image::open(&path).unwrap().into_rgba8();
        assert_eq!(image.dimensions(), (240, 120), "{name}");
    }
    let psd = directory.path().join("Poster.psd");
    app.export_psd_to(psd.clone(), crate::psd_export::Effects::Editable);
    finish_jobs(&mut app);
    let back = crate::psd_import::import(&psd, &|| false).unwrap().document;
    assert_eq!(back.composite(), app.doc.composite());
}

#[test]
fn the_export_window_shows_only_what_the_format_can_do() {
    use crate::export_options::Format;
    let mut w = Workspace::new();
    w.key(egui::Key::E, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    w.settle();
    assert!(w.app.export_window.open, "Ctrl+Shift+E opens it");
    let shown = |w: &Workspace, text: &str| {
        w.output
            .shapes
            .iter()
            .any(|s| format!("{:?}", s.shape).contains(text))
    };
    assert!(shown(&w, "Keep transparency"), "PNG can keep it");
    assert!(!shown(&w, "Quality"));
    w.app.export_settings.format = Format::Jpeg;
    w.settle();
    assert!(shown(&w, "Quality"), "JPEG has a quality");
    assert!(!shown(&w, "Keep transparency"), "and no transparency");
    assert!(shown(&w, "become white"), "so it says what happens instead");
    w.click(w.text("Color"));
    w.settle();
    assert!(w.app.export_settings.background.is_some());
    w.click(w.text("Cancel"));
    w.settle();
    assert!(!w.app.export_window.open);
    assert!(!w.app.modified, "choosing settings changes no artwork");
    assert_eq!(
        w.app.export_settings.format,
        Format::Jpeg,
        "and they're remembered"
    );
}

#[test]
fn export_again_repeats_the_last_export_with_its_settings() {
    use crate::export_options::{ExportSettings, Format};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Picture.jpg");
    let mut w = Workspace::new();
    // With nothing exported yet, Export again asks what to export.
    w.key(egui::Key::R, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    w.settle();
    assert!(w.app.export_window.open);
    w.click(w.text("Cancel"));
    w.settle();
    let settings = ExportSettings {
        format: Format::Jpeg,
        quality: 40,
        background: Some([0, 0, 255]),
        ..Default::default()
    };
    w.app.export_image(path.clone(), settings);
    finish_jobs(&mut w.app);
    let blue = |path: &std::path::Path| {
        let image = image::open(path).unwrap().into_rgb8();
        let p = image.get_pixel(0, 0);
        p[2] > 200 && p[0] < 60 && p[1] < 60
    };
    assert!(
        blue(&path),
        "the empty canvas flattened onto the background"
    );
    let first = std::fs::read(&path).unwrap();
    // Paint, then export again: same file, same settings, new picture.
    let width = w.app.doc.width;
    w.app.doc.layers[0]
        .pixels
        .writer()
        .rgba_mut(width * 40 + 40)
        .copy_from_slice(&[255, 0, 0, 255]);
    w.app.changed();
    let modified = w.app.modified;
    w.key(egui::Key::R, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    finish_jobs(&mut w.app);
    w.settle();
    assert!(!w.app.export_window.open, "no questions the second time");
    let again = std::fs::read(&path).unwrap();
    assert_ne!(again, first);
    assert!(blue(&path), "still on the blue background");
    assert_eq!(
        w.app.modified, modified,
        "exporting doesn't save or dirty the project"
    );
    assert_eq!(w.app.last_export.as_ref().unwrap().settings, settings);
}

impl Workspace {
    /// The pen's side button, or a right-click, at `at` on screen.
    fn side_button(&mut self, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![egui::Event::PointerMoved(at), button(true)]);
        self.frame(vec![button(false)]);
        self.settle();
    }
}

#[test]
fn the_side_button_opens_a_ring_of_favorites_colors_and_commands() {
    let mut w = Workspace::new();
    w.app.brushes[1].favorite = true;
    w.app.brushes[2].favorite = true;
    w.app.recent_colors = vec![[200, 30, 30], [30, 200, 30]];
    let center = w.app.canvas_area.center();
    w.side_button(center);
    assert!(w.app.quick_menu.is_some(), "the side button opens it");
    let name: String = w.app.brushes[2].name.chars().take(11).collect();
    for label in [name.as_str(), "Undo", "Redo", "Eraser", "Flip"] {
        let _ = w.text(label);
    }
    // A brush on the ring is chosen in one tap, and the ring closes.
    w.click(w.text(&name));
    w.settle();
    assert_eq!(w.app.selected_brush, 2);
    assert!(w.app.quick_menu.is_none());
    // Commands in the middle run like their menu items.
    w.side_button(center);
    let mirrored = w.app.mirror;
    w.click(w.text("Flip"));
    w.settle();
    assert_ne!(w.app.mirror, mirrored);
    // Esc and the side button again close it, choosing nothing.
    w.side_button(center);
    w.key(egui::Key::Escape, Default::default());
    assert!(w.app.quick_menu.is_none());
    w.side_button(center);
    w.side_button(center);
    assert!(w.app.quick_menu.is_none());
    assert!(!w.app.modified, "nothing on the ring touches the artwork");
}

#[cfg(windows)]
#[test]
fn the_windows_pen_side_button_opens_the_ring_once() {
    let mut w = Workspace::new();
    let center = w.app.canvas_area.center();
    let ppp = w.ctx.pixels_per_point();
    let px = [center.x * ppp, center.y * ppp];
    // Windows gives the pen to winit as a touch, so egui sees no right-click
    // of its own; the pen reader reports the side button instead. A driver
    // that also sends a right-click must not close the ring straight away.
    let echo = |pressed| egui::Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    w.app.input.test_side_button(true, px);
    w.frame(vec![echo(true)]);
    w.app.input.test_side_button(false, px);
    w.frame(vec![echo(false)]);
    w.settle();
    let menu = w.app.quick_menu.expect("the side button opens the ring");
    assert!(menu.center.distance(center) < 1.0, "under the pen");
    // Pressing it again closes it.
    w.app.input.test_side_button(true, px);
    w.frame(vec![]);
    w.app.input.test_side_button(false, px);
    w.frame(vec![]);
    w.settle();
    assert!(w.app.quick_menu.is_none());
}

#[test]
fn a_press_that_closes_the_ring_never_paints() {
    let mut w = Workspace::new();
    let center = w.app.canvas_area.center();
    w.side_button(center);
    let menu = w.app.quick_menu.unwrap();
    let before = w.app.doc.layers[w.app.doc.active].pixels.clone();
    let can_undo = w.app.history.can_undo();
    // Far outside the ring, a real stroke: press, drag and lift.
    let away = menu.center + egui::vec2(-260.0, 120.0);
    let sample = |p: egui::Pos2| crate::stroke::Sample {
        x: p.x,
        y: p.y,
        pressure: 1.0,
        ..Default::default()
    };
    let button = |pressed| egui::Event::PointerButton {
        pos: away,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    use crate::input::Packet;
    w.frame_packets(
        vec![egui::Event::PointerMoved(away), button(true)],
        &[Packet::Start(sample(away))],
    );
    let along = away + egui::vec2(40.0, 10.0);
    w.frame_packets(
        vec![egui::Event::PointerMoved(along)],
        &[Packet::Move(sample(along))],
    );
    w.frame_packets(vec![button(false)], &[Packet::End(sample(along))]);
    w.settle();
    finish_jobs(&mut w.app);
    assert!(w.app.quick_menu.is_none(), "a press outside closes it");
    assert!(
        w.app.doc.layers[w.app.doc.active].pixels == before,
        "and paints nothing"
    );
    assert_eq!(w.app.history.can_undo(), can_undo);
}

#[test]
fn holding_the_side_button_sliding_and_letting_go_picks_from_the_ring() {
    let mut w = Workspace::new();
    w.app.brushes[1].favorite = true;
    w.app.brushes[2].favorite = true;
    let center = w.app.canvas_area.center();
    let side = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(center), side(center, true)]);
    w.settle();
    assert!(w.app.quick_menu.is_some(), "the press opens it");
    let name = w.app.brushes[2].name.clone();
    let on = w.text(&name);
    w.frame(vec![egui::Event::PointerMoved(on)]);
    w.frame(vec![side(on, false)]);
    w.settle();
    assert_eq!(w.app.selected_brush, 2, "letting go on a brush picks it");
    assert!(w.app.quick_menu.is_none());
}

#[test]
fn the_ring_picks_a_recent_color_and_stays_shut_while_typing() {
    let mut w = Workspace::new();
    w.app.recent_colors = vec![[200, 30, 30], [30, 200, 30]];
    let center = w.app.canvas_area.center();
    w.side_button(center);
    let menu = w.app.quick_menu.unwrap();
    // The first recent color sits at the top of the middle band.
    w.click(
        menu.center
            - egui::vec2(
                0.0,
                crate::quick_menu::Ring::new(Default::default()).color_ring(),
            ),
    );
    w.settle();
    assert_eq!(w.app.color, [200, 30, 30]);
    assert!(w.app.quick_menu.is_none());
    // Not while text is being typed: the side button belongs to it.
    w.app.text_style.font = crate::text_render::TEST_FONT.into();
    w.key(egui::Key::T, egui::Modifiers::NONE);
    w.settle();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    assert!(w.app.text_edit.is_some());
    w.side_button(center);
    assert!(w.app.quick_menu.is_none());
}

#[test]
fn toolbar_symmetry_popup_stays_open_while_its_label_grows() {
    // These widths fit the bar with "Symmetry" but not "Symmetry: Four-way";
    // a label naming the mode collapsed the bar and closed the popup.
    // (The Shape button moved them up from 950–1030 and 1430–1470.)
    for width in [1040.0, 1050.0, 1060.0, 1480.0, 1490.0] {
        let mut w = Workspace::sized([width, 800.0]);
        w.app.select_tool(crate::tools::Tool::Brush);
        w.settle();
        w.click(w.text("Symmetry"));
        w.click(w.text("Four-way"));
        assert!(egui::Popup::is_any_open(&w.ctx), "closed at {width}");
        w.click(w.text("Layer symmetry override"));
        w.click(w.text("Radial"));
        assert!(egui::Popup::is_any_open(&w.ctx), "closed at {width}");
        assert_eq!(w.app.active_symmetry().mode, crate::symmetry::Mode::Radial);
    }
}

#[test]
fn invert_selection_reverses_coverage_from_menu_shortcut_and_plugin() {
    let mut w = Workspace::sized([1280., 800.]);
    w.app.doc = crate::document::Document::new(4, 4);
    w.app.invert_selection();
    assert_eq!(w.app.status, "Nothing is selected to invert");
    let rect = crate::selection::Selection {
        left: 1,
        top: 1,
        right: 3,
        bottom: 3,
    };
    w.app.set_selection(Some(rect));
    w.app.flush_render_queue();
    w.settle();
    w.key(egui::Key::I, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    w.app.flush_render_queue();
    assert!(
        w.app.tool != crate::tools::Tool::Picker,
        "Ctrl+Shift+I is not I"
    );
    let mask = w.app.doc.selection_mask.clone().unwrap();
    for (x, y) in [(0, 0), (3, 3), (1, 1), (2, 2)] {
        let inside = (1..3).contains(&x) && (1..3).contains(&y);
        assert_eq!(mask.at(x, y), if inside { 0 } else { 255 }, "{x},{y}");
    }
    assert_eq!(
        w.app.doc.selection,
        Some(crate::selection::Selection {
            left: 0,
            top: 0,
            right: 4,
            bottom: 4
        })
    );
    // Soft edges stay soft: coverage 64 becomes 191.
    let mut coverage = vec![0; 16];
    coverage[5] = 64;
    w.app.dispatch_document_edit(
        crate::document_edits::Edit::SelectionMask(Some(
            crate::selection_mask::Mask::from_coverage(4, 4, coverage).unwrap(),
        )),
        "",
        "",
    );
    w.app.flush_render_queue();
    w.click(w.text("Select"));
    w.click(w.text("Invert selection"));
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.selection_mask.as_ref().unwrap().at(1, 1), 191);
    assert_eq!(w.app.doc.selection_mask.as_ref().unwrap().at(0, 0), 255);
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.selection_mask.as_ref().unwrap().at(1, 1), 64);
    // Inverting everything leaves nothing selected.
    w.app.select_all();
    w.app.flush_render_queue();
    w.app.extensions.push(crate::extensions::Installed {
        package: serde_json::from_str(include_str!("../plugins/example-studio-kit.dudelplugin"))
            .unwrap(),
        enabled: true,
    });
    w.app
        .run_extension_command("dudel-studio-kit", "invert-selection");
    w.app.flush_render_queue();
    assert!(w.app.doc.selection.is_none() && w.app.doc.selection_mask.is_none());
}

#[test]
fn installed_filters_run_from_the_filter_menu() {
    let mut w = Workspace::sized([1280., 800.]);
    w.app.doc = crate::document::Document::new(1, 1);
    w.app.doc.layers[0].pixels = vec![10, 30, 200, 255].into();
    for (source, enabled) in [
        (
            include_str!("../plugins/example-wasm-invert.dudelplugin"),
            true,
        ),
        (
            include_str!("../plugins/example-studio-kit.dudelplugin"),
            true,
        ),
        (include_str!("../plugins/example-invert.dudelplugin"), false),
    ] {
        w.app.extensions.push(crate::extensions::Installed {
            package: serde_json::from_str(source).unwrap(),
            enabled,
        });
    }
    w.settle();
    w.click(w.text("Filter"));
    w.text("Invert colors");
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.text("Example invert")))
            .is_err(),
        "disabled packages are not listed"
    );
    w.click(w.text("WASM invert"));
    assert!(!egui::Popup::is_any_open(&w.ctx), "the menu closes");
    for _ in 0..200 {
        if w.app.filter_job.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        w.app.poll_filter(&w.ctx);
    }
    assert!(w.app.filter_job.is_none(), "{}", w.app.status);
    w.app.flush_render_queue();
    assert_eq!(&w.app.doc.layers[0].pixels[..], &[245, 225, 55, 255]);
}

#[test]
fn new_canvas_saves_presets_and_remembers_recent_sizes() {
    let mut w = Workspace::new();
    w.app.open_new_canvas();
    w.settle();
    w.click(w.text("Full HD"));
    w.click(w.text("Save as preset…"));
    w.frame(vec![egui::Event::Text("Stream overlay".into())]);
    w.key(egui::Key::Enter, Default::default());
    assert!(w.app.new_canvas, "naming a preset does not create a canvas");
    let presets = &w.app.new_canvas_form.prefs.presets;
    assert_eq!(presets.len(), 1);
    assert_eq!(
        (
            presets[0].name.as_str(),
            presets[0].width,
            presets[0].height
        ),
        ("Stream overlay", 1920, 1080)
    );
    w.click(w.text("Sketch"));
    w.click(w.text("Stream overlay"));
    assert_eq!(w.app.new_canvas_form.dimensions(), Ok([1920, 1080]));
    w.click(w.text("Create canvas"));
    w.settle();
    assert!(!w.app.new_canvas);
    assert_eq!((w.app.doc.width, w.app.doc.height), (1920, 1080));
    assert_eq!(w.app.new_canvas_form.prefs.recent[0].width, 1920);
    // Presets and recent sizes survive a restart; invalid entries do not.
    let source = w.app.encode_preferences().unwrap();
    let mut restored = crate::Dudel::default();
    restored.restore_preferences_source(&source);
    assert_eq!(restored.new_canvas_form.prefs, w.app.new_canvas_form.prefs);
    let mut prefs = w.app.new_canvas_form.prefs.clone();
    prefs.presets[0].width = 0;
    prefs.recent[0].dpi = f64::NAN;
    let prefs = prefs.sanitized();
    assert!(prefs.presets.is_empty() && prefs.recent.is_empty());
}

#[test]
fn settings_search_finds_settings_across_pages_by_keyword() {
    let mut w = Workspace::sized([1280., 800.]);
    w.app.settings_open = true;
    w.settle();
    w.text("Show workspace panels");
    w.click(w.text("Search settings"));
    w.frame(vec![egui::Event::Text("wacom".into())]);
    w.settle();
    w.text("Use native pen input");
    let hidden = |w: &Workspace, text: &str| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.text(text))).is_err()
    };
    assert!(hidden(&w, "Show workspace panels"));
    assert!(hidden(&w, "Reset this page…"));
    w.click(w.text("Clear"));
    w.text("Show workspace panels");
    w.click(w.text("Reset this page…"));
    assert!(w.app.dialogs.open(), "resetting asks first");
}

impl Workspace {
    /// The Text tool on a blank project, with a font every machine has.
    fn text_tool() -> Self {
        let mut w = Self::new();
        w.app.text_style.font = crate::text_render::TEST_FONT.into();
        w.key(egui::Key::T, egui::Modifiers::NONE);
        w.settle();
        assert!(w.app.tool == crate::tools::Tool::Text);
        w
    }
    fn press_text_tool(&mut self, from: [f32; 2], to: [f32; 2]) {
        let sample = |p: [f32; 2]| {
            let at = self
                .app
                .view(self.app.canvas_area)
                .to_screen(egui::pos2(p[0], p[1]));
            crate::stroke::Sample {
                x: at.x,
                y: at.y,
                ..Default::default()
            }
        };
        let (from, to) = (sample(from), sample(to));
        self.frame_packets(
            vec![egui::Event::PointerMoved(egui::pos2(to.x, to.y))],
            &[
                crate::input::Packet::Start(from),
                crate::input::Packet::End(to),
            ],
        );
        self.settle();
    }
    fn type_text(&mut self, words: &str) {
        self.frame(vec![egui::Event::Text(words.into())]);
        self.app.settle_text_draft();
    }
    fn draft(&self) -> String {
        let index = self.app.doc.active;
        let text = self.app.doc.layers[index].text.as_ref();
        text.map_or_else(String::new, |text| text.string.clone())
    }
}

#[test]
fn typing_in_the_text_tool_draws_live_and_finishes_as_one_step() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    assert!(w.ctx.wants_keyboard_input(), "typing starts at once");
    w.type_text("Hem");
    w.type_text("lo");
    assert_eq!(w.draft(), "Hemlo", "the canvas follows typing");
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    assert!(w.app.text_edit.is_none());
    assert_eq!(w.draft(), "Hemlo");
    assert_eq!(w.app.doc.layers.len(), 2);
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(
        w.app.doc.layers.len(),
        1,
        "one undo removes the whole session"
    );
}

#[test]
fn ctrl_enter_during_a_slow_drawing_finishes_without_freezing() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hem");
    w.app.text_drawer.hold(true);
    w.frame(vec![egui::Event::Text("lo".into())]);
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    assert!(w.app.text_finishing(), "the drawing isn't in yet");
    // Frames keep coming, and a press meanwhile starts nothing.
    let far = [w.app.doc.width as f32 - 5.0, w.app.doc.height as f32 - 5.0];
    w.press_text_tool(far, far);
    assert!(w.app.text_finishing());
    assert_eq!(w.app.doc.layers.len(), 2);
    w.app.text_drawer.hold(false);
    for _ in 0..5000 {
        w.frame(vec![]);
        if w.app.text_edit.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(w.app.text_edit.is_none());
    assert_eq!(w.draft(), "Hemlo");
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(w.app.doc.layers.len(), 1, "still one undo step");
}

#[test]
fn bold_underline_and_color_change_only_the_selected_words() {
    use crate::text_layer::{Marks, Span};
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo world");
    // Shift+Left five times selects "world".
    for _ in 0..5 {
        w.key(egui::Key::ArrowLeft, egui::Modifiers::SHIFT);
    }
    w.click(w.text("B"));
    w.click(w.text("U"));
    w.app.color = [200, 30, 30];
    w.settle();
    w.app.settle_text_draft();
    let marked = Marks {
        bold: Some(true),
        underline: Some(true),
        color: Some([200, 30, 30]),
        ..Default::default()
    };
    let draft = &w.app.text_edit.as_ref().unwrap().draft;
    assert_eq!(
        draft.spans,
        vec![Span {
            start: 6,
            end: 11,
            marks: marked
        }]
    );
    assert!(!draft.format.underline, "the rest isn't underlined");
    // Typing at the end of the bold word carries on in bold.
    w.key(egui::Key::End, egui::Modifiers::NONE);
    w.type_text("s");
    let draft = &w.app.text_edit.as_ref().unwrap().draft;
    assert_eq!(draft.string, "Hemlo worlds");
    assert_eq!(draft.spans[0].end, 12);
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    assert!(w.app.text_edit.is_none());
    let index = w.app.doc.active;
    let text = w.app.doc.layers[index].text.clone().unwrap();
    assert_eq!(text.spans.len(), 1);
    // The red is in the layer's pixels, and not everywhere.
    let pixels = &w.app.doc.layers[index].pixels;
    let colors: std::collections::HashSet<[u8; 3]> = (0..w.app.doc.width * w.app.doc.height)
        .map(|p| pixels.rgba(p))
        .filter(|p| p[3] == 255)
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    assert!(
        colors.contains(&[200, 30, 30]) && colors.len() >= 2,
        "{colors:?}"
    );
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(w.app.doc.layers.len(), 1, "one undo step");
}

#[test]
fn bold_with_nothing_selected_still_changes_the_whole_text() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo world");
    for _ in 0..5 {
        w.key(egui::Key::ArrowLeft, egui::Modifiers::SHIFT);
    }
    w.click(w.text("U"));
    // Deselect, then underline everything: the marks give way to it.
    w.key(egui::Key::End, egui::Modifiers::NONE);
    w.click(w.text("U"));
    w.settle();
    w.app.settle_text_draft();
    let draft = &w.app.text_edit.as_ref().unwrap().draft;
    assert!(draft.format.underline);
    assert!(draft.spans.is_empty(), "{:?}", draft.spans);
}

#[test]
fn tool_and_view_keys_type_into_the_text_editor() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    let zoom = w.app.zoom;
    for (key, letter) in [
        (egui::Key::B, "b"),
        (egui::Key::E, "e"),
        (egui::Key::R, "r"),
        (egui::Key::F, "f"),
        (egui::Key::Space, " "),
    ] {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        w.frame(vec![event(true), egui::Event::Text(letter.into())]);
        w.frame(vec![event(false)]);
        w.app.settle_text_draft();
        assert!(w.app.tool == crate::tools::Tool::Text, "{letter}");
        assert!(w.app.quick_resize.is_none(), "{letter}");
    }
    assert_eq!(w.draft(), "berf ");
    assert_eq!(w.app.zoom, zoom);
}

#[test]
fn escape_leaves_the_project_as_it_was() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    w.settle();
    assert!(w.app.text_edit.is_none());
    assert_eq!(w.app.doc.layers.len(), 1);
    assert!(!w.app.history.can_undo());
    assert!(!w.app.modified);
}

#[test]
fn clicking_away_finishes_and_clicking_text_edits_it() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    let far = [w.app.doc.width as f32 - 5.0, w.app.doc.height as f32 - 5.0];
    w.press_text_tool(far, far);
    assert!(w.app.text_edit.is_none());
    assert_eq!(w.draft(), "Hemlo");
    w.press_text_tool([50.0, 50.0], [50.0, 50.0]);
    assert!(w.app.text_edit.is_some(), "a click on text edits it");
    assert_eq!(w.app.doc.layers.len(), 2, "and adds no layer");
    w.type_text("!");
    assert!(w.draft().contains('!'));
}

#[test]
fn another_tool_finishes_open_text() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    w.click(w.text("Done"));
    assert!(w.app.text_edit.is_none());
    w.press_text_tool([50.0, 50.0], [50.0, 50.0]);
    w.type_text("!");
    w.app.select_tool(crate::tools::Tool::Brush);
    w.settle();
    assert!(
        w.app.text_edit.is_none(),
        "leaving the tool finishes the text"
    );
    assert!(w.draft().contains('!'));
}

#[test]
fn text_layers_can_be_rasterized_from_the_editing_strip_and_painted_on() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    w.settle();
    assert_eq!(w.app.doc.paint_blocker(), Some(crate::text_layer::BLOCKER));
    w.click(w.text("Rasterize"));
    assert!(w.app.doc.layers[w.app.doc.active].text.is_none());
    assert_eq!(w.app.doc.paint_blocker(), None);
}

#[test]
fn text_options_stay_on_screen_at_compact_sizes() {
    for size in [[1280.0, 720.0], [960.0, 700.0], [720.0, 560.0]] {
        let mut w = Workspace::sized(size);
        w.app.text_style.font = crate::text_render::TEST_FONT.into();
        w.key(egui::Key::T, egui::Modifiers::NONE);
        w.settle();
        let at = w.text("Right");
        assert!(at.x < size[0], "{size:?}");
    }
}

/// A finished "Hemlo" at (40, 40), with the given tool selected.
fn text_on_canvas(tool: crate::tools::Tool) -> Workspace {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    w.app.select_tool(tool);
    w.settle();
    w
}

impl Workspace {
    fn text_record(&self) -> crate::text_layer::TextLayer {
        let layer = &self.app.doc.layers[self.app.doc.active];
        layer.text.clone().expect("the layer is still text")
    }
    /// A press, one move and a release, frame by frame as a pen would.
    fn pen_drag(&mut self, from: [f32; 2], to: [f32; 2]) {
        let sample = |w: &Self, p: [f32; 2]| {
            let at = w
                .app
                .view(w.app.canvas_area)
                .to_screen(egui::pos2(p[0], p[1]));
            crate::stroke::Sample {
                x: at.x,
                y: at.y,
                ..Default::default()
            }
        };
        let (a, b) = (sample(self, from), sample(self, to));
        let pos = |s: crate::stroke::Sample| egui::pos2(s.x, s.y);
        let button = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame_packets(
            vec![egui::Event::PointerMoved(pos(a)), button(pos(a), true)],
            &[crate::input::Packet::Start(a)],
        );
        self.frame_packets(
            vec![egui::Event::PointerMoved(pos(b))],
            &[crate::input::Packet::Move(b)],
        );
        self.frame_packets(vec![button(pos(b), false)], &[crate::input::Packet::End(b)]);
        self.finish_geometry();
    }
    fn finish_geometry(&mut self) {
        for _ in 0..200 {
            self.frame(vec![]);
            if !self.app.render_queue.busy()
                && self.app.pending_move.is_none()
                && self.app.move_drag.is_none()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.app.flush_render_queue();
        self.settle();
    }
    /// Open Free transform and let its preview reach `settings`.
    fn free_transform(&mut self, settings: crate::affine::Settings) {
        self.app.toggle_free_transform();
        self.settle();
        self.app.affine_settings = settings;
        for _ in 0..200 {
            self.frame(vec![]);
            if self.app.affine_preview_settled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[test]
fn the_move_tool_carries_text_and_undoes_in_one_step() {
    let mut w = text_on_canvas(crate::tools::Tool::Move);
    w.pen_drag([60.0, 60.0], [90.0, 80.0]);
    let text = w.text_record();
    assert_eq!(text.start, [70.0, 60.0]);
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.finish_geometry();
    assert_eq!(w.text_record().start, [40.0, 40.0]);
}

#[test]
fn the_pointer_drags_text_and_double_clicks_open_it() {
    let mut w = text_on_canvas(crate::tools::Tool::Pointer);
    let pan = w.app.pan;
    w.pen_drag([60.0, 60.0], [90.0, 80.0]);
    assert_eq!(w.text_record().start, [70.0, 60.0]);
    assert_eq!(w.app.pan, pan, "dragging text doesn't pan");
    w.app.text_click = None;
    w.press_text_tool([90.0, 80.0], [90.0, 80.0]);
    assert!(w.app.text_edit.is_none(), "one press only takes hold");
    w.press_text_tool([90.0, 80.0], [90.0, 80.0]);
    assert!(
        w.app.text_edit.is_some(),
        "the second press opens the editor"
    );
    assert!(w.app.tool == crate::tools::Tool::Text);
}

#[test]
fn the_pointer_still_pans_away_from_text() {
    let mut w = text_on_canvas(crate::tools::Tool::Pointer);
    let far = [
        w.app.doc.width as f32 - 20.0,
        w.app.doc.height as f32 - 20.0,
    ];
    let pan = w.app.pan;
    w.pen_drag(far, [far[0] - 60.0, far[1] - 60.0]);
    assert_ne!(w.app.pan, pan);
    assert_eq!(w.text_record().start, [40.0, 40.0]);
}

#[test]
fn drawing_tools_never_move_text() {
    let mut w = text_on_canvas(crate::tools::Tool::Brush);
    w.pen_drag([60.0, 60.0], [90.0, 80.0]);
    assert_eq!(w.text_record().start, [40.0, 40.0]);
}

#[test]
fn free_transform_scales_and_turns_text_without_asking() {
    let mut w = text_on_canvas(crate::tools::Tool::Move);
    w.free_transform(crate::affine::Settings {
        scale_percent: [150.0, 150.0],
        angle_degrees: 20.0,
        ..Default::default()
    });
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(!w.app.dialogs.open());
    w.finish_geometry();
    let text = w.text_record();
    assert_eq!(text.size, 72.0);
    assert!((text.along[1] - 20f64.to_radians().sin()).abs() < 1e-9);
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.finish_geometry();
    assert_eq!(w.text_record().size, 48.0);
}

#[test]
fn stretching_text_asks_first_and_rasterizes_in_one_undo_step() {
    let mut w = text_on_canvas(crate::tools::Tool::Move);
    let stretch = crate::affine::Settings {
        scale_percent: [200.0, 100.0],
        ..Default::default()
    };
    w.free_transform(stretch);
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(w.app.dialogs.open(), "asks first");
    assert!(
        w.app.affine_preview.is_some(),
        "and the transform stays open"
    );
    w.app.accept_confirmation();
    w.finish_geometry();
    assert!(w.app.affine_preview.is_none());
    assert!(w.app.doc.layers[w.app.doc.active].text.is_none());
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.finish_geometry();
    assert_eq!(w.text_record().start, [40.0, 40.0]);
}

fn stretched_text() -> Workspace {
    let mut w = text_on_canvas(crate::tools::Tool::Move);
    w.free_transform(crate::affine::Settings {
        scale_percent: [200.0, 100.0],
        ..Default::default()
    });
    w
}

#[test]
fn leaving_a_stretch_open_asks_and_keeps_the_words_until_answered() {
    let mut w = stretched_text();
    w.app.select_tool(crate::tools::Tool::Brush);
    w.app.close_input_gestures();
    w.finish_geometry();
    assert!(w.app.affine_preview.is_none());
    assert!(
        w.app.dialogs.open(),
        "it asks instead of dropping the stretch"
    );
    assert_eq!(w.text_record().size, 48.0);
    w.app.accept_confirmation();
    w.finish_geometry();
    assert!(w.app.doc.layers[w.app.doc.active].text.is_none());
    assert!(w.app.history.can_undo());
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.finish_geometry();
    assert_eq!(w.text_record().size, 48.0);
}

#[test]
fn saying_no_to_a_stretch_left_open_keeps_the_text() {
    let mut w = stretched_text();
    w.app.close_input_gestures();
    w.finish_geometry();
    assert!(w.app.dialogs.open());
    w.app.dismiss_dialogs();
    w.settle();
    assert!(!w.app.dialogs.open(), "it asks once");
    assert_eq!(w.text_record().size, 48.0);
}

#[test]
fn undo_with_a_stretch_open_still_asks() {
    let mut w = stretched_text();
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.finish_geometry();
    assert!(w.app.dialogs.open());
    assert!(w.app.affine_preview.is_none());
}

#[test]
fn closing_the_project_with_a_stretch_open_asks_before_anything_closes() {
    let mut w = stretched_text();
    let closed = w
        .app
        .request_replace(crate::document_actions::Action::Close);
    assert!(!closed && !w.app.close_ready);
    assert!(w.app.dialogs.open());
    assert!(w.app.affine_preview.is_some(), "the transform stays open");
    w.app.dismiss_dialogs();
    assert!(w.app.affine_preview.is_some() && !w.app.close_ready);
    w.app
        .request_replace(crate::document_actions::Action::Close);
    w.app.accept_confirmation();
    w.finish_geometry();
    assert!(w.app.doc.layers[w.app.doc.active].text.is_none());
    assert!(
        w.app.unsaved_action.is_some(),
        "and the usual unsaved question follows"
    );
}

#[test]
fn escape_still_cancels_a_stretch_outright() {
    let mut w = stretched_text();
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    w.finish_geometry();
    assert!(w.app.affine_preview.is_none() && !w.app.dialogs.open());
    assert_eq!(w.text_record().size, 48.0);
}

#[test]
fn a_selection_keeps_text_whole() {
    let mut w = text_on_canvas(crate::tools::Tool::Move);
    w.app.doc.selection = Some(crate::selection::Selection {
        left: 40,
        top: 40,
        right: 80,
        bottom: 80,
    });
    w.pen_drag([60.0, 60.0], [90.0, 80.0]);
    assert_eq!(w.text_record().start, [40.0, 40.0]);
    assert_eq!(w.app.status, crate::text_layer::DESELECT);
}

#[test]
fn no_floating_editor_stands_between_the_artist_and_the_text() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    let hidden = |w: &Workspace, text: &str| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.text(text))).is_err()
    };
    assert!(hidden(&w, "Edit text"));
    w.type_text("Hemlo");
    w.click(w.text("Done"));
    assert!(hidden(&w, "Edit text"), "nor a button once it is finished");
    assert_eq!(w.draft(), "Hemlo");
}

#[test]
fn typing_goes_in_at_the_caret_placed_on_the_canvas() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    let caret = w.app.text_edit.as_ref().unwrap().caret_position(2);
    w.press_text_tool(caret, caret);
    w.settle();
    w.type_text("X");
    assert_eq!(w.draft(), "HeXmlo");
}

#[test]
fn a_drag_selects_on_the_canvas_and_typing_replaces_it() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    let edit = w.app.text_edit.as_ref().unwrap();
    let (from, to) = (edit.caret_position(1), edit.caret_position(4));
    w.press_text_tool(from, to);
    w.settle();
    assert_eq!(w.app.text_edit.as_ref().unwrap().selected(), [1, 4]);
    w.type_text("X");
    assert_eq!(w.draft(), "HXo");
}

#[test]
fn clicking_the_options_bar_keeps_typing_on_the_text() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hem");
    w.click(w.text("Center"));
    w.settle();
    w.type_text("lo");
    assert_eq!(w.draft(), "Hemlo");
    assert_eq!(w.text_record().align, crate::text_render::Align::Center);
}

#[test]
fn the_wheel_over_the_font_button_steps_through_fonts_and_the_list_scrolls() {
    let mut w = Workspace::text_tool();
    crate::text_render::warm_up();
    for _ in 0..1000 {
        if !crate::text_render::families().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let families = crate::text_render::families();
    if families.len() < 4 {
        return;
    }
    let family = |w: &Workspace| {
        crate::text_render::family_of(&w.app.text_style.font).map(|(family, _)| family.name.clone())
    };
    w.app.text_style.font = families[1].closest(400, false).name.clone();
    w.settle();
    let label: String = families[1].name.chars().take(22).collect();
    let button = w.text(&label);
    let wheel = |y: f32| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, y),
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(button)]);
    w.settle();
    w.frame(vec![wheel(-40.0)]);
    w.settle();
    assert_eq!(
        family(&w),
        Some(families[2].name.clone()),
        "wheel down moves down"
    );
    w.frame(vec![wheel(80.0)]);
    w.settle();
    assert_eq!(family(&w), Some(families[0].name.clone()));

    // The open list scrolls with the wheel as well, once it has more fonts
    // than fit (a bare CI machine has only a few).
    if families.len() as f32 * crate::text_options::LIST_ROW <= crate::text_options::LIST_HEIGHT {
        return;
    }
    let label: String = families[0].name.chars().take(22).collect();
    let button = w.text(&label);
    w.click(button);
    w.settle();
    assert_eq!(w.app.font_list.first_row, 0, "the list is open at the top");
    let list = button + egui::vec2(40.0, 120.0);
    w.frame(vec![egui::Event::PointerMoved(list)]);
    w.settle();
    for _ in 0..6 {
        w.frame(vec![wheel(-200.0)]);
        w.settle();
    }
    for _ in 0..20 {
        w.settle();
    }
    assert!(w.app.font_list.first_row > 0, "the wheel scrolled the list");
}

#[test]
fn the_pointer_shows_what_a_press_on_a_text_box_will_do() {
    use egui::CursorIcon;
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [240.0, 200.0]);
    w.type_text("Hemlo");
    let view = w.app.view(w.app.canvas_area);
    let icon = |w: &Workspace, x: f32, y: f32| {
        w.app
            .text_cursor_icon(&view, view.to_screen(egui::pos2(x, y)))
    };
    assert_eq!(icon(&w, 240.0, 200.0), CursorIcon::ResizeNwSe);
    assert_eq!(icon(&w, 40.0, 200.0), CursorIcon::ResizeNeSw);
    assert_eq!(icon(&w, 240.0, 120.0), CursorIcon::ResizeHorizontal);
    assert_eq!(icon(&w, 140.0, 40.0), CursorIcon::ResizeVertical);
    assert_eq!(icon(&w, 90.0, 40.0), CursorIcon::Move);
    assert_eq!(icon(&w, 140.0, 120.0), CursorIcon::Text);
    assert_eq!(icon(&w, 500.0, 500.0), CursorIcon::Default);
}

#[test]
fn the_pointer_follows_the_box_when_the_view_turns() {
    use egui::CursorIcon;
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [240.0, 200.0]);
    w.type_text("Hemlo");
    w.app.rotation = 90f32.to_radians();
    w.settle();
    let view = w.app.view(w.app.canvas_area);
    let icon = w
        .app
        .text_cursor_icon(&view, view.to_screen(egui::pos2(240.0, 120.0)));
    assert_eq!(icon, CursorIcon::ResizeVertical);
}

#[test]
fn the_text_tool_drags_finished_text_and_a_click_still_edits_it() {
    let mut w = text_on_canvas(crate::tools::Tool::Text);
    w.pen_drag([60.0, 60.0], [90.0, 80.0]);
    assert_eq!(w.text_record().start, [70.0, 60.0]);
    assert!(w.app.text_edit.is_none(), "a drag only moves it");
    assert_eq!(w.app.doc.layers.len(), 2, "and makes no new box");
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.finish_geometry();
    assert_eq!(w.text_record().start, [40.0, 40.0]);
    w.pen_drag([60.0, 60.0], [61.0, 61.0]);
    assert!(w.app.text_edit.is_some(), "pen jitter is still a click");
    assert_eq!(w.text_record().start, [40.0, 40.0]);
}

#[test]
fn pen_jitter_never_nudges_text_with_the_pointer() {
    let mut w = text_on_canvas(crate::tools::Tool::Pointer);
    w.pen_drag([60.0, 60.0], [61.0, 61.0]);
    assert_eq!(w.text_record().start, [40.0, 40.0]);
}

#[test]
fn tapping_a_comic_panel_with_the_pointer_moves_the_brush_to_it() {
    let mut w = Workspace::text_tool();
    w.app.doc = crate::document::Document::new(300, 200);
    let layout = dudel_core::panels::Layout {
        columns: vec![2],
        margin: 10.0,
        gutter: [20.0, 20.0],
        border: 2.0,
        folders: true,
        ..Default::default()
    };
    let id = crate::document::LayerId::new();
    dudel_core::panels::add(&mut w.app.doc, &layout, id, None).unwrap();
    w.app.select_tool(crate::tools::Tool::Pointer);
    w.app.show_panels = true;
    w.app.inspector_override = Some(true);
    w.app.fit_view();
    w.settle();
    let active = |w: &Workspace| w.app.doc.layers[w.app.doc.active].name.clone();
    // A drag pans the view and leaves the layer alone.
    let pan = w.app.pan;
    w.pen_drag([200.0, 100.0], [250.0, 130.0]);
    assert_eq!(active(&w), "Panel 1 art");
    assert_ne!(w.app.pan, pan);
    w.app.fit_view();
    w.settle();
    w.pen_drag([220.0, 100.0], [220.0, 100.0]);
    w.app.flush_render_queue();
    assert_eq!(active(&w), "Panel 2 art");
    assert!(!w.app.history.can_undo());
    w.settle();
    // The selected layer's row is on screen, in its opened folder.
    w.text("Panel 2 art");
    // The brush now paints in that panel.
    w.app.select_tool(crate::tools::Tool::Brush);
    w.settle();
    w.pen_drag([200.0, 100.0], [240.0, 100.0]);
    w.app.flush_render_queue();
    let painted = |name: &str| {
        let layer = w.app.doc.layers.iter().find(|l| l.name == name).unwrap();
        (0..300 * 200).any(|i| layer.pixels.rgba(i)[3] != 0)
    };
    assert!(painted("Panel 2 art") && !painted("Panel 1 art"));
}

#[test]
fn pointer_drags_cut_and_merge_comic_panels_until_escape() {
    use dudel_core::panel_page::Change;
    let mut w = Workspace::text_tool();
    w.app.doc = crate::document::Document::new(300, 200);
    let cut_panel = crate::commands::Action::CutPanel;
    assert!(w.app.command_disabled(cut_panel).is_some());
    let layout = dudel_core::panels::Layout {
        columns: vec![2],
        margin: 10.0,
        gutter: [20.0, 20.0],
        border: 2.0,
        folders: true,
        ..Default::default()
    };
    let id = crate::document::LayerId::new();
    dudel_core::panels::add(&mut w.app.doc, &layout, id, None).unwrap();
    w.app.fit_view();
    w.settle();
    let panels = |w: &Workspace| {
        let page = dudel_core::panel_page::current(&w.app.doc).unwrap();
        page.panels.len()
    };
    let drag = |w: &mut Workspace, from, to| {
        w.pen_drag(from, to);
        finish_jobs(&mut w.app);
        w.app.flush_render_queue();
        w.settle();
    };
    w.app.execute_command(cut_panel);
    assert_eq!(w.app.panel_mode(), Some(Change::Cut));
    let pan = w.app.pan;
    drag(&mut w, [5.0, 100.0], [145.0, 101.0]);
    assert_eq!((panels(&w), w.app.pan), (3, pan), "{}", w.app.status);
    // A line in a gap cuts nothing, and the mode stays on for more cuts.
    drag(&mut w, [150.0, 20.0], [150.0, 180.0]);
    assert_eq!(panels(&w), 3);
    drag(&mut w, [220.0, 5.0], [221.0, 195.0]);
    assert_eq!(panels(&w), 4, "{}", w.app.status);
    // Each cut is one undo step.
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(panels(&w), 3);
    w.app.execute_command(crate::commands::Action::MergePanels);
    drag(&mut w, [70.0, 50.0], [70.0, 150.0]);
    assert_eq!(panels(&w), 2, "{}", w.app.status);
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(w.app.panel_mode(), None);
    // The Pointer pans again, and another tool ends the mode.
    drag(&mut w, [70.0, 50.0], [230.0, 50.0]);
    assert_eq!(panels(&w), 2);
    assert_ne!(w.app.pan, pan);
    w.app.execute_command(cut_panel);
    w.app.select_tool(crate::tools::Tool::Brush);
    w.app.select_tool(crate::tools::Tool::Pointer);
    assert_eq!(w.app.panel_mode(), None);
}

#[test]
fn pointer_moves_a_panel_border_and_the_panel_restyles_them() {
    let mut w = Workspace::text_tool();
    w.app.doc = crate::document::Document::new(300, 200);
    let layout = dudel_core::panels::Layout {
        columns: vec![2],
        margin: 10.0,
        gutter: [20.0, 20.0],
        border: 2.0,
        ..Default::default()
    };
    let id = crate::document::LayerId::new();
    dudel_core::panels::add(&mut w.app.doc, &layout, id, None).unwrap();
    w.app.fit_view();
    w.settle();
    let page = |w: &Workspace| dudel_core::panel_page::current(&w.app.doc).unwrap().clone();
    let was = page(&w);
    w.app.execute_command(crate::commands::Action::MovePanels);
    w.pen_drag([150.0, 100.0], [180.0, 100.0]);
    finish_jobs(&mut w.app);
    w.app.flush_render_queue();
    w.settle();
    let now = page(&w);
    let moved = now.panels[0][1][0] - was.panels[0][1][0];
    assert!((moved - 30.0).abs() <= 1.0, "{moved} {}", w.app.status);
    assert_eq!(now.panels[1][0][0] - was.panels[1][0][0], moved);
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(page(&w), was);
    // Another width and color are one undo step too.
    w.app.restyle_panels(6.0, [200, 0, 0]);
    finish_jobs(&mut w.app);
    w.app.flush_render_queue();
    let styled = page(&w);
    assert_eq!((styled.border, styled.color), (6.0, [200, 0, 0]));
    assert_eq!(styled.panels, was.panels);
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(page(&w), was);
}

#[test]
fn ime_composition_shows_on_the_canvas_and_commits() {
    let mut w = Workspace::text_tool();
    w.press_text_tool([40.0, 40.0], [40.0, 40.0]);
    let ime = |event| egui::Event::Ime(event);
    w.frame(vec![ime(egui::ImeEvent::Enabled)]);
    w.frame(vec![ime(egui::ImeEvent::Preedit("にほん".into()))]);
    w.app.settle_text_draft();
    assert_eq!(
        w.draft(),
        "にほん",
        "the composing text shows as it is typed"
    );
    w.frame(vec![ime(egui::ImeEvent::Preedit("日本".into()))]);
    w.app.settle_text_draft();
    assert_eq!(w.draft(), "日本");
    w.frame(vec![ime(egui::ImeEvent::Commit("日本".into()))]);
    w.frame(vec![ime(egui::ImeEvent::Disabled)]);
    w.app.settle_text_draft();
    assert_eq!(w.draft(), "日本", "and committing doesn't type it twice");
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    assert_eq!(w.draft(), "日本");
}

impl Workspace {
    fn canvas_screen(&self, at: [f32; 2]) -> egui::Pos2 {
        self.app
            .view(self.app.canvas_area)
            .to_screen(egui::pos2(at[0], at[1]))
    }
}

#[test]
fn typing_survives_real_clicks_on_the_canvas_and_the_panels() {
    let mut w = Workspace::text_tool();
    w.pen_drag([40.0, 40.0], [40.0, 40.0]);
    w.settle();
    assert!(w.app.text_edit.is_some());
    w.type_text("He");
    assert_eq!(w.draft(), "He", "after the click that opened it");
    // A real press on the text, buttons and all.
    let caret = w.app.text_edit.as_ref().unwrap().caret_position(1);
    w.pen_drag(caret, caret);
    w.settle();
    w.type_text("m");
    assert_eq!(w.draft(), "Hme", "after a click on the text");
    // Anywhere else in the window that isn't a text field.
    w.click(w.text("Left"));
    w.settle();
    w.type_text("l");
    assert_eq!(w.draft(), "Hmle", "after a click on a panel");
    w.ctx
        .memory_mut(|m| m.request_focus(egui::Id::new("some button")));
    w.settle();
    w.type_text("o");
    assert_eq!(w.draft(), "Hmloe", "after focus went to another widget");
}

#[test]
fn composing_is_not_interrupted_by_a_press_on_the_text() {
    let mut w = Workspace::text_tool();
    w.pen_drag([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    let ime = |event| egui::Event::Ime(event);
    w.frame(vec![ime(egui::ImeEvent::Enabled)]);
    w.frame(vec![ime(egui::ImeEvent::Preedit("に".into()))]);
    let caret = w.app.text_edit.as_ref().unwrap().caret_position(1);
    w.frame(vec![egui::Event::PointerMoved(w.canvas_screen(caret))]);
    assert!(
        w.output.platform_output.ime.is_some(),
        "the window keeps IME on, or Windows drops the composition"
    );
}

#[test]
fn esc_and_enter_during_composition_belong_to_the_ime() {
    let mut w = Workspace::text_tool();
    w.pen_drag([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    let ime = |event| egui::Event::Ime(event);
    let press = |key, pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    w.frame(vec![ime(egui::ImeEvent::Enabled)]);
    w.frame(vec![ime(egui::ImeEvent::Preedit("に".into()))]);
    // Backing out of a conversion must not throw the text away.
    w.frame(vec![press(egui::Key::Escape, true)]);
    w.frame(vec![press(egui::Key::Escape, false)]);
    w.settle();
    assert!(w.app.text_edit.is_some(), "Esc only ends the composition");
    w.frame(vec![ime(egui::ImeEvent::Preedit(String::new()))]);
    w.frame(vec![ime(egui::ImeEvent::Disabled)]);
    w.app.settle_text_draft();
    assert_eq!(w.draft(), "Hemlo");
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    w.settle();
    assert!(
        w.app.text_edit.is_none(),
        "and afterwards Esc cancels as usual"
    );
}

/// "Hemlo" on the top layer, with the layer beneath it selected.
fn text_on_another_layer() -> Workspace {
    let mut w = text_on_canvas(crate::tools::Tool::Text);
    assert!(w.app.select_layer_target(0));
    w.settle();
    w
}

#[test]
fn text_on_another_layer_is_left_alone_by_a_click_or_a_drag() {
    let mut w = text_on_another_layer();
    w.press_text_tool([60.0, 60.0], [60.0, 60.0]);
    let edit = w.app.text_edit.as_ref().expect("new text starts");
    assert_eq!(w.app.doc.layers.len(), 3);
    assert!(edit.created());
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    w.settle();
    assert_eq!(w.app.doc.layers.len(), 2);

    assert!(w.app.select_layer_target(0));
    w.pen_drag([50.0, 50.0], [200.0, 180.0]);
    assert_eq!(w.app.doc.layers.len(), 3, "the drag draws a new box");
    assert_eq!(
        w.app.doc.layers[2].text.as_ref().unwrap().start,
        [40.0, 40.0]
    );
}

#[test]
fn the_selected_text_is_the_one_a_click_edits() {
    let mut w = text_on_another_layer();
    assert!(w.app.select_layer_target(1));
    w.settle();
    w.press_text_tool([60.0, 60.0], [60.0, 60.0]);
    assert!(!w.app.text_edit.as_ref().unwrap().created());
    assert_eq!(w.app.doc.layers.len(), 2);
}

#[test]
fn a_double_click_opens_text_on_another_layer() {
    let mut w = text_on_another_layer();
    w.press_text_tool([60.0, 60.0], [60.0, 60.0]);
    assert_eq!(w.app.doc.layers.len(), 3, "the first click starts new text");
    // A double-click is two presses within 0.4 s of the clock; a busy test
    // machine can take longer than that between frames.
    w.app.text_edit.as_mut().unwrap().opened_now();
    w.press_text_tool([60.0, 60.0], [60.0, 60.0]);
    assert_eq!(w.app.doc.layers.len(), 2, "the second gives it up");
    assert!(!w.app.text_edit.as_ref().unwrap().created());
    w.type_text("!");
    assert!(w.draft().contains('!'));
}

impl Workspace {
    /// Windows taking focus, as Win+V or Alt+Tab do, then giving it back.
    fn lose_and_regain_focus(&mut self) {
        // What `Input::frame_packets` turns a lost window focus into.
        self.frame_packets(
            vec![egui::Event::WindowFocused(false)],
            &[crate::input::Packet::Cancel],
        );
        self.settle();
        self.frame(vec![egui::Event::WindowFocused(true)]);
        self.settle();
    }
}

#[test]
fn the_windows_clipboard_leaves_typing_alone_and_pastes_into_it() {
    let mut w = Workspace::text_tool();
    w.pen_drag([40.0, 40.0], [40.0, 40.0]);
    w.type_text("Hemlo");
    w.lose_and_regain_focus();
    assert!(w.app.text_edit.is_some(), "the text stays open");
    w.frame(vec![egui::Event::Paste(" pasted".into())]);
    w.app.settle_text_draft();
    assert_eq!(w.draft(), "Hemlo pasted");
    w.type_text("!");
    assert_eq!(w.draft(), "Hemlo pasted!", "and typing carries on");
    w.key(egui::Key::Enter, egui::Modifiers::CTRL);
    assert_eq!(w.app.doc.layers.len(), 2);
}

#[test]
fn new_empty_text_survives_losing_focus_too() {
    let mut w = Workspace::text_tool();
    w.pen_drag([40.0, 40.0], [40.0, 40.0]);
    w.lose_and_regain_focus();
    assert!(w.app.text_edit.is_some());
    assert_eq!(w.app.doc.layers.len(), 2, "the new layer isn't thrown away");
    w.frame(vec![egui::Event::Paste("日本".into())]);
    w.app.settle_text_draft();
    assert_eq!(w.draft(), "日本");
}

#[test]
fn losing_focus_mid_drag_lets_go_of_the_box_and_keeps_the_text() {
    let mut w = Workspace::text_tool();
    w.pen_drag([40.0, 40.0], [240.0, 200.0]);
    w.type_text("Hemlo");
    let at = |w: &Workspace, p: [f32; 2]| {
        let s = w.canvas_screen(p);
        crate::stroke::Sample {
            x: s.x,
            y: s.y,
            ..Default::default()
        }
    };
    let press = at(&w, [240.0, 200.0]);
    w.frame_packets(vec![], &[crate::input::Packet::Start(press)]);
    w.lose_and_regain_focus();
    let hover = at(&w, [300.0, 260.0]);
    w.frame_packets(vec![], &[crate::input::Packet::Move(hover)]);
    assert!(w.app.text_edit.is_some(), "the text stays open");
    w.app.settle_text_draft();
    assert_eq!(w.text_record().wrap, Some(200.0), "the handle is let go");
}

#[test]
fn fill_tool_gradient_mode_paints_a_dragged_gradient_as_one_undo_step() {
    let mut w = Workspace::sized([1280.0, 800.0]);
    w.app.doc = crate::document::Document::new(64, 16);
    w.app.color = [0, 0, 0];
    w.app.secondary = [255, 255, 255];
    w.app.brush.opacity = 1.0;
    w.app.select_tool(crate::tools::Tool::Fill);
    w.settle();
    // Tapping the Fill shortcut again switches to Gradient mode.
    w.key(egui::Key::G, Default::default());
    w.settle();
    assert!(w.app.gradient.active);
    assert_eq!(w.app.tool_label().0, "Gradient");
    w.pen_drag([4.0, 8.0], [60.0, 8.0]);
    w.app.flush_render_queue();
    w.settle();
    let px = |w: &Workspace, x: usize| w.app.doc.layers[0].pixels.rgba(8 * 64 + x);
    assert!(px(&w, 2)[0] < 20, "{:?}", px(&w, 2));
    assert!(px(&w, 62)[0] > 235, "{:?}", px(&w, 62));
    assert!(px(&w, 20)[0] < px(&w, 40)[0]);
    assert!((0..64).all(|x| px(&w, x)[3] == 255));
    // One undo removes the whole gradient.
    w.key(egui::Key::Z, egui::Modifiers::CTRL);
    w.app.flush_render_queue();
    assert!((0..64).all(|x| px(&w, x)[3] == 0));
    // Tapping again returns to the bucket.
    w.key(egui::Key::G, Default::default());
    w.settle();
    assert!(!w.app.gradient.active);
}

#[test]
fn view_menu_saves_and_switches_named_workspaces() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.app.sidebar_widths = [Some(300.0), Some(320.0)];
    ui.settle();
    ui.click(ui.text("View"));
    ui.click(ui.text("Workspaces"));
    ui.click(ui.text("Name"));
    ui.frame(vec![egui::Event::Text("Painting".into())]);
    ui.click(ui.text("Save"));
    assert_eq!(ui.app.workspaces.len(), 1);
    assert_eq!(ui.app.workspaces[0].name, "Painting");
    assert_eq!(ui.app.workspaces[0].widths, [Some(300.0), Some(320.0)]);
    // Rearrange, then switch back from the menu.
    ui.app.inspector_override = Some(false);
    ui.app.sidebar_widths = [Some(270.0), None];
    ui.settle();
    ui.click(ui.text("View"));
    ui.click(ui.text("Workspaces"));
    ui.click(ui.text("Painting"));
    assert_eq!(ui.app.inspector_override, None);
    assert_eq!(ui.app.status, "Workspace “Painting”");
}

#[test]
fn first_time_setup_walks_its_pages_and_ends_in_the_welcome_window() {
    use crate::first_run::Page;
    use crate::ui::style::{Density, Layout};
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.app.show_welcome = false;
    ui.app.first_run.start();
    ui.settle();
    ui.click(ui.text("Next"));
    assert_eq!(ui.app.first_run.page, Page::Look);
    // Choosing a style shows it at once, behind the window.
    ui.click(ui.text("Slate"));
    assert_eq!(ui.app.interface.layout, Layout::Slate);
    ui.click(ui.text("Next"));
    assert_eq!(ui.app.first_run.page, Page::Pen);
    ui.click(ui.text("Touch"));
    assert_eq!(ui.app.interface.density, Density::Touch);
    ui.click(ui.text("Back"));
    assert_eq!(ui.app.first_run.page, Page::Look);
    ui.click(ui.text("Next"));
    ui.click(ui.text("Start drawing"));
    assert!(!ui.app.first_run.open);
    // Finishing leads to a canvas even when the welcome window is off.
    assert!(ui.app.welcome_open);
    assert_eq!(ui.app.interface.density, Density::Touch);

    // Skipping keeps the defaults and honours the welcome preference.
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.app.show_welcome = false;
    ui.app.first_run.start();
    ui.settle();
    ui.click(ui.text("Skip setup"));
    assert!(!ui.app.first_run.open && !ui.app.welcome_open);
    assert_eq!(ui.app.interface.layout, Layout::Classic);
}

#[test]
fn the_welcome_window_fits_and_opens_the_wet_sheet_in_every_style() {
    use crate::ui::style::{Interface, Layout};
    for layout in Layout::ALL {
        // The smallest window, with as many recent projects as are offered.
        let mut ui = Workspace::sized([960.0, 640.0]);
        ui.app.interface = Interface::preset(layout);
        ui.app.recent = (0..5)
            .map(|i| format!("gone/Project {i}.dudel").into())
            .collect();
        ui.app.welcome_open = true;
        ui.settle();
        ui.settle();
        let window = ui
            .ctx
            .memory(|m| m.area_rect(egui::Id::new("Welcome to Dudel")))
            .expect("the window is open");
        assert!(
            window.min.y >= 0.0 && window.max.y <= 640.0 && window.height() < 640.0,
            "{}: {window:?}",
            layout.name()
        );
        ui.text("Show this window when Dudel starts");
        ui.click(ui.text("Try wet paint"));
        assert!(!ui.app.welcome_open && !ui.app.doc.wet.is_empty());
        ui.settle();
        let hinted = |ui: &Workspace| {
            crate::wet_sheet::HINT.into_iter().any(|hint| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ui.text(hint))).is_ok()
            })
        };
        assert!(hinted(&ui), "{}: no hint on the sheet", layout.name());
        // The hint goes once something is changed.
        ui.app.modified = true;
        ui.settle();
        assert!(!hinted(&ui), "{}: the hint stayed", layout.name());
    }
}

impl Workspace {
    /// Press at `from`, move to `to` in steps, release: a mouse drag.
    fn mouse_drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
        for step in 1..=6 {
            let at = from + (to - from) * (step as f32 / 6.0);
            self.frame(vec![egui::Event::PointerMoved(at)]);
        }
        self.frame(vec![button(to, false)]);
        self.settle();
    }
}

#[test]
fn brush_graph_editor_adds_moves_wires_undoes_and_deletes_in_the_studio() {
    use crate::brush_graph::NodeKind;
    let mut ui = Workspace::sized([1366.0, 768.0]);
    ui.app.brush_studio = true;
    ui.app.brush_studio_section = crate::brush_studio::Section::Graph;
    ui.settle();
    ui.click(ui.text("Make graph from current settings"));
    ui.settle();
    let made = ui.app.brush.graph.clone().expect("a graph");
    let find = |ui: &Workspace, kind: fn(&NodeKind) -> bool| {
        let graph = ui.app.brush.graph.as_ref().unwrap();
        graph.nodes().iter().find(|n| kind(&n.kind)).map(|n| n.id)
    };
    let size = find(&ui, |k| *k == NodeKind::SizeOutput).unwrap();
    let feeds_size = |ui: &Workspace| {
        let graph = ui.app.brush.graph.as_ref().unwrap();
        graph.links().iter().find(|l| l.to == size).map(|l| l.from)
    };
    let original_source = feeds_size(&ui).unwrap();
    // Add a Speed node from the toolbar menu.
    ui.click(ui.text("Add node"));
    ui.click(ui.text("Inputs"));
    ui.click(ui.text("Speed"));
    let speed = find(&ui, |k| *k == NodeKind::Speed).expect("Speed added");
    assert_eq!(ui.app.graph_editor_selected(), Some(speed));
    // Drag it by its body to the canvas's lower left, clear of the others.
    let canvas = ui.app.graph_editor.canvas_rect();
    let output = ui
        .app
        .graph_editor
        .port_pos(&ui.app.brush, speed, None)
        .unwrap();
    let body = output - egui::vec2(30.0, 0.0);
    let target = canvas.left_bottom() + egui::vec2(140.0, -40.0);
    ui.mouse_drag(body, target);
    let moved = ui
        .app
        .graph_editor
        .port_pos(&ui.app.brush, speed, None)
        .unwrap();
    assert!(
        (moved - (output + (target - body))).length() < 2.0,
        "{moved:?}"
    );
    // Wire Speed into Size: it replaces what fed Size.
    let input = ui
        .app
        .graph_editor
        .port_pos(&ui.app.brush, size, Some(0))
        .unwrap();
    ui.mouse_drag(moved, input);
    assert_eq!(feeds_size(&ui), Some(speed));
    ui.app.brush.validate().unwrap();
    // Undo puts the old wire back; redo restores the new one.
    ui.click(ui.text("Undo"));
    assert_eq!(feeds_size(&ui), Some(original_source));
    ui.click(ui.text("Redo"));
    assert_eq!(feeds_size(&ui), Some(speed));
    // Select Speed and delete it: its wire goes too.
    let at = ui
        .app
        .graph_editor
        .port_pos(&ui.app.brush, speed, None)
        .unwrap();
    ui.click(at - egui::vec2(30.0, 0.0));
    ui.click(ui.text("Delete node"));
    assert!(find(&ui, |k| *k == NodeKind::Speed).is_none());
    assert_eq!(feeds_size(&ui), None);
    assert_eq!(
        ui.app.brush.graph.as_ref().unwrap().nodes().len(),
        made.nodes().len()
    );
    // Pressure toggles the graph now sets are disabled elsewhere.
    assert!(!ui.app.graph_driven()[0], "Size is unwired now");
}

#[test]
fn brush_studio_opens_as_a_tab_and_project_tabs_return_to_the_canvas() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    let zoom = ui.app.zoom;
    ui.app.brush_studio = true;
    ui.settle();
    assert!(ui.app.studio_tab_shown());
    ui.text("Float as window");
    // A stroke-free project tab click shows the canvas, Studio stays open.
    ui.click(ui.text("Untitled"));
    assert!(!ui.app.studio_tab_shown() && ui.app.brush_studio);
    // Still fitted, now under the tab bar.
    assert!(
        ui.app.zoom > 0.0 && (ui.app.zoom - zoom).abs() < 0.1,
        "{zoom} {}",
        ui.app.zoom
    );
    ui.click(ui.text("Brush Studio"));
    assert!(ui.app.studio_tab_shown());
    // Float it: a window over the canvas, remembered in preferences.
    ui.click(ui.text("Float as window"));
    assert!(!ui.app.studio_as_tab && ui.app.brush_studio);
    ui.text("Open as tab");
    let prefs =
        crate::preferences::Preferences::decode(&ui.app.encode_preferences().unwrap()).unwrap();
    assert!(!prefs.studio_as_tab);
    ui.click(ui.text("Open as tab"));
    assert!(ui.app.studio_tab_shown());
}

#[test]
fn brush_files_are_reviewed_in_a_dialog_and_export_asks_for_details() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.dudelbrush");
    let pack = crate::brush_pack::BrushPack::single(
        crate::brush::Brush {
            name: "Shared smudger".into(),
            blend: crate::brush::Blend::Smudge,
            ..Default::default()
        },
        crate::brush_pack::PackInfo {
            author: "Grace".into(),
            license: "CC0 1.0 (public domain)".into(),
            description: String::new(),
        },
    );
    std::fs::write(&path, serde_json::to_vec(&pack).unwrap()).unwrap();
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    let before = ui.app.brushes.len();
    ui.app.import_brush_pack(path);
    ui.settle();
    ui.text("Shared smudger");
    ui.text("By Grace");
    ui.text("Smudge or blur brush");
    ui.click(ui.text("Add to library"));
    assert_eq!(ui.app.brushes.len(), before + 1);
    assert_eq!(ui.app.brush.name, "Shared smudger");
    assert!(ui.app.brush_import.is_none());
    // Export asks for details first; Cancel leaves nothing open.
    ui.app.brush_author = "Grace".into();
    ui.app.open_brush_export();
    ui.settle();
    ui.text("Export brush");
    ui.text("Common licenses");
    ui.click(ui.text("Cancel"));
    assert!(ui.app.brush_export.is_none());
}

#[test]
fn the_studio_keeps_a_test_pad_in_view_for_trying_the_brush() {
    let mut ui = Workspace::sized([1366.0, 900.0]);
    ui.app.brush_studio = true;
    ui.app.brush = crate::brush::Brush {
        size: 12.0,
        pressure_size: false,
        ..Default::default()
    };
    ui.settle();
    ui.text("Test pad");
    // Draw on it with the pen: the pad shows marks, the project does not.
    let project = ui.app.doc.composite_transparent();
    let paper = ui.text(
        "Draw here to try the brush as you change it. Test strokes never touch your project.",
    );
    let a = paper - egui::vec2(-60.0, 70.0);
    let b = a + egui::vec2(200.0, 20.0);
    let sample = |p: egui::Pos2| crate::stroke::Sample {
        x: p.x,
        y: p.y,
        pressure: 1.0,
        ..Default::default()
    };
    for packets in [
        vec![crate::input::Packet::Start(sample(a))],
        vec![crate::input::Packet::Move(sample(b))],
        vec![crate::input::Packet::End(sample(b))],
    ] {
        ui.app.frame_packets = packets;
        ui.frame(vec![]);
    }
    ui.app.frame_packets.clear();
    ui.settle();
    assert!(ui.app.scratchpad.marked(), "the stroke reached the pad");
    assert!(ui.app.doc.composite_transparent() == project);
    // Undo takes the stroke back; Stripes fills the pad; Clear empties it.
    ui.click(ui.text("Undo"));
    assert!(!ui.app.scratchpad.marked());
    ui.click(ui.text("Stripes"));
    assert!(ui.app.scratchpad.marked());
    ui.click(ui.text("Clear"));
    assert!(!ui.app.scratchpad.marked());
    // Hide gives the settings the room; Show test pad brings it back.
    ui.click(ui.text("Hide"));
    ui.click(ui.text("Show test pad"));
    ui.text("Stripes");
}

impl Workspace {
    /// A click with Ctrl held, as for adding to a selection.
    fn ctrl_click(&mut self, at: egui::Pos2) {
        let modifiers = egui::Modifiers {
            ctrl: true,
            command: !cfg!(target_os = "macos"),
            ..Default::default()
        };
        self.modifiers = modifiers;
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.frame(vec![egui::Event::PointerMoved(at), button(true)]);
        self.frame(vec![button(false)]);
        self.modifiers = Default::default();
        self.settle();
    }
}

#[test]
fn brush_graph_groups_are_made_opened_and_unpacked_in_the_studio() {
    use crate::brush_graph::NodeKind;
    let mut ui = Workspace::sized([1366.0, 900.0]);
    ui.app.brush_studio = true;
    ui.app.brush_studio_section = crate::brush_studio::Section::Graph;
    // The test pad has its own Undo; keep the graph's the only one.
    ui.app.studio_pad_hidden = true;
    ui.settle();
    ui.click(ui.text("Make graph from current settings"));
    ui.settle();
    let find = |ui: &Workspace, pick: fn(&NodeKind) -> bool| {
        ui.app
            .brush
            .graph
            .as_ref()
            .unwrap()
            .nodes()
            .iter()
            .find(|n| pick(&n.kind))
            .map(|n| n.id)
    };
    let constant = find(&ui, |k| matches!(k, NodeKind::Constant { .. })).unwrap();
    let maximum = find(&ui, |k| *k == NodeKind::Maximum).unwrap();
    // Click one node's body, Ctrl-click another: both selected.
    let body = |ui: &Workspace, id| {
        ui.app
            .graph_editor
            .port_pos(&ui.app.brush, id, None)
            .unwrap()
            - egui::vec2(30.0, 0.0)
    };
    ui.click(body(&ui, constant));
    ui.ctrl_click(body(&ui, maximum));
    ui.text("2 nodes selected");
    ui.click(ui.text("Group"));
    let group = find(&ui, |k| matches!(k, NodeKind::Group(_))).expect("a group node");
    assert!(find(&ui, |k| *k == NodeKind::Maximum).is_none());
    ui.app.brush.validate().unwrap();
    // Double-click opens it; Back leaves it.
    let at = body(&ui, group);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    // Let the earlier clicks age out of egui's double-click window.
    for _ in 0..15 {
        ui.frame(vec![]);
    }
    for _ in 0..2 {
        ui.frame(vec![egui::Event::PointerMoved(at), button(true)]);
        ui.frame(vec![button(false)]);
    }
    ui.settle();
    assert_eq!(ui.app.graph_editor_path(), &[group]);
    ui.text("Main graph");
    ui.text("Group result 1");
    ui.click(ui.text("Back"));
    assert!(ui.app.graph_editor_path().is_empty());
    // Ungroup puts the nodes back; Undo regroups.
    ui.click(body(&ui, group));
    ui.click(ui.text("Ungroup"));
    assert!(find(&ui, |k| matches!(k, NodeKind::Group(_))).is_none());
    assert!(find(&ui, |k| *k == NodeKind::Maximum).is_some());
    ui.click(ui.text("Undo"));
    assert!(find(&ui, |k| matches!(k, NodeKind::Group(_))).is_some());
}

#[test]
fn graph_keys_act_on_the_graph_and_never_on_the_document() {
    use crate::brush_graph::NodeKind;
    let mut ui = Workspace::sized([1366.0, 900.0]);
    ui.app.brush_studio = true;
    ui.app.brush_studio_section = crate::brush_studio::Section::Graph;
    ui.app.studio_pad_hidden = true;
    ui.settle();
    ui.click(ui.text("Make graph from current settings"));
    ui.settle();
    let count = |ui: &Workspace| ui.app.brush.graph.as_ref().unwrap().nodes().len();
    let nodes = count(&ui);
    let maximum = ui
        .app
        .brush
        .graph
        .as_ref()
        .unwrap()
        .nodes()
        .iter()
        .find(|n| n.kind == NodeKind::Maximum)
        .unwrap()
        .id;
    let document = ui.app.doc.composite_transparent();
    let history = ui.app.history.can_undo();
    // Select a node, then with the pointer over the graph press Delete.
    let at = ui
        .app
        .graph_editor
        .port_pos(&ui.app.brush, maximum, None)
        .unwrap()
        - egui::vec2(30.0, 0.0);
    ui.click(at);
    ui.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(count(&ui), nodes - 1);
    // Ctrl+Z undoes the graph change, not a document change.
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(count(&ui), nodes);
    ui.key(egui::Key::Y, egui::Modifiers::CTRL);
    assert_eq!(count(&ui), nodes - 1);
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    // Ctrl+A selects every node; Esc clears the selection.
    ui.key(egui::Key::A, egui::Modifiers::CTRL);
    assert!(ui.app.graph_editor_selected().is_some());
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(ui.app.graph_editor_selected().is_none());
    // Ctrl+G groups the selected node.
    ui.click(at);
    ui.key(egui::Key::G, egui::Modifiers::CTRL);
    assert!(
        ui.app
            .brush
            .graph
            .as_ref()
            .unwrap()
            .nodes()
            .iter()
            .any(|n| matches!(n.kind, NodeKind::Group(_)))
    );
    assert!(ui.app.doc.composite_transparent() == document);
    assert_eq!(ui.app.history.can_undo(), history);
}

#[test]
fn canvas_paper_is_chosen_in_a_dialog_and_undone_like_any_edit() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    assert!(ui.app.doc.paper.is_none());
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (smooth)"));
    ui.text("Smooth");
    ui.click(ui.text("Rough"));
    ui.text("Roughness");
    ui.click(ui.text("Apply"));
    ui.finish_geometry();
    let rough = crate::paper::Paper::presets()[2].1;
    assert_eq!(ui.app.doc.paper, Some(rough));
    assert_eq!(ui.app.status, "Paper changed");
    // The menu names the paper; Cancel changes nothing; Undo restores smooth.
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (Rough)"));
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Cancel"));
    assert_eq!(ui.app.doc.paper, Some(rough));
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    ui.finish_geometry();
    assert!(ui.app.doc.paper.is_none());
}

#[test]
fn filter_dialogs_leave_the_canvas_visible_and_ignore_stray_clicks() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    ui.app
        .start_adjustment(crate::adjustments::Kind::GaussianBlur);
    ui.settle();
    let title = ui.text("Gaussian blur");
    // The dialog sits at the canvas's top right, off the middle of the art.
    assert!(title.x > ui.app.canvas_area.center().x, "{title:?}");
    // A click on the canvas leaves it open; Esc cancels.
    let canvas = ui.app.canvas_area.left_bottom() + egui::vec2(40.0, -40.0);
    ui.click(canvas);
    assert!(ui.app.adjustment.is_some());
    ui.key(egui::Key::Escape, egui::Modifiers::NONE);
    ui.settle();
    assert!(ui.app.adjustment.is_none());
}

#[test]
fn material_layers_are_made_from_the_layer_menu_and_changed_in_a_dialog() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    let kind = |ui: &Workspace| {
        ui.app.doc.layers[ui.app.doc.active]
            .material
            .as_ref()
            .map(|m| m.kind())
    };
    ui.click(ui.text("Layer"));
    ui.click(ui.text("New material layer"));
    ui.click(ui.text("Thick paint"));
    ui.finish_geometry();
    assert_eq!(kind(&ui), Some(crate::material::Kind::Paint));
    assert_eq!(ui.app.doc.layers[ui.app.doc.active].name, "Thick paint 1");
    // The layers panel names the material and opens its dialog.
    ui.text("Thick paint · Normal · 100%");
    let panel = egui::Rect::from_min_max(egui::pos2(980.0, 0.0), egui::pos2(1280.0, 800.0));
    let button = ui.text_in("Thick paint", panel);
    ui.click(button);
    ui.text("Layer material");
    ui.text("Light from");
    ui.click(ui.text("Watercolor"));
    ui.text("Edge darkening");
    ui.click(ui.text("Apply"));
    ui.finish_geometry();
    assert_eq!(kind(&ui), Some(crate::material::Kind::Watercolor));
    assert_eq!(ui.app.status, "Material changed");
    // Undo brings thick paint back, and then the plain layer is gone.
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    ui.finish_geometry();
    assert_eq!(kind(&ui), Some(crate::material::Kind::Paint));
    ui.key(egui::Key::Z, egui::Modifiers::CTRL);
    ui.finish_geometry();
    assert_eq!(ui.app.doc.layers.len(), 1);
}

#[test]
fn dropping_a_wire_on_empty_canvas_searches_for_a_node_to_connect() {
    use crate::brush_graph::NodeKind;
    let mut ui = Workspace::sized([1366.0, 900.0]);
    ui.app.brush_studio = true;
    ui.app.brush_studio_section = crate::brush_studio::Section::Graph;
    ui.app.studio_pad_hidden = true;
    ui.settle();
    ui.click(ui.text("Make graph from current settings"));
    ui.settle();
    let find = |ui: &Workspace, kind: fn(&NodeKind) -> bool| {
        let graph = ui.app.brush.graph.as_ref().unwrap();
        graph.nodes().iter().find(|n| kind(&n.kind)).map(|n| n.id)
    };
    let count = |ui: &Workspace| ui.app.brush.graph.as_ref().unwrap().nodes().len();
    let pressure = find(&ui, |k| matches!(k, NodeKind::Pressure { .. })).unwrap();
    let from = ui
        .app
        .graph_editor
        .port_pos(&ui.app.brush, pressure, None)
        .unwrap();
    let canvas = ui.app.graph_editor.canvas_rect();
    let empty = canvas.left_bottom() + egui::vec2(40.0, -24.0);
    ui.mouse_drag(from, empty);
    ui.text("Connect to a new node");
    let nodes = count(&ui);
    // Typing goes to the search, never to the graph's keys.
    ui.frame(vec![egui::Event::Text("invertx".into())]);
    ui.text("No node matches");
    ui.key(egui::Key::Backspace, egui::Modifiers::NONE);
    assert_eq!(
        count(&ui),
        nodes,
        "Backspace edited the search, not the graph"
    );
    ui.key(egui::Key::Enter, egui::Modifiers::NONE);
    ui.settle();
    let invert = find(&ui, |k| *k == NodeKind::Invert).expect("Invert added");
    let graph = ui.app.brush.graph.as_ref().unwrap();
    assert!(
        graph
            .links()
            .iter()
            .any(|l| l.from == pressure && l.to == invert && l.port == 0),
        "the new node is wired from where the wire started"
    );
    assert_eq!(ui.app.graph_editor_selected(), Some(invert));
    // The values of the nodes are on show for the Try inputs pen input.
    ui.text("Try inputs");
    ui.text("0.40");
}

#[test]
fn a_wet_brush_offers_to_make_the_layer_watercolor() {
    let mut ui = Workspace::sized([1366.0, 900.0]);
    ui.app.select_tool(crate::tools::Tool::Brush);
    ui.app.brush.blend = crate::brush::Blend::Wet;
    ui.app.brush_studio = true;
    ui.app.brush_studio_section = crate::brush_studio::Section::SizeOpacity;
    ui.app.studio_pad_hidden = true;
    ui.settle();
    ui.click(ui.text("Make this layer watercolor"));
    ui.finish_geometry();
    let layer = &ui.app.doc.layers[ui.app.doc.active];
    assert_eq!(
        layer.material.as_ref().map(|m| m.kind()),
        Some(crate::material::Kind::Watercolor)
    );
    // Once it is, the offer goes away.
    ui.settle();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || ui.text("Make this layer watercolor")
        ))
        .is_err()
    );
}

#[test]
fn space_taps_play_and_pause_while_holding_space_still_pans_and_keys_step_frames() {
    let mut w = Workspace::sized([1280.0, 800.0]);
    w.app.toggle_animation();
    w.app.new_frame();
    w.app.new_frame();
    w.app.flush_render_queue();
    w.settle();
    let frame = |w: &Workspace| {
        let (_, frames) = w.app.animation_frames().unwrap();
        crate::animation::frame_of(&frames, w.app.doc.active)
    };
    assert_eq!(frame(&w), Some(2));
    // Comma and period step back and forward, wrapping around.
    w.key(egui::Key::Period, Default::default());
    w.app.flush_render_queue();
    assert_eq!(frame(&w), Some(0));
    w.key(egui::Key::Comma, Default::default());
    w.app.flush_render_queue();
    assert_eq!(frame(&w), Some(2));
    // A tap plays; another pauses.
    w.key(egui::Key::Space, Default::default());
    assert!(w.app.animation_play.is_some(), "a tap plays");
    w.key(egui::Key::Space, Default::default());
    assert!(w.app.animation_play.is_none(), "a second tap pauses");
    // The timeline's Play button, then a tap: one toggle each.
    w.settle();
    w.click(w.text("\u{25b6} Play"));
    assert!(w.app.animation_play.is_some());
    // While playing, the frame's cached picture covers the canvas.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let shown = loop {
        w.frame(vec![]);
        if let Some(texture) = w.app.playing_texture() {
            let id = texture.id();
            w.frame(vec![]);
            if let Some(rect) = w.visible_texture_rect(id) {
                break rect;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no cached frame shown"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let corners = w.app.view(w.app.canvas_area).corners();
    let canvas = egui::Rect::from_points(&corners).intersect(w.app.canvas_area);
    assert!((shown.min - canvas.min).length() < 1.0 && (shown.max - canvas.max).length() < 1.0);
    w.key(egui::Key::Space, Default::default());
    assert!(
        w.app.animation_play.is_none(),
        "Space did not also press the focused button"
    );
    // Holding Space while dragging pans and does not play.
    let center = w.app.canvas_area.center();
    let space = |pressed| egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    let button = |pressed, at| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let pan = w.app.pan;
    w.frame(vec![space(true), egui::Event::PointerMoved(center)]);
    w.frame(vec![button(true, center)]);
    let moved = center + egui::vec2(60.0, 20.0);
    w.frame(vec![egui::Event::PointerMoved(moved)]);
    w.frame(vec![button(false, moved)]);
    w.frame(vec![space(false)]);
    assert!(w.app.animation_play.is_none(), "panning is not a tap");
    assert_ne!(w.app.pan, pan, "the canvas panned");
}

#[test]
fn dragging_a_layer_to_the_edge_of_the_list_scrolls_to_rows_out_of_view() {
    // Where `wanted` is drawn and the area it is clipped to, if visible.
    fn shown(w: &Workspace, wanted: &str) -> Option<(egui::Pos2, egui::Rect)> {
        fn find(shape: &egui::Shape, wanted: &str, clip: egui::Rect) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    let visible = rect.intersect(clip);
                    visible.is_positive().then(|| visible.center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, wanted, clip)),
                _ => None,
            }
        }
        w.output
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, wanted, s.clip_rect).map(|at| (at, s.clip_rect)))
    }
    let mut w = Workspace::sized([1280.0, 800.0]);
    for _ in 0..39 {
        w.app.doc.add_layer();
    }
    for (i, layer) in w.app.doc.layers.iter_mut().enumerate() {
        layer.name = format!("Stack {i}");
    }
    w.app.inspector_override = Some(true);
    w.settle();
    let (from, _) = shown(&w, "Stack 39").expect("the top layer is in view");
    // Rows clip their own text; the lowest one shown ends at the list's edge.
    let list_bottom = (0..40)
        .filter_map(|i| shown(&w, &format!("Stack {i}")))
        .map(|(_, clip)| clip.bottom())
        .fold(f32::MIN, f32::max);
    assert!(
        shown(&w, "Stack 0").is_none(),
        "the bottom layer starts out of view"
    );
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
    w.frame(vec![egui::Event::PointerMoved(
        from + egui::vec2(0.0, 12.0),
    )]);
    // Held against the bottom edge of the list, with no further movement.
    let edge = egui::pos2(from.x, list_bottom - 3.0);
    w.frame(vec![egui::Event::PointerMoved(edge)]);
    for _ in 0..120 {
        w.frame(vec![]);
    }
    let (bottom, _) = shown(&w, "Stack 0").expect("the drag scrolled the bottom layer into view");
    let target = bottom + egui::vec2(0.0, 14.0);
    w.frame(vec![egui::Event::PointerMoved(target)]);
    w.frame(vec![button(target, false)]);
    w.settle();
    assert_eq!(w.app.doc.layers[0].name, "Stack 39");
    assert_eq!(w.app.doc.layers.len(), 40);
}

#[test]
fn a_dragged_layer_resting_on_a_closed_folder_opens_it_unless_turned_off() {
    for enabled in [true, false] {
        let mut w = Workspace::sized([1280.0, 800.0]);
        w.app.doc = crate::document::Document::new(32, 32);
        w.app.doc.group_active().unwrap();
        w.app.doc.add_layer();
        let top = w.app.doc.layers.len() - 1;
        w.app.doc.layers[0].name = "Inside".into();
        w.app.doc.layers[1].name = "Box folder".into();
        w.app.doc.layers[1].collapsed = true;
        w.app.doc.layers[top].name = "Mover".into();
        w.app.inspector_override = Some(true);
        w.app.extras.drag_opens_folders = enabled;
        w.settle();
        let from = w.text("Mover");
        // The middle of the row, which drops into the folder; its name sits higher.
        let folder = w.text("Box folder") + egui::vec2(0.0, 8.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        };
        w.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
        w.frame(vec![egui::Event::PointerMoved(
            from + egui::vec2(0.0, 12.0),
        )]);
        w.frame(vec![egui::Event::PointerMoved(folder)]);
        // Under the wait, the folder stays closed.
        for _ in 0..5 {
            w.frame(vec![]);
        }
        assert!(w.app.doc.layers[1].collapsed);
        for _ in 0..20 {
            w.frame(vec![]);
        }
        assert_eq!(!w.app.doc.layers[1].collapsed, enabled);
        w.frame(vec![button(folder, false)]);
        w.settle();
    }
}

#[test]
fn focus_mode_hides_the_interface_until_left_and_can_be_turned_off() {
    let mut w = Workspace::sized([1280.0, 800.0]);
    w.text("File");
    w.app.execute_command(crate::commands::Action::FocusMode);
    w.settle();
    let shown = |w: &Workspace, text: &str| {
        w.output.shapes.iter().any(|s| {
            fn has(shape: &egui::Shape, text: &str) -> bool {
                match shape {
                    egui::Shape::Text(t) => t.galley.text() == text,
                    egui::Shape::Vec(v) => v.iter().any(|s| has(s, text)),
                    _ => false,
                }
            }
            has(&s.shape, text)
        })
    };
    assert!(!shown(&w, "File") && !shown(&w, "Layers"));
    // The island's Exit brings everything back.
    w.click(w.text("Exit"));
    w.settle();
    assert!(!w.app.focus);
    w.text("File");
    // Turned off, the command does nothing and the menus stay.
    w.app.extras.focus_mode = false;
    w.app.focus = true;
    w.settle();
    w.text("File");
    assert!(crate::commands::get(crate::commands::Action::FocusMode).label == "Focus mode");
    assert!(
        w.app
            .command_disabled(crate::commands::Action::FocusMode)
            .is_some()
    );
}

#[test]
fn the_history_scrubber_walks_back_and_forth_through_undo_steps() {
    let mut w = Workspace::sized([1280.0, 800.0]);
    for _ in 0..5 {
        w.app.new_layer();
        finish_jobs(&mut w.app);
    }
    w.settle();
    let layers = w.app.doc.layers.len();
    assert_eq!(w.app.history_position(), (5, 0));
    w.app
        .execute_command(crate::commands::Action::HistoryScrubber);
    w.settle();
    w.text("Step 5 of 5");
    // As the slider would ask: back to the first step, then to the latest.
    w.app.history_scrub = Some(1);
    for _ in 0..10 {
        w.frame(vec![]);
        finish_jobs(&mut w.app);
    }
    assert_eq!(w.app.history_position(), (1, 4));
    assert_eq!(w.app.doc.layers.len(), layers - 4);
    assert!(w.app.history_scrub.is_none());
    w.click(w.text("Latest"));
    for _ in 0..10 {
        w.frame(vec![]);
        finish_jobs(&mut w.app);
    }
    assert_eq!(w.app.history_position(), (5, 0));
    assert_eq!(w.app.doc.layers.len(), layers);
    // Turned off, the window closes and the command is unavailable.
    w.app.extras.history_scrubber = false;
    w.settle();
    assert!(!w.app.history_scrubber_open);
    assert!(
        w.app
            .command_disabled(crate::commands::Action::HistoryScrubber)
            .is_some()
    );
}

#[test]
fn the_pen_side_button_opens_a_layer_rows_menu_however_long_it_is_held() {
    let mut w = Workspace::sized([1280.0, 800.0]);
    w.app.doc.layers[0].name = "Ink".into();
    w.app.inspector_override = Some(true);
    w.settle();
    let row = w.text("Ink");
    let side = |pressed, pos| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    let mut clicked = false;
    let away = |_: egui::Pos2| false;
    // Pressed, held well past a click's time while the hovering pen drifts,
    // then let go: as the side button arrives from the pen reader.
    let events = crate::input::side_clicks(
        vec![egui::Event::PointerMoved(row), side(true, row)],
        &mut clicked,
        &away,
    );
    w.frame(events);
    for step in 1..30 {
        let drift = row + egui::vec2(step as f32 * 0.5, 0.0);
        w.frame(crate::input::side_clicks(
            vec![egui::Event::PointerMoved(drift)],
            &mut clicked,
            &away,
        ));
    }
    let released = row + egui::vec2(15.0, 0.0);
    w.frame(crate::input::side_clicks(
        vec![side(false, released)],
        &mut clicked,
        &away,
    ));
    w.settle();
    w.text("Rename");
    w.text("Duplicate");
}

#[test]
fn the_side_button_on_the_canvas_does_what_pen_settings_ask() {
    use crate::pen_settings::SideAction;
    let press = |w: &mut Workspace| {
        let at = w.app.canvas_area.center();
        let side = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        w.frame(vec![egui::Event::PointerMoved(at), side(true)]);
        w.frame(vec![side(false)]);
        w.settle();
    };
    // The quick menu, by default.
    let mut w = Workspace::sized([1280.0, 800.0]);
    press(&mut w);
    assert!(w.app.quick_menu.is_some());
    // Pick color: the color under the pen.
    let mut w = Workspace::sized([1280.0, 800.0]);
    let (width, height) = (w.app.doc.width, w.app.doc.height);
    w.app.doc.layers[0].pixels = [30, 160, 90, 255].repeat(width * height).into();
    w.app.changed();
    w.app.pen.side = SideAction::PickColor;
    w.settle();
    press(&mut w);
    assert!(w.app.quick_menu.is_none());
    assert_eq!(w.app.color, [30, 160, 90]);
    // Undo.
    let mut w = Workspace::sized([1280.0, 800.0]);
    w.app.new_layer();
    finish_jobs(&mut w.app);
    let layers = w.app.doc.layers.len();
    w.app.pen.side = SideAction::Undo;
    w.settle();
    press(&mut w);
    finish_jobs(&mut w.app);
    assert_eq!(w.app.doc.layers.len(), layers - 1);
    // Eraser on and off.
    let mut w = Workspace::sized([1280.0, 800.0]);
    w.app.pen.side = SideAction::ToggleEraser;
    w.settle();
    press(&mut w);
    assert!(w.app.tool == crate::tools::Tool::Eraser);
    press(&mut w);
    assert!(w.app.tool == crate::tools::Tool::Brush);
}

#[test]
fn tool_windows_open_as_palettes_in_the_palette_styles_and_as_windows_in_classic() {
    use crate::dock::Palette;
    use dudel_ui::style::Layout;
    for layout in [Layout::Slate, Layout::Float, Layout::Atelier] {
        let mut w = Workspace::sized([1600.0, 1000.0]);
        w.app.interface.layout = layout;
        for _ in 0..12 {
            w.frame(vec![]);
        }
        w.app.model_view.open = true;
        w.app.references.open = true;
        w.app.mixing.open = true;
        w.app.history_scrubber_open = true;
        for _ in 0..8 {
            w.frame(vec![]);
        }
        for palette in [
            Palette::Model,
            Palette::References,
            Palette::Mixing,
            Palette::History,
        ] {
            assert!(w.app.palette_present(palette), "{layout:?}: {palette:?}");
        }
        // Their contents show inside the palettes, not as windows.
        w.text("Open model…");
        w.text("Nothing to go back to yet. Every change you make adds a step.");
        assert!(!w.app.model_view.open && !w.app.references.open);
        // As a palette the model still counts as shown, so its layout lines
        // stay on the canvas.
        assert!(w.app.model_shown());
        // Closed from the Window menu like any palette.
        w.app.hide_palette(Palette::Model);
        w.settle();
        assert!(!w.app.palette_present(Palette::Model));
        assert!(!w.app.model_shown());
    }
    // Classic has no palettes: the 3D model is a window.
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.app.model_view.open = true;
    w.settle();
    assert!(w.app.model_view.open);
    w.text("Open model…");
}

#[test]
fn the_timeline_closes_from_its_own_strip_and_keeps_every_layer() {
    use dudel_ui::style::Layout;
    for layout in [Layout::Classic, Layout::Slate] {
        let mut w = Workspace::sized([1600.0, 1000.0]);
        w.app.interface.layout = layout;
        for _ in 0..12 {
            w.frame(vec![]);
        }
        w.app.new_layer();
        finish_jobs(&mut w.app);
        w.app
            .execute_command(crate::commands::Action::AnimationTimeline);
        finish_jobs(&mut w.app);
        w.settle();
        assert!(w.app.doc.animation.is_some());
        let shown = |w: &Workspace, text: &str| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.text(text))).is_ok()
        };
        if layout == Layout::Slate {
            use crate::dock::Palette;
            // Starting to animate opened the Timeline palette.
            assert!(w.app.palette_present(Palette::Timeline));
            // The owner's case: Window › Timeline unchecked hides the
            // timeline and nothing takes its place; the canvas stays animated.
            w.app.hide_palette(Palette::Timeline);
            w.settle();
            assert!(!w.app.palette_present(Palette::Timeline));
            assert!(!shown(&w, "+ Frame"), "no bar left behind");
            assert!(w.app.doc.animation.is_some());
            // Window › Timeline brings it back.
            w.app.show_palette(Palette::Timeline);
            w.settle();
            assert!(shown(&w, "+ Frame"));
        }
        let layers = w.app.doc.layers.len();
        w.click(w.text("Close timeline"));
        finish_jobs(&mut w.app);
        w.settle();
        assert!(w.app.doc.animation.is_none(), "animation is off");
        assert_eq!(w.app.doc.layers.len(), layers, "every layer stays");
        assert!(
            !shown(&w, "+ Frame") && !shown(&w, "Close timeline"),
            "the strip is gone"
        );
        if layout == Layout::Slate {
            // Opening an animated project shows its timeline.
            let mut animated = w.app.doc.clone();
            animated.animation = Some(Default::default());
            w.app.hide_palette(crate::dock::Palette::Timeline);
            w.settle();
            w.app
                .apply_action(crate::document_actions::Action::Replace {
                    document: Box::new(animated),
                    path: None,
                    modified: false,
                    status: "Opened",
                });
            w.settle();
            assert!(w.app.palette_present(crate::dock::Palette::Timeline));
            w.text("Close timeline");
            continue;
        }
        // Undo brings the timeline back.
        w.app.undo();
        finish_jobs(&mut w.app);
        w.settle();
        assert!(w.app.doc.animation.is_some());
        w.text("Close timeline");
    }
}

#[test]
fn a_paper_is_kept_as_a_preset_chosen_again_and_deleted() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (smooth)"));
    ui.click(ui.text("Rough"));
    ui.app
        .paper_form
        .as_mut()
        .unwrap()
        .paper
        .as_mut()
        .unwrap()
        .roughness = 0.33;
    ui.settle();
    ui.click(ui.text("Save as preset…"));
    ui.frame(vec![egui::Event::Text("Studio rough".into())]);
    ui.click(ui.text("Save"));
    assert_eq!(ui.app.presets.papers.len(), 1);
    assert_eq!(ui.app.presets.papers[0].name, "Studio rough");
    // The preset is one of the choices now, and names the paper.
    ui.text("Studio rough");
    ui.click(ui.text("Apply"));
    ui.finish_geometry();
    assert_eq!(ui.app.paper_name(), "Studio rough");
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (Studio rough)"));
    ui.click(ui.text("Smooth"));
    ui.click(ui.text("Apply"));
    ui.finish_geometry();
    assert!(ui.app.doc.paper.is_none());
    // Right-click deletes the artist's own preset.
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (smooth)"));
    ui.side_button(ui.text("Studio rough"));
    ui.click(ui.text("Delete preset"));
    assert!(ui.app.presets.papers.is_empty());
}

#[test]
fn a_picture_becomes_the_paper_and_its_preparation_can_change() {
    let directory = tempfile::tempdir().unwrap();
    // A sheet lit from the left, with fine bumps on it.
    let (w, h) = (96u32, 64u32);
    let picture = image::RgbaImage::from_fn(w, h, |x, y| {
        let bump = if (x * 7 + y * 13) % 5 == 0 { 60 } else { 0 };
        let v = (60 + x + bump).min(255) as u8;
        image::Rgba([v, v, v, 255])
    });
    let path = directory.path().join("scan.png");
    picture.save(&path).unwrap();
    let tiny = directory.path().join("tiny.png");
    image::RgbaImage::new(4, 4).save(&tiny).unwrap();

    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (smooth)"));
    ui.text("From a picture…");
    // A picture too small to be paper is refused, with the reason.
    ui.app.paper_picture_from(tiny);
    ui.settle();
    assert!(ui.app.paper_form.as_ref().unwrap().paper.is_none());
    ui.text("The picture is too small: use one at least 16 pixels on each side");
    ui.app.paper_picture_from(path);
    ui.settle();
    let paper = ui.app.paper_form.as_ref().unwrap().paper.unwrap();
    assert_eq!(paper.pattern, crate::paper::Pattern::Image);
    let first = paper.image.unwrap();
    assert_eq!((first.width(), first.height()), (96, 64));
    // Preparing the picture again changes its heights; Size replaces Grain size.
    ui.text("Size");
    ui.click(ui.text("Invert"));
    let inverted = ui
        .app
        .paper_form
        .as_ref()
        .unwrap()
        .paper
        .unwrap()
        .image
        .unwrap();
    assert_ne!(inverted, first);
    // A pattern can be tried and the picture chosen again.
    ui.click(ui.text("Weave"));
    assert!(
        ui.app
            .paper_form
            .as_ref()
            .unwrap()
            .paper
            .unwrap()
            .image
            .is_none()
    );
    ui.text("Grain size");
    ui.click(ui.text("Picture"));
    let paper = ui.app.paper_form.as_ref().unwrap().paper.unwrap();
    assert_eq!(paper.image, Some(inverted));
    ui.click(ui.text("Apply"));
    ui.finish_geometry();
    assert_eq!(ui.app.doc.paper, Some(paper));
    assert_eq!(ui.app.paper_name(), "Picture");
    ui.click(ui.text("Canvas"));
    ui.text("Paper… (picture)");
}

#[test]
fn the_canvas_is_kept_as_a_template_and_new_canvases_start_from_it() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    ui.app.doc.paper = Some(crate::paper::Paper::presets()[1].1);
    ui.app.doc.drying = crate::wet::Drying::Strokes(4);
    ui.app.doc.layers[0].name = "Ground".into();
    ui.app.doc.add_layer();
    ui.app.doc.layers[1].name = "Washes".into();
    ui.app.doc.layers[1].material = Some(crate::material::Material::new(
        crate::material::Settings::new(crate::material::Kind::Watercolor),
    ));
    ui.app.changed();
    ui.settle();
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Save as template…"));
    ui.frame(vec![egui::Event::Text("My sheet".into())]);
    ui.click(ui.text("Save"));
    ui.settle();
    let template = ui.app.presets.templates[0].clone();
    assert_eq!(template.name, "My sheet");
    assert_eq!(template.setup.drying, crate::wet::Drying::Strokes(4));
    assert_eq!(template.setup.layers.len(), 2);
    // New canvas lists it; choosing it and creating gives its layers.
    ui.app.open_new_canvas();
    ui.settle();
    ui.click(ui.text("My sheet"));
    assert_eq!(ui.app.new_canvas_form.template.as_ref(), Some(&template));
    ui.click(ui.text("Create canvas"));
    ui.settle();
    assert!(!ui.app.new_canvas);
    let names: Vec<&str> = ui.app.doc.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Ground", "Washes"]);
    assert_eq!(ui.app.doc.paper, template.setup.paper);
    assert_eq!(ui.app.doc.drying, crate::wet::Drying::Strokes(4));
    assert!(
        ui.app
            .doc
            .layers
            .iter()
            .all(|l| l.pixels.iter().all(|b| *b == 0))
    );
}

#[test]
fn presets_travel_in_a_file_and_a_bad_file_changes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mine.dudelpresets");
    let mut app = Dudel::default();
    app.presets
        .keep_paper("Studio rough", crate::paper::Paper::presets()[2].1)
        .unwrap();
    app.presets
        .keep_material(
            "Wet edges",
            crate::material::Settings {
                edges: 0.9,
                ..crate::material::Settings::new(crate::material::Kind::Watercolor)
            },
        )
        .unwrap();
    app.export_presets_to(path.clone());
    assert_eq!(app.status, "Exported 2 presets");
    let mut other = Dudel::default();
    other.import_presets_from(path.clone());
    assert_eq!(other.status, "Added 2 presets and templates");
    assert_eq!(other.presets, app.presets);
    // A damaged file is refused whole.
    let mut text = std::fs::read_to_string(&path).unwrap();
    text = text.replace("\"Studio rough\"", "\"\"");
    std::fs::write(&path, text).unwrap();
    let mut third = Dudel::default();
    third.import_presets_from(path);
    assert!(third.status.starts_with("Preset file:"), "{}", third.status);
    assert!(third.presets.is_empty());
}

/// Whether `wanted` is drawn anywhere in the last frame.
fn shows(ui: &Workspace, wanted: &str) -> bool {
    fn find(shape: &egui::Shape, wanted: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text() == wanted,
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| find(s, wanted)),
            _ => false,
        }
    }
    ui.output.shapes.iter().any(|s| find(&s.shape, wanted))
}

/// A texture graph template that bakes quickly, by name.
fn texture_template(name: &str) -> dudel_core::texture_graph::TextureGraph {
    dudel_core::texture_graph::templates()
        .into_iter()
        .find(|t| t.name == name)
        .unwrap()
        .graph
}

#[test]
fn a_paper_made_from_a_graph_keeps_it_and_opens_it_again() {
    use crate::texture_editor::Target;
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.settle();
    ui.click(ui.text("Canvas"));
    ui.click(ui.text("Paper… (smooth)"));
    ui.click(ui.text("From a graph…"));
    ui.settle();
    // The editor opens on a template, with the Paper window waiting behind.
    assert_eq!(
        ui.app.texture_editor.as_ref().unwrap().target,
        Target::Paper
    );
    assert!(!shows(&ui, "From a picture…"));
    let dots = texture_template("Dots");
    ui.app.texture_editor.as_mut().unwrap().graph = dots.clone();
    ui.settle();
    ui.click(ui.text("Apply"));
    ui.settle();
    // Apply bakes the paper into the Paper window and returns to it.
    assert!(ui.app.texture_editor.is_none());
    let paper = ui.app.paper_form.as_ref().unwrap().paper.unwrap();
    assert_eq!(paper.pattern, crate::paper::Pattern::Image);
    assert_eq!(paper.graph.unwrap().graph(), &dots);
    let image = paper.image.unwrap();
    assert_eq!(image.width(), dudel_core::paper_image::MAX_SIDE);
    ui.text("Graph");
    ui.text("Edit graph…");
    // Trying a pattern and coming back to the graph keeps the graph.
    ui.click(ui.text("Weave"));
    assert_eq!(
        ui.app.paper_form.as_ref().unwrap().paper.unwrap().graph,
        None
    );
    ui.text("From a graph…");
    ui.click(ui.text("Graph"));
    assert_eq!(ui.app.paper_form.as_ref().unwrap().paper.unwrap(), paper);
    ui.click(ui.text("Apply"));
    ui.finish_geometry();
    assert_eq!(ui.app.doc.paper, Some(paper));
    // The canvas's paper opens its graph again; Close returns unchanged.
    ui.click(ui.text("Canvas"));
    assert_eq!(ui.app.paper_name(), "Graph");
    ui.click(ui.text("Paper… (graph)"));
    ui.click(ui.text("Edit graph…"));
    ui.settle();
    assert_eq!(ui.app.texture_editor.as_ref().unwrap().graph, dots);
    ui.click(ui.text("Close"));
    ui.settle();
    assert!(ui.app.texture_editor.is_none());
    assert_eq!(ui.app.paper_form.as_ref().unwrap().paper, Some(paper));
    ui.text("From a picture…");
}

#[test]
fn a_brush_tip_and_grain_made_from_graphs_keep_them_and_graphs_become_presets() {
    use crate::texture_editor::Target;
    let mut ui = Workspace::sized([1600.0, 900.0]);
    ui.app.select_tool(crate::tools::Tool::Brush);
    ui.app.tool_panel_override = Some(true);
    ui.app.inspector_override = Some(true);
    ui.app.sidebar_widths[0] = Some(260.0);
    ui.settle();
    ui.click(ui.text("Tip"));
    ui.click(ui.text("From a graph…"));
    ui.settle();
    assert_eq!(ui.app.texture_editor.as_ref().unwrap().target, Target::Tip);
    let dots = texture_template("Dots");
    {
        let editor = ui.app.texture_editor.as_mut().unwrap();
        editor.graph = dots.clone();
        editor.round = false;
    }
    ui.settle();
    ui.click(ui.text("Apply"));
    ui.settle();
    // The tip is made and kept with its graph; the editor stays to try it.
    assert!(ui.app.texture_editor.is_some());
    assert_eq!(ui.app.brush.tip, crate::brush::Tip::Image);
    let source = ui.app.brush.tip_graph.clone().unwrap();
    assert_eq!((source.graph.clone(), source.round), (dots.clone(), false));
    let check = || Ok(());
    assert!(ui.app.brush.image == Some(dots.tip(false, &check).unwrap()));
    // Save as preset keeps the graph in the artist's library.
    ui.click(ui.text("Save as preset…"));
    ui.frame(vec![egui::Event::Text("Polka".into())]);
    ui.click(ui.text("Save"));
    assert_eq!(ui.app.presets.textures.len(), 1);
    assert_eq!(ui.app.presets.textures[0].graph, dots);
    ui.click(ui.text("Close"));
    ui.settle();
    // Edit graph… opens the tip's own graph, as it was rounded.
    ui.click(ui.text("Edit graph…"));
    ui.settle();
    let editor = ui.app.texture_editor.as_ref().unwrap();
    assert_eq!((editor.graph.clone(), editor.round), (dots.clone(), false));
    ui.click(ui.text("Close"));
    ui.settle();

    // The grain, from the preset under Templates.
    ui.app.brush.grain_amount = 0.0;
    ui.click(ui.text("Texture"));
    ui.click(ui.text("From a graph…"));
    ui.settle();
    assert_eq!(
        ui.app.texture_editor.as_ref().unwrap().target,
        Target::Grain
    );
    ui.click(ui.text("Templates"));
    ui.click(ui.text("Polka"));
    ui.settle();
    assert_eq!(ui.app.texture_editor.as_ref().unwrap().graph, dots);
    ui.click(ui.text("Apply"));
    ui.settle();
    assert_eq!(ui.app.brush.grain_graph.as_ref(), Some(&dots));
    assert_eq!(
        ui.app.brush.grain_amount, 0.5,
        "a grain that did nothing shows"
    );
    ui.app.brush.validate().unwrap();
    ui.click(ui.text("Close"));
    ui.settle();
    // Back to the built-in grain drops the graph with it.
    ui.click(ui.text("Built-in grain"));
    assert!(ui.app.brush.grain.is_none() && ui.app.brush.grain_graph.is_none());
    ui.text("From a graph…");
    // Graph presets travel in preset files.
    let file = dudel_core::library::Library::decode(&ui.app.presets.encode()).unwrap();
    assert_eq!(file.textures, ui.app.presets.textures);
}

#[test]
fn fingers_on_the_canvas_pinch_turn_and_tap_through_the_app() {
    let mut ui = Workspace::sized([1280.0, 800.0]);
    ui.app.input.test_fingers = true;
    ui.settle();
    let area = ui.app.canvas_area;
    let center = area.center();
    let touch = |id: u64, phase: egui::TouchPhase, at: egui::Pos2| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos: at,
        force: None,
    };
    let (a, b) = (
        center - egui::vec2(60.0, 0.0),
        center + egui::vec2(60.0, 0.0),
    );
    let under = |ui: &Workspace, at: egui::Pos2| ui.app.view(ui.app.canvas_area).to_doc(at);
    let (doc_a, doc_b) = (under(&ui, a), under(&ui, b));
    let zoom = ui.app.zoom;
    let layers = ui.app.doc.layers.len();
    // Pinch apart, and twist past the latch: the artwork stays under the
    // fingers, larger and turned.
    ui.frame(vec![
        touch(1, egui::TouchPhase::Start, a),
        touch(2, egui::TouchPhase::Start, b),
    ]);
    let turn = 0.5f32;
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        let half = egui::Vec2::angled(turn * t) * (60.0 + 60.0 * t);
        ui.frame(vec![
            touch(1, egui::TouchPhase::Move, center - half),
            touch(2, egui::TouchPhase::Move, center + half),
        ]);
    }
    let half = egui::Vec2::angled(turn) * 120.0;
    assert!(
        (ui.app.zoom / zoom - 2.0).abs() < 1e-3,
        "{}",
        ui.app.zoom / zoom
    );
    assert!((ui.app.rotation - turn).abs() < 1e-3, "{}", ui.app.rotation);
    assert!((under(&ui, center - half) - doc_a).length() < 0.05);
    assert!((under(&ui, center + half) - doc_b).length() < 0.05);
    ui.frame(vec![
        touch(1, egui::TouchPhase::End, center - half),
        touch(2, egui::TouchPhase::End, center + half),
    ]);
    // Nothing was painted or added by the fingers.
    assert_eq!(ui.app.doc.layers.len(), layers);
    assert!(!ui.app.dirty && !ui.app.stroking);

    // A two-finger tap undoes, a three-finger tap redoes.
    ui.app.execute_command(crate::commands::Action::NewLayer);
    ui.settle();
    assert_eq!(ui.app.doc.layers.len(), layers + 1);
    let tap = |ui: &mut Workspace, fingers: u64| {
        let at = |i: u64| center + egui::vec2(40.0 * i as f32, 0.0);
        ui.frame(
            (1..=fingers)
                .map(|i| touch(10 + i, egui::TouchPhase::Start, at(i)))
                .collect(),
        );
        ui.frame(
            (1..=fingers)
                .map(|i| touch(10 + i, egui::TouchPhase::End, at(i)))
                .collect(),
        );
        ui.settle();
    };
    tap(&mut ui, 2);
    assert_eq!(ui.app.doc.layers.len(), layers);
    tap(&mut ui, 3);
    assert_eq!(ui.app.doc.layers.len(), layers + 1);
    // With the pen near the screen, fingers do nothing.
    ui.app.input.test_pen_near = true;
    tap(&mut ui, 2);
    assert_eq!(ui.app.doc.layers.len(), layers + 1);
    let zoom = ui.app.zoom;
    ui.frame(vec![
        touch(21, egui::TouchPhase::Start, a),
        touch(22, egui::TouchPhase::Start, b),
    ]);
    ui.frame(vec![
        touch(21, egui::TouchPhase::Move, a - egui::vec2(80.0, 0.0)),
        touch(22, egui::TouchPhase::Move, b + egui::vec2(80.0, 0.0)),
    ]);
    assert_eq!(ui.app.zoom, zoom);
}

impl Workspace {
    /// Pen packets at document points, one frame each, the pen staying down.
    fn pen_path(&mut self, points: &[[f32; 2]], start: bool) {
        for (i, p) in points.iter().enumerate() {
            let at = self.canvas_screen(*p);
            let sample = crate::stroke::Sample {
                x: at.x,
                y: at.y,
                pressure: 1.0,
                pressure_known: true,
                ..Default::default()
            };
            let packet = if start && i == 0 {
                crate::input::Packet::Start(sample)
            } else {
                crate::input::Packet::Move(sample)
            };
            self.frame_packets(vec![egui::Event::PointerMoved(at)], &[packet]);
        }
    }
    fn pen_lift(&mut self, at: [f32; 2]) {
        let at = self.canvas_screen(at);
        let sample = crate::stroke::Sample {
            x: at.x,
            y: at.y,
            pressure: 1.0,
            pressure_known: true,
            ..Default::default()
        };
        self.frame_packets(vec![], &[crate::input::Packet::End(sample)]);
        self.finish_geometry();
    }
    /// The most paint within `reach` pixels of `at` on the active layer.
    fn paint_near(&self, at: [f32; 2], reach: i64) -> u8 {
        let doc = &self.app.doc;
        let pixels = &doc.layers[doc.active].pixels;
        let mut most = 0;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (x, y) = (at[0] as i64 + dx, at[1] as i64 + dy);
                if (0..doc.width as i64).contains(&x) && (0..doc.height as i64).contains(&y) {
                    most = most.max(pixels.rgba(y as usize * doc.width + x as usize)[3]);
                }
            }
        }
        most
    }
    fn painted_pixels(&self) -> usize {
        let doc = &self.app.doc;
        let pixels = &doc.layers[doc.active].pixels;
        (0..doc.width * doc.height)
            .filter(|p| pixels.rgba(*p)[3] > 0)
            .count()
    }
}

fn shape_workspace() -> Workspace {
    let mut w = Workspace::new();
    w.app.select_tool(crate::tools::Tool::Brush);
    w.app.brush.size = 6.0;
    w.app.brush.stabilization = 0.0;
    w.settle();
    w
}

#[test]
fn a_rectangle_drag_previews_then_paints_its_outline_with_the_brush() {
    let mut w = shape_workspace();
    w.app.shapes.kind = dudel_core::shapes::StrokeShape::Rectangle;
    let path: Vec<[f32; 2]> = (0..=10)
        .map(|i| [300.0 + 30.0 * i as f32, 250.0 + 20.0 * i as f32])
        .collect();
    w.pen_path(&path, true);
    w.app.flush_render_queue();
    assert!(
        w.app
            .shape_stroke
            .as_ref()
            .and_then(crate::shape_stroke::ShapeStroke::dragged)
            .is_some(),
        "the drag shows its shape"
    );
    assert_eq!(
        w.painted_pixels(),
        0,
        "nothing is painted until the pen lifts"
    );
    w.pen_lift([600.0, 450.0]);
    for side in [
        [450.0, 250.0],
        [600.0, 350.0],
        [450.0, 450.0],
        [300.0, 350.0],
    ] {
        assert!(w.paint_near(side, 2) > 0, "{side:?} is on the outline");
    }
    assert_eq!(
        w.paint_near([450.0, 350.0], 40),
        0,
        "the inside stays empty"
    );
    assert!(w.app.shape_stroke.is_none());
    // One undo step takes the whole shape away.
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(w.painted_pixels(), 0);
}

#[test]
fn make_flats_colors_closed_line_art_on_a_layer_underneath() {
    let mut w = shape_workspace();
    w.app.shapes.kind = dudel_core::shapes::StrokeShape::Rectangle;
    let path: Vec<[f32; 2]> = (0..=10)
        .map(|i| [300.0 + 30.0 * i as f32, 250.0 + 20.0 * i as f32])
        .collect();
    w.pen_path(&path, true);
    w.pen_lift([600.0, 450.0]);
    w.app.flush_render_queue();
    let lines = w.app.doc.layers[w.app.doc.active].id;
    let layers = w.app.doc.layers.len();
    assert!(
        w.app
            .command_disabled(crate::commands::Action::MakeFlats)
            .is_none()
    );
    w.app.execute_command(crate::commands::Action::MakeFlats);
    finish_jobs(&mut w.app);
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.layers.len(), layers + 1, "{}", w.app.status);
    let doc = &w.app.doc;
    let flats = &doc.layers[doc.active];
    assert_eq!(flats.name, "Flats");
    assert_eq!(
        doc.layers[doc.active + 1].id,
        lines,
        "flats sit under the lines"
    );
    assert_eq!(
        w.paint_near([450.0, 350.0], 0),
        255,
        "the inside is flatted"
    );
    assert_eq!(
        w.paint_near([450.0, 252.0], 0),
        255,
        "flats run under the line"
    );
    assert_eq!(
        w.paint_near([100.0, 100.0], 0),
        0,
        "the background stays empty"
    );
    // One undo takes the flats away again.
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.layers.len(), layers);
    assert_eq!(w.app.doc.layers[w.app.doc.active].id, lines);
    // A second shape beside it, then a selection around the first only:
    // only what the selection covers is flatted.
    let path: Vec<[f32; 2]> = (0..=10)
        .map(|i| [700.0 + 15.0 * i as f32, 250.0 + 20.0 * i as f32])
        .collect();
    w.app.select_paint_target(
        w.app.doc.layers.iter().position(|l| l.id == lines).unwrap(),
        None,
    );
    w.pen_path(&path, true);
    w.pen_lift([850.0, 450.0]);
    w.app.flush_render_queue();
    w.app.set_selection(Some(crate::selection::Selection {
        left: 250,
        top: 200,
        right: 650,
        bottom: 500,
    }));
    w.app.execute_command(crate::commands::Action::MakeFlats);
    finish_jobs(&mut w.app);
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.layers.len(), layers + 1, "{}", w.app.status);
    assert!(
        w.app.status.contains("inside the selection"),
        "{}",
        w.app.status
    );
    assert_eq!(w.paint_near([350.0, 350.0], 0), 255);
    assert_eq!(w.paint_near([775.0, 350.0], 0), 0, "outside the selection");
}

#[test]
fn flats_from_visible_layers_use_panel_borders_and_go_under_the_lines() {
    let mut w = shape_workspace();
    w.app.shapes.kind = dudel_core::shapes::StrokeShape::Rectangle;
    let path: Vec<[f32; 2]> = (0..=10)
        .map(|i| [300.0 + 30.0 * i as f32, 250.0 + 20.0 * i as f32])
        .collect();
    w.pen_path(&path, true);
    w.pen_lift([600.0, 450.0]);
    w.app.flush_render_queue();
    let lines = w.app.doc.layers[w.app.doc.active].id;
    // One panel over the page, its border on a layer of its own on top.
    w.app.execute_command(crate::commands::Action::ComicPanels);
    w.app.panels_dialog.layout.as_mut().unwrap().columns = vec![1];
    w.app.add_panels();
    finish_jobs(&mut w.app);
    w.app.flush_render_queue();
    let panels = w.app.doc.layers.last().unwrap().id;
    assert_eq!(w.app.doc.layers[w.app.doc.active].id, panels);
    let layers = w.app.doc.layers.len();
    w.app
        .execute_command(crate::commands::Action::MakeFlatsVisible);
    finish_jobs(&mut w.app);
    w.app.flush_render_queue();
    assert_eq!(w.app.doc.layers.len(), layers + 1, "{}", w.app.status);
    let doc = &w.app.doc;
    let flats = doc.active;
    assert_eq!(doc.layers[flats].name, "Flats");
    assert_eq!(doc.layers[flats + 1].id, lines, "under the lowest lines");
    assert_eq!(
        doc.layers.last().unwrap().id,
        panels,
        "the panels stay on top"
    );
    assert_eq!(w.paint_near([450.0, 350.0], 0), 255, "inside the shape");
    // The panel's border closes the space around the shape into a flat;
    // the margin outside it is the background.
    assert_eq!(w.paint_near([150.0, 150.0], 0), 255, "inside the panel");
    assert_eq!(w.paint_near([5.0, 5.0], 0), 0, "the page margin");
}

#[test]
fn a_loop_held_still_snaps_to_a_circle_and_a_wave_stays_freehand() {
    let mut w = shape_workspace();
    assert!(w.app.shapes.hold_to_snap, "on by default");
    let center = [500.0f32, 380.0];
    // A wobbly loop, drawn by hand.
    let path: Vec<[f32; 2]> = (0..=80)
        .map(|i| {
            let t = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * 1.03 * i as f32 / 80.0;
            let r = 150.0 + 8.0 * (t * 5.0).sin();
            [center[0] + r * t.cos(), center[1] + r * t.sin()]
        })
        .collect();
    w.pen_path(&path, true);
    let last = *path.last().unwrap();
    // Held still for longer than the hold time: frames go by with no packets.
    for _ in 0..16 {
        w.frame(vec![]);
    }
    assert!(
        w.app.status.contains("Snapped to a circle"),
        "{}",
        w.app.status
    );
    w.pen_lift(last);
    // The clean circle is painted; the hand's wobble is gone.
    for i in 0..12 {
        let t = std::f32::consts::TAU * i as f32 / 12.0;
        let on = [center[0] + 150.0 * t.cos(), center[1] + 150.0 * t.sin()];
        assert!(w.paint_near(on, 3) > 0, "{on:?} is on the circle");
    }
    // Where the loop bulged 8 px out (5t = 90°): the circle passes inside it.
    let t = std::f32::consts::PI / 10.0;
    let wobble_peak = [center[0] + 158.0 * t.cos(), center[1] + 158.0 * t.sin()];
    assert_eq!(
        w.paint_near(wobble_peak, 1),
        0,
        "{wobble_peak:?} was only in the freehand loop"
    );
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(w.painted_pixels(), 0, "the snapped shape is one undo step");

    // Still holding after the snap, the pen sizes the shape: moving out
    // from the center by a fifth makes the circle a fifth bigger.
    w.pen_path(&path, true);
    for _ in 0..16 {
        w.frame(vec![]);
    }
    let out = [
        center[0] + (last[0] - center[0]) * 1.2,
        center[1] + (last[1] - center[1]) * 1.2,
    ];
    w.pen_path(&[out], false);
    w.pen_lift(out);
    let below = [center[0], center[1] + 180.0];
    assert!(
        w.paint_near(below, 4) > 0,
        "the circle grew to about 180 px"
    );
    assert_eq!(w.paint_near([center[0], center[1] + 150.0], 3), 0);
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(w.painted_pixels(), 0);

    // A wave held still is not a shape: it stays as drawn.
    let wave: Vec<[f32; 2]> = (0..=60)
        .map(|i| {
            [
                200.0 + 10.0 * i as f32,
                380.0 + 60.0 * (i as f32 * 0.3).sin(),
            ]
        })
        .collect();
    w.pen_path(&wave, true);
    for _ in 0..16 {
        w.frame(vec![]);
    }
    assert!(!w.app.status.contains("Snapped"), "{}", w.app.status);
    w.pen_lift(*wave.last().unwrap());
    let peak = wave[5]; // near the first crest
    assert!(w.paint_near(peak, 3) > 0, "the wave is painted as drawn");
}

#[test]
fn quick_mask_paints_the_selection_and_never_reaches_a_saved_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Quick.dudel");
    let mut w = shape_workspace();
    w.app.brush.size = 20.0;
    let layers = w.app.doc.layers.len();
    let artwork = w.app.doc.layers[w.app.doc.active].id;
    w.app.set_selection(Some(crate::selection::Selection {
        left: 100,
        top: 100,
        right: 200,
        bottom: 200,
    }));
    w.finish_geometry();
    w.key(egui::Key::Q, Default::default());
    w.finish_geometry();
    assert!(
        w.app.quick_mask_on() && w.app.painting_quick_mask(),
        "{}",
        w.app.status
    );
    assert_eq!(w.app.doc.layers.len(), layers + 1);
    assert!(w.app.doc.selection.is_none(), "strokes are not clipped");
    // Red over what is not selected, none over the selection.
    let red = |w: &Workspace, x: usize, y: usize| {
        let doc = &w.app.doc;
        doc.composite_rgba_pixel(y * doc.width + x)
    };
    let [r, g, ..] = red(&w, 400, 400).map(i32::from);
    assert!(r > g + 60, "{r} {g}");
    let [r, g, ..] = red(&w, 150, 150).map(i32::from);
    assert!(r <= g + 5, "{r} {g}");

    // The brush selects a stroke outside the rectangle.
    let stroke: Vec<[f32; 2]> = (0..=10).map(|i| [300.0 + 10.0 * i as f32, 300.0]).collect();
    w.pen_path(&stroke, true);
    w.pen_lift([400.0, 300.0]);
    w.finish_geometry();
    assert_eq!(
        w.app.doc.layers.len(),
        layers + 1,
        "the stroke stayed on the quick mask"
    );
    assert_eq!(
        w.app.doc.layers[0].pixels.rgba(300 * w.app.doc.width + 350)[3],
        0
    );

    // Saving now writes the artwork without the quick mask.
    w.app.save_to(path.clone(), None);
    finish_jobs(&mut w.app);
    let saved = crate::storage::load_project(&path).unwrap();
    assert_eq!(saved.layers.len(), layers);
    assert!(
        saved
            .layers
            .iter()
            .all(|l| l.name != crate::quick_mask::NAME)
    );
    assert!(w.app.quick_mask_on(), "saving leaves quick mask open");

    w.key(egui::Key::Q, Default::default());
    w.finish_geometry();
    assert!(!w.app.quick_mask_on());
    assert_eq!(w.app.doc.layers.len(), layers);
    assert_eq!(w.app.doc.layers[w.app.doc.active].id, artwork);
    assert!(w.app.input_stroke_target().is_raster());
    let mask = w
        .app
        .doc
        .selection_mask
        .clone()
        .expect("a painted selection");
    assert_eq!(mask.at(150, 150), 255);
    assert_eq!(mask.at(350, 300), 255);
    assert_eq!(mask.at(600, 500), 0);

    // Undo reopens quick mask with the brush on it again; redo finishes it.
    w.app.undo();
    w.finish_geometry();
    assert!(w.app.quick_mask_on() && w.app.painting_quick_mask());
    w.app.redo();
    w.finish_geometry();
    assert!(!w.app.quick_mask_on() && w.app.doc.selection_mask.is_some());
}

#[test]
fn quick_mask_tint_changes_at_once_and_stays_out_of_undo_and_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Tint.dudel");
    let mut w = shape_workspace();
    w.app.inspector_override = Some(true);
    w.app.brush.size = 20.0;
    w.app.set_selection(Some(crate::selection::Selection {
        left: 100,
        top: 100,
        right: 200,
        bottom: 200,
    }));
    w.finish_geometry();
    w.key(egui::Key::Q, Default::default());
    w.finish_geometry();
    let stroke: Vec<[f32; 2]> = (0..=10).map(|i| [300.0 + 10.0 * i as f32, 300.0]).collect();
    w.pen_path(&stroke, true);
    w.pen_lift([400.0, 300.0]);
    w.finish_geometry();
    w.app.save_to(path.clone(), None);
    finish_jobs(&mut w.app);
    w.settle();
    let seen = |w: &Workspace, x: usize, y: usize| {
        let doc = &w.app.doc;
        doc.composite_rgba_pixel(y * doc.width + x).map(i32::from)
    };
    let mask = |w: &Workspace| -> Vec<u8> {
        let doc = &w.app.doc;
        let mask = &doc.layers.last().unwrap().mask.as_ref().unwrap().coverage;
        (0..doc.width * doc.height)
            .map(|i| mask.at(i % doc.width, i / doc.width))
            .collect()
    };
    let [r, g, b, _] = seen(&w, 600, 500);
    assert!(r > g + 60 && r > b + 60, "red until chosen: {r} {g} {b}");
    let (steps, before) = (w.app.history.steps(), mask(&w));
    assert!(!w.app.modified, "saved");

    // The Blue swatch in the color panel.
    w.click(w.filled(egui::Color32::from_rgb(40, 100, 255)));
    w.settle();
    let [r, g, b, _] = seen(&w, 600, 500);
    assert!(b > r + 60 && b > g + 30, "blue at once: {r} {g} {b}");
    assert_eq!(seen(&w, 150, 150)[..3], [255; 3], "selected stays clear");
    assert!(mask(&w) == before, "the selection is the same");
    assert_eq!(w.app.history.steps(), steps, "no undo step");
    assert!(!w.app.modified, "a tint is not a change to the project");

    // Undoing past entering quick mask and back keeps the new tint.
    w.app.undo();
    w.app.undo();
    w.finish_geometry();
    assert!(!w.app.quick_mask_on());
    w.app.redo();
    w.app.redo();
    w.finish_geometry();
    w.settle();
    assert!(w.app.quick_mask_on() && mask(&w) == before);
    let [r, _, b, _] = seen(&w, 600, 500);
    assert!(b > r + 60, "{r} {b}");

    // Files hold neither the layer nor its tint; the settings keep it.
    w.app.save_to(path.clone(), None);
    finish_jobs(&mut w.app);
    let saved = crate::storage::load_project(&path).unwrap();
    assert_eq!(saved.layers.len(), w.app.doc.layers.len() - 1);
    let kept = w.app.encode_preferences().unwrap();
    let mut next = Dudel::default();
    assert_eq!(next.quick_mask_tint, crate::quick_mask::TINT);
    next.apply_preferences(crate::preferences::Preferences::decode(&kept).unwrap());
    assert_eq!(next.quick_mask_tint, [40, 100, 255]);
    // Settings from before the choice are red.
    let old = kept.replace("\"quick_mask_tint\":[40,100,255],", "");
    assert_ne!(old, kept);
    next.apply_preferences(crate::preferences::Preferences::decode(&old).unwrap());
    assert_eq!(next.quick_mask_tint, crate::quick_mask::TINT);

    w.key(egui::Key::Q, Default::default());
    w.finish_geometry();
    let mask = w.app.doc.selection_mask.clone().expect("a selection");
    assert_eq!((mask.at(150, 150), mask.at(350, 300)), (255, 255));
    assert_eq!(mask.at(600, 500), 0);
}

#[test]
fn dragging_a_timeline_cell_moves_that_frame() {
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.settle();
    w.app
        .execute_command(crate::commands::Action::AnimationTimeline);
    finish_jobs(&mut w.app);
    w.app.new_frame();
    finish_jobs(&mut w.app);
    w.app.new_frame();
    finish_jobs(&mut w.app);
    w.settle();
    let names = |w: &Workspace| -> Vec<String> {
        let (_, frames) = w.app.animation_frames().unwrap();
        frames
            .iter()
            .map(|f| w.app.doc.layers[f.entry].name.clone())
            .collect()
    };
    let before = names(&w);
    assert_eq!(before.len(), 3);
    let cells: Vec<egui::Rect> = w
        .ctx
        .data(|d| d.get_temp(egui::Id::new("timeline cells")))
        .expect("the timeline drew its cells");
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    // The first frame, dropped past the last one.
    let from = cells[0].center();
    let to = cells[2].right_center() + egui::vec2(4.0, 0.0);
    w.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
    for i in 1..=8 {
        let at = from.lerp(to, i as f32 / 8.0);
        w.frame(vec![egui::Event::PointerMoved(at)]);
    }
    w.frame(vec![button(to, false)]);
    finish_jobs(&mut w.app);
    w.settle();
    assert_eq!(
        names(&w),
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    let (_, frames) = w.app.animation_frames().unwrap();
    assert_eq!(
        crate::animation::frame_of(&frames, w.app.doc.active),
        Some(2),
        "the moved frame stays selected"
    );
}

#[test]
fn a_gradient_swatch_becomes_the_custom_gradient_and_can_be_saved() {
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.app.select_tool(crate::tools::Tool::Fill);
    w.app.gradient.active = true;
    w.settle();
    let sky = dudel_core::library::built_in_gradients()
        .into_iter()
        .find(|p| p.name == "Sky")
        .unwrap()
        .ramp;
    let swatch: egui::Rect = w
        .ctx
        .data(|d| d.get_temp(egui::Id::new(("gradient swatch", "Sky"))))
        .expect("the Gradient options show Dudel's gradients");
    w.click(swatch.center());
    assert_eq!(w.app.gradient.colors, crate::gradient_tool::Colors::Custom);
    assert_eq!(w.app.gradient.custom, sky);
    w.click(w.text("Save as preset…"));
    w.frame(vec![egui::Event::Text("My sky".into())]);
    w.click(w.text("Save"));
    assert_eq!(w.app.presets.gradients.len(), 1);
    assert_eq!(w.app.presets.gradients[0].name, "My sky");
    assert_eq!(w.app.presets.gradients[0].ramp, sky);
    let file = crate::library::Library::decode(&w.app.presets.encode()).unwrap();
    assert_eq!(file.gradients, w.app.presets.gradients);
}

#[test]
fn dropped_gimp_and_photoshop_gradients_join_the_swatches() {
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.app.select_tool(crate::tools::Tool::Fill);
    w.app.gradient.active = true;
    w.settle();
    let dir = std::env::temp_dir().join(format!("dudel-gradients-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ggr = dir.join("Warm.ggr");
    std::fs::write(
        &ggr,
        "GIMP Gradient\nName: Warm glow\n1\n0 0.5 1 1 0.5 0 1 1 1 0.6 1 0 0\n",
    )
    .unwrap();
    assert!(matches!(
        crate::image_paste::classify(ggr.clone()),
        crate::image_paste::Dropped::Gradients(_)
    ));
    w.app.import_gradients(ggr);
    assert_eq!(w.app.status, "Imported 1 gradient");
    assert_eq!(w.app.presets.gradients.len(), 1);
    assert_eq!(w.app.presets.gradients[0].name, "Warm glow");
    // The new gradient is shown, ready to use.
    assert_eq!(w.app.gradient.colors, crate::gradient_tool::Colors::Custom);
    assert_eq!(w.app.gradient.custom, w.app.presets.gradients[0].ramp);
    assert_eq!(w.app.gradient.custom.sample(0.0), [255, 128, 0, 255]);
    // A file that isn't a gradient changes nothing and says why.
    let junk = dir.join("junk.grd");
    std::fs::write(&junk, b"not a gradient").unwrap();
    w.app.import_gradients(junk);
    assert!(
        w.app.status.starts_with("Gradient file:"),
        "{}",
        w.app.status
    );
    assert_eq!(w.app.presets.gradients.len(), 1);
    w.settle();
    w.text("Import gradients…");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dropped_krita_gradient_joins_the_swatches_and_a_drawing_does_not() {
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.app.select_tool(crate::tools::Tool::Fill);
    w.app.gradient.active = true;
    w.settle();
    let dir = tempfile::tempdir().unwrap();
    let gradient = "<linearGradient id=\"Night sky\" gradientUnits=\"objectBoundingBox\">\
         <stop stop-color=\"#102040\" offset=\"0\" stop-opacity=\"1\"/>\
         <stop stop-color=\"#80c0ff\" offset=\"1\" stop-opacity=\"0.5\"/></linearGradient>";
    let drop = |w: &mut Workspace, name: &str, inside: &str| {
        let path = dir.path().join(name);
        std::fs::write(
            &path,
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{inside}</svg>"),
        )
        .unwrap();
        w.app.status.clear();
        let input = egui::RawInput {
            dropped_files: vec![egui::DroppedFile {
                path: Some(path),
                ..Default::default()
            }],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(input, |ctx| w.app.handle_dropped_files(ctx));
        w.app.status.clone()
    };
    assert_eq!(drop(&mut w, "Night.svg", gradient), "Imported 1 gradient");
    assert_eq!(w.app.presets.gradients[0].name, "Night sky");
    assert_eq!(w.app.gradient.colors, crate::gradient_tool::Colors::Custom);
    assert_eq!(w.app.gradient.custom.sample(0.0), [16, 32, 64, 255]);
    assert_eq!(w.app.gradient.custom.sample(1.0), [128, 192, 255, 128]);
    w.settle();
    // A drawing is refused as before, with or without gradients in it.
    for inside in [
        "<rect width=\"4\" height=\"4\"/>".to_string(),
        format!("<defs>{gradient}</defs><rect width=\"4\" height=\"4\"/>"),
    ] {
        let status = drop(&mut w, "Drawing.svg", &inside);
        assert!(status.starts_with("Cannot open Drawing.svg"), "{status}");
    }
    assert_eq!(w.app.presets.gradients.len(), 1);
    // Chosen with Import gradients…, one without gradients says so.
    let empty = dir.path().join("Empty.svg");
    std::fs::write(&empty, "<svg><rect/></svg>").unwrap();
    w.app.import_gradients(empty);
    assert_eq!(
        w.app.status,
        "Gradient file: This SVG file holds no gradients"
    );
    assert_eq!(w.app.presets.gradients.len(), 1);
}

#[test]
fn clone_and_heal_sampling_all_layers_paint_onto_an_empty_layer() {
    let mut w = shape_workspace();
    w.app.brush.blend = crate::brush::Blend::Clone;
    w.app.brush.size = 30.0;
    w.app.brush.opacity = 1.0;
    w.app.brush.hardness = 1.0;
    w.app.brush.pressure_size = false;
    w.app.brush.pressure_opacity = false;
    w.app.select_tool(crate::tools::Tool::Brush);
    let width = w.app.doc.width;
    let below = w.app.doc.active;
    let green = [30, 160, 60, 255];
    {
        let mut writer = w.app.doc.layers[below].pixels.writer();
        for y in 180..240 {
            for x in 180..240 {
                writer.rgba_mut(y * width + x).copy_from_slice(&green);
            }
        }
    }
    w.app.changed();
    w.app.new_layer();
    w.settle();
    let above = w.app.doc.active;
    assert_ne!(above, below);
    let at = |w: &Workspace, layer: usize, x: usize, y: usize| {
        w.app.doc.layers[layer].pixels.rgba(y * width + x)
    };
    w.modifiers = egui::Modifiers::ALT;
    w.pen_path(&[[210.0, 210.0]], true);
    w.pen_lift([210.0, 210.0]);
    w.modifiers = egui::Modifiers::NONE;
    // Copying from the empty layer itself copies nothing.
    w.pen_path(&[[510.0, 210.0], [515.0, 210.0]], true);
    w.pen_lift([515.0, 210.0]);
    assert_eq!(at(&w, above, 510, 210)[3], 0);
    // With All layers on, the square below lands on the empty layer and
    // the layer below is left alone.
    w.app.clone_source.all_layers = true;
    w.app.clone_source.aligned = false;
    let below_before = w.app.doc.layers[below].pixels.clone();
    w.pen_path(&[[510.0, 210.0], [515.0, 210.0]], true);
    w.pen_lift([515.0, 210.0]);
    assert_eq!(at(&w, above, 510, 210), green);
    assert!(w.app.doc.layers[below].pixels == below_before);
    // Heal brings the same texture, measured against what shows below the
    // dab: over the square itself it repaints the square's own color.
    w.app.brush.blend = crate::brush::Blend::Heal;
    w.pen_path(&[[220.0, 220.0], [222.0, 220.0]], true);
    w.pen_lift([222.0, 220.0]);
    let healed = at(&w, above, 221, 220);
    for c in 0..3 {
        assert!(
            (i32::from(healed[c]) - i32::from(green[c])).abs() <= 2,
            "{healed:?}"
        );
    }
    w.app.undo();
    w.finish_geometry();
    assert_eq!(at(&w, above, 221, 220)[3], 0);
}

#[test]
fn the_clone_brush_copies_from_an_alt_clicked_source_and_stays_aligned() {
    let mut w = shape_workspace();
    w.app.brush.blend = crate::brush::Blend::Clone;
    w.app.brush.size = 30.0;
    w.app.brush.opacity = 1.0;
    w.app.brush.hardness = 1.0;
    w.app.brush.pressure_size = false;
    w.app.brush.pressure_opacity = false;
    w.app.select_tool(crate::tools::Tool::Brush);
    let width = w.app.doc.width;
    let active = w.app.doc.active;
    {
        let mut writer = w.app.doc.layers[active].pixels.writer();
        for y in 180..240 {
            for x in 180..240 {
                writer
                    .rgba_mut(y * width + x)
                    .copy_from_slice(&[30, 160, 60, 255]);
            }
        }
    }
    w.app.changed();
    w.settle();
    // Without a source the brush says what to do and paints nothing.
    let before = w.app.doc.layers[active].pixels.clone();
    w.pen_path(&[[500.0, 400.0], [520.0, 400.0]], true);
    w.pen_lift([520.0, 400.0]);
    assert_eq!(w.app.status, crate::clone_source::NO_SOURCE);
    assert!(w.app.doc.layers[active].pixels == before);
    // Alt+click the green square's middle, then paint 300 px to its right.
    w.modifiers = egui::Modifiers::ALT;
    w.pen_path(&[[210.0, 210.0]], true);
    w.pen_lift([210.0, 210.0]);
    w.modifiers = egui::Modifiers::NONE;
    let green = [30, 160, 60, 255];
    let at =
        |w: &Workspace, x: usize, y: usize| w.app.doc.layers[active].pixels.rgba(y * width + x);
    assert_ne!(at(&w, 510, 210), green, "Alt+click does not paint");
    w.pen_path(&[[510.0, 210.0], [515.0, 210.0]], true);
    w.pen_lift([515.0, 210.0]);
    assert_eq!(at(&w, 510, 210), green);
    assert_eq!(at(&w, 515, 212), green);
    // Aligned: a second stroke lower down copies the square's lower part
    // from the same distance, not from the source point again.
    w.pen_path(&[[505.0, 232.0], [512.0, 232.0]], true);
    w.pen_lift([512.0, 232.0]);
    assert_eq!(at(&w, 508, 232), green);
    // Each stroke is one undo step and copied nothing outside its reach.
    assert_ne!(at(&w, 520, 300), green);
    w.app.undo();
    w.finish_geometry();
    assert_ne!(at(&w, 508, 232), green);
    assert_eq!(at(&w, 510, 210), green);
}

#[test]
fn recent_colors_show_under_the_current_color_and_the_picker_can_read_one_layer() {
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.app.recent_colors = vec![[200, 30, 30], [30, 200, 30], [30, 30, 200]];
    w.settle();
    let second: egui::Rect = w
        .ctx
        .data(|d| d.get_temp(egui::Id::new(("recent color", 1))))
        .expect("the Color palette shows recent colors");
    w.click(second.center());
    assert_eq!(w.app.color, [30, 200, 30]);
    w.side_button(second.center());
    w.click(w.text("Clear recent colors"));
    assert!(w.app.recent_colors.is_empty());

    w.app.select_tool(crate::tools::Tool::Picker);
    w.settle();
    w.click(w.text("Current layer"));
    assert!(w.app.picker_current_layer);
    w.click(w.text("All layers"));
    assert!(!w.app.picker_current_layer);
}

#[test]
fn the_timeline_draws_frames_at_the_chosen_size_and_the_canvas_shape() {
    let mut w = Workspace::sized([1600.0, 1000.0]);
    w.settle();
    w.app
        .execute_command(crate::commands::Action::AnimationTimeline);
    finish_jobs(&mut w.app);
    w.app.new_frame();
    finish_jobs(&mut w.app);
    w.settle();
    let cells = |w: &Workspace| -> Vec<egui::Rect> {
        w.ctx
            .data(|d| d.get_temp(egui::Id::new("timeline cells")))
            .expect("the timeline drew its cells")
    };
    let aspect = w.app.doc.width as f32 / w.app.doc.height as f32;
    for size in crate::animation_ui::ThumbSize::ALL {
        w.app.timeline_thumbs = size;
        w.settle();
        let cell = cells(&w)[0];
        let thumb = size.height();
        assert!(
            (cell.height() - thumb - 16.0).abs() < 0.5,
            "{size:?}: {cell:?}"
        );
        assert!(
            (cell.width() - (thumb * aspect + 6.0)).abs() < 0.5,
            "{size:?}: {cell:?}"
        );
    }
    // Frames get previews sharp enough for the largest size.
    let (_, frames) = w.app.animation_frames().unwrap();
    let id = w.app.doc.layers[frames[0].entry].id;
    assert_eq!(w.app.layer_thumbnails[&id].size(), [96, 96]);
    // The size is a preference.
    w.click(w.text("Thumbnails: Large"));
    w.click(w.text("Small"));
    assert_eq!(w.app.timeline_thumbs, crate::animation_ui::ThumbSize::Small);
}

#[test]
fn polylines_are_tapped_point_by_point_then_finished_closed_or_canceled() {
    let mut w = shape_workspace();
    w.app.shapes.kind = dudel_core::shapes::StrokeShape::Polyline;
    let tap = |w: &mut Workspace, p: [f32; 2]| {
        w.pen_path(&[p], true);
        w.pen_lift(p);
        w.app.flush_render_queue();
    };
    let (a, b, c) = ([300.0f32, 250.0], [600.0, 250.0], [600.0, 450.0]);
    for p in [a, b, c] {
        tap(&mut w, p);
    }
    let near = |w: &Workspace, want: &[[f32; 2]]| {
        let got = w.app.polyline.as_ref().unwrap().points();
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(g, p)| (g[0] - p[0]).abs() < 0.01 && (g[1] - p[1]).abs() < 0.01)
    };
    assert!(near(&w, &[a, b, c]));
    assert_eq!(w.painted_pixels(), 0, "nothing is painted while tapping");
    // Tapping the last point again finishes it open.
    tap(&mut w, c);
    assert!(w.app.polyline.is_none());
    assert!(w.paint_near([450.0, 250.0], 2) > 0, "a to b");
    assert!(w.paint_near([600.0, 350.0], 2) > 0, "b to c");
    assert_eq!(w.paint_near([450.0, 350.0], 3), 0, "open: no c to a");
    w.app.undo();
    w.app.flush_render_queue();
    assert_eq!(w.painted_pixels(), 0, "one undo takes it all");

    // Tapping the first point closes it.
    for p in [a, b, c, [a[0] + 3.0, a[1] + 2.0]] {
        tap(&mut w, p);
    }
    assert!(w.app.polyline.is_none());
    assert!(w.paint_near([450.0, 350.0], 2) > 0, "closed: c back to a");
    w.app.undo();
    w.app.flush_render_queue();

    // Backspace takes a point back, Enter finishes, Esc cancels.
    for p in [a, b, c] {
        tap(&mut w, p);
    }
    w.key(egui::Key::Backspace, egui::Modifiers::NONE);
    assert!(near(&w, &[a, b]));
    w.key(egui::Key::Enter, egui::Modifiers::NONE);
    w.app.flush_render_queue();
    assert!(w.app.polyline.is_none());
    assert!(w.paint_near([450.0, 250.0], 2) > 0);
    assert_eq!(w.paint_near([600.0, 350.0], 3), 0, "the taken-back point");
    w.app.undo();
    w.app.flush_render_queue();
    for p in [a, b] {
        tap(&mut w, p);
    }
    w.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(w.app.polyline.is_none());
    w.app.flush_render_queue();
    assert_eq!(w.painted_pixels(), 0);
    // Changing tools drops an unfinished polyline.
    tap(&mut w, a);
    w.app.select_tool(crate::tools::Tool::Fill);
    w.settle();
    assert!(w.app.polyline.is_none());
}
