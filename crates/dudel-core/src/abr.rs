//! Photoshop brush files (`.abr`): each brush's tip and, where the file
//! keeps them, its name, diameter, spacing, angle, roundness and hardness,
//! and how pen pressure and chance change each dab.
//!
//! Two layouts exist. Versions 1 and 2 (Photoshop 6 and older) list the
//! brushes one after another, each a computed round brush or a sampled
//! tip. Versions 6 and later keep the sampled tips in an `8BIM samp`
//! section and the brushes themselves, with their settings, in an
//! `8BIM desc` action descriptor that names each tip by its id. Settings
//! Dudel has no match for (`left_out`) are named for the import review.
//!
//! The descriptor's keys come from other readers of these files, not from a
//! published specification, so a missing or odd one only leaves its setting
//! out.
use crate::brush::{AngleSource, Blend, Brush, Tip, TipImage};
use crate::brush_graph::{BrushGraph, Builder, NodeId, NodeKind};
use crate::dynamics::{Curve, Dynamics, Effector, Input, MinimumMode};

/// Larger tips than Photoshop allows are refused as damaged.
const MAX_SIDE: usize = 5000;
/// At most as many brushes as a Dudel library holds.
pub const MAX_BRUSHES: usize = 512;
/// Dudel tips are at most this wide and high.
const TIP_SIDE: u32 = 128;

/// One brush read from the file, before it becomes a Dudel brush.
#[derive(Clone, Default, PartialEq)]
pub struct AbrBrush {
    pub name: Option<String>,
    /// The tip, scaled to fit Dudel; None for a computed round brush.
    pub tip: Option<TipImage>,
    /// Diameter in pixels.
    pub diameter: Option<f32>,
    /// Spacing as a fraction of the diameter.
    pub spacing: Option<f32>,
    /// 0 soft to 1 hard, for round brushes.
    pub hardness: Option<f32>,
    /// Degrees, counterclockwise as in Photoshop.
    pub angle: Option<f32>,
    /// 0 to 1, how round the tip is.
    pub roundness: Option<f32>,
    /// The tip is mirrored left to right, or top to bottom.
    pub flip: [bool; 2],
    /// How dabs vary; None where the file does not say.
    pub tip_dynamics: Option<TipDynamics>,
    pub scatter: Option<Variation>,
    pub paint: Option<PaintDynamics>,
    pub color: Option<ColorDynamics>,
    /// Settings the brush uses that Dudel has no match for.
    pub left_out: Vec<&'static str>,
    /// Settings that come over, but not exactly.
    pub changed: Vec<&'static str>,
}

/// One setting's variation from dab to dab.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Variation {
    pub control: Control,
    /// The least the control and the jitter bring it to, 0 to 1.
    pub minimum: f32,
    /// How much of it is random: 0 to 1, or as much as 10 for scatter.
    pub jitter: f32,
}

/// What drives a variation, among those Dudel can follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Control {
    #[default]
    Off,
    Pressure,
    Tilt,
    Direction,
    Rotation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TipDynamics {
    pub size: Variation,
    pub angle: Variation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintDynamics {
    pub opacity: Variation,
    pub flow: Variation,
}

/// Jitters from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColorDynamics {
    /// Main color toward the secondary color.
    pub mix: Variation,
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
}

