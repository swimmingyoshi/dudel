//! Gradients from other apps: Photoshop `.grd`, GIMP `.ggr` and Krita `.svg`
//! (`gradient_svg`), read into the gradient library's presets.
//!
//! Photoshop's noise gradients are skipped: the file keeps a random seed and
//! color ranges, and the colors come from Photoshop's own generator, which is
//! not published. Any other generator would give a different gradient.

use crate::library::GradientPreset;
use crate::psd_vector::{Descriptor, Gradient, Value};

/// Most gradients taken from one file.
pub const MAX_GRADIENTS: usize = 256;

#[derive(Debug, Default)]
pub struct Imported {
    pub gradients: Vec<GradientPreset>,
    /// Gradients that couldn't be read, such as Photoshop's noise gradients.
    pub skipped: usize,
    /// Gradients whose stops took the editor's foreground or background
    /// color. Photoshop's become black and white; the others keep the colors
    /// in the file.
    pub approximated: usize,
}

/// Read a gradient file. `fallback` names gradients that have no name.
pub fn read(bytes: &[u8], fallback: &str) -> Result<Imported, String> {
    let mut imported = if bytes.starts_with(b"8BGR") {
        grd(bytes)?
    } else if bytes.starts_with(b"GIMP Gradient") {
        let text = std::str::from_utf8(bytes).map_err(|_| "This GIMP gradient isn't text")?;
        ggr(text, fallback)?
    } else if crate::gradient_svg::looks_like_xml(bytes) {
        crate::gradient_svg::read(bytes)?
    } else {
        return Err("Not a Photoshop (.grd), GIMP (.ggr) or Krita (.svg) gradient file".into());
    };
    if imported.gradients.is_empty() {
        return Err("No gradients in this file could be read".into());
    }
    // Names stay unique, so none replaces another from the same file.
    let mut seen = std::collections::HashSet::new();
    for preset in &mut imported.gradients {
        let base: String = preset.name.trim().chars().take(60).collect();
        let base = if base.is_empty() {
            fallback.to_string()
        } else {
            base
        };
        let mut name = base.clone();
        let mut n = 2;
        while !seen.insert(name.to_lowercase()) {
            name = format!("{base} {n}");
            n += 1;
        }
        preset.name = name;
    }
    Ok(imported)
}

/// Photoshop's gradient presets: a descriptor holding a list of gradients.
fn grd(bytes: &[u8]) -> Result<Imported, String> {
    let version = bytes
        .get(4..6)
        .map(|v| u16::from_be_bytes([v[0], v[1]]))
        .ok_or("This Photoshop gradient file is cut short")?;
    if version == 3 {
        return grd3(&bytes[6..]);
    }
    if version != 5 {
        return Err(format!(
            "This Photoshop gradient file is version {version}; only versions 3 and 5 can be read"
        ));
    }
    let root = crate::psd_vector::versioned(&bytes[6..])?;
    let Some(Value::List(items)) = root.get("GrdL") else {
        return Err("This Photoshop gradient file holds no gradient list".into());
    };
    let mut imported = Imported::default();
    for item in items.iter().take(MAX_GRADIENTS) {
        let Value::Object(item) = item else {
            imported.skipped += 1;
            continue;
        };
        let mut item = item.clone();
        let name = item
            .object("Grad")
            .and_then(|ramp| ramp.text("Nm  "))
            .map(display_name)
            .unwrap_or_default();
        if editor_colors_fixed(&mut item) {
            imported.approximated += 1;
        }
        match crate::psd_vector::gradient(&item).and_then(|ramp| {
            ramp.validate()?;
            Ok(ramp)
        }) {
            Ok(ramp) => imported.gradients.push(GradientPreset { name, ramp }),
            Err(_) => imported.skipped += 1,
        }
    }
    imported.skipped += items.len().saturating_sub(MAX_GRADIENTS);
    Ok(imported)
}

