//! The bars of the Slate, Float and Atelier styles: menus, the context bar,
//! the status line and Float's islands. Their panels are palettes in the
//! dock (`dock.rs`), so every feature is reachable in every style and any
//! palette can be moved, floated or closed.
use crate::tools::GroupIcon;
use crate::{
    Dudel,
    brush::BrushGroup,
    commands::Action,
    dock::Palette,
    egui,
    icons::{self, Icon},
    tools::Tool,
    ui::{
        style::{Active, Layout, Mode},
        widgets,
    },
};
use egui::{Align, Align2, Margin, Pos2, RichText, Vec2, vec2};

/// Panel arrangements of the styled layouts.
#[derive(Default)]
pub(crate) struct LayoutState {
    /// Each style's palettes, as the artist arranged them.
    pub(crate) docks: crate::dock::Docks,
}

/// Seconds the pen or a finger rests on a rail button to open its variants.
const HOLD: f64 = 0.45;

/// A tool rail entry: a brush group or a tool.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Group(BrushGroup),
    Tool(Tool),
}

/// The rail in its groups: paint, erase, fill and sample, select and move,
/// text and pointer.
fn rail_sections() -> Vec<Vec<Item>> {
    vec![
        BrushGroup::ALL.into_iter().map(Item::Group).collect(),
        vec![Item::Tool(Tool::Eraser)],
        vec![Item::Tool(Tool::Fill), Item::Tool(Tool::Picker)],
        vec![
            Item::Tool(Tool::Select),
            Item::Tool(Tool::Lasso),
            Item::Tool(Tool::Move),
        ],
        vec![Item::Tool(Tool::Text), Item::Tool(Tool::Pointer)],
    ]
}

/// The palettes an Atelier workspace brings forward.
fn mode_palettes(mode: Mode) -> &'static [Palette] {
    match mode {
        Mode::Draw => &[Palette::ToolProperty, Palette::Layers],
        Mode::Paint => &[Palette::Color, Palette::Layers],
        Mode::Animate => &[Palette::Timeline, Palette::Layers],
    }
}

/// Float's islands, as [`Dudel::windows_above_islands`] knows them.
const ISLANDS: [&str; 4] = ["left", "right", "rail", "context"];

impl Dudel {
    /// Controls show as scrub fields instead of sliders.
    pub(crate) fn scrub_fields(&self) -> bool {
        self.interface.layout != Layout::Classic
    }

    /// Panels of the styled layouts. The Classic layout keeps its own code.
    pub(crate) fn styled_panels(&mut self, ctx: &egui::Context) {
        match self.interface.layout {
            Layout::Classic => {}
            Layout::Slate => self.slate(ctx),
            Layout::Float => self.float_bars(ctx),
            Layout::Atelier => self.atelier(ctx),
        }
    }

    /// Whether the current tool's settings are on screen in a styled layout.
    pub(crate) fn styled_tool_settings_open(&self) -> bool {
        self.palette_visible(Palette::ToolProperty)
    }

    /// The tool button in the options bar: show or hide the tool property.
    pub(crate) fn toggle_styled_tool_settings(&mut self) {
        self.toggle_palette(Palette::ToolProperty);
    }

    /// An Atelier workspace button: bring its palettes forward.
    fn choose_mode(&mut self, mode: Mode) {
        self.interface.mode = mode;
        for palette in mode_palettes(mode) {
            self.show_palette(*palette);
        }
    }

    // ------------------------------------------------------------ rail --

    fn item_state(&self, item: Item) -> (bool, Icon, &'static str, &'static str, bool) {
        let masked = !self.input_stroke_target().is_raster();
        match item {
            Item::Group(group) => (
                self.tool == Tool::Brush && self.brush_group == group,
                group.icon(),
                group.name(),
                group.hint(),
                true,
            ),
            Item::Tool(tool) => {
                let icon = if tool == Tool::Lasso && self.lasso.erase {
                    Icon::LassoErase
                } else if tool == Tool::Fill && self.gradient.active {
                    Icon::Gradient
                } else {
                    tool.icon()
                };
                (
                    self.tool == tool,
                    icon,
                    tool.name(),
                    tool.target_hint(masked),
                    matches!(tool, Tool::Eraser | Tool::Fill | Tool::Lasso | Tool::Select),
                )
            }
        }
    }

