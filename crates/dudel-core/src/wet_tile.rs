//! One 32 px tile's drying step (see `wet`), worked out a row at a time so
//! the compiler can do several pixels at once. The sums are those of the
//! plain pixel-by-pixel version in `Step::reference` (tests only), in the same
//! order, so the result is the same to the bit.
use crate::{pixels::Pixels, wet::TILE};
use std::collections::HashMap;

/// Wet tiles by tile column and row, each 32 x 32 water values.
pub(crate) type Tiles = HashMap<(u32, u32), Box<[f32]>>;

/// One tile's drying result.
pub(crate) struct TileStep {
    /// Its new pixels, or nothing when none changed.
    pub(crate) pixels: Vec<[u8; 4]>,
    pub(crate) water: Box<[f32]>,
    /// Whether any water is left.
    pub(crate) wet: bool,
}

/// What every tile of a layer shares.
pub(crate) struct Step<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) evaporation: f32,
    pub(crate) mobility: f32,
    pub(crate) along: (f32, f32),
    /// How strongly water flow carries paint along, and pushes it.
    pub(crate) flow: (f32, f32),
    pub(crate) alpha_locked: bool,
    pub(crate) pigment: bool,
    pub(crate) pixels: &'a Pixels,
    pub(crate) tiles: &'a Tiles,
}

/// Below this a pixel counts as dry.
const DRY: f32 = 0.01;
/// A tile's side with its one-pixel border.
const SIDE: usize = TILE + 2;
const AREA: usize = SIDE * SIDE;

/// A tile and its border, one plane per value. Outside the canvas the paint
/// is clear.
struct Sheet {
    bytes: [[u8; 4]; AREA],
    /// Straight colors.
    color: [[f32; AREA]; 3],
    /// Premultiplied paint: red, green, blue, alpha.
    paint: [[f32; AREA]; 4],
    /// Water, none outside the canvas: paint does not move there.
    damp: [f32; AREA],
}

type Row = [f32; TILE];

fn row(plane: &[f32; AREA], at: usize) -> &Row {
    plane[at..at + TILE].try_into().expect("a tile row")
}

// The arithmetic of a row, one small function per stage: on rows of a fixed
// length, without branches, the compiler works on several pixels at once.

fn each(value: impl Fn(usize) -> f32) -> Row {
    let mut out = [0.0; TILE];
    for (i, out) in out.iter_mut().enumerate() {
        *out = value(i);
    }
    out
}

/// `yes` or `no`, chosen by mask: an `if` between two loads becomes a jump.
#[inline(always)]
pub(crate) fn pick(first: bool, yes: f32, no: f32) -> f32 {
    let mask = u32::from(first).wrapping_neg();
    f32::from_bits(yes.to_bits() & mask | no.to_bits() & !mask)
}

/// Added to a small number this leaves its nearest whole number in the low
/// bits.
pub(crate) const WHOLE: f32 = 8_388_608.0;

/// Limit to 0 to 255 and round, halves up as `f32::round` does.
#[inline(always)]
fn byte(value: f32) -> u32 {
    (whole(value) + WHOLE).to_bits() & 255
}

/// `byte`, still as a number.
#[inline(always)]
pub(crate) fn whole(value: f32) -> f32 {
    let value = limit(value);
    let near = (value + WHOLE) - WHOLE;
    near + if value - near >= 0.5 { 1.0 } else { 0.0 }
}

#[inline(always)]
fn limit(value: f32) -> f32 {
    let value = if value > 0.0 { value } else { 0.0 };
    if value < 255.0 { value } else { 255.0 }
}

/// The share of paint two wet neighbors trade.
#[inline(never)]
fn trade(most: f32, w: &Row, wn: &Row) -> Row {
    each(|i| most * pick(w[i] < wn[i], w[i], wn[i]))
}

#[inline(never)]
fn spread(moved: &mut Row, rate: &Row, here: &Row, there: &Row) {
    for i in 0..TILE {
        moved[i] += rate[i] * (there[i] - here[i]);
    }
}

