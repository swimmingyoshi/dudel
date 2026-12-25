//! Shared command identities, labels, defaults, availability and execution.
use crate::{Dudel, egui, tools::Tool, vector_pick::LineDrag};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Search,
    Merge,
    MergeUp,
    MergeSelected,
    MergeVisible,
    MergeVisibleToNew,
    Flatten,
    Ungroup,
    CloseTab,
    ZoomIn,
    ZoomOut,
    SwapColors,
    SmallerBrush,
    LargerBrush,
    RotateLeft,
    RotateRight,
    ResetRotation,
    New,
    WetSheet,
    Open,
    ImportModel,
    Save,
    SaveAs,
    ExportPng(bool),
    ExportAgain,
    ExportPsd,
    ExportLive2d,
    ExportAseprite,
    ExportSvg,
    Undo,
    Redo,
    NewLayer,
    NewVector,
    NewText,
    NewFolder,
    Duplicate,
    Group,
    Effects,
    Material,
    Paper,
    DryNow,
    SelectAll,
    Deselect,
    InvertSelection,
    QuickMask,
    MakeFlats,
    MakeFlatsVisible,
    ComicPanels,
    CutPanel,
    MergePanels,
    MovePanels,
    Transform,
    FlipView,
    FlipArtwork,
    Fit,
    ActualSize,
    Transparency,
    Panels,
    ValueCheck,
    CompositionGuide,
    Squint,
    FocusMode,
    HistoryScrubber,
    MixingPalette,
    QuickMenu,
    RevealLayer,
    Settings,
    Shortcuts,
    BrushEditor,
    SmoothLines,
    RecolorLines,
    DeleteLines,
    DeselectLines,
    LineDrag(LineDrag),
    Tool(Tool),
    AnimationTimeline,
    /// The 3D model: look at it, or paint it.
    ModelMode,
    PlayAnimation,
    PreviousFrame,
    NextFrame,
    NewFrame,
}

pub(crate) struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub defaults: &'static str,
    pub aliases: &'static str,
    pub action: Action,
}

macro_rules! command {
    ($id:literal, $label:literal, $shortcut:literal, $aliases:literal, $action:expr) => {
        Command {
            id: $id,
            label: $label,
            defaults: $shortcut,
            aliases: $aliases,
            action: $action,
        }
    };
}