    /// One rail button. A click chooses it. Its variants (presets for a
    /// brush group, modes for a tool) open on a tap of the button that is
    /// already chosen, a press and hold, or the pen's side button or a
    /// right-click.
    ///
    /// egui's own context menu wants a right-click to press and release on
    /// the button with nothing in between, and closes on any left click; a
    /// pen's side button and tip together rarely give it that, so the menu
    /// opened and closed again at once.
    fn rail_button(&mut self, ui: &mut egui::Ui, item: Item, side: f32) {
        let (active, icon, name, hint, variants) = self.item_state(item);
        let action = match item {
            Item::Group(_) => Action::Tool(Tool::Brush),
            Item::Tool(tool) => Action::Tool(tool),
        };
        let response = icons::button(ui, icon, side, active, true).on_hover_text(format!(
            "{name} · {}\n{hint}\nTap again, press and hold, or right-click for {}",
            self.shortcuts.label(action),
            if matches!(item, Item::Group(_)) {
                "its presets"
            } else {
                "its options"
            }
        ));
        if variants {
            // A corner mark: this tool has variants.
            let r = response.rect.shrink(side * 0.1);
            let color = ui.visuals().weak_text_color();
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    r.right_bottom() - vec2(0.0, side * 0.16),
                    r.right_bottom(),
                    r.right_bottom() - vec2(side * 0.16, 0.0),
                ],
                color,
                egui::Stroke::NONE,
            ));
        }
        let id = response.id.with("variants");
        let open = egui::Popup::is_id_open(ui.ctx(), id);
        let down = response.is_pointer_button_down_on();
        let held = down
            && ui.input(|i| {
                i.pointer.could_any_button_be_click()
                    && i.pointer
                        .press_start_time()
                        .is_some_and(|start| i.time - start >= HOLD)
            });
        if down && !open {
            // Notice the hold while the pen rests on the button.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // The side button opens the menu as it is pressed over the button,
        // not on release, so the tip touching down in between can't undo it.
        let side_pressed = response.hovered()
            && ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
        let opening = !open
            && (held
                || side_pressed
                || response.secondary_clicked()
                || (response.clicked() && active));
        if response.clicked() && !active {
            match item {
                Item::Group(group) => self.select_brush_group(group),
                Item::Tool(tool) => self.select_tool(tool),
            }
        }
        // Clicks on the button itself never close its menu: the release that
        // ends a hold, or the tip landing while the side button is held.
        let on_button = down || response.contains_pointer();
        egui::Popup::menu(&response)
            .id(id)
            .open_memory(opening.then_some(egui::SetOpenCommand::Bool(true)))
            .close_behavior(if on_button {
                egui::PopupCloseBehavior::IgnoreClicks
            } else {
                egui::PopupCloseBehavior::CloseOnClickOutside
            })
            .show(|ui| self.variants_ui(ui, item));
    }

    /// The current color as a round button, the second color peeking out
    /// behind it; the ring is the accent while its popover is open.
    fn color_puck(&mut self, ui: &mut egui::Ui, side: f32) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
        let open = egui::Popup::is_id_open(ui.ctx(), response.id.with("color popover"));
        let ring = if open {
            Active::get(ui.ctx()).accent
        } else {
            ui.visuals().text_color()
        };
        let color = crate::color_wheel::color32;
        let radius = side * 0.3;
        ui.painter().circle(
            rect.center() + vec2(radius * 0.55, radius * 0.55),
            radius * 0.75,
            color(self.secondary),
            egui::Stroke::new(1.5_f32, ui.visuals().weak_text_color()),
        );
        ui.painter().circle(
            rect.center() - vec2(radius * 0.15, radius * 0.15),
            radius,
            color(self.paint_color()),
            egui::Stroke::new(2.5_f32, ring),
        );
        response.on_hover_text(format!(
            "{} · tap for the wheel, recent colors and swatches",
            self.color_tab_name()
        ))
    }

    /// The color popover, from Float's color dot and the color on its rail:
    /// a large wheel, both colors and hex, recent colors and swatches.
    fn color_popover(&mut self, response: &egui::Response, align: egui::RectAlign) {
        let id = response.id.with("color popover");
        let opening = response.clicked() && !egui::Popup::is_id_open(&response.ctx, id);
        egui::Popup::from_response(response)
            .id(id)
            .open_memory(if opening {
                Some(egui::SetOpenCommand::Bool(true))
            } else if response.clicked() {
                Some(egui::SetOpenCommand::Bool(false))
            } else {
                None
            })
            .align(align)
            .gap(8.0)
            .close_behavior(if response.clicked() {
                egui::PopupCloseBehavior::IgnoreClicks
            } else {
                egui::PopupCloseBehavior::CloseOnClickOutside
            })
            .show(|ui| self.color_popover_ui(ui));
    }

    fn variants_ui(&mut self, ui: &mut egui::Ui, item: Item) {
        ui.set_width(290.0);
        let room = (ui.ctx().content_rect().height() - 80.0).clamp(160.0, 460.0);
        match item {
            Item::Group(group) => {
                if self.tool != Tool::Brush || self.brush_group != group {
                    self.select_brush_group(group);
                }
                ui.strong(group.name());
                ui.allocate_ui(vec2(ui.available_width(), room), |ui| {
                    if ui
                        .push_id("rail presets", |ui| self.brush_library_ui(ui))
                        .inner
                    {
                        ui.close();
                    }
                });
            }
            Item::Tool(Tool::Fill) => {
                for (gradient, label) in [(false, "Fill an area"), (true, "Gradient")] {
                    if ui
                        .selectable_label(
                            self.tool == Tool::Fill && self.gradient.active == gradient,
                            label,
                        )
                        .clicked()
                    {
                        self.select_tool(Tool::Fill);
                        self.gradient.active = gradient;
                        ui.close();
                    }
                }
            }
            Item::Tool(Tool::Lasso) => {
                for (erase, label) in [(false, "Lasso fill"), (true, "Lasso erase")] {
                    if ui
                        .selectable_label(
                            self.tool == Tool::Lasso && self.lasso.erase == erase,
                            label,
                        )
                        .clicked()
                    {
                        self.select_tool(Tool::Lasso);
                        self.lasso.erase = erase;
                        ui.close();
                    }
                }
            }
            Item::Tool(Tool::Eraser) => {
                if self.tool != Tool::Eraser {
                    self.select_tool(Tool::Eraser);
                }
                self.eraser_mode_ui(ui);
            }
            Item::Tool(tool) => {
                if self.tool != tool {
                    self.select_tool(tool);
                }
                ui.strong(tool.name());
                egui::ScrollArea::vertical()
                    .id_salt("rail tool options")
                    .max_height(room)
                    .show(ui, |ui| self.tool_panel_ui(ui));
            }
        }
    }

    fn undo_redo_buttons(&mut self, ui: &mut egui::Ui, side: f32) {
        let busy = self.render_queue.busy();
        if icons::button(ui, Icon::Undo, side, false, self.can_undo())
            .on_hover_text(self.command_hint(Action::Undo, "Undo"))
            .clicked()
        {
            self.undo();
        }
        if icons::button(ui, Icon::Redo, side, false, self.history.can_redo() || busy)
            .on_hover_text(self.command_hint(Action::Redo, "Redo"))
            .clicked()
        {
            self.redo();
        }
    }

    /// The vertical rail in groups, with the colors, undo and redo always in
    /// view at the bottom.
    fn grouped_rail(&mut self, ui: &mut egui::Ui) {
        let side = ((ui.available_height() - 100.0) / 17.0).clamp(26.0, 36.0);
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("styled rail")
            .max_height((ui.available_height() - 3.0 * (side + 4.0) - 18.0).max(side))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for (index, section) in rail_sections().into_iter().enumerate() {
                        if index > 0 {
                            ui.add(egui::Separator::default().spacing(8.0).shrink(10.0));
                        }
                        for item in section {
                            self.rail_button(ui, item, side);
                        }
                    }
                    ui.add(egui::Separator::default().spacing(8.0).shrink(10.0));
                    self.extension_tools_ui(ui, side);
                });
            });
        ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing.y = 3.0;
            // Bottom-up: redo is placed first so undo sits above it.
            let busy = self.render_queue.busy();
            if icons::button(ui, Icon::Redo, side, false, self.history.can_redo() || busy)
                .on_hover_text(self.command_hint(Action::Redo, "Redo"))
                .clicked()
            {
                self.redo();
            }
            if icons::button(ui, Icon::Undo, side, false, self.can_undo())
                .on_hover_text(self.command_hint(Action::Undo, "Undo"))
                .clicked()
            {
                self.undo();
            }
            ui.add_space(4.0);
            self.rail_color_chips(ui, side);
        });
    }

    fn command_search_button(&mut self, ui: &mut egui::Ui, width: f32) {
        let label = format!("Search commands   {}", self.shortcuts.label(Action::Search));
        let button = egui::Button::new(RichText::new(label).weak())
            .fill(ui.visuals().extreme_bg_color)
            .min_size(vec2(width, 0.0));
        if ui
            .add(button)
            .on_hover_text("Find any command by name")
            .clicked()
        {
            self.open_command_search();
        }
    }

    pub(crate) fn color_tab_name(&self) -> &'static str {
        if self.input_stroke_target().is_raster() {
            "Color"
        } else {
            "Mask"
        }
    }

    /// The Tools palette: a rail when narrow, a grid of every tool when wide.
    pub(crate) fn tools_palette(&mut self, ui: &mut egui::Ui) {
        if ui.available_width() < 110.0 {
            egui::ScrollArea::vertical()
                .id_salt("tools palette")
                .show(ui, |ui| self.grouped_rail(ui));
            return;
        }
        let side = 36.0;
        egui::ScrollArea::vertical()
            .id_salt("tools grid")
            .max_height((ui.available_height() - side - 12.0).max(side))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for item in rail_sections().into_iter().flatten() {
                        self.rail_button(ui, item, side);
                    }
                });
            });
        self.rail_color_chips(ui, side);
    }

    /// In the palette styles the timeline is the Timeline palette, and
    /// closing it (Window › Timeline) hides it: no bar takes its place.
    /// Only Atelier's Animate mode, on a canvas without frames, offers to
    /// start animating here.
    fn timeline_panel(&mut self, ctx: &egui::Context, offer: bool) {
        if !self.show_panels || self.palette_present(Palette::Timeline) {
            return;
        }
        if offer && self.doc.animation.is_none() {
            egui::TopBottomPanel::bottom("timeline").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    icons::mark(ui, Icon::Onion, 22.0, ui.visuals().weak_text_color());
                    ui.label("This canvas has no frames yet.");
                    if ui.button("Turn on the animation timeline").clicked() {
                        self.execute_command(Action::AnimationTimeline);
                    }
                });
            });
        }
    }

    // ----------------------------------------------------------- Slate --

    fn slate(&mut self, ctx: &egui::Context) {
        let active = Active::get(ctx);
        egui::TopBottomPanel::top("menu")
            .frame(
                egui::Frame::new()
                    .fill(active.base)
                    .inner_margin(Margin::symmetric(8, 2)),
            )
            .show(ctx, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.label(
                        RichText::new("DUDEL")
                            .monospace()
                            .strong()
                            .color(active.accent),
                    );
                    ui.add_space(6.0);
                    self.menus(ui);
                    ui.add_space(12.0);
                    self.window_title_ui(ui);
                });
            });
        egui::TopBottomPanel::top("slate context")
            .frame(egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(8, 4)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let search = if ui.available_width() > 1100.0 {
                        230.0
                    } else {
                        0.0
                    };
                    let height = ui.spacing().interact_size.y;
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width() - search, height),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| self.options_bar(ui),
                    );
                    if search > 0.0 {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            self.command_search_button(ui, search - 12.0);
                        });
                    }
                });
            });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        self.timeline_panel(ctx, false);
        if self.affine_preview.is_some() && !self.palette_visible(Palette::ToolProperty) {
            // A transform's handles and Apply live in the tool property.
            self.show_palette(Palette::ToolProperty);
        }
    }

    // ----------------------------------------------------------- Float --

    /// Float's only bars: a slim title bar and the timeline.
    fn float_bars(&mut self, ctx: &egui::Context) {
        let active = Active::get(ctx);
        egui::TopBottomPanel::top("menu")
            .frame(
                egui::Frame::new()
                    .fill(active.base)
                    .inner_margin(Margin::symmetric(10, 2)),
            )
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 28.0),
                    egui::Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.label(RichText::new("Dudel").strong().color(active.accent));
                        self.window_title_ui(ui);
                    },
                );
            });
        self.timeline_panel(ctx, false);
    }

    fn island(
        ctx: &egui::Context,
        id: &str,
        pos: Pos2,
        pivot: Align2,
        calm: bool,
        add: impl FnOnce(&mut egui::Ui),
    ) -> egui::Rect {
        let response = egui::Area::new(egui::Id::new(("float island", id)))
            .fixed_pos(pos)
            .pivot(pivot)
            .constrain(true)
            // While a stroke is drawn the islands fade and let the pen
            // through, so a stroke can pass under them.
            .interactable(!calm)
            .show(ctx, |ui| {
                if calm {
                    ui.multiply_opacity(0.18);
                }
                let fill = ui.visuals().window_fill;
                egui::Frame::new()
                    .fill(fill.gamma_multiply(0.96))
                    .stroke(ui.visuals().window_stroke)
                    .corner_radius(egui::CornerRadius::same(
                        (ui.spacing().interact_size.y / 2.0 + 6.0).min(30.0) as u8,
                    ))
                    .shadow(ui.visuals().popup_shadow)
                    .inner_margin(Margin::same(6))
                    .show(ui, add);
            });
        response.response.rect
    }

    /// Windows stay above Float's islands, which would cover a title bar and
    /// with it the only way to move the window: a pressed island rises like
    /// any area, and a window that opens with it can start below.
    pub(crate) fn windows_above_islands(&self, ctx: &egui::Context) {
        if self.interface.layout != Layout::Float {
            return;
        }
        let islands = ISLANDS.map(|id| egui::Id::new(("float island", id)));
        let raised: Vec<egui::LayerId> = ctx.memory(|memory| {
            let order: Vec<egui::LayerId> = memory
                .layer_ids()
                .filter(|layer| layer.order == egui::Order::Middle)
                .filter(|layer| memory.areas().is_visible(layer))
                .collect();
            let island = |layer: &egui::LayerId| islands.contains(&layer.id);
            let highest = order.iter().rposition(island);
            let lowest = order.iter().position(|layer| !island(layer));
            // Only when the order is wrong: raising a layer counts as showing
            // it, so doing it every frame would keep closed windows around.
            match (highest, lowest) {
                (Some(highest), Some(lowest)) if lowest < highest => {
                    order.into_iter().filter(|layer| !island(layer)).collect()
                }
                _ => Vec::new(),
            }
        });
        if !raised.is_empty() {
            for layer in raised {
                ctx.move_to_top(layer);
            }
            ctx.request_repaint();
        }
    }

    /// Float's islands, drawn over the canvas after it is laid out.
    pub(crate) fn float_overlays(&mut self, ctx: &egui::Context) {
        if self.interface.layout != Layout::Float || self.studio_tab_shown() {
            return;
        }
        let area = if self.canvas_area.is_positive() {
            self.canvas_area
        } else {
            ctx.content_rect()
        };
        let side = ctx.style().spacing.interact_size.y.clamp(30.0, 46.0);
        let margin = 12.0;
        let calm = self.stroking;
        // Left island: menus, search, view and the selection tools.
        Self::island(
            ctx,
            "left",
            area.left_top() + vec2(margin, margin),
            Align2::LEFT_TOP,
            calm,
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let menu =
                        icons::button(ui, Icon::Menu, side, false, true).on_hover_text("Menus");
                    egui::Popup::menu(&menu).show(|ui| self.menus(ui));
                    if icons::button(ui, Icon::Search, side, false, true)
                        .on_hover_text(self.command_hint(Action::Search, "Search commands"))
                        .clicked()
                    {
                        self.open_command_search();
                    }
                    if icons::button(ui, Icon::Fit, side, false, true)
                        .on_hover_text(self.command_hint(Action::Fit, "Fit the canvas"))
                        .clicked()
                    {
                        self.execute_command(Action::Fit);
                    }
                    if self.doc.animation.is_some()
                        && icons::button(ui, Icon::Play, side, false, true)
                            .on_hover_text(self.command_hint(Action::PlayAnimation, "Play or stop"))
                            .clicked()
                    {
                        self.execute_command(Action::PlayAnimation);
                    }
                    ui.separator();
                    for item in [
                        Tool::Select,
                        Tool::Lasso,
                        Tool::Move,
                        Tool::Text,
                        Tool::Pointer,
                    ] {
                        self.rail_button(ui, Item::Tool(item), side);
                    }
                });
            },
        );
        if !self.show_panels {
            return;
        }
        // Right island: painting tools and the palettes.
        Self::island(
            ctx,
            "right",
            area.right_top() + vec2(-margin, margin),
            Align2::RIGHT_TOP,
            calm,
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for group in BrushGroup::ALL {
                        self.rail_button(ui, Item::Group(group), side);
                    }
                    for tool in [Tool::Eraser, Tool::Fill, Tool::Picker] {
                        self.rail_button(ui, Item::Tool(tool), side);
                    }
                    ui.separator();
                    for (palette, icon) in [
                        (Palette::Brushes, Icon::Grid),
                        (Palette::ToolProperty, Icon::Sliders),
                        (Palette::Layers, Icon::Layers),
                        (Palette::Navigator, Icon::ZoomIn),
                    ] {
                        let open = self.palette_visible(palette);
                        if icons::button(ui, icon, side, open, true)
                            .on_hover_text(palette.name())
                            .clicked()
                        {
                            self.toggle_palette(palette);
                        }
                    }
                    // The color dot opens the color popover below it.
                    let response = self.color_puck(ui, side);
                    self.color_popover(&response, egui::RectAlign::BOTTOM_END);
                });
            },
        );
        // The side rail: brush size and opacity, undo and redo.
        let rail_x = if self.interface.rails_right {
            area.right() - margin
        } else {
            area.left() + margin
        };
        let rail_pivot = if self.interface.rails_right {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };
        if matches!(
            self.tool,
            Tool::Brush | Tool::Eraser | Tool::Lasso | Tool::Fill
        ) {
            Self::island(
                ctx,
                "rail",
                egui::pos2(rail_x, area.center().y),
                rail_pivot,
                calm,
                |ui| {
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.spacing_mut().slider_width = (area.height() * 0.16).clamp(60.0, 160.0);
                        // The color right under the hand that holds the
                        // sliders; its popover opens beside the rail.
                        let response = self.color_puck(ui, side);
                        // `--capture-color-picker` in Float shows this popover.
                        self.open_capture_popup_id(
                            ui.ctx(),
                            response.id.with("color popover"),
                            crate::capture::Popup::Color,
                        );
                        self.color_popover(
                            &response,
                            if self.interface.rails_right {
                                egui::RectAlign::LEFT_START
                            } else {
                                egui::RectAlign::RIGHT_START
                            },
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new("SIZE").small().weak());
                        ui.add(
                            egui::Slider::new(&mut self.brush.size, 1.0..=300.0)
                                .vertical()
                                .logarithmic(true)
                                .show_value(false),
                        )
                        .on_hover_text(format!("{:.0} px · [ and ] change size", self.brush.size));
                        ui.label(RichText::new(format!("{:.0}", self.brush.size)).strong());
                        ui.add_space(4.0);
                        let mut percent = (self.brush.opacity * 100.0).round();
                        if ui
                            .add(
                                egui::Slider::new(&mut percent, 0.0..=100.0)
                                    .vertical()
                                    .show_value(false),
                            )
                            .on_hover_text(format!("Opacity {percent:.0}%"))
                            .changed()
                        {
                            self.brush.opacity = percent / 100.0;
                        }
                        ui.label(RichText::new(format!("{percent:.0}%")).strong());
                        ui.label(RichText::new("OPACITY").small().weak());
                        ui.add_space(4.0);
                        self.undo_redo_buttons(ui, side * 0.9);
                    });
                },
            );
        }
        // The context strip: the current tool's options.
        Self::island(
            ctx,
            "context",
            egui::pos2(area.center().x, area.bottom() - margin),
            Align2::CENTER_BOTTOM,
            calm,
            |ui| {
                ui.set_max_width((area.width() - 80.0).max(300.0));
                ui.horizontal(|ui| self.options_bar(ui));
            },
        );
        // The status line, bottom left, only while there is news.
        if !self.status.is_empty() {
            egui::Area::new(egui::Id::new("float status"))
                .fixed_pos(area.left_bottom() + vec2(margin, -margin))
                .pivot(Align2::LEFT_BOTTOM)
                .interactable(false)
                .show(ctx, |ui| {
                    ui.set_max_width((area.width() * 0.22).clamp(160.0, 320.0));
                    egui::Frame::new()
                        .fill(ui.visuals().window_fill.gamma_multiply(0.85))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&self.status).small()).truncate(),
                            );
                        });
                });
        }
    }

    // --------------------------------------------------------- Atelier --

    fn atelier(&mut self, ctx: &egui::Context) {
        let active = Active::get(ctx);
        egui::TopBottomPanel::top("menu")
            .frame(egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(12, 4)))
            .show(ctx, |ui| {
                // One menu bar row holds everything: a menu bar placed beside
                // other widgets takes the rest of the row for itself.
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.label(
                        RichText::new("dudel")
                            .size(21.0)
                            .strong()
                            .color(active.accent),
                    );
                    self.menus(ui);
                    ui.add_space(8.0);
                    let mut mode = self.interface.mode;
                    let options: Vec<(Mode, &str)> =
                        Mode::ALL.iter().map(|m| (*m, m.name())).collect();
                    if widgets::segmented(ui, &mut mode, &options) {
                        self.choose_mode(mode);
                    }
                    ui.add_space(8.0);
                    self.undo_redo_buttons(ui, 28.0);
                    let export = egui::Button::new(
                        RichText::new("Export").strong().color(active.accent_text),
                    )
                    .fill(active.accent);
                    if ui
                        .add(export)
                        .on_hover_text(self.command_hint(Action::ExportPng(false), "Export image"))
                        .clicked()
                    {
                        self.execute_command(Action::ExportPng(false));
                    }
                    ui.add_space(8.0);
                    self.window_title_ui(ui);
                });
            });
        egui::TopBottomPanel::top("atelier options")
            .frame(egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(10, 3)))
            .show(ctx, |ui| self.options_bar(ui));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        self.timeline_panel(ctx, self.interface.mode == Mode::Animate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_stays_above_islands_and_is_gone_once_closed() {
        let mut app = Dudel::default();
        app.interface.layout = Layout::Float;
        let ctx = egui::Context::default();
        let window = egui::LayerId::new(egui::Order::Middle, egui::Id::new("a window"));
        let frame = |open: bool, press: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                if open {
                    egui::Window::new("a window").show(ctx, |ui| ui.label("x"));
                }
                for id in ISLANDS {
                    Dudel::island(ctx, id, Pos2::ZERO, Align2::LEFT_TOP, false, |ui| {
                        ui.label("island");
                    });
                }
                if press {
                    ctx.move_to_top(egui::LayerId::new(
                        egui::Order::Middle,
                        egui::Id::new(("float island", ISLANDS[0])),
                    ));
                }
                app.windows_above_islands(ctx);
            });
            (
                ctx.memory(|m| m.layer_ids().filter(|l| l.order == window.order).last()),
                ctx.memory(|m| m.areas().is_visible(&window)),
            )
        };
        for _ in 0..3 {
            frame(true, false);
        }
        assert_eq!(frame(true, false), (Some(window), true));
        frame(true, true);
        frame(true, false);
        assert_eq!(frame(true, false).0, Some(window));
        // Closing it while an island rises leaves nothing behind.
        frame(false, true);
        for _ in 0..4 {
            frame(false, false);
        }
        assert!(!frame(false, false).1);
    }
    use crate::ui::style::Interface;

    /// A rail button for `item` at a known place, run for one frame with
    /// `events`; reports whether its variants are open.
    fn rail_frame(
        app: &mut Dudel,
        ctx: &egui::Context,
        item: Item,
        time: f64,
        events: Vec<egui::Event>,
    ) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::Area::new(egui::Id::new("rail test"))
                .fixed_pos(Pos2::ZERO)
                .show(ctx, |ui| app.rail_button(ui, item, 40.0));
        });
        egui::Popup::is_any_open(ctx)
    }

    #[test]
    fn rail_variants_open_with_a_pen_tap_again_hold_or_side_button() {
        let at = egui::pos2(20.0, 20.0);
        let button = |button, pressed| egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        use egui::PointerButton::{Primary, Secondary};
        let item = Item::Tool(Tool::Fill);

        // A tap on a tool not chosen yet chooses it and opens nothing.
        let mut app = Dudel::default();
        let ctx = egui::Context::default();
        // A new area measures itself on its first frame before it takes input.
        rail_frame(&mut app, &ctx, item, 0.0, vec![]);
        rail_frame(
            &mut app,
            &ctx,
            item,
            0.05,
            vec![egui::Event::PointerMoved(at)],
        );
        rail_frame(&mut app, &ctx, item, 0.1, vec![button(Primary, true)]);
        let open = rail_frame(&mut app, &ctx, item, 0.2, vec![button(Primary, false)]);
        assert!(app.tool == Tool::Fill);
        assert!(!open);
        // A second tap on the chosen tool opens its options, and they stay.
        rail_frame(&mut app, &ctx, item, 0.5, vec![button(Primary, true)]);
        rail_frame(&mut app, &ctx, item, 0.6, vec![button(Primary, false)]);
        assert!(rail_frame(&mut app, &ctx, item, 0.7, vec![]));

        // Press and hold opens them, and lifting the pen keeps them open.
        let mut app = Dudel::default();
        let ctx = egui::Context::default();
        // A new area measures itself on its first frame before it takes input.
        rail_frame(&mut app, &ctx, item, 0.0, vec![]);
        rail_frame(
            &mut app,
            &ctx,
            item,
            0.05,
            vec![egui::Event::PointerMoved(at)],
        );
        rail_frame(&mut app, &ctx, item, 0.1, vec![button(Primary, true)]);
        assert!(!rail_frame(&mut app, &ctx, item, 0.3, vec![]));
        assert!(rail_frame(&mut app, &ctx, item, 0.1 + HOLD + 0.05, vec![]));
        rail_frame(&mut app, &ctx, item, 0.7, vec![button(Primary, false)]);
        assert!(rail_frame(&mut app, &ctx, item, 0.8, vec![]));

        // The side button opens them as it is pressed, and the tip touching
        // down while it is held does not close them.
        let mut app = Dudel::default();
        let ctx = egui::Context::default();
        // A new area measures itself on its first frame before it takes input.
        rail_frame(&mut app, &ctx, item, 0.0, vec![]);
        rail_frame(
            &mut app,
            &ctx,
            item,
            0.05,
            vec![egui::Event::PointerMoved(at)],
        );
        assert!(rail_frame(
            &mut app,
            &ctx,
            item,
            0.1,
            vec![button(Secondary, true)]
        ));
        rail_frame(&mut app, &ctx, item, 0.2, vec![button(Primary, true)]);
        rail_frame(&mut app, &ctx, item, 0.3, vec![button(Primary, false)]);
        rail_frame(&mut app, &ctx, item, 0.4, vec![button(Secondary, false)]);
        assert!(rail_frame(&mut app, &ctx, item, 0.5, vec![]));

        // A click elsewhere closes them.
        let away = egui::pos2(600.0, 500.0);
        let click_away = |pressed| egui::Event::PointerButton {
            pos: away,
            button: Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        rail_frame(
            &mut app,
            &ctx,
            item,
            0.6,
            vec![egui::Event::PointerMoved(away)],
        );
        rail_frame(&mut app, &ctx, item, 0.7, vec![click_away(true)]);
        rail_frame(&mut app, &ctx, item, 0.8, vec![click_away(false)]);
        assert!(!rail_frame(&mut app, &ctx, item, 0.9, vec![]));
    }

    /// Run a few frames of the whole workspace in `layout` at `size`.
    fn frames(app: &mut Dudel, size: Vec2, count: usize) -> Vec<egui::FullOutput> {
        let ctx = egui::Context::default();
        let mut out = Vec::new();
        for _ in 0..count {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            };
            out.push(ctx.run(input, |ctx| {
                crate::interface::apply(ctx, &app.interface, &app.theme);
                app.workspace(ctx);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        if app.docked() {
                            app.dock_ui(ctx, ui, &[]);
                        } else {
                            app.canvas_area = ui.max_rect();
                        }
                    });
                app.float_overlays(ctx);
            }));
        }
        out
    }

    #[test]
    fn every_layout_shows_its_panels_and_the_canvas_keeps_room() {
        for layout in Layout::ALL {
            for size in [vec2(1600.0, 1000.0), vec2(1100.0, 760.0)] {
                let mut app = Dudel {
                    interface: Interface::preset(layout),
                    ..Default::default()
                };
                frames(&mut app, size, 3);
                assert!(
                    app.canvas_area.width() >= 360.0 && app.canvas_area.height() >= 300.0,
                    "{layout:?} at {size:?} leaves {:?}",
                    app.canvas_area
                );
            }
        }
    }

    #[test]
    fn the_tool_button_opens_tool_settings_in_every_styled_layout() {
        for layout in [Layout::Slate, Layout::Float, Layout::Atelier] {
            for mode in Mode::ALL {
                let mut app = Dudel {
                    interface: Interface {
                        mode,
                        ..Interface::preset(layout)
                    },
                    ..Default::default()
                };
                if app.styled_tool_settings_open() {
                    app.toggle_styled_tool_settings();
                }
                assert!(!app.styled_tool_settings_open(), "{layout:?} {mode:?}");
                app.toggle_styled_tool_settings();
                assert!(app.styled_tool_settings_open(), "{layout:?} {mode:?}");
            }
        }
    }

    #[test]
    fn float_palettes_open_over_the_canvas_and_close_again() {
        let mut app = Dudel {
            interface: Interface::preset(Layout::Float),
            ..Default::default()
        };
        frames(&mut app, vec2(1400.0, 900.0), 2);
        let whole = app.canvas_area;
        app.toggle_palette(Palette::Layers);
        frames(&mut app, vec2(1400.0, 900.0), 2);
        assert!(app.palette_visible(Palette::Layers));
        // Floating, so the canvas keeps its room.
        assert_eq!(app.canvas_area, whole);
        app.toggle_palette(Palette::Layers);
        frames(&mut app, vec2(1400.0, 900.0), 1);
        assert!(!app.palette_present(Palette::Layers));
    }

    #[test]
    fn floating_palettes_open_side_by_side_below_the_islands() {
        let mut app = Dudel {
            interface: Interface::preset(Layout::Float),
            ..Default::default()
        };
        app.show_palette(Palette::Layers);
        app.show_palette(Palette::Color);
        frames(&mut app, vec2(1400.0, 900.0), 3);
        let rects = app.ui_layout.docks.floating_rects(Layout::Float);
        assert_eq!(rects.len(), 2, "{rects:?}");
        assert!(!rects[0].intersects(rects[1]), "{rects:?}");
        assert!(rects.iter().all(|r| r.top() >= 130.0), "{rects:?}");
    }

    #[test]
    fn atelier_workspaces_bring_their_palettes_forward() {
        let mut app = Dudel {
            interface: Interface::preset(Layout::Atelier),
            ..Default::default()
        };
        frames(&mut app, vec2(1400.0, 900.0), 1);
        for mode in Mode::ALL {
            app.choose_mode(mode);
            for palette in mode_palettes(mode) {
                assert!(app.palette_visible(*palette), "{mode:?} {palette:?}");
            }
        }
    }

    #[test]
    fn the_rail_holds_every_tool_once() {
        let items: Vec<Item> = rail_sections().into_iter().flatten().collect();
        for tool in Tool::ALL {
            if tool == Tool::Brush {
                for group in BrushGroup::ALL {
                    assert_eq!(
                        items.iter().filter(|i| **i == Item::Group(group)).count(),
                        1
                    );
                }
            } else {
                assert_eq!(
                    items.iter().filter(|i| **i == Item::Tool(tool)).count(),
                    1,
                    "{}",
                    tool.name()
                );
            }
        }
    }
}
