//! A wet dab on a run of pixels, for layers that mix as plain color: the
//! sums `dab_rows::blend_rows` does for one pixel, worked out for up to 32 at
//! once so the compiler can do several together. Every result is the same to
//! the bit (`rows_paint_exactly_as_pixel_by_pixel`).
use crate::{
    dab_bands::{BAND, Run},
    dab_rows::NOT_GLAZED,
    document::water_lift,
    wet_tile::{WHOLE, pick, whole},
};

type Row = [f32; BAND];
/// Red, green, blue and alpha, one row each.
type Planes = [Row; 4];

/// What a wet dab is the same for all over.
pub(crate) struct WetDab {
    pub(crate) color: [u8; 3],
    /// How much pigment and water it carries.
    pub(crate) load: f32,
    pub(crate) wetness: f32,
    pub(crate) alpha_locked: bool,
}

impl WetDab {
    /// Paint a run. `damp` is the water already there (none when empty) and
    /// `source(x)` the premultiplied paint around column `x`. False, with
    /// nothing changed, for a run with paint this cannot continue.
    pub(crate) fn paint(
        &self,
        run: &mut Run,
        damp: &[f32],
        source: impl Fn(usize) -> [f32; 4],
    ) -> bool {
        let count = run.values.len();
        if run
            .states
            .iter()
            .any(|state| (0.0..=1.0).contains(&state.1))
        {
            return false;
        }
        let (mut a, mut ceiling, mut water) = ([0.0; BAND], [0.0; BAND], [0.0; BAND]);
        for (i, value) in run.values.iter().enumerate() {
            (a[i], ceiling[i]) = *value;
        }
        water[..damp.len()].copy_from_slice(damp);
        let mut paint: Planes = [[0.0; BAND]; 4];
        for (i, pixel) in run.pixels.chunks_exact(4).enumerate() {
            for c in 0..4 {
                paint[c][i] = f32::from(pixel[c]);
            }
        }
        for (i, state) in run.states.iter_mut().enumerate() {
            if state.1 < 0.0 && a[i] > 0.0 {
                let pixel = &run.pixels[i * 4..i * 4 + 4];
                *state = (pixel.try_into().unwrap(), NOT_GLAZED);
            }
        }
        let strength = strengths(&a, &ceiling);
        if water.iter().any(|v| *v > 0.0) {
            let mut around: Planes = [[0.0; BAND]; 4];
            for i in 0..count {
                for (plane, value) in around.iter_mut().zip(source(run.x + i)) {
                    plane[i] = value;
                }
            }
            mix(
                &mut paint,
                &around,
                &a,
                &strength,
                &water,
                self.alpha_locked,
            );
        }
        if self.load < 1.0 && !self.alpha_locked {
            lift(&mut paint[3], &a, &strength, self.load);
        }
        let mut delivered = a;
        for v in &mut delivered {
            *v *= self.load;
        }
        let color = self.color.map(f32::from);
        if self.alpha_locked {
            tint(&mut paint, &delivered, color);
        } else {
            cover(&mut paint, &delivered, color);
        }
        for (i, pixel) in run.pixels.chunks_exact_mut(4).enumerate() {
            if a[i] > 0.0 {
                for c in 0..4 {
                    pixel[c] = (paint[c][i] + WHOLE).to_bits() as u8;
                }
            }
        }
        for (i, left) in run.returned.iter_mut().enumerate() {
            *left = if a[i] > 0.0 {
                strength[i].min(1.0) * self.wetness
            } else {
                0.0
            };
        }
        true
    }
}

#[inline(never)]
fn strengths(a: &Row, ceiling: &Row) -> Row {
    let mut out = [0.0; BAND];
    for i in 0..BAND {
        let most = pick(
            ceiling[i] > f32::MIN_POSITIVE,
            ceiling[i],
            f32::MIN_POSITIVE,
        );
        out[i] = a[i] / most;
    }
    out
}

/// `blend_brush::mix` where the dab lands on wet paint.
#[inline(never)]
fn mix(paint: &mut Planes, around: &Planes, a: &Row, strength: &Row, damp: &Row, locked: bool) {
    let mut amount = [0.0; BAND];
    let mut alpha = [0.0; BAND];
    let mut after = [0.0; BAND];
    for i in 0..BAND {
        let run = damp[i] * strength[i];
        amount[i] = pick(run < 1.0, run, 1.0) * 0.7;
        alpha[i] = paint[3][i] / 255.0;
        after[i] = alpha[i] + (around[3][i] - alpha[i]) * amount[i];
    }
    for c in 0..3 {
        let (paint, around) = (&mut paint[c], &around[c]);
        for i in 0..BAND {
            let now = paint[i] / 255.0 * alpha[i];
            let mixed = now + (around[i] - now) * amount[i];
            let mixes = (a[i] > 0.0) & (damp[i] > 0.0) & (after[i] * 255.0 >= 0.5);
            paint[i] = pick(mixes, whole(mixed / after[i] * 255.0), paint[i]);
        }
    }
    if !locked {
        for i in 0..BAND {
            // Fully clear keeps its hidden color and loses its alpha.
            let left = pick(after[i] * 255.0 >= 0.5, whole(after[i] * 255.0), 0.0);
            let mixes = (a[i] > 0.0) & (damp[i] > 0.0);
            paint[3][i] = pick(mixes, left, paint[3][i]);
        }
    }
}

