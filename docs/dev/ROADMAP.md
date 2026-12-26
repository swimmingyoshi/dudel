# Roadmap

Updated 2026-12-25, after 0.8.5. This replaces the earlier plan
files; their history is kept in the project's archive.

## Direction

Dudel aims to be a dependable everyday drawing app for pen tablets: the tools
artists use constantly, a clear interface and artwork that is never lost. Breadth
of format support and features matters less than polish and reliability.

## Next: toward 0.9

A proposal (2026-12-25), to be reordered as testers report.

Needs a decision from the owner:

- [ ] Code signing, with signed update records, so new users don't meet a
      SmartScreen warning.
- [ ] A beta channel in Check for updates, and three to five testers on other
      tablets (open since 0.3), one of them with a touch screen.

Needs a before-and-after comparison, so strokes keep their look
([backlog](ENGINEERING_BACKLOG.md) §7 and §8):

- [x] Big wet brushes: a dab is worked out about 1.5 times as fast (1.3
      times on watercolor and thick paint), with the same pixels. Dab stamps
      would go further but change strokes slightly, so they wait until
      someone reports lag.
- [x] Faster drying: big washes are worked out 2.5 to 3.5 times as fast,
      with the same pixels, so tiles need not sleep (which would change the
      look).
- [x] Smaller display updates for pixel strokes: tried and not kept. Large
      pixel brushes already keep up, and the smaller updates made paper and
      watercolor canvases slower (backlog §8).

Ready to build:

- [x] Comic panels: move a border or gap on a finished page, and change the
      border's width and color.
- [x] A small prepared wet-paint sheet on the Welcome window.
- [x] A recorded speed baseline, so a slowdown shows in a diff
      (`scripts/speed_baseline.py`, see [testing](TESTING.md)).

Since 0.8.5, for the next release: 3D model import, Photoshop brush
dynamics, color lookup layers and PSB export, older gradients, Aseprite
tilemaps, slanted, foldered, cut and merged comic panels, joined balloons,
merging flats, and a grid guide. Each has its section below.

## 0.3: ready for outside testers

A polish release with no large new features.

- [x] Welcome window with new canvas, open, recent projects and basic keys.
- [x] Problem reports and a clear message when Dudel has to close.
- [x] Help menu links: quick start, report a problem, releases page.
- [x] Visible checkboxes and radio buttons; highlighted main dialog buttons.
- [x] More room for layers; no duplicate zoom and rotation controls.
- [x] Color and Navigator as tabs in the right panel.
- [x] Workspace reorganization: decided 2026-11-10 to keep today's panel
      arrangement; named workspaces save it (0.4). Docking stays a later idea.
- [x] Docs reorganized under `docs/`; process records archived.
- [ ] Find three to five testers on other tablets (Wacom, Huion, XP-Pen
      models besides the Artist 12) and act on their reports first.
- [x] Layers panel: rarely used toolbar actions in a menu; the mask row only
      for layers with a mask.
- [x] One dialog style: title, close button and button order everywhere.
- [x] Build and attach the Linux tarball for each release (cross-built since 0.3.0).

## 0.4: painting essentials

The everyday tools and filters artists expect from other painting apps, in
this order (agreed 2026-11-10), adjusted by tester feedback:

1. [x] **Gradient tool:** the Fill tool's Gradient mode (tap **G** again)
       paints linear, radial, angle, reflected or diamond gradients from the
       current colors or custom stops, reusing the layer-effects gradient
       model. Later: a library of named gradients.
2. [x] **Filters:** Gaussian blur, sharpen (unsharp mask) and add noise, each
       with a live preview (blur reuses the layer-effects blur).
   [x] Every adjustment-layer type (curves, posterize, threshold, color
       balance and the rest) also applied directly: **Filter > More
       adjustments**, with the Adjustment window's editors.
3. [x] **Blending brushes:** a brush Mode that smudges (drags color along the
       stroke) or blurs instead of painting, with built-in Smudge and Blur
       presets. Later: a color-mixing ("wet paint") mode that also lays down
       the current color.
4. [x] **Brush graph, milestones 1–4** (engine, editor, sharing single
       brushes as `.dudelbrush` files, per-dab color): see the
       [brush graph plan](BRUSH_GRAPH_PLAN.md). Brush Studio opens as its own
       tab with a test pad in view; Rotation and Scatter outputs, rhythm and
       noise nodes, templates, and milestone 5 (groups and the Formula node)
       followed, then Water, Pigment, Thickness, Paper texture and
       Granulation outputs (2026-11-13). Next: refine the editor from
       testers' use, then special canvases.
5. [x] Named workspace layouts: **View > Workspaces** saves which panels show,
       their sizes and the Color/Navigator tab, and switches between them.

## Canvas materials

The canvas as a surface that paint reacts to, in stages:

1. [x] **Paper surfaces:** a per-project paper (`src/paper.rs`) with a
       procedural height field (grain, weave, fibers, tooth), roughness, grain
       size, direction and absorbency. Dabs deliver less paint in valleys
       unless they press hard enough; no stored texture and no simulation.