/// Dudel brushes from a file, and what did not come over as it was.
pub struct Imported {
    pub brushes: Vec<Brush>,
    /// Each setting left out, and how many brushes use it.
    pub left_out: Vec<(&'static str, usize)>,
    /// Each setting brought over differently, and in how many brushes.
    pub changed: Vec<(&'static str, usize)>,
}

/// Read an `.abr` file's brushes, in the file's order.
pub fn read(bytes: &[u8]) -> Result<Vec<AbrBrush>, String> {
    let mut r = Reader::new(bytes);
    let version = r.u16()?;
    match version {
        1 | 2 => read_v12(&mut r, version),
        6..=10 => read_v6(&mut r),
        _ => Err(format!(
            "This is not a Photoshop brush file Dudel can read (version {version})"
        )),
    }
}

/// Dudel brushes from an `.abr` file; `stem` names brushes the file leaves
/// unnamed.
pub fn brushes(bytes: &[u8], stem: &str) -> Result<Imported, String> {
    let found = read(bytes)?;
    if found.is_empty() {
        return Err("The brush file holds no brushes Dudel can use".into());
    }
    let stem = stem.trim();
    let stem = if stem.is_empty() {
        "Photoshop brush"
    } else {
        stem
    };
    let count = |of: fn(&AbrBrush) -> &Vec<&'static str>| {
        let mut counts: Vec<(&'static str, usize)> = Vec::new();
        for what in found.iter().flat_map(of) {
            match counts.iter_mut().find(|(known, _)| known == what) {
                Some((_, n)) => *n += 1,
                None => counts.push((what, 1)),
            }
        }
        counts
    };
    Ok(Imported {
        left_out: count(|b| &b.left_out),
        changed: count(|b| &b.changed),
        brushes: found
            .into_iter()
            .enumerate()
            .map(|(n, abr)| to_brush(abr, &format!("{stem} {}", n + 1)))
            .collect(),
    })
}

fn to_brush(abr: AbrBrush, fallback: &str) -> Brush {
    let name: String = abr
        .name
        .as_deref()
        .map(|n| n.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| fallback.to_owned());
    let name = name.chars().take(60).collect();
    let sampled = abr.tip.is_some();
    let natural = abr
        .tip
        .as_ref()
        .map_or(30.0, |t| t.width.max(t.height) as f32);
    let mut brush = Brush {
        name,
        tags: "photoshop".into(),
        size: abr.diameter.unwrap_or(natural).clamp(1.0, 300.0),
        opacity: 1.0,
        flow: 1.0,
        spacing: abr.spacing.unwrap_or(0.25).clamp(0.02, 1.0),
        hardness: if sampled {
            1.0
        } else {
            abr.hardness.unwrap_or(1.0).clamp(0.0, 1.0)
        },
        // Dudel's angles turn clockwise.
        angle: -abr.angle.unwrap_or(0.0).clamp(-180.0, 180.0),
        aspect: abr.roundness.unwrap_or(1.0).clamp(0.05, 1.0),
        blend: Blend::Paint,
        ..Brush::default()
    };
    vary(&mut brush, &abr);
    if let Some(mut tip) = abr.tip {
        for row in tip.alpha.chunks_exact_mut(tip.width) {
            if abr.flip[0] {
                row.reverse();
            }
        }
        if abr.flip[1] {
            // Turned half around, then each row back again.
            tip.alpha.reverse();
            for row in tip.alpha.chunks_exact_mut(tip.width) {
                row.reverse();
            }
        }
        brush.tip = Tip::Image;
        brush.image = Some(tip);
    }
    brush
}

/// Set how the brush's dabs vary. Plain brush settings hold what they can;
/// a brush graph holds the rest: color, barrel rotation, scatter by
/// pressure, and several jitters at once, which as plain settings would all
/// follow the same random value.
fn vary(brush: &mut Brush, abr: &AbrBrush) {
    if let Some(tip) = &abr.tip_dynamics {
        brush.pressure_size = tip.size.only_pressure();
        brush.dynamics.size = tip.size.setting();
        brush.angle_source = match tip.angle.control {
            Control::Direction => AngleSource::Direction,
            Control::Tilt => AngleSource::Tilt,
            _ => AngleSource::Fixed,
        };
        // Photoshop's 100% is a whole turn, half of it either way.
        brush.angle_jitter = tip.angle.jitter * 180.0;
    }
    if let Some(paint) = &abr.paint {
        brush.pressure_opacity = paint.opacity.only_pressure();
        brush.dynamics.opacity = paint.opacity.setting();
        brush.dynamics.flow = paint.flow.dynamics();
    }
    if let Some(scatter) = &abr.scatter {
        brush.scatter = scatter.jitter.clamp(0.0, 2.0);
    }

    let mut b = Builder::default();
    let random = |d: &Option<Dynamics>| {
        d.as_ref()
            .is_some_and(|d| d.inputs.iter().any(|e| e.input == Input::Random))
    };
    let dynamics = [
        (&brush.dynamics.size, NodeKind::SizeOutput),
        (&brush.dynamics.opacity, NodeKind::OpacityOutput),
        (&brush.dynamics.flow, NodeKind::FlowOutput),
    ];
    let jitters = dynamics.iter().filter(|(d, _)| random(d)).count();
    if jitters + usize::from(brush.scatter > 0.0) > 1 {
        for (seed, (d, output)) in (1..).zip(dynamics) {
            if let Some(d) = d.as_ref().filter(|_| random(d)) {
                let value = jittered(&mut b, d, seed);
                b.output(value, output);
            }
        }
    }
    if let Some(scatter) = abr.scatter.filter(|s| s.control == Control::Pressure) {
        // The same even spread as the plain setting, times the pressure.
        let random = b.node(NodeKind::Random { seed: 4 });
        let spread = b.node(NodeKind::Formula {
            expression: "sqrt(a)".into(),
        });
        b.link(random, spread, 0);
        let reach = b.range(spread, 0.0, brush.scatter / 2.0);
        let pressure = Variation {
            jitter: 0.0,
            ..scatter
        };
        if let Some(pressure) = pressure.dynamics() {
            let pressure = b.dynamics(&pressure);
            let amount = b.combine(NodeKind::Multiply, reach, pressure);
            b.output(amount, NodeKind::ScatterOutput);
        }
    }
    if let Some(angle) = abr
        .tip_dynamics
        .map(|t| t.angle)
        .filter(|a| a.control == Control::Rotation)
    {
        // Rotation's 0.5 is no turn. A pen without barrel rotation leaves
        // only the jitter.
        let twist = b.node(NodeKind::Twist);
        let start = b.node(NodeKind::Constant {
            value: 0.5 - angle.jitter / 2.0,
        });
        let mut turn = b.combine(NodeKind::Add, twist, start);
        if angle.jitter > 0.0 {
            let random = b.node(NodeKind::Random { seed: 5 });
            let jitter = b.range(random, 0.0, angle.jitter);
            turn = b.combine(NodeKind::Add, turn, jitter);
        }
        let around = b.node(NodeKind::Formula {
            expression: "fract(a)".into(),
        });
        b.link(turn, around, 0);
        b.output(around, NodeKind::RotationOutput { degrees: 180.0 });
    }
    if let Some(color) = &abr.color {
        if let Some(main) = color.mix.dynamics() {
            // How much of the main color stays.
            let main = jittered(&mut b, &main, 6);
            let mix = b.node(NodeKind::Invert);
            b.link(main, mix, 0);
            b.output(mix, NodeKind::ColorMixOutput);
        }
        if color.hue > 0.0 {
            let random = b.node(NodeKind::Random { seed: 7 });
            b.output(
                random,
                NodeKind::HueOutput {
                    degrees: color.hue * 180.0,
                },
            );
        }
        for (seed, jitter, output) in [
            (8, color.saturation, NodeKind::SaturationOutput),
            (9, color.brightness, NodeKind::BrightnessOutput),
        ] {
            if jitter > 0.0 {
                let random = b.node(NodeKind::Random { seed });
                let share = b.range(random, 1.0 - jitter, 1.0);
                b.output(share, output);
            }
        }
    }
    if !b.nodes.is_empty() {
        let graph = BrushGraph::new(b.nodes, b.links);
        brush.graph_layout = crate::brush_graph::auto_layout(&graph);
        brush.graph = Some(graph);
    }
}

/// Nodes for `dynamics` whose random value is stream `seed`, its own.
fn jittered(b: &mut Builder, dynamics: &Dynamics, seed: u32) -> NodeId {
    let first = b.nodes.len();
    let value = b.dynamics(dynamics);
    for node in &mut b.nodes[first..] {
        if let NodeKind::Random { seed: stream } = &mut node.kind {
            *stream = seed;
        }
    }
    value
}

impl Variation {
    /// Just what Dudel's pressure toggles do.
    fn only_pressure(&self) -> bool {
        self.control == Control::Pressure && self.minimum == 0.0 && self.jitter == 0.0
    }
    /// The same as a brush setting's dynamics: pressure and chance
    /// multiplied, over the minimum. None when a toggle does it or nothing
    /// varies.
    fn setting(&self) -> Option<Dynamics> {
        if self.only_pressure() {
            None
        } else {
            self.dynamics()
        }
    }
    fn dynamics(&self) -> Option<Dynamics> {
        let mut inputs = Vec::new();
        if self.control == Control::Pressure {
            inputs.push(Effector {
                input: Input::Pressure,
                curve: Curve::default(),
            });
        }
        if self.jitter > 0.0 {
            inputs.push(Effector {
                input: Input::Random,
                curve: Curve {
                    points: vec![[0.0, 1.0 - self.jitter.min(1.0)], [1.0, 1.0]],
                },
            });
        }
        (!inputs.is_empty()).then_some(Dynamics {
            minimum: self.minimum,
            minimum_mode: MinimumMode::Remap,
            inputs,
        })
    }
}

fn read_v12(r: &mut Reader, version: u16) -> Result<Vec<AbrBrush>, String> {
    let count = usize::from(r.u16()?);
    let mut out = Vec::new();
    for _ in 0..count {
        let kind = r.u16()?;
        let size = r.u32()? as usize;
        let next = r.pos.checked_add(size).ok_or_else(damaged)?;
        if next > r.bytes.len() {
            return Err(damaged());
        }
        match kind {
            // Computed: a round brush described by numbers.
            1 => {
                r.skip(4)?;
                let spacing = r.u16()?;
                let diameter = r.u16()?;
                let roundness = r.u16()?;
                let angle = r.i16()?;
                let hardness = r.u16()?;
                out.push(AbrBrush {
                    diameter: Some(f32::from(diameter)),
                    spacing: (spacing > 0).then(|| f32::from(spacing) / 100.0),
                    roundness: Some(f32::from(roundness) / 100.0),
                    angle: Some(f32::from(angle)),
                    hardness: Some(f32::from(hardness) / 100.0),
                    ..AbrBrush::default()
                });
            }
            2 => {
                r.skip(4)?;
                let spacing = r.u16()?;
                let name = if version == 2 {
                    Some(r.unicode()?)
                } else {
                    None
                };
                r.skip(1 + 8)?;
                if let Some(tip) = read_tip(r)? {
                    out.push(AbrBrush {
                        name,
                        tip: Some(tip),
                        spacing: (spacing > 0).then(|| f32::from(spacing) / 100.0),
                        ..AbrBrush::default()
                    });
                }
            }
            _ => {}
        }
        if out.len() == MAX_BRUSHES {
            break;
        }
        r.pos = next;
    }
    Ok(out)
}

fn read_v6(r: &mut Reader) -> Result<Vec<AbrBrush>, String> {
    let subversion = r.u16()?;
    if !matches!(subversion, 1 | 2) {
        return Err(format!(
            "This Photoshop brush file uses a layout Dudel cannot read yet ({subversion})"
        ));
    }
    let (mut samp, mut desc) = (None, None);
    while r.left() >= 12 {
        if r.take(4)? != b"8BIM" {
            break;
        }
        let key: [u8; 4] = r.take(4)?.try_into().unwrap();
        let size = r.u32()? as usize;
        let start = r.pos;
        let end = start.checked_add(size).ok_or_else(damaged)?;
        if end > r.bytes.len() {
            return Err(damaged());
        }
        match &key {
            b"samp" => samp = Some((start, end)),
            b"desc" => desc = Some((start, end)),
            _ => {}
        }
        r.pos = end;
    }
    let Some((start, end)) = samp else {
        return Err("The brush file holds no brush tips".into());
    };
    // Tips by id, in the file's order.
    let mut tips: Vec<(String, Option<TipImage>)> = Vec::new();
    let mut s = Reader::new(&r.bytes[..end]);
    s.pos = start;
    while s.pos + 4 <= end && tips.len() < MAX_BRUSHES {
        let size = s.u32()? as usize;
        let next = s.pos.checked_add((size + 3) & !3).ok_or_else(damaged)?;
        let id_len = usize::from(s.u8()?);
        let id = String::from_utf8_lossy(s.take(id_len)?).into_owned();
        s.skip(if subversion == 1 { 10 } else { 264 })?;
        let tip = read_tip(&mut s)?;
        tips.push((id, tip));
        s.pos = next.min(end);
    }
    let listed = desc
        .and_then(|(start, end)| {
            let mut d = Reader::new(&r.bytes[..end]);
            d.pos = start;
            d.u32().ok()?;
            descriptor(&mut d, 0).ok()
        })
        .map(|top| listed_brushes(&top))
        .unwrap_or_default();
    let mut used = vec![false; tips.len()];
    let mut out = Vec::new();
    for (name, settings, id) in listed {
        let tip = match &id {
            Some(id) => {
                let Some(n) = tips.iter().position(|(t, _)| t == id) else {
                    continue;
                };
                used[n] = true;
                match &tips[n].1 {
                    Some(tip) => Some(tip.clone()),
                    None => continue,
                }
            }
            None => None,
        };
        out.push(AbrBrush {
            name,
            tip,
            ..settings
        });
        if out.len() == MAX_BRUSHES {
            return Ok(out);
        }
    }
    // Tips no listed brush uses still come in, as plain brushes.
    for ((_, tip), used) in tips.into_iter().zip(used) {
        if let (Some(tip), false) = (tip, used) {
            if out.len() == MAX_BRUSHES {
                break;
            }
            out.push(AbrBrush {
                tip: Some(tip),
                ..AbrBrush::default()
            });
        }
    }
    Ok(out)
}

/// Each brush the descriptor lists: its name, settings and tip id (None
/// for a computed round brush).
fn listed_brushes(top: &[(String, Value)]) -> Vec<(Option<String>, AbrBrush, Option<String>)> {
    let Some(Value::List(list)) = find(top, "Brsh") else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let Value::Desc(item) = item else {
                return None;
            };
            let name = match find(item, "Nm  ") {
                Some(Value::Text(name)) => Some(name.clone()),
                _ => None,
            };
            let Some(Value::Desc(tip)) = find(item, "Brsh") else {
                return None;
            };
            let number = |key: &str| number(tip, key);
            let id = match find(tip, "sampledData") {
                Some(Value::Text(id)) => Some(id.clone()),
                _ => None,
            };
            let mut settings = AbrBrush {
                diameter: number("Dmtr").filter(|v| *v > 0.0),
                spacing: number("Spcn").filter(|v| *v > 0.0).map(|v| v / 100.0),
                hardness: number("Hrdn").map(|v| v / 100.0),
                angle: number("Angl"),
                roundness: number("Rndn").map(|v| v / 100.0),
                flip: ["flipX", "flipY"].map(|key| flag(tip, key) == Some(true)),
                ..AbrBrush::default()
            };
            read_dynamics(item, &mut settings);
            Some((name, settings, id))
        })
        .collect()
}