/// The older layout, from Photoshop 5 and earlier and Paint Shop Pro: a
/// count, then for each gradient a name, its color stops and its opacity
/// stops, laid out as in a gradient map adjustment (`grdm`).
///
/// A few settings follow each gradient. Their size is not certain, so the
/// next gradient is looked for close behind, at the usual place first; the
/// many fixed ranges in a gradient make a false match unlikely.
fn grd3(bytes: &[u8]) -> Result<Imported, String> {
    const CUT: &str = "This Photoshop gradient file is cut short";
    const USUAL: usize = 6;
    const FURTHEST: usize = 64;
    let count = bytes
        .get(..2)
        .map(|v| usize::from(u16::from_be_bytes([v[0], v[1]])))
        .ok_or(CUT)?;
    let mut rest = &bytes[2..];
    let mut imported = Imported::default();
    for n in 0..count.min(MAX_GRADIENTS) {
        let found = if n == 0 {
            grd3_gradient(rest)
        } else {
            std::iter::once(USUAL)
                .chain((0..=FURTHEST).filter(|gap| *gap != USUAL))
                .find_map(|gap| grd3_gradient(rest.get(gap..)?))
        };
        // Past one that cannot be read, the others cannot be found.
        let Some(found) = found else {
            break;
        };
        rest = found.rest;
        imported.approximated += usize::from(found.editor_colors);
        imported.gradients.push(found.preset);
    }
    if count > 0 && imported.gradients.is_empty() {
        return Err("This Photoshop gradient file is damaged or cut short".into());
    }
    imported.skipped = count - imported.gradients.len();
    Ok(imported)
}

/// One version 3 gradient and the bytes after it.
struct Grd3<'a> {
    preset: GradientPreset,
    editor_colors: bool,
    rest: &'a [u8],
}

/// None unless every value is one a gradient can have.
fn grd3_gradient(bytes: &[u8]) -> Option<Grd3<'_>> {
    let mut rest = bytes;
    let mut take = |n: usize| {
        let (taken, after) = rest.split_at_checked(n)?;
        rest = after;
        Some(taken)
    };
    let u16_at = |v: &[u8], at: usize| u16::from_be_bytes([v[at], v[at + 1]]);
    let place = |v: &[u8]| {
        let [at, midpoint] =
            [0, 4].map(|n| u32::from_be_bytes([v[n], v[n + 1], v[n + 2], v[n + 3]]));
        (at <= 4096 && midpoint <= 100).then(|| {
            (
                f64::from(at) / 4096.0,
                (f64::from(midpoint) / 100.0).clamp(0.05, 0.95),
            )
        })
    };
    let length = usize::from(take(1)?[0]);
    let name = take(length)?;
    if name.iter().any(|c| *c < 32 && *c != 0) {
        return None;
    }
    let name: String = match std::str::from_utf8(name) {
        Ok(name) => name.into(),
        Err(_) => name.iter().map(|c| char::from(*c)).collect(),
    };
    let count = usize::from(u16_at(take(2)?, 0));
    if !(1..=1024).contains(&count) {
        return None;
    }
    let mut editor_colors = false;
    let mut colors = Vec::new();
    for _ in 0..count {
        let stop = take(20)?;
        let (at, midpoint) = place(stop)?;
        let color = match u16_at(stop, 18) {
            0 => grd3_color(u16_at(stop, 8), [10, 12, 14, 16].map(|n| u16_at(stop, n)))?,
            // The editor's foreground and background.
            kind @ (1 | 2) => {
                editor_colors = true;
                [if kind == 1 { 0.0 } else { 255.0 }; 3]
            }
            _ => return None,
        };
        colors.push((at, color, midpoint));
    }
    let count = usize::from(u16_at(take(2)?, 0));
    if count > 1024 {
        return None;
    }
    let mut opacities = Vec::new();
    for _ in 0..count {
        let stop = take(10)?;
        let (at, midpoint) = place(stop)?;
        let opacity = u16_at(stop, 8);
        if opacity > 255 {
            return None;
        }
        opacities.push((at, f64::from(opacity) / 255.0, midpoint));
    }
    if opacities.is_empty() {
        opacities.push((0.0, 1.0, 0.5));
    }
    colors.sort_by(|a, b| a.0.total_cmp(&b.0));
    opacities.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(Grd3 {
        preset: GradientPreset {
            name: display_name(name.trim_end_matches('\0')),
            ramp: Gradient::from_stops(colors, opacities).ok()?,
        },
        editor_colors,
        rest,
    })
}