/// `Step::carried` for a row: above zero runs in, below zero runs out.
#[inline(never)]
fn carried(
    weight: f32,
    (carry, push): (f32, f32),
    [w, wn]: [&Row; 2],
    rate: &Row,
    here: &Row,
    there: &Row,
) -> Row {
    each(|i| {
        let gap = w[i] - wn[i];
        let out = gap > 0.0;
        let giver = pick(out, here[i], there[i]);
        let receiver = pick(out, there[i], here[i]);
        let size = gap.abs();
        let flow = weight * size * (carry + push * size);
        let flow = if flow < 0.12 { flow } else { 0.12 };
        let room = 255.0 - receiver;
        let room = if room > 0.0 { room } else { 0.0 } / 4.0;
        let flow = pick(flow * giver > room, room / giver, flow);
        let flow = pick(rate[i] > 0.0, flow, 0.0);
        pick(out, -flow, flow)
    })
}

#[inline(never)]
fn ride(moved: &mut Row, carried: &Row, here: &Row, there: &Row) {
    for i in 0..TILE {
        moved[i] += carried[i] * pick(carried[i] < 0.0, here[i], there[i]);
    }
}

/// Marks, above zero, where enough of a different color runs in to mix.
#[inline(never)]
fn differ(
    mixes: &mut Row,
    rate: &Row,
    carried: &Row,
    alpha: &Row,
    theirs: [&Row; 3],
    own: [&Row; 3],
) {
    for i in 0..TILE {
        let most = pick(rate[i] > carried[i], rate[i], carried[i]);
        let apart = |c: usize| (theirs[c][i] - own[c][i]).abs();
        let (r, g, b) = (apart(0), apart(1), apart(2));
        let far = if r > g { r } else { g };
        let far = if far > b { far } else { b };
        mixes[i] +=
            if alpha[i] * most >= 0.05 { 1.0 } else { 0.0 } * if far > 4.0 { 1.0 } else { 0.0 };
    }
}

/// One color channel after the step; clear pixels keep their hidden color.
#[inline(never)]
fn channel(here: &Row, moved: &Row, own: &Row, scale: &Row, alpha: &Row) -> [u32; TILE] {
    let mut out = [0; TILE];
    for i in 0..TILE {
        let value = (here[i] + moved[i]) * scale[i];
        out[i] = byte(if alpha[i] >= 0.5 { value } else { own[i] });
    }
    out
}

