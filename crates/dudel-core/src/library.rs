//! Presets and templates: named papers, layer materials and canvas setups.
//!
//! Dudel's own and the artist's go through the same types, so anything
//! built in can be copied, changed and shared. Everything here is data: a
//! preset file holds no code and cannot slow painting. Files are checked as
//! a whole on reading; one bad entry refuses the file, with the reason.
use crate::{
    document::{Document, Layer, MAX_PIXELS, MAX_SIDE},
    material::{Kind, Material, Settings},
    paper::Paper,
    texture_graph::TextureGraph,
    wet::Drying,
};
use serde::{Deserialize, Serialize};

/// Longest preset or layer name, in characters.
pub const MAX_NAME: usize = 40;
/// Most presets of each kind the artist keeps.
pub const MAX_EACH: usize = 64;
/// Most starting layers in a template.
pub const MAX_LAYERS: usize = 16;
/// Largest preset file read (image papers hold their pictures).
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
/// What a preset file says it is.
const FORMAT: &str = "dudel-presets";
/// Version 2 added texture graphs and gradients; a file without either is
/// still written as version 1, so earlier versions read it.
const VERSION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaperPreset {
    pub name: String,
    pub paper: Paper,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialPreset {
    pub name: String,
    pub settings: Settings,
}

/// A texture graph kept to start tips, grains and papers from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TexturePreset {
    pub name: String,
    pub graph: TextureGraph,
}

/// A named gradient for the Fill tool's Gradient mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradientPreset {
    pub name: String,
    pub ramp: crate::psd_vector::Gradient,
}

/// A layer a template starts with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateLayer {
    pub name: String,
    /// None is a plain layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Settings>,
    /// A solid color the layer starts filled with (a toned ground).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<[u8; 3]>,
}

/// What a new canvas starts with besides its size: paper, how paint dries
/// and its layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<Paper>,
    #[serde(default, skip_serializing_if = "Drying::is_time")]
    pub drying: Drying,
    /// Bottom first. Empty: one plain layer, as any new canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<TemplateLayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasTemplate {
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub dpi: f64,
    #[serde(default)]
    pub setup: Setup,
}

/// The artist's presets and templates (Dudel's own are `built_in_*`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub papers: Vec<PaperPreset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<MaterialPreset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<CanvasTemplate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<TexturePreset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gradients: Vec<GradientPreset>,
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Give it a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("Use a name of at most {MAX_NAME} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("Names cannot hold control characters".into());
    }
    Ok(())
}

impl Setup {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(paper) = &self.paper {
            paper.validate()?;
        }
        self.drying.validate()?;
        if self.layers.len() > MAX_LAYERS {
            return Err(format!(
                "A template starts with at most {MAX_LAYERS} layers"
            ));
        }
        for layer in &self.layers {
            check_name(&layer.name)?;
            if let Some(material) = &layer.material {
                material.validate()?;
            }
        }
        Ok(())
    }

    /// Give a new canvas this setup: its paper, drying and layers. The top
    /// layer is selected.
    pub fn furnish(&self, doc: &mut Document) {
        doc.paper = self.paper;
        doc.drying = self.drying;
        if self.layers.is_empty() {
            return;
        }
        let (width, height) = (doc.width, doc.height);
        doc.layers = self
            .layers
            .iter()
            .map(|template| {
                let mut layer = Layer::raster(template.name.clone(), width, height);
                if let Some([r, g, b]) = template.fill {
                    layer.pixels = crate::pixels::Pixels::solid(width, height, [r, g, b, 255]);
                }
                layer.material = template.material.map(Material::new);
                layer
            })
            .collect();
        doc.active = doc.layers.len() - 1;
    }

    /// The setup of a canvas as it is: its paper, drying and raster layers
    /// with their names and materials (not their paint).
    pub fn of(doc: &Document) -> Self {
        let layers = doc
            .layers
            .iter()
            .filter(|layer| layer.takes_material())
            .take(MAX_LAYERS)
            .map(|layer| TemplateLayer {
                name: layer.name.chars().take(MAX_NAME).collect(),
                material: layer.material.as_ref().map(|m| m.settings),
                fill: None,
            })
            .collect();
        Self {
            paper: doc.paper,
            drying: doc.drying,
            layers,
        }
    }

    /// In a few words, for a template's tooltip.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(paper) = &self.paper {
            parts.push(format!("{} paper", paper.preset_name().unwrap_or("Custom")));
        }
        match self.drying {
            Drying::Time => {}
            Drying::Strokes(n) => parts.push(format!("paint wet for {n} strokes")),
            Drying::Hold => parts.push("paint kept wet".into()),
        }
        if !self.layers.is_empty() {
            let names: Vec<String> = self
                .layers
                .iter()
                .rev()
                .map(|layer| match &layer.material {
                    Some(settings) => format!("{} ({})", layer.name, settings.kind.name()),
                    None => layer.name.clone(),
                })
                .collect();
            parts.push(format!("layers: {}", names.join(", ")));
        }
        parts.join(" · ")
    }
}