/// A color as Photoshop's older files store it: a model, then four values.
fn grd3_color(model: u16, values: [u16; 4]) -> Option<[f64; 3]> {
    let part = values.map(|v| f64::from(v) / 65535.0);
    Some(match model {
        0 => [part[0], part[1], part[2]].map(|v| v * 255.0),
        1 => rgb([part[0], part[1], part[2]]),
        // The most ink is 0.
        2 => [part[0], part[1], part[2]].map(|v| v * part[3] * 255.0),
        // Lightness to 10000, and the signed color axes in hundredths.
        7 => crate::adjustment::lab_d50_to_srgb([
            f32::from(values[0]) / 100.0,
            f32::from(values[1] as i16) / 100.0,
            f32::from(values[2] as i16) / 100.0,
        ])
        .map(|v| f64::from(v).clamp(0.0, 255.0)),
        8 => [255.0 * (1.0 - f64::from(values[0]) / 10000.0).clamp(0.0, 1.0); 3],
        _ => return None,
    })
}

/// Photoshop's own presets are named like `$$$/Gradients/Name=Shown name`.
fn display_name(name: &str) -> String {
    match name.strip_prefix("$$$/") {
        Some(rest) => rest.split_once('=').map_or(rest, |(_, shown)| shown).into(),
        None => name.into(),
    }
}

/// Stops that take the editor's foreground or background color become black
/// or white, Photoshop's defaults. True when there were any.
fn editor_colors_fixed(item: &mut Descriptor) -> bool {
    let mut fixed = false;
    let Some((_, Value::Object(ramp))) = item.items.iter_mut().find(|(k, _)| k == "Grad") else {
        return false;
    };
    let Some((_, Value::List(stops))) = ramp.items.iter_mut().find(|(k, _)| k == "Clrs") else {
        return false;
    };
    for stop in stops {
        let Value::Object(stop) = stop else {
            continue;
        };
        let level = match stop.enumerated("Type") {
            Some("FrgC") => 0.0,
            Some("BckC") => 255.0,
            _ => continue,
        };
        stop.items.retain(|(k, _)| k != "Type" && k != "Clr ");
        stop.items.push((
            "Clr ".into(),
            Value::Object(Descriptor {
                class: "RGBC".into(),
                items: ["Rd  ", "Grn ", "Bl  "]
                    .map(|k| (k.to_string(), Value::Number(level)))
                    .to_vec(),
            }),
        ));
        fixed = true;
    }
    fixed
}

