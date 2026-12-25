//! The pen quick menu: the pen's side button (or a right-click) on the canvas
//! opens a ring around the tip with the starred brushes on its outer band,
//! recent colors on the middle one and a few chosen commands in the four
//! corners around an open middle. Tap anything, or hold the side button,
//! slide onto it and let go. A press outside, Esc or the side button again
//! closes it.
//!
//! The ring is workspace UI, never artwork: its commands are the ordinary
//! command list's and its brushes the library's favorites, so it keeps no
//! second copy of either. While it is open the canvas takes no pen input, and
//! a press that closes it is swallowed until it lifts, so it never paints.
//!
//! It is drawn as thin bands with the middle left open, so the canvas under
//! the tip stays in view; every item takes its whole slice of a band, so the
//! targets are large for a pen.
use crate::{Dudel, commands, egui};
use std::f32::consts::{PI, TAU};

/// Command slots in the middle band, at most.
pub(crate) const MOST_ACTIONS: usize = 8;
/// Brushes on the outer band and colors on the middle one, at most.
const MOST_BRUSHES: usize = 10;
const MOST_COLORS: usize = 8;
/// The bands at Medium size, from the tip outwards: the open middle, then
/// the commands, the colors and the brushes, with a narrow gap between.
const OPEN: f32 = 22.0;
const ACTIONS_OUT: f32 = 58.0;
const COLORS_IN: f32 = 61.0;
const COLORS_OUT: f32 = 85.0;
const BRUSHES_IN: f32 = 88.0;
const BRUSHES_OUT: f32 = 138.0;
const SWATCH: f32 = 9.0;
/// How far a held side button must travel before letting go picks.
const SLIDE: f32 = 12.0;

/// How large the ring is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum RingSize {
    Small,
    #[default]
    Medium,
    Large,
}
impl RingSize {
    pub(crate) const ALL: [RingSize; 3] = [RingSize::Small, RingSize::Medium, RingSize::Large];
    fn scale(self) -> f32 {
        match self {
            RingSize::Small => 0.85,
            RingSize::Medium => 1.0,
            RingSize::Large => 1.25,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            RingSize::Small => "Small",
            RingSize::Medium => "Medium",
            RingSize::Large => "Large",
        }
    }
}

/// What the outer band holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum BrushBand {
    /// Brushes starred in the library.
    #[default]
    Favorites,
    /// The brushes of the group in hand (Pencil, Pen, Brush, Airbrush…).
    Group,
    Off,
}
/// What the color band holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum ColorBand {
    #[default]
    Recent,
    /// The first swatches of the palette.
    Palette,
    Off,
}

/// The quick menu as the artist set it up.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct QuickMenuPrefs {
    /// The commands in the middle band, by command id, in reading order.
    pub(crate) actions: Vec<String>,
    pub(crate) size: RingSize,
    pub(crate) brushes: BrushBand,
    pub(crate) colors: ColorBand,
}

impl Default for QuickMenuPrefs {
    fn default() -> Self {
        Self {
            actions: ["edit.undo", "edit.redo", "tool.eraser", "view.flip"]
                .map(String::from)
                .to_vec(),
            size: RingSize::default(),
            brushes: BrushBand::default(),
            colors: ColorBand::default(),
        }
    }
}

impl QuickMenuPrefs {
    /// Make saved slots safe: known commands only, at most `MOST_ACTIONS`.
    pub(crate) fn sanitized(mut self) -> Self {
        self.actions
            .retain(|id| commands::COMMANDS.iter().any(|c| c.id == id));
        self.actions.truncate(MOST_ACTIONS);
        self
    }
    fn commands(&self) -> Vec<&'static commands::Command> {
        self.actions
            .iter()
            .filter_map(|id| commands::COMMANDS.iter().find(|c| c.id == id))
            .collect()
    }
}

/// The ring's bands, scaled to its size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ring {
    open: f32,
    actions_out: f32,
    colors_in: f32,
    colors_out: f32,
    brushes_in: f32,
    brushes_out: f32,
}
impl Ring {
    pub(crate) fn new(size: RingSize) -> Self {
        let s = size.scale();
        Ring {
            open: OPEN * s,
            actions_out: ACTIONS_OUT * s,
            colors_in: COLORS_IN * s,
            colors_out: COLORS_OUT * s,
            brushes_in: BRUSHES_IN * s,
            brushes_out: BRUSHES_OUT * s,
        }
    }
    /// The ring's reach from the tip, past which a press closes it.
    pub(crate) fn reach(&self) -> f32 {
        self.brushes_out + 6.0
    }
    /// The middle of the color band, where the swatches sit.
    pub(crate) fn color_ring(&self) -> f32 {
        (self.colors_in + self.colors_out) / 2.0
    }
}

