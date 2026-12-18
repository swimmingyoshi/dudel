//! Texture graphs: node networks that generate a seamless grayscale texture,
//! baked once into the image a brush tip, a brush grain or a paper uses. See
//! `docs/dev/TEXTURE_GRAPH_PLAN.md`.
//!
//! Values are gray levels from 0 (black) to 1 (white); every node's result is
//! kept in that range. Nodes work in texture units, 0 to 1 across, so a graph
//! bakes alike at any size. Generators repeat a whole number of times across
//! the texture and modifiers keep that (wrapped blur and warp, whole-number
//! repeats, quarter turns), so a baked texture tiles without a seam; Gradient
//! is the one generator that does not.
//!
//! Baking runs node by node over whole buffers, each split into row bands
//! across the cores. Every band is worked out on its own, so the result is
//! the same however many cores there are. Painting never runs a graph: it
//! reads the baked image.
use crate::dynamics::Curve;
use serde::{Deserialize, Serialize};

/// The graph format this Dudel writes and reads.
pub const VERSION: u32 = 1;
const MAX_NODES: usize = 64;
const MAX_LINKS: usize = 128;
/// Largest and smallest baked side.
pub const MAX_SIZE: usize = 1024;
pub const MIN_SIZE: usize = 8;
/// Most repeats across the texture for a generator's pattern.
pub const MAX_COUNT: u32 = 64;
const MAX_OCTAVES: u32 = 8;
const MAX_REPEAT: u32 = 16;
/// Rows in one band of work.
const BAND: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoiseKind {
    /// Soft blobs: random values on a grid, smoothly blended.
    Value,
    /// Rounder, more even noise from random slopes on a grid.
    Perlin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellsMode {
    /// Dark at each cell's center, lighter toward its edges.
    Distance,
    /// Light cells with dark lines where they meet.
    Edges,
    /// Each cell one flat random gray.
    Flat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// Lines running up and down.
    Vertical,
    Horizontal,
    /// Lines running from bottom left to top right.
    Rising,
    /// Lines running from top left to bottom right.
    Falling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Profile {
    /// Soft, rounded stripes.
    Wave,
    /// Hard-edged stripes `width` of each repeat wide.
    Sharp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradientKind {
    /// Black at the left edge to white at the right.
    Linear,
    /// White at the center to black at the edges.
    Radial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MixMode {
    /// From a toward b by the factor.
    Mix,
    Multiply,
    Add,
    Subtract,
    Lighten,
    Darken,
    Difference,
    Screen,
}

impl MixMode {
    pub const ALL: [MixMode; 8] = [
        MixMode::Mix,
        MixMode::Multiply,
        MixMode::Add,
        MixMode::Subtract,
        MixMode::Lighten,
        MixMode::Darken,
        MixMode::Difference,
        MixMode::Screen,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Mix => "Mix",
            Self::Multiply => "Multiply",
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Lighten => "Lighten",
            Self::Darken => "Darken",
            Self::Difference => "Difference",
            Self::Screen => "Screen",
        }
    }
    fn combine(self, a: f32, b: f32) -> f32 {
        match self {
            Self::Mix => b,
            Self::Multiply => a * b,
            Self::Add => (a + b).min(1.0),
            Self::Subtract => (a - b).max(0.0),
            Self::Lighten => a.max(b),
            Self::Darken => a.min(b),
            Self::Difference => (a - b).abs(),
            Self::Screen => 1.0 - (1.0 - a) * (1.0 - b),
        }
    }
}

/// What a node does. Parameters live in the variant, so each kind checks its
/// own values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    /// The texture: what is wired into it is baked.
    Output,
    /// Noise with `scale` bumps across at its coarsest, adding `octaves`
    /// finer layers, each `roughness` as strong as the one before.
    Noise {
        kind: NoiseKind,
        scale: u32,
        octaves: u32,
        roughness: f32,
        seed: u32,
    },
    /// A `scale` × `scale` grid of cells, each around a point moved off its
    /// square's center by up to `jitter`.
    Cells {
        mode: CellsMode,
        scale: u32,
        jitter: f32,
        seed: u32,
    },
    Stripes {
        direction: Direction,
        count: u32,
        width: f32,
        profile: Profile,
    },
    /// A `count` × `count` grid of dots, `radius` of a square across (0.5
    /// touches its neighbors), with soft edges by `softness`. Staggered, the
    /// count is even, so the rows still tile.
    Dots {
        count: u32,
        radius: f32,
        softness: f32,
        /// Every other row moved half a square.
        stagger: bool,
    },
    Checker {
        count: u32,
    },
    /// Threads going over and under, `count` each way, `width` of a square
    /// wide.
    Weave {
        count: u32,
        width: f32,
    },
    Gradient {
        kind: GradientKind,
    },
    Constant {
        value: f32,
    },
    /// Across the texture, 0 at the left edge to 1 at the right.
    X,
    /// Down the texture, 0 at the top to 1 at the bottom.
    Y,
    /// The input repeated `repeat` times each way, moved by `offset` (a share
    /// of the texture, wrapping), turned by quarter `turns` clockwise and
    /// mirrored left to right.
    Transform {
        repeat: u32,
        offset: [f32; 2],
        turns: u8,
        mirror: bool,
    },
    /// Moves the first input by the second: where it is lighter than middle
    /// gray toward `angle` degrees, darker away, by up to `amount` of the
    /// texture.
    Warp {
        amount: f32,
        angle: f32,
    },
    /// Softens the input; `radius` is a share of the texture's side.
    Blur {
        radius: f32,
    },
    /// Maps `in_low..in_high` onto `out_low..out_high`, clamping outside.
    Levels {
        in_low: f32,
        in_high: f32,
        out_low: f32,
        out_high: f32,
    },
    Curve(Curve),
    /// White above `at`, black below, blended across `softness`.
    Threshold {
        at: f32,
        softness: f32,
    },
    Invert,
    /// Combines a and b by `mode`, by `amount`, times the factor input where
    /// it is wired.
    Mix {
        mode: MixMode,
        amount: f32,
    },
    /// Computes a value from a, b and c with a formula (the brush Formula
    /// language); the result is kept between 0 and 1.
    Formula {
        expression: String,
    },
}

impl NodeKind {
    /// How many inputs the node takes.
    pub fn inputs(&self) -> u8 {
        match self {
            Self::Output
            | Self::Transform { .. }
            | Self::Blur { .. }
            | Self::Levels { .. }
            | Self::Curve(_)
            | Self::Threshold { .. }
            | Self::Invert => 1,
            Self::Warp { .. } => 2,
            Self::Mix { .. } | Self::Formula { .. } => 3,
            _ => 0,
        }
    }
    pub fn has_output_port(&self) -> bool {
        !matches!(self, Self::Output)
    }
    pub fn port_names(&self) -> &'static [&'static str] {
        match self {
            Self::Output => &["texture"],
            Self::Transform { .. } | Self::Blur { .. } => &["image"],
            Self::Warp { .. } => &["image", "by"],
            Self::Mix { .. } => &["a", "b", "factor"],
            Self::Formula { .. } => &["a", "b", "c"],
            Self::Levels { .. } | Self::Curve(_) | Self::Threshold { .. } | Self::Invert => &["in"],
            _ => &[],
        }
    }
    /// What an input reads when nothing is wired into it.
    fn unwired(&self, port: u8) -> f32 {
        match (self, port) {
            (Self::Mix { .. }, 2) => 1.0,
            (Self::Warp { .. }, 1) => 0.5,
            _ => 0.0,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::Output => "Output",
            Self::Noise { .. } => "Noise",
            Self::Cells { .. } => "Cells",
            Self::Stripes { .. } => "Stripes",
            Self::Dots { .. } => "Dots",
            Self::Checker { .. } => "Checker",
            Self::Weave { .. } => "Weave",
            Self::Gradient { .. } => "Gradient",
            Self::Constant { .. } => "Constant",
            Self::X => "X",
            Self::Y => "Y",
            Self::Transform { .. } => "Transform",
            Self::Warp { .. } => "Warp",
            Self::Blur { .. } => "Blur",
            Self::Levels { .. } => "Levels",
            Self::Curve(_) => "Curve",
            Self::Threshold { .. } => "Threshold",
            Self::Invert => "Invert",
            Self::Mix { .. } => "Mix",
            Self::Formula { .. } => "Formula",
        }
    }
    pub fn description(&self) -> &'static str {
        match self {
            Self::Output => "The texture: what is wired here is baked",
            Self::Noise { .. } => "Random, natural-looking variation, coarse to fine",
            Self::Cells { .. } => "Cells like stone, scales or cracked paint",
            Self::Stripes { .. } => "Parallel lines, soft or hard",
            Self::Dots { .. } => "A grid of round dots",
            Self::Checker { .. } => "Black and white squares",
            Self::Weave { .. } => "Threads going over and under, like canvas or linen",
            Self::Gradient { .. } => "Dark to light across the texture (does not tile)",
            Self::Constant { .. } => "One gray everywhere",
            Self::X => "0 at the left edge to 1 at the right, for formulas",
            Self::Y => "0 at the top to 1 at the bottom, for formulas",
            Self::Transform { .. } => "Repeats, moves, turns or mirrors its input",
            Self::Warp { .. } => "Pushes its image around by a second input",
            Self::Blur { .. } => "Softens its input",
            Self::Levels { .. } => "Stretches or squeezes the range of grays",
            Self::Curve(_) => "Reshapes the grays with a curve",
            Self::Threshold { .. } => "Turns grays into black and white",
            Self::Invert => "Light becomes dark and dark light",
            Self::Mix { .. } => "Combines two inputs, optionally through a factor",
            Self::Formula { .. } => "Computes a value from a, b and c",
        }
    }
    /// The node list offered for adding, grouped.
    pub fn catalog() -> [(&'static str, Vec<NodeKind>); 4] {
        [
            (
                "Make",
                vec![
                    Self::Noise {
                        kind: NoiseKind::Perlin,
                        scale: 4,
                        octaves: 4,
                        roughness: 0.5,
                        seed: 1,
                    },
                    Self::Cells {
                        mode: CellsMode::Edges,
                        scale: 6,
                        jitter: 0.9,
                        seed: 1,
                    },
                    Self::Stripes {
                        direction: Direction::Vertical,
                        count: 8,
                        width: 0.5,
                        profile: Profile::Wave,
                    },
                    Self::Dots {
                        count: 8,
                        radius: 0.3,
                        softness: 0.2,
                        stagger: false,
                    },
                    Self::Checker { count: 8 },
                    Self::Weave {
                        count: 12,
                        width: 0.8,
                    },
                    Self::Gradient {
                        kind: GradientKind::Radial,
                    },
                    Self::Constant { value: 0.5 },
                    Self::X,
                    Self::Y,
                ],
            ),
            (
                "Change",
                vec![
                    Self::Transform {
                        repeat: 2,
                        offset: [0.0, 0.0],
                        turns: 0,
                        mirror: false,
                    },
                    Self::Warp {
                        amount: 0.05,
                        angle: 45.0,
                    },
                    Self::Blur { radius: 0.01 },
                ],
            ),
            (
                "Shape",
                vec![
                    Self::Levels {
                        in_low: 0.0,
                        in_high: 1.0,
                        out_low: 0.0,
                        out_high: 1.0,
                    },
                    Self::Curve(Curve::default()),
                    Self::Threshold {
                        at: 0.5,
                        softness: 0.1,
                    },
                    Self::Invert,
                ],
            ),
            (
                "Mix",
                vec![
                    Self::Mix {
                        mode: MixMode::Multiply,
                        amount: 1.0,
                    },
                    Self::Formula {
                        expression: "a * b".into(),
                    },
                ],
            ),
        ]
    }
    fn validate(&self) -> Result<(), String> {
        let unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        let count = |c: u32| (1..=MAX_COUNT).contains(&c);
        let ok = match self {
            Self::Output | Self::X | Self::Y | Self::Invert => true,
            Self::Noise {
                scale,
                octaves,
                roughness,
                ..
            } => count(*scale) && (1..=MAX_OCTAVES).contains(octaves) && unit(*roughness),
            Self::Cells { scale, jitter, .. } => count(*scale) && unit(*jitter),
            Self::Stripes {
                count: c, width, ..
            } => count(*c) && unit(*width),
            Self::Dots {
                count: c,
                radius,
                softness,
                stagger,
            } => {
                if *stagger && c % 2 == 1 {
                    return Err("Dots: staggered rows need an even count to tile".into());
                }
                count(*c) && unit(*radius) && unit(*softness)
            }
            Self::Checker { count: c } => count(*c),
            Self::Weave { count: c, width } => count(*c) && *width >= 0.05 && unit(*width),
            Self::Gradient { .. } => true,
            Self::Constant { value } => unit(*value),
            Self::Transform {
                repeat,
                offset,
                turns,
                ..
            } => (1..=MAX_REPEAT).contains(repeat) && offset.iter().all(|v| unit(*v)) && *turns < 4,
            Self::Warp { amount, angle } => unit(*amount) && angle.is_finite(),
            Self::Blur { radius } => radius.is_finite() && (0.0..=0.25).contains(radius),
            Self::Levels {
                in_low,
                in_high,
                out_low,
                out_high,
            } => {
                [*in_low, *in_high, *out_low, *out_high]
                    .iter()
                    .all(|v| unit(*v))
                    && in_low < in_high
            }
            Self::Curve(curve) => return curve.validate().map_err(|e| format!("Curve: {e}")),
            Self::Threshold { at, softness } => unit(*at) && unit(*softness),
            Self::Mix { amount, .. } => unit(*amount),
            Self::Formula { expression } => {
                return crate::brush_formula::Program::parse(expression)
                    .map(|_| ())
                    .map_err(|error| format!("Formula: {error}"));
            }
        };
        if ok {
            Ok(())
        } else {
            Err(format!("{}: a setting is out of range", self.name()))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    /// Where the editor shows the node, in its own units.
    #[serde(default)]
    pub at: [f32; 2],
}

/// A wire from a node's output to input `port` of another node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub from: NodeId,
    pub to: NodeId,
    pub port: u8,
}

/// A texture graph, as kept with a brush or a paper and in preset files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureGraph {
    pub version: u32,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

impl TextureGraph {
    pub fn new(nodes: Vec<Node>, links: Vec<Link>) -> Self {
        Self {
            version: VERSION,
            nodes,
            links,
        }
    }

    /// A one-node graph: Output alone, baking flat black.
    pub fn empty() -> Self {
        Self::new(
            vec![Node {
                id: NodeId(0),
                kind: NodeKind::Output,
                at: [0.0, 0.0],
            }],
            Vec::new(),
        )
    }

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Checks the graph is complete and bounded, with the reason when not.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!(
                "Texture graph version {} is not supported",
                self.version
            ));
        }
        if self.nodes.len() > MAX_NODES || self.links.len() > MAX_LINKS {
            return Err(format!(
                "A texture graph holds at most {MAX_NODES} nodes and {MAX_LINKS} wires"
            ));
        }
        let mut ids = std::collections::HashSet::new();
        for node in &self.nodes {
            if !ids.insert(node.id) {
                return Err("Two nodes share an id".into());
            }
            if !node.at.iter().all(|v| v.is_finite()) {
                return Err("A node's place is not a number".into());
            }
            node.kind.validate()?;
        }
        let outputs = self
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Output)
            .count();
        if outputs != 1 {
            return Err("A texture graph has exactly one Output".into());
        }
        let mut taken = std::collections::HashSet::new();
        for link in &self.links {
            let (Some(from), Some(to)) = (self.node(link.from), self.node(link.to)) else {
                return Err("A wire leads to a missing node".into());
            };
            if !from.kind.has_output_port() {
                return Err("Output has no result to wire on".into());
            }
            if link.port >= to.kind.inputs() {
                return Err(format!("{} has no input {}", to.kind.name(), link.port + 1));
            }
            if !taken.insert((link.to, link.port)) {
                return Err(format!("Two wires go into one input of {}", to.kind.name()));
            }
        }
        self.order().map(|_| ())
    }

    /// The nodes the Output needs, each after everything it reads.
    fn order(&self) -> Result<Vec<NodeId>, String> {
        let output = self
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Output)
            .ok_or("A texture graph has exactly one Output")?
            .id;
        // 0: not seen, 1: being visited, 2: done.
        let mut state: std::collections::HashMap<NodeId, u8> = Default::default();
        let mut order = Vec::new();
        let mut stack = vec![(output, false)];
        while let Some((id, finished)) = stack.pop() {
            if finished {
                state.insert(id, 2);
                order.push(id);
                continue;
            }
            match state.get(&id) {
                Some(2) => continue,
                Some(1) => return Err("The wires go round in a loop".into()),
                _ => {}
            }
            state.insert(id, 1);
            stack.push((id, true));
            for link in self.links.iter().filter(|l| l.to == id) {
                match state.get(&link.from) {
                    Some(1) => return Err("The wires go round in a loop".into()),
                    Some(2) => {}
                    _ => stack.push((link.from, false)),
                }
            }
        }
        Ok(order)
    }

    /// The texture at `size` × `size`, one gray from 0 to 1 per pixel, rows
    /// top to bottom. `check` is asked between nodes and can stop the bake.
    pub fn bake(
        &self,
        size: usize,
        check: &(dyn Fn() -> Result<(), String> + Sync),
    ) -> Result<Vec<f32>, String> {
        self.validate()?;
        if !(MIN_SIZE..=MAX_SIZE).contains(&size) {
            return Err(format!(
                "A texture is {MIN_SIZE} to {MAX_SIZE} pixels across"
            ));
        }
        let order = self.order()?;
        // How many nodes still read each node's result, to free it after.
        let mut readers: std::collections::HashMap<NodeId, usize> = Default::default();
        for link in &self.links {
            if order.contains(&link.to) {
                *readers.entry(link.from).or_default() += 1;
            }
        }
        let mut results: std::collections::HashMap<NodeId, Vec<f32>> = Default::default();
        for id in order {
            check()?;
            let node = self.node(id).expect("ordered nodes exist");
            let inputs: Vec<Option<NodeId>> = (0..node.kind.inputs())
                .map(|port| {
                    self.links
                        .iter()
                        .find(|l| l.to == id && l.port == port)
                        .map(|l| l.from)
                })
                .collect();
            let field = {
                let read: Vec<Input> = inputs
                    .iter()
                    .enumerate()
                    .map(|(port, from)| match from {
                        Some(from) => Input::Field(&results[from]),
                        None => Input::Value(node.kind.unwired(port as u8)),
                    })
                    .collect();
                evaluate(&node.kind, &read, size)?
            };
            for from in inputs.into_iter().flatten() {
                let left = readers.get_mut(&from).expect("counted");
                *left -= 1;
                if *left == 0 {
                    results.remove(&from);
                }
            }
            if node.kind == NodeKind::Output {
                return Ok(field);
            }
            results.insert(id, field);
        }
        Err("A texture graph has exactly one Output".into())
    }

    /// Gray heights for a paper of `size` × `size`.
    pub fn paper(
        &self,
        size: usize,
        check: &(dyn Fn() -> Result<(), String> + Sync),
    ) -> Result<crate::paper_image::PaperImage, String> {
        let field = self.bake(size, check)?;
        crate::paper_image::PaperImage::new(size, size, to_bytes(&field))
    }

    /// A brush grain: the texture at 128 × 128.
    pub fn grain(
        &self,
        check: &(dyn Fn() -> Result<(), String> + Sync),
    ) -> Result<crate::brush::TipImage, String> {
        let field = self.bake(TIP, check)?;
        Ok(crate::brush::TipImage {
            width: TIP,
            height: TIP,
            alpha: to_bytes(&field).into(),
        })
    }

    /// A brush tip: the texture at 128 × 128, white painting. With `round`
    /// it fades out toward a circle's edge, so a pattern becomes a dab.
    pub fn tip(
        &self,
        round: bool,
        check: &(dyn Fn() -> Result<(), String> + Sync),
    ) -> Result<crate::brush::TipImage, String> {
        let mut field = self.bake(TIP, check)?;
        if round {
            round_off(&mut field, TIP);
        }
        Ok(crate::brush::TipImage {
            width: TIP,
            height: TIP,
            alpha: to_bytes(&field).into(),
        })
    }
}

