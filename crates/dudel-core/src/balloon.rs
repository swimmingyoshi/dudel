//! Speech balloons around text layers: a shape behind the words, drawn with
//! them, so that the balloon grows and moves as the text is edited. Everything
//! is measured in text space, along the lines and down across them, so the
//! balloon turns and scales with its text.
use crate::pixels::Pixels;

/// The most padding, line width and tail length, in canvas pixels.
pub const MAX_SIZE: f64 = 2000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// An ellipse, for speech.
    #[default]
    Oval,
    /// A box with round corners.
    Rounded,
    /// A scalloped cloud, for thoughts. Its tail is a trail of small bubbles.
    Cloud,
    /// A spiky burst, for shouts.
    Burst,
    /// A plain rectangle, for captions and narration.
    Caption,
}

impl Shape {
    pub const ALL: [Shape; 5] = [
        Shape::Oval,
        Shape::Rounded,
        Shape::Cloud,
        Shape::Burst,
        Shape::Caption,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Shape::Oval => "Speech",
            Shape::Rounded => "Rounded box",
            Shape::Cloud => "Thought",
            Shape::Burst => "Shout",
            Shape::Caption => "Caption",
        }
    }
}

/// Where the tail points: an angle in text space, 0° along the lines and 90°
/// down across them, and how far its tip reaches past the balloon's edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Tail {
    pub angle: f64,
    pub length: f64,
    /// How far the tail's middle swings sideways, as a share of its run
    /// from root to tip, -1 to 1: positive turns it clockwise of the way
    /// it points. 0 is straight.
    #[serde(default, skip_serializing_if = "is_straight")]
    pub bend: f64,
}

/// Most a tail can bend, either way.
pub const MAX_BEND: f64 = 1.0;

fn is_straight(bend: &f64) -> bool {
    *bend == 0.0
}

/// A point on the quadratic curve from `a` through control `c` to `b`.
fn curve(a: [f64; 2], c: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    [
        u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0],
        u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1],
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Balloon {
    pub shape: Shape,
    /// Room between the text and the balloon's edge.
    pub padding: f64,
    /// The edge's width; 0 leaves it out.
    pub line: f64,
    pub fill: [u8; 3],
    pub line_color: [u8; 3],
    /// Written even when there is none: a missing tail reads as the default
    /// balloon's, which has one.
    pub tail: Option<Tail>,
    /// A blank line in the text starts another balloon, joined to the one
    /// before it in one outline. The last one has the tail, or the first
    /// when it points up.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
}

impl Default for Balloon {
    fn default() -> Self {
        Self {
            shape: Shape::Oval,
            padding: 16.0,
            line: 3.0,
            fill: [255; 3],
            line_color: [0; 3],
            tail: Some(Tail {
                angle: 120.0,
                length: 40.0,
                ..Default::default()
            }),
            joined: false,
        }
    }
}

impl Balloon {
    /// A balloon sized for text `size` pixels tall.
    pub fn for_size(size: f64) -> Self {
        Self {
            padding: (size * 0.4).clamp(2.0, MAX_SIZE).round(),
            line: (size * 0.06).clamp(1.0, MAX_SIZE).round(),
            tail: Some(Tail {
                angle: 120.0,
                length: (size * 0.9).clamp(4.0, MAX_SIZE).round(),
                ..Default::default()
            }),
            ..Self::default()
        }
    }

    pub fn valid(&self) -> bool {
        let size = |v: f64| (0.0..=MAX_SIZE).contains(&v);
        size(self.padding)
            && size(self.line)
            && self
                .tail
                .is_none_or(|t| size(t.length) && t.angle.is_finite() && t.bend.abs() <= MAX_BEND)
    }

    pub fn scaled(&self, scale: f64) -> Self {
        Self {
            padding: (self.padding * scale).min(MAX_SIZE),
            line: (self.line * scale).min(MAX_SIZE),
            tail: self.tail.map(|t| Tail {
                length: (t.length * scale).min(MAX_SIZE),
                ..t
            }),
            ..*self
        }
    }
}

/// The balloon's outline for a text box `extent` long and tall, as a signed
/// distance in text space: negative inside.
pub struct Outline {
    balloon: Balloon,
    center: [f64; 2],
    /// Half the size of the box the body is fitted around, padding included.
    half: [f64; 2],
    /// The body's ellipse radii, for the oval, cloud and burst.
    radii: [f64; 2],
    bumps: Vec<([f64; 2], f64)>,
    spikes: Vec<[f64; 2]>,
    tail: Vec<[f64; 2]>,
    trail: Vec<([f64; 2], f64)>,
    /// Boxes around the tail and the burst's spikes, to skip them quickly
    /// for points far away.
    tail_box: [f64; 4],
    spike_box: [f64; 4],
    /// The tail's middle line: where it starts, the curve's control point
    /// and the tip.
    spine: Option<[[f64; 2]; 3]>,
    /// The balloons joined to this one, and the necks between them, which
    /// keep them in one piece where they don't overlap.
    others: Vec<Outline>,
    necks: Vec<[[f64; 2]; 4]>,
    /// Whether this is the first of the joined balloons rather than the last.
    first: bool,
}

/// Whether a tail at `angle` leaves the first of several joined balloons.
fn points_up(angle: f64) -> bool {
    angle.to_radians().sin() < -1e-6
}

/// What a patch of points needs of each joined balloon's body.
type Hints = Vec<(Near, Vec<usize>)>;

/// What a patch of points needs of a balloon's body: see `Outline::near`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Near {
    /// Work it out for each point.
    Exact,
    /// All at least this far outside, which is over one half.
    Beyond(f64),
    /// All well inside, past the edge line: plain fill.
    Filled,
}

/// The box around `points`, `[left, top, right, bottom]`.
fn box_around(points: &[[f64; 2]]) -> [f64; 4] {
    points.iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[l, t, r, b], p| [l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1])],
    )
}

/// The square of how far `p` is from `rect`; 0 inside it.
fn squared_from_box(p: [f64; 2], rect: [f64; 4]) -> f64 {
    let dx = (rect[0] - p[0]).max(p[0] - rect[2]).max(0.0);
    let dy = (rect[1] - p[1]).max(p[1] - rect[3]).max(0.0);
    dx * dx + dy * dy
}