/// Where each of `count` command slots sits, as a turn from the top,
/// clockwise: even slices starting half a slice past the top, in reading
/// order (top row first, left to right). Four make the four corners.
fn action_turns(count: usize) -> Vec<f32> {
    let width = TAU / count.max(1) as f32;
    let mut turns: Vec<f32> = (0..count)
        .map(|i| ((i as f32 + 0.5) * width).rem_euclid(TAU))
        .collect();
    let row = |t: f32| (-t.cos() * 100.0).round() as i32;
    turns.sort_by(|a, b| row(*a).cmp(&row(*b)).then(a.sin().total_cmp(&b.sin())));
    // Turns past half way read as negative, so the left side sorts first.
    turns
        .into_iter()
        .map(|t| if t > PI { t - TAU } else { t })
        .collect()
}

/// The open ring.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QuickMenu {
    /// Its middle on screen.
    pub(crate) center: egui::Pos2,
    /// Where the press that opened it was, which may be off the middle near
    /// the canvas's edges: letting go there picks nothing.
    opened_at: egui::Pos2,
    /// The project tab it opened over; another tab closes it.
    tab: usize,
    /// Closed by a press, which the canvas mustn't see until it lifts.
    closing: bool,
}

/// A command's name, short enough for a slot in the middle of the ring.
fn short(command: &commands::Command) -> &'static str {
    match command.id {
        "view.flip" => "Flip",
        "edit.transform" => "Transform",
        "selection.none" => "Deselect",
        "selection.all" => "Select all",
        "layer.new" => "New layer",
        _ => command
            .label
            .split([' ', '…', '/'])
            .find(|word| !word.is_empty())
            .unwrap_or(command.label),
    }
}

/// Something on the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Action(usize),
    Color(usize),
    Brush(usize),
}

/// The turn of `offset` from the top, clockwise, in 0..TAU.
fn turn_of(offset: egui::Vec2) -> f32 {
    offset.x.atan2(-offset.y).rem_euclid(TAU)
}

/// How far apart two turns are, the short way round.
fn apart(a: f32, b: f32) -> f32 {
    ((a - b + PI).rem_euclid(TAU) - PI).abs()
}

/// The point `radius` out from `center` at `turn` from the top, clockwise.
fn at_turn(center: egui::Pos2, radius: f32, turn: f32) -> egui::Pos2 {
    center + radius * egui::vec2(turn.sin(), -turn.cos())
}

/// Which of `count` even slices, the first centered at the top, holds `turn`.
fn slice(turn: f32, count: usize) -> usize {
    let width = TAU / count.max(1) as f32;
    ((turn / width).round() as usize) % count.max(1)
}

/// The item under `offset` from the ring's middle, if any. Gaps between
/// bands belong to the nearer band, so no tap falls between targets.
fn slot_at(
    ring: &Ring,
    offset: egui::Vec2,
    actions: usize,
    colors: usize,
    brushes: usize,
) -> Option<Slot> {
    let distance = offset.length();
    let turn = turn_of(offset);
    let gap = (ring.colors_in - ring.actions_out) / 2.0;
    if (ring.open..ring.actions_out + gap).contains(&distance) {
        let width = TAU / actions.max(1) as f32;
        return action_turns(actions)
            .iter()
            .position(|t| apart(turn, *t) <= width / 2.0 + 1e-4)
            .map(Slot::Action);
    }
    if (ring.actions_out + gap..ring.brushes_in - gap).contains(&distance) {
        return (colors > 0).then(|| Slot::Color(slice(turn, colors)));
    }
    if (ring.brushes_in - gap..=ring.brushes_out + 2.0).contains(&distance) {
        return (brushes > 0).then(|| Slot::Brush(slice(turn, brushes)));
    }
    None
}

/// An arc of `radius` from turn `from` to `to`, as a line to stroke.
fn arc(center: egui::Pos2, radius: f32, from: f32, to: f32) -> Vec<egui::Pos2> {
    let steps = (((to - from).abs() / (TAU / 120.0)).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| at_turn(center, radius, from + (to - from) * i as f32 / steps as f32))
        .collect()
}