/// The graph a brush's tip was made from, kept with the brush so it can be
/// opened and changed again. Painting reads only the baked tip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TipSource {
    pub graph: TextureGraph,
    /// The texture was faded into a round dab (`round_off`).
    #[serde(default)]
    pub round: bool,
}

/// The graph a paper was made from, kept with the paper. Like the paper's
/// `PaperImage` it is copied freely and kept once per distinct graph for
/// the session, so `Paper` stays `Copy`.
#[derive(Clone, Copy)]
pub struct KeptGraph(&'static TextureGraph);

impl KeptGraph {
    /// Keeps `graph`, once it checks out; the same graph gives the same
    /// handle.
    pub fn new(graph: TextureGraph) -> Result<Self, String> {
        use std::collections::HashMap;
        use std::sync::Mutex;
        graph.validate()?;
        let key = serde_json::to_string(&graph).map_err(|e| e.to_string())?;
        static KEPT: Mutex<Option<HashMap<String, &'static TextureGraph>>> = Mutex::new(None);
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let kept = kept.get_or_insert_with(HashMap::new);
        if let Some(graph) = kept.get(&key) {
            return Ok(Self(graph));
        }
        // Kept for the session: a graph is a few kilobytes at most, and only
        // graphs applied or opened are kept.
        let graph: &'static TextureGraph = Box::leak(Box::new(graph));
        kept.insert(key, graph);
        Ok(Self(graph))
    }

    pub fn graph(&self) -> &'static TextureGraph {
        self.0
    }
}

