//! The animation timeline: frames as cells along the bottom of the window,
//! playback, frame holds, onion skin and the frame commands. The model is in
//! `animation`.

use crate::animation::{self, Animation, Frame, Playback};
use crate::document::Document;
use crate::document_edits::{Edit, Property, Target};
use crate::{Dudel, egui};

/// Narrowest width of one more frame period in the strip.
const PERIOD_WIDTH: f32 = 22.0;
/// Room under a thumbnail for the frame number and hold.
const LABEL_HEIGHT: f32 = 16.0;

/// How large the timeline draws its frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ThumbSize {
    Small,
    #[default]
    Medium,
    Large,
}
impl ThumbSize {
    pub(crate) const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }
    /// Thumbnail height in points.
    pub(crate) fn height(self) -> f32 {
        match self {
            Self::Small => 30.0,
            Self::Medium => 60.0,
            Self::Large => 96.0,
        }
    }
}

/// The canvas's width over its height, kept within reason for a cell.
fn aspect(doc: &Document) -> f32 {
    (doc.width as f32 / doc.height.max(1) as f32).clamp(0.25, 4.0)
}

/// The part of a square, letterboxed thumbnail (`thumbnails::preview`) the
/// picture fills, as texture coordinates.
fn picture_uv(doc: &Document) -> egui::Rect {
    let (w, h) = (doc.width.max(1) as f32, doc.height.max(1) as f32);
    let (u, v) = if w >= h { (1.0, h / w) } else { (w / h, 1.0) };
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(u, v))
}

impl Dudel {
    /// The frames of the current project's animation, if it has one.
    pub(crate) fn animation_frames(&self) -> Option<(Animation, Vec<Frame>)> {
        let animation = self.doc.animation?;
        let frames = animation::frames(&self.doc, &animation);
        Some((animation, frames))
    }

    /// The frame on screen: the playing one, else the one holding the
    /// selected layer, else the first.
    pub(crate) fn current_frame(
        &self,
        doc: &Document,
        animation: &Animation,
        frames: &[Frame],
    ) -> Option<usize> {
        if frames.is_empty() {
            return None;
        }
        if let Some(play) = self.animation_play {
            return Some(animation::frame_at(
                frames,
                animation,
                play.start,
                play.played,
            ));
        }
        Some(animation::frame_of(frames, doc.active).unwrap_or(0))
    }

    /// `base` with only the frame on screen, if it is an animation, and
    /// without the onion skin.
    pub(crate) fn animation_frame_document(&self, base: &Document) -> Option<Document> {
        let animation = base.animation?;
        let frames = animation::frames(base, &animation);
        let frame = self.current_frame(base, &animation, &frames);
        Some(animation::frame_view(
            base, &animation, &frames, frame, false,
        ))
    }

    /// What the canvas shows of `base` when it is an animation: one frame,
    /// the background and foreground, and the onion skin while not playing.
    /// Also returns which frame and onion skin that is; when it differs from
    /// `animation_shown`, the whole canvas is redrawn.
    pub(crate) fn animation_display(
        &self,
        base: &Document,
    ) -> (Option<Document>, Option<(Option<usize>, bool)>) {
        let Some(animation) = base.animation else {
            return (None, None);
        };
        let frames = animation::frames(base, &animation);
        // While playing, the cached frames cover the canvas; the tiles keep
        // the frame playback started on instead of redrawing every frame.
        let frame = match self.animation_play {
            Some(play) => Some(play.start.min(frames.len().saturating_sub(1))),
            None => self.current_frame(base, &animation, &frames),
        };
        let onion = self.animation_play.is_none()
            && animation.onion_opacity > 0.0
            && (animation.onion_before > 0 || animation.onion_after > 0);
        (
            Some(animation::frame_view(
                base, &animation, &frames, frame, onion,
            )),
            Some((frame, onion)),
        )
    }

    /// Turn the timeline on (with default settings) or off. Layers stay as
    /// they are either way.
    pub(crate) fn toggle_animation(&mut self) {
        self.animation_play = None;
        self.animation_cache = None;
        let next = if self.doc.animation.is_some() {
            None
        } else {
            Some(Animation::default())
        };
        // Starting to animate shows the timeline; in the palette styles that
        // is the Timeline palette, which docks under the canvas.
        if next.is_some() && self.docked() {
            self.show_palette(crate::dock::Palette::Timeline);
        }
        self.dispatch_document_edit(
            Edit::Animation(next),
            if next.is_some() {
                "Animation on · each top-level layer or folder is a frame"
            } else {
                "Animation off · the layers stay as they are"
            },
            "Animation unchanged",
        );
    }