/// How a listed brush's dabs vary, from its preset's descriptor. Whatever
/// is missing or not what is expected is left as it was.
fn read_dynamics(item: &[(String, Value)], brush: &mut AbrBrush) {
    const CONTROL: &str = "changes by fade, wheel or tilt";
    let mut left_out = Vec::new();
    let mut changed = Vec::new();
    let mut leave = |what: &'static str| {
        if !left_out.contains(&what) {
            left_out.push(what);
        }
    };
    let share = |key: &str| number(item, key).map_or(0.0, |v| (v / 100.0).clamp(0.0, 1.0));
    // Each group has a switch; without one, its first setting tells.
    let on = |switch: &str, first: &str| {
        flag(item, switch).or_else(|| find(item, first).is_some().then_some(true))
    };
    let vary = |key: &str, most: f32| -> (Variation, i64) {
        let Some(Value::Desc(d)) = find(item, key) else {
            return Default::default();
        };
        let part = |key| number(d, key).map_or(0.0, |v| (v / 100.0).max(0.0));
        let kind = number(d, "bVTy").map_or(0, |v| v as i64);
        let control = match kind {
            2 => Control::Pressure,
            3 => Control::Tilt,
            6 => Control::Direction,
            7 => Control::Rotation,
            _ => Control::Off,
        };
        let variation = Variation {
            control,
            minimum: part("Mnm").min(1.0),
            jitter: part("jitter").min(most),
        };
        (variation, kind)
    };
    // Everything but the angle follows pressure or nothing.
    let amount = |key: &str, most: f32, leave: &mut dyn FnMut(&'static str)| {
        let (mut variation, kind) = vary(key, most);
        if !matches!(kind, 0 | 2) {
            leave(CONTROL);
            variation.control = Control::Off;
        }
        variation
    };

    if let Some(on) = on("useTipDynamics", "szVr") {
        let mut tip = TipDynamics::default();
        if on {
            tip.size = amount("szVr", 1.0, &mut leave);
            tip.size.minimum = share("minimumDiameter");
            let (angle, kind) = vary("angleDynamics", 1.0);
            tip.angle = angle;
            if tip.angle.control == Control::Pressure {
                tip.angle.control = Control::Off;
            }
            if !matches!(kind, 0 | 3 | 6 | 7) {
                leave("angle by pressure, fade, wheel or starting direction");
            }
            let (round, kind) = vary("roundnessDynamics", 1.0);
            if round.jitter > 0.0 || kind != 0 {
                leave("roundness changes");
            }
            if ["flipX", "flipY"]
                .iter()
                .any(|k| flag(item, k) == Some(true))
            {
                leave("flip jitter");
            }
        }
        brush.tip_dynamics = Some(tip);
    }
    if on("useScatter", "scatterDynamics") == Some(true) {
        let scatter = amount("scatterDynamics", 10.0, &mut leave);
        if scatter.jitter > 2.0 {
            changed.push("scatter stops at 200%");
        }
        if scatter.jitter > 0.0 {
            if flag(item, "bothAxes") == Some(false) {
                changed.push("scatter goes every way, not only across the stroke");
            }
            brush.scatter = Some(scatter);
        }
        if number(item, "Cnt").is_some_and(|n| n > 1.0) {
            leave("several dabs at once (count)");
        }
    }
    if on("usePaintDynamics", "opVr") == Some(true) {
        brush.paint = Some(PaintDynamics {
            opacity: amount("opVr", 1.0, &mut leave),
            flow: amount("prVr", 1.0, &mut leave),
        });
    }
    if on("useColorDynamics", "clVr") == Some(true) {
        // Dudel changes the color for each dab, never once a stroke.
        if flag(item, "colorDynamicsPerTip") == Some(false) {
            leave("color changes once a stroke");
        } else {
            let color = ColorDynamics {
                mix: amount("clVr", 1.0, &mut leave),
                hue: share("H"),
                saturation: share("Strt"),
                brightness: share("Brgh"),
            };
            if color.saturation > 0.0 || color.brightness > 0.0 {
                changed.push("saturation and brightness jitter only lower the color");
            }
            brush.color = Some(color);
        }
        if number(item, "purity").is_some_and(|v| v != 0.0) {
            leave("color purity");
        }
    }
    if flag(item, "useTexture") == Some(true) {
        leave("texture");
    }
    if let Some(Value::Desc(dual)) = find(item, "dualBrush")
        && flag(dual, "useDualBrush") == Some(true)
    {
        leave("dual brush");
    }
    if flag(item, "Nose") == Some(true) {
        leave("noise");
    }
    if flag(item, "Wtdg") == Some(true) {
        leave("wet edges");
    }
    brush.left_out = left_out;
    brush.changed = changed;
}