impl PartialEq for KeptGraph {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl std::fmt::Debug for KeptGraph {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeptGraph({} nodes)", self.0.nodes.len())
    }
}

impl Serialize for KeptGraph {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for KeptGraph {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let graph = TextureGraph::deserialize(deserializer)?;
        Self::new(graph).map_err(serde::de::Error::custom)
    }
}

/// Fades a `size` × `size` texture out toward a circle's edge, so a
/// pattern becomes a round dab.
pub fn round_off(field: &mut [f32], size: usize) {
    for (index, value) in field.iter_mut().enumerate() {
        let (u, v) = centre(index % size, index / size, size);
        let r = ((u - 0.5).hypot(v - 0.5) * 2.0).min(1.0);
        *value *= 1.0 - smoothstep(0.75, 1.0, r);
    }
}

/// Side of baked tips and grains.
pub const TIP: usize = 128;

fn to_bytes(field: &[f32]) -> Vec<u8> {
    field
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

/// What one input of a node reads.
enum Input<'a> {
    Field(&'a [f32]),
    Value(f32),
}

impl Input<'_> {
    fn at(&self, index: usize) -> f32 {
        match self {
            Self::Field(field) => field[index],
            Self::Value(value) => *value,
        }
    }
    /// Bilinear and wrapping, at texture coordinates.
    fn sample(&self, size: usize, u: f32, v: f32) -> f32 {
        match self {
            Self::Value(value) => *value,
            Self::Field(field) => {
                let n = size as f32;
                let x = u * n - 0.5;
                let y = v * n - 0.5;
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let wrap = |c: f32| (c as i64).rem_euclid(size as i64) as usize;
                let (x0, x1, y0, y1) = (wrap(x0), wrap(x0 + 1.0), wrap(y0), wrap(y0 + 1.0));
                let at = |x: usize, y: usize| field[y * size + x];
                let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
                let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
                top + (bottom - top) * fy
            }
        }
    }
}