pub(crate) const COMMANDS: &[Command] = &[
    command!(
        "view.model_mode",
        "3D model: Look / Paint",
        "P",
        "3d model texture paint on model turn orbit look switch",
        Action::ModelMode
    ),
    command!(
        "animation.timeline",
        "Animation timeline",
        "",
        "animate frames frame by frame onion skin turn on off",
        Action::AnimationTimeline
    ),
    command!(
        "animation.play",
        "Play / pause animation",
        "",
        "animate start stop playback preview space",
        Action::PlayAnimation
    ),
    command!(
        "animation.previous_frame",
        "Previous frame",
        "Comma",
        "animate back step",
        Action::PreviousFrame
    ),
    command!(
        "animation.next_frame",
        "Next frame",
        "Period",
        "animate forward step",
        Action::NextFrame
    ),
    command!(
        "animation.new_frame",
        "New frame",
        "",
        "animate add frame layer",
        Action::NewFrame
    ),
    command!(
        "file.new",
        "New canvas…",
        "Ctrl+N",
        "file document create",
        Action::New
    ),
    command!(
        "file.wet_sheet",
        "Try wet paint",
        "",
        "watercolor wash wet demo play sample sheet practice learn mix colors new canvas",
        Action::WetSheet
    ),
    command!(
        "file.open",
        "Open…",
        "Ctrl+O",
        "file document project",
        Action::Open
    ),
    command!(
        "file.import_model",
        "Import 3D model…",
        "",
        "file open glb gltf obj fbx stl ply mesh reference texture",
        Action::ImportModel
    ),
    command!(
        "file.save",
        "Save",
        "Ctrl+S",
        "file document project",
        Action::Save
    ),
    command!(
        "file.save_as",
        "Save as…",
        "Ctrl+Shift+S",
        "file document project copy",
        Action::SaveAs
    ),
    command!(
        "export.png",
        "Export image…",
        "Ctrl+Shift+E",
        "file image png jpeg jpg webp bmp gif opaque background quality",
        Action::ExportPng(false)
    ),
    command!(
        "export.transparent_png",
        "Export image with transparency…",
        "",
        "file image alpha no background",
        Action::ExportPng(true)
    ),
    command!(
        "export.again",
        "Export again",
        "Ctrl+Shift+R",
        "file image repeat same last overwrite",
        Action::ExportAgain
    ),
    command!(
        "export.psd",
        "Export Photoshop document…",
        "",
        "file psd psb editable layers",
        Action::ExportPsd
    ),
    command!(
        "export.live2d",
        "Export PSD for Live2D…",
        "",
        "file photoshop effects as layers",
        Action::ExportLive2d
    ),
    command!(
        "export.aseprite",
        "Export Aseprite sprite…",
        "",
        "file ase pixel art animation frames layers",
        Action::ExportAseprite
    ),
    command!(
        "export.svg",
        "Export vector lines as SVG…",
        "",
        "file vector paths illustrator inkscape",
        Action::ExportSvg
    ),
    command!("edit.undo", "Undo", "Ctrl+Z", "edit revert", Action::Undo),
    command!(
        "edit.redo",
        "Redo",
        "Ctrl+Shift+Z;Ctrl+Y",
        "edit repeat",
        Action::Redo
    ),
    command!(
        "layer.new",
        "New raster layer",
        "Ctrl+Shift+N",
        "add paint pixels",
        Action::NewLayer
    ),
    command!(
        "layer.new_vector",
        "New vector layer",
        "",
        "add editable lines strokes",
        Action::NewVector
    ),
    command!(
        "layer.new_text",
        "New text layer",
        "",
        "add type words lettering font",
        Action::NewText
    ),
    command!(
        "layer.new_folder",
        "New folder",
        "",
        "layer organize",
        Action::NewFolder
    ),
    command!(
        "layer.duplicate",
        "Duplicate layer",
        "Ctrl+J",
        "copy",
        Action::Duplicate
    ),
    command!(
        "layer.group",
        "Put layer in new folder",
        "Ctrl+G",
        "group organize",
        Action::Group
    ),
    command!(
        "layer.effects",
        "Layer effects…",
        "",
        "style shadow glow outline satin",
        Action::Effects
    ),
    command!(
        "layer.material",
        "Layer material…",
        "",
        "watercolor dry media pastel charcoal thick paint impasto oil relief light",
        Action::Material
    ),
    command!(
        "canvas.paper",
        "Paper…",
        "",
        "canvas texture grain surface absorbency watercolor drying",
        Action::Paper
    ),
    command!(
        "canvas.dry_now",
        "Dry now",
        "",
        "wet paint watercolor drying dry",
        Action::DryNow
    ),
    command!(
        "selection.all",
        "Select all",
        "Ctrl+A",
        "selection",
        Action::SelectAll
    ),
    command!(
        "selection.none",
        "Deselect",
        "Ctrl+D",
        "selection clear remove cancel",
        Action::Deselect
    ),
    command!(
        "selection.invert",
        "Invert selection",
        "Ctrl+Shift+I",
        "selection reverse",
        Action::InvertSelection
    ),
    command!(
        "selection.quick_mask",
        "Quick mask",
        "Q",
        "selection paint brush red tint color overlay mask edit",
        Action::QuickMask
    ),
    command!(
        "edit.transform",
        "Free transform / apply transform",
        "Ctrl+T",
        "edit scale rotate resize",
        Action::Transform
    ),
    command!(
        "view.flip",
        "Flip view horizontally",
        "H",
        "mirror canvas display",
        Action::FlipView
    ),
    command!(
        "layer.flip",
        "Flip artwork horizontally",
        "",
        "mirror layer selection pixels",
        Action::FlipArtwork
    ),
    command!(
        "view.fit",
        "Fit canvas in view",
        "Ctrl+0",
        "zoom reset",
        Action::Fit
    ),
    command!(
        "view.actual_size",
        "Actual size",
        "Ctrl+1",
        "zoom 100 percent",
        Action::ActualSize
    ),
    command!(
        "view.transparency",
        "Toggle transparency checkerboard",
        "Ctrl+Shift+T",
        "view alpha background",
        Action::Transparency
    ),
    command!(
        "view.value_check",
        "Value check (grays)",
        "Y",
        "grayscale greyscale values light dark tone luminance monochrome",
        Action::ValueCheck
    ),
    command!(
        "view.composition",
        "Show composition guide",
        "",
        "rule of thirds golden ratio spiral diagonals center custom grid overlay",
        Action::CompositionGuide
    ),
    command!(
        "view.squint",
        "Squint (blur)",
        "Shift+Y",
        "blur big shapes masses composition values",
        Action::Squint
    ),
    command!(
        "edit.history",
        "History scrubber…",
        "Ctrl+Shift+H",
        "undo redo steps timeline rewind go back slider",
        Action::HistoryScrubber
    ),
    command!(
        "view.mixing_palette",
        "Mixing palette…",
        "",
        "mix paint pigment colors blend swatch pad smudge",
        Action::MixingPalette
    ),
    command!(
        "view.quick_menu",
        "Quick menu at the pen",
        "",
        "ring radial wheel pie brushes colors commands side button",
        Action::QuickMenu
    ),
    command!(
        "view.focus",
        "Focus mode",
        "Ctrl+Shift+F",
        "distraction free full screen hide interface zen canvas only",
        Action::FocusMode
    ),
    command!(
        "view.panels",
        "Show / hide panels",
        "Tab",
        "workspace distraction free",
        Action::Panels
    ),
    command!(
        "layer.reveal",
        "Reveal active layer",
        "",
        "find selected layer search filters folders",
        Action::RevealLayer
    ),
    command!(
        "app.settings",
        "Settings…",
        "",
        "preferences options",
        Action::Settings
    ),
    command!(
        "app.shortcuts",
        "Keyboard shortcuts",
        "",
        "help keys bindings",
        Action::Shortcuts
    ),
    command!(
        "brush.editor",
        "Brush Editor…",
        "",
        "brush settings preset pressure",
        Action::BrushEditor
    ),
    command!(
        "lines.move",
        "Drag vector lines to move them",
        "",
        "pointer pick line mode",
        Action::LineDrag(LineDrag::Move)
    ),
    command!(
        "lines.reshape",
        "Drag vector lines to reshape them",
        "",
        "pointer pick line bend mode",
        Action::LineDrag(LineDrag::Reshape)
    ),
    command!(
        "lines.smooth",
        "Smooth picked lines",
        "",
        "vector pointer wobble simplify",
        Action::SmoothLines
    ),
    command!(
        "lines.recolor",
        "Recolor picked lines",
        "",
        "vector pointer paint color",
        Action::RecolorLines
    ),
    command!(
        "lines.delete",
        "Delete picked lines",
        "",
        "vector pointer remove erase",
        Action::DeleteLines
    ),
    command!(
        "lines.deselect",
        "Deselect lines",
        "",
        "vector pointer pick clear",
        Action::DeselectLines
    ),
    command!(
        "tool.brush",
        "Brush tool",
        "B",
        "draw paint pen pencil",
        Action::Tool(Tool::Brush)
    ),
    command!(
        "tool.eraser",
        "Eraser tool",
        "E",
        "erase remove",
        Action::Tool(Tool::Eraser)
    ),
    command!(
        "tool.fill",
        "Fill tool",
        "G",
        "bucket flood",
        Action::Tool(Tool::Fill)
    ),
    command!(
        "tool.picker",
        "Color picker tool",
        "I",
        "eyedropper sample",
        Action::Tool(Tool::Picker)
    ),
    command!(
        "tool.select",
        "Selection tool",
        "M",
        "select rectangle wand",
        Action::Tool(Tool::Select)
    ),
    command!(
        "tool.lasso",
        "Lasso tool",
        "L",
        "shape fill erase",
        Action::Tool(Tool::Lasso)
    ),
    command!(
        "tool.move",
        "Move tool",
        "V",
        "position layer selection",
        Action::Tool(Tool::Move)
    ),
    command!(
        "tool.text",
        "Text tool",
        "T",
        "type words lettering font",
        Action::Tool(Tool::Text)
    ),
    command!(
        "tool.pointer",
        "Pointer tool",
        "O",
        "vector line pick edit guide",
        Action::Tool(Tool::Pointer)
    ),
    command!(
        "app.search",
        "Find a command…",
        "Ctrl+K;Ctrl+Shift+P",
        "commands palette",
        Action::Search
    ),
    command!(
        "layer.merge",
        "Merge down / merge folder",
        "Ctrl+E",
        "flatten combine",
        Action::Merge
    ),
    command!(
        "layer.merge_up",
        "Merge up",
        "",
        "combine into layer above",
        Action::MergeUp
    ),
    command!(
        "layer.merge_selected",
        "Merge selected layers",
        "",
        "combine multiple several flatten",
        Action::MergeSelected
    ),
    command!(
        "layer.merge_visible",
        "Merge visible layers",
        "",
        "combine shown flatten",
        Action::MergeVisible
    ),
    command!(
        "layer.merge_visible_to_new",
        "Merge visible to new layer",
        "",
        "stamp copy merged sample all layers combine",
        Action::MergeVisibleToNew
    ),
    command!(
        "layer.flats",
        "Make flats from line art",
        "",
        "flat colors colours fill areas regions comic coloring base colors",
        Action::MakeFlats
    ),
    command!(
        "layer.flats_visible",
        "Make flats from visible layers",
        "",
        "flat colors colours fill areas regions comic coloring panels all layers merged",
        Action::MakeFlatsVisible
    ),
    command!(
        "layer.panels",
        "New comic panels…",
        "",
        "comic manga page panels frames borders gutters layout storyboard",
        Action::ComicPanels
    ),
    command!(
        "layer.panel_cut",
        "Cut a comic panel",
        "",
        "split divide slice comic manga page panels frames borders",
        Action::CutPanel
    ),
    command!(
        "layer.panels_merge",
        "Merge comic panels",
        "",
        "join combine comic manga page panels frames borders",
        Action::MergePanels
    ),
    command!(
        "layer.panel_move",
        "Move a comic panel border",
        "",
        "resize drag gutter gap comic manga page panels frames borders",
        Action::MovePanels
    ),
    command!(
        "layer.flatten",
        "Flatten image",
        "",
        "merge all one layer combine",
        Action::Flatten
    ),
    command!(
        "layer.ungroup",
        "Ungroup folder",
        "Ctrl+Shift+G",
        "organize",
        Action::Ungroup
    ),
    command!(
        "file.close_tab",
        "Close project tab",
        "Ctrl+W",
        "document",
        Action::CloseTab
    ),
    command!(
        "view.zoom_in",
        "Zoom in",
        "Ctrl+Equals;Ctrl+Plus;Ctrl+Shift+Plus",
        "magnify",
        Action::ZoomIn
    ),
    command!(
        "view.zoom_out",
        "Zoom out",
        "Ctrl+Minus",
        "reduce",
        Action::ZoomOut
    ),
    command!(
        "paint.swap_colors",
        "Swap paint colors",
        "X",
        "foreground background mask",
        Action::SwapColors
    ),
    command!(
        "brush.smaller",
        "Decrease brush size",
        "OpenBracket",
        "eraser",
        Action::SmallerBrush
    ),
    command!(
        "brush.larger",
        "Increase brush size",
        "CloseBracket",
        "eraser",
        Action::LargerBrush
    ),
    command!(
        "view.rotate_left",
        "Rotate view left 15°",
        "4",
        "canvas",
        Action::RotateLeft
    ),
    command!(
        "view.rotate_right",
        "Rotate view right 15°",
        "6",
        "canvas",
        Action::RotateRight
    ),
    command!(
        "view.reset_rotation",
        "Reset rotation",
        "5",
        "canvas",
        Action::ResetRotation
    ),
];

