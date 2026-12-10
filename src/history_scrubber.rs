//! Edit › History scrubber: one slider over every undo step of the project.
//! Dragging it back undoes, forward redoes, a few steps a frame, so the
//! artwork can be watched going back through its making. Painting after
//! going back starts a new branch, as undo always does.
use crate::{Dudel, egui};

/// Steps taken in one frame while catching up with the slider.
const STEPS_PER_FRAME: usize = 6;

impl Dudel {
    /// Where the project is in its history: steps behind it, steps ahead.
    pub(crate) fn history_position(&self) -> (usize, usize) {
        self.history.steps()
    }

    /// Moves toward the step the slider asks for.
    pub(crate) fn follow_history_scrub(&mut self, ctx: &egui::Context) {
        let Some(target) = self.history_scrub else {
            return;
        };
        for _ in 0..STEPS_PER_FRAME {
            if self.render_queue.busy() || self.stroking {
                break;
            }
            let (done, _) = self.history_position();
            let before = self.history_position();
            if done > target {
                self.undo_artwork();
            } else if done < target {
                self.redo();
            } else {
                self.history_scrub = None;
                return;
            }
            if self.history_position() == before {
                // Nothing moved (an error, or history was trimmed): stop.
                self.history_scrub = None;
                return;
            }
        }
        ctx.request_repaint();
    }

    /// The History window.
    pub(crate) fn history_scrubber_ui(&mut self, ctx: &egui::Context) {
        if !self.extras.history_scrubber {
            self.history_scrubber_open = false;
            self.history_scrub = None;
        }
        // With palettes, History is one of them.
        if self.docked() {
            if std::mem::take(&mut self.history_scrubber_open) {
                self.show_palette(crate::dock::Palette::History);
            }
            return;
        }
        if !self.history_scrubber_open {
            return;
        }
        let mut open = true;
        crate::dialogs::centered(ctx, "History", egui::Window::new("History"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| self.history_scrubber_contents(ui));
        if !open {
            self.history_scrubber_open = false;
            self.history_scrub = None;
        }
    }

    /// The History window's or palette's contents.
    pub(crate) fn history_scrubber_contents(&mut self, ui: &mut egui::Ui) {
        let (done, ahead) = self.history_position();
        let total = done + ahead;
        {
            {
                if total == 0 {
                    ui.weak("Nothing to go back to yet. Every change you make adds a step.");
                    return;
                }
                let mut step = self.history_scrub.unwrap_or(done);
                ui.spacing_mut().slider_width = 300.0;
                let slider = ui.add(
                    egui::Slider::new(&mut step, 0..=total)
                        .show_value(false)
                        .step_by(1.0),
                );
                if slider.changed() {
                    self.history_scrub = Some(step);
                }
                ui.horizontal(|ui| {
                    ui.label(format!("Step {done} of {total}"));
                    if ahead > 0 {
                        ui.weak(format!("· {ahead} ahead; painting now replaces them"));
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(done > 0, egui::Button::new("Start"))
                        .clicked()
                    {
                        self.history_scrub = Some(0);
                    }
                    if ui
                        .add_enabled(ahead > 0, egui::Button::new("Latest"))
                        .clicked()
                    {
                        self.history_scrub = Some(total);
                    }
                });
                ui.weak(
                    "Only the steps undo keeps are here; older ones were let go to save memory.",
                );
            }
        }
    }
}
