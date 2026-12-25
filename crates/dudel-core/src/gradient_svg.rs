//! Gradients kept as SVG, as Krita saves its stop gradients: a
//! `linearGradient` named by its id, with a `stop` for each color. Files are
//! not trusted: nothing they refer to is opened, entities of their own are
//! not expanded, and sizes are limited.

use crate::gradient_import::{Imported, MAX_GRADIENTS};
use crate::library::GradientPreset;
use crate::psd_vector::Gradient;
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};

/// Largest SVG read for its gradients.
pub const MAX_SVG: usize = 4 << 20;
/// Most stops a gradient holds (`Gradient::validate`).
const MAX_STOPS: usize = 1024;
/// Attributes looked at on one element.
const MAX_ATTRIBUTES: usize = 64;

/// Whether the bytes are XML text rather than one of the other formats.
pub(crate) fn looks_like_xml(bytes: &[u8]) -> bool {
    without_mark(bytes).trim_ascii_start().starts_with(b"<")
}

fn without_mark(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// Whether an SVG file is there for its gradients: it holds some, and
/// nothing that draws.
pub fn only_gradients(bytes: &[u8]) -> bool {
    looks_like_xml(bytes)
        && parse(bytes).is_ok_and(|file| !file.draws && !file.imported.gradients.is_empty())
}

pub(crate) fn read(bytes: &[u8]) -> Result<Imported, String> {
    let file = parse(bytes)?;
    if file.imported.gradients.is_empty() && file.imported.skipped == 0 {
        return Err("This SVG file holds no gradients".into());
    }
    Ok(file.imported)
}

struct File {
    imported: Imported,
    /// It holds shapes, pictures, text or anything else to show.
    draws: bool,
}

/// The gradient whose stops are being read.
#[derive(Default)]
struct Open {
    /// How many elements it is inside.
    depth: usize,
    name: String,
    colors: Vec<(f64, [f64; 3], f64)>,
    opacities: Vec<(f64, f64, f64)>,
    /// A stop could not be read.
    broken: bool,
    /// A stop follows the editor's colors.
    editor_colors: bool,
}

fn parse(bytes: &[u8]) -> Result<File, String> {
    if bytes.len() > MAX_SVG {
        return Err("This SVG file is too large to hold only gradients (over 4 MB)".into());
    }
    let text = std::str::from_utf8(without_mark(bytes)).map_err(|_| "This SVG file isn't text")?;
    let damaged = || "This SVG file is damaged".to_string();
    let mut reader = Reader::from_str(text);
    let mut file = File {
        imported: Imported::default(),
        draws: false,
    };
    let mut depth = 0usize;
    let mut open: Option<Open> = None;
    // Inside notes about the file, which may hold anything.
    let mut notes: Option<usize> = None;
    let mut seen_root = false;
    loop {
        let (element, holds_more) = match reader.read_event().map_err(|_| damaged())? {
            Event::Start(element) => (element, true),
            Event::Empty(element) => (element, false),
            Event::End(_) => {
                depth = depth.checked_sub(1).ok_or_else(damaged)?;
                if let Some(done) = open.take_if(|open| open.depth == depth) {
                    finish(done, &mut file.imported);
                }
                notes.take_if(|notes| *notes == depth);
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let local = element.local_name();
        let name = local.as_ref();
        if !seen_root {
            if name != b"svg" {
                return Err("This file is XML, but not an SVG".into());
            }
            seen_root = true;
        }
        match name {
            _ if notes.is_some() => {}
            b"linearGradient" | b"radialGradient" => {
                // One without stops only points at another gradient.
                if holds_more && open.is_none() {
                    open = Some(Open {
                        depth,
                        name: attribute(&element, "id").unwrap_or_default(),
                        ..Open::default()
                    });
                }
            }
            b"stop" => {
                if let Some(open) = open.as_mut().filter(|open| open.depth + 1 == depth) {
                    add_stop(open, &element);
                }
            }
            b"metadata" => {
                if holds_more {
                    notes = Some(depth);
                }
            }
            b"svg" | b"defs" | b"color-profile" | b"title" | b"desc" | b"style" | b"namedview" => {}
            _ => file.draws = true,
        }
        depth += usize::from(holds_more);
    }
    if depth != 0 || !seen_root {
        return Err("This SVG file is cut short".into());
    }
    Ok(file)
}

fn finish(open: Open, imported: &mut Imported) {
    if open.colors.is_empty() && !open.broken {
        return;
    }
    if open.broken || imported.gradients.len() >= MAX_GRADIENTS {
        imported.skipped += 1;
        return;
    }
    let mut opacities = open.opacities;
    // Fully opaque gradients keep one opacity stop.
    if opacities.iter().all(|o| o.1 == 1.0) {
        opacities = vec![(0.0, 1.0, 0.5)];
    }
    match Gradient::from_stops(open.colors, opacities) {
        Ok(ramp) => {
            imported.approximated += usize::from(open.editor_colors);
            imported.gradients.push(GradientPreset {
                name: open.name.chars().filter(|c| !c.is_control()).collect(),
                ramp,
            });
        }
        Err(_) => imported.skipped += 1,
    }
}

fn attribute(element: &BytesStart, wanted: &str) -> Option<String> {
    let mut attributes = element.attributes();
    // Looking for repeated names takes longer the more there are.
    attributes
        .with_checks(false)
        .take(MAX_ATTRIBUTES)
        .filter_map(Result::ok)
        .find(|a| a.key.as_ref() == wanted.as_bytes())
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(|value| value.trim().to_string())
}

fn add_stop(open: &mut Open, element: &BytesStart) {
    if open.broken || open.colors.len() >= MAX_STOPS {
        open.broken = true;
        return;
    }
    let style = attribute(element, "style").unwrap_or_default();
    // A style wins over an attribute of the same name, as in CSS.
    let property = |name: &str| {
        style
            .rsplit(';')
            .filter_map(|part| part.split_once(':'))
            .filter(|(key, _)| key.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim().to_string())
            .next()
            .or_else(|| attribute(element, name))
    };
    let Some(color) = property("stop-color").map_or(Some(BLACK), |text| color(&text)) else {
        open.broken = true;
        return;
    };
    let opacity = property("stop-opacity").and_then(|text| share(&text));
    let last = open.colors.last().map_or(0.0, |stop| stop.0);
    // A stop is never before the one ahead of it.
    let at = attribute(element, "offset")
        .and_then(|text| share(&text))
        .unwrap_or(0.0)
        .max(last);
    let follows = attribute(element, "krita:stop-type")
        .is_some_and(|kind| matches!(kind.as_str(), "foreground-stop" | "background-stop"));
    open.editor_colors |= follows || color.current;
    open.colors.push((at, color.rgb, 0.5));
    open.opacities
        .push((at, color.alpha * opacity.unwrap_or(1.0), 0.5));
}

/// A number or a percentage as 0 to 1.
fn share(text: &str) -> Option<f64> {
    let (number, whole) = match text.strip_suffix('%') {
        Some(number) => (number, 100.0),
        None => (text, 1.0),
    };
    let value: f64 = number.trim().parse().ok()?;
    value.is_finite().then_some((value / whole).clamp(0.0, 1.0))
}

#[derive(Clone, Copy)]
struct Color {
    rgb: [f64; 3],
    alpha: f64,
    /// `currentColor`: whatever the drawing around it uses.
    current: bool,
}

const BLACK: Color = Color {
    rgb: [0.0; 3],
    alpha: 1.0,
    current: false,
};

fn color(text: &str) -> Option<Color> {
    let text = text.to_ascii_lowercase();
    // Krita writes the sRGB color first, then the same one in its profile.
    let text = text.split("icc-color(").next()?.trim();
    if let Some(digits) = text.strip_prefix('#') {
        let digits = digits
            .chars()
            .map(|c| c.to_digit(16))
            .collect::<Option<Vec<_>>>()?;
        let parts: Vec<f64> = match digits.len() {
            3 | 4 => digits.iter().map(|d| f64::from(d * 17)).collect(),
            6 | 8 => digits
                .chunks_exact(2)
                .map(|d| f64::from(d[0] * 16 + d[1]))
                .collect(),
            _ => return None,
        };
        return Some(Color {
            rgb: [parts[0], parts[1], parts[2]],
            alpha: parts.get(3).map_or(1.0, |a| a / 255.0),
            ..BLACK
        });
    }
    if let Some(inside) = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<&str> = inside
            .split([',', ' ', '/'])
            .filter(|part| !part.is_empty())
            .collect();
        if !(3..=4).contains(&parts.len()) {
            return None;
        }
        let mut rgb = [0.0; 3];
        for (value, part) in rgb.iter_mut().zip(&parts) {
            *value = if part.ends_with('%') {
                share(part)? * 255.0
            } else {
                let number: f64 = part.parse().ok()?;
                number.is_finite().then_some(number.clamp(0.0, 255.0))?
            };
        }
        return Some(Color {
            rgb,
            alpha: parts.get(3).map_or(Some(1.0), |a| share(a))?,
            ..BLACK
        });
    }
    match text {
        "currentcolor" => Some(Color {
            current: true,
            ..BLACK
        }),
        "transparent" => Some(Color {
            alpha: 0.0,
            ..BLACK
        }),
        _ => NAMED
            .iter()
            .find(|(name, _)| *name == text)
            .map(|(_, hex)| {
                let [_, r, g, b] = hex.to_be_bytes();
                Color {
                    rgb: [r, g, b].map(f64::from),
                    ..BLACK
                }
            }),
    }
}

/// The colors CSS names.
#[rustfmt::skip]
const NAMED: [(&str, u32); 148] = [
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4), ("azure", 0xF0FFFF), ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4), ("black", 0x000000), ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF), ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887), ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E), ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C), ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9), ("darkgreen", 0x006400), ("darkgrey", 0xA9A9A9),
    ("darkkhaki", 0xBDB76B), ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00), ("darkorchid", 0x9932CC), ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F), ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F), ("darkslategrey", 0x2F4F4F), ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3), ("deeppink", 0xFF1493), ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC), ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700), ("goldenrod", 0xDAA520), ("gray", 0x808080),
    ("green", 0x008000), ("greenyellow", 0xADFF2F), ("grey", 0x808080),
    ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082), ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA), ("lavenderblush", 0xFFF0F5), ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6), ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF), ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90), ("lightgrey", 0xD3D3D3), ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899), ("lightslategrey", 0x778899), ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6), ("magenta", 0xFF00FF), ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA), ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC), ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD), ("navy", 0x000080),
    ("oldlace", 0xFDF5E6), ("olive", 0x808000), ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500), ("orangered", 0xFF4500), ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98), ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F), ("pink", 0xFFC0CB), ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xFF0000), ("rosybrown", 0xBC8F8F), ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072), ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE), ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F), ("steelblue", 0x4682B4), ("tan", 0xD2B48C),
    ("teal", 0x008080), ("thistle", 0xD8BFD8), ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0), ("violet", 0xEE82EE), ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5), ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gradient_import::read;

    /// As `KoStopGradient::saveSvgGradient` in Krita 5 writes them.
    const KRITA: &str = r##"<svg xmlns:krita="http://krita.org/namespaces/svg/krita" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
 <defs>
  <color-profile name="Rec2020" xlink:href="C:/secret/profile.icc" local="00ff"/>
 </defs>
 <linearGradient id="Dusk &amp; dawn" gradientUnits="objectBoundingBox" spreadMethod="pad">
  <stop stop-color="#14213d" offset="0" krita:stop-type="color-stop" stop-opacity="1"/>
  <stop stop-color="#fca311 icc-color(Rec2020, 0.9, 0.6, 0.2)" offset="0.25" krita:stop-type="color-stop" stop-opacity="0.501961"/>
  <stop stop-color="#ffffff" offset="1" krita:stop-type="color-stop" stop-opacity="0"/>
 </linearGradient>