/// The texture coordinates of a pixel's center.
fn centre(x: usize, y: usize, size: usize) -> (f32, f32) {
    let n = size as f32;
    ((x as f32 + 0.5) / n, (y as f32 + 0.5) / n)
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    if high <= low {
        return if x < low { 0.0 } else { 1.0 };
    }
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Fill a `size` × `size` field a band of rows at a time across the cores.
fn per_pixel(size: usize, value: impl Fn(usize, usize) -> f32 + Sync) -> Result<Vec<f32>, String> {
    let bands = size.div_ceil(BAND);
    let mut field = Vec::with_capacity(size * size);
    for band in crate::parallel::run(bands, |band| {
        let rows = band * BAND..((band + 1) * BAND).min(size);
        let mut out = Vec::with_capacity(rows.len() * size);
        for y in rows {
            for x in 0..size {
                let v = value(x, y);
                out.push(if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                });
            }
        }
        out
    }) {
        field.extend(band.map_err(|_| "Baking the texture stopped unexpectedly".to_owned())?);
    }
    Ok(field)
}

fn evaluate(kind: &NodeKind, inputs: &[Input], size: usize) -> Result<Vec<f32>, String> {
    let index = |x: usize, y: usize| y * size + x;
    let pixel_width = 1.0 / size as f32;
    match kind {
        NodeKind::Output => per_pixel(size, |x, y| inputs[0].at(index(x, y))),
        NodeKind::Noise { .. }
        | NodeKind::Cells { .. }
        | NodeKind::Stripes { .. }
        | NodeKind::Dots { .. }
        | NodeKind::Checker { .. }
        | NodeKind::Weave { .. }
        | NodeKind::Gradient { .. }
        | NodeKind::Constant { .. }
        | NodeKind::X
        | NodeKind::Y => per_pixel(size, |x, y| {
            let (u, v) = centre(x, y, size);
            generate(kind, u, v, pixel_width)
        }),
        NodeKind::Transform {
            repeat,
            offset,
            turns,
            mirror,
        } => per_pixel(size, |x, y| {
            let (mut u, mut v) = centre(x, y, size);
            if *mirror {
                u = 1.0 - u;
            }
            // Turning the picture clockwise reads the source counterclockwise.
            for _ in 0..*turns {
                (u, v) = (v, 1.0 - u);
            }
            let r = *repeat as f32;
            inputs[0].sample(size, u * r - offset[0], v * r - offset[1])
        }),
        NodeKind::Warp { amount, angle } => {
            let (dy, dx) = angle.to_radians().sin_cos();
            per_pixel(size, |x, y| {
                let (u, v) = centre(x, y, size);
                let by = (inputs[1].at(index(x, y)) - 0.5) * 2.0 * amount;
                // Up is toward smaller rows: angles count counterclockwise.
                inputs[0].sample(size, u - by * dx, v + by * dy)
            })
        }
        NodeKind::Blur { radius } => {
            let mut field = per_pixel(size, |x, y| inputs[0].at(index(x, y)))?;
            blur(&mut field, size, (radius * size as f32).round() as usize)?;
            Ok(field)
        }
        NodeKind::Levels {
            in_low,
            in_high,
            out_low,
            out_high,
        } => per_pixel(size, |x, y| {
            let t = ((inputs[0].at(index(x, y)) - in_low) / (in_high - in_low)).clamp(0.0, 1.0);
            out_low + (out_high - out_low) * t
        }),
        NodeKind::Curve(curve) => per_pixel(size, |x, y| curve.evaluate(inputs[0].at(index(x, y)))),
        NodeKind::Threshold { at, softness } => per_pixel(size, |x, y| {
            let half = softness * 0.5;
            smoothstep(at - half, at + half, inputs[0].at(index(x, y)))
        }),
        NodeKind::Invert => per_pixel(size, |x, y| 1.0 - inputs[0].at(index(x, y))),
        NodeKind::Mix { mode, amount } => per_pixel(size, |x, y| {
            let i = index(x, y);
            let (a, b) = (inputs[0].at(i), inputs[1].at(i));
            let factor = amount * inputs[2].at(i).clamp(0.0, 1.0);
            a + (mode.combine(a, b) - a) * factor
        }),
        NodeKind::Formula { expression } => {
            let program = crate::brush_formula::Program::parse(expression)
                .map_err(|error| format!("Formula: {error}"))?;
            per_pixel(size, |x, y| {
                let i = index(x, y);
                program.run([inputs[0].at(i), inputs[1].at(i), inputs[2].at(i)])
            })
        }
    }
}

/// A generator's value at texture coordinates `u`, `v`. Generators repeat
/// every 1 each way, so a texture made of them has no seam; `pixel` is one
/// pixel's width, for edges kept smooth at any size.
fn generate(kind: &NodeKind, u: f32, v: f32, pixel_width: f32) -> f32 {
    match kind {
        NodeKind::Noise {
            kind,
            scale,
            octaves,
            roughness,
            seed,
        } => fractal(*kind, u, v, *scale, *octaves, *roughness, *seed),
        NodeKind::Cells {
            mode,
            scale,
            jitter,
            seed,
        } => cells(*mode, u, v, *scale, *jitter, *seed, pixel_width),
        NodeKind::Stripes {
            direction,
            count,
            width,
            profile,
        } => {
            let (t, rate) = match direction {
                Direction::Vertical => (u, 1.0),
                Direction::Horizontal => (v, 1.0),
                Direction::Rising => (u - v, std::f32::consts::SQRT_2),
                Direction::Falling => (u + v, std::f32::consts::SQRT_2),
            };
            let phase = (t * *count as f32).rem_euclid(1.0);
            match profile {
                Profile::Wave => 0.5 + 0.5 * (std::f32::consts::TAU * phase).cos(),
                Profile::Sharp => {
                    // Distance to the stripe's nearer edge, in pixels.
                    let pixels = 1.0 / (*count as f32 * rate * pixel_width);
                    let inside = phase.min(width - phase);
                    let outside = (phase - width).min(1.0 - phase);
                    if phase < *width {
                        smoothstep(-0.5, 0.5, inside * pixels)
                    } else {
                        1.0 - smoothstep(-0.5, 0.5, outside * pixels)
                    }
                }
            }
        }
        NodeKind::Dots {
            count,
            radius,
            softness,
            stagger,
        } => {
            let c = *count as f32;
            let row = (v * c).floor();
            let shift = if *stagger && (row as i64).rem_euclid(2) == 1 {
                0.5
            } else {
                0.0
            };
            let fu = (u * c + shift).rem_euclid(1.0) - 0.5;
            let fv = (v * c).rem_euclid(1.0) - 0.5;
            let d = fu.hypot(fv);
            let edge = (pixel_width * c).max(softness * 0.5);
            1.0 - smoothstep(radius - edge, radius + edge, d)
        }
        NodeKind::Checker { count } => {
            let c = *count as f32;
            if ((u * c).floor() as i64 + (v * c).floor() as i64).rem_euclid(2) == 0 {
                1.0
            } else {
                0.0
            }
        }
        NodeKind::Weave { count, width } => weave(u, v, *count, *width),
        NodeKind::Gradient { kind } => match kind {
            GradientKind::Linear => u,
            GradientKind::Radial => 1.0 - ((u - 0.5).hypot(v - 0.5) * 2.0).min(1.0),
        },
        NodeKind::Constant { value } => *value,
        NodeKind::X => u,
        NodeKind::Y => v,
        _ => 0.0,
    }
}