/// An item by its key, whose padding to four letters does not count.
fn find<'a>(items: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    items
        .iter()
        .find(|(k, _)| k.trim_end() == key.trim_end())
        .map(|(_, v)| v)
}

fn number(items: &[(String, Value)], key: &str) -> Option<f32> {
    match find(items, key) {
        Some(Value::Number(v)) => Some(*v as f32).filter(|v| v.is_finite()),
        _ => None,
    }
}

fn flag(items: &[(String, Value)], key: &str) -> Option<bool> {
    match find(items, key) {
        Some(Value::Bool(v)) => Some(*v),
        _ => None,
    }
}

/// A sampled tip: bounds, depth, compression and the image, scaled to fit
/// Dudel; None when it holds no ink.
fn read_tip(r: &mut Reader) -> Result<Option<TipImage>, String> {
    let top = r.i32()?;
    let left = r.i32()?;
    let bottom = r.i32()?;
    let right = r.i32()?;
    let depth = r.u16()?;
    let compression = r.u8()?;
    let (width, height) = (
        right.checked_sub(left).ok_or_else(damaged)?,
        bottom.checked_sub(top).ok_or_else(damaged)?,
    );
    if width <= 0 || height <= 0 || width as usize > MAX_SIDE || height as usize > MAX_SIDE {
        return Err(damaged());
    }
    let (width, height) = (width as usize, height as usize);
    let bytes_per = match depth {
        8 => 1,
        16 => 2,
        _ => return Err(format!("Brush tips of depth {depth} are not supported")),
    };
    let row = width * bytes_per;
    let raw = match compression {
        0 => r.take(row * height)?.to_vec(),
        1 => {
            let mut counts = Vec::with_capacity(height);
            for _ in 0..height {
                counts.push(usize::from(r.u16()?));
            }
            let mut out = Vec::with_capacity(row * height);
            for count in counts {
                unpack_row(r.take(count)?, row, &mut out);
            }
            out
        }
        _ => return Err(damaged()),
    };
    // Sixteen-bit tips keep their high bytes.
    let ink: Vec<u8> = raw.chunks_exact(bytes_per).map(|c| c[0]).collect();
    Ok(fit_tip(ink, width, height))
}

/// One PackBits row, padded or cut to `row` bytes.
fn unpack_row(mut data: &[u8], row: usize, out: &mut Vec<u8>) {
    let end = out.len() + row;
    while let Some((&n, rest)) = data.split_first() {
        data = rest;
        let n = n as i8;
        if n >= 0 {
            let take = (n as usize + 1).min(data.len());
            out.extend_from_slice(&data[..take]);
            data = &data[take..];
        } else if n != -128 {
            let Some((&value, rest)) = data.split_first() else {
                break;
            };
            data = rest;
            out.extend(std::iter::repeat_n(value, (1 - i32::from(n)) as usize));
        }
        if out.len() >= end {
            break;
        }
    }
    out.resize(end, 0);
}

/// Scale a tip to fit 128 × 128, centered in a square as image tips are.
fn fit_tip(ink: Vec<u8>, width: usize, height: usize) -> Option<TipImage> {
    if ink.iter().all(|v| *v == 0) {
        return None;
    }
    let image = image::GrayImage::from_raw(width as u32, height as u32, ink)?;
    let scale = (TIP_SIDE as f32 / width.max(height) as f32).min(1.0);
    let resized = image::imageops::resize(
        &image,
        (width as f32 * scale).round().max(1.0) as u32,
        (height as f32 * scale).round().max(1.0) as u32,
        image::imageops::FilterType::Triangle,
    );
    let side = resized.width().max(resized.height());
    let (ox, oy) = ((side - resized.width()) / 2, (side - resized.height()) / 2);
    let mut alpha = vec![0u8; (side * side) as usize];
    for (x, y, pixel) in resized.enumerate_pixels() {
        alpha[((y + oy) * side + x + ox) as usize] = pixel[0];
    }
    if alpha.iter().all(|v| *v == 0) {
        return None;
    }
    let tip = TipImage {
        width: side as usize,
        height: side as usize,
        alpha: alpha.into(),
    };
    tip.validate().ok()?;
    Some(tip)
}

/// What an action descriptor holds, as far as brushes need.
#[derive(Clone, Debug)]
enum Value {
    Desc(Vec<(String, Value)>),
    List(Vec<Value>),
    Number(f64),
    Bool(bool),
    Text(String),
    Other,
}

/// Deeper nesting is refused as damaged.
const MAX_DEPTH: usize = 32;