/// Whether a part whose distance is at least `root(squared) - minus` is
/// surely further than `need`, so leaving it out can't change a distance
/// below one half. The margin outweighs any rounding in `hypot`.
fn surely_beyond(squared: f64, minus: f64, need: f64) -> bool {
    let reach = need + minus;
    reach <= 0.0 && squared > 0.0 || reach > 0.0 && squared > reach * reach * (1.0 + 1e-9) + 1e-9
}

impl Outline {
    pub fn new(balloon: &Balloon, extent: [f64; 2]) -> Self {
        Self::around(balloon, [0.0, 0.0, extent[0], extent[1]])
    }

    /// One outline around several boxes of text, `[left, top, right,
    /// bottom]` in text space: a balloon for each, joined to the next. The
    /// last has the tail, or the first when it points up.
    pub fn joined(balloon: &Balloon, boxes: &[[f64; 4]]) -> Self {
        let first = balloon.tail.is_some_and(|tail| points_up(tail.angle));
        let split = if first {
            boxes.split_first()
        } else {
            boxes.split_last()
        };
        let Some((own, rest)) = split else {
            return Self::new(balloon, [0.0; 2]);
        };
        let mut outline = Self::around(balloon, *own);
        outline.first = first;
        let plain = Balloon {
            tail: None,
            ..*balloon
        };
        outline.others = rest.iter().map(|b| Self::around(&plain, *b)).collect();
        let small = |o: &Self| o.radii[0].min(o.radii[1]);
        let mut all: Vec<&Self> = outline.others.iter().collect();
        all.insert(if first { 0 } else { all.len() }, &outline);
        let neck = |pair: &[&Self]| {
            let [a, b] = [pair[0].center, pair[1].center];
            let run = [b[0] - a[0], b[1] - a[1]];
            let long = run[0].hypot(run[1]);
            let half = (small(pair[0]).min(small(pair[1])) * 0.28).max(2.0);
            let side = [-run[1] / long * half, run[0] / long * half];
            (long > 1e-9).then(|| {
                [
                    [a[0] - side[0], a[1] - side[1]],
                    [b[0] - side[0], b[1] - side[1]],
                    [b[0] + side[0], b[1] + side[1]],
                    [a[0] + side[0], a[1] + side[1]],
                ]
            })
        };
        let necks = all.windows(2).filter_map(neck).collect();
        outline.necks = necks;
        outline
    }

    fn around(balloon: &Balloon, [left, top, right, bottom]: [f64; 4]) -> Self {
        let pad = balloon.padding;
        let half = [(right - left) / 2.0 + pad, (bottom - top) / 2.0 + pad];
        let center = [(left + right) / 2.0, (top + bottom) / 2.0];
        // An ellipse through the padded box's corners, with its proportions.
        let radii = half.map(|h| h * std::f64::consts::SQRT_2);
        let mut outline = Self {
            balloon: *balloon,
            center,
            half,
            radii,
            bumps: Vec::new(),
            spikes: Vec::new(),
            tail: Vec::new(),
            trail: Vec::new(),
            tail_box: [0.0; 4],
            spike_box: [0.0; 4],
            spine: None,
            others: Vec::new(),
            necks: Vec::new(),
            first: false,
        };
        let small = radii[0].min(radii[1]).max(1.0);
        match balloon.shape {
            Shape::Cloud => {
                let bump = (small * 0.3).max(2.0);
                let count = ((perimeter(radii) / (bump * 1.4)).round() as usize).clamp(6, 64);
                outline.bumps = (0..count)
                    .map(|i| {
                        let turn = std::f64::consts::TAU * i as f64 / count as f64;
                        // Every other bump a little smaller, as drawn by hand.
                        let r = bump * if i % 2 == 0 { 1.0 } else { 0.85 };
                        (outline.on_ellipse(turn, 1.0), r)
                    })
                    .collect();
            }
            Shape::Burst => {
                let spike = (small * 0.18).max(3.0);
                let count = ((perimeter(radii) / (spike * 2.2)).round() as usize).clamp(10, 48);
                let count = count + count % 2;
                outline.spikes = (0..count)
                    .map(|i| {
                        let turn = std::f64::consts::TAU * (i as f64 + 0.5) / count as f64;
                        // Points of uneven length, from a fixed pattern.
                        let out = 1.0 + 0.25 * f64::from([1.0f32, 0.6, 0.85, 0.5, 0.95][i % 5]);
                        let reach = if i % 2 == 0 { out } else { 0.92 };
                        outline.on_ellipse(turn, reach)
                    })
                    .collect();
            }
            _ => {}
        }
        if let Some(tail) = balloon.tail {
            let direction = {
                let (sin, cos) = tail.angle.to_radians().sin_cos();
                [cos, sin]
            };
            let edge = outline.edge_along(direction);
            let tip = [
                center[0] + direction[0] * (edge + tail.length),
                center[1] + direction[1] * (edge + tail.length),
            ];
            let side = [-direction[1], direction[0]];
            // A thought's bubbles start at the edge; a tail starts inside
            // the body, which hides where it joins.
            let start = if balloon.shape == Shape::Cloud {
                edge
            } else {
                edge * 0.5
            };
            let from = [
                center[0] + direction[0] * start,
                center[1] + direction[1] * start,
            ];
            let run = tail.length + edge - start;
            let control = [
                (from[0] + tip[0]) / 2.0 + side[0] * tail.bend * run,
                (from[1] + tip[1]) / 2.0 + side[1] * tail.bend * run,
            ];
            outline.spine = Some([from, control, tip]);
            let bent = tail.bend != 0.0;
            if balloon.shape == Shape::Cloud {
                // Three bubbles, shrinking toward the tip, with even gaps
                // between them when the tail is long enough.
                let bump = (small * 0.3).max(2.0);
                let radii = [0.5, 0.35, 0.22].map(|s| (bump * s).max(1.5));
                let across: f64 = radii.iter().map(|r| r * 2.0).sum();
                let gap = ((tail.length - across) / 3.0).max(0.0);
                let mut reach = edge;
                for r in radii {
                    reach += gap + r;
                    let at = if bent {
                        let t = ((reach - edge) / tail.length.max(1e-9)).clamp(0.0, 1.0);
                        curve(from, control, tip, t)
                    } else {
                        [
                            center[0] + direction[0] * reach,
                            center[1] + direction[1] * reach,
                        ]
                    };
                    outline.trail.push((at, r));
                    reach += r;
                }
            } else if bent {
                // A wedge narrowing along the curve, its sides out from the
                // middle line at right angles.
                let base = (small * 0.28).max(2.0);
                const STEPS: usize = 16;
                let at = |t: f64, s: f64| {
                    let on = curve(from, control, tip, t);
                    let ahead = [
                        2.0 * (1.0 - t) * (control[0] - from[0]) + 2.0 * t * (tip[0] - control[0]),
                        2.0 * (1.0 - t) * (control[1] - from[1]) + 2.0 * t * (tip[1] - control[1]),
                    ];
                    let long = ahead[0].hypot(ahead[1]).max(1e-9);
                    let normal = [-ahead[1] / long, ahead[0] / long];
                    let wide = base * (1.0 - t) * s;
                    [on[0] + normal[0] * wide, on[1] + normal[1] * wide]
                };
                let steps = (0..STEPS).map(|i| i as f64 / STEPS as f64);
                outline.tail = steps.clone().map(|t| at(t, -1.0)).collect();
                outline.tail.push(tip);
                outline.tail.extend(steps.rev().map(|t| at(t, 1.0)));
            } else {
                let base = (small * 0.28).max(2.0);
                // The tail starts inside the body, which hides where it joins.
                let root = edge * 0.5;
                let joint = |s: f64| {
                    [
                        center[0] + direction[0] * root + side[0] * base * s,
                        center[1] + direction[1] * root + side[1] * base * s,
                    ]
                };
                outline.tail = vec![joint(-1.0), tip, joint(1.0)];
            }
        }
        outline.tail_box = box_around(&outline.tail);
        outline.spike_box = box_around(&outline.spikes);
        outline
    }