impl CanvasTemplate {
    pub fn validate(&self) -> Result<(), String> {
        check_name(&self.name)?;
        if !(1..=MAX_SIDE).contains(&self.width)
            || !(1..=MAX_SIDE).contains(&self.height)
            || self.width * self.height > MAX_PIXELS
        {
            return Err(format!("“{}” has an unsupported canvas size", self.name));
        }
        crate::document::validate_dpi(self.dpi)?;
        self.setup
            .validate()
            .map_err(|error| format!("“{}”: {error}", self.name))
    }

    /// A new canvas made from this template.
    pub fn document(&self) -> Document {
        let mut doc = Document::new(self.width, self.height);
        doc.dpi = self.dpi;
        self.setup.furnish(&mut doc);
        doc
    }
}

/// Put `item` in `list` under its name: replacing one of the same name, or
/// added at the end if there is room.
fn keep<T>(list: &mut Vec<T>, item: T, name: impl Fn(&T) -> &str) -> Result<(), String> {
    if let Some(existing) = list.iter_mut().find(|old| name(old) == name(&item)) {
        *existing = item;
        return Ok(());
    }
    if list.len() >= MAX_EACH {
        return Err(format!("At most {MAX_EACH} of each; remove one first"));
    }
    list.push(item);
    Ok(())
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.papers.is_empty()
            && self.materials.is_empty()
            && self.templates.is_empty()
            && self.textures.is_empty()
            && self.gradients.is_empty()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.papers.len() > MAX_EACH
            || self.materials.len() > MAX_EACH
            || self.templates.len() > MAX_EACH
            || self.textures.len() > MAX_EACH
            || self.gradients.len() > MAX_EACH
        {
            return Err(format!("At most {MAX_EACH} presets of each kind"));
        }
        for preset in &self.gradients {
            check_name(&preset.name)?;
            preset
                .ramp
                .validate()
                .map_err(|e| format!("“{}”: {e}", preset.name))?;
        }
        for preset in &self.textures {
            check_name(&preset.name)?;
            preset
                .graph
                .validate()
                .map_err(|e| format!("“{}”: {e}", preset.name))?;
        }
        for preset in &self.papers {
            check_name(&preset.name)?;
            preset
                .paper
                .validate()
                .map_err(|e| format!("“{}”: {e}", preset.name))?;
        }
        for preset in &self.materials {
            check_name(&preset.name)?;
            preset
                .settings
                .validate()
                .map_err(|e| format!("“{}”: {e}", preset.name))?;
        }
        for template in &self.templates {
            template.validate()?;
        }
        Ok(())
    }

    /// Drops what an edited or damaged settings file made invalid.
    pub fn sanitized(mut self) -> Self {
        self.papers
            .retain(|p| check_name(&p.name).is_ok() && p.paper.validate().is_ok());
        self.materials
            .retain(|p| check_name(&p.name).is_ok() && p.settings.validate().is_ok());
        self.templates.retain(|t| t.validate().is_ok());
        self.textures
            .retain(|p| check_name(&p.name).is_ok() && p.graph.validate().is_ok());
        self.papers.truncate(MAX_EACH);
        self.textures.truncate(MAX_EACH);
        self.gradients
            .retain(|p| check_name(&p.name).is_ok() && p.ramp.validate().is_ok());
        self.gradients.truncate(MAX_EACH);
        self.materials.truncate(MAX_EACH);
        self.templates.truncate(MAX_EACH);
        self
    }

    pub fn keep_paper(&mut self, name: &str, paper: Paper) -> Result<(), String> {
        check_name(name)?;
        paper.validate()?;
        let name = name.trim().to_owned();
        keep(&mut self.papers, PaperPreset { name, paper }, |p| &p.name)
    }

    pub fn keep_material(&mut self, name: &str, settings: Settings) -> Result<(), String> {
        check_name(name)?;
        settings.validate()?;
        let name = name.trim().to_owned();
        keep(
            &mut self.materials,
            MaterialPreset { name, settings },
            |p| &p.name,
        )
    }

    pub fn keep_template(&mut self, mut template: CanvasTemplate) -> Result<(), String> {
        template.name = template.name.trim().to_owned();
        template.validate()?;
        keep(&mut self.templates, template, |t| &t.name)
    }

    pub fn keep_texture(&mut self, name: &str, graph: TextureGraph) -> Result<(), String> {
        check_name(name)?;
        graph.validate()?;
        let name = name.trim().to_owned();
        keep(&mut self.textures, TexturePreset { name, graph }, |p| {
            &p.name
        })
    }

    pub fn keep_gradient(
        &mut self,
        name: &str,
        ramp: crate::psd_vector::Gradient,
    ) -> Result<(), String> {
        check_name(name)?;
        ramp.validate()?;
        let name = name.trim().to_owned();
        keep(&mut self.gradients, GradientPreset { name, ramp }, |p| {
            &p.name
        })
    }

    /// Add what another library holds; entries of the same name are
    /// replaced. How many were taken.
    pub fn merge(&mut self, other: Library) -> Result<usize, String> {
        other.validate()?;
        let mut taken = 0;
        for preset in other.papers {
            self.keep_paper(&preset.name, preset.paper)?;
            taken += 1;
        }
        for preset in other.materials {
            self.keep_material(&preset.name, preset.settings)?;
            taken += 1;
        }
        for template in other.templates {
            self.keep_template(template)?;
            taken += 1;
        }
        for preset in other.textures {
            self.keep_texture(&preset.name, preset.graph)?;
            taken += 1;
        }
        for preset in other.gradients {
            self.keep_gradient(&preset.name, preset.ramp)?;
            taken += 1;
        }
        Ok(taken)
    }

    /// The paper preset of this name the artist made, if any matches.
    pub fn paper_named(&self, paper: &Paper) -> Option<&str> {
        self.papers
            .iter()
            .find(|p| p.paper == *paper)
            .map(|p| p.name.as_str())
    }

    /// A preset file holding this library.
    pub fn encode(&self) -> Vec<u8> {
        #[derive(Serialize)]
        struct File<'a> {
            format: &'static str,
            version: u32,
            #[serde(flatten)]
            library: &'a Library,
        }
        serde_json::to_vec_pretty(&File {
            format: FORMAT,
            version: if self.textures.is_empty() && self.gradients.is_empty() {
                1
            } else {
                VERSION
            },
            library: self,
        })
        .unwrap_or_default()
    }

    /// Read a preset file, all of it or nothing.
    pub fn decode(bytes: &[u8]) -> Result<Library, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct File {
            format: String,
            version: u32,
            #[serde(default)]
            papers: Vec<PaperPreset>,
            #[serde(default)]
            materials: Vec<MaterialPreset>,
            #[serde(default)]
            templates: Vec<CanvasTemplate>,
            #[serde(default)]
            textures: Vec<TexturePreset>,
            #[serde(default)]
            gradients: Vec<GradientPreset>,
        }
        if bytes.len() > MAX_FILE_BYTES {
            return Err("The preset file is larger than 32 MiB".into());
        }
        let file: File = serde_json::from_slice(bytes)
            .map_err(|e| format!("Not a readable preset file: {e}"))?;
        if file.format != FORMAT {
            return Err("Not a Dudel preset file".into());
        }
        if file.version > VERSION {
            return Err("The preset file is from a newer Dudel".into());
        }
        let library = Library {
            papers: file.papers,
            materials: file.materials,
            templates: file.templates,
            textures: file.textures,
            gradients: file.gradients,
        };
        library.validate()?;
        Ok(library)
    }
}