2. [x] Pigment deposition: a brush's Granulation makes paint settle into the
       paper's valleys. Buildup by paint thickness waits for stage 4.
3. [x] Wetness (`src/wet.rs`): Wet brushes leave water in a sparse per-layer
       map. Live: a wet dab blends into still-wet paint under it. After the
       stroke: wet tiles exchange paint with wet neighbors (conserving it),
       water spreads and evaporates by the paper's absorbency, fibers carry
       paint along their direction; drying undoes with the stroke that left the
       paint wet and uses at most
       about a quarter of frame time. Rewetting dried paint is not done yet,
       and timelapse replays do not include drying (rewetting came in
       stage 5).
4. [x] Material-aware layers (`src/material.rs`): a layer's material is
       Watercolor (drying water carries pigment down its gradient between
       wet pixels, conserving it: rims darken and fresh water pushes paint
       into blooms), Dry media (the paper's tooth, deepened, applies to every
       brush; no water) or Thick paint (a one-byte relief channel saved in
       the project's `RELF` trailer, built by each dab with bristle streaks
       along the stroke heading, lowered by the eraser; a light layer
       clipped to the paint is drawn at composite time and redrawn only on
       relief tiles that changed). The relief follows moves, transforms
       and flips (of the whole layer or of a selection), canvas rotation
       and resizing. The paper shows on
       the canvas display (`src/paper_view.rs`).
5. [x] Advanced materials: pigment mixing (`src/pigment.rs`: colors as
       16-band reflectance spectra from seven overlapping primaries, mixed
       by Kubelka–Munk with luminance-weighted concentrations and a residual
       that keeps single colors exact; a per-thread table of recent mixes)
       for wet-on-wet, paint landing on wet paint, smudge and blur on
       watercolor and thick paint layers. Clear water: a Wet brush's
       Pigment setting; water re-wets dried paint and lifts a little.
       Palette knife: Smudge on thick paint carries the relief with the
       paint, Blur smooths it. Drying mixes too: paint running in from each
       wet neighbor mixes as pigment where its color differs.
6. [x] Drying and layering (2026-12-02): watercolor glazing (a pigmented
       wash over dried paint filters it, `pigment::glaze`, worked out per
       stroke from the paint as it was so overlaps do not compound); thick
       paint standing resists thinner paint mixing in; several layers wet at
       once (`wet::Field` per layer); drying modes per project (`Drying`:
       over time, after N strokes, keep wet) with Dry now; a Paper button
       beside Material and paper in New canvas with a stroke preview.

## 0.5: installing, updating and painting speed

- [x] Install on this PC and updates from inside Dudel (next section).
- [x] Wet, smudge, blur and thick paint dabs across processor cores; large
      wet brushes and the palette knife keep up with the pen on the owner's
      tablet. Measurements and what is left are in the
      [engineering backlog](ENGINEERING_BACKLOG.md).
- [x] Tips that turn with the stroke start turned; no display flicker
      around a large brush; a wet stroke and its drying undo together; pure
      black mixes as a pigment.
- [x] Brush graph outputs for the material settings.
- [x] Code structure and builds: the painting function and `main.rs` broken
      up, a `fast` build profile, shorter CI.
- [x] Update from one published release to the next: 0.5.0's update code
      against the published 0.6.0, on a portable copy in use (2026-11-23).
- [x] The same clicked through in the window on an installed copy: 0.6.0 to
      0.6.1 in Windows Sandbox (2026-11-23). The restart did not reopen Dudel;
      fixed after 0.6.1 and checked there the same way.

## 0.6: pixel art and animation

Agreed 2026-11-14, after sharing 0.5.0 with game-dev groups: both in one
release.

- [x] Pixel brushes (whole pixels, pixel-perfect one-pixel lines), the
      Pixel pencil preset and an eraser that follows them.
- [x] Pixel grid from 800% zoom; Pixel art canvas sizes that set up the
      grid, brush, exact-color fill and wand, and Pixel-quality transforms.
- [x] Wrap-around painting with dimmed copies for seamless tiles.
- [x] Export scaled by whole numbers; Filter > Limit to palette; Lospec
      `.hex` and GIMP `.gpl` palette import.
- [x] Frame-by-frame animation with frames as layers (decided 2026-11-14):
      timeline, holds, playback modes, background and foreground, onion
      skin, and GIF, PNG frames, sprite sheet and MP4 export. See the
      [animation plan](ANIMATION_PLAN.md) for what is left.