/// GIMP's gradients: a list of segments, each blending a left color into a
/// right one through a midpoint.
fn ggr(text: &str, fallback: &str) -> Result<Imported, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.next();
    let mut name = fallback.to_string();
    let mut line = lines.next().ok_or("This GIMP gradient is cut short")?;
    if let Some(named) = line.strip_prefix("Name:") {
        name = named.trim().into();
        line = lines.next().ok_or("This GIMP gradient is cut short")?;
    }
    let count: usize = line
        .parse()
        .map_err(|_| "This GIMP gradient has no segment count")?;
    if count == 0 || count > 1000 {
        return Err("A GIMP gradient holds 1 to 1000 segments".into());
    }
    let mut colors: Vec<(f64, [f64; 3], f64)> = Vec::new();
    let mut opacities: Vec<(f64, f64, f64)> = Vec::new();
    let mut approximated = false;
    for _ in 0..count {
        let line = lines.next().ok_or("This GIMP gradient is cut short")?;
        let v: Vec<f64> = line
            .split_whitespace()
            .map(|n| {
                n.parse::<f64>()
                    .map_err(|_| "A GIMP gradient segment isn't numbers")
            })
            .collect::<Result<_, _>>()?;
        if v.len() < 13 || v.iter().any(|n| !n.is_finite()) {
            return Err("A GIMP gradient segment is incomplete".into());
        }
        let [left, middle, right] = [v[0], v[1], v[2]].map(|n| n.clamp(0.0, 1.0));
        let rgb = |at: usize| [v[at], v[at + 1], v[at + 2]].map(|c| (c * 255.0).clamp(0.0, 255.0));
        let alpha = |at: usize| v[at].clamp(0.0, 1.0);
        let (blend, space) = (v[11] as i64, v[12] as i64);
        if !(0..=5).contains(&blend) || !(0..=2).contains(&space) {
            return Err("A GIMP gradient segment uses an unknown blend".into());
        }
        let step = blend == 5;
        // Endpoint colors taken from the editor's foreground or background.
        approximated |= v.get(13..15).is_some_and(|t| t.iter().any(|t| *t != 0.0));
        let span = right - left;
        let midpoint = if span > 0.0 {
            ((middle - left) / span).clamp(0.05, 0.95)
        } else {
            0.5
        };
        let (left_rgb, right_rgb) = (rgb(3), rgb(7));
        let (left_alpha, right_alpha) = (alpha(6), alpha(10));
        if colors
            .last()
            .is_none_or(|last| last.0 != left || last.1 != left_rgb)
        {
            colors.push((left, left_rgb, 0.5));
        }
        if opacities
            .last()
            .is_none_or(|last| last.0 != left || last.1 != left_alpha)
        {
            opacities.push((left, left_alpha, 0.5));
        }
        if step {
            // A hard edge at the midpoint.
            let middle = middle.clamp(left, right);
            colors.push((middle, left_rgb, 0.5));
            colors.push((middle, right_rgb, 0.5));
            opacities.push((middle, left_alpha, 0.5));
            opacities.push((middle, right_alpha, 0.5));
            colors.push((right, right_rgb, 0.5));
            opacities.push((right, right_alpha, 0.5));
        } else if blend == 0 && space == 0 {
            colors.push((right, right_rgb, midpoint));
            opacities.push((right, right_alpha, midpoint));
        } else {
            // Curves and blends around the hue wheel, as short straight pieces.
            let local_middle = if span > 0.0 {
                ((middle - left) / span).clamp(1e-6, 1.0 - 1e-6)
            } else {
                0.5
            };
            // Fewer pieces in long gradients, to stay within the stop limit.
            let pieces = (900 / count as u32).clamp(1, PIECES);
            for piece in 1..=pieces {
                let at = f64::from(piece) / f64::from(pieces);
                let f = factor(blend, local_middle, at);
                let color = blended(space, left_rgb, right_rgb, f);
                let opacity = left_alpha + (right_alpha - left_alpha) * f;
                colors.push((left + span * at, color, 0.5));
                opacities.push((left + span * at, opacity, 0.5));
            }
        }
    }
    // Stops must not step back, which a malformed file could ask for.
    let ordered = |stops: &mut Vec<f64>| {
        let mut last = 0.0;
        for at in stops.iter_mut() {
            *at = at.max(last);
            last = *at;
        }
    };
    let mut places: Vec<f64> = colors.iter().map(|c| c.0).collect();
    ordered(&mut places);
    colors.iter_mut().zip(places).for_each(|(c, at)| c.0 = at);
    let mut places: Vec<f64> = opacities.iter().map(|o| o.0).collect();
    ordered(&mut places);
    opacities
        .iter_mut()
        .zip(places)
        .for_each(|(o, at)| o.0 = at);
    // Fully opaque gradients keep one opacity stop.
    if opacities.iter().all(|o| o.1 == 1.0) {
        opacities = vec![(0.0, 1.0, 0.5)];
    }
    let ramp = Gradient::from_stops(colors, opacities)?;
    Ok(Imported {
        gradients: vec![GradientPreset { name, ramp }],
        skipped: 0,
        approximated: usize::from(approximated),
    })
}

/// Straight pieces a curved or hue-wheel GIMP segment is cut into.
const PIECES: u32 = 16;

/// How far from left to right a GIMP segment has blended at `at`, 0..=1
/// across it, with its midpoint at `middle` (GIMP's segment blend functions).
fn factor(blend: i64, middle: f64, at: f64) -> f64 {
    let linear = if at <= middle {
        0.5 * at / middle
    } else {
        0.5 + 0.5 * (at - middle) / (1.0 - middle)
    };
    let f = match blend {
        1 => at.powf(0.5_f64.ln() / middle.ln()),
        2 => ((std::f64::consts::PI * linear - std::f64::consts::FRAC_PI_2).sin() + 1.0) / 2.0,
        3 => (1.0 - (linear - 1.0).powi(2)).max(0.0).sqrt(),
        4 => 1.0 - (1.0 - linear * linear).max(0.0).sqrt(),
        5 => f64::from(u8::from(at >= middle)),
        _ => linear,
    };
    if f.is_finite() {
        f.clamp(0.0, 1.0)
    } else {
        linear
    }
}