</svg>
"##;

    fn svg(inside: &str) -> String {
        format!("<svg xmlns='http://www.w3.org/2000/svg'>{inside}</svg>")
    }

    #[test]
    fn a_krita_gradient_keeps_its_name_stops_and_opacity() {
        for text in [
            KRITA.to_string(),
            format!("\u{feff}<?xml version='1.0'?>{KRITA}"),
        ] {
            let imported = read(text.as_bytes(), "file").unwrap();
            assert_eq!((imported.skipped, imported.approximated), (0, 0));
            assert_eq!(imported.gradients.len(), 1);
            let preset = &imported.gradients[0];
            assert_eq!(preset.name, "Dusk & dawn");
            assert_eq!(
                preset.ramp.color_stops(),
                [
                    (0.0, [0x14, 0x21, 0x3d]),
                    (0.25, [0xfc, 0xa3, 0x11]),
                    (1.0, [255; 3])
                ]
            );
            assert_eq!(
                preset.ramp.opacity_stops(),
                [(0.0, 1.0), (0.25, 0.501961), (1.0, 0.0)]
            );
            assert!(only_gradients(text.as_bytes()));
        }
        let follows = KRITA.replacen("color-stop\" stop", "foreground-stop\" stop", 1);
        let imported = read(follows.as_bytes(), "file").unwrap();
        assert_eq!(imported.approximated, 1);
        assert_eq!(
            imported.gradients[0].ramp.color_stops()[0].1,
            [0x14, 0x21, 0x3d]
        );
    }

    #[test]
    fn styles_percentages_and_every_way_to_write_a_color() {
        let text = svg("<defs><g/><linearGradient id='a'>\
             <stop offset='10%' style='stop-color: #F00; stop-opacity: 50%'/>\
             <stop offset='0.2' stop-color='red' stop-opacity='1' style='stop-color:rgb(0, 128 ,255)'/>\
             <stop offset='.1' stop-color='rgb(0%, 50%, 100%)'><title>x</title></stop>\
             <stop offset='90%' stop-color='CornflowerBlue'/>\
             <stop offset='700%' stop-color='#00ff0080'/>\
             </linearGradient>\
             <radialGradient id='a'><stop stop-color='rgba(1 2 3 / 0.5)'/><stop offset='1'/></radialGradient>\
             <linearGradient id='only a reference' href='#a'/>\
             <linearGradient id='another' href='file:///etc/passwd'></linearGradient>\
             <linearGradient id='odd'><stop stop-color='var(--x)'/></linearGradient>\
             <linearGradient><stop stop-color='currentColor'/></linearGradient></defs>");
        let imported = read(text.as_bytes(), "Fallback").unwrap();
        let names: Vec<_> = imported.gradients.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["a", "a 2", "Fallback"]);
        assert_eq!((imported.skipped, imported.approximated), (1, 1));
        let ramp = &imported.gradients[0].ramp;
        assert_eq!(
            ramp.color_stops(),
            [
                (0.1, [255, 0, 0]),
                (0.2, [0, 128, 255]),
                // Never before the one ahead of it: a hard edge.
                (0.2, [0, 128, 255]),
                (0.9, [100, 149, 237]),
                (1.0, [0, 255, 0]),
            ]
        );
        let opacity: Vec<_> = ramp.opacity_stops().iter().map(|o| o.1).collect();
        assert_eq!(opacity, [0.5, 1.0, 1.0, 1.0, 128.0 / 255.0]);
        let round = &imported.gradients[1].ramp;
        assert_eq!(round.color_stops(), [(0.0, [1, 2, 3]), (1.0, [0; 3])]);
        assert_eq!(round.sample(0.0)[3], 128);
    }

    #[test]
    fn drawings_are_told_from_gradient_files() {
        let gradient = "<linearGradient id='a'><stop/><stop offset='1'/></linearGradient>";
        assert!(only_gradients(svg(gradient).as_bytes()));
        let noted = format!("<metadata><rdf><Work/></rdf></metadata><title>t</title>{gradient}");
        assert!(only_gradients(svg(&noted).as_bytes()));
        for shape in [
            "<rect width='1'/>",
            "<g><path d='M0 0'/></g>",
            "<text>x</text>",
        ] {
            let drawing = svg(&format!("<defs>{gradient}</defs>{shape}"));
            assert!(!only_gradients(drawing.as_bytes()), "{shape}");
            // Chosen on purpose, its gradients still come in.
            assert_eq!(read(drawing.as_bytes(), "x").unwrap().gradients.len(), 1);
        }
        assert!(!only_gradients(svg("").as_bytes()));
        let error = read(svg("<rect/>").as_bytes(), "x").unwrap_err();
        assert_eq!(error, "This SVG file holds no gradients");
        let error = read(b"<html><body></body></html>", "x").unwrap_err();
        assert!(error.contains("not an SVG"), "{error}");
    }

    #[test]
    fn damaged_and_hostile_files_are_refused_or_limited() {
        for cut in 0..KRITA.len() - 1 {
            let _ = read(&KRITA.as_bytes()[..cut], "x");
        }
        for i in 0..KRITA.len() {
            for value in [0, b'<', b'"', 0xFF] {
                let mut bad = KRITA.as_bytes().to_vec();
                bad[i] = value;
                let _ = read(&bad, "x");
            }
        }
        let cut = &KRITA[..KRITA.len() - 10];
        assert!(read(cut.as_bytes(), "x").unwrap_err().contains("SVG"));
        // Entities are never expanded, their own or from another file.
        let entities = "<!DOCTYPE svg [<!ENTITY a 'aaaa'><!ENTITY b '&a;&a;'>\
             <!ENTITY c SYSTEM 'file:///etc/passwd'>]>\
             <svg><linearGradient id='&b;&c;'><stop/></linearGradient></svg>";
        let imported = read(entities.as_bytes(), "Safe").unwrap();
        assert_eq!(imported.gradients[0].name, "Safe");
        // Endless stops, gradients and attributes, and numbers that are none.
        let stops = "<stop/>".repeat(1025);
        let long = svg(&format!("<linearGradient>{stops}</linearGradient>"));
        assert!(read(long.as_bytes(), "x").is_err());
        let many = svg(&"<linearGradient id='n'><stop/></linearGradient>".repeat(300));
        let imported = read(many.as_bytes(), "x").unwrap();
        assert_eq!((imported.gradients.len(), imported.skipped), (256, 44));
        let attributes: String = (0..50_000).map(|i| format!(" a{i}='1'")).collect();
        let wide = svg(&format!(
            "<linearGradient><stop{attributes}/><stop offset='NaN' stop-opacity='inf'/></linearGradient>"
        ));
        let imported = read(wide.as_bytes(), "x").unwrap();
        assert_eq!(imported.gradients[0].ramp.color_stops()[1].0, 0.0);
        let huge = svg(&" ".repeat(MAX_SVG));
        assert!(read(huge.as_bytes(), "x").unwrap_err().contains("4 MB"));
    }

    #[test]
    fn named_colors_are_in_order_and_once() {
        assert!(NAMED.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