/// Dudel's gradients, listed before the artist's.
pub fn built_in_gradients() -> Vec<GradientPreset> {
    fn ramp(stops: &[(f64, [u8; 3])]) -> crate::psd_vector::Gradient {
        let mut ramp = crate::psd_vector::Gradient::between(stops[0].1, stops[0].1, 0.0);
        ramp.set_color_stops(stops);
        ramp
    }
    let mut fade = ramp(&[(0.0, [0, 0, 0]), (1.0, [0, 0, 0])]);
    fade.set_opacity_stops(&[(0.0, 1.0), (1.0, 0.0)]);
    [
        (
            "Sunset",
            ramp(&[
                (0.0, [52, 34, 94]),
                (0.45, [214, 76, 96]),
                (0.75, [246, 150, 82]),
                (1.0, [255, 222, 140]),
            ]),
        ),
        (
            "Sky",
            ramp(&[
                (0.0, [38, 86, 170]),
                (0.6, [120, 176, 230]),
                (1.0, [232, 240, 250]),
            ]),
        ),
        (
            "Dawn",
            ramp(&[
                (0.0, [250, 206, 180]),
                (0.5, [236, 168, 190]),
                (1.0, [150, 160, 216]),
            ]),
        ),
        (
            "Night",
            ramp(&[
                (0.0, [6, 8, 26]),
                (0.55, [30, 34, 86]),
                (1.0, [92, 70, 140]),
            ]),
        ),
        (
            "Fire",
            ramp(&[
                (0.0, [40, 4, 0]),
                (0.35, [190, 30, 8]),
                (0.7, [250, 140, 20]),
                (1.0, [255, 240, 170]),
            ]),
        ),
        (
            "Ocean",
            ramp(&[
                (0.0, [2, 26, 48]),
                (0.5, [10, 96, 128]),
                (1.0, [110, 210, 210]),
            ]),
        ),
        (
            "Forest",
            ramp(&[
                (0.0, [16, 34, 20]),
                (0.5, [58, 104, 52]),
                (1.0, [176, 196, 112]),
            ]),
        ),
        (
            "Skin",
            ramp(&[
                (0.0, [116, 66, 50]),
                (0.5, [208, 146, 118]),
                (1.0, [250, 222, 204]),
            ]),
        ),
        (
            "Metal",
            ramp(&[
                (0.0, [60, 64, 70]),
                (0.35, [210, 214, 220]),
                (0.5, [120, 124, 132]),
                (0.8, [236, 238, 242]),
                (1.0, [90, 94, 100]),
            ]),
        ),
        (
            "Gold",
            ramp(&[
                (0.0, [92, 58, 14]),
                (0.4, [230, 186, 80]),
                (0.6, [255, 238, 170]),
                (1.0, [150, 100, 30]),
            ]),
        ),
        (
            "Rainbow",
            ramp(&[
                (0.0, [230, 40, 40]),
                (0.2, [250, 160, 30]),
                (0.4, [240, 230, 50]),
                (0.6, [60, 190, 80]),
                (0.8, [50, 110, 230]),
                (1.0, [140, 60, 200]),
            ]),
        ),
        (
            "Neon",
            ramp(&[
                (0.0, [255, 40, 170]),
                (0.5, [120, 60, 255]),
                (1.0, [30, 230, 255]),
            ]),
        ),
        (
            "Grayscale",
            ramp(&[(0.0, [0, 0, 0]), (1.0, [255, 255, 255])]),
        ),
        ("Shadow fade", fade),
    ]
    .into_iter()
    .map(|(name, ramp)| GradientPreset {
        name: name.into(),
        ramp,
    })
    .collect()
}