    fn set_animation(&mut self, animation: Animation) {
        if self.doc.animation != Some(animation) {
            self.dispatch_document_edit(
                Edit::Animation(Some(animation)),
                "Animation settings changed",
                "Animation unchanged",
            );
        }
    }

    pub(crate) fn toggle_playback(&mut self) {
        if let Some(stopped) = self.stop_playback() {
            self.status = format!("Stopped on frame {}", stopped + 1);
            return;
        }
        let Some((animation, frames)) = self.animation_frames() else {
            return;
        };
        if frames.len() < 2 {
            self.status = "Add a second frame to play the animation".into();
            return;
        }
        let start = animation::frame_of(&frames, self.doc.active).unwrap_or(0);
        // A finished Once animation plays again from the start.
        let start = if animation.playback == Playback::Once && start + 1 == frames.len() {
            0
        } else {
            start
        };
        self.close_input_gestures();
        self.animation_play = Some(crate::animation_cache::Play::new(start));
        let zoom = self.view(self.canvas_area).zoom;
        let key = crate::animation_cache::Key {
            revision: self.revision,
            step: crate::animation_cache::step(self.doc.width, self.doc.height, zoom, frames.len()),
            frames: frames.len(),
        };
        if self
            .animation_cache
            .as_ref()
            .is_none_or(|cache| cache.key != key)
        {
            self.animation_cache = Some(crate::animation_cache::Cache::start(
                self.doc.clone(),
                animation,
                frames,
                key,
                start,
            ));
        }
        self.status = format!("Playing at {} fps", animation.fps);
    }

    /// The cached picture of the frame playing now, while it is ready.
    pub(crate) fn playing_texture(&self) -> Option<&crate::egui::TextureHandle> {
        self.animation_play?;
        let cache = self.animation_cache.as_ref()?;
        if cache.key.revision != self.revision {
            return None;
        }
        let (animation, frames) = self.animation_frames()?;
        cache.frame(self.current_frame(&self.doc, &animation, &frames)?)
    }

    /// Stop playing and select the frame it stopped on.
    pub(crate) fn stop_playback(&mut self) -> Option<usize> {
        let (animation, frames) = self.animation_frames()?;
        let frame = self.current_frame(&self.doc, &animation, &frames)?;
        self.animation_play.take()?;
        self.select_frame(&frames, frame);
        Some(frame)
    }

    fn select_frame(&mut self, frames: &[Frame], frame: usize) {
        if let Some(frame) = frames.get(frame)
            && animation::frame_of(frames, self.doc.active)
                != Some(frames.iter().position(|f| f == frame).unwrap())
        {
            self.select_layer_target(frame.entry);
        }
    }