/// Clear water lifts a little of what is there.
#[inline(never)]
fn lift(alpha: &mut Row, a: &Row, strength: &Row, load: f32) {
    if water_lift(1.0, load) <= 0.0 {
        return;
    }
    for i in 0..BAND {
        let left = whole(alpha[i] * (1.0 - water_lift(strength[i], load)));
        alpha[i] = pick(a[i] > 0.0, left, alpha[i]);
    }
}

/// `document::paint_pixel`.
#[inline(never)]
fn cover(paint: &mut Planes, a: &Row, color: [f32; 3]) {
    let mut old = [0.0; BAND];
    let mut new = [0.0; BAND];
    for i in 0..BAND {
        old[i] = paint[3][i] / 255.0;
        new[i] = a[i] + old[i] * (1.0 - a[i]);
    }
    for c in 0..3 {
        let (paint, color) = (&mut paint[c], color[c]);
        for i in 0..BAND {
            let value = whole((color * a[i] + paint[i] * old[i] * (1.0 - a[i])) / new[i]);
            paint[i] = pick(a[i] > 0.0, value, paint[i]);
        }
    }
    for i in 0..BAND {
        paint[3][i] = pick(a[i] > 0.0, whole(new[i] * 255.0), paint[3][i]);
    }
}

/// `document::paint_pixel` with the transparency locked.
#[inline(never)]
fn tint(paint: &mut Planes, a: &Row, color: [f32; 3]) {
    let [red, green, blue, alpha] = paint;
    for (paint, color) in [red, green, blue].into_iter().zip(color) {
        for i in 0..BAND {
            let value = whole(color * a[i] + paint[i] * (1.0 - a[i]));
            paint[i] = pick((a[i] > 0.0) & (alpha[i] > 0.0), value, paint[i]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{paint_pixel, round_byte};

    #[test]
    fn rows_paint_exactly_as_pixel_by_pixel() {
        let mut seed = 7u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for case in 0..6000 {
            let count = 1 + (random() * 32.0) as usize;
            let dab = WetDab {
                color: [0; 3].map(|_| (random() * 256.0) as u8),
                load: [0.0, 1.0, random() * 0.3, random()][case % 4],
                wetness: random(),
                alpha_locked: case % 3 == 0,
            };
            let mut some = |chance: f32| if random() < chance { random() } else { 0.0 };
            let ceiling = 0.05 + 0.95 * some(0.9);
            let values: Vec<_> = (0..count)
                .map(|_| (some(0.8).min(ceiling), ceiling))
                .collect();
            let damp: Vec<_> = (0..count).map(|_| some(0.7) * 1.2).collect();
            let around: Vec<[f32; 4]> = (0..count)
                .map(|_| {
                    let alpha = some(0.8);
                    [
                        some(1.0) * alpha,
                        some(0.8) * alpha,
                        some(0.8) * alpha,
                        alpha,
                    ]
                })
                .collect();
            let bytes: Vec<u8> = (0..count * 4)
                .map(|_| [0, 255, (some(1.0) * 256.0) as u8][(some(1.0) * 3.0) as usize])
                .collect();
            let mut pixels = bytes.clone();
            let mut states = vec![([0; 4], -1.0); count];
            let mut returned = vec![0.0; count];
            let mut run = Run {
                x: 0,
                y: 0,
                values: &values,
                states: &mut states,
                pixels: &mut pixels,
                returned: &mut returned,
            };
            assert!(dab.paint(&mut run, &damp, |x| around[x]));
            for i in 0..count {
                let before = &bytes[i * 4..i * 4 + 4];
                let mut pixel = before.to_vec();
                let (a, ceiling) = values[i];
                let mut left = 0.0;
                if a > 0.0 {
                    let strength = a / ceiling;
                    if damp[i] > 0.0 {
                        let amount = (damp[i] * strength).min(1.0) * 0.7;
                        crate::blend_brush::mix(
                            &mut pixel,
                            around[i],
                            amount,
                            dab.alpha_locked,
                            false,
                        );
                    }
                    if dab.load < 1.0 && !dab.alpha_locked {
                        let lift = water_lift(strength, dab.load);
                        pixel[3] = round_byte(f32::from(pixel[3]) * (1.0 - lift));
                    }
                    paint_pixel(&mut pixel, a * dab.load, dab.color, false, dab.alpha_locked);
                    left = strength.min(1.0) * dab.wetness;
                    assert_eq!((&states[i].0[..], states[i].1), (before, NOT_GLAZED));
                } else {
                    assert_eq!(states[i].1, -1.0);
                }
                assert_eq!(pixels[i * 4..i * 4 + 4], pixel, "case {case}, pixel {i}");
                assert_eq!(returned[i].to_bits(), f32::to_bits(left), "case {case}");
            }
        }
    }

    #[test]
    fn round_byte_rounds_as_the_library_does() {
        let library = |v: f32| v.round().clamp(0.0, 255.0) as u8;
        let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.0, 1e30, -3.0];
        for v in odd {
            assert_eq!(round_byte(v), library(v), "{v}");
        }
        for half in 0..=512 {
            let middle = (half as f32 * 0.5).to_bits();
            for bits in middle.saturating_sub(50)..middle + 50 {
                let v = f32::from_bits(bits);
                assert_eq!(round_byte(v), library(v), "{v}");
                assert_eq!(whole(v) as u8, library(v), "{v}");
            }
        }
    }
}
