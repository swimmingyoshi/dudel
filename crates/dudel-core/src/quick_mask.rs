//! Quick mask: the selection painted as a temporary layer.
//!
//! Entering puts a translucent tinted layer (red, unless the artist chose
//! another color) on top of the stack whose layer
//! mask is the selection turned inside out: where a pixel is selected the
//! mask hides the tint, where it is not the tint shows. Every brush, eraser,
//! fill and gradient that paints a layer mask therefore edits the
//! selection. Leaving turns the mask back into a selection and removes the
//! layer. The layer is never saved or exported: callers strip it from
//! snapshots with [`strip`].
use crate::document::{Document, Layer, LayerId};

pub const NAME: &str = "Quick mask";
/// The tint over the parts that are not selected, until another is chosen.
pub const TINT: [u8; 3] = [235, 40, 40];
pub const OPACITY: f32 = 0.5;
/// Mask value that selects (hides the tint); its opposite deselects.
pub const SELECT: u8 = 0;
pub const DESELECT: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Step {
    /// Put the quick mask layer on top, made from the selection.
    Enter {
        layer: LayerId,
        mask: LayerId,
        #[serde(default = "red")]
        tint: [u8; 3],
    },
    /// Turn the quick mask layer back into a selection and remove it.
    Leave { layer: LayerId },
}

fn red() -> [u8; 3] {
    TINT
}

pub const ANIMATION_BLOCKER: &str = "Quick mask doesn't work in animations yet";