fn descriptor(r: &mut Reader, depth: usize) -> Result<Vec<(String, Value)>, String> {
    if depth > MAX_DEPTH {
        return Err(damaged());
    }
    r.unicode()?;
    key(r)?;
    let count = r.u32()? as usize;
    let mut items = Vec::new();
    for _ in 0..count {
        let name = key(r)?;
        let value = value(r, depth)?;
        items.push((name, value));
    }
    Ok(items)
}

fn value(r: &mut Reader, depth: usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err(damaged());
    }
    let kind: [u8; 4] = r.take(4)?.try_into().unwrap();
    Ok(match &kind {
        b"Objc" | b"GlbO" => Value::Desc(descriptor(r, depth + 1)?),
        b"VlLs" => {
            let count = r.u32()? as usize;
            let mut list = Vec::new();
            for _ in 0..count {
                list.push(value(r, depth + 1)?);
            }
            Value::List(list)
        }
        b"doub" => Value::Number(r.f64()?),
        b"UntF" => {
            r.skip(4)?;
            Value::Number(r.f64()?)
        }
        b"long" => Value::Number(f64::from(r.i32()?)),
        b"comp" => {
            r.skip(8)?;
            Value::Other
        }
        b"bool" => Value::Bool(r.u8()? != 0),
        b"TEXT" => Value::Text(r.unicode()?),
        b"enum" => {
            key(r)?;
            key(r)?;
            Value::Other
        }
        b"type" | b"GlbC" => {
            r.unicode()?;
            key(r)?;
            Value::Other
        }
        b"tdta" | b"alis" => {
            let size = r.u32()? as usize;
            r.skip(size)?;
            Value::Other
        }
        // References and anything newer: the rest cannot be found again.
        _ => return Err(damaged()),
    })
}

/// A descriptor key: four letters, or a longer name given its length.
fn key(r: &mut Reader) -> Result<String, String> {
    let len = r.u32()? as usize;
    let len = if len == 0 { 4 } else { len };
    if len > 4096 {
        return Err(damaged());
    }
    Ok(String::from_utf8_lossy(r.take(len)?).into_owned())
}