    /// The handle that bends the tail: the middle of its curve.
    pub fn bend_handle(&self) -> Option<[f64; 2]> {
        let [from, control, tip] = self.spine?;
        Some(curve(from, control, tip, 0.5))
    }

    /// The bend that puts the middle of the tail's curve as near text-space
    /// point `at` as it can go, in steps of a hundredth.
    pub fn bend_to(&self, at: [f64; 2]) -> f64 {
        let Some([from, _, tip]) = self.spine else {
            return 0.0;
        };
        let run = [tip[0] - from[0], tip[1] - from[1]];
        let long = run[0].hypot(run[1]);
        if long < 1e-9 {
            return 0.0;
        }
        // The curve's middle sits half the control point's swing aside.
        let side = [-run[1] / long, run[0] / long];
        let middle = [(from[0] + tip[0]) / 2.0, (from[1] + tip[1]) / 2.0];
        let aside = (at[0] - middle[0]) * side[0] + (at[1] - middle[1]) * side[1];
        ((2.0 * aside / long).clamp(-MAX_BEND, MAX_BEND) * 100.0).round() / 100.0
    }

    /// Where the tail's tip is, in text space, when it has one.
    pub fn tip(&self) -> Option<[f64; 2]> {
        let tail = self.balloon.tail?;
        let direction = {
            let (sin, cos) = tail.angle.to_radians().sin_cos();
            [cos, sin]
        };
        let reach = self.edge_along(direction) + tail.length;
        Some([
            self.center[0] + direction[0] * reach,
            self.center[1] + direction[1] * reach,
        ])
    }

    /// The tail whose tip lands on text-space point `at`: it points from the
    /// middle toward it and ends there, or at the edge for a point inside.
    /// Of joined balloons the first takes points above it and the last those
    /// below it; for points between, the tail lies level.
    pub fn tail_to(&self, at: [f64; 2]) -> Tail {
        let (Some(a), Some(b)) = (self.others.first(), self.others.last()) else {
            return self.tail_toward(at);
        };
        let [first, last] = if self.first { [self, b] } else { [a, self] };
        let [up, down] = [first, last].map(|body| body.tail_toward(at));
        let mut tail = if !points_up(down.angle) {
            down
        } else if points_up(up.angle) {
            up
        } else {
            let [above, below] = [first, last].map(|body| (at[1] - body.center[1]).abs());
            let right = at[0] >= last.center[0];
            let (body, angle) = match (below <= above, right) {
                (true, true) => (last, 0.0),
                (true, false) => (last, 180.0),
                (false, true) => (first, 359.9),
                (false, false) => (first, 180.1),
            };
            let level = body.tail_toward([at[0], body.center[1]]);
            Tail { angle, ..level }
        };
        tail.bend = self.balloon.tail.map_or(0.0, |t| t.bend);
        tail
    }

    fn tail_toward(&self, at: [f64; 2]) -> Tail {
        let offset = [at[0] - self.center[0], at[1] - self.center[1]];
        let far = offset[0].hypot(offset[1]);
        if far < 1e-9 {
            return self.balloon.tail.unwrap_or(Tail {
                angle: 90.0,
                ..Tail::default()
            });
        }
        let direction = [offset[0] / far, offset[1] / far];
        let angle = direction[1]
            .atan2(direction[0])
            .to_degrees()
            .rem_euclid(360.0);
        let length = (far - self.edge_along(direction)).clamp(0.0, MAX_SIZE);
        Tail {
            angle: (angle * 10.0).round() / 10.0,
            length: length.round(),
            bend: self.balloon.tail.map_or(0.0, |t| t.bend),
        }
    }

    /// A point on the body's ellipse, `reach` times as far from the middle.
    fn on_ellipse(&self, turn: f64, reach: f64) -> [f64; 2] {
        let (sin, cos) = turn.sin_cos();
        [
            self.center[0] + self.radii[0] * cos * reach,
            self.center[1] + self.radii[1] * sin * reach,
        ]
    }

    /// How far the body's edge is from the middle in `direction`.
    fn edge_along(&self, direction: [f64; 2]) -> f64 {
        let at = |d: f64| {
            self.body([
                self.center[0] + direction[0] * d,
                self.center[1] + direction[1] * d,
            ])
        };
        let (mut inside, mut outside) = (0.0, self.radii[0].max(self.radii[1]) * 2.0 + 1.0);
        for _ in 0..40 {
            let middle = (inside + outside) / 2.0;
            if at(middle) < 0.0 {
                inside = middle;
            } else {
                outside = middle;
            }
        }
        inside
    }