    /// Holding Space pans the canvas (with Ctrl it zooms, with Shift it
    /// rotates). A quick tap that did none of those plays or pauses an
    /// animation, as in most animation apps.
    pub(crate) fn space_tap(&mut self, ctx: &egui::Context, typing: bool) {
        /// Longest press that still counts as a tap. Tests run many
        /// windows at once and may take longer between two frames.
        #[cfg(not(test))]
        const TAP: std::time::Duration = std::time::Duration::from_millis(300);
        #[cfg(test)]
        const TAP: std::time::Duration = std::time::Duration::from_secs(10);
        let (pressed, released, used) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_released(egui::Key::Space),
                i.pointer.any_down() || i.modifiers.command || i.modifiers.shift || i.modifiers.alt,
            )
        });
        if typing {
            self.space_tap = None;
            return;
        }
        if pressed && self.space_tap.is_none() {
            self.space_tap = Some((std::time::Instant::now(), used));
        }
        if let Some((_, spent)) = &mut self.space_tap {
            *spent |= used;
        }
        if released
            && let Some((at, spent)) = self.space_tap.take()
            && !spent
            && at.elapsed() < TAP
            && self.doc.animation.is_some()
        {
            self.toggle_playback();
        }
    }

    /// Step to the previous or next frame, wrapping around.
    pub(crate) fn step_frame(&mut self, forward: bool) {
        self.animation_play = None;
        let Some((_, frames)) = self.animation_frames() else {
            return;
        };
        if frames.is_empty() {
            return;
        }
        let current = animation::frame_of(&frames, self.doc.active).unwrap_or(0);
        let next = if forward {
            (current + 1) % frames.len()
        } else {
            (current + frames.len() - 1) % frames.len()
        };
        self.select_frame(&frames, next);
    }

    pub(crate) fn new_frame(&mut self) {
        self.animation_play = None;
        self.finish_layer_rename(true);
        self.close_input_gestures();
        self.dispatch_document_edit(Edit::NewFrame, "New frame", "No frame added");
    }

    /// Copy the current frame (the whole folder for a folder frame) above it.
    fn duplicate_frame(&mut self) {
        self.animation_play = None;
        let Some((_, frames)) = self.animation_frames() else {
            return;
        };
        let Some(frame) = animation::frame_of(&frames, self.doc.active).and_then(|f| frames.get(f))
        else {
            self.status = "Select a frame to duplicate".into();
            return;
        };
        if self.doc.active != frame.entry && !self.select_layer_target(frame.entry) {
            return;
        }
        self.duplicate_layer();
    }

    /// Move frame `from` to play in `slot` (0 before the first frame,
    /// `frames.len()` after the last), keeping it selected.
    pub(crate) fn move_frame(&mut self, frames: &[Frame], from: usize, slot: usize) {
        let Some(gap) = animation::move_gap(frames, from, slot) else {
            return;
        };
        self.animation_play = None;
        self.finish_layer_rename(true);
        let id = self.doc.layers[frames[from].entry].id;
        let before = self.doc.layers.get(gap).map(|layer| layer.id);
        if self.dispatch_document_edit(
            Edit::ReorderTarget {
                from: id,
                before,
                depth: 0,
            },
            "Frame moved",
            "Frame not moved",
        ) {
            self.dispatch_document_edit(
                Edit::SelectTarget(Target::Identity(id)),
                "Frame moved",
                "Frame moved",
            );
        }
    }

    fn set_hold(&mut self, entry: usize, hold: u16) {
        let Some(id) = self.doc.layers.get(entry).map(|layer| layer.id) else {
            return;
        };
        self.dispatch_document_edit(
            Edit::Property {
                target: Target::Identity(id),
                property: Property::Hold(hold.clamp(1, animation::MAX_HOLD)),
            },
            "Frame hold changed",
            "Frame hold unchanged",
        );
    }

    /// Move playback on. The clock only advances to a frame whose picture
    /// is ready, so the first loop on a heavy canvas may hold a frame while
    /// the next renders; a Once animation stops at its end, and an edit
    /// stops playback.
    fn tick_playback(&mut self, ctx: &egui::Context) {
        let Some(mut play) = self.animation_play else {
            return;
        };
        let Some((animation, frames)) = self.animation_frames() else {
            self.animation_play = None;
            return;
        };
        let options = self.texture_options();
        let Some(cache) = self.animation_cache.as_mut() else {
            self.animation_play = None;
            return;
        };
        cache.poll(ctx, options);
        if let Some(error) = cache.take_error() {
            self.status = format!("Playback stopped: {error}");
            self.animation_play = None;
            return;
        }
        if frames.len() < 2 || cache.key.revision != self.revision || cache.len() != frames.len() {
            self.stop_playback();
            return;
        }
        let now = std::time::Instant::now();
        let elapsed = now.duration_since(play.last).as_secs_f64().min(0.25);
        play.last = now;
        let next = play.played + elapsed;
        let frame = animation::frame_at(&frames, &animation, play.start, next);
        let waiting = cache.frame(frame).is_none();
        if !waiting {
            play.played = next;
        }
        let ready = cache.ready();
        self.animation_play = Some(play);
        if animation.playback == Playback::Once {
            let offset: u32 = frames[..play.start.min(frames.len())]
                .iter()
                .map(|f| u32::from(f.hold))
                .sum();
            let periods = play.played * f64::from(animation.fps);
            if periods >= f64::from(animation::length(&frames).saturating_sub(offset)) {
                self.stop_playback();
                return;
            }
        }
        if waiting {
            self.status = format!(
                "Preparing frames for playback · {ready} of {}",
                frames.len()
            );
            ctx.request_repaint_after(std::time::Duration::from_millis(4));
        } else {
            if ready == frames.len() && self.status.starts_with("Preparing frames") {
                self.status = format!("Playing at {} fps", animation.fps);
            }
            let period = animation::period(&animation);
            let into = play.played % period;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                (period - into).max(0.001),
            ));
        }
    }

    /// The timeline panel, while the project is an animation.
    pub(crate) fn timeline_ui(&mut self, ui: &mut egui::Ui) {
        self.tick_playback(ui.ctx());
        let Some((mut animation, frames)) = self.animation_frames() else {
            return;
        };
        let current = self.current_frame(&self.doc, &animation, &frames);
        let playing = self.animation_play.is_some();
        let mut close = false;
        ui.add_space(2.0);
        // Wrapped, so every control stays in reach in a narrow palette.
        ui.horizontal_wrapped(|ui| {
            let play = if playing { "Pause" } else { "\u{25b6} Play" };
            if ui
                .button(play)
                .on_hover_text(
                    "Play or pause the animation · tap Space (hold Space to pan as usual)",
                )
                .clicked()
            {
                self.toggle_playback();
            }
            if ui
                .button("\u{25c0}")
                .on_hover_text("Previous frame · , (comma)")
                .clicked()
            {
                self.step_frame(false);
            }
            if ui
                .button("\u{25b6}")
                .on_hover_text("Next frame · . (period)")
                .clicked()
            {
                self.step_frame(true);
            }
            ui.label(match current {
                Some(frame) => format!("Frame {} of {}", frame + 1, frames.len()),
                None => "No frames".into(),
            });
            ui.separator();
            let mut fps = animation.fps;
            ui.add(
                egui::DragValue::new(&mut fps)
                    .range(animation::FPS)
                    .suffix(" fps"),
            )
            .on_hover_text("Frames per second");
            animation.fps = fps;
            egui::ComboBox::from_id_salt("animation playback")
                .selected_text(animation.playback.name())
                .show_ui(ui, |ui| {
                    for mode in Playback::ALL {
                        ui.selectable_value(&mut animation.playback, mode, mode.name());
                    }
                });
            ui.menu_button("Onion skin", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Before");
                    ui.add(
                        egui::DragValue::new(&mut animation.onion_before)
                            .range(0..=animation::MAX_ONION),
                    );
                    ui.label("After");
                    ui.add(
                        egui::DragValue::new(&mut animation.onion_after)
                            .range(0..=animation::MAX_ONION),
                    );
                });
                ui.add(egui::Slider::new(&mut animation.onion_opacity, 0.0..=1.0).text("Opacity"));
                ui.checkbox(&mut animation.onion_tint, "Tint (earlier red, later green)");
            })
            .response
            .on_hover_text("Faint copies of the frames before and after, while drawing");
            egui::ComboBox::from_id_salt("timeline thumbnails")
                .selected_text(format!("Thumbnails: {}", self.timeline_thumbs.name()))
                .show_ui(ui, |ui| {
                    for size in ThumbSize::ALL {
                        ui.selectable_value(&mut self.timeline_thumbs, size, size.name());
                    }
                })
                .response
                .on_hover_text("How large the frames show in this strip");
            ui.checkbox(&mut animation.background, "Background")
                .on_hover_text("The bottom layer or folder stays under every frame");
            ui.checkbox(&mut animation.foreground, "Foreground")
                .on_hover_text("The top layer or folder stays over every frame");
            ui.separator();
            if ui
                .button("+ Frame")
                .on_hover_text("A new empty frame after this one")
                .clicked()
            {
                self.new_frame();
            }
            if ui
                .button("Duplicate")
                .on_hover_text("Copy this frame after itself")
                .clicked()
            {
                self.duplicate_frame();
            }
            if ui
                .button("Export…")
                .on_hover_text("Animated GIF, PNG frames, a sprite sheet or an MP4 video")
                .clicked()
            {
                self.animation_play = None;
                self.animation_export.open = true;
            }
            if let Some(frame) = current.and_then(|f| frames.get(f)) {
                let mut hold = frame.hold;
                let response = ui
                    .add(
                        egui::DragValue::new(&mut hold)
                            .range(1..=animation::MAX_HOLD)
                            .prefix("Hold "),
                    )
                    .on_hover_text("How many frame periods this frame shows for");
                if response.changed() && hold != frame.hold {
                    self.set_hold(frame.entry, hold);
                }
            }
            // Leaving animation: the strip goes, every layer stays.
            ui.separator();
            close = ui
                .button("Close timeline")
                .on_hover_text(
                    "Turn animation off for this canvas. Every layer stays as it is; \
                     Undo or Canvas › Animation timeline brings the timeline back.",
                )
                .clicked();
        });
        if close {
            self.stop_playback();
            self.toggle_animation();
            return;
        }
        self.set_animation(animation);
        let (background, foreground) = animation::fixed(&self.doc, &animation);
        egui::ScrollArea::horizontal()
            .id_salt("timeline frames")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    if let Some(entry) = background {
                        self.fixed_cell(ui, entry, "BG");
                    }
                    let mut chosen = None;
                    let mut moved = None;
                    let mut dragging = None;
                    let mut cells = Vec::with_capacity(frames.len());
                    for (index, frame) in frames.iter().enumerate() {
                        let response = self.frame_cell(ui, index, frame, current == Some(index));
                        if response.clicked() {
                            chosen = Some(index);
                        }
                        if response.dragged() || response.drag_stopped() {
                            dragging = Some((index, response.drag_stopped()));
                        }
                        response.context_menu(|ui| {
                            if ui
                                .add_enabled(index > 0, egui::Button::new("Move earlier"))
                                .clicked()
                            {
                                moved = Some((index, index - 1));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    index + 1 < frames.len(),
                                    egui::Button::new("Move later"),
                                )
                                .clicked()
                            {
                                moved = Some((index, index + 2));
                                ui.close();
                            }
                        });
                        cells.push(response.rect);
                    }
                    if let Some(entry) = foreground {
                        self.fixed_cell(ui, entry, "FG");
                    }
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("timeline cells"), cells.clone())
                    });
                    // Dragging a cell shows where it would go; letting go
                    // moves it there.
                    if let Some((from, dropped)) = dragging {
                        let pointer = ui.ctx().pointer_interact_pos();
                        let slot = pointer
                            .map(|p| cells.iter().filter(|rect| rect.center().x < p.x).count());
                        if let Some(slot) = slot
                            && animation::move_gap(&frames, from, slot).is_some()
                        {
                            let x = match cells.get(slot) {
                                Some(rect) => rect.left() - 1.5,
                                None => cells[slot - 1].right() + 1.5,
                            };
                            let top = cells[0].top();
                            let bottom = cells[0].bottom();
                            ui.painter().line_segment(
                                [egui::pos2(x, top), egui::pos2(x, bottom)],
                                egui::Stroke::new(3.0_f32, ui.visuals().selection.stroke.color),
                            );
                        }
                        if dropped && let Some(slot) = slot {
                            moved = Some((from, slot));
                        }
                    }
                    if let Some((from, slot)) = moved {
                        self.move_frame(&frames, from, slot);
                    } else if let Some(index) = chosen {
                        self.animation_play = None;
                        self.select_frame(&frames, index);
                    }
                });
            });
        ui.add_space(2.0);
    }

    /// A frame's cell: its thumbnail, number and hold. Click to select,
    /// drag to move, right-click for Move earlier and later.
    fn frame_cell(
        &self,
        ui: &mut egui::Ui,
        index: usize,
        frame: &Frame,
        current: bool,
    ) -> egui::Response {
        let height = self.timeline_thumbs.height();
        let thumb = egui::vec2(height * aspect(&self.doc), height);
        // Wide enough for the thumbnail, and wider for each extra period it
        // holds, so the strip still reads as time.
        let period = ((thumb.x + 6.0) / 2.0).max(PERIOD_WIDTH);
        let width = thumb.x + 6.0 + period * f32::from(frame.hold.saturating_sub(1)).min(11.0);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, height + LABEL_HEIGHT),
            egui::Sense::click_and_drag(),
        );
        let visuals = ui.visuals();
        let painter = ui.painter_at(rect);
        let fill = if current {
            visuals.selection.bg_fill
        } else {
            visuals.faint_bg_color
        };
        painter.rect_filled(rect, 4.0, fill);
        if let Some(texture) = self.layer_thumbnails.get(&self.doc.layers[frame.entry].id) {
            let thumb = egui::Rect::from_min_size(rect.min + egui::vec2(3.0, 3.0), thumb);
            painter.image(
                texture.id(),
                thumb,
                picture_uv(&self.doc),
                egui::Color32::WHITE,
            );
        }
        painter.text(
            egui::pos2(rect.left() + 4.0, rect.bottom() - 2.0),
            egui::Align2::LEFT_BOTTOM,
            if frame.hold > 1 {
                format!("{} ×{}", index + 1, frame.hold)
            } else {
                format!("{}", index + 1)
            },
            egui::FontId::proportional(11.0),
            visuals.text_color(),
        );
        response.on_hover_text(format!(
            "{} · frame {}, shows for {} frame period{}\nDrag to move it; right-click to move it one step",
            self.doc.layers[frame.entry].name,
            index + 1,
            frame.hold,
            if frame.hold == 1 { "" } else { "s" }
        ))
    }

    /// The background or foreground's cell.
    fn fixed_cell(&self, ui: &mut egui::Ui, entry: usize, label: &str) {
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(34.0, self.timeline_thumbs.height() + LABEL_HEIGHT),
            egui::Sense::hover(),
        );
        let visuals = ui.visuals();
        ui.painter().rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.0_f32, visuals.weak_text_color()),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(12.0),
            visuals.weak_text_color(),
        );
        response.on_hover_text(format!(
            "{} · shows with every frame",
            self.doc.layers[entry].name
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_added_on_top_level_and_play_and_stop_on_a_frame() {
        let mut app = Dudel::default();
        app.toggle_animation();
        app.flush_render_queue();
        assert!(app.doc.animation.is_some());
        // Group the first layer into a folder, so the frame is a folder.
        app.group_into_folder();
        app.flush_render_queue();
        assert!(app.doc.layers[app.doc.active].folder);
        app.new_frame();
        app.flush_render_queue();
        app.new_frame();
        app.flush_render_queue();
        let (_, frames) = app.animation_frames().unwrap();
        assert_eq!(frames.len(), 3, "the new layers are top-level frames");
        assert!(app.doc.layers.iter().filter(|l| l.depth == 0).count() == 3);
        assert_eq!(animation::frame_of(&frames, app.doc.active), Some(2));
        app.step_frame(true);
        app.flush_render_queue();
        let (_, frames) = app.animation_frames().unwrap();
        assert_eq!(
            animation::frame_of(&frames, app.doc.active),
            Some(0),
            "wraps"
        );
        app.set_hold(frames[0].entry, 4);
        app.flush_render_queue();
        assert_eq!(app.doc.layers[frames[0].entry].hold, 4);
        assert!(app.history.undo(&mut app.doc));
        assert_eq!(app.doc.layers[frames[0].entry].hold, 1);
        // Playing starts on the selected frame and stops on a frame.
        app.toggle_playback();
        assert!(app.animation_play.is_some());
        let stopped = app.stop_playback();
        assert_eq!(stopped, Some(0));
        assert!(app.animation_play.is_none());
        // The canvas shows one frame; the layers themselves stay visible.
        let shown = app.animation_display(&app.doc.clone()).0.unwrap();
        assert_eq!(
            shown
                .layers
                .iter()
                .filter(|l| l.depth == 0 && l.visible && l.opacity == 1.0)
                .count(),
            1
        );
        assert!(app.doc.layers.iter().all(|l| l.visible));
        app.toggle_animation();
        app.flush_render_queue();
        assert!(app.doc.animation.is_none());
    }

    #[test]
    fn a_frame_moves_whole_with_its_folder_and_undo_puts_it_back() {
        let mut app = Dudel::default();
        app.toggle_animation();
        app.flush_render_queue();
        app.group_into_folder();
        app.flush_render_queue();
        app.new_frame();
        app.flush_render_queue();
        app.new_frame();
        app.flush_render_queue();
        let names = |app: &Dudel| -> Vec<String> {
            let (_, frames) = app.animation_frames().unwrap();
            frames
                .iter()
                .map(|f| app.doc.layers[f.entry].name.clone())
                .collect()
        };
        let before = names(&app);
        let layers = app.doc.layers.len();
        // The folder frame (first) goes last, with what is inside it.
        let (_, frames) = app.animation_frames().unwrap();
        app.move_frame(&frames, 0, 3);
        app.flush_render_queue();
        assert_eq!(
            names(&app),
            [before[1].clone(), before[2].clone(), before[0].clone()]
        );
        assert_eq!(app.doc.layers.len(), layers);
        let (_, frames) = app.animation_frames().unwrap();
        assert_eq!(frames[2].block.len(), 2, "the folder kept its layer");
        assert_eq!(animation::frame_of(&frames, app.doc.active), Some(2));
        // Next to itself is no move and no history.
        let steps = app.history.steps();
        app.move_frame(&frames, 1, 2);
        app.flush_render_queue();
        assert_eq!(app.history.steps(), steps);
        assert!(app.history.undo(&mut app.doc));
        assert_eq!(names(&app), before);
    }
}
