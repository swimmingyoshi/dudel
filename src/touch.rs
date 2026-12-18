//! Finger gestures on the canvas: one finger pans, two fingers pan, pinch
//! to zoom and turn the view, a two-finger tap undoes and a three-finger
//! tap redoes. Settings › Pen & tablet › Touch on the canvas chooses this,
//! one-finger painting with gestures for two or more, or nothing.
//!
//! Fingers are told from the pen only where the pen has a reader of its own
//! (Windows Ink, the Wayland tablet protocol): then the pen's strokes arrive
//! apart and every touch egui reports is a finger. While the pen is near
//! the screen, fingers are left out (palm rejection).
//!
//! The recognizer takes the finger contacts that began on the canvas out of
//! the frame's events, together with the pointer events egui-winit makes up
//! from the first finger, so they never paint and never reach widgets. It
//! is plain arithmetic on the events, tested without a touch screen: the
//! developers' own tablet is pen-only, and no one has yet tried these
//! gestures on real touch hardware.
use crate::egui::{self, Event, Pos2, TouchPhase, Vec2};
use serde::{Deserialize, Serialize};

/// What a finger does on the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum TouchMode {
    /// One finger pans; two or more pan, zoom and turn; taps undo and redo.
    /// Fingers never paint.
    #[default]
    Gestures,
    /// One finger paints, as a pen would; a second finger cancels that
    /// stroke and the two make a gesture.
    PaintAndGestures,
    /// Fingers do nothing on the canvas.
    Off,
}
impl TouchMode {
    pub(crate) const ALL: [TouchMode; 3] = [Self::Gestures, Self::PaintAndGestures, Self::Off];
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Gestures => "Gestures",
            Self::PaintAndGestures => "Paint with one finger",
            Self::Off => "Nothing",
        }
    }
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Gestures => {
                "One finger pans; two fingers pan, pinch to zoom and turn; a two-finger \
                 tap undoes and a three-finger tap redoes. Fingers never paint."
            }
            Self::PaintAndGestures => {
                "One finger paints like the pen; putting down a second finger cancels \
                 that stroke and the two fingers pan, zoom and turn."
            }
            Self::Off => "Fingers on the canvas are ignored.",
        }
    }
}

/// A tap is every finger down and up within this many seconds...
const TAP_TIME: f64 = 0.3;
/// ...without any moving further than this, in points.
const SLOP: f32 = 10.0;
/// Two fingers turn the view only once they have turned this far together
/// (radians, about 12°), so a pinch does not turn it by accident.
const TURN_LATCH: f32 = 0.21;

/// What the fingers asked for this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// Scale the view by `zoom` and turn it by `turn` radians (clockwise on
    /// screen) about `anchor`, then move it by `pan`; screen points.
    View {
        anchor: Pos2,
        pan: Vec2,
        zoom: f32,
        turn: f32,
    },
    Undo,
    Redo,
}

/// What the recognizer needs to know about this frame.
pub(crate) struct Frame<'a> {
    pub(crate) mode: TouchMode,
    /// Two fingers may turn the view.
    pub(crate) rotate: bool,
    /// The pen is near the screen or touching it: fingers are left out.
    pub(crate) pen_near: bool,
    /// Seconds, as egui's input time.
    pub(crate) time: f64,
    /// A point is on the canvas, under no window or popup.
    pub(crate) on_canvas: &'a dyn Fn(Pos2) -> bool,
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    id: u64,
    start: Pos2,
    at: Pos2,
    /// Where it was when the view last moved.
    base: Pos2,
}

/// Finger contacts on the canvas, and the gesture they make.
#[derive(Default)]
pub(crate) struct Gestures {
    /// Fingers down that began on the canvas, first down first.
    contacts: Vec<Contact>,
    /// Touches left to egui: begun off the canvas or near the pen.
    ignored: Vec<u64>,
    /// The finger painting in PaintAndGestures; its events pass through.
    painting: Option<u64>,
    /// When the first finger of this gesture went down.
    started: f64,
    /// Most fingers down at once in this gesture.
    most: usize,
    /// A finger went further than a tap allows; the view follows.
    moved: bool,
    /// The two fingers turned far enough to turn the view.
    turning: bool,
    /// The gesture painted with one finger first: it is no tap.
    painted: bool,
}