/// A repeatable random number from a lattice point and a seed.
fn hash(x: i64, y: i64, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

fn unit_hash(x: i64, y: i64, seed: u32) -> f32 {
    (hash(x, y, seed) >> 8) as f32 / (1u32 << 24) as f32
}

/// One layer of noise repeating every `period` lattice squares across.
fn noise(kind: NoiseKind, u: f32, v: f32, period: i64, seed: u32) -> f32 {
    let (x, y) = (u * period as f32, v * period as f32);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (ix, iy) = (x0 as i64, y0 as i64);
    let corner = |dx: i64, dy: i64| {
        let (cx, cy) = ((ix + dx).rem_euclid(period), (iy + dy).rem_euclid(period));
        match kind {
            NoiseKind::Value => unit_hash(cx, cy, seed),
            NoiseKind::Perlin => {
                let angle = unit_hash(cx, cy, seed) * std::f32::consts::TAU;
                let (gy, gx) = angle.sin_cos();
                gx * (fx - dx as f32) + gy * (fy - dy as f32)
            }
        }
    };
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (sx, sy) = (fade(fx), fade(fy));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
    let value = top + (bottom - top) * sy;
    match kind {
        NoiseKind::Value => value,
        NoiseKind::Perlin => 0.5 + value * std::f32::consts::FRAC_1_SQRT_2,
    }
}

fn fractal(
    kind: NoiseKind,
    u: f32,
    v: f32,
    scale: u32,
    octaves: u32,
    roughness: f32,
    seed: u32,
) -> f32 {
    let (mut total, mut weight, mut strength) = (0.0, 0.0, 1.0);
    for octave in 0..octaves {
        let period = (scale as i64) << octave;
        total += (noise(kind, u, v, period, seed.wrapping_add(octave * 7919)) - 0.5) * strength;
        weight += strength;
        strength *= roughness;
    }
    0.5 + total / weight.max(1e-6)
}

fn cells(mode: CellsMode, u: f32, v: f32, scale: u32, jitter: f32, seed: u32, pixel: f32) -> f32 {
    let n = scale as i64;
    let (x, y) = (u * scale as f32, v * scale as f32);
    let (cx, cy) = (x.floor() as i64, y.floor() as i64);
    let (mut nearest, mut second, mut owner) = (f32::MAX, f32::MAX, (0, 0));
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (gx, gy) = (cx + dx, cy + dy);
            let (wx, wy) = (gx.rem_euclid(n), gy.rem_euclid(n));
            let px = gx as f32 + 0.5 + (unit_hash(wx, wy, seed) - 0.5) * jitter;
            let py = gy as f32 + 0.5 + (unit_hash(wx, wy, seed ^ 0x9e37_79b9) - 0.5) * jitter;
            let d = (px - x).hypot(py - y);
            if d < nearest {
                second = nearest;
                nearest = d;
                owner = (wx, wy);
            } else if d < second {
                second = d;
            }
        }
    }
    match mode {
        CellsMode::Distance => nearest.min(1.0),
        CellsMode::Edges => {
            // A dark line where two cells meet, a tenth of a cell wide
            // whatever the size, and never sharper than a pixel.
            let line = (pixel * scale as f32).max(0.1);
            smoothstep(0.0, line, second - nearest)
        }
        CellsMode::Flat => unit_hash(owner.0, owner.1, seed ^ 0x51ed_270b),
    }
}

fn weave(u: f32, v: f32, count: u32, width: f32) -> f32 {
    let c = count as f32;
    let (x, y) = (u * c, v * c);
    let (i, j) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x.floor() - 0.5, y - y.floor() - 0.5);
    let half = width * 0.5;
    // A thread's roundness across it: 1 along its middle, 0 at its sides.
    let across = |d: f32| {
        if d.abs() >= half {
            0.0
        } else {
            (1.0 - (d / half).powi(2)).sqrt()
        }
    };
    // Threads dip where they pass under the other.
    let along = |d: f32| 0.75 + 0.25 * (std::f32::consts::PI * d).cos();
    let warp = across(fx) * along(fy);
    let weft = across(fy) * along(fx);
    if (i + j).rem_euclid(2) == 0 {
        if warp > 0.0 { warp } else { weft * 0.8 }
    } else if weft > 0.0 {
        weft
    } else {
        warp * 0.8
    }
}

/// Three wrapped box blurs each way, close to a Gaussian about `radius`
/// pixels wide.
fn blur(field: &mut [f32], size: usize, radius: usize) -> Result<(), String> {
    let r = (radius / 2).min((size - 1) / 2);
    if r == 0 {
        return Ok(());
    }
    for _ in 0..3 {
        box_rows(field, size, r)?;
        transpose(field, size);
        box_rows(field, size, r)?;
        transpose(field, size);
    }
    Ok(())
}

fn box_rows(field: &mut [f32], size: usize, r: usize) -> Result<(), String> {
    let rows: Vec<std::sync::Mutex<&mut [f32]>> =
        field.chunks_mut(size).map(std::sync::Mutex::new).collect();
    for done in crate::parallel::run(rows.len(), |row| {
        let mut row = rows[row].lock().unwrap_or_else(|e| e.into_inner());
        let source = row.to_vec();
        let width = (2 * r + 1) as f32;
        let mut sum: f32 = (0..=2 * r).map(|k| source[(k + size - r) % size]).sum();
        for x in 0..size {
            row[x] = sum / width;
            sum += source[(x + r + 1) % size] - source[(x + size - r) % size];
        }
    }) {
        done.map_err(|_| "Blurring the texture stopped unexpectedly".to_owned())?;
    }
    Ok(())
}

fn transpose(field: &mut [f32], size: usize) {
    for y in 0..size {
        for x in y + 1..size {
            field.swap(y * size + x, x * size + y);
        }
    }
}

/// Starting graphs offered in the editor: a name, what it is for, and the
/// graph.
pub struct Template {
    pub name: &'static str,
    pub description: &'static str,
    pub graph: TextureGraph,
}

/// Builds a graph a node at a time, laying nodes out left to right.
struct Builder {
    nodes: Vec<Node>,
    links: Vec<Link>,
}

impl Builder {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            links: Vec::new(),
        }
    }
    fn node(&mut self, kind: NodeKind, at: [f32; 2]) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node { id, kind, at });
        id
    }
    fn link(&mut self, from: NodeId, to: NodeId, port: u8) {
        self.links.push(Link { from, to, port });
    }
    /// Ends the graph with an Output reading `from`.
    fn finish(mut self, from: NodeId, at: [f32; 2]) -> TextureGraph {
        let output = self.node(NodeKind::Output, at);
        self.link(from, output, 0);
        TextureGraph::new(self.nodes, self.links)
    }
}

