//! Resume projects where they were left: the zoom, position, rotation,
//! mirroring, tool and active layer a saved project had when it was last
//! shown, kept in the preferences by path, so the project file is
//! unchanged. Only the most recent projects are kept.
use crate::{Dudel, egui, tools::Tool};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Projects remembered at most.
const KEPT: usize = 20;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Place {
    pub path: PathBuf,
    /// The canvas size it was left at; a resized project opens fitted.
    pub size: [usize; 2],
    pub zoom: f32,
    pub pan: [f32; 2],
    pub rotation: f32,
    pub mirror: bool,
    /// `Tool::name` of the tool in hand.
    pub tool: String,
    pub active: usize,
}

/// Keeps `place` as the newest, replacing an older one for the same path.
fn remember(places: &mut Vec<Place>, place: Place) {
    places.retain(|p| p.path != place.path);
    places.insert(0, place);
    places.truncate(KEPT);
}

fn find<'a>(places: &'a [Place], path: &Path) -> Option<&'a Place> {
    places.iter().find(|p| p.path == path)
}

impl Dudel {
    /// Remembers where the current project is, when it is a saved project
    /// and the feature is on. Before leaving it: switching tabs, closing it,
    /// and with the preferences.
    pub(crate) fn remember_place(&mut self) {
        if !self.extras.resume_projects {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        // An automatic fit is not a place; reopening fits again.
        if self.auto_fit || self.zoom <= 0.0 {
            self.places.retain(|p| p.path != path);
            return;
        }
        let place = Place {
            path,
            size: [self.doc.width, self.doc.height],
            zoom: self.zoom,
            pan: [self.pan.x, self.pan.y],
            rotation: self.rotation,
            mirror: self.mirror,
            tool: self.tool.name().to_owned(),
            active: self.doc.active,
        };
        remember(&mut self.places, place);
    }

    /// Puts a just opened project back where it was left, if it was.
    pub(crate) fn resume_place(&mut self) {
        if !self.extras.resume_projects {
            return;
        }
        let Some(place) = self
            .path
            .as_deref()
            .and_then(|p| find(&self.places, p))
            .cloned()
        else {
            return;
        };
        let finite = place.zoom.is_finite()
            && place.pan.iter().all(|v| v.is_finite())
            && place.rotation.is_finite();
        if place.size != [self.doc.width, self.doc.height] || !finite {
            return;
        }
        self.auto_fit = false;
        self.zoom = place
            .zoom
            .clamp(crate::view::MIN_ZOOM, crate::view::MAX_ZOOM);
        self.pan = egui::vec2(place.pan[0], place.pan[1]);
        self.rotation = crate::view::normalize(place.rotation);
        self.mirror = place.mirror;
        if place.active < self.doc.layers.len() {
            self.doc.active = place.active;
        }
        if let Some(tool) = Tool::ALL.into_iter().find(|t| t.name() == place.tool) {
            self.select_tool(tool);
        }
        self.status = "Project opened where you left it".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(path: &str) -> Place {
        Place {
            path: path.into(),
            size: [100, 80],
            zoom: 2.0,
            pan: [10.0, -4.0],
            rotation: 0.5,
            mirror: true,
            tool: "Eraser".into(),
            active: 0,
        }
    }

    #[test]
    fn places_keep_the_newest_once_per_project_up_to_the_limit() {
        let mut places = Vec::new();
        for i in 0..KEPT + 5 {
            remember(&mut places, place(&format!("{i}.dudel")));
        }
        remember(&mut places, place("3.dudel"));
        assert_eq!(places.len(), KEPT);
        assert_eq!(places[0].path, PathBuf::from("3.dudel"));
        assert_eq!(
            places
                .iter()
                .filter(|p| p.path == Path::new("3.dudel"))
                .count(),
            1
        );
    }

    #[test]
    fn a_project_reopens_at_its_place_unless_resized_or_turned_off() {
        let mut app = Dudel::default();
        app.doc = crate::document::Document::new(100, 80);
        app.path = Some("study.dudel".into());
        app.places = vec![place("study.dudel")];
        app.resume_place();
        assert_eq!(app.zoom, 2.0);
        assert!(app.mirror && !app.auto_fit);
        assert!(app.tool == Tool::Eraser);
        // Resized since: it opens fitted.
        let mut app = Dudel::default();
        app.doc = crate::document::Document::new(200, 80);
        app.path = Some("study.dudel".into());
        app.places = vec![place("study.dudel")];
        app.resume_place();
        assert!(!app.mirror);
        // Turned off: nothing is remembered or restored.
        let mut app = Dudel::default();
        app.extras.resume_projects = false;
        app.doc = crate::document::Document::new(100, 80);
        app.path = Some("study.dudel".into());
        app.zoom = 3.0;
        app.auto_fit = false;
        app.remember_place();
        assert!(app.places.is_empty());
        app.places = vec![place("study.dudel")];
        app.resume_place();
        assert_eq!(app.zoom, 3.0);
    }
}