    fn body(&self, p: [f64; 2]) -> f64 {
        let local = [p[0] - self.center[0], p[1] - self.center[1]];
        match self.balloon.shape {
            Shape::Oval => ellipse(local, self.radii),
            Shape::Rounded => {
                let radius = self.half[0].min(self.half[1]) * 0.6;
                rounded_box(local, self.half, radius)
            }
            Shape::Caption => rounded_box(local, self.half, 0.0),
            Shape::Cloud => self
                .bumps
                .iter()
                .map(|(c, r)| distance(p, *c) - r)
                .fold(ellipse(local, self.radii), f64::min),
            Shape::Burst => polygon(p, &self.spikes),
        }
    }

    /// Signed distance to the whole balloon, tail included.
    pub fn distance(&self, p: [f64; 2]) -> f64 {
        let mut d = self.body(p);
        if self.tail.len() >= 3 {
            d = d.min(polygon(p, &self.tail));
        }
        // Thought bubbles stand apart from the body.
        for (c, r) in &self.trail {
            d = d.min(distance(p, *c) - r);
        }
        for other in &self.others {
            d = d.min(other.distance(p));
        }
        for neck in &self.necks {
            d = d.min(polygon(p, neck));
        }
        d
    }

    /// The text-space box the balloon fits in, with room for its edge.
    pub fn bounds(&self) -> [f64; 4] {
        let reach = [
            self.radii[0].max(self.half[0]) * 1.3,
            self.radii[1].max(self.half[1]) * 1.3,
        ];
        let mut rect = [
            self.center[0] - reach[0],
            self.center[1] - reach[1],
            self.center[0] + reach[0],
            self.center[1] + reach[1],
        ];
        let points = self
            .tail
            .iter()
            .map(|p| (*p, 0.0))
            .chain(self.trail.iter().copied());
        for (p, r) in points {
            rect = [
                rect[0].min(p[0] - r),
                rect[1].min(p[1] - r),
                rect[2].max(p[0] + r),
                rect[3].max(p[1] + r),
            ];
        }
        let room = self.balloon.line + 2.0;
        let own = [
            rect[0] - room,
            rect[1] - room,
            rect[2] + room,
            rect[3] + room,
        ];
        self.others.iter().map(Self::bounds).fold(own, |a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
    }

    /// What every point within `radius` of `center` needs of the body:
    /// for a burst, whether they all lie well inside or well outside it,
    /// and the spike edges close enough to matter; for a cloud, the bumps
    /// that can reach them. Those go in `parts`, by index.
    pub(crate) fn near(&self, center: [f64; 2], radius: f64, parts: &mut Vec<usize>) -> Near {
        let radius = radius * (1.0 + 1e-9) + 1e-6;
        let far = self.balloon.line + 0.5;
        parts.clear();
        // From a distance at the middle that changes no faster than the
        // point moves: all well outside, all plain fill, or neither.
        let sorted = |d: f64| {
            if d - radius > 0.5 + 1e-6 {
                Near::Beyond(d - radius)
            } else if d + radius < -far - 1e-6 {
                Near::Filled
            } else {
                Near::Exact
            }
        };
        // The ellipse's measure isn't an exact distance, but it is at least
        // as far from 0 as the radius scale `k` is from 1, times the
        // smaller radius, and `k` changes no faster than the point moves
        // over that radius.
        let oval = || {
            let small = self.radii[0].min(self.radii[1]);
            let local = [center[0] - self.center[0], center[1] - self.center[1]];
            let k =
                ((local[0] / self.radii[0]).powi(2) + (local[1] / self.radii[1]).powi(2)).sqrt();
            let off = (k - 1.0) * small;
            if off - radius > 0.5 + 1e-6 {
                Near::Beyond(off - radius)
            } else if -off - radius > far + 1e-6 {
                Near::Filled
            } else {
                Near::Exact
            }
        };
        match self.balloon.shape {
            Shape::Oval => oval(),
            Shape::Rounded | Shape::Caption => sorted(self.body(center)),
            Shape::Burst => {
                let near = sorted(polygon(center, &self.spikes));
                if near != Near::Exact {
                    return near;
                }
                let count = self.spikes.len();
                parts.extend((0..count).filter(|&i| {
                    let a = self.spikes[(i + count - 1) % count];
                    segment(center, a, self.spikes[i]) - radius < far + 1e-6
                }));
                Near::Exact
            }
            Shape::Cloud => {
                // Bumps only add to the body, so inside the ellipse is fill.
                if oval() == Near::Filled {
                    return Near::Filled;
                }
                parts.extend((0..self.bumps.len()).filter(|&i| {
                    let (c, r) = self.bumps[i];
                    distance(center, c) - r - radius < 0.5 + 1e-6
                }));
                Near::Exact
            }
        }
    }

    /// Every part's index, for a point with no hints.
    fn all_parts(&self) -> Vec<usize> {
        (0..self.bumps.len().max(self.spikes.len())).collect()
    }

    /// The distance as `shade` needs it: exactly `distance` where that is
    /// below one half, and some value of at least one half elsewhere. Parts
    /// too far away to matter are skipped, which keeps redrawing a balloon
    /// quick as its text is typed. `near` and `parts` come from `near` for
    /// a circle around `p`; None when it is plain fill.
    fn shade_distance(&self, p: [f64; 2], near: Near, parts: &[usize]) -> Option<f64> {
        if near == Near::Filled {
            return None;
        }
        let local = [p[0] - self.center[0], p[1] - self.center[1]];
        let mut d = match self.balloon.shape {
            _ if let Near::Beyond(least) = near => least,
            Shape::Cloud => {
                let mut d = ellipse(local, self.radii);
                for (c, r) in parts.iter().map(|&i| &self.bumps[i]) {
                    let offset = [p[0] - c[0], p[1] - c[1]];
                    let squared = offset[0] * offset[0] + offset[1] * offset[1];
                    if !surely_beyond(squared, *r, d.min(0.5)) {
                        d = d.min(distance(p, *c) - r);
                    }
                }
                d
            }
            Shape::Burst => {
                let squared = squared_from_box(p, self.spike_box);
                if surely_beyond(squared, 0.0, 0.5) {
                    // Outside the spikes' box and more than a half away:
                    // a lower bound is all that's needed.
                    squared.sqrt()
                } else {
                    // Edges left out are further than `far` from every
                    // point here, so the nearest of the rest is exact
                    // whenever it is nearer than that.
                    let far = self.balloon.line + 0.5;
                    let (inside, nearest) = polygon_near(p, &self.spikes, parts);
                    match (inside, nearest < far) {
                        (true, true) => -nearest,
                        (true, false) => return None,
                        (false, _) => nearest,
                    }
                }
            }
            _ => self.body(p),
        };
        if self.tail.len() >= 3
            && !surely_beyond(squared_from_box(p, self.tail_box), 0.0, d.min(0.5))
        {
            d = d.min(polygon(p, &self.tail));
        }
        for (c, r) in &self.trail {
            let offset = [p[0] - c[0], p[1] - c[1]];
            let squared = offset[0] * offset[0] + offset[1] * offset[1];
            if !surely_beyond(squared, *r, d.min(0.5)) {
                d = d.min(distance(p, *c) - r);
            }
        }
        Some(d)
    }

    /// This balloon and those joined to it.
    fn bodies(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(&self.others)
    }

    /// `near` for this balloon and each one joined to it.
    fn hints(&self, center: [f64; 2], radius: f64) -> Hints {
        self.bodies()
            .map(|body| {
                let mut parts = Vec::new();
                (body.near(center, radius, &mut parts), parts)
            })
            .collect()
    }

    /// The balloon's straight color at a point: fill inside, its line along
    /// the edge, nothing outside.
    pub fn shade(&self, p: [f64; 2]) -> [f64; 4] {
        let hints: Hints = self
            .bodies()
            .map(|body| (Near::Exact, body.all_parts()))
            .collect();
        self.shade_near(p, &hints)
    }

    /// `shade`, given what `hints` found for a circle around `p`.
    fn shade_near(&self, p: [f64; 2], hints: &Hints) -> [f64; 4] {
        let mut d = f64::INFINITY;
        for (body, (near, parts)) in self.bodies().zip(hints) {
            let Some(own) = body.shade_distance(p, *near, parts) else {
                let f = self.balloon.fill;
                return [f64::from(f[0]), f64::from(f[1]), f64::from(f[2]), 1.0];
            };
            d = d.min(own);
        }
        for neck in &self.necks {
            d = d.min(polygon(p, neck));
        }
        let cover = (0.5 - d).clamp(0.0, 1.0);
        if cover == 0.0 {
            return [0.0; 4];
        }
        let line = self.balloon.line;
        // How much of the covered part is fill rather than line.
        let fill = if line > 0.0 {
            ((0.5 - (d + line)).clamp(0.0, 1.0) / cover).min(1.0)
        } else {
            1.0
        };
        let [f, l] = [self.balloon.fill, self.balloon.line_color];
        let mix = |i: usize| f64::from(l[i]) + (f64::from(f[i]) - f64::from(l[i])) * fill;
        [mix(0), mix(1), mix(2), cover]
    }
}

/// Draw `balloon` behind text already in `pixels`. `to_text` maps a canvas
/// point into text space and `to_canvas` maps back.
pub fn draw_behind(
    pixels: &mut Pixels,
    canvas: [usize; 2],
    outline: &Outline,
    to_text: impl Fn([f64; 2]) -> [f64; 2] + Sync,
    to_canvas: impl Fn([f64; 2]) -> [f64; 2],
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    let [width, height] = canvas;
    let [a0, d0, a1, d1] = outline.bounds();
    let mut rect = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for corner in [[a0, d0], [a1, d0], [a0, d1], [a1, d1]] {
        let [x, y] = to_canvas(corner);
        rect = [
            rect[0].min(x),
            rect[1].min(y),
            rect[2].max(x),
            rect[3].max(y),
        ];
    }
    let clamp = |v: f64, size: usize| v.clamp(0.0, size as f64) as usize;
    let rect = [
        clamp(rect[0].floor(), width),
        clamp(rect[1].floor(), height),
        clamp(rect[2].ceil(), width),
        clamp(rect[3].ceil(), height),
    ];
    let [left, top, right, bottom] = rect;
    if left >= right || top >= bottom {
        return Ok(());
    }
    let text = pixels.region(width, rect);
    let span = right - left;
    // Bands of rows on every core: a balloon redraws with each key typed.
    // Typing on cancels between batches of bands.
    const BAND: usize = 8;
    const TILE: usize = 16;
    const BATCH: usize = 64;
    let rows = bottom - top;
    let shade_band = |band: usize| -> Vec<u8> {
        let first = band * BAND;
        let last = (first + BAND).min(rows);
        let bytes = span * 4;
        let mut out = vec![0u8; (last - first) * bytes];
        // Tiles TILE pixels wide and the band tall share what their middle
        // finds about the body.
        let mut hints = Vec::with_capacity(span.div_ceil(TILE));
        let [y0, y1] = [(top + first) as f64 + 0.5, (top + last) as f64 - 0.5];
        for tile in 0..span.div_ceil(TILE) {
            let x0 = (left + tile * TILE) as f64 + 0.5;
            let x1 = (left + (tile * TILE + TILE).min(span)) as f64 - 0.5;
            let middle = to_text([(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
            let radius = [[x0, y0], [x1, y0], [x0, y1], [x1, y1]]
                .into_iter()
                .map(|corner| distance(to_text(corner), middle))
                .fold(0.0, f64::max);
            hints.push(outline.hints(middle, radius));
        }
        for (row, done) in (first..last).zip(out.chunks_exact_mut(bytes)) {
            let line = &text[row * bytes..(row + 1) * bytes];
            let y = (top + row) as f64 + 0.5;
            for (column, (over, pixel)) in line
                .chunks_exact(4)
                .zip(done.chunks_exact_mut(4))
                .enumerate()
            {
                let x = (left + column) as f64 + 0.5;
                let [r, g, b, a] = outline.shade_near(to_text([x, y]), &hints[column / TILE]);
                // The text goes over the balloon.
                let top_alpha = f64::from(over[3]) / 255.0;
                let alpha = top_alpha + a * (1.0 - top_alpha);
                if alpha <= 0.0 {
                    continue;
                }
                let blend = |i: usize, under: f64| {
                    let value =
                        (f64::from(over[i]) * top_alpha + under * a * (1.0 - top_alpha)) / alpha;
                    value.round().clamp(0.0, 255.0) as u8
                };
                pixel.copy_from_slice(&[
                    blend(0, r),
                    blend(1, g),
                    blend(2, b),
                    (alpha * 255.0).round() as u8,
                ]);
            }
        }
        out
    };
    let bands = rows.div_ceil(BAND);
    let mut out = Vec::with_capacity(text.len());
    for batch in (0..bands).step_by(BATCH) {
        if cancelled() {
            return Err("Text drawing canceled".into());
        }
        let count = BATCH.min(bands - batch);
        for band in crate::parallel::run(count, |i| shade_band(batch + i)) {
            out.extend(band.map_err(|_| "Balloon drawing failed".to_string())?);
        }
    }
    pixels.writer().write_region(width, rect, &out);
    Ok(())
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Ramanujan's approximation of an ellipse's perimeter.
fn perimeter([a, b]: [f64; 2]) -> f64 {
    std::f64::consts::PI * (3.0 * (a + b) - ((3.0 * a + b) * (a + 3.0 * b)).sqrt())
}

/// Approximate signed distance to an ellipse centered at the origin: its
/// implicit function over the length of its gradient.
fn ellipse(p: [f64; 2], [a, b]: [f64; 2]) -> f64 {
    let k = ((p[0] / a).powi(2) + (p[1] / b).powi(2)).sqrt();
    if k == 0.0 {
        return -a.min(b);
    }
    let gradient = ((p[0] / (a * a)).powi(2) + (p[1] / (b * b)).powi(2)).sqrt() / k;
    (k - 1.0) / gradient.max(1e-9)
}

fn rounded_box(p: [f64; 2], half: [f64; 2], radius: f64) -> f64 {
    let q = [p[0].abs() - half[0] + radius, p[1].abs() - half[1] + radius];
    let outside = q[0].max(0.0).hypot(q[1].max(0.0));
    outside + q[0].max(q[1]).min(0.0) - radius
}

/// Distance from `p` to the segment from `a` to `b`.
fn segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let edge = [b[0] - a[0], b[1] - a[1]];
    let to = [p[0] - a[0], p[1] - a[1]];
    let t = ((to[0] * edge[0] + to[1] * edge[1]) / (edge[0] * edge[0] + edge[1] * edge[1]))
        .clamp(0.0, 1.0);
    (to[0] - edge[0] * t).hypot(to[1] - edge[1] * t)
}

/// Whether `p` is inside the polygon, from every edge, and how far it is
/// from the nearest of `edges` (edge `i` ends at point `i`), exactly as
/// `polygon` measures it; infinity for no edges.
fn polygon_near(p: [f64; 2], points: &[[f64; 2]], edges: &[usize]) -> (bool, f64) {
    let count = points.len();
    let mut inside = false;
    let mut j = count - 1;
    for i in 0..count {
        let (a, b) = (points[j], points[i]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    let mut nearest = f64::INFINITY;
    let mut nearest_squared = f64::MAX;
    for &i in edges {
        let (a, b) = (points[(i + count - 1) % count], points[i]);
        let edge = [b[0] - a[0], b[1] - a[1]];
        let to = [p[0] - a[0], p[1] - a[1]];
        let t = ((to[0] * edge[0] + to[1] * edge[1]) / (edge[0] * edge[0] + edge[1] * edge[1]))
            .clamp(0.0, 1.0);
        let off = [to[0] - edge[0] * t, to[1] - edge[1] * t];
        let squared = off[0] * off[0] + off[1] * off[1];
        if squared <= nearest_squared * (1.0 + 1e-9) + 1e-300 {
            nearest_squared = nearest_squared.min(squared);
            nearest = nearest.min(off[0].hypot(off[1]));
        }
    }
    (inside, nearest)
}

/// Signed distance to a closed polygon.
fn polygon(p: [f64; 2], points: &[[f64; 2]]) -> f64 {
    let mut nearest = f64::MAX;
    // The nearest edge's squared distance: `hypot` is slow, so it runs only
    // for edges that may be nearest, which gives the same minimum.
    let mut nearest_squared = f64::MAX;
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (a, b) = (points[j], points[i]);
        let edge = [b[0] - a[0], b[1] - a[1]];
        let to = [p[0] - a[0], p[1] - a[1]];
        let t = ((to[0] * edge[0] + to[1] * edge[1]) / (edge[0] * edge[0] + edge[1] * edge[1]))
            .clamp(0.0, 1.0);
        let off = [to[0] - edge[0] * t, to[1] - edge[1] * t];
        let squared = off[0] * off[0] + off[1] * off[1];
        if squared <= nearest_squared * (1.0 + 1e-9) + 1e-300 {
            nearest_squared = nearest_squared.min(squared);
            nearest = nearest.min(off[0].hypot(off[1]));
        }
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
        j = i;
    }
    if inside { -nearest } else { nearest }
}

#[cfg(test)]
mod tests {
    /// `polygon` as it was before it skipped `hypot` for far edges.
    fn polygon_before(p: [f64; 2], points: &[[f64; 2]]) -> f64 {
        let mut nearest = f64::MAX;
        let mut inside = false;
        let mut j = points.len() - 1;
        for i in 0..points.len() {
            let (a, b) = (points[j], points[i]);
            let edge = [b[0] - a[0], b[1] - a[1]];
            let to = [p[0] - a[0], p[1] - a[1]];
            let t = ((to[0] * edge[0] + to[1] * edge[1]) / (edge[0] * edge[0] + edge[1] * edge[1]))
                .clamp(0.0, 1.0);
            nearest = nearest.min((to[0] - edge[0] * t).hypot(to[1] - edge[1] * t));
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
            {
                inside = !inside;
            }
            j = i;
        }
        if inside { -nearest } else { nearest }
    }

    #[test]
    fn a_bent_tail_curves_through_its_handle() {
        use super::*;
        for shape in Shape::ALL {
            let tail = |bend| Tail {
                angle: 60.0,
                length: 80.0,
                bend,
            };
            let straight = Outline::new(
                &Balloon {
                    shape,
                    tail: Some(tail(0.0)),
                    ..Balloon::default()
                },
                [200.0, 60.0],
            );
            let bent = Outline::new(
                &Balloon {
                    shape,
                    tail: Some(tail(0.5)),
                    ..Balloon::default()
                },
                [200.0, 60.0],
            );
            // The tip stays put; the middle swings aside by a quarter of
            // the run, and dragging the handle there gives the bend back.
            assert_eq!(straight.tip(), bent.tip());
            let [a, b] = [straight.bend_handle().unwrap(), bent.bend_handle().unwrap()];
            let swing = (a[0] - b[0]).hypot(a[1] - b[1]);
            let [from, _, tip] = bent.spine.unwrap();
            let run = (tip[0] - from[0]).hypot(tip[1] - from[1]);
            assert!((swing - run * 0.25).abs() < 1e-6, "{shape:?}");
            assert_eq!(straight.bend_to(b), 0.5);
            assert_eq!(bent.bend_to(a), 0.0);
            assert_eq!(bent.bend_to([1e6, -1e6]).abs(), MAX_BEND);
            // The curve's middle is in the balloon, and off the straight
            // tail's line.
            if shape != Shape::Cloud {
                assert!(bent.distance(b) < 0.0, "{shape:?}");
                assert!(straight.distance(b) > 0.0, "{shape:?}");
            }
            // Dragging the tip keeps the bend.
            assert_eq!(bent.tail_to([300.0, 200.0]).bend, 0.5);
        }
        // Straight tails save as before, and older files read as straight.
        let saved = serde_json::to_string(&Tail {
            angle: 10.0,
            length: 5.0,
            bend: 0.0,
        })
        .unwrap();
        assert!(!saved.contains("bend"));
        let read: Tail = serde_json::from_str(r#"{"angle":10.0,"length":5.0}"#).unwrap();
        assert_eq!(read.bend, 0.0);
        let too_far = Balloon {
            tail: Some(Tail {
                bend: 1.5,
                ..Tail::default()
            }),
            ..Balloon::default()
        };
        assert!(!too_far.valid());
    }

    #[test]
    fn polygon_distances_are_unchanged() {
        use super::*;
        for extent in [[200.0, 60.0], [30.0, 300.0], [3.0, 3.0]] {
            let balloon = Balloon {
                shape: Shape::Burst,
                tail: Some(Tail {
                    angle: 33.0,
                    length: 50.0,
                    ..Default::default()
                }),
                ..Balloon::default()
            };
            let outline = Outline::new(&balloon, extent);
            let [a0, d0, a1, d1] = outline.bounds();
            for i in 0..=300 {
                for j in 0..=300 {
                    let p = [
                        a0 + (a1 - a0) * f64::from(i) / 300.0 + 0.011,
                        d0 + (d1 - d0) * f64::from(j) / 300.0 + 0.003,
                    ];
                    for points in [&outline.spikes, &outline.tail] {
                        assert_eq!(
                            polygon(p, points).to_bits(),
                            polygon_before(p, points).to_bits()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn skipping_far_parts_shades_exactly_as_the_full_distance() {
        use super::*;
        let mut checked = 0;
        for shape in Shape::ALL {
            for (extent, angle, length, line) in [
                ([200.0, 60.0], 120.0, 40.0, 2.0),
                ([30.0, 300.0], 10.0, 0.0, 0.0),
                ([500.0, 20.0], 250.0, 150.0, 12.0),
                ([4.0, 4.0], 90.0, 3.0, 1.0),
            ] {
                let bent = |bend| {
                    Some(Tail {
                        angle,
                        length,
                        bend,
                    })
                };
                for (tail, joined) in [
                    (None, false),
                    (bent(0.0), false),
                    (bent(0.6), false),
                    (bent(-0.9), false),
                    (bent(0.3), true),
                ] {
                    let balloon = Balloon {
                        shape,
                        tail,
                        line,
                        ..Balloon::default()
                    };
                    let outline = if joined {
                        let [wide, tall] = extent;
                        let next = [wide * 0.4, tall * 1.4, wide * 1.3, tall * 2.6];
                        Outline::joined(&balloon, &[[0.0, 0.0, wide, tall], next])
                    } else {
                        Outline::new(&balloon, extent)
                    };
                    let [a0, d0, a1, d1] = outline.bounds();
                    let full = |p: [f64; 2]| {
                        let d = outline.distance(p);
                        let cover = (0.5 - d).clamp(0.0, 1.0);
                        if cover == 0.0 {
                            return [0.0; 4];
                        }
                        let fill = if line > 0.0 {
                            ((0.5 - (d + line)).clamp(0.0, 1.0) / cover).min(1.0)
                        } else {
                            1.0
                        };
                        let [f, l] = [balloon.fill, balloon.line_color];
                        let mix =
                            |i: usize| f64::from(l[i]) + (f64::from(f[i]) - f64::from(l[i])) * fill;
                        [mix(0), mix(1), mix(2), cover]
                    };
                    let steps = 160;
                    for i in 0..=steps {
                        for j in 0..=steps {
                            let p = [
                                a0 + (a1 - a0) * f64::from(i) / f64::from(steps) + 0.013,
                                d0 + (d1 - d0) * f64::from(j) / f64::from(steps) + 0.007,
                            ];
                            assert_eq!(outline.shade(p), full(p), "{shape:?} at {p:?}");
                            // Hints for a circle around a nearby middle.
                            let radius = 3.0 + f64::from((i * 7 + j * 3) % 9);
                            let middle = [p[0] + radius * 0.6, p[1] - radius * 0.7];
                            let hints = outline.hints(middle, radius);
                            assert_eq!(
                                outline.shade_near(p, &hints),
                                full(p),
                                "{shape:?} at {p:?} near {hints:?}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 1000);
    }

    #[test]
    fn joined_balloons_have_one_outline_with_no_line_between_them() {
        use super::*;
        for shape in Shape::ALL {
            let balloon = Balloon {
                shape,
                joined: true,
                ..Balloon::default()
            };
            // The first pair overlaps, the second stands apart.
            for drop in [90.0, 260.0] {
                let boxes = [[0.0, 0.0, 200.0, 60.0], [90.0, drop, 250.0, drop + 60.0]];
                let outline = Outline::joined(&balloon, &boxes);
                let [a, b] = [[100.0, 30.0], [170.0, drop + 30.0]];
                for i in 0..=200 {
                    let t = f64::from(i) / 200.0;
                    let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    assert_eq!(
                        outline.shade(p),
                        [255.0, 255.0, 255.0, 1.0],
                        "{shape:?} {drop} at {p:?}"
                    );
                }
                // The tail is the last balloon's, or the first's pointing up.
                let alone = Outline::around(&balloon, boxes[1]);
                assert_eq!(outline.tip(), alone.tip());
                let raised = Balloon {
                    tail: Some(Tail {
                        angle: 250.0,
                        length: 40.0,
                        bend: 0.2,
                    }),
                    ..balloon
                };
                let up = Outline::joined(&raised, &boxes);
                assert_eq!(up.tip(), Outline::around(&raised, boxes[0]).tip());
                // Dragged above or below, from either, the tip lands there;
                // level with the space between, it reaches as far across.
                for (target, level) in [
                    ([-60.0, -90.0], false),
                    ([330.0, drop + 200.0], false),
                    ([420.0, drop + 20.0], true),
                    ([-90.0, 40.0], true),
                ] {
                    for (from, was) in [(&outline, balloon), (&up, raised)] {
                        let tail = from.tail_to(target);
                        assert_eq!(tail.bend, was.tail.unwrap().bend);
                        let moved = Balloon {
                            tail: Some(tail),
                            ..was
                        };
                        let tip = Outline::joined(&moved, &boxes).tip().unwrap();
                        let miss = [tip[0] - target[0], tip[1] - target[1]];
                        assert!(
                            miss[0].abs() < 2.0 && (level || miss[1].abs() < 2.0),
                            "{shape:?} {target:?} -> {tip:?}"
                        );
                    }
                }
                let [left, top, right, bottom] = outline.bounds();
                assert!(left < 0.0 && top < 0.0 && right > 250.0 && bottom > drop + 60.0);
            }
            // A single box is a plain balloon.
            let one = Outline::joined(&balloon, &[[0.0, 0.0, 200.0, 60.0]]);
            let plain = Outline::new(&balloon, [200.0, 60.0]);
            for i in 0..60 {
                let p = [f64::from(i) * 7.0 - 80.0, f64::from(i) * 4.0 - 60.0];
                assert_eq!(one.distance(p), plain.distance(p));
            }
        }
    }

    #[test]
    fn a_tail_dragged_to_a_point_ends_there() {
        for shape in Shape::ALL {
            let balloon = Balloon {
                shape,
                ..Balloon::default()
            };
            let extent = [200.0, 60.0];
            let outline = Outline::new(&balloon, extent);
            for target in [
                [100.0, 190.0],
                [-120.0, 30.0],
                [330.0, -90.0],
                [260.0, 120.0],
            ] {
                let tail = outline.tail_to(target);
                let moved = Balloon {
                    tail: Some(tail),
                    ..balloon
                };
                let tip = Outline::new(&moved, extent).tip().unwrap();
                let miss = (tip[0] - target[0]).hypot(tip[1] - target[1]);
                assert!(miss < 1.5, "{shape:?} {target:?} -> {tip:?}");
            }
            // A point inside the body gives a tail of no length.
            assert_eq!(outline.tail_to([110.0, 35.0]).length, 0.0);
            let none = Balloon {
                tail: None,
                ..balloon
            };
            assert!(Outline::new(&none, extent).tip().is_none());
        }
    }

    use super::*;

    fn outline(shape: Shape, tail: Option<Tail>) -> Outline {
        let balloon = Balloon {
            shape,
            tail,
            ..Balloon::default()
        };
        Outline::new(&balloon, [200.0, 60.0])
    }

    #[test]
    fn every_shape_holds_the_whole_text_box() {
        for shape in Shape::ALL {
            let o = outline(shape, None);
            for corner in [[0.0, 0.0], [200.0, 0.0], [0.0, 60.0], [200.0, 60.0]] {
                assert!(
                    o.distance(corner) < -2.0,
                    "{shape:?} leaves {corner:?} outside: {}",
                    o.distance(corner)
                );
            }
            assert!(o.distance([100.0, 30.0]) < 0.0);
            assert!(
                o.distance([100.0, 400.0]) > 0.0,
                "{shape:?} reaches too far"
            );
            let [a0, d0, a1, d1] = o.bounds();
            for p in [[a0, d0], [a1, d1], [a0, d1], [a1, d0]] {
                assert!(o.distance(p) > 0.5, "{shape:?} spills past its bounds");
            }
        }
    }

    #[test]
    fn the_tail_reaches_its_length_past_the_edge() {
        let tail = Tail {
            angle: 90.0,
            length: 50.0,
            ..Default::default()
        };
        let plain = outline(Shape::Oval, None);
        let edge = plain.edge_along([0.0, 1.0]);
        let tipped = outline(Shape::Oval, Some(tail));
        let below = |d: f64| tipped.distance([100.0, 30.0 + edge + d]);
        assert!(below(45.0) < 0.0, "the tail is there near its tip");
        assert!(below(55.0) > 0.0, "and ends at its length");
        assert!(plain.distance([100.0, 30.0 + edge + 20.0]) > 0.0);
        // A thought's bubbles stand apart: there is a gap between them.
        let cloud = outline(
            Shape::Cloud,
            Some(Tail {
                angle: 90.0,
                length: 80.0,
                ..Default::default()
            }),
        );
        let edge = cloud.edge_along([0.0, 1.0]);
        let samples: Vec<bool> = (0..90)
            .map(|d| cloud.distance([100.0, 30.0 + edge + f64::from(d)]) < 0.0)
            .collect();
        let runs = samples.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(runs >= 4, "separate bubbles: {samples:?}");
    }

    #[test]
    fn shading_fills_inside_and_lines_the_edge() {
        let o = outline(Shape::Caption, None);
        assert_eq!(o.shade([100.0, 30.0]), [255.0, 255.0, 255.0, 1.0]);
        // The caption's edge is 16 px out from the text box; its 3 px line
        // runs just inside that.
        let line = o.shade([100.0, -14.5]);
        assert_eq!(line, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(o.shade([100.0, -30.0])[3], 0.0);
    }

    #[test]
    fn text_stays_over_the_balloon() {
        let mut pixels = Pixels::sparse(40, 40);
        pixels
            .writer()
            .write_region(40, [20, 20, 21, 21], &[200, 0, 0, 255]);
        let balloon = Balloon {
            shape: Shape::Caption,
            padding: 5.0,
            line: 0.0,
            tail: None,
            ..Balloon::default()
        };
        let outline = Outline::new(&balloon, [20.0, 20.0]);
        let shift = |p: [f64; 2]| [p[0] - 10.0, p[1] - 10.0];
        let back = |p: [f64; 2]| [p[0] + 10.0, p[1] + 10.0];
        draw_behind(&mut pixels, [40, 40], &outline, shift, back, &|| false).unwrap();
        assert_eq!(pixels.rgba_at(40, 20, 20), [200, 0, 0, 255]);
        assert_eq!(pixels.rgba_at(40, 6, 6), [255, 255, 255, 255]);
        assert_eq!(pixels.rgba_at(40, 2, 2)[3], 0);
    }
}