/// Fill the part of the band between `inner` and `outer` that runs from turn
/// `from` to `to`. A very wide stroke doesn't come out solid in egui, so this
/// is a mesh of triangles, with hairlines along its curved edges to smooth
/// them.
fn fill_arc(
    painter: &egui::Painter,
    center: egui::Pos2,
    (inner, outer): (f32, f32),
    (from, to): (f32, f32),
    color: egui::Color32,
) {
    let inside = arc(center, inner + 0.5, from, to);
    let outside = arc(center, outer - 0.5, from, to);
    let mut mesh = egui::Mesh::default();
    for (a, b) in inside.iter().zip(&outside) {
        mesh.colored_vertex(*a, color);
        mesh.colored_vertex(*b, color);
    }
    for i in 0..inside.len() as u32 - 1 {
        let at = i * 2;
        mesh.add_triangle(at, at + 1, at + 2);
        mesh.add_triangle(at + 1, at + 3, at + 2);
    }
    painter.add(mesh);
    let edge = egui::Stroke::new(1.0_f32, color);
    painter.add(egui::epaint::PathShape::line(inside, edge));
    painter.add(egui::epaint::PathShape::line(outside, edge));
}

/// Fill the slice of the band between `inner` and `outer` that runs from
/// turn `from` to `to`, leaving a hairline at its ends.
fn fill_slice(
    painter: &egui::Painter,
    center: egui::Pos2,
    (inner, outer): (f32, f32),
    (from, to): (f32, f32),
    color: egui::Color32,
) {
    let inset = if to - from >= TAU - 0.001 {
        0.0
    } else {
        1.5 / ((inner + outer) / 2.0)
    };
    fill_arc(
        painter,
        center,
        (inner + 1.0, outer - 1.0),
        (from + inset, to - inset),
        color,
    );
}

/// Draw a band: its fill and the lines between its slices at `bounds`
/// (turns). The narrow gaps between bands show the canvas, which keeps them
/// apart without outlines.
fn band(
    painter: &egui::Painter,
    center: egui::Pos2,
    (inner, outer): (f32, f32),
    bounds: impl IntoIterator<Item = f32>,
    visuals: &egui::Visuals,
) {
    let [r, g, b, _] = visuals.window_fill.to_opaque().to_array();
    let fill = egui::Color32::from_rgba_unmultiplied(r, g, b, 244);
    fill_arc(painter, center, (inner, outer), (0.0, TAU), fill);
    let line = egui::Stroke::new(1.0_f32, visuals.window_stroke.color.gamma_multiply(0.5));
    for turn in bounds {
        painter.line_segment(
            [
                at_turn(center, inner + 3.0, turn),
                at_turn(center, outer - 3.0, turn),
            ],
            line,
        );
    }
}

/// `text` laid out in at most two rows of `width`, ending in … if longer.
fn label(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    width: f32,
    color: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        egui::FontId::proportional(size),
        color,
        width,
    );
    job.wrap.max_rows = 2;
    job.halign = egui::Align::Center;
    painter.layout_job(job)
}

/// Paint `galley`, laid out centered, with its middle at `at`.
fn put(painter: &egui::Painter, galley: std::sync::Arc<egui::Galley>, at: egui::Pos2) {
    let top_left = at - galley.rect.center().to_vec2();
    painter.galley(top_left, galley, egui::Color32::PLACEHOLDER);
}

/// What the ring holds now, as the artist set it up.
pub(crate) struct Items {
    /// Library indices of the brushes on the outer band.
    brushes: Vec<usize>,
    colors: Vec<[u8; 3]>,
    actions: Vec<&'static commands::Command>,
    /// Why each command can't run now, if it can't.
    disabled: Vec<Option<&'static str>>,
}

impl Dudel {
    /// Whether the canvas leaves pen input to the quick menu.
    pub(crate) fn quick_menu_blocks_canvas(&self) -> bool {
        self.quick_menu.is_some()
    }

    /// Why the ring can't open now, if it can't: it would get in the way.
    fn quick_menu_unavailable(&self) -> bool {
        self.stroking
            || self.text_edit.is_some()
            || self.text_drag.is_some()
            || self.flat_drag.is_some()
            || self.affine_preview.is_some()
            || self.move_drag.is_some()
            || self.selection_drag.is_some()
    }

    fn quick_menu_ring(&self) -> Ring {
        Ring::new(self.quick_menu_prefs.size)
    }