- [x] Timelapse of pixel art stays sharp: small recordings export and
      preview enlarged by whole numbers (2026-11-17, owner's report).
- [x] A lighter pen quick menu: thin bands around an open middle, whole
      slices as targets, hold-slide-release (2026-11-17, owner: "too
      intrusive").
- [x] Layer › Merge: merge up, merge selected (Ctrl+E with several
      selected), merge visible, merge visible to new layer and flatten
      (2026-11-17, owner asked after shading pixel art with the wet brush).
- [x] The owner's pen pass on pixel art and animation (2026-11-23).

## 0.6.1

- [x] MP4 export on Windows without FFmpeg (`src/video.rs`).
- [x] Development builds apart from the installed copy
      (`crates/dudel-core/src/identity.rs`); the commit in About.
- [x] A first save on the way out of a canvas keeps its timelapse with the
      project (owner's report).
- [x] A local release list for development builds, to click through an
      update before publishing one (`scripts/local_release.py`, 2026-11-24).

## 0.7: 3D references and texture preview

Agreed 2026-11-24, for illustrators and game artists alike. The items first
planned as 0.6.3 ship with it.

- [x] What's new after an update, covering every skipped version, and their
      notes in the Updates window (2026-11-24).
- [x] A model (GLB, OBJ; FBX later) in its own window: orbit, light,
      **Place as layer** (`src/model_view.rs`, 2026-11-24).
- [x] Perspective rulers set from the model's camera.
- [x] Live texture preview: the canvas is the model's texture and updates
      while painting, with a UV wireframe over the canvas.
- [x] First, a CPU renderer in `dudel-core` (`mesh_render.rs`). Measured on a
      100,000-triangle model with a 2048 px texture: 15 ms at 800 × 800, 30 ms
      with smooth edges; 980,000 triangles take 79 and 90 ms.
- [x] Dialogs that can be dragged out of the way (owner's report).
- [x] An application icon (below).
- [x] **Liquify** (owner, 2026-11-26): a brush mode that pushes, twirls,
      pinches and swells pixels (`blend_brush::warped`, 2026-11-27). Each
      dab warps what is there, read with a cubic; twirl and pinch act only
      while the pen moves.
- [x] Model parts paint from folders of their names; the 3D window puts the
      model beside its controls (2026-11-27).
- [x] Color sphere; Timelapse thumbnails; canvas notices float over the
      canvas (2026-11-27).
- [x] The owner's pen pass on 3D models (confirmed 2026-12-02).
- [x] A light design pass: welcome and first-time setup (2026-11-27); the
      rest of the windows below.

## After 0.7: design pass and optional features

Agreed 2026-11-28 (owner: "make them all optional features the user can
use"). Each is switched in **Settings > Optional features** (`src/extras.rs`)
and starts on, since each waits until used.

- [x] Welcome window: recent projects as cards with their preview, folder
      and age; a moved project can be removed. New canvas size chips with
      the canvas shape; Export, About and modal dialog titles made
      consistent.
- [x] The layer list scrolls while a dragged row is held at its edge
      (owner's report); a closed folder opens under a resting drag.
- [x] View > Value check (Y) and Squint (Shift+Y), display only
      (`src/value_view.rs`).
- [x] View > Focus mode (Ctrl+Shift+F) with a drawing island
      (`src/focus.rs`).
- [x] Projects resume at their view, tool and layer (`src/resume.rs`).
- [x] A pressure curve fitted to the artist's strokes, in Tablet input
      (`src/pressure_fit.rs`).
- [x] Edit > History scrubber (Ctrl+Shift+H) (`src/history_scrubber.rs`).
- [x] View > Mixing palette with pigment mixing (`src/mixing_palette.rs`).
- [x] 3D model > Place shading guide.
- [x] Installed copies updated from before 0.7 refresh their shortcut and
      Explorer icons (owner's report).
- [x] Save As branches the timelapse: the new project starts with the
      frames so far (hard links) and the original keeps its own (owner's
      report; it used to move to the new project).
- [x] Pen side button opens panel context menus however long it is held
      (owner's report); Settings > Pen & tablet: side button action, eraser
      end, and a quick menu with one to eight searchable commands, band
      sources and sizes.
- [x] New canvas in two columns, the preview beside the fields.
- [x] 3D model, References, Mixing palette and History as dockable palettes.
- [x] 3D: paint on the model itself (strokes through the texture point under
      the pen, breaking at seams) and place the UV layout on the canvas
      (move, scale from corners, turn, mirror; `src/model_paint.rs`).
- [x] The owner's pen pass on all of the above: 3D and animation
      confirmed 2026-12-02; nothing further planned to test.
- [x] 3D painting, phase 1 of `docs/dev/3D_WORKFLOW_PLAN.md` (2026-11-29):
      the brush tip on the model's surface and as a ghost on the canvas,
      the pen's full packets (pressure, tilt, timing, eraser end) followed
      over the surface, brush size kept on screen, Space or the right button
      turns the model while painting, a per-pixel hit buffer for the pen.
- [x] 3D painting, phase 2 (2026-11-29): Look / Paint (P) and Own / Canvas /
      Clay on the picture's bar, a first-open chooser, pucks to turn, move,
      zoom and light with a pen, four folding sections, parts with color
      chips, Side by side.
- [x] 3D painting, phase 3 (2026-11-29): a tip over a seam paints every
      side it covers, each side its own stroke; the model's texture is
      patched where the canvas changed instead of made again (100,000
      triangles, 2048 px canvas: about 20 ms per update with the model's
      redraw, against 92-108 ms made afresh), so no blurry stand-in while
      painting.
- [x] 3D painting, phase 4 (2026-12-02): Alt + click picks a color on the
      model, the Fill tool fills a texture island from the model, a marker
      on the model follows the pointer over the canvas, Texture > Bleed
      edges.

0.8: 3D layers (editable camera, saved in the project), plan in
[3D_LAYERS_PLAN.md](3D_LAYERS_PLAN.md). Built 2026-12-04: the layer type,
embedded models and project header v9, Pointer controls with a preview, the
3D window's model kept with the project, a ruler from a layer's view;
then tidier 3D settings, an adaptive drag preview and redraws off the frame.
Released as 0.8.0 with everything since 0.7.0 (2026-12-04). Posable figures
are not planned.

**Releases (owner, 2026-11-26):** as much as possible goes into one release;
finished work is pushed to master between releases instead of becoming a
release of its own. Patch releases only for lost work, crashes or broken
updates. 0.8 and 0.9 come before 1.0. The owner asked for 0.8.5
(2026-12-24): everything built since 0.8.0, listed in the dated sections
below, ahead of 0.9.

## Installing and updating

- [x] **Install on this PC** from the portable copy: per-user programs folder,
      Start menu and desktop shortcuts, `.dudel` file type, File Explorer
      previews, an entry under Windows Settings > Apps that removes it. No
      separate installer and no administrator rights; the ZIP stays portable.
- [x] **Help > Check for updates**: only when asked. Reads the public release
      list, downloads the Windows package, checks its checksum and replaces
      the running copy file by file, undoing everything if a file cannot be
      placed. Details in [DISTRIBUTION.md](../DISTRIBUTION.md#installing-and-updating).
- [x] `dudel.exe PROJECT...` opens projects, as File Explorer starts it.
- [x] An application icon, a placeholder the owner chose (2026-11-25):
      `src/app_icon`, with a bolder drawing for 32 px and smaller.
- [ ] Signed update records, so an update is trusted through the project's
      own key and not only through GitHub and its checksum.
- [ ] In-place updates on Linux (the check links to the download today).

## Interface styles and palettes

Merged into master on 2026-11-18: Slate, Float and Atelier styles beside
Classic, dockable palettes as in Clip Studio Paint, a Settings sidebar, and
the code split into three crates. What it holds and the questions still open
are in [UI_BRANCH.md](UI_BRANCH.md).

- [x] Ship it, keeping all four styles (owner, 2026-11-18); Classic stays
      the default.
- [x] Notices for the new packages, user docs, CI (2026-11-18).
- [x] First-time setup on new installs: Dudel folder, style and colors,
      control size, pen test, Install (2026-11-18).
- [ ] A design pass on windows and dialogs: setup, welcome, Settings and
      the like feel plain (owner, 2026-11-18: "good for now"). Headers,
      illustrations or previews, spacing and hierarchy, in every style.
- [ ] Refine Float and Atelier; review the themes in every style.
- [x] The owner's pen pass: "everything works fine on tablet"
      (2026-11-18). The `ui` branch was then deleted.

## Touch gestures (2026-12-18)

- [x] Fingers on the canvas (`src/touch.rs`): one finger pans; two pan,
      pinch-zoom and turn (after a 12° latch); two- and three-finger taps
      undo and redo. Settings > Pen & tablet > Touch on the canvas:
      Gestures (default), Paint with one finger, Nothing; Two fingers turn
      the canvas. Fingers are ignored while the pen is near, and are told
      from the pen only with native pen input.
- [ ] **Try on real touch hardware.** The owner's tablet is pen-only; the
      gestures are checked only with simulated touches (unit tests and a
      workflow test). Needs a tester with a touch screen or a pen display
      with touch, on Windows and on Linux Wayland. Unknowns: whether Windows
      delivers finger touches while Windows Ink handles the pen as assumed,
      how a resting palm behaves between pen strokes, and whether 300 ms
      and 10 pt suit taps on real screens.

## Shape strokes and hold to snap (2026-12-18)

- [x] Brush and Eraser **Shape**: Freehand, Line, Rectangle, Ellipse
      (Shape button in the top bar, or inside Stroke options). The outline
      shows while dragging and is painted with the brush on lift, at the
      drag's mean pressure, without the stabilizer. Shift: squares,
      circles, 15° lines; From the center.
- [x] **Hold to snap**, on by default, 0.6 s (Settings > Drawing): a
      freehand stroke the pen holds still becomes a line, circle,
      ellipse, rectangle (lined up with the canvas within 5°), triangle
      or open polyline; curves and scribbles stay freehand. Still
      holding, the pen turns and sizes the shape. Fitting is in
      `crates/dudel-core/src/shapes.rs`, the stroke side in
      `src/shape_stroke.rs`; both paint through the ordinary stroke, so
      a shape is one undo step and works on vector layers.
- [ ] The owner's pen pass: does 0.6 s and the 6 px stillness suit the
      hand; are any everyday strokes snapping by surprise.
- [x] **Polyline** (2026-12-20): points tapped one by one (a first tap
      dragged out is the first line); tap the last point again or Enter to
      finish, tap the first point to close, Backspace takes a point back,
      Esc cancels, Shift keeps lines to 15° steps. The points live per
      project (`project_session`); the taps paint nothing, and the finish
      paints the whole polyline as one stroke at the taps' mean pressure.
      Changing tool, shape or layer drops an unfinished one.
- [ ] Not yet: editing a shape's corners after it is drawn, snapping
      arcs, curved polylines, and a shape preview with the real brush
      instead of an outline.

## Quick mask (2026-12-18)

- [x] **Quick mask** (Q, Select menu, Selection panel): the selection
      becomes a translucent red layer on top whose layer mask is the
      selection turned inside out, so every brush, the eraser, fill,
      gradient and lasso edit the selection through the layer mask
      pipeline. Leaving turns the mask back into a selection (soft edges
      kept exactly) and removes the layer. While it is open the brush
      stays on it; undo and redo bring it back or finish it. Engine in
      `crates/dudel-core/src/quick_mask.rs`, app side in
      `src/quick_mask.rs`.
- [x] Saves, exports, packages and recovery snapshots strip the layer,
      and the document goes back to the plain format when no other layer
      has a mask.
- [x] Tint color: five presets or any color, remembered with the tool
      settings (2026-12-25). Changing it is no undo step.
- [ ] Not yet: animations (an extra top-level layer would be a frame),
      and Photoshop's reversed convention (black masks) as an option.

## Timeline frame order (2026-12-18)

- [x] Drag a frame's cell in the timeline to move the frame (a line marks
      where it lands); right-click for Move earlier and Move later. A
      folder frame moves whole; one undo step; the frame stays selected.

## Gradient library (2026-12-18)

- [x] 14 built-in gradients and the artist's own as swatches in the
      Gradient options; a click makes one the Custom gradient; Save as
      preset keeps the gradient shown; right-click deletes one of yours.
      Kept in the preset library (`GradientPreset`), so preset files carry
      them; files with gradients or texture graphs say version 2.
- [x] Importing Photoshop `.grd` (version 5) and GIMP `.ggr` gradients
      (2026-12-21, `crates/dudel-core/src/gradient_import.rs`): Gradient
      options > **Import gradients…** or dropping the file adds them as the
      artist's swatches and shows the first. Photoshop names, stops and
      midpoints come through; editor-color stops become black and white;
      noise gradients are skipped. GIMP curved, sine, sphere and hue-wheel
      segments are cut into up to 16 straight pieces each (fewer in long
      gradients, within the 1024-stop limit); step segments make a hard edge.
- [x] Photoshop's older version 3 `.grd` files (2026-12-25), not yet
      checked against a real one.
- [x] Krita `.svg` gradients (2026-12-25, `gradient_svg.rs`, read with
      `quick-xml`), not yet tried with a file saved by Krita itself.
- [ ] Not yet: noise gradients (skipped on purpose), and Procreate's.

## Clone brush (2026-12-18)

- [x] **Clone** brush mode and built-in brush: Alt+click sets the source,
      a cross marks it and follows beside the brush; Aligned (default)
      keeps one offset for every stroke. Built on the Smudge path: a
      fixed `Brush::clone_offset`, set on the stroke's copy of the brush,
      reads a scratch moved back by the offset (`blend_brush::capture`);
      a solid tip at 100% copies exactly; pixels whose source is off the
      canvas are left alone.
- [x] **Heal** mode and built-in Healing brush: Clone whose copy is
      shifted, each dab, by the difference between the average color
      under the dab and under its source (`Scratch::measure_heal`, once a
      dab before it paints), so the texture comes from the source and the
      color and light from where it lands.
- [x] **All layers** (beside Aligned): Clone and Heal copy from every
      visible layer, composited once when each stroke starts
      (`Document::clone_sample`, carried on the stroke's brush as
      `Brush::clone_sample`), so a copy or repair can go on an empty layer.
      The snapshot costs one full composite at stroke start.
- [x] Heal matches gradients inside the dab (2026-12-21): each side's
      color is fitted as a plane across the dab (weighted least squares
      over coverage × alpha, `Plane` in `blend_brush.rs`), and the copy is
      shifted by the difference of the planes at each pixel, so light that
      changes across the brush carries into the repair. Dabs spread over
      under about two pixels each way fall back to the single average.
      Test: `heal_follows_a_gradient_where_it_paints`, which a single
      shift fails by 26 levels.
- [ ] Not yet: curved gradients within a dab (a full Poisson blend),
      clone on material and vector layers, and mirroring the offset with
      symmetry.

## Photoshop brush import (2026-12-20)

- [x] `.abr` files through **Import brush…** and drag and drop, reviewed
      before adding (`dudel_core::abr`). Versions 1 and 2 read brush by
      brush; versions 6–10 read tips from `8BIM samp` and names and
      settings from the `8BIM desc` descriptor, matched by tip id; tips no
      brush lists come in unnamed. Tips are scaled to 128 px, centered in a
      square. Checked against Krita's test file
      (`libs/brush/tests/data/brushes_by_mar_ka_d338ela.abr`: 36 brushes
      plus one unlisted tip, all decoded cleanly); the ignored test
      `reads_a_real_photoshop_brush_file` reads any file in `DUDEL_ABR`.
- [x] Dynamics (2026-12-25): size, opacity and flow by pressure and jitter,
      angle by direction, tilt or rotation, scatter and color jitter, as
      brush settings where they fit and a brush graph where not. The review
      names what is left out. Angles are negated, since Dudel's turn
      clockwise. Krita's test file reads sensibly but has no color
      settings; angle direction not compared with Photoshop itself.
- [ ] Not yet: dual brushes, textures, dab count, roundness and flip
      jitter; tips larger than 128 px; Clip Studio `.sut` and Procreate `.brushset`.

## Aseprite import (2026-12-20)

- [x] `.aseprite` / `.ase` open through File > Open, File > Import and
      drag and drop, as a background load with an import report
      (`dudel_core::aseprite`). One frame gives a layered picture; several
      give an animation with a top-level folder per frame (empty layers and
      groups skipped, an empty frame kept as an empty layer). Frame rate is
      1000 / shortest duration, holds round to it, and a note says when
      that changed timings. Linked cels share their pixel storage.
      Background layers ignore the transparent index, as Aseprite does.
      All 20 sprites in `aseprite/tests/sprites` read; the ignored test
      `reads_real_aseprite_files` reads every file in `DUDEL_ASE_DIR`.
- [x] Export (2026-12-20, `dudel_core::aseprite_export`): File > Export >
      Export Aseprite sprite… as a background export job. Layers are matched
      across frames by name and place into one layer list; background,
      foreground and unchanged layers become linked cels; cel opacity holds
      per-frame opacity. Masks, effects, clipping and adjustments are drawn
      into pixels (an adjustment merges with what is below it in its
      folder), pass-through folders that would look different drawn on
      their own are flattened, and missing blend modes get the nearest one,
      each listed in the finish note. Ping-pong and play-once become a tag
      over all frames, which import reads back as the playback. The ignored
      test `real_sprites_survive_a_round_trip` imports, exports and
      re-imports every sprite in `DUDEL_ASE_DIR`; all 20 of Aseprite's test
      sprites match frame for frame. Not opened in Aseprite itself.
- [x] Tilemap layers as pixels and cel z-index order per frame
      (2026-12-25); export adds layers when a frame has its own order.
- [ ] Not yet: tags as named ranges, slices, and keeping a layer shared across frames as one background layer instead
      of a copy per frame on import.

## Recent colors and current-layer picking (2026-12-20)

- [x] A row of recent colors under the current color in the Color palette,
      the compact palette and Float's color popover (as many as fit,
      newest first); right-click clears them. They no longer sit only
      below the swatches.
- [x] Picker option **Sample: All layers / Current layer**. Current layer
      reads the layer's own straight color, ignoring opacity and the other
      layers; a folder gives its contents drawn together. Applies to the
      Picker, Alt+click and the pen's side button.
- [x] Picker option **Average: 1 px / 3×3 / 5×5** (2026-12-21,
      `PickerAverage`, `Document::pick_average`): the part of the square on
      the canvas, composited once. Current layer weights each pixel by its
      coverage, so see-through neighbors don't wash the color out. Saved
      with the tool settings; applies to Alt+click and the side button too.
- [x] The average on reference images too, beside the canvas and in the
      References window, in the image's own pixels (2026-12-25).
- [ ] Not yet: larger sizes such as 11×11.

## Timeline thumbnails (2026-12-20)

- [x] **Thumbnails: Small / Medium / Large** in the timeline controls
      (30, 60 and 96 points high; Medium by default, up from 30). Cells
      take the canvas's shape instead of a letterboxed square, and each
      extra period held adds half a cell. Frames get 96 px previews;
      other layers keep 40 px.
- [ ] Not yet: a resizable timeline panel that picks the size itself.

## Composition guides and reference formats (2026-12-20)

- [x] **View > Composition guide**: rule of thirds, golden ratio, golden
      spiral (four turns; laid along the canvas's long side and stretched
      to it), diagonals with their square-on lines, and center lines, at
      their own opacity (`src/composition.rs`). View only, a preference,
      and a command (`view.composition`) without a default key.
- [x] The References window's **+ Add image…** opens PNG, JPEG, WebP, BMP
      and GIF through `image_paste::decode`, like Layer > Add reference
      image…; it was PNG only.
- [x] **Custom grid** of 1 to 12 columns and rows (2026-12-25).
- [ ] Not yet: guides at custom ratios other than an even grid, and a guide
      that follows a crop.

## Flats from line art (2026-12-20)

- [x] **Layer > Make flats from line art** (command `layer.flats`): every
      area the selected layer's lines enclose gets its own soft color on a
      new "Flats" layer just under the lines, which becomes selected
      (`crates/dudel-core/src/flats.rs`). Line pixels at least half opaque
      are walls; the Fill options' **Close gaps** closes breaks. The flats
      grow under the lines until they meet, so no seam shows; specks under
      9 pixels are grown over. The largest area touching the canvas edge is
      the background and stays empty. Runs in the background, one undo step.
- [x] Flats inside a selection (2026-12-21): unselected pixels are walls,
      an area reaching them counts as touching the edge (so the space
      around a figure inside a lasso is the background), and the flats take
      the selection's coverage, soft edges included. An empty selection is
      refused.
- [x] **Layer > Make flats from visible layers** (2026-12-21, command
      `layer.flats_visible`, `flats::Lines::Visible`): walls are whatever
      looks dark (under half brightness) over white in the composite of
      shown layers, reference images left out, so panel borders and lines
      on several layers count and white paper or earlier flats don't. The
      flats go under the lowest shown layer with a dark, half-opaque pixel,
      since opaque flats above lower lines would hide them. Not in
      animations.
- [x] Merging flats (2026-12-25): with Fill on a layer named "Flats…",
      drag from one flat to another (`Edit::MergeFlats`). Fills on such
      layers happen on lift.
- [ ] Not yet: choosing which layers count as lines.

## Report lag (2026-12-20)

- [x] **Help > Report lag…** records the stroke trace of `stage_timer`
      (the same lines as `DUDEL_TRACE_STROKE`) to
      `problem-reports/dudel-lag-<ms>.jsonl`, after a header line with the
      version, platform, threads, native pen, canvas, layers and zoom
      (`src/lag_report.rs`). The window counts strokes, frames and frames
      more than 25 ms apart mid-stroke, and links to the file and the issue
      form. Ten recordings are kept; closing the window stops one.
- [ ] Not yet: measuring pen-to-screen latency, and reading a recording
      back in the app.

## Speech balloons (2026-12-20)

- [x] Text layers can carry a balloon (`TextLayer::balloon`,
      `crates/dudel-core/src/balloon.rs`): Speech (oval), Rounded box,
      Thought (cloud with a bubble trail), Shout (burst) and Caption, with
      padding, fill, edge width and color, and a tail set by angle in text
      space and length past the edge. It is drawn into the text's pixels
      behind the letters, so it resizes with the text and follows moves,
      turns and scaling; a scale also scales padding, edge and tail.
      **Format > Balloon** in the Text options bar edits it, and it is part of
      the text style, so new text gets it too. Projects with balloons open
      in 0.8.0 with the balloon showing, since opening never redraws text;
      editing the text there drops it.
- [x] The tail's tip can be dragged on the canvas (2026-12-21): with the
      text open, a blue handle marks it, and dragging it sets the tail's
      angle and length so the tip lands under the pointer
      (`Outline::tail_to`). One undo step with the rest of the session.
      Fixed on the way: the redraw area for open text ignored the balloon,
      so parts of it beyond the text could stay stale while typing.
- [x] A click anywhere on a balloon finds its text (2026-12-21): the
      Pointer selects it, the Text tool opens it, and presses on the
      balloon while editing place the caret instead of finishing.
- [x] The Text tool's Tool property panel shows the balloon's options in
      full and the Format menu's options under them (2026-12-21,
      `text_panel_ui`); the bar's Format menu keeps them too. The panel
      scrolls in the classic layout as Fill's does.
- [x] Typing in a balloon keeps up (2026-12-21): a balloon redrew every
      pixel of its box on one thread with each key, 49 ms for a speech
      balloon on an A4 page at 300 dpi and far more for thought and shout.
      It now shades bands of rows on every core, and 16 × 8 pixel tiles
      skip the body where they lie well inside or outside it, the tail and
      bubbles where they are far, and cloud bumps and burst edges that
      can't reach them: about 7 ms for a speech balloon and 12–14 ms for
      thought and shout. The pixels are the same as before (exactness tests
      in `balloon.rs`). The text drawing thread also wakes the window when
      it finishes, instead of waiting for the editor's 16 ms check.
      `typing_timings` (ignored) times each step of a key.
- [x] Curved tails (2026-12-21): `Tail::bend`, the middle's swing aside
      as a share of the tail's run (-1 to 1, saved only when not 0, so
      straight tails and older files are unchanged). A bent tail is a
      wedge narrowing along a quadratic curve (16 steps a side); a thought's
      bubbles sit on the curve. The Text tool's middle handle drags it
      (`Outline::bend_handle`, `bend_to`), and the options have **Bend**.
- [x] Joined balloons (2026-12-25): **Join at blank lines** gives each
      paragraph its own balloon in one outline (`Outline::joined`), all in
      one text layer. 0.8.5 opens these but drops the join when the text
      is edited.
- [ ] Not yet: joining balloons on separate text layers, which needs one
      layer redrawn when the other changes.

## Comic panels (2026-12-21)

- [x] **Layer > New comic panels…** (command `layer.panels`): rows with
      their own panel counts, margin, gutters across and between rows,
      border width and color, and an optional cover for margins and gutters,
      with a live preview. Sizes start scaled to the page
      (`Layout::for_canvas`). Adds a raster "Panels" layer at the top in the
      background, as one undo step (`crates/dudel-core/src/panels.rs`,
      `Edit::Panels`). The dialog keeps its layout between openings.
      Refused in animations.
- [x] Panels of different widths in a row and rows of different heights
      (2026-12-21): drag a gap in the preview; **Even sizes** resets.
      Stored as shares (`Layout::heights`, `Layout::widths`, missing = 1,
      so older layouts read as even); `Layout::drag` keeps each side at
      least a tenth of an even share. Changing a row's panel count evens
      that row.
- [x] Slanted gaps (2026-12-25): drag a gap's end or set **Slant**, up to
      60°; straight layouts draw byte for byte as before.
- [x] **Folder for each panel** (2026-12-25): an unlinked folder mask per
      panel, ending under the middle of its border, with an empty "Panel N
      art" layer inside (`Layout::folders`, off by default). Only the first
      folder starts open, with its layer selected.
- [x] **Tap a panel to draw in it** (2026-12-25, `src/panel_pick.rs`): a
      Pointer tap that nothing else takes selects the layer last used in the
      panel under it (or its topmost paintable one) and opens the folder,
      closing the one the previous tap opened. No undo step. Any folder with
      an unlinked mask counts as a panel.
- [x] **Cut and merge panels on a finished page** (2026-12-25,
      `panel_page.rs`): the borders layer keeps its panels' outlines
      (`Layer::panels`, ignored by older versions), any convex shape. A
      Pointer drag cuts a panel at any angle or merges two whose joined
      outline covers no other panel. Only pixels the change touches are
      repainted, so drawing on the borders survives. A panel's folder is
      found by its mask; art crossing a cut is copied to both halves.
- [x] **Move borders and restyle them** (2026-12-25): a third Pointer drag
      moves a side with every side facing it across the gap, keeping the
      gap's width, and stops where a panel gets too small, meets another or
      leaves the page. Border width and color change with one Apply
      (`Edit::StylePanels`). Folder masks follow both.
- [ ] Not yet: changing panels after the canvas was resized or the whole
      borders layer was moved, and pages made before the record existed.

## 3D model import (2026-12-25)

- [x] **File > Import > 3D model…** (command `file.import_model`) and File >
      Open; `.gltf` with separate files, binary FBX 7.x, STL and PLY beside
      GLB and OBJ (`crates/dudel-core/src/mesh_import/`). OBJ gained point
      colors, parts by name, smoothing groups and tolerant texture paths.
      Files a model names are read only from its own folder and below.
      Missing ones are listed in the 3D window. Mirrored GLB nodes are lit
      from the right side.
- [x] **Way up** for STL and PLY: Z up as before, or Y up, kept with 3D
      layers and the project.
- [ ] Not yet: turning 3D layers that are already placed, bones, poses and
      animation, ASCII FBX, Draco and meshopt. Not tried: files from Maya,
      3ds Max or ZBrush.

## Small additions (2026-12-25)

- [x] **Try wet paint** in the welcome window and command search: a small
      canvas with washes painted in code (`src/wet_sheet.rs`), still wet,
      with the Watercolor wash brush selected. It counts as unchanged until
      something is painted.
- [x] Linux: `install.sh` makes Dudel the program for `.dudel` files.
- [ ] Try that double-click on real Linux desktops.

## Later

These wait for tester feedback or for a reason to do them:

- Code signing.
- Color management for print work.
- Plugin manager: version ordering and updates; a stable panel widget list.
- Asset packs and document access for plugins: proposal in [EXTENSIBILITY_PLAN.md](EXTENSIBILITY_PLAN.md).
  Its first part, paper and material presets, canvas templates and preset
  files, is built (2026-12-03); texture graphs for tips, grains and papers
  followed (2026-12-18, [TEXTURE_GRAPH_PLAN.md](TEXTURE_GRAPH_PLAN.md)).
- Store distribution.

## Known gaps in imports and exports

- PSD: knockout that shows through, CMYK adjustment layers, several
  Hue/Saturation ranges changing saturation together, shape strokes under an
  effect stroke, and mask link state (where a PSD stores it is unknown).
  Color lookup layers and PSB export were added 2026-12-25: import matches
  Photoshop's saved images, and psd-tools opens the exports, but they are not
  yet opened in Photoshop itself. Not yet checked against PSDs saved by
  Krita.
- CSP: full-size pixel comparison against saved previews; glow alpha over partly
  transparent backdrops.
- Vector lines: miter joins are drawn round and stroke anti-aliasing is
  approximate.