/// Dudel's papers.
pub fn built_in_papers() -> Vec<PaperPreset> {
    Paper::presets()
        .into_iter()
        .map(|(name, paper)| PaperPreset {
            name: name.into(),
            paper,
        })
        .collect()
}

/// Dudel's materials: each kind as it comes, then a few variations.
pub fn built_in_materials() -> Vec<MaterialPreset> {
    let preset = |name: &str, kind: Kind, change: &dyn Fn(&mut Settings)| {
        let mut settings = Settings::new(kind);
        change(&mut settings);
        MaterialPreset {
            name: name.into(),
            settings,
        }
    };
    vec![
        preset("Watercolor", Kind::Watercolor, &|_| {}),
        preset("Soft watercolor", Kind::Watercolor, &|s| {
            s.edges = 0.15;
            s.blooms = 0.2;
        }),
        preset("Blooming watercolor", Kind::Watercolor, &|s| {
            s.edges = 0.7;
            s.blooms = 0.95;
        }),
        preset("Dry media", Kind::Dry, &|_| {}),
        preset("Heavy tooth", Kind::Dry, &|s| s.tooth = 1.0),
        preset("Thick paint", Kind::Paint, &|_| {}),
        preset("Deep impasto", Kind::Paint, &|s| {
            s.depth = 0.9;
            s.shine = 0.2;
        }),
        preset("Glossy oil", Kind::Paint, &|s| {
            s.depth = 0.4;
            s.shine = 0.8;
        }),
    ]
}