    fn quick_menu_items(&self) -> Items {
        let prefs = &self.quick_menu_prefs;
        let brushes = match prefs.brushes {
            BrushBand::Favorites => (0..self.brushes.len())
                .filter(|&i| self.brushes[i].favorite)
                .take(MOST_BRUSHES)
                .collect(),
            BrushBand::Group => (0..self.brushes.len())
                .filter(|&i| self.brushes[i].group() == self.brush_group)
                .take(MOST_BRUSHES)
                .collect(),
            BrushBand::Off => Vec::new(),
        };
        let colors = match prefs.colors {
            ColorBand::Recent => self
                .recent_colors
                .iter()
                .copied()
                .take(MOST_COLORS)
                .collect(),
            ColorBand::Palette => self.palette.iter().copied().take(MOST_COLORS).collect(),
            ColorBand::Off => Vec::new(),
        };
        let actions = prefs.commands();
        let disabled = actions
            .iter()
            .map(|command| self.command_disabled(command.action))
            .collect();
        Items {
            brushes,
            colors,
            actions,
            disabled,
        }
    }

    /// Open the ring at `at`, kept inside `area` so nothing hangs off it.
    pub(crate) fn open_quick_menu(&mut self, at: egui::Pos2, area: egui::Rect) {
        let room = area.shrink(self.quick_menu_ring().reach());
        let center = if room.is_positive() {
            room.clamp(at)
        } else {
            area.center()
        };
        self.quick_menu = Some(QuickMenu {
            center,
            opened_at: at,
            tab: self.tabs.active,
            closing: false,
        });
    }

    /// The Quick menu command: open the ring where the pen or pointer is
    /// over the canvas, else in its middle; close it if it is open.
    pub(crate) fn toggle_quick_menu_here(&mut self) {
        if self.quick_menu.is_some() {
            self.close_quick_menu(false);
            return;
        }
        if self.quick_menu_unavailable() || !self.canvas_area.is_positive() {
            return;
        }
        let at = self
            .canvas_hover
            .filter(|at| self.canvas_area.contains(*at))
            .unwrap_or(self.canvas_area.center());
        self.open_quick_menu(at, self.canvas_area);
        // Opened by a key, there is no press to slide from.
        if let Some(menu) = &mut self.quick_menu {
            menu.opened_at = egui::pos2(f32::NAN, f32::NAN);
        }
    }

    /// Close the ring. A press that closed it stays the ring's until it lifts.
    pub(crate) fn close_quick_menu(&mut self, by_press: bool) {
        match &mut self.quick_menu {
            Some(menu) if by_press => menu.closing = true,
            _ => self.quick_menu = None,
        }
    }