impl Step<'_> {
    fn neighbors(&self) -> [(isize, f32); 4] {
        let (x, y) = self.along;
        [(-1, x), (1, x), (-(SIDE as isize), y), (SIDE as isize, y)]
    }

    /// The next state of the tile at `key`, from the state before the step.
    pub(crate) fn tile(&self, key: (u32, u32)) -> TileStep {
        let (left, top) = (key.0 as usize * TILE, key.1 as usize * TILE);
        let right = (left + TILE).min(self.width);
        let bottom = (top + TILE).min(self.height);
        let (across, down) = (right - left, bottom - top);
        let (bl, bt) = (left.saturating_sub(1), top.saturating_sub(1));
        let (br, bb) = ((right + 1).min(self.width), (bottom + 1).min(self.height));
        let bytes = self.pixels.region(self.width, [bl, bt, br, bb]);
        let at = |x: usize, y: usize| (y + 1 - top) * SIDE + (x + 1 - left);

        let mut damp = [0.0f32; AREA];
        for y in bt..bb {
            let mut x = bl;
            while x < br {
                let count = (TILE - x % TILE).min(br - x);
                if let Some(t) = self.tiles.get(&((x / TILE) as u32, (y / TILE) as u32)) {
                    let from = (y % TILE) * TILE + x % TILE;
                    damp[at(x, y)..][..count].copy_from_slice(&t[from..from + count]);
                }
                x += count;
            }
        }
        // Outside the canvas the water is as beside it, so none flows there.
        let mut level = damp;
        for y in 0..down {
            let start = (y + 1) * SIDE;
            if left == 0 {
                level[start] = damp[start + 1];
            }
            if right == self.width {
                level[start + across + 1] = damp[start + across];
            }
        }
        for x in 1..=across {
            if top == 0 {
                level[x] = damp[SIDE + x];
            }
            if bottom == self.height {
                level[(down + 1) * SIDE + x] = damp[down * SIDE + x];
            }
        }
        let (water, wet) = self.water(&level, across, down);

        // Paint the same everywhere here and in the border has nowhere to
        // move: only the water changes. On a watercolor layer the water must
        // be even too, as its flow carries paint. The middle of a flat wash,
        // and water on bare paper, take this way.
        let first = &bytes[..4];
        let even = || {
            (bt..bb).all(|y| {
                damp[at(bl, y)..][..br - bl]
                    .iter()
                    .all(|w| *w == damp[at(bl, bt)])
            })
        };
        if bytes.chunks_exact(4).all(|p| p == first) && (self.flow == (0.0, 0.0) || even()) {
            return TileStep {
                pixels: Vec::new(),
                water,
                wet,
            };
        }

        let mut sheet = Sheet {
            bytes: [[0; 4]; AREA],
            color: [[0.0; AREA]; 3],
            paint: [[0.0; AREA]; 4],
            damp,
        };
        for (y, line) in (bt..bb).zip(bytes.chunks_exact((br - bl) * 4)) {
            let start = at(bl, y);
            for (i, p) in line.chunks_exact(4).enumerate() {
                let a = f32::from(p[3]) / 255.0;
                sheet.bytes[start + i] = [p[0], p[1], p[2], p[3]];
                for (c, value) in p[..3].iter().enumerate() {
                    sheet.color[c][start + i] = f32::from(*value);
                    sheet.paint[c][start + i] = f32::from(*value) * a;
                }
                sheet.paint[3][start + i] = f32::from(p[3]);
            }
        }
        let mut pixels = Vec::with_capacity(across * down);
        let mut changed = false;
        for y in 0..down {
            let start = (y + 1) * SIDE + 1;
            if self.still(&sheet, start, across) {
                pixels.extend_from_slice(&sheet.bytes[start..start + across]);
                continue;
            }
            let mut line = match (self.flow != (0.0, 0.0), self.pigment) {
                (false, false) => self.row::<false, false>(&sheet, start, across),
                (false, true) => self.row::<false, true>(&sheet, start, across),
                (true, false) => self.row::<true, false>(&sheet, start, across),
                (true, true) => self.row::<true, true>(&sheet, start, across),
            };
            let before = &sheet.bytes[start..start + across];
            if self.alpha_locked {
                for (pixel, old) in line.iter_mut().zip(before) {
                    pixel[3] = old[3];
                }
            }
            changed |= line[..across] != *before;
            pixels.extend_from_slice(&line[..across]);
        }
        if !changed {
            pixels = Vec::new();
        }
        TileStep { pixels, water, wet }
    }

    /// Whether no paint can move in a row: it is dry, or the paint in it and
    /// around it is all the same (and, where water carries paint, the water).
    fn still(&self, sheet: &Sheet, start: usize, across: usize) -> bool {
        let damp = &sheet.damp;
        if damp[start..start + across].iter().all(|w| *w == 0.0) {
            return true;
        }
        let lines = [start - SIDE, start, start + SIDE].map(|at| at - 1..at + across + 1);
        lines.iter().all(|l| {
            sheet.bytes[l.clone()]
                .iter()
                .all(|p| *p == sheet.bytes[start])
        }) && (self.flow == (0.0, 0.0)
            || lines
                .iter()
                .all(|l| damp[l.clone()].iter().all(|w| *w == damp[start])))
    }

    /// Water after the step: it spreads a little and evaporates.
    fn water(&self, level: &[f32; AREA], across: usize, down: usize) -> (Box<[f32]>, bool) {
        let mut water = vec![0.0f32; TILE * TILE].into_boxed_slice();
        let mut wet = false;
        for y in 0..down {
            let start = (y + 1) * SIDE + 1;
            let here = row(level, start);
            let mut flow = [0.0f32; TILE];
            for (offset, weight) in self.neighbors() {
                let there = row(level, start.wrapping_add_signed(offset));
                let share = 0.04 * weight;
                for i in 0..TILE {
                    flow[i] += share * (there[i] - here[i]);
                }
            }
            let out = &mut water[y * TILE..][..across];
            for (i, out) in out.iter_mut().enumerate() {
                let w = (here[i] + flow[i] - self.evaporation).max(0.0);
                *out = if w < DRY { 0.0 } else { w.min(1.0) };
                wet |= *out > 0.0;
            }
        }
        (water, wet)
    }

    /// One row of the tile's new pixels. `FLOW`: water carries paint.
    /// `PIGMENT`: different paints mix as pigments.
    fn row<const FLOW: bool, const PIGMENT: bool>(
        &self,
        sheet: &Sheet,
        start: usize,
        across: usize,
    ) -> [[u8; 4]; TILE] {
        let here = [0, 1, 2, 3].map(|c| row(&sheet.paint[c], start));
        let own = [0, 1, 2].map(|c| row(&sheet.color[c], start));
        let w = row(&sheet.damp, start);
        let mut moved = [[0.0f32; TILE]; 4];
        let mut mixes = [0.0f32; TILE];
        for (offset, weight) in self.neighbors() {
            let from = start.wrapping_add_signed(offset);
            let there = [0, 1, 2, 3].map(|c| row(&sheet.paint[c], from));
            let wn = row(&sheet.damp, from);
            // Paint moves only where both sides are wet, the same amount
            // each way, so none is made or lost.
            let rate = trade(self.mobility * weight, w, wn);
            for c in 0..4 {
                spread(&mut moved[c], &rate, here[c], there[c]);
            }
            let mut flow = [0.0f32; TILE];
            if FLOW {
                flow = carried(weight, self.flow, [w, wn], &rate, here[3], there[3]);
                for c in 0..4 {
                    ride(&mut moved[c], &flow, here[c], there[c]);
                }
            }
            if PIGMENT {
                let theirs = [0, 1, 2].map(|c| row(&sheet.color[c], from));
                differ(&mut mixes, &rate, &flow, there[3], theirs, own);
            }
        }
        let alpha = each(|i| limit(here[3][i] + moved[3][i]));
        let scale = each(|i| 255.0 / alpha[i]);
        let [r, g, b] = [0, 1, 2].map(|c| channel(here[c], &moved[c], own[c], &scale, &alpha));
        let mut out = [[0u8; 4]; TILE];
        for (i, out) in out.iter_mut().enumerate() {
            *out = (r[i] | g[i] << 8 | b[i] << 16 | byte(alpha[i]) << 24).to_le_bytes();
        }
        if PIGMENT {
            for i in 0..across {
                if mixes[i] > 0.0 && here[3][i] >= 0.5 && alpha[i] >= 0.5 {
                    let color = self.mixed(sheet, start + i, alpha[i]);
                    out[i][..3].copy_from_slice(&color);
                }
            }
        }
        out
    }

    /// The share of the giving side's paint that the flow carries between
    /// two wet neighbors, `gap` apart in water: out to a drier neighbor, in
    /// from a wetter one. Each pair computes the same amount from both
    /// sides, so paint is conserved. Capped so a pixel never sends out more
    /// than half its paint in one step, and to what the receiver has room
    /// for (shared by its four neighbors): paint past full coverage would be
    /// lost, thinning paint under a wash until the canvas showed as a pale
    /// rim. The function `carried` does the same for a whole row.
    fn carried(&self, weight: f32, gap: f32, giver: f32, receiver: f32) -> f32 {
        let (carry, push) = self.flow;
        let flow = (weight * gap.abs() * (carry + push * gap.abs())).min(0.12);
        let room = (255.0 - receiver).max(0.0) / 4.0;
        if flow * giver > room {
            room / giver
        } else {
            flow
        }
    }

    /// Different paint running in mixes as pigment does: what stays here,
    /// then each neighbor's paint in turn.
    fn mixed(&self, sheet: &Sheet, at: usize, alpha: f32) -> [u8; 3] {
        let straight = |i: usize| {
            let [r, g, b, _] = sheet.bytes[i];
            [r, g, b]
        };
        let (here, w) = (sheet.paint[3][at], sheet.damp[at]);
        let mut arrivals = [(0.0f32, [0u8; 3]); 8];
        let mut arrived = 0;
        for (offset, weight) in self.neighbors() {
            let from = at.wrapping_add_signed(offset);
            let (there, wn) = (sheet.paint[3][from], sheet.damp[from]);
            let rate = self.mobility * weight * w.min(wn);
            if rate <= 0.0 {
                continue;
            }
            arrivals[arrived] = (there * rate, straight(from));
            arrived += 1;
            if w < wn {
                let flow = self.carried(weight, w - wn, there, here);
                if flow > 0.0 {
                    arrivals[arrived] = (there * flow, straight(from));
                    arrived += 1;
                }
            }
        }
        let incoming: f32 = arrivals[..arrived].iter().map(|a| a.0).sum();
        let mut held = (alpha - incoming).max(0.0);
        let mut color = straight(at);
        for (amount, theirs) in &arrivals[..arrived] {
            if *amount < 0.05 {
                continue;
            }
            held += amount;
            color = crate::pigment::mix(color, *theirs, amount / held);
        }
        color
    }
}