/// Dudel's canvas templates.
pub fn built_in_templates() -> Vec<CanvasTemplate> {
    let paper = |name: &str| {
        Paper::presets()
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|(_, p)| p)
    };
    let layer = |name: &str, kind: Option<Kind>, fill: Option<[u8; 3]>| TemplateLayer {
        name: name.into(),
        material: kind.map(Settings::new),
        fill,
    };
    vec![
        CanvasTemplate {
            name: "Watercolor sheet".into(),
            width: 2400,
            height: 1800,
            dpi: 300.0,
            setup: Setup {
                paper: paper("Cold-pressed"),
                drying: Drying::Time,
                layers: vec![
                    layer("Wash", Some(Kind::Watercolor), None),
                    layer("Details", Some(Kind::Watercolor), None),
                ],
            },
        },
        CanvasTemplate {
            name: "Ink and wash".into(),
            width: 2480,
            height: 3508,
            dpi: 300.0,
            setup: Setup {
                paper: paper("Hot-pressed"),
                drying: Drying::Time,
                layers: vec![
                    layer("Wash", Some(Kind::Watercolor), None),
                    layer("Ink", None, None),
                ],
            },
        },
        CanvasTemplate {
            name: "Oil study".into(),
            width: 2000,
            height: 2500,
            dpi: 300.0,
            setup: Setup {
                paper: paper("Canvas"),
                drying: Drying::Hold,
                layers: vec![
                    layer("Toned ground", None, Some([168, 132, 98])),
                    layer("Paint", Some(Kind::Paint), None),
                ],
            },
        },
        CanvasTemplate {
            name: "Pastel drawing".into(),
            width: 2400,
            height: 1800,
            dpi: 300.0,
            setup: Setup {
                paper: paper("Pastel paper"),
                drying: Drying::Time,
                layers: vec![
                    layer("Paper tone", None, Some([214, 204, 186])),
                    layer("Pastel", Some(Kind::Dry), None),
                ],
            },
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_ins_are_valid_and_make_their_canvases() {
        let built_in = Library {
            papers: built_in_papers(),
            materials: built_in_materials(),
            templates: built_in_templates(),
            textures: Vec::new(),
            gradients: built_in_gradients(),
        };
        built_in.validate().unwrap();
        for template in &built_in.templates {
            let doc = template.document();
            doc.validate().unwrap();
            assert_eq!([doc.width, doc.height], [template.width, template.height]);
            assert_eq!(doc.paper, template.setup.paper);
            assert_eq!(doc.drying, template.setup.drying);
            assert_eq!(doc.layers.len(), template.setup.layers.len());
            assert_eq!(doc.active, doc.layers.len() - 1);
            for (layer, wanted) in doc.layers.iter().zip(&template.setup.layers) {
                assert_eq!(layer.name, wanted.name);
                assert_eq!(layer.material.as_ref().map(|m| m.settings), wanted.material);
                if let Some([r, g, b]) = wanted.fill {
                    assert_eq!(layer.pixels.rgba(0), [r, g, b, 255]);
                }
            }
            assert!(!template.setup.describe().is_empty());
        }
    }

    #[test]
    fn a_canvas_setup_round_trips_through_a_template() {
        let template = &built_in_templates()[2];
        let doc = template.document();
        let setup = Setup::of(&doc);
        assert_eq!(setup.paper, template.setup.paper);
        assert_eq!(setup.drying, template.setup.drying);
        // Fills are paint, which a setup taken from a canvas leaves out.
        let names: Vec<_> = setup.layers.iter().map(|l| &l.name).collect();
        assert_eq!(names, ["Toned ground", "Paint"]);
        assert!(setup.layers.iter().all(|l| l.fill.is_none()));
    }

    #[test]
    fn presets_are_kept_by_name_and_files_are_all_or_nothing() {
        let mut library = Library::default();
        let paper = Paper::presets()[1].1;
        library.keep_paper("Mine", paper).unwrap();
        library
            .keep_paper(
                "Mine",
                Paper {
                    roughness: 0.9,
                    ..paper
                },
            )
            .unwrap();
        assert_eq!(library.papers.len(), 1, "same name replaces");
        assert!(library.keep_paper(" ", paper).is_err());
        assert!(library.keep_paper(&"x".repeat(41), paper).is_err());
        library
            .keep_material("Wet", Settings::new(Kind::Watercolor))
            .unwrap();
        library
            .keep_template(built_in_templates()[0].clone())
            .unwrap();
        // Round trip.
        let bytes = library.encode();
        assert_eq!(Library::decode(&bytes).unwrap(), library);
        // One bad entry refuses the whole file.
        let mut bad: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        bad["papers"][0]["paper"]["roughness"] = serde_json::json!(5.0);
        let error = Library::decode(&serde_json::to_vec(&bad).unwrap()).unwrap_err();
        assert!(error.contains("Mine"), "{error}");
        let mut typo: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        typo["templates"][0]["widht"] = serde_json::json!(5);
        assert!(Library::decode(&serde_json::to_vec(&typo).unwrap()).is_err());
        let mut newer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        newer["version"] = serde_json::json!(VERSION + 1);
        assert!(Library::decode(&serde_json::to_vec(&newer).unwrap()).is_err());
        assert!(Library::decode(b"{\"format\":\"other\",\"version\":1}").is_err());
        // Merging replaces by name and counts what it took.
        let mut other = Library::default();
        assert_eq!(other.merge(library.clone()).unwrap(), 3);
        assert_eq!(other.merge(library.clone()).unwrap(), 3);
        assert_eq!(other, library);
        // An edited settings file loses only its broken entries.
        let mut damaged = library.clone();
        damaged.materials[0].settings.edges = f32::NAN;
        let kept = damaged.sanitized();
        assert!(kept.materials.is_empty() && kept.papers.len() == 1);
    }

    #[test]
    fn gradients_are_kept_round_trip_and_only_their_files_say_version_2() {
        for preset in built_in_gradients() {
            assert!(preset.ramp.validate().is_ok(), "{}", preset.name);
            assert!(check_name(&preset.name).is_ok());
        }
        let mut library = Library::default();
        let sky = built_in_gradients().remove(1).ramp;
        library.keep_gradient(" Sky copy ", sky.clone()).unwrap();
        library.keep_gradient("Sky copy", sky.clone()).unwrap();
        assert_eq!(library.gradients.len(), 1, "same name replaces");
        assert_eq!(library.gradients[0].name, "Sky copy");
        let bytes = library.encode();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.contains("\"version\": 2"));
        let back = Library::decode(&bytes).unwrap();
        assert_eq!(back, library);
        let mut other = Library::default();
        assert_eq!(other.merge(back).unwrap(), 1);
        assert_eq!(other.gradients[0].ramp, sky);
        assert!(library.keep_gradient("", sky).is_err());
    }

    #[test]
    fn texture_graphs_are_kept_and_only_their_files_say_version_2() {
        let mut library = Library::default();
        library.keep_paper("Mine", Paper::presets()[1].1).unwrap();
        // Without texture graphs a file stays readable by earlier versions.
        let version = |library: &Library| {
            serde_json::from_slice::<serde_json::Value>(&library.encode()).unwrap()["version"]
                .clone()
        };
        assert_eq!(version(&library), 1);
        let graph = crate::texture_graph::templates().remove(0).graph;
        library.keep_texture("Speckle", graph.clone()).unwrap();
        library.keep_texture("Speckle", graph.clone()).unwrap();
        assert_eq!(library.textures.len(), 1, "same name replaces");
        assert_eq!(version(&library), 2);
        assert_eq!(Library::decode(&library.encode()).unwrap(), library);
        let mut other = Library::default();
        assert_eq!(other.merge(library.clone()).unwrap(), 2);
        // A graph that does not check out refuses the file, and is dropped
        // from an edited settings file.
        let mut bad: serde_json::Value = serde_json::from_slice(&library.encode()).unwrap();
        bad["textures"][0]["graph"]["links"] =
            serde_json::json!([{ "from": 999, "to": 0, "port": 0 }]);
        let error = Library::decode(&serde_json::to_vec(&bad).unwrap()).unwrap_err();
        assert!(error.contains("Speckle"), "{error}");
        let mut damaged = library.clone();
        damaged.textures[0]
            .graph
            .links
            .push(crate::texture_graph::Link {
                from: crate::texture_graph::NodeId(999),
                to: crate::texture_graph::NodeId(0),
                port: 0,
            });
        assert!(damaged.sanitized().textures.is_empty());
        assert!(library.keep_texture("Empty", TextureGraph::empty()).is_ok());
    }
}