    /// The side button or a right-click on the canvas does what Settings ›
    /// Pen asks (the ring by default); a press outside the ring closes it.
    /// `canvas` is the canvas's layer.
    pub(crate) fn quick_menu_input(
        &mut self,
        ctx: &egui::Context,
        area: egui::Rect,
        canvas: egui::LayerId,
    ) {
        self.canvas_hover = ctx.input(|i| i.pointer.hover_pos());
        let reach = self.quick_menu_ring().reach();
        if let Some(menu) = self.quick_menu {
            if menu.tab != self.tabs.active {
                self.quick_menu = None;
                return;
            }
            // A closing press is over once nothing is held.
            if menu.closing {
                if !ctx.input(|i| i.pointer.any_down()) {
                    self.quick_menu = None;
                }
                return;
            }
        }
        let presses: Vec<(egui::PointerButton, egui::Pos2)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed: true,
                        ..
                    } => Some((*button, *pos)),
                    _ => None,
                })
                .collect()
        });
        for (button, at) in presses {
            let on_canvas = area.contains(at) && ctx.layer_id_at(at) == Some(canvas);
            match (self.quick_menu, button) {
                (Some(_), egui::PointerButton::Secondary) => self.close_quick_menu(true),
                (Some(menu), _) if at.distance(menu.center) > reach => {
                    self.close_quick_menu(true);
                }
                (None, egui::PointerButton::Secondary)
                    if on_canvas && !self.quick_menu_unavailable() =>
                {
                    self.side_button_on_canvas(at, area);
                }
                _ => {}
            }
        }
    }

    /// The ring, while it is open.
    pub(crate) fn quick_menu_ui(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.quick_menu.filter(|m| !m.closing) else {
            return;
        };
        let center = menu.center;
        let ring = self.quick_menu_ring();
        let reach = ring.reach();
        let items = self.quick_menu_items();
        let hit = |at: egui::Pos2| {
            slot_at(
                &ring,
                at - center,
                items.actions.len(),
                items.colors.len(),
                items.brushes.len(),
            )
            .filter(|slot| !matches!(slot, Slot::Action(i) if items.disabled[*i].is_some()))
        };
        // Holding the side button, sliding onto an item and letting go picks
        // it, as long as the pen has moved from where it opened the ring.
        let released = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    ..
                } if menu.opened_at.x.is_nan() || pos.distance(menu.opened_at) > SLIDE => {
                    Some(*pos)
                }
                _ => None,
            })
        });
        let mut chosen = released.and_then(hit);
        egui::Area::new(egui::Id::new("pen quick menu"))
            .order(egui::Order::Foreground)
            // At once under the pen, rather than fading in.
            .fade_in(false)
            .fixed_pos(center - egui::Vec2::splat(reach))
            .constrain(false)
            .show(ctx, |ui| {
                let (_, response) =
                    ui.allocate_exact_size(egui::Vec2::splat(reach * 2.0), egui::Sense::click());
                // The slot under the pen, by its position: hovering, or
                // sliding with the side button held.
                let pointed = ui
                    .input(|i| i.pointer.hover_pos())
                    .filter(|_| response.hovered() || response.is_pointer_button_down_on())
                    .and_then(hit)
                    .or(chosen);
                self.paint_quick_menu(ui.painter(), ui.visuals(), center, &ring, &items, pointed);
                // The pointed item's full name or what it does.
                let tip = match pointed {
                    Some(Slot::Brush(slot)) => Some(self.brushes[items.brushes[slot]].name.clone()),
                    Some(Slot::Color(slot)) => Some(format!(
                        "Color #{}",
                        crate::color_wheel::hex(items.colors[slot])
                    )),
                    Some(Slot::Action(slot)) => {
                        let command = items.actions[slot];
                        Some(self.command_hint(command.action, command.label))
                    }
                    None => None,
                };
                let response = match tip {
                    Some(tip) if response.hovered() => response.on_hover_text(tip),
                    _ => response,
                };
                if response.clicked()
                    && let Some(at) = response.interact_pointer_pos()
                {
                    chosen = hit(at);
                }
            });
        match chosen {
            Some(Slot::Brush(slot)) => self.choose_brush(items.brushes[slot]),
            Some(Slot::Color(slot)) => {
                self.color = items.colors[slot];
                self.hsv = crate::color_wheel::rgb_to_hsv(self.color);
            }
            Some(Slot::Action(slot)) => self.execute_command(items.actions[slot].action),
            None => {}
        }
        if chosen.is_some() {
            self.close_quick_menu(true);
        }
    }

    /// Draws the ring around `center`, with `pointed` lit.
    fn paint_quick_menu(
        &self,
        painter: &egui::Painter,
        visuals: &egui::Visuals,
        center: egui::Pos2,
        ring: &Ring,
        items: &Items,
        pointed: Option<Slot>,
    ) {
        let hovered_fill = visuals.widgets.hovered.weak_bg_fill;
        let selected_fill = visuals.selection.bg_fill.gamma_multiply(0.55);
        let text = visuals.text_color();
        let strong = visuals.strong_text_color();
        // A faint shadow, so the ring reads on any artwork.
        painter.circle_stroke(
            center,
            ring.brushes_out + 2.5,
            egui::Stroke::new(5.0_f32, egui::Color32::from_black_alpha(28)),
        );

        // Commands: even slices around the open middle.
        let count = items.actions.len();
        let width = TAU / count.max(1) as f32;
        let turns = action_turns(count);
        band(
            painter,
            center,
            (ring.open, ring.actions_out),
            (0..count).filter(|_| count > 1).map(|i| i as f32 * width),
            visuals,
        );
        let middle = (ring.open + ring.actions_out) / 2.0;
        let (size, room) = if count <= 4 {
            (12.0, 52.0)
        } else {
            (10.5, (middle * width * 0.95).clamp(28.0, 52.0))
        };
        for (slot, command) in items.actions.iter().enumerate() {
            let turn = turns[slot];
            let selected = match command.action {
                commands::Action::FlipView => self.mirror,
                commands::Action::Tool(tool) => self.tool == tool,
                commands::Action::FocusMode => self.focus,
                commands::Action::ValueCheck => self.value_view.gray,
                _ => false,
            };
            let fill = if pointed == Some(Slot::Action(slot)) {
                Some(hovered_fill)
            } else {
                selected.then_some(selected_fill)
            };
            if let Some(fill) = fill {
                fill_slice(
                    painter,
                    center,
                    (ring.open, ring.actions_out),
                    (turn - width / 2.0, turn + width / 2.0),
                    fill,
                );
            }
            let color = if items.disabled[slot].is_some() {
                visuals.weak_text_color()
            } else if selected || pointed == Some(Slot::Action(slot)) {
                strong
            } else {
                text
            };
            // Smaller rather than broken inside a word.
            let name = short(command);
            let mut size = size * ring.open / OPEN;
            let longest = name
                .split(' ')
                .map(|word| {
                    painter
                        .layout_no_wrap(word.to_owned(), egui::FontId::proportional(size), color)
                        .size()
                        .x
                })
                .fold(0.0_f32, f32::max);
            if longest > room {
                size = (size * room / longest).max(8.0);
            }
            // A little slack: the layout wraps just short of the measured width.
            let galley = label(painter, name, size, room + 6.0, color);
            put(painter, galley, at_turn(center, middle + 1.0, turn));
        }

        // Colors, one slice each.
        if !items.colors.is_empty() {
            let width = TAU / items.colors.len() as f32;
            band(
                painter,
                center,
                (ring.colors_in, ring.colors_out),
                [],
                visuals,
            );
            for (slot, &color) in items.colors.iter().enumerate() {
                let turn = slot as f32 * width;
                if pointed == Some(Slot::Color(slot)) {
                    fill_slice(
                        painter,
                        center,
                        (ring.colors_in, ring.colors_out),
                        (turn - width / 2.0, turn + width / 2.0),
                        hovered_fill,
                    );
                }
                let at = at_turn(center, ring.color_ring(), turn);
                let swatch = SWATCH * ring.open / OPEN;
                painter.circle_filled(at, swatch, crate::color_wheel::color32(color));
                let edge = if color == self.color {
                    egui::Stroke::new(2.0_f32, visuals.selection.stroke.color)
                } else {
                    egui::Stroke::new(1.0_f32, visuals.window_stroke.color)
                };
                painter.circle_stroke(at, swatch + 1.0, edge);
            }
        }

        // Brushes, one slice each, or a hint to star some.
        let brush_band = (ring.brushes_in, ring.brushes_out);
        let middle = (ring.brushes_in + ring.brushes_out) / 2.0;
        if items.brushes.is_empty() {
            if self.quick_menu_prefs.brushes != BrushBand::Off {
                band(painter, center, brush_band, [], visuals);
                let hint = match self.quick_menu_prefs.brushes {
                    BrushBand::Favorites => "Star brushes in the library to put them here",
                    _ => "No brushes in this group",
                };
                let galley = label(painter, hint, 11.5, 120.0, visuals.weak_text_color());
                put(painter, galley, at_turn(center, middle, 0.0));
            }
        } else {
            let width = TAU / items.brushes.len() as f32;
            band(
                painter,
                center,
                brush_band,
                (0..items.brushes.len())
                    .filter(|_| items.brushes.len() > 1)
                    .map(|i| (i as f32 + 0.5) * width),
                visuals,
            );
            for (slot, &index) in items.brushes.iter().enumerate() {
                let turn = slot as f32 * width;
                let selected = index == self.selected_brush;
                let pointed_here = pointed == Some(Slot::Brush(slot));
                let fill = if pointed_here {
                    Some(hovered_fill)
                } else {
                    selected.then_some(selected_fill)
                };
                if let Some(fill) = fill {
                    fill_slice(
                        painter,
                        center,
                        brush_band,
                        (turn - width / 2.0, turn + width / 2.0),
                        fill,
                    );
                }
                let color = if selected || pointed_here {
                    strong
                } else {
                    text
                };
                // Room across the slice, but never past the band at its sides.
                let room = (middle * width * 0.8).clamp(56.0, 68.0);
                let galley = label(painter, &self.brushes[index].name, 12.5, room, color);
                put(painter, galley, at_turn(center, middle, turn));
            }
        }

        // A dot where the middle is, to aim by.
        painter.circle_stroke(
            center,
            2.5,
            egui::Stroke::new(1.0_f32, visuals.text_color().gamma_multiply(0.6)),
        );
    }

    /// Settings › Pen: the quick menu, set up and shown as it will look.
    pub(crate) fn quick_menu_settings_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(
            "The side button (or a right-click) on the canvas opens a ring around the pen. \
             Tap an item, or hold the button, slide onto one and let go.",
        );
        ui.add_space(6.0);
        egui::Grid::new("quick menu bands")
            .num_columns(2)
            .spacing(egui::vec2(10.0, 8.0))
            .show(ui, |ui| {
                let prefs = &mut self.quick_menu_prefs;
                ui.label("Size");
                let sizes: Vec<(RingSize, &str)> =
                    RingSize::ALL.iter().map(|s| (*s, s.name())).collect();
                crate::ui::widgets::segmented(ui, &mut prefs.size, &sizes);
                ui.end_row();
                ui.label("Outer band");
                crate::ui::widgets::segmented(
                    ui,
                    &mut prefs.brushes,
                    &[
                        (BrushBand::Favorites, "Starred"),
                        (BrushBand::Group, "This group"),
                        (BrushBand::Off, "Off"),
                    ],
                );
                ui.end_row();
                ui.label("Colors");
                crate::ui::widgets::segmented(
                    ui,
                    &mut prefs.colors,
                    &[
                        (ColorBand::Recent, "Recent"),
                        (ColorBand::Palette, "Palette"),
                        (ColorBand::Off, "Off"),
                    ],
                );
                ui.end_row();
            });
        ui.add_space(8.0);
        crate::dialogs::section_label(ui, "Commands in the middle");
        self.quick_menu_slots_ui(ui);
        ui.add_space(8.0);
        // The ring as it will look, at its chosen size if there is room.
        let ring = Ring::new(self.quick_menu_prefs.size);
        let side = ring.reach() * 2.0;
        let width = ui.available_width().max(side);
        let (row, _) = ui.allocate_exact_size(egui::vec2(width, side), egui::Sense::hover());
        let rect = egui::Rect::from_center_size(row.center(), egui::vec2(side, side));
        let items = self.quick_menu_items();
        let painter = ui.painter_at(row);
        painter.rect_filled(row, 8.0, ui.visuals().extreme_bg_color);
        self.paint_quick_menu(&painter, ui.visuals(), rect.center(), &ring, &items, None);
    }

    /// The command slots: each one's command, chosen from a searchable
    /// list, moved up or down, or taken out; and a slot to add.
    fn quick_menu_slots_ui(&mut self, ui: &mut egui::Ui) {
        let mut actions = self.quick_menu_prefs.actions.clone();
        let mut remove = None;
        let mut swap = None;
        for (slot, id) in actions.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.weak(format!("{}", slot + 1));
                command_picker(ui, ("quick menu slot", slot), id);
                if crate::icons::button(ui, crate::icons::Icon::ChevronUp, 22.0, false, slot > 0)
                    .on_hover_text("Earlier in the ring")
                    .clicked()
                    && slot > 0
                {
                    swap = Some(slot - 1);
                }
                if crate::icons::button(ui, crate::icons::Icon::Trash, 22.0, false, true)
                    .on_hover_text("Take this slot out")
                    .clicked()
                {
                    remove = Some(slot);
                }
            });
        }
        if let Some(slot) = swap {
            actions.swap(slot, slot + 1);
        }
        if let Some(slot) = remove {
            actions.remove(slot);
        }
        if actions.len() < MOST_ACTIONS && ui.button("Add a command").clicked() {
            actions.push("edit.undo".into());
        }
        if ui
            .small_button("Back to Undo, Redo, Eraser, Flip")
            .clicked()
        {
            actions = QuickMenuPrefs::default().actions;
        }
        if actions != self.quick_menu_prefs.actions {
            self.quick_menu_prefs.actions = actions;
        }
    }
}

