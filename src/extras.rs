//! Optional features: helpers an artist can turn off in Settings ›
//! Optional features. Each stays out of the way until it is used, so they
//! start turned on; turning one off removes its menu entries and behavior.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Extras {
    /// A collapsed folder opens when a dragged layer rests on it.
    pub drag_opens_folders: bool,
    /// View › Value check and Squint: grayscale or blurred canvas display.
    pub value_views: bool,
    /// Edit › History scrubber: step back and forth through undo history.
    pub history_scrubber: bool,
    /// Window › Mixing palette: a pad where paint mixes like pigment.
    pub mixing_palette: bool,
    /// 3D model window: a shading guide layer from its light.
    pub shading_guide: bool,
    /// Pen test: fit a pressure curve to how the artist presses.
    pub pressure_fit: bool,
    /// A project opens with the view, tool and layer it was left with.
    pub resume_projects: bool,
    /// View › Focus mode: hide the interface, keep a small tool island.
    pub focus_mode: bool,
}

impl Default for Extras {
    fn default() -> Self {
        Self {
            drag_opens_folders: true,
            value_views: true,
            history_scrubber: true,
            mixing_palette: true,
            shading_guide: true,
            pressure_fit: true,
            resume_projects: true,
            focus_mode: true,
        }
    }
}

impl Extras {
    /// Each switch: its label, what it does, and the value it changes.
    pub fn switches(&mut self) -> [(&'static str, &'static str, &mut bool); 8] {
        [
            (
                "Open folders while dragging",
                "Hold a dragged layer over a closed folder to open it.",
                &mut self.drag_opens_folders,
            ),
            (
                "Value check and squint views",
                "View › Value check shows the canvas in grays to judge light and dark; \
                 Squint blurs it to judge the big shapes. Display only: the artwork is unchanged.",
                &mut self.value_views,
            ),
            (
                "History scrubber",
                "Edit › History scrubber: drag a slider back through your undo steps and \
                 forward again.",
                &mut self.history_scrubber,
            ),
            (
                "Mixing palette",
                "Window › Mixing palette: dab colors on a pad and smudge them together; \
                 they mix like paint, so blue and yellow make green. Pick from the pad.",
                &mut self.mixing_palette,
            ),
            (
                "Shading guide from 3D light",
                "In the 3D model window, Place shading guide adds a layer of light and shadow \
                 from the model's light, to paint over.",
                &mut self.shading_guide,
            ),
            (
                "Pressure curve from the pen test",
                "In the pen test, Fit curve to my strokes sets the pressure curve from how \
                 you press.",
                &mut self.pressure_fit,
            ),
            (
                "Resume projects where you left off",
                "A project opens at the zoom, position, tool and layer it had when you last \
                 closed it in Dudel.",
                &mut self.resume_projects,
            ),
            (
                "Focus mode",
                "View › Focus mode (Ctrl+Shift+F) hides every bar and panel and leaves a small \
                 island of drawing controls on the canvas. The same key or the island's Exit \
                 brings the interface back.",
                &mut self.focus_mode,
            ),
        ]
    }
}

/// How long a dragged layer rests on a closed folder before it opens.
pub const FOLDER_OPEN_DELAY: f64 = 0.6;