/// Apply `step` to `doc`. Returns whether the document changed.
pub fn apply(
    doc: &mut Document,
    step: Step,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<bool, String> {
    match step {
        Step::Enter { layer, mask, tint } => enter(doc, layer, mask, tint, cancel).map(|()| true),
        Step::Leave { layer } => leave(doc, layer, cancel),
    }
}

fn enter(
    doc: &mut Document,
    id: LayerId,
    mask_id: LayerId,
    tint: [u8; 3],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(), String> {
    if doc.animation.is_some() {
        return Err(ANIMATION_BLOCKER.into());
    }
    if doc.layers.iter().any(|l| l.id == id) {
        return Err("Layer identity is already present".into());
    }
    let [width, height] = [doc.width, doc.height];
    let coverage = match (&doc.selection_mask, doc.selection) {
        (Some(selection), _) => {
            let mut bytes = Vec::with_capacity(width * height);
            for y in 0..height {
                crate::fill::check_cancel(cancel)?;
                for x in 0..width {
                    bytes.push(DESELECT - selection.at(x, y));
                }
            }
            crate::layer_mask::Mask::from_coverage(width, height, &bytes, cancel)?
        }
        (None, Some(rect)) => {
            crate::layer_mask::Mask::generate(width, height, DESELECT, cancel, |x, y| {
                Ok(if rect.contains(x, y) {
                    SELECT
                } else {
                    DESELECT
                })
            })?
        }
        // Nothing selected: tinted all over, so painting picks what to select.
        (None, None) => crate::layer_mask::Mask::new(width, height, DESELECT)?,
    };
    doc.layers.push(Layer {
        id,
        name: NAME.into(),
        opacity: OPACITY,
        mask: Some(crate::layer_mask::LayerMask {
            id: mask_id,
            enabled: true,
            linked: true,
            coverage,
        }),
        pixels: crate::pixels::Pixels::solid(width, height, opaque(tint)),
        ..Default::default()
    });
    doc.active = doc.layers.len() - 1;
    // Layer masks need the masked document format.
    doc.version = 2;
    // A selection would clip strokes into the quick mask itself.
    doc.selection = None;
    doc.selection_mask = None;
    Ok(())
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

/// Give the quick mask layer at `index` another tint. Only its color
/// changes, never its mask, so what is selected stays. Whether it did.
pub fn retint(doc: &mut Document, index: usize, tint: [u8; 3]) -> bool {
    let (width, height) = (doc.width, doc.height);
    let Some(layer) = doc.layers.get_mut(index) else {
        return false;
    };
    // The layer is one color all over.
    if layer.pixels.is_empty() || layer.pixels.rgba(0) == opaque(tint) {
        return false;
    }
    layer.pixels = crate::pixels::Pixels::solid(width, height, opaque(tint));
    true
}

fn leave(
    doc: &mut Document,
    id: LayerId,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<bool, String> {
    let index = doc
        .layers
        .iter()
        .position(|l| l.id == id)
        .ok_or("Quick mask is no longer open")?;
    let selection = selection(doc, &doc.layers[index], cancel)?;
    doc.selection = selection.as_ref().and_then(|m| m.bounds());
    doc.selection_mask = selection;
    doc.layers.remove(index);
    if doc.layers.is_empty() {
        doc.layers
            .push(Layer::raster("Layer 1".into(), doc.width, doc.height));
    }
    doc.active = doc.active.min(doc.layers.len() - 1);
    unmasked_format(doc);
    Ok(true)
}

/// Back to the plain format when no layer mask is left, so a file saved
/// after quick mask is the one that would have been saved without it.
fn unmasked_format(doc: &mut Document) {
    if doc.layers.iter().all(|l| l.mask.is_none()) {
        doc.version = 1;
    }
}

/// What `layer`, a quick mask, would select; None when nothing.
pub fn selection(
    doc: &Document,
    layer: &Layer,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Option<crate::selection_mask::Mask>, String> {
    let mask = layer.mask.as_ref().ok_or("The quick mask lost its mask")?;
    if mask.coverage.dimensions() != [doc.width, doc.height] {
        return Err("The quick mask no longer fits the canvas".into());
    }
    if mask.coverage.painted_bounds().is_none() && mask.coverage.default_value() == DESELECT {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(doc.width * doc.height);
    for y in 0..doc.height {
        crate::fill::check_cancel(cancel)?;
        for x in 0..doc.width {
            bytes.push(DESELECT - mask.coverage.at(x, y));
        }
    }
    let selection =
        crate::selection_mask::Mask::from_coverage_control(doc.width, doc.height, bytes, cancel)?;
    Ok(selection.bounds().map(|_| selection))
}

/// Remove the quick mask layers `ids` from a copy meant for a file, keeping
/// the same layer active where it can.
pub fn strip(doc: &mut Document, ids: &[LayerId]) {
    if ids.is_empty() || !doc.layers.iter().any(|l| ids.contains(&l.id)) {
        return;
    }
    let active = doc.layers.get(doc.active).map(|l| l.id);
    doc.layers.retain(|l| !ids.contains(&l.id));
    if doc.layers.is_empty() {
        doc.layers
            .push(Layer::raster("Layer 1".into(), doc.width, doc.height));
    }
    doc.active = active
        .and_then(|id| doc.layers.iter().position(|l| l.id == id))
        .unwrap_or(doc.layers.len() - 1);
    unmasked_format(doc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Selection;

    fn doc() -> Document {
        Document::new(40, 30)
    }
    fn enter_step() -> (LayerId, Step) {
        let layer = LayerId::new();
        (
            layer,
            Step::Enter {
                layer,
                mask: LayerId::new(),
                tint: TINT,
            },
        )
    }

    #[test]
    fn a_rectangle_selection_goes_in_and_comes_back_unchanged() {
        let mut doc = doc();
        let before = doc.layers.len();
        let rect = Selection {
            left: 5,
            top: 4,
            right: 20,
            bottom: 17,
        };
        doc.selection = Some(rect);
        let (layer, step) = enter_step();
        assert!(apply(&mut doc, step, None).unwrap());
        assert_eq!(doc.layers.len(), before + 1);
        assert_eq!(doc.active, before);
        assert!(doc.selection.is_none() && doc.selection_mask.is_none());
        let top = &doc.layers[doc.active];
        assert_eq!(top.name, NAME);
        let coverage = &top.mask.as_ref().unwrap().coverage;
        assert_eq!(coverage.at(6, 5), SELECT);
        assert_eq!(coverage.at(25, 5), DESELECT);
        assert_eq!(top.pixels.rgba(0), opaque(TINT));

        apply(&mut doc, Step::Leave { layer }, None).unwrap();
        assert_eq!(doc.layers.len(), before);
        assert_eq!(doc.selection, Some(rect));
        let mask = doc.selection_mask.as_ref().unwrap();
        for y in 0..30 {
            for x in 0..40 {
                assert_eq!(mask.at(x, y), if rect.contains(x, y) { 255 } else { 0 });
            }
        }
    }

    #[test]
    fn soft_edges_survive_the_round_trip() {
        let mut doc = doc();
        let coverage: Vec<u8> = (0..40 * 30).map(|i| (i % 256) as u8).collect();
        let soft = crate::selection_mask::Mask::from_coverage(40, 30, coverage).unwrap();
        doc.selection = soft.bounds();
        doc.selection_mask = Some(soft.clone());
        let (layer, step) = enter_step();
        apply(&mut doc, step, None).unwrap();
        apply(&mut doc, Step::Leave { layer }, None).unwrap();
        assert!(doc.selection_mask.as_ref().unwrap() == &soft);
    }

    #[test]
    fn nothing_selected_starts_all_tinted_and_leaves_nothing_selected() {
        let mut doc = doc();
        let (layer, step) = enter_step();
        apply(&mut doc, step, None).unwrap();
        let top = doc.layers.last().unwrap();
        assert_eq!(top.mask.as_ref().unwrap().coverage.at(10, 10), DESELECT);
        apply(&mut doc, Step::Leave { layer }, None).unwrap();
        assert!(doc.selection.is_none() && doc.selection_mask.is_none());
    }

    #[test]
    fn another_tint_changes_only_the_color() {
        let mut doc = doc();
        doc.selection = Some(Selection {
            left: 5,
            top: 4,
            right: 20,
            bottom: 17,
        });
        let layer = LayerId::new();
        let step = Step::Enter {
            layer,
            mask: LayerId::new(),
            tint: [0, 90, 250],
        };
        apply(&mut doc, step, None).unwrap();
        let index = doc.active;
        assert_eq!(doc.layers[index].pixels.rgba(7), [0, 90, 250, 255]);
        let coverage = |doc: &Document| -> Vec<u8> {
            let mask = &doc.layers[index].mask.as_ref().unwrap().coverage;
            (0..1200).map(|i| mask.at(i % 40, i / 40)).collect()
        };
        let before = coverage(&doc);
        assert!(!retint(&mut doc, index, [0, 90, 250]));
        assert!(retint(&mut doc, index, [20, 200, 60]));
        assert_eq!(doc.layers[index].pixels.rgba(1199), [20, 200, 60, 255]);
        assert_eq!(coverage(&doc), before);
        assert!(!retint(&mut doc, 99, TINT));
        apply(&mut doc, Step::Leave { layer }, None).unwrap();
        assert_eq!(doc.selection.unwrap().left, 5);
        // A step written before the tint could be chosen is red.
        let old = serde_json::to_string(&step).unwrap();
        let old = old.replace(",\"tint\":[0,90,250]", "");
        let Step::Enter { tint, .. } = serde_json::from_str(&old).unwrap() else {
            panic!("{old}");
        };
        assert_eq!(tint, TINT);
    }

    #[test]
    fn painting_the_mask_selects_what_was_painted() {
        let mut doc = doc();
        let (layer, step) = enter_step();
        apply(&mut doc, step, None).unwrap();
        {
            let top = doc.layers.last_mut().unwrap();
            let mut writer = top.mask.as_mut().unwrap().coverage.writer();
            for y in 10..12 {
                for x in 3..9 {
                    writer.set(x, y, SELECT);
                }
            }
        }
        apply(&mut doc, Step::Leave { layer }, None).unwrap();
        assert_eq!(
            doc.selection,
            Some(Selection {
                left: 3,
                top: 10,
                right: 9,
                bottom: 12
            })
        );
    }

    #[test]
    fn animations_refuse_and_a_missing_layer_reports() {
        let mut doc = doc();
        doc.animation = Some(Default::default());
        let (_, step) = enter_step();
        assert_eq!(apply(&mut doc, step, None).unwrap_err(), ANIMATION_BLOCKER);
        let mut doc = self::doc();
        assert!(
            apply(
                &mut doc,
                Step::Leave {
                    layer: LayerId::new()
                },
                None
            )
            .is_err()
        );
    }

    #[test]
    fn strip_removes_only_the_quick_mask_and_keeps_the_active_layer() {
        let mut doc = doc();
        let first = doc.layers[0].id;
        let (layer, step) = enter_step();
        apply(&mut doc, step, None).unwrap();
        let mut copy = doc.clone();
        strip(&mut copy, &[layer]);
        assert_eq!(copy.layers.len(), 1);
        assert_eq!(copy.layers[copy.active].id, first);
        assert_eq!(copy.version, 1);
        assert!(copy.validate_metadata().is_ok());
        doc.active = 0;
        strip(&mut doc, &[layer]);
        assert_eq!(doc.layers[doc.active].id, first);
    }
}