/// A color `f` of the way from `a` to `b` (0..=255 RGB): in RGB, or around
/// the hue wheel counterclockwise (1) or clockwise (2), as GIMP does.
fn blended(space: i64, a: [f64; 3], b: [f64; 3], f: f64) -> [f64; 3] {
    if space == 0 {
        return [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f);
    }
    let [ha, sa, va] = hsv(a);
    let [hb, sb, vb] = hsv(b);
    let h = if space == 1 {
        let turn = if ha < hb { hb - ha } else { 1.0 - (ha - hb) };
        (ha + turn * f).rem_euclid(1.0)
    } else {
        let turn = if hb < ha { ha - hb } else { 1.0 - (hb - ha) };
        (ha - turn * f).rem_euclid(1.0)
    };
    rgb([h, sa + (sb - sa) * f, va + (vb - va) * f])
}

fn hsv([r, g, b]: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = [r, g, b].map(|c| c / 255.0);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let h = if delta <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    let s = if max > 0.0 { delta / max } else { 0.0 };
    [h, s, max]
}

fn rgb([h, s, v]: [f64; 3]) -> [f64; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let f = h.fract();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let [r, g, b] = match h as u32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    };
    [r, g, b].map(|c| (c * 255.0).clamp(0.0, 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(class: &str, items: Vec<(&str, Value)>) -> Value {
        Value::Object(Descriptor {
            class: class.into(),
            items: items.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        })
    }

    fn stop(location: i64, color: Value) -> Value {
        object(
            "Clrt",
            vec![
                ("Clr ", color),
                ("Type", Value::Enum("Clry".into(), "UsrS".into())),
                ("Lctn", Value::Integer(location)),
                ("Mdpn", Value::Integer(50)),
            ],
        )
    }

    fn rgb(r: f64, g: f64, b: f64) -> Value {
        object(
            "RGBC",
            vec![
                ("Rd  ", Value::Number(r)),
                ("Grn ", Value::Number(g)),
                ("Bl  ", Value::Number(b)),
            ],
        )
    }

    fn ramp(name: &str, form: &str, colors: Vec<Value>) -> Value {
        object(
            "Grdn",
            vec![(
                "Grad",
                object(
                    "Grdn",
                    vec![
                        ("Nm  ", Value::Text(format!("{name}\0"))),
                        ("GrdF", Value::Enum("GrdF".into(), form.into())),
                        ("Intr", Value::Number(4096.0)),
                        ("Clrs", Value::List(colors)),
                        (
                            "Trns",
                            Value::List(vec![
                                object(
                                    "TrnS",
                                    vec![
                                        ("Opct", Value::Unit("#Prc".into(), 100.0)),
                                        ("Lctn", Value::Integer(0)),
                                        ("Mdpn", Value::Integer(50)),
                                    ],
                                ),
                                object(
                                    "TrnS",
                                    vec![
                                        ("Opct", Value::Unit("#Prc".into(), 0.0)),
                                        ("Lctn", Value::Integer(4096)),
                                        ("Mdpn", Value::Integer(30)),
                                    ],
                                ),
                            ]),
                        ),
                    ],
                ),
            )],
        )
    }

    fn grd_file(items: Vec<Value>) -> Vec<u8> {
        let mut out = b"8BGR".to_vec();
        out.extend(5u16.to_be_bytes());
        out.extend(16u32.to_be_bytes());
        out.extend(crate::psd_vector::encode(&Descriptor {
            class: "null".into(),
            items: vec![("GrdL".into(), Value::List(items))],
        }));
        out
    }

    #[test]
    fn photoshop_gradients_keep_their_names_stops_and_fades() {
        let editor = object(
            "Clrt",
            vec![
                ("Type", Value::Enum("Clry".into(), "FrgC".into())),
                ("Lctn", Value::Integer(0)),
                ("Mdpn", Value::Integer(50)),
            ],
        );
        let file = grd_file(vec![
            ramp(
                "Ember",
                "CstS",
                vec![
                    stop(0, rgb(20.0, 0.0, 0.0)),
                    stop(2048, rgb(255.0, 90.0, 0.0)),
                    stop(4096, rgb(255.0, 240.0, 160.0)),
                ],
            ),
            ramp(
                "$$$/DefaultGradient/ForegroundToTransparent=Foreground to Transparent",
                "CstS",
                vec![editor, stop(4096, rgb(255.0, 255.0, 255.0))],
            ),
            ramp("Noise", "ClNs", vec![]),
            ramp("Ember", "CstS", vec![stop(0, rgb(0.0, 0.0, 0.0))]),
        ]);
        let imported = read(&file, "Gradients").unwrap();
        let names: Vec<_> = imported.gradients.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Ember", "Foreground to Transparent", "Ember 2"]);
        assert_eq!((imported.skipped, imported.approximated), (1, 1));
        let ember = &imported.gradients[0].ramp;
        assert_eq!(
            ember.color_stops(),
            [
                (0.0, [20, 0, 0]),
                (0.5, [255, 90, 0]),
                (1.0, [255, 240, 160])
            ]
        );
        // It fades out: opaque at the start, clear at the end.
        assert_eq!(ember.sample(0.0)[3], 255);
        assert_eq!(ember.sample(1.0)[3], 0);
        // The editor's foreground became black.
        assert_eq!(imported.gradients[1].ramp.color_stops()[0].1, [0, 0, 0]);
        // Old, cut-short and foreign files are refused.
        let mut old = file.clone();
        old[5] = 4;
        assert!(read(&old, "x").unwrap_err().contains("version 4"));
        assert!(read(&file[..40], "x").is_err());
        assert!(read(b"PK\x03\x04", "x").is_err());
    }

    /// One version 3 color stop: place, midpoint, model, values and kind.
    type Stop3 = (u32, u32, u16, [u16; 4], u16);

    /// A name, color stops, and opacity stops (place, midpoint, opacity).
    type Gradient3<'a> = (&'a [u8], &'a [Stop3], &'a [(u32, u32, u16)]);

    fn grd3_file(gap: usize, gradients: &[Gradient3]) -> Vec<u8> {
        let mut out = b"8BGR".to_vec();
        out.extend(3u16.to_be_bytes());
        out.extend((gradients.len() as u16).to_be_bytes());
        for (name, colors, opacities) in gradients {
            out.push(name.len() as u8);
            out.extend(*name);
            out.extend((colors.len() as u16).to_be_bytes());
            for (at, midpoint, model, values, kind) in *colors {
                out.extend(at.to_be_bytes());
                out.extend(midpoint.to_be_bytes());
                out.extend(model.to_be_bytes());
                out.extend(values.iter().flat_map(|v| v.to_be_bytes()));
                out.extend(kind.to_be_bytes());
            }
            out.extend((opacities.len() as u16).to_be_bytes());
            for (at, midpoint, opacity) in *opacities {
                out.extend(at.to_be_bytes());
                out.extend(midpoint.to_be_bytes());
                out.extend(opacity.to_be_bytes());
            }
            out.extend(std::iter::repeat_n(0, gap));
        }
        out
    }

    #[test]
    fn older_photoshop_gradients_keep_names_stops_colors_and_fades() {
        const MAX: u16 = u16::MAX;
        let files = |gap| {
            grd3_file(
                gap,
                &[
                    (
                        b"Sunset",
                        &[
                            (0, 50, 0, [MAX, 0, 0, 0], 0),
                            (1024, 25, 0, [0, 0x8080, 0, 0], 0),
                            (4096, 50, 0, [0, 0, MAX, 0], 0),
                        ],
                        &[(0, 50, 255), (4096, 50, 0)],
                    ),
                    (
                        b"Mod\xe8les",
                        &[
                            // HSB green, CMYK white and black, gray, Lab white.
                            (0, 50, 1, [21845, MAX, MAX, 0], 0),
                            (1000, 50, 2, [MAX, MAX, MAX, MAX], 0),
                            (2000, 50, 2, [MAX, MAX, MAX, 0], 0),
                            (3000, 50, 8, [5000, 0, 0, 0], 0),
                            (4096, 50, 7, [10000, 0, 0, 0], 0),
                        ],
                        &[],
                    ),
                    (
                        b"",
                        &[(0, 50, 0, [9; 4], 1), (4096, 50, 0, [9; 4], 2)],
                        &[(0, 50, 128)],
                    ),
                ],
            )
        };
        for gap in [6, 0, 2, 4, 40] {
            let imported = read(&files(gap), "Old").unwrap();
            let names: Vec<_> = imported.gradients.iter().map(|g| g.name.as_str()).collect();
            assert_eq!(names, ["Sunset", "Modèles", "Old"], "gap {gap}");
            assert_eq!((imported.skipped, imported.approximated), (0, 1));
            let sunset = &imported.gradients[0].ramp;
            assert_eq!(
                sunset.color_stops(),
                [(0.0, [255, 0, 0]), (0.25, [0, 128, 0]), (1.0, [0, 0, 255])]
            );
            assert_eq!(sunset.opacity_stops(), [(0.0, 1.0), (1.0, 0.0)]);
            // The second stop's midpoint is a quarter into its segment.
            let quarter = sunset.sample(0.0625)[0];
            assert!((126..=129).contains(&quarter), "{quarter}");
            let models: Vec<_> = imported.gradients[1]
                .ramp
                .color_stops()
                .iter()
                .map(|s| s.1)
                .collect();
            assert_eq!(models[..2], [[0, 255, 0], [255; 3]]);
            assert_eq!(models[2..4], [[0; 3], [128; 3]]);
            assert!(models[4].iter().all(|v| *v > 252), "{:?}", models[4]);
            let editor = &imported.gradients[2].ramp;
            assert_eq!(editor.color_stops(), [(0.0, [0; 3]), (1.0, [255; 3])]);
        }
    }

    #[test]
    fn damaged_older_gradients_keep_what_can_be_read_and_never_panic() {
        let color = |at| (at, 50, 0, [500; 4], 0);
        let stops = [color(0), color(4096)];
        let file = grd3_file(
            6,
            &[
                (b"One", &stops, &[(0, 50, 255)]),
                (b"Two", &stops, &[(0, 50, 255)]),
            ],
        );
        for cut in 0..file.len() {
            let _ = read(&file[..cut], "x");
        }
        for i in 0..file.len() {
            for flip in [0xFF, 0x80, 0x01] {
                let mut bad = file.clone();
                bad[i] ^= flip;
                let _ = read(&bad, "x");
            }
        }
        // Cut inside the second: the first still comes in.
        let imported = read(&file[..file.len() - 20], "x").unwrap();
        assert_eq!((imported.gradients.len(), imported.skipped), (1, 1));
        // A count beyond the file, an empty list, and an endless stop count.
        let mut more = file.clone();
        more[6..8].copy_from_slice(&[0xFF, 0xFF]);
        assert_eq!(read(&more, "x").unwrap().skipped, 65533);
        assert!(read(&grd3_file(6, &[]), "x").is_err());
        assert!(read(b"8BGR\0\x03\0\x01\x01A\xff\xff", "x").is_err());
    }

    /// Every gradient file in `DUDEL_GRADIENT_DIR`, read and described.
    #[test]
    #[ignore]
    fn real_gradient_files() {
        let dir = std::env::var("DUDEL_GRADIENT_DIR").expect("set DUDEL_GRADIENT_DIR");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            match read(&bytes, "file") {
                Ok(imported) => {
                    for preset in &imported.gradients {
                        let samples: Vec<_> = (0..=4)
                            .map(|i| preset.ramp.sample(f64::from(i) / 4.0))
                            .collect();
                        println!(
                            "{}: {} — {} stops {samples:?}",
                            path.display(),
                            preset.name,
                            preset.ramp.color_stops().len()
                        );
                    }
                    println!(
                        "  skipped {} approximated {}",
                        imported.skipped, imported.approximated
                    );
                }
                Err(error) => println!("{}: {error}", path.display()),
            }
        }
    }

    #[test]
    fn gimp_gradients_become_stops_with_their_midpoints() {
        let text = "GIMP Gradient\nName: Two tone\n2\n\
            0.000000 0.250000 0.500000 1 0 0 1 0 0 1 1 0 0\n\
            0.500000 0.600000 1.000000 0 0 1 1 1 1 1 0.5 0 0 0 0\n";
        let imported = read(text.as_bytes(), "file").unwrap();
        assert_eq!(imported.approximated, 0);
        let preset = &imported.gradients[0];
        assert_eq!(preset.name, "Two tone");
        assert_eq!(
            preset.ramp.color_stops(),
            [
                (0.0, [255, 0, 0]),
                (0.5, [0, 0, 255]),
                (1.0, [255, 255, 255])
            ]
        );
        assert_eq!(
            preset.ramp.opacity_stops(),
            [(0.0, 1.0), (0.5, 1.0), (1.0, 0.5)],
            "the first segment's end and the second's start share a stop"
        );
        // The first segment's midpoint sits halfway into it, so a quarter of
        // the way along is already half blended.
        let quarter = preset.ramp.sample(0.25);
        assert!((120..=135).contains(&quarter[0]), "{quarter:?}");
        // A curved, nameless gradient follows GIMP's curve: with its middle
        // at a quarter, it is half blended there.
        let curved = "GIMP Gradient\n1\n0 0.25 1 0 0 0 1 1 1 1 1 1 0\n";
        let imported = read(curved.as_bytes(), "Curvy").unwrap();
        assert_eq!(imported.gradients[0].name, "Curvy");
        assert_eq!(imported.approximated, 0);
        let quarter = imported.gradients[0].ramp.sample(0.25)[0];
        assert!((122..=134).contains(&quarter), "{quarter}");
        // Red to red counterclockwise around the hue wheel is a rainbow.
        let spectrum = "GIMP Gradient\n1\n0 0.5 1 1 0 0 1 1 0 0 1 0 1\n";
        let ramp = &read(spectrum.as_bytes(), "s").unwrap().gradients[0].ramp;
        assert_eq!(ramp.sample(0.0)[..3], [255, 0, 0]);
        let third = ramp.sample(1.0 / 3.0);
        assert!(
            third[1] > 240 && third[0] < 40 && third[2] < 40,
            "green: {third:?}"
        );
        let two_thirds = ramp.sample(2.0 / 3.0);
        assert!(
            two_thirds[2] > 240 && two_thirds[1] < 40,
            "blue: {two_thirds:?}"
        );
        // Clockwise goes the other way, through blue first.
        let clockwise = spectrum.replace("1 0 1\n", "1 0 2\n");
        let ramp = &read(clockwise.as_bytes(), "s").unwrap().gradients[0].ramp;
        assert!(ramp.sample(1.0 / 3.0)[2] > 240);
        // Step segments make a hard edge at the midpoint.
        let step = "GIMP Gradient\n1\n0 0.3 1 0 0 0 1 1 1 1 1 5 0\n";
        let ramp = &read(step.as_bytes(), "s").unwrap().gradients[0].ramp;
        assert_eq!(ramp.sample(0.29)[0], 0);
        assert_eq!(ramp.sample(0.31)[0], 255);
        for bad in [
            "GIMP Gradient\n0\n",
            "GIMP Gradient\n2\n0 0.5 1 0 0 0 1 1 1 1 1 0 0\n",
            "GIMP Gradient\n1\n0 0.5 1 0 0 0 1 1 1 1\n",
            "GIMP Gradient\n1\n0 0.5 1 0 0 0 1 1 NaN 1 1 0 0\n",
            "GIMP Gradient\n1\n0 0.5 1 0 0 0 1 1 1 1 1 9 0\n",
        ] {
            assert!(read(bad.as_bytes(), "x").is_err(), "{bad}");
        }
        // A thousand curved segments still fit the stop limit.
        let mut long = String::from("GIMP Gradient\n1000\n");
        for i in 0..1000 {
            let [a, b] = [i, i + 1].map(|n| f64::from(n) / 1000.0);
            let shade = f64::from(i % 2);
            long += &format!(
                "{a} {} {b} {shade} 0 0 1 {} 0 0 1 2 1\n",
                (a + b) / 2.0,
                1.0 - shade
            );
        }
        let ramp = &read(long.as_bytes(), "x").unwrap().gradients[0].ramp;
        assert!(ramp.color_stops().len() <= 1024);
    }
}