impl Dudel {
    pub(crate) fn command_hint(&self, action: Action, description: &str) -> String {
        let binding = self.shortcuts.label(action);
        if binding.is_empty() {
            description.into()
        } else {
            format!("{description} · {binding}")
        }
    }
    pub(crate) fn command_menu_item(&mut self, ui: &mut egui::Ui, action: Action) {
        let command = get(action);
        let reason = self.command_disabled(action);
        let response = ui.add_enabled(
            reason.is_none(),
            egui::Button::new(command.label)
                .shortcut_text(self.shortcuts.label(action))
                .selected(match action {
                    Action::Panels => self.show_panels,
                    Action::Transparency => self.show_transparency,
                    Action::ValueCheck => self.value_view.gray,
                    Action::CompositionGuide => self.composition.shown,
                    Action::Squint => self.value_view.squint,
                    Action::FocusMode => self.focus,
                    Action::FlipView => self.mirror,
                    Action::QuickMask => self.quick_mask_on(),
                    _ => false,
                }),
        );
        if response.clicked() {
            ui.close();
            self.execute_command(action);
        }
        if let Some(reason) = reason {
            response.on_disabled_hover_text(reason);
        }
    }
    pub(crate) fn command_disabled(&self, action: Action) -> Option<&'static str> {
        match action {
            Action::ValueCheck | Action::Squint if !self.extras.value_views => {
                Some("Turned off in Settings › Optional features")
            }
            Action::HistoryScrubber if !self.extras.history_scrubber => {
                Some("Turned off in Settings › Optional features")
            }
            Action::MixingPalette if !self.extras.mixing_palette => {
                Some("Turned off in Settings › Optional features")
            }
            Action::FocusMode if !self.extras.focus_mode => {
                Some("Turned off in Settings › Optional features")
            }
            // These would change an artwork layer the list shows unselected.
            Action::Merge
            | Action::MergeUp
            | Action::Duplicate
            | Action::Group
            | Action::Ungroup
            | Action::Effects
            | Action::Material
                if self.reference_layers.active.is_some() =>
            {
                Some("A reference is selected; select an artwork layer first")
            }
            Action::Merge
                if !self.input_is_folder()
                    && !self.multiple_layers()
                    && !self.render_queue.busy()
                    && self.input_layer().is_none_or(|i| {
                        i == 0
                            || self.doc.layers[i - 1].folder
                            || self.doc.layers[i - 1].depth != self.doc.layers[i].depth
                    }) =>
            {
                Some("No layer below to merge with")
            }
            Action::MergeUp
                if !self.render_queue.busy()
                    && self
                        .input_layer()
                        .is_none_or(|i| self.input_is_folder() || !self.doc.layer_above(i)) =>
            {
                Some("No layer above to merge with")
            }
            Action::MergeSelected if !self.multiple_layers() => {
                Some("Select two or more layers first (Ctrl-click or Shift-click)")
            }
            Action::MergeVisible | Action::MergeVisibleToNew | Action::Flatten
                if self.doc.animation.is_some() =>
            {
                Some("Turn off the animation timeline first: each top-level layer is a frame")
            }
            Action::MergeVisible if !self.doc.can_merge_visible() => {
                Some("Fewer than two layers are visible")
            }
            Action::MergeVisibleToNew if !self.doc.has_room(1, 1) => Some("Layer limit reached"),
            Action::Flatten if self.doc.layers.len() < 2 => Some("There is only one layer"),
            Action::Ungroup if !self.input_is_folder() => Some("Select a folder first"),
            Action::Undo if !self.can_undo() => Some("Nothing to undo"),
            Action::Redo if !self.history.can_redo() && !self.render_queue.busy() => {
                Some("Nothing to redo")
            }
            Action::NewLayer | Action::NewVector | Action::NewText if !self.doc.has_room(1, 1) => {
                Some("Layer limit reached")
            }
            Action::NewFolder | Action::Group if !self.doc.has_room(0, 1) => {
                Some("Layer limit reached")
            }
            Action::DryNow if self.doc.wet.is_empty() => Some("No paint is wet"),
            Action::MakeFlats => self.flats_blocker(dudel_core::flats::Lines::Layer),
            Action::MakeFlatsVisible => self.flats_blocker(dudel_core::flats::Lines::Visible),
            Action::ComicPanels => self.panels_blocker(),
            Action::CutPanel | Action::MergePanels | Action::MovePanels => {
                dudel_core::panel_page::blocker(&self.doc)
            }
            Action::QuickMask if self.doc.animation.is_some() && !self.quick_mask_on() => {
                Some(crate::quick_mask::ANIMATION_BLOCKER)
            }
            Action::Effects | Action::Material | Action::Duplicate | Action::Group
                if self.input_target().is_none() =>
            {
                Some("Select a layer first")
            }
            Action::Deselect | Action::InvertSelection
                if !self.render_queue.busy()
                    && self.doc.selection.is_none()
                    && self.doc.selection_mask.is_none() =>
            {
                Some("No selection")
            }
            Action::SmoothLines
            | Action::RecolorLines
            | Action::DeleteLines
            | Action::DeselectLines
                if self.picked_lines().is_empty() =>
            {
                Some("Pick vector lines with the Pointer first")
            }
            Action::ExportSvg if !self.doc.layers.iter().any(|l| l.vector.is_some()) => {
                Some("No vector layers to export")
            }
            Action::LineDrag(_) if self.vector_target().is_none() => {
                Some("Select a vector layer first")
            }
            Action::ModelMode if !self.model_shown() || !self.model_view.can_paint() => {
                Some("Open a 3D model with a texture layout first (View › 3D model)")
            }
            Action::PlayAnimation
            | Action::PreviousFrame
            | Action::NextFrame
            | Action::NewFrame
                if self.doc.animation.is_none() =>
            {
                Some("Turn on Canvas › Animation timeline first")
            }
            _ => None,
        }
    }

    pub(crate) fn execute_command(&mut self, action: Action) {
        if let Some(reason) = self.command_disabled(action) {
            self.status = reason.into();
            return;
        }
        match action {
            Action::Search => self.open_command_search(),
            Action::Merge => self.merge_down(),
            Action::MergeUp => self.combine_layers(crate::folders::Combine::Up),
            Action::MergeSelected => self.merge_selected_layers(),
            Action::MergeVisible => self.combine_layers(crate::folders::Combine::Visible),
            Action::MergeVisibleToNew => self.combine_layers(crate::folders::Combine::VisibleToNew),
            Action::Flatten => self.combine_layers(crate::folders::Combine::Flatten),
            Action::Ungroup => self.ungroup_folder(),
            Action::CloseTab => self.close_tab(self.tabs.active),
            Action::ZoomIn => self.step_zoom(1.25),
            Action::ZoomOut => self.step_zoom(0.8),
            Action::SwapColors => self.swap_paint_colors(),
            Action::SmallerBrush => self.resize_brush(0.85),
            Action::LargerBrush => self.resize_brush(1.0 / 0.85),
            Action::RotateLeft => self.rotate_view(-15f32.to_radians()),
            Action::RotateRight => self.rotate_view(15f32.to_radians()),
            Action::ResetRotation => self.reset_rotation(),
            Action::New => self.open_new_canvas(),
            Action::WetSheet => self.open_wet_sheet(),
            Action::Open => self.open(),
            Action::ImportModel => self.ask_for_model(),
            Action::Save => self.save(false),
            Action::SaveAs => self.save(true),
            Action::ExportPng(transparent) => self.open_export_window(transparent),
            Action::ExportAgain => self.export_again(),
            Action::ExportPsd => self.export_psd(crate::psd_export::Effects::Editable),
            Action::ExportLive2d => self.export_psd(crate::psd_export::Effects::AsLayers),
            Action::ExportAseprite => self.export_aseprite(),
            Action::ExportSvg => self.export_svg(),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::NewLayer => self.new_layer(),
            Action::NewVector => self.create_vector_layer(),
            Action::NewText => {
                self.select_tool(Tool::Text);
                self.status = "Click the canvas to type, or drag a box".into();
            }
            Action::NewFolder => self.new_folder(),
            Action::Duplicate => self.duplicate_layer(),
            Action::Group => self.group_into_folder(),
            Action::Effects => self.effects_window_open = true,
            Action::Material => self.open_material_dialog(),
            Action::Paper => self.open_paper_dialog(),
            Action::DryNow => self.dry_now(),
            Action::SelectAll => self.select_all(),
            Action::Deselect => self.set_selection(None),
            Action::InvertSelection => self.invert_selection(),
            Action::QuickMask => self.toggle_quick_mask(),
            Action::MakeFlats => self.make_flats(dudel_core::flats::Lines::Layer),
            Action::MakeFlatsVisible => self.make_flats(dudel_core::flats::Lines::Visible),
            Action::ComicPanels => self.open_panels_dialog(),
            Action::CutPanel => self.toggle_panel_mode(dudel_core::panel_page::Change::Cut),
            Action::MergePanels => self.toggle_panel_mode(dudel_core::panel_page::Change::Merge),
            Action::MovePanels => self.toggle_panel_mode(dudel_core::panel_page::Change::Move),
            Action::Transform => self.toggle_free_transform(),
            Action::FlipView => self.toggle_flip(),
            Action::FlipArtwork => {
                self.transform_active(crate::transform::Transform::FlipHorizontal)
            }
            Action::Fit => self.fit_view(),
            Action::ActualSize => self.actual_size(),
            Action::Transparency => self.set_show_transparency(!self.show_transparency),
            Action::Panels => self.show_panels = !self.show_panels,
            Action::ValueCheck => self.value_view.gray = !self.value_view.gray,
            Action::CompositionGuide => {
                self.composition.shown = !self.composition.shown;
                self.status = if self.composition.shown {
                    format!("{} guide shown", self.composition.name())
                } else {
                    "Composition guide hidden".into()
                };
            }
            Action::Squint => self.value_view.squint = !self.value_view.squint,
            Action::FocusMode => self.toggle_focus(),
            Action::HistoryScrubber => self.history_scrubber_open = true,
            Action::MixingPalette => self.mixing.open = true,
            Action::QuickMenu => self.toggle_quick_menu_here(),
            Action::RevealLayer => self.reveal_active_layer(),
            Action::Settings => self.settings_open = true,
            Action::Shortcuts => self.shortcuts_window = true,
            Action::BrushEditor => self.brush_studio = true,
            Action::SmoothLines => self.smooth_picked_lines(),
            Action::RecolorLines => self.recolor_picked_lines(),
            Action::DeleteLines => self.delete_picked_lines(),
            Action::DeselectLines => self.deselect_lines(),
            Action::LineDrag(drag) => {
                self.select_tool(Tool::Pointer);
                self.line_drag = drag;
            }
            Action::Tool(tool) => self.select_tool(tool),
            Action::AnimationTimeline => self.toggle_animation(),
            Action::ModelMode => self.toggle_model_mode(),
            Action::PlayAnimation => self.toggle_playback(),
            Action::PreviousFrame => self.step_frame(false),
            Action::NextFrame => self.step_frame(true),
            Action::NewFrame => self.new_frame(),
        }
    }
}

pub(crate) fn get(action: Action) -> &'static Command {
    COMMANDS
        .iter()
        .find(|c| c.action == action)
        .expect("registered command")
}