/// A button showing the command `id` names; it opens a list of every
/// command with a search field at the top.
fn command_picker(ui: &mut egui::Ui, salt: impl std::hash::Hash, id: &mut String) {
    let salt = egui::Id::new(salt);
    let shown = commands::COMMANDS
        .iter()
        .find(|c| c.id == *id)
        .map_or("Choose…", |c| c.label);
    let button = ui.add(
        egui::Button::new(shown)
            .truncate()
            .min_size(egui::vec2(200.0, 0.0)),
    );
    egui::Popup::from_toggle_button_response(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(260.0);
            let filter_id = salt.with("filter");
            let mut filter: String = ui.data(|d| d.get_temp(filter_id)).unwrap_or_default();
            let edit = ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .hint_text("Search commands")
                    .desired_width(f32::INFINITY),
            );
            if !edit.has_focus() && filter.is_empty() {
                edit.request_focus();
            }
            ui.data_mut(|d| d.insert_temp(filter_id, filter.clone()));
            let words: Vec<String> = filter
                .to_lowercase()
                .split_whitespace()
                .map(String::from)
                .collect();
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    for command in commands::COMMANDS {
                        let haystack =
                            format!("{} {} {}", command.label, command.id, command.aliases)
                                .to_lowercase();
                        if !words.iter().all(|w| haystack.contains(w.as_str())) {
                            continue;
                        }
                        if ui
                            .selectable_label(*id == command.id, command.label)
                            .clicked()
                        {
                            *id = command.id.to_owned();
                            ui.data_mut(|d| d.remove::<String>(filter_id));
                            ui.close();
                        }
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_saved_slots_are_known_commands() {
        let defaults = QuickMenuPrefs::default().sanitized();
        assert_eq!(defaults.actions.len(), 4, "every default exists");
        let saved = QuickMenuPrefs {
            actions: [
                "edit.undo",
                "no.such",
                "edit.redo",
                "tool.brush",
                "tool.fill",
                "view.fit",
            ]
            .map(String::from)
            .to_vec(),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(
            saved.actions,
            [
                "edit.undo",
                "edit.redo",
                "tool.brush",
                "tool.fill",
                "view.fit"
            ]
        );
    }

    #[test]
    fn slot_names_are_short() {
        for command in commands::COMMANDS {
            assert!(short(command).chars().count() <= 10, "{}", short(command));
        }
    }

    #[test]
    fn every_point_of_a_band_belongs_to_its_slice() {
        let ring = Ring::new(RingSize::Medium);
        let slot =
            |offset, actions, colors, brushes| slot_at(&ring, offset, actions, colors, brushes);
        let at = |radius: f32, degrees: f32| {
            at_turn(egui::Pos2::ZERO, radius, degrees.to_radians()).to_vec2()
        };
        // The open middle is the canvas's.
        assert_eq!(slot(at(10.0, 0.0), 4, 8, 10), None);
        // Commands: upper left and right first, as in reading order.
        assert_eq!(slot(at(40.0, -45.0), 4, 8, 10), Some(Slot::Action(0)));
        assert_eq!(slot(at(40.0, 10.0), 4, 8, 10), Some(Slot::Action(1)));
        assert_eq!(slot(at(40.0, 200.0), 4, 8, 10), Some(Slot::Action(2)));
        assert_eq!(slot(at(40.0, 100.0), 4, 8, 10), Some(Slot::Action(3)));
        assert_eq!(slot(at(40.0, 100.0), 0, 8, 10), None, "no commands");
        // Colors and brushes from the top, clockwise; gaps go to a band.
        assert_eq!(
            slot(at(ring.color_ring(), 0.0), 4, 8, 10),
            Some(Slot::Color(0))
        );
        assert_eq!(slot(at(59.5, 44.0), 4, 8, 10), Some(Slot::Color(1)));
        assert_eq!(slot(at(86.0, 350.0), 4, 8, 10), Some(Slot::Color(0)));
        assert_eq!(slot(at(87.0, 350.0), 4, 8, 10), Some(Slot::Brush(0)));
        assert_eq!(slot(at(120.0, 179.0), 4, 8, 10), Some(Slot::Brush(5)));
        assert_eq!(slot(at(120.0, 179.0), 4, 0, 0), None);
        assert_eq!(slot(at(ring.reach(), 0.0), 4, 8, 10), None, "past the ring");
    }

    #[test]
    fn any_number_of_commands_share_the_middle_band_evenly() {
        let ring = Ring::new(RingSize::Medium);
        for count in 1..=MOST_ACTIONS {
            let turns = action_turns(count);
            assert_eq!(turns.len(), count);
            // Each slot's own direction picks it.
            for (slot, turn) in turns.iter().enumerate() {
                let offset = at_turn(egui::Pos2::ZERO, 40.0, *turn).to_vec2();
                assert_eq!(
                    slot_at(&ring, offset, count, 0, 0),
                    Some(Slot::Action(slot)),
                    "{count}"
                );
            }
        }
        // Eight: the first two at the top, either side of it.
        let eight = action_turns(8);
        assert!(
            eight[0] < 0.0 && eight[1] > 0.0 && eight[0].abs() < 0.5,
            "{eight:?}"
        );
        // A larger ring reaches further.
        assert!(Ring::new(RingSize::Large).reach() > ring.reach());
    }
}