impl Gestures {
    /// Takes this frame's finger contacts on the canvas (and egui's pointer
    /// events made from them) out of `events`, and says what they ask for.
    pub(crate) fn take(&mut self, events: &mut Vec<Event>, frame: &Frame) -> Vec<Gesture> {
        let mut out = Vec::new();
        if frame.pen_near && !self.contacts.is_empty() {
            // The pen came near: what the fingers were doing stops here,
            // and they are left alone until they lift.
            for contact in self.contacts.drain(..) {
                if Some(contact.id) != self.painting {
                    self.ignored.push(contact.id);
                }
            }
            if let Some(id) = self.painting.take() {
                self.ignored.push(id);
            }
        }
        let mut kept = Vec::with_capacity(events.len());
        // Where this frame's taken touches were, and whether one lifted:
        // egui-winit follows a finger's touch with pointer events there.
        let mut taken: Vec<Pos2> = Vec::new();
        let mut lifted = false;
        let mut changed = false;
        for event in events.drain(..) {
            match event {
                Event::Touch { id, phase, pos, .. } => {
                    let id = id.0;
                    if self.ignored.contains(&id) {
                        if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                            self.ignored.retain(|i| *i != id);
                        }
                        kept.push(event);
                        continue;
                    }
                    match phase {
                        TouchPhase::Start => {
                            if frame.pen_near || !(frame.on_canvas)(pos) {
                                self.ignored.push(id);
                                kept.push(event);
                                continue;
                            }
                            if self.contacts.is_empty() {
                                self.started = frame.time;
                                self.most = 0;
                                self.moved = false;
                                self.turning = false;
                                self.painted = false;
                            }
                            self.contacts.push(Contact {
                                id,
                                start: pos,
                                at: pos,
                                base: pos,
                            });
                            self.most = self.most.max(self.contacts.len());
                            changed = true;
                            if frame.mode == TouchMode::PaintAndGestures && self.contacts.len() == 1
                            {
                                // One finger paints: egui and the pen
                                // input see it as they always did.
                                self.painting = Some(id);
                                self.painted = true;
                                kept.push(event);
                                continue;
                            }
                            if let Some(painting) = self.painting.take() {
                                // A second finger: the stroke is undone and
                                // the first finger joins the gesture.
                                kept.push(Event::Touch {
                                    device_id: egui::TouchDeviceId(0),
                                    id: egui::TouchId(painting),
                                    phase: TouchPhase::Cancel,
                                    pos,
                                    force: None,
                                });
                            }
                            taken.push(pos);
                        }
                        TouchPhase::Move => {
                            let Some(contact) = self.contacts.iter_mut().find(|c| c.id == id)
                            else {
                                kept.push(event);
                                continue;
                            };
                            contact.at = pos;
                            if (pos - contact.start).length() > SLOP {
                                self.moved = true;
                            }
                            if self.painting == Some(id) {
                                kept.push(event);
                            } else {
                                taken.push(pos);
                            }
                        }
                        TouchPhase::End | TouchPhase::Cancel => {
                            let Some(index) = self.contacts.iter().position(|c| c.id == id) else {
                                kept.push(event);
                                continue;
                            };
                            self.contacts.remove(index);
                            changed = true;
                            if self.painting == Some(id) {
                                self.painting = None;
                                kept.push(event);
                            } else {
                                taken.push(pos);
                                lifted = true;
                            }
                            if self.contacts.is_empty()
                                && frame.mode != TouchMode::Off
                                && phase == TouchPhase::End
                                && !self.moved
                                && !self.painted
                                && frame.time - self.started <= TAP_TIME
                            {
                                match self.most {
                                    2 => out.push(Gesture::Undo),
                                    3 => out.push(Gesture::Redo),
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                Event::PointerMoved(pos)
                | Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    ..
                } if taken.iter().any(|t| (*t - pos).length() < 0.5) => {}
                Event::PointerGone if lifted => {}
                other => kept.push(other),
            }
        }
        *events = kept;
        if frame.mode != TouchMode::Off
            && self.painting.is_none()
            && let Some(view) = self.view(frame.rotate)
        {
            out.insert(0, view);
        }
        if changed {
            // A finger came or went: measure from where they all are now,
            // so the view does not jump.
            for contact in &mut self.contacts {
                contact.base = contact.at;
            }
        }
        out
    }

    /// The view change since the last one, once the fingers have moved
    /// further than a tap allows.
    fn view(&mut self, rotate: bool) -> Option<Gesture> {
        if !self.moved || self.contacts.is_empty() {
            return None;
        }
        let gesture = match self.contacts.as_slice() {
            [one] => Gesture::View {
                anchor: one.base,
                pan: one.at - one.base,
                zoom: 1.0,
                turn: 0.0,
            },
            [a, b, ..] => {
                let before = (b.base - a.base, a.base + (b.base - a.base) / 2.0);
                let now = (b.at - a.at, a.at + (b.at - a.at) / 2.0);
                let zoom = if before.0.length() > 1.0 {
                    now.0.length() / before.0.length()
                } else {
                    1.0
                };
                let mut turn = 0.0;
                if rotate {
                    let angle = normalize(now.0.angle() - before.0.angle());
                    if self.turning {
                        turn = angle;
                    } else if angle.abs() > TURN_LATCH {
                        // Turned far enough: the view turns, all of it.
                        self.turning = true;
                        turn = angle;
                    }
                }
                Gesture::View {
                    anchor: before.1,
                    pan: now.1 - before.1,
                    zoom,
                    turn,
                }
            }
            [] => return None,
        };
        let still = matches!(
            gesture,
            Gesture::View { pan, zoom, turn, .. }
                if pan == Vec2::ZERO && zoom == 1.0 && turn == 0.0
        );
        if still {
            return None;
        }
        // Until the view turns, the fingers' angle keeps counting from
        // where they started, so a slow twist still reaches the latch.
        let keep_angle = rotate && !self.turning && self.contacts.len() >= 2;
        let angle_base = keep_angle.then(|| (self.contacts[0].base, self.contacts[1].base));
        for contact in &mut self.contacts {
            contact.base = contact.at;
        }
        if let Some((a, b)) = angle_base {
            // Keep the old pair's direction, at the new place and size.
            let (now_a, now_b) = (self.contacts[0].at, self.contacts[1].at);
            let middle = now_a + (now_b - now_a) / 2.0;
            let half = (b - a).normalized() * (now_b - now_a).length() / 2.0;
            self.contacts[0].base = middle - half;
            self.contacts[1].base = middle + half;
        }
        Some(gesture)
    }
}

fn normalize(angle: f32) -> f32 {
    crate::view::normalize(angle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{TouchDeviceId, TouchId, pos2};

    fn touch(id: u64, phase: TouchPhase, x: f32, y: f32) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(1),
            id: TouchId(id),
            phase,
            pos: pos2(x, y),
            force: None,
        }
    }

    struct Run {
        gestures: Gestures,
        time: f64,
        mode: TouchMode,
        rotate: bool,
        pen_near: bool,
    }

    impl Run {
        fn new() -> Self {
            Self {
                gestures: Gestures::default(),
                time: 0.0,
                mode: TouchMode::Gestures,
                rotate: true,
                pen_near: false,
            }
        }
        /// One frame, 50 ms after the last; the canvas is x below 500.
        fn frame(&mut self, events: Vec<Event>) -> (Vec<Gesture>, Vec<Event>) {
            self.time += 0.05;
            let mut events = events;
            let on_canvas = |p: Pos2| p.x < 500.0;
            let frame = Frame {
                mode: self.mode,
                rotate: self.rotate,
                pen_near: self.pen_near,
                time: self.time,
                on_canvas: &on_canvas,
            };
            let out = self.gestures.take(&mut events, &frame);
            (out, events)
        }
        /// Two fingers down at these points, then moved to those in
        /// `steps` frames; every view change, composed.
        fn two(&mut self, from: [Pos2; 2], to: [Pos2; 2], steps: usize) -> Vec<Gesture> {
            let mut all = Vec::new();
            let (out, _) = self.frame(vec![
                touch(1, TouchPhase::Start, from[0].x, from[0].y),
                touch(2, TouchPhase::Start, from[1].x, from[1].y),
            ]);
            all.extend(out);
            for step in 1..=steps {
                let t = step as f32 / steps as f32;
                let a = from[0] + (to[0] - from[0]) * t;
                let b = from[1] + (to[1] - from[1]) * t;
                let (out, _) = self.frame(vec![
                    touch(1, TouchPhase::Move, a.x, a.y),
                    touch(2, TouchPhase::Move, b.x, b.y),
                ]);
                all.extend(out);
            }
            all
        }
    }

    /// Where the view changes take a screen point, applied in order.
    fn follow(gestures: &[Gesture], mut p: Pos2) -> Pos2 {
        for gesture in gestures {
            if let Gesture::View {
                anchor,
                pan,
                zoom,
                turn,
            } = *gesture
            {
                let v = crate::view::rotate((p - anchor) * zoom, turn);
                p = anchor + v + pan;
            }
        }
        p
    }

    fn zoom_of(gestures: &[Gesture]) -> f32 {
        gestures
            .iter()
            .map(|g| match g {
                Gesture::View { zoom, .. } => *zoom,
                _ => 1.0,
            })
            .product()
    }

    fn turn_of(gestures: &[Gesture]) -> f32 {
        gestures
            .iter()
            .map(|g| match g {
                Gesture::View { turn, .. } => *turn,
                _ => 0.0,
            })
            .sum()
    }

    fn close(a: Pos2, b: Pos2) -> bool {
        (a - b).length() < 0.05
    }

    #[test]
    fn a_pinch_zooms_about_the_fingers_and_what_was_under_them_stays_there() {
        let mut run = Run::new();
        let out = run.two(
            [pos2(100.0, 100.0), pos2(200.0, 100.0)],
            [pos2(50.0, 100.0), pos2(250.0, 100.0)],
            8,
        );
        assert!((zoom_of(&out) - 2.0).abs() < 1e-4, "{out:?}");
        assert!(turn_of(&out).abs() < 1e-6);
        // The canvas points under each finger end under it again.
        assert!(close(follow(&out, pos2(100.0, 100.0)), pos2(50.0, 100.0)));
        assert!(close(follow(&out, pos2(200.0, 100.0)), pos2(250.0, 100.0)));
        assert!(close(follow(&out, pos2(150.0, 100.0)), pos2(150.0, 100.0)));
    }

    #[test]
    fn two_fingers_dragged_together_pan_and_twisted_far_enough_turn() {
        let mut run = Run::new();
        let out = run.two(
            [pos2(100.0, 100.0), pos2(200.0, 100.0)],
            [pos2(160.0, 140.0), pos2(260.0, 140.0)],
            4,
        );
        assert!((zoom_of(&out) - 1.0).abs() < 1e-4);
        assert!(close(follow(&out, pos2(10.0, 10.0)), pos2(70.0, 50.0)));

        // A small twist does not turn the view...
        let mut run = Run::new();
        let small = 0.15f32; // about 9°
        let (s, c) = small.sin_cos();
        let out = run.two(
            [pos2(100.0, 100.0), pos2(200.0, 100.0)],
            [
                pos2(150.0 - 50.0 * c, 100.0 - 50.0 * s),
                pos2(150.0 + 50.0 * c, 100.0 + 50.0 * s),
            ],
            6,
        );
        assert_eq!(turn_of(&out), 0.0);
        // ...a larger one turns it all the way, the latch included, so the
        // fingers keep the same canvas points under them.
        let mut run = Run::new();
        let big = 0.6f32;
        let (s, c) = big.sin_cos();
        let to = [
            pos2(150.0 - 50.0 * c, 100.0 - 50.0 * s),
            pos2(150.0 + 50.0 * c, 100.0 + 50.0 * s),
        ];
        let out = run.two([pos2(100.0, 100.0), pos2(200.0, 100.0)], to, 12);
        assert!((turn_of(&out) - big).abs() < 1e-3, "{}", turn_of(&out));
        assert!(close(follow(&out, pos2(100.0, 100.0)), to[0]));
        assert!(close(follow(&out, pos2(200.0, 100.0)), to[1]));
        // With turning switched off, the same twist leaves the angle alone.
        let mut run = Run::new();
        run.rotate = false;
        let out = run.two([pos2(100.0, 100.0), pos2(200.0, 100.0)], to, 12);
        assert_eq!(turn_of(&out), 0.0);
    }

    #[test]
    fn one_finger_pans_once_it_moves_further_than_a_tap() {
        let mut run = Run::new();
        let (out, events) = run.frame(vec![touch(1, TouchPhase::Start, 100.0, 100.0)]);
        assert!(out.is_empty() && events.is_empty());
        let (out, _) = run.frame(vec![touch(1, TouchPhase::Move, 104.0, 100.0)]);
        assert!(out.is_empty(), "within the tap's slop: {out:?}");
        let (out, _) = run.frame(vec![touch(1, TouchPhase::Move, 130.0, 120.0)]);
        assert!(
            close(follow(&out, pos2(0.0, 0.0)), pos2(30.0, 20.0)),
            "{out:?}"
        );
        let (out, _) = run.frame(vec![touch(1, TouchPhase::End, 130.0, 120.0)]);
        assert!(out.is_empty());
        assert!(run.gestures.contacts.is_empty());
    }

    #[test]
    fn two_and_three_finger_taps_undo_and_redo_but_slow_or_moving_ones_do_not() {
        let tap = |fingers: u64, hold: usize, drift: f32| {
            let mut run = Run::new();
            let mut all = Vec::new();
            let starts = (1..=fingers)
                .map(|i| touch(i, TouchPhase::Start, 100.0 * i as f32, 100.0))
                .collect();
            all.extend(run.frame(starts).0);
            for _ in 0..hold {
                let moves = (1..=fingers)
                    .map(|i| touch(i, TouchPhase::Move, 100.0 * i as f32 + drift, 100.0))
                    .collect();
                all.extend(run.frame(moves).0);
            }
            let ends = (1..=fingers)
                .map(|i| touch(i, TouchPhase::End, 100.0 * i as f32 + drift, 100.0))
                .collect();
            all.extend(run.frame(ends).0);
            all.retain(|g| !matches!(g, Gesture::View { .. }));
            all
        };
        assert_eq!(tap(2, 2, 2.0), [Gesture::Undo]);
        assert_eq!(tap(3, 2, 0.0), [Gesture::Redo]);
        assert!(tap(1, 2, 0.0).is_empty());
        assert!(tap(4, 2, 0.0).is_empty());
        assert!(tap(2, 8, 0.0).is_empty(), "held too long");
        assert!(tap(2, 2, 30.0).is_empty(), "moved");
    }

    #[test]
    fn canvas_fingers_and_their_pointer_echoes_are_taken_and_others_left_alone() {
        let mut run = Run::new();
        let echo = |x: f32, pressed: Option<bool>| match pressed {
            Some(pressed) => Event::PointerButton {
                pos: pos2(x, 100.0),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
            None => Event::PointerMoved(pos2(x, 100.0)),
        };
        let (_, events) = run.frame(vec![
            touch(1, TouchPhase::Start, 100.0, 100.0),
            echo(100.0, None),
            echo(100.0, Some(true)),
            // A finger on a panel stays a touch for the panel.
            touch(9, TouchPhase::Start, 700.0, 100.0),
            Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        ]);
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(events[0], Event::Touch { id: TouchId(9), .. }));
        assert!(matches!(events[1], Event::Key { .. }));
        let (_, events) = run.frame(vec![
            touch(1, TouchPhase::End, 100.0, 100.0),
            echo(100.0, Some(false)),
            Event::PointerGone,
            touch(9, TouchPhase::Move, 710.0, 100.0),
        ]);
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(matches!(events[0], Event::Touch { id: TouchId(9), .. }));
    }

    #[test]
    fn near_the_pen_fingers_are_left_out_until_they_lift() {
        let mut run = Run::new();
        run.pen_near = true;
        let (out, events) = run.frame(vec![
            touch(1, TouchPhase::Start, 100.0, 100.0),
            touch(2, TouchPhase::Start, 200.0, 100.0),
        ]);
        assert!(out.is_empty() && events.len() == 2);
        // The pen leaves; the palm still resting does nothing.
        run.pen_near = false;
        let (out, events) = run.frame(vec![
            touch(1, TouchPhase::Move, 150.0, 140.0),
            touch(1, TouchPhase::End, 150.0, 140.0),
            touch(2, TouchPhase::End, 200.0, 100.0),
        ]);
        assert!(out.is_empty() && events.len() == 3);
        // A pen coming near during a gesture ends it.
        let out = run.two(
            [pos2(100.0, 100.0), pos2(200.0, 100.0)],
            [pos2(50.0, 100.0), pos2(250.0, 100.0)],
            2,
        );
        assert!(!out.is_empty());
        run.pen_near = true;
        let (out, events) = run.frame(vec![touch(1, TouchPhase::Move, 10.0, 100.0)]);
        assert!(out.is_empty() && events.len() == 1);
        assert!(run.gestures.contacts.is_empty());
    }

    #[test]
    fn painting_with_one_finger_is_canceled_when_a_second_finger_lands() {
        let mut run = Run::new();
        run.mode = TouchMode::PaintAndGestures;
        let (out, events) = run.frame(vec![touch(1, TouchPhase::Start, 100.0, 100.0)]);
        assert!(out.is_empty());
        assert_eq!(events.len(), 1, "the painting finger passes through");
        let (out, events) = run.frame(vec![touch(1, TouchPhase::Move, 140.0, 100.0)]);
        assert!(
            out.is_empty() && events.len() == 1,
            "it paints, it does not pan"
        );
        let (_, events) = run.frame(vec![touch(2, TouchPhase::Start, 240.0, 100.0)]);
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            Event::Touch {
                id: TouchId(1),
                phase: TouchPhase::Cancel,
                ..
            }
        ));
        let (out, events) = run.frame(vec![
            touch(1, TouchPhase::Move, 120.0, 100.0),
            touch(2, TouchPhase::Move, 260.0, 100.0),
        ]);
        assert!(events.is_empty());
        assert!((zoom_of(&out) - 1.4).abs() < 1e-4, "{out:?}");
        // A gesture that began by painting is no tap.
        let (out, _) = run.frame(vec![
            touch(1, TouchPhase::End, 120.0, 100.0),
            touch(2, TouchPhase::End, 260.0, 100.0),
        ]);
        assert!(out.is_empty());
    }