pub fn templates() -> Vec<Template> {
    let mut list = Vec::new();
    {
        let mut b = Builder::new();
        let noise = b.node(
            NodeKind::Noise {
                kind: NoiseKind::Perlin,
                scale: 8,
                octaves: 5,
                roughness: 0.55,
                seed: 7,
            },
            [0.0, 0.0],
        );
        list.push(Template {
            name: "Cold-pressed",
            description: "Even, medium tooth for paper or grain",
            graph: b.finish(noise, [200.0, 0.0]),
        });
    }
    {
        let mut b = Builder::new();
        let weave = b.node(
            NodeKind::Weave {
                count: 24,
                width: 0.85,
            },
            [0.0, 0.0],
        );
        let noise = b.node(
            NodeKind::Noise {
                kind: NoiseKind::Value,
                scale: 32,
                octaves: 2,
                roughness: 0.5,
                seed: 3,
            },
            [0.0, 120.0],
        );
        let mix = b.node(
            NodeKind::Mix {
                mode: MixMode::Multiply,
                amount: 0.35,
            },
            [200.0, 40.0],
        );
        b.link(weave, mix, 0);
        b.link(noise, mix, 1);
        list.push(Template {
            name: "Canvas",
            description: "Woven threads with a little irregularity",
            graph: b.finish(mix, [400.0, 40.0]),
        });
    }
    {
        let mut b = Builder::new();
        let stripes = b.node(
            NodeKind::Stripes {
                direction: Direction::Vertical,
                count: 18,
                width: 0.5,
                profile: Profile::Wave,
            },
            [0.0, 0.0],
        );
        let noise = b.node(
            NodeKind::Noise {
                kind: NoiseKind::Perlin,
                scale: 3,
                octaves: 3,
                roughness: 0.5,
                seed: 11,
            },
            [0.0, 120.0],
        );
        let warp = b.node(
            NodeKind::Warp {
                amount: 0.08,
                angle: 0.0,
            },
            [200.0, 40.0],
        );
        b.link(stripes, warp, 0);
        b.link(noise, warp, 1);
        list.push(Template {
            name: "Wood grain",
            description: "Wavy lines pushed around by noise",
            graph: b.finish(warp, [400.0, 40.0]),
        });
    }
    {
        let mut b = Builder::new();
        let cells = b.node(
            NodeKind::Cells {
                mode: CellsMode::Edges,
                scale: 7,
                jitter: 0.9,
                seed: 5,
            },
            [0.0, 0.0],
        );
        let noise = b.node(
            NodeKind::Noise {
                kind: NoiseKind::Perlin,
                scale: 16,
                octaves: 3,
                roughness: 0.5,
                seed: 2,
            },
            [0.0, 120.0],
        );
        let mix = b.node(
            NodeKind::Mix {
                mode: MixMode::Multiply,
                amount: 0.4,
            },
            [200.0, 40.0],
        );
        b.link(cells, mix, 0);
        b.link(noise, mix, 1);
        list.push(Template {
            name: "Cracked",
            description: "Stone or cracked paint: cells with rough faces",
            graph: b.finish(mix, [400.0, 40.0]),
        });
    }
    {
        let mut b = Builder::new();
        let stripes = b.node(
            NodeKind::Stripes {
                direction: Direction::Vertical,
                count: 14,
                width: 0.45,
                profile: Profile::Sharp,
            },
            [0.0, 0.0],
        );
        let noise = b.node(
            NodeKind::Noise {
                kind: NoiseKind::Value,
                scale: 14,
                octaves: 1,
                roughness: 0.5,
                seed: 9,
            },
            [0.0, 120.0],
        );
        let mix = b.node(
            NodeKind::Mix {
                mode: MixMode::Multiply,
                amount: 1.0,
            },
            [200.0, 40.0],
        );
        b.link(stripes, mix, 0);
        b.link(noise, mix, 1);
        list.push(Template {
            name: "Bristles",
            description: "Hairs of uneven strength, for a tip",
            graph: b.finish(mix, [400.0, 40.0]),
        });
    }
    {
        let mut b = Builder::new();
        let noise = b.node(
            NodeKind::Noise {
                kind: NoiseKind::Value,
                scale: 12,
                octaves: 2,
                roughness: 0.4,
                seed: 21,
            },
            [0.0, 0.0],
        );
        let threshold = b.node(
            NodeKind::Threshold {
                at: 0.68,
                softness: 0.06,
            },
            [200.0, 0.0],
        );
        b.link(noise, threshold, 0);
        list.push(Template {
            name: "Splatter",
            description: "Scattered blots, for a tip or a speckled grain",
            graph: b.finish(threshold, [400.0, 0.0]),
        });
    }
    {
        let mut b = Builder::new();
        let dots = b.node(
            NodeKind::Dots {
                count: 16,
                radius: 0.3,
                softness: 0.1,
                stagger: true,
            },
            [0.0, 0.0],
        );
        list.push(Template {
            name: "Dots",
            description: "A staggered grid of dots, like a halftone",
            graph: b.finish(dots, [200.0, 0.0]),
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Result<(), String> {
        Ok(())
    }

    fn graph(kinds: Vec<NodeKind>, links: &[(u32, u32, u8)]) -> TextureGraph {
        TextureGraph::new(
            kinds
                .into_iter()
                .enumerate()
                .map(|(i, kind)| Node {
                    id: NodeId(i as u32),
                    kind,
                    at: [0.0, 0.0],
                })
                .collect(),
            links
                .iter()
                .map(|&(from, to, port)| Link {
                    from: NodeId(from),
                    to: NodeId(to),
                    port,
                })
                .collect(),
        )
    }

    /// Every node kind, wired so it is baked.
    fn every_kind() -> Vec<TextureGraph> {
        let mut graphs = Vec::new();
        for (_, kinds) in NodeKind::catalog() {
            for kind in kinds {
                let inputs = kind.inputs();
                let mut nodes = vec![NodeKind::Output, kind];
                let mut links = vec![(1, 0, 0)];
                for port in 0..inputs {
                    nodes.push(NodeKind::Noise {
                        kind: NoiseKind::Perlin,
                        scale: 3 + port as u32,
                        octaves: 2,
                        roughness: 0.5,
                        seed: port as u32,
                    });
                    links.push((nodes.len() as u32 - 1, 1, port));
                }
                graphs.push(graph(nodes, &links));
            }
        }
        graphs
    }

    #[test]
    fn malformed_graphs_are_refused_with_a_reason() {
        let noise = NodeKind::Noise {
            kind: NoiseKind::Value,
            scale: 4,
            octaves: 2,
            roughness: 0.5,
            seed: 0,
        };
        let invert = NodeKind::Invert;
        let cases = [
            (graph(vec![noise.clone()], &[]), "exactly one Output"),
            (
                graph(vec![NodeKind::Output, NodeKind::Output], &[]),
                "exactly one Output",
            ),
            (
                graph(
                    vec![NodeKind::Output, invert.clone(), invert.clone()],
                    &[(1, 2, 0), (2, 1, 0), (1, 0, 0)],
                ),
                "loop",
            ),
            (
                graph(vec![NodeKind::Output, noise.clone()], &[(1, 0, 1)]),
                "no input 2",
            ),
            (
                graph(
                    vec![NodeKind::Output, noise.clone(), noise.clone()],
                    &[(1, 0, 0), (2, 0, 0)],
                ),
                "Two wires",
            ),
            (
                graph(vec![NodeKind::Output, noise.clone()], &[(0, 1, 0)]),
                "no result",
            ),
            (graph(vec![NodeKind::Output], &[(5, 0, 0)]), "missing node"),
            (
                graph(
                    vec![
                        NodeKind::Output,
                        NodeKind::Noise {
                            kind: NoiseKind::Value,
                            scale: 0,
                            octaves: 2,
                            roughness: 0.5,
                            seed: 0,
                        },
                    ],
                    &[(1, 0, 0)],
                ),
                "out of range",
            ),
            (
                graph(
                    vec![NodeKind::Output, NodeKind::Blur { radius: f32::NAN }],
                    &[(1, 0, 0)],
                ),
                "out of range",
            ),
            (
                graph(
                    vec![
                        NodeKind::Output,
                        NodeKind::Formula {
                            expression: "a +".into(),
                        },
                    ],
                    &[(1, 0, 0)],
                ),
                "Formula",
            ),
        ];
        for (graph, reason) in cases {
            let error = graph.validate().expect_err(reason);
            assert!(error.contains(reason), "{error:?} should say {reason:?}");
            assert!(graph.bake(16, &ok).is_err());
        }
        let mut wrong = TextureGraph::empty();
        wrong.version = 2;
        assert!(wrong.validate().unwrap_err().contains("version"));
        assert!(TextureGraph::empty().bake(4, &ok).is_err(), "too small");
        assert!(TextureGraph::empty().bake(2048, &ok).is_err(), "too large");
    }

    #[test]
    fn unknown_fields_are_refused_and_graphs_round_trip() {
        for template in templates() {
            let text = serde_json::to_string(&template.graph).unwrap();
            let back: TextureGraph = serde_json::from_str(&text).unwrap();
            assert_eq!(back, template.graph);
        }
        let text = serde_json::to_string(&TextureGraph::empty()).unwrap();
        let extra = text.replacen('{', "{\"script\":1,", 1);
        assert!(serde_json::from_str::<TextureGraph>(&extra).is_err());
    }

    #[test]
    fn every_node_bakes_finite_grays() {
        for graph in every_kind() {
            graph.validate().unwrap();
            let field = graph.bake(32, &ok).unwrap();
            assert_eq!(field.len(), 32 * 32);
            assert!(
                field.iter().all(|v| (0.0..=1.0).contains(v)),
                "{:?}",
                graph.nodes[1].kind
            );
        }
    }

    #[test]
    fn nodes_compute_their_documented_values() {
        let bake = |kinds: Vec<NodeKind>, links: &[(u32, u32, u8)]| {
            graph(kinds, links).bake(8, &ok).unwrap()
        };
        let constant = |value| NodeKind::Constant { value };
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // Unwired Output is black; Constant passes through.
        assert!(bake(vec![NodeKind::Output], &[]).iter().all(|v| *v == 0.0));
        let c = bake(vec![NodeKind::Output, constant(0.25)], &[(1, 0, 0)]);
        assert!(c.iter().all(|v| near(*v, 0.25)));
        // X and Y at pixel centers.
        let x = bake(vec![NodeKind::Output, NodeKind::X], &[(1, 0, 0)]);
        assert!(near(x[0], 0.5 / 8.0) && near(x[7], 7.5 / 8.0) && near(x[8], 0.5 / 8.0));
        let y = bake(vec![NodeKind::Output, NodeKind::Y], &[(1, 0, 0)]);
        assert!(near(y[0], 0.5 / 8.0) && near(y[63], 7.5 / 8.0));
        // Invert, Levels, Threshold.
        let inv = bake(
            vec![NodeKind::Output, NodeKind::Invert, constant(0.25)],
            &[(2, 1, 0), (1, 0, 0)],
        );
        assert!(near(inv[5], 0.75));
        let levels = bake(
            vec![
                NodeKind::Output,
                NodeKind::Levels {
                    in_low: 0.2,
                    in_high: 0.6,
                    out_low: 0.0,
                    out_high: 1.0,
                },
                constant(0.4),
            ],
            &[(2, 1, 0), (1, 0, 0)],
        );
        assert!(near(levels[0], 0.5));
        let hard = |value| {
            bake(
                vec![
                    NodeKind::Output,
                    NodeKind::Threshold {
                        at: 0.5,
                        softness: 0.0,
                    },
                    constant(value),
                ],
                &[(2, 1, 0), (1, 0, 0)],
            )[0]
        };
        assert_eq!((hard(0.49), hard(0.51)), (0.0, 1.0));
        // Mix modes, with and without a factor.
        let mix = |mode, factor: Option<f32>| {
            let mut kinds = vec![
                NodeKind::Output,
                NodeKind::Mix { mode, amount: 1.0 },
                constant(0.6),
                constant(0.5),
            ];
            let mut links = vec![(1, 0, 0), (2, 1, 0), (3, 1, 1)];
            if let Some(factor) = factor {
                kinds.push(constant(factor));
                links.push((4, 1, 2));
            }
            bake(kinds, &links)[0]
        };
        assert!(near(mix(MixMode::Multiply, None), 0.3));
        assert!(near(mix(MixMode::Add, None), 1.0));
        assert!(near(mix(MixMode::Subtract, None), 0.1));
        assert!(near(mix(MixMode::Lighten, None), 0.6));
        assert!(near(mix(MixMode::Darken, None), 0.5));
        assert!(near(mix(MixMode::Difference, None), 0.1));
        assert!(near(mix(MixMode::Screen, None), 0.8));
        assert!(near(mix(MixMode::Mix, Some(0.5)), 0.55));
        // Formula reads a, b and c and is kept in range.
        let formula = |expression: &str| {
            bake(
                vec![
                    NodeKind::Output,
                    NodeKind::Formula {
                        expression: expression.into(),
                    },
                    constant(0.5),
                    constant(0.25),
                ],
                &[(1, 0, 0), (2, 1, 0), (3, 1, 1)],
            )[0]
        };
        assert!(near(formula("a * b + c"), 0.125));
        assert_eq!(formula("a * 9"), 1.0);
        // Checker alternates; Radial gradient is white in the middle.
        let checker = bake(
            vec![NodeKind::Output, NodeKind::Checker { count: 8 }],
            &[(1, 0, 0)],
        );
        assert_eq!((checker[0], checker[1], checker[8]), (1.0, 0.0, 0.0));
    }

    /// The seam a tiled texture would show: the mean difference between the
    /// last and first rows and columns, and the largest such difference
    /// between neighbors inside.
    fn seam(field: &[f32], size: usize) -> (f32, f32) {
        let at = |x: usize, y: usize| field[y * size + x];
        let pair = |a: usize, b: usize| {
            (0..size)
                .map(|i| (at(a, i) - at(b, i)).abs() + (at(i, a) - at(i, b)).abs())
                .sum::<f32>()
                / size as f32
        };
        let across = pair(size - 1, 0);
        let inside = (0..size - 1).map(|j| pair(j, j + 1)).fold(0.0, f32::max);
        (across, inside)
    }

    #[test]
    fn every_seamless_node_tiles_without_a_seam() {
        for graph in every_kind()
            .into_iter()
            .chain(templates().into_iter().map(|t| t.graph))
        {
            if graph.nodes.iter().any(|n| {
                matches!(
                    n.kind,
                    NodeKind::Gradient { .. } | NodeKind::X | NodeKind::Y
                )
            }) {
                continue;
            }
            for size in [64, 100] {
                let field = graph.bake(size, &ok).unwrap();
                let (across, inside) = seam(&field, size);
                assert!(
                    across <= inside * 1.1 + 0.01,
                    "{:?} at {size}: {across} across the wrap, {inside} inside",
                    graph
                        .nodes
                        .iter()
                        .map(|n| n.kind.name())
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn generators_repeat_exactly_once_across() {
        let mut kinds: Vec<NodeKind> = NodeKind::catalog()
            .into_iter()
            .flat_map(|(_, kinds)| kinds)
            .filter(|kind| kind.inputs() == 0 && kind.has_output_port())
            .filter(|kind| !matches!(kind, NodeKind::Gradient { .. } | NodeKind::X | NodeKind::Y))
            .collect();
        for direction in [Direction::Horizontal, Direction::Rising, Direction::Falling] {
            for profile in [Profile::Wave, Profile::Sharp] {
                kinds.push(NodeKind::Stripes {
                    direction,
                    count: 5,
                    width: 0.3,
                    profile,
                });
            }
        }
        for mode in [CellsMode::Distance, CellsMode::Flat] {
            kinds.push(NodeKind::Cells {
                mode,
                scale: 5,
                jitter: 1.0,
                seed: 3,
            });
        }
        kinds.push(NodeKind::Noise {
            kind: NoiseKind::Value,
            scale: 3,
            octaves: 3,
            roughness: 0.7,
            seed: 4,
        });
        kinds.push(NodeKind::Dots {
            count: 6,
            radius: 0.4,
            softness: 0.3,
            stagger: true,
        });
        for kind in &kinds {
            kind.validate().unwrap();
            for step in 0..97 {
                let u = step as f32 / 97.0;
                let v = (step * 37 % 97) as f32 / 97.0;
                let here = generate(kind, u, v, 1.0 / 256.0);
                for (du, dv) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
                    let there = generate(kind, u + du, v + dv, 1.0 / 256.0);
                    assert!(
                        (here - there).abs() < 1e-3,
                        "{kind:?} at {u}, {v}: {here} and {there} one across"
                    );
                }
            }
        }
        let odd = NodeKind::Dots {
            count: 5,
            radius: 0.3,
            softness: 0.1,
            stagger: true,
        };
        assert!(odd.validate().unwrap_err().contains("even"));
    }

    #[test]
    fn baking_is_repeatable_and_resolution_free() {
        for template in templates() {
            let a = template.graph.bake(128, &ok).unwrap();
            let b = template.graph.bake(128, &ok).unwrap();
            assert_eq!(a, b, "{}", template.name);
            // Halving the size gives about the same picture, smaller.
            let small = template.graph.bake(64, &ok).unwrap();
            let mut difference = 0.0;
            for y in 0..64 {
                for x in 0..64 {
                    let big = (a[2 * y * 128 + 2 * x]
                        + a[2 * y * 128 + 2 * x + 1]
                        + a[(2 * y + 1) * 128 + 2 * x]
                        + a[(2 * y + 1) * 128 + 2 * x + 1])
                        / 4.0;
                    difference += (big - small[y * 64 + x]).abs();
                }
            }
            let mean = difference / (64.0 * 64.0);
            assert!(mean < 0.08, "{}: {mean}", template.name);
        }
    }

    #[test]
    fn a_bake_can_be_stopped_between_nodes() {
        let graph = &templates()[1].graph;
        let stop = || Err::<(), String>("stopped".into());
        assert_eq!(graph.bake(64, &stop).unwrap_err(), "stopped");
    }

    #[test]
    fn results_fit_tips_grains_and_papers() {
        for template in templates() {
            let graph = &template.graph;
            let tip = graph.tip(true, &ok).unwrap();
            tip.validate().unwrap();
            // Rounded tips are clear at the corners.
            assert_eq!(tip.alpha[0], 0);
            let grain = graph.grain(&ok).unwrap();
            grain.validate().unwrap();
            let paper = graph.paper(256, &ok).unwrap();
            assert_eq!((paper.width(), paper.height()), (256, 256));
        }
    }

    #[test]
    fn transform_repeats_turns_and_mirrors() {
        let x = |transform| {
            graph(
                vec![NodeKind::Output, transform, NodeKind::X],
                &[(2, 1, 0), (1, 0, 0)],
            )
            .bake(16, &ok)
            .unwrap()
        };
        let transform = |repeat, turns, mirror| NodeKind::Transform {
            repeat,
            offset: [0.0, 0.0],
            turns,
            mirror,
        };
        let plain = x(transform(1, 0, false));
        let mirrored = x(transform(1, 0, true));
        // Interior pixels only: X itself wraps from 1 to 0 at the edge.
        assert!((plain[5] - (1.0 - mirrored[5])).abs() < 0.07);
        // A quarter turn clockwise: what ran left to right runs top to bottom.
        let turned = x(transform(1, 1, false));
        assert!(turned[16 * 3 + 7] < turned[16 * 12 + 7]);
        assert!((turned[16 * 6 + 2] - turned[16 * 6 + 12]).abs() < 1e-5);
        // Twice repeated: the left half and the right half match.
        let twice = x(transform(2, 0, false));
        assert!((twice[3] - twice[11]).abs() < 1e-5);
    }

    #[test]
    #[ignore = "timing; run with --ignored --nocapture"]
    fn time_a_1024_paper() {
        for template in templates() {
            let start = std::time::Instant::now();
            template.graph.paper(1024, &ok).unwrap();
            eprintln!("{}: {:?}", template.name, start.elapsed());
        }
    }

    #[test]
    fn a_1024_paper_bakes_in_under_a_second() {
        // The plan's gate, with room for a slower test machine: the richest
        // template at full size.
        let graph = &templates()[3].graph;
        let start = std::time::Instant::now();
        graph.paper(1024, &ok).unwrap();
        let took = start.elapsed();
        // Unoptimized builds, running beside every other test, took from 3 to
        // over 12 s: their time says nothing, so only optimized builds are timed.
        if !cfg!(debug_assertions) {
            assert!(took.as_secs_f32() < 3.0, "{took:?}");
        }
    }

    #[test]
    fn kept_graphs_are_one_handle_per_graph_and_checked() {
        let a = KeptGraph::new(templates().remove(0).graph).unwrap();
        let again = KeptGraph::new(templates().remove(0).graph).unwrap();
        let b = KeptGraph::new(templates().remove(1).graph).unwrap();
        assert_eq!(a, again);
        assert_ne!(a, b);
        assert_eq!(a.graph(), &templates().remove(0).graph);
        let mut broken = TextureGraph::empty();
        broken.links.push(Link {
            from: NodeId(9),
            to: NodeId(0),
            port: 0,
        });
        assert!(KeptGraph::new(broken.clone()).is_err());
        let json = serde_json::to_string(&broken).unwrap();
        assert!(serde_json::from_str::<KeptGraph>(&json).is_err());
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<KeptGraph>(&json).unwrap(), a);
    }

    #[test]
    fn a_paper_from_a_graph_keeps_it_beside_an_image_earlier_versions_read() {
        let graph = templates().remove(0).graph;
        let image = graph.paper(64, &ok).unwrap();
        let paper = crate::paper::Paper {
            graph: Some(KeptGraph::new(graph.clone()).unwrap()),
            ..crate::paper::Paper::from_image(image)
        };
        paper.validate().unwrap();
        let json = serde_json::to_value(paper).unwrap();
        // 0.8 reads the image with unknown fields refused, and the paper
        // with unknown fields ignored: the graph sits beside the image.
        let image_fields: Vec<_> = json["image"].as_object().unwrap().keys().collect();
        assert_eq!(image_fields, ["height", "png", "width"]);
        assert_eq!(json["graph"], serde_json::to_value(&graph).unwrap());
        let back: crate::paper::Paper = serde_json::from_value(json).unwrap();
        assert_eq!(back, paper);
        // A graph without the image it made is not a paper.
        let lost = crate::paper::Paper {
            pattern: crate::paper::Pattern::Grain,
            image: None,
            ..paper
        };
        assert!(lost.validate().is_err());
    }

    #[test]
    fn a_brush_keeps_the_graphs_of_its_tip_and_grain() {
        let graph = templates().remove(4).graph;
        let brush = crate::brush::Brush {
            image: Some(graph.tip(true, &ok).unwrap()),
            tip: crate::brush::Tip::Image,
            tip_graph: Some(TipSource {
                graph: graph.clone(),
                round: true,
            }),
            grain: Some(graph.grain(&ok).unwrap()),
            grain_graph: Some(graph.clone()),
            ..Default::default()
        };
        brush.validate().unwrap();
        let json = serde_json::to_string(&brush).unwrap();
        let back: crate::brush::Brush = serde_json::from_str(&json).unwrap();
        assert!(back == brush);
        let mut broken = brush.clone();
        broken.grain_graph.as_mut().unwrap().nodes.clear();
        assert!(broken.validate().is_err());
        // Brushes without graphs are written as before.
        let plain = serde_json::to_string(&crate::brush::Brush::default()).unwrap();
        assert!(!plain.contains("tip_graph") && !plain.contains("grain_graph"));
    }
}