fn damaged() -> String {
    "The brush file is damaged or cut short".into()
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.left() {
            return Err(damaged());
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// A UTF-16 string given its length in characters, ending in a zero
    /// the string leaves out.
    fn unicode(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > 1 << 20 {
            return Err(damaged());
        }
        let units: Vec<u16> = self
            .take(len * 2)?
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Big-endian file builder for tests.
    #[derive(Default)]
    pub(crate) struct Out(pub Vec<u8>);
    impl Out {
        pub fn u8(&mut self, v: u8) -> &mut Self {
            self.0.push(v);
            self
        }
        pub fn u16(&mut self, v: u16) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn i16(&mut self, v: i16) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn u32(&mut self, v: u32) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn i32(&mut self, v: i32) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn f64(&mut self, v: f64) -> &mut Self {
            self.0.extend(v.to_be_bytes());
            self
        }
        pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
            self.0.extend_from_slice(v);
            self
        }
        pub fn unicode(&mut self, s: &str) -> &mut Self {
            let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
            self.u32(units.len() as u32);
            for u in units {
                self.u16(u);
            }
            self
        }
        pub fn key(&mut self, k: &str) -> &mut Self {
            if k.len() == 4 {
                self.u32(0)
            } else {
                self.u32(k.len() as u32)
            }
            .bytes(k.as_bytes())
        }
        /// A tip's bounds, depth and data.
        pub fn tip(&mut self, width: i32, height: i32, rle: bool, ink: &[u8]) -> &mut Self {
            self.i32(0).i32(0).i32(height).i32(width).u16(8);
            if rle {
                self.u8(1);
                // Each row as literal runs of at most 128 bytes.
                let rows: Vec<Vec<u8>> = ink
                    .chunks(width as usize)
                    .map(|row| {
                        let mut packed = Vec::new();
                        for run in row.chunks(128) {
                            packed.push((run.len() - 1) as u8);
                            packed.extend_from_slice(run);
                        }
                        packed
                    })
                    .collect();
                for row in &rows {
                    self.u16(row.len() as u16);
                }
                for row in &rows {
                    self.bytes(row);
                }
            } else {
                self.u8(0).bytes(ink);
            }
            self
        }
    }

    /// A small disc of ink, `side` pixels square.
    fn disc(side: usize) -> Vec<u8> {
        let c = (side as f32 - 1.0) / 2.0;
        (0..side * side)
            .map(|i| {
                let (x, y) = ((i % side) as f32 - c, (i / side) as f32 - c);
                if x.hypot(y) <= c { 255 } else { 0 }
            })
            .collect()
    }

    #[test]
    fn version_2_files_give_named_sampled_and_computed_brushes() {
        let mut body = Out::default();
        body.u32(0).u16(30).unicode("Leaf").u8(1).bytes(&[0; 8]);
        body.tip(20, 20, true, &disc(20));
        let mut file = Out::default();
        file.u16(2).u16(2);
        // A computed brush: 40 px, 25% spacing, 50% round, 30°, 80% hard.
        file.u16(1)
            .u32(14)
            .u32(0)
            .u16(25)
            .u16(40)
            .u16(50)
            .i16(30)
            .u16(80);
        file.u16(2).u32(body.0.len() as u32).bytes(&body.0);
        let found = read(&file.0).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found[0].tip.is_none());
        assert_eq!(found[0].diameter, Some(40.0));
        assert_eq!(found[0].roundness, Some(0.5));
        assert_eq!(found[0].hardness, Some(0.8));
        assert_eq!(found[1].name.as_deref(), Some("Leaf"));
        assert_eq!(found[1].spacing, Some(0.3));
        let tip = found[1].tip.as_ref().unwrap();
        assert_eq!((tip.width, tip.height), (20, 20));
        assert_eq!(tip.alpha[10 * 20 + 10], 255);
        assert_eq!(tip.alpha[0], 0);
        let brushes = brushes(&file.0, "Nature").unwrap().brushes;
        assert_eq!(brushes[0].name, "Nature 1");
        assert_eq!(brushes[0].tip, Tip::Round);
        // Clockwise in Dudel; no dynamics are known, so size follows the pen.
        assert_eq!(brushes[0].angle, -30.0);
        assert!(brushes[0].pressure_size);
        assert_eq!(brushes[1].name, "Leaf");
        assert_eq!(brushes[1].tip, Tip::Image);
        for brush in &brushes {
            brush.validate().unwrap();
        }
    }

    /// A version 6 file: two tips in `samp`, and a `desc` listing a
    /// computed brush and one of the tips, by id, with its settings.
    pub(crate) fn version_6_file() -> Vec<u8> {
        let mut samp = Out::default();
        for (id, side) in [("tip-one", 300usize), ("tip-two", 12)] {
            let mut item = Out::default();
            item.u8(id.len() as u8)
                .bytes(id.as_bytes())
                .bytes(&[0; 264]);
            item.tip(side as i32, side as i32, side > 100, &disc(side));
            samp.u32(item.0.len() as u32).bytes(&item.0);
            while samp.0.len() % 4 != 0 {
                samp.u8(0);
            }
        }
        let unit = |o: &mut Out, k: &str, unit: &[u8; 4], v: f64| {
            o.key(k).bytes(b"UntF").bytes(unit).f64(v);
        };
        let mut desc = Out::default();
        desc.u32(16).unicode("").key("null").u32(1);
        desc.key("Brsh").bytes(b"VlLs").u32(2);
        // A computed brush.
        desc.bytes(b"Objc").unicode("").key("brushPreset").u32(2);
        desc.key("Nm  ").bytes(b"TEXT").unicode("Hard round");
        desc.key("Brsh")
            .bytes(b"Objc")
            .unicode("")
            .key("computedBrush")
            .u32(3);
        unit(&mut desc, "Dmtr", b"#Pxl", 19.0);
        unit(&mut desc, "Hrdn", b"#Prc", 100.0);
        desc.key("Intr").bytes(b"bool").u8(1);
        // A sampled brush using the first tip.
        desc.bytes(b"Objc").unicode("").key("brushPreset").u32(3);
        desc.key("Nm  ").bytes(b"TEXT").unicode("Big splatter");
        desc.key("useTipDynamics").bytes(b"bool").u8(0);
        desc.key("Brsh")
            .bytes(b"Objc")
            .unicode("")
            .key("sampledBrush")
            .u32(5);
        unit(&mut desc, "Dmtr", b"#Pxl", 250.0);
        unit(&mut desc, "Spcn", b"#Prc", 40.0);
        unit(&mut desc, "Angl", b"#Ang", -45.0);
        unit(&mut desc, "Rndn", b"#Prc", 70.0);
        desc.key("sampledData").bytes(b"TEXT").unicode("tip-one");
        let mut file = Out::default();
        file.u16(6).u16(2);
        file.bytes(b"8BIMsamp")
            .u32(samp.0.len() as u32)
            .bytes(&samp.0);
        file.bytes(b"8BIMpatt").u32(0);
        file.bytes(b"8BIMdesc")
            .u32(desc.0.len() as u32)
            .bytes(&desc.0);
        file.0
    }

    #[test]
    fn version_6_files_follow_the_descriptor_and_keep_unlisted_tips() {
        let found = read(&version_6_file()).unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].name.as_deref(), Some("Hard round"));
        assert!(found[0].tip.is_none());
        assert_eq!(found[0].diameter, Some(19.0));
        assert_eq!(found[0].hardness, Some(1.0));
        assert_eq!(found[1].name.as_deref(), Some("Big splatter"));
        assert_eq!(found[1].spacing, Some(0.4));
        assert_eq!(found[1].angle, Some(-45.0));
        assert_eq!(found[1].roundness, Some(0.7));
        // The 300 px tip, read from PackBits rows, fits in 128.
        let big = found[1].tip.as_ref().unwrap();
        assert_eq!((big.width, big.height), (128, 128));
        assert!(big.alpha[64 * 128 + 64] > 250);
        assert_eq!(big.alpha[0], 0);
        // The tip no brush lists comes in unnamed.
        assert_eq!(found[2].name, None);
        assert_eq!(found[2].tip.as_ref().unwrap().width, 12);
        let imported = brushes(&version_6_file(), "Splatters").unwrap();
        assert!(imported.left_out.is_empty() && imported.changed.is_empty());
        let brushes = imported.brushes;
        // Its shape dynamics are off, so its size holds.
        assert!(!brushes[1].pressure_size);
        assert_eq!(brushes[1].size, 250.0);
        assert_eq!(brushes[1].aspect, 0.7);
        assert_eq!(brushes[2].name, "Splatters 3");
        for brush in &brushes {
            brush.validate().unwrap();
        }
    }

    #[test]
    fn damaged_and_foreign_files_are_refused_without_panicking() {
        assert!(read(b"").is_err());
        assert!(
            read(b"PK\x03\x04")
                .err()
                .is_some_and(|e| e.contains("not a Photoshop brush"))
        );
        let file = version_6_file();
        for cut in [3, 10, 40, 400, file.len() / 2, file.len() - 3] {
            let _ = read(&file[..cut]);
        }
        // Bytes flipped in turn: errors, never a panic. Few of them inside
        // the big tip's rows, as each try decodes and scales it again.
        let sizes = (0..1000).step_by(7);
        let rows = (1000..file.len() - 1500).step_by(997);
        let rest = (file.len() - 1500..file.len()).step_by(7);
        for i in sizes.chain(rows).chain(rest) {
            let mut bad = file.clone();
            bad[i] ^= 0xA5;
            let _ = read(&bad);
        }
        // A tip claiming to be enormous is refused.
        let mut huge = Out::default();
        huge.u16(1)
            .u16(1)
            .u16(2)
            .u32(64)
            .u32(0)
            .u16(25)
            .u8(1)
            .bytes(&[0; 8]);
        huge.i32(0).i32(0).i32(90_000).i32(90_000).u16(8).u8(0);
        assert!(read(&huge.0).is_err());
    }

    /// A version 6 file holding one computed brush whose preset has these
    /// descriptor items besides its name and tip.
    fn preset_file(items: &[(&str, Item)]) -> Vec<u8> {
        let mut desc = Out::default();
        desc.u32(16).unicode("").key("null").u32(1);
        desc.key("Brsh").bytes(b"VlLs").u32(1);
        desc.bytes(b"Objc").unicode("").key("brushPreset");
        desc.u32(items.len() as u32 + 2);
        desc.key("Nm  ").bytes(b"TEXT").unicode("Varied");
        desc.key("Brsh")
            .bytes(b"Objc")
            .unicode("")
            .key("computedBrush")
            .u32(1);
        desc.key("Dmtr").bytes(b"UntF").bytes(b"#Pxl").f64(40.0);
        for (key, item) in items {
            desc.key(key);
            item.write(&mut desc);
        }
        let mut file = Out::default();
        file.u16(6).u16(2).bytes(b"8BIMsamp").u32(0);
        file.bytes(b"8BIMdesc")
            .u32(desc.0.len() as u32)
            .bytes(&desc.0);
        file.0
    }

    enum Item {
        Flag(bool),
        Long(i32),
        Percent(f64),
        /// Control, jitter and minimum, in percent.
        Vary(i32, f64, f64),
        Dual,
    }
    impl Item {
        fn write(&self, o: &mut Out) {
            match self {
                Item::Flag(v) => o.bytes(b"bool").u8(u8::from(*v)),
                Item::Long(v) => o.bytes(b"long").i32(*v),
                Item::Percent(v) => o.bytes(b"UntF").bytes(b"#Prc").f64(*v),
                Item::Vary(control, jitter, minimum) => {
                    o.bytes(b"Objc").unicode("").key("brVr").u32(4);
                    o.key("bVTy").bytes(b"long").i32(*control);
                    o.key("fStp").bytes(b"long").i32(25);
                    o.key("jitter").bytes(b"UntF").bytes(b"#Prc").f64(*jitter);
                    o.key("Mnm ").bytes(b"UntF").bytes(b"#Prc").f64(*minimum)
                }
                Item::Dual => {
                    o.bytes(b"Objc").unicode("").key("dualBrush").u32(1);
                    o.key("useDualBrush").bytes(b"bool").u8(1)
                }
            };
        }
    }

    fn preset(items: &[(&str, Item)]) -> (Brush, Vec<&'static str>, Vec<&'static str>) {
        let mut imported = brushes(&preset_file(items), "x").unwrap();
        let brush = imported.brushes.remove(0);
        brush.validate().unwrap();
        let names = |list: Vec<(&'static str, usize)>| list.into_iter().map(|(n, _)| n).collect();
        (brush, names(imported.left_out), names(imported.changed))
    }

    fn dab(pressure: f32, random: f32) -> crate::stroke::Sample {
        crate::stroke::Sample {
            pressure,
            random: Some(random),
            ..Default::default()
        }
    }

    #[test]
    fn pressure_and_jitter_become_plain_settings_where_those_do_the_same() {
        use Item::*;
        // Pressure alone is the toggle.
        let (brush, left, changed) = preset(&[
            ("useTipDynamics", Flag(true)),
            ("minimumDiameter", Percent(0.0)),
            ("szVr", Vary(2, 0.0, 0.0)),
            ("angleDynamics", Vary(6, 25.0, 0.0)),
            ("useScatter", Flag(true)),
            ("scatterDynamics", Vary(0, 120.0, 0.0)),
            ("bothAxes", Flag(true)),
            ("Cnt ", Long(1)),
            ("usePaintDynamics", Flag(true)),
            ("opVr", Vary(2, 0.0, 0.0)),
            ("prVr", Vary(2, 0.0, 30.0)),
        ]);
        assert!(
            left.is_empty() && changed.is_empty(),
            "{left:?} {changed:?}"
        );
        assert!(brush.graph.is_none());
        assert!(brush.pressure_size && brush.pressure_opacity);
        assert!(brush.dynamics.size.is_none() && brush.dynamics.opacity.is_none());
        assert_eq!(brush.angle_source, AngleSource::Direction);
        assert_eq!(brush.angle_jitter, 45.0);
        assert!((brush.scatter - 1.2).abs() < 1e-6);
        let flow = |p| brush.factors(&dab(p, 0.5)).flow;
        assert!((flow(0.0) - 0.3).abs() < 1e-6);
        assert!((flow(0.5) - 0.65).abs() < 1e-6);
        assert_eq!(flow(1.0), 1.0);
        // A minimum diameter and one jitter still need no graph.
        let (brush, ..) = preset(&[
            ("useTipDynamics", Flag(true)),
            ("minimumDiameter", Percent(20.0)),
            ("szVr", Vary(2, 50.0, 0.0)),
            ("angleDynamics", Vary(3, 0.0, 0.0)),
        ]);
        assert!(brush.graph.is_none() && !brush.pressure_size);
        assert_eq!(brush.angle_source, AngleSource::Tilt);
        let size = |p, r| brush.factors(&dab(p, r)).size;
        assert!((size(0.0, 1.0) - 0.2).abs() < 1e-6);
        assert_eq!(size(1.0, 1.0), 1.0);
        assert!((size(1.0, 0.0) - 0.6).abs() < 1e-6);
        // Switched off, a group's settings do nothing.
        let (brush, left, _) = preset(&[
            ("useTipDynamics", Flag(false)),
            ("szVr", Vary(2, 50.0, 0.0)),
            ("flipX", Flag(true)),
            ("useScatter", Flag(false)),
            ("scatterDynamics", Vary(0, 500.0, 0.0)),
            ("usePaintDynamics", Flag(false)),
            ("opVr", Vary(2, 50.0, 0.0)),
            ("useColorDynamics", Flag(false)),
            ("H   ", Percent(50.0)),
        ]);
        assert!(left.is_empty(), "{left:?}");
        assert!(!brush.pressure_size && !brush.pressure_opacity);
        assert!(brush.dynamics == Default::default() && brush.graph.is_none());
        assert_eq!(brush.scatter, 0.0);
    }

    #[test]
    fn color_rotation_and_several_jitters_become_a_brush_graph() {
        use Item::*;
        let (brush, left, changed) = preset(&[
            ("useTipDynamics", Flag(true)),
            ("minimumDiameter", Percent(10.0)),
            ("szVr", Vary(0, 80.0, 0.0)),
            ("angleDynamics", Vary(7, 0.0, 0.0)),
            ("useScatter", Flag(true)),
            ("scatterDynamics", Vary(2, 100.0, 0.0)),
            ("usePaintDynamics", Flag(true)),
            ("opVr", Vary(0, 60.0, 0.0)),
            ("useColorDynamics", Flag(true)),
            ("clVr", Vary(2, 0.0, 0.0)),
            ("H   ", Percent(10.0)),
            ("Strt", Percent(20.0)),
            ("Brgh", Percent(30.0)),
        ]);
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(changed.len(), 1);
        let graph = brush.graph.as_ref().unwrap();
        assert_eq!(brush.graph_layout.len(), graph.nodes().len());
        let value = |p: f32, r: f32, twist: Option<f32>| {
            brush
                .graph_values(&crate::stroke::Sample { twist, ..dab(p, r) })
                .unwrap()
        };
        let mut sizes = Vec::new();
        let mut opacities = Vec::new();
        for i in 0..200 {
            let v = value(1.0, i as f32 / 199.0, None);
            sizes.push(v.size.unwrap());
            opacities.push(v.opacity.unwrap());
            let color = v.color.unwrap();
            assert!(color.hue.abs() <= 18.0);
            assert!((0.8..=1.0).contains(&color.saturation));
            assert!((0.7..=1.0).contains(&color.brightness));
            assert_eq!(color.mix, 0.0);
            // Up to one brush size away, of the two the output reaches.
            assert!((0.0..=0.5).contains(&v.scatter.unwrap()));
            // Without a pen that reports it, the tip does not turn.
            assert_eq!(v.rotation, Some(0.0));
        }
        let spread = |v: &[f32]| {
            let low = v.iter().copied().fold(f32::MAX, f32::min);
            let high = v.iter().copied().fold(f32::MIN, f32::max);
            (low, high)
        };
        // 80% jitter over a 10% minimum, and 60% jitter.
        let (low, high) = spread(&sizes);
        assert!((0.28..0.32).contains(&low) && high > 0.97, "{low} {high}");
        let (low, high) = spread(&opacities);
        assert!((0.4..0.43).contains(&low) && high > 0.97, "{low} {high}");
        // Each has its own random values.
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let (ms, mo) = (mean(&sizes), mean(&opacities));
        let cross: f32 = sizes
            .iter()
            .zip(&opacities)
            .map(|(a, b)| (a - ms) * (b - mo))
            .sum();
        let var = |v: &[f32], m: f32| v.iter().map(|a| (a - m).powi(2)).sum::<f32>();
        let correlation = cross / (var(&sizes, ms) * var(&opacities, mo)).sqrt();
        assert!(correlation.abs() < 0.25, "{correlation}");
        // Barrel rotation turns the tip by as much.
        for degrees in [0.0f32, 90.0, 270.0] {
            let turn = value(1.0, 0.5, Some(degrees)).rotation.unwrap();
            let apart = (turn - degrees + 540.0).rem_euclid(360.0) - 180.0;
            assert!(apart.abs() < 0.01, "{degrees}: {turn}");
        }
        // Lighter: closer in, and toward the secondary color.
        let light = value(0.0, 0.5, None);
        assert_eq!(light.scatter, Some(0.0));
        assert_eq!(light.color.unwrap().mix, 1.0);
    }

    #[test]
    fn settings_without_a_match_are_named_not_guessed() {
        use Item::*;
        let (brush, left, changed) = preset(&[
            ("useTipDynamics", Flag(true)),
            ("szVr", Vary(1, 0.0, 0.0)),
            ("angleDynamics", Vary(5, 0.0, 0.0)),
            ("roundnessDynamics", Vary(0, 40.0, 0.0)),
            ("flipY", Flag(true)),
            ("useScatter", Flag(true)),
            ("scatterDynamics", Vary(4, 700.0, 0.0)),
            ("bothAxes", Flag(false)),
            ("Cnt ", Long(5)),
            ("useColorDynamics", Flag(true)),
            ("colorDynamicsPerTip", Flag(false)),
            ("H   ", Percent(50.0)),
            ("purity", Percent(-20.0)),
            ("useTexture", Flag(true)),
            ("dualBrush", Dual),
            ("Wtdg", Flag(true)),
            ("Nose", Flag(true)),
        ]);
        assert_eq!(left.len(), 11, "{left:?}");
        assert_eq!(changed.len(), 2, "{changed:?}");
        assert_eq!(brush.scatter, 2.0);
        assert!(brush.graph.is_none() && brush.dynamics == Default::default());
        assert!(!brush.pressure_size);
        assert_eq!(brush.angle_source, AngleSource::Fixed);
        // Odd values and wrong types never cost the brush.
        for item in [
            Percent(f64::NAN),
            Percent(f64::INFINITY),
            Long(i32::MIN),
            Dual,
        ] {
            let (brush, ..) = preset(&[
                ("useTipDynamics", Flag(true)),
                ("minimumDiameter", item),
                ("szVr", Vary(i32::MAX, f64::NAN, -5.0)),
                ("angleDynamics", Long(3)),
                ("scatterDynamics", Vary(-1, 1e300, f64::NEG_INFINITY)),
                ("opVr", Vary(2, -1e9, 1e9)),
                ("clVr", Vary(2, 1e9, f64::NAN)),
                ("H   ", Percent(1e9)),
            ]);
            assert_eq!(brush.name, "Varied");
        }
    }

    #[test]
    fn a_damaged_descriptor_never_panics() {
        use Item::*;
        let file = preset_file(&[
            ("useTipDynamics", Flag(true)),
            ("szVr", Vary(2, 50.0, 0.0)),
            ("scatterDynamics", Vary(2, 100.0, 0.0)),
            ("opVr", Vary(2, 50.0, 0.0)),
            ("clVr", Vary(2, 50.0, 0.0)),
            ("H   ", Percent(50.0)),
        ]);
        let check = |bytes: &[u8]| {
            if let Ok(imported) = brushes(bytes, "x") {
                for brush in &imported.brushes {
                    brush.validate().unwrap();
                }
            }
        };
        for cut in 0..file.len() {
            check(&file[..cut]);
        }
        for i in 0..file.len() {
            for flip in [0xFF, 0x80, 0x01] {
                let mut bad = file.clone();
                bad[i] ^= flip;
                check(&bad);
            }
        }
    }

    #[test]
    fn flipped_tips_are_mirrored_and_angles_turn_the_photoshop_way() {
        let tip = TipImage {
            width: 2,
            height: 2,
            alpha: vec![1, 2, 3, 4].into(),
        };
        let flipped = |flip| {
            let brush = to_brush(
                AbrBrush {
                    tip: Some(tip.clone()),
                    flip,
                    ..Default::default()
                },
                "x",
            );
            brush.image.unwrap().alpha.to_vec()
        };
        assert_eq!(flipped([true, false]), [2, 1, 4, 3]);
        assert_eq!(flipped([false, true]), [3, 4, 1, 2]);
        assert_eq!(flipped([true, true]), [4, 3, 2, 1]);
        // A flat tip at 45° rises to the right, as it does in Photoshop.
        let brush = to_brush(
            AbrBrush {
                diameter: Some(30.0),
                angle: Some(45.0),
                roundness: Some(0.2),
                ..Default::default()
            },
            "x",
        );
        let mut doc = crate::document::Document::new(40, 40);
        doc.dab_sample_buffered(
            crate::stroke::Sample {
                x: 20.0,
                y: 20.0,
                pressure: 1.0,
                ..Default::default()
            },
            &brush,
            [0; 3],
            false,
            crate::symmetry::IDENTITY,
            None,
        );
        let ink = |x: usize, y: usize| doc.layers[0].pixels.rgba(y * 40 + x)[3];
        assert!(ink(27, 13) > 200 && ink(13, 27) > 200);
        assert_eq!((ink(13, 13), ink(27, 27)), (0, 0));
    }

    /// Read a real `.abr` file named by DUDEL_ABR and list its brushes.
    #[test]
    #[ignore = "needs a Photoshop brush file in DUDEL_ABR"]
    fn reads_a_real_photoshop_brush_file() {
        let path = std::env::var("DUDEL_ABR").expect("DUDEL_ABR");
        let bytes = std::fs::read(&path).unwrap();
        let found = read(&bytes).unwrap();
        for (n, brush) in found.iter().enumerate() {
            let tip = brush.tip.as_ref().map(|t| {
                let ink = t.alpha.iter().filter(|a| **a > 0).count();
                format!("{}x{} ink {ink}", t.width, t.height)
            });
            println!(
                "{n}: {:?} tip {:?} diameter {:?} spacing {:?} angle {:?} round {:?}",
                brush.name, tip, brush.diameter, brush.spacing, brush.angle, brush.roundness
            );
            println!(
                "    {:?} scatter {:?} {:?} {:?}",
                brush.tip_dynamics, brush.scatter, brush.paint, brush.color
            );
        }
        // DUDEL_ABR_SHEET: every tip on one image, ink dark on white.
        if let Ok(out) = std::env::var("DUDEL_ABR_SHEET") {
            let tips: Vec<&TipImage> = found.iter().filter_map(|b| b.tip.as_ref()).collect();
            let columns = 8u32;
            let rows = (tips.len() as u32).div_ceil(columns).max(1);
            let mut sheet =
                image::GrayImage::from_pixel(columns * 132, rows * 132, image::Luma([255]));
            for (n, tip) in tips.iter().enumerate() {
                let (ox, oy) = ((n as u32 % columns) * 132, (n as u32 / columns) * 132);
                for y in 0..tip.height {
                    for x in 0..tip.width {
                        let a = tip.alpha[y * tip.width + x];
                        sheet.put_pixel(ox + x as u32, oy + y as u32, image::Luma([255 - a]));
                    }
                }
            }
            sheet.save(out).unwrap();
        }
        let imported = brushes(&bytes, "Real").unwrap();
        println!("left out {:?}", imported.left_out);
        println!("changed {:?}", imported.changed);
        let brushes = imported.brushes;
        for brush in &brushes {
            brush.validate().unwrap();
        }
        assert!(!brushes.is_empty());
    }
}