/// The step worked out pixel by pixel, to check the quick version against.
#[cfg(test)]
impl Step<'_> {
    pub(crate) fn reference(&self, key: (u32, u32)) -> TileStep {
        let Step {
            width,
            height,
            evaporation,
            mobility,
            along: (along_x, along_y),
            flow: (carry, push),
            alpha_locked,
            pigment,
            pixels,
            ..
        } = *self;
        let (left, top) = (key.0 as usize * TILE, key.1 as usize * TILE);
        let (right, bottom) = ((left + TILE).min(width), (top + TILE).min(height));
        // The tile with a one-pixel border, premultiplied.
        let (bl, bt) = (left.saturating_sub(1), top.saturating_sub(1));
        let (br, bb) = ((right + 1).min(width), (bottom + 1).min(height));
        let (bw, bh) = (br - bl, bb - bt);
        let bytes = pixels.region(width, [bl, bt, br, bb]);
        // Premultiplied once; every pixel is read up to five times.
        let lifted: Vec<[f32; 4]> = bytes
            .chunks_exact(4)
            .map(|p| {
                let a = f32::from(p[3]) / 255.0;
                [
                    f32::from(p[0]) * a,
                    f32::from(p[1]) * a,
                    f32::from(p[2]) * a,
                    f32::from(p[3]),
                ]
            })
            .collect();
        debug_assert_eq!(lifted.len(), bw * bh);
        let around = |x: usize, y: usize| lifted[(y - bt) * bw + (x - bl)];
        // Water over the same bordered area: a few tile lookups per row
        // instead of one per neighbor.
        let mut damp = vec![0.0f32; bw * bh];
        for y in bt..bb {
            let mut x = bl;
            while x < br {
                let count = (TILE - x % TILE).min(br - x);
                if let Some(t) = self.tiles.get(&((x / TILE) as u32, (y / TILE) as u32)) {
                    let from = (y % TILE) * TILE + x % TILE;
                    let to = (y - bt) * bw + (x - bl);
                    damp[to..to + count].copy_from_slice(&t[from..from + count]);
                }
                x += count;
            }
        }
        let tile = &self.tiles[&key];
        let mut out = Vec::with_capacity((right - left) * (bottom - top));
        let mut water = vec![0.0f32; TILE * TILE].into_boxed_slice();
        let mut wet = false;
        let mut changed = false;
        for y in top..bottom {
            for x in left..right {
                let w = tile[(y - top) * TILE + (x - left)];
                let here = around(x, y);
                let mut moved = [0.0f32; 4];
                // Paint arriving from each neighbor, for mixing as pigment.
                let mut arrivals = [[0.0f32; 4]; 8];
                let mut arrived = 0;
                let mut water_flow = 0.0;
                for (dx, dy, weight) in [
                    (-1i64, 0i64, along_x),
                    (1, 0, along_x),
                    (0, -1, along_y),
                    (0, 1, along_y),
                ] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        continue;
                    }
                    let wn = damp[(ny as usize - bt) * bw + (nx as usize - bl)];
                    // Paint moves only where both sides are wet, the same
                    // amount each way, so none is made or lost.
                    let rate = mobility * weight * w.min(wn);
                    if rate > 0.0 {
                        let there = around(nx as usize, ny as usize);
                        for c in 0..4 {
                            moved[c] += rate * (there[c] - here[c]);
                        }
                        arrivals[arrived] = there.map(|v| v * rate);
                        arrived += 1;
                        // Carried by the flow: out to a drier wet neighbor,
                        // in from a wetter one. Each pair computes the same
                        // amount from both sides, so paint is conserved.
                        let gap = w - wn;
                        // Capped so a pixel never sends out more than half
                        // its paint in one step, and to what the receiver
                        // has room for (shared by its four neighbors): paint
                        // past full coverage would be lost, thinning paint
                        // under a wash until the canvas showed as a pale rim.
                        let (from, receiver) = if gap > 0.0 {
                            (&here, &there)
                        } else {
                            (&there, &here)
                        };
                        let mut flow = (weight * gap.abs() * (carry + push * gap.abs())).min(0.12);
                        let room = (255.0 - receiver[3]).max(0.0) / 4.0;
                        if flow * from[3] > room {
                            flow = room / from[3];
                        }
                        if flow > 0.0 {
                            let sign = if gap > 0.0 { -1.0 } else { 1.0 };
                            for c in 0..4 {
                                moved[c] += sign * flow * from[c];
                            }
                            if gap < 0.0 {
                                arrivals[arrived] = there.map(|v| v * flow);
                                arrived += 1;
                            }
                        }
                    }
                    water_flow += 0.04 * weight * (wn - w);
                }
                let mut pixel = [0u8; 4];
                let alpha = (here[3] + moved[3]).clamp(0.0, 255.0);
                if alpha >= 0.5 {
                    let scale = 255.0 / alpha;
                    for c in 0..3 {
                        pixel[c] = ((here[c] + moved[c]) * scale).round().clamp(0.0, 255.0) as u8;
                    }
                    pixel[3] = alpha.round() as u8;
                    // Different paint running in mixes as pigment does: what
                    // stays here, then each neighbor's paint in turn.
                    let straight = |v: &[f32; 4]| {
                        let a = v[3] / 255.0;
                        [0, 1, 2].map(|c| (v[c] / a).round().clamp(0.0, 255.0) as u8)
                    };
                    let own = (pigment && here[3] >= 0.5).then(|| straight(&here));
                    if let Some(own) = own
                        && arrivals[..arrived].iter().any(|a| {
                            a[3] >= 0.05 && {
                                let theirs = straight(a);
                                (0..3).any(|c| theirs[c].abs_diff(own[c]) > 4)
                            }
                        })
                    {
                        let incoming: f32 = arrivals[..arrived].iter().map(|a| a[3]).sum();
                        let mut held = (alpha - incoming).max(0.0);
                        let mut color = own;
                        for arrival in &arrivals[..arrived] {
                            if arrival[3] < 0.05 {
                                continue;
                            }
                            held += arrival[3];
                            color =
                                crate::pigment::mix(color, straight(arrival), arrival[3] / held);
                        }
                        pixel[..3].copy_from_slice(&color);
                    }
                } else {
                    // Clear: keep the hidden color.
                    let p = &bytes[((y - bt) * bw + (x - bl)) * 4..][..4];
                    pixel = [p[0], p[1], p[2], 0];
                }
                if alpha_locked {
                    pixel[3] = bytes[((y - bt) * bw + (x - bl)) * 4 + 3];
                }
                changed |= pixel[..] != bytes[((y - bt) * bw + (x - bl)) * 4..][..4];
                out.push(pixel);
                let w = (w + water_flow - evaporation).max(0.0);
                let w = if w < DRY { 0.0 } else { w.min(1.0) };
                wet |= w > 0.0;
                water[(y - top) * TILE + (x - left)] = w;
            }
        }
        TileStep {
            pixels: if changed { out } else { Vec::new() },
            water,
            wet,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small repeatable noise.
    struct Noise(u64);
    impl Noise {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn unit(&mut self) -> f32 {
            (self.next() % 10_001) as f32 / 10_000.0
        }
    }

    /// Every kind of paint, water and layer, on canvases whose edges cut
    /// tiles: the quick step gives the plain one's pixels and water exactly.
    #[test]
    fn rows_dry_exactly_as_pixel_by_pixel() {
        let mut noise = Noise(7);
        let mut changed = 0;
        for round in 0..240 {
            let (width, height) = (
                33 + (noise.next() % 70) as usize,
                1 + (noise.next() % 80) as usize,
            );
            let palette: Vec<[u8; 4]> = (0..4)
                .map(|_| {
                    let n = noise.next();
                    let alpha = [0, 1, 2, 90, 200, 254, 255][(noise.next() % 7) as usize];
                    [n as u8, (n >> 8) as u8, (n >> 16) as u8, alpha]
                })
                .collect();
            let blocks = 1 + (noise.next() % 12) as usize;
            let grainy = round % 3 == 0;
            let mut bytes = Vec::with_capacity(width * height * 4);
            for y in 0..height {
                for x in 0..width {
                    let mut p = palette[(x / blocks + y / blocks * 3) % 4];
                    if grainy {
                        let n = noise.next();
                        p = [
                            p[0] ^ (n as u8 & 7),
                            p[1],
                            p[2] ^ (n >> 8) as u8,
                            p[3] ^ (n >> 16) as u8,
                        ];
                    }
                    bytes.extend_from_slice(&p);
                }
            }
            let mut doc = crate::document::Document::new(width, height);
            doc.layers[0]
                .pixels
                .writer()
                .write_region(width, [0, 0, width, height], &bytes);
            let mut tiles = Tiles::new();
            let level = noise.unit();
            for ty in 0..height.div_ceil(TILE) {
                for tx in 0..width.div_ceil(TILE) {
                    if noise.next().is_multiple_of(6) {
                        continue;
                    }
                    let mut water = vec![0.0f32; TILE * TILE].into_boxed_slice();
                    for y in 0..TILE.min(height - ty * TILE) {
                        for x in 0..TILE.min(width - tx * TILE) {
                            water[y * TILE + x] = match round % 4 {
                                0 => level,
                                1 => noise.unit(),
                                2 => (level + (x as f32 - y as f32) * 0.01).clamp(0.0, 1.0),
                                _ if noise.next().is_multiple_of(5) => 0.0,
                                _ => 1.0,
                            };
                        }
                    }
                    tiles.insert((tx as u32, ty as u32), water);
                }
            }
            for (flow, pigment) in [
                ((0.0, 0.0), false),
                ((0.0, 0.0), true),
                ((0.15, 0.2), true),
                ((0.3, 0.0), true),
                ((0.0, 0.3), false),
            ] {
                let step = Step {
                    width,
                    height,
                    evaporation: 0.004 + 0.012 * noise.unit(),
                    mobility: 0.24 * (1.0 - 0.5 * noise.unit()),
                    along: [(1.0, 1.0), (1.4, 0.6), (0.83, 1.17)][round % 3],
                    flow,
                    alpha_locked: round % 5 == 0,
                    pigment,
                    pixels: &doc.layers[0].pixels,
                    tiles: &tiles,
                };
                for key in tiles.keys() {
                    let (quick, plain) = (step.tile(*key), step.reference(*key));
                    assert!(
                        quick.pixels == plain.pixels,
                        "pixels, round {round} {flow:?} {pigment}"
                    );
                    let bits = |w: &[f32]| w.iter().map(|w| w.to_bits()).collect::<Vec<_>>();
                    assert!(
                        bits(&quick.water) == bits(&plain.water),
                        "water, round {round}"
                    );
                    assert_eq!(quick.wet, plain.wet);
                    changed += usize::from(!plain.pixels.is_empty());
                }
            }
        }
        assert!(changed > 1000, "most tiles changed: {changed}");
    }
}