    #[test]
    fn with_touch_off_fingers_on_the_canvas_do_nothing_at_all() {
        let mut run = Run::new();
        run.mode = TouchMode::Off;
        let out = run.two(
            [pos2(100.0, 100.0), pos2(200.0, 100.0)],
            [pos2(50.0, 100.0), pos2(250.0, 100.0)],
            4,
        );
        assert!(out.is_empty());
        let (_, events) = run.frame(vec![touch(3, TouchPhase::Start, 120.0, 100.0)]);
        assert!(events.is_empty(), "taken, so it cannot paint");
        let (out, _) = run.frame(vec![
            touch(1, TouchPhase::End, 50.0, 100.0),
            touch(2, TouchPhase::End, 250.0, 100.0),
            touch(3, TouchPhase::End, 120.0, 100.0),
        ]);
        assert!(out.is_empty());
    }

    #[test]
    fn a_tap_with_touch_off_undoes_nothing() {
        let mut run = Run::new();
        run.mode = TouchMode::Off;
        run.frame(vec![
            touch(1, TouchPhase::Start, 100.0, 100.0),
            touch(2, TouchPhase::Start, 200.0, 100.0),
        ]);
        let (out, _) = run.frame(vec![
            touch(1, TouchPhase::End, 100.0, 100.0),
            touch(2, TouchPhase::End, 200.0, 100.0),
        ]);
        assert!(out.is_empty());
    }
}
