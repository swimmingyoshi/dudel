# 3D workflow redesign

Status: agreed 2026-11-29 (owner: brush size on screen as recommended;
Space + drag or the right button turns the model while painting). Phase 1
built 2026-11-29; phases 2 and 3 built 2026-11-29; phase 4 built 2026-12-02. Covers the 3D model window and
palette (`src/model_view.rs`), painting on the model (`src/model_paint.rs`)
and the engine pieces they use (`crates/dudel-core/src/mesh_render.rs`).

## What is there now, and what gets in the way

The pieces work: orbit, light, Place as layer, shading guide, perspective
ruler, canvas as texture, parts as folders, layout placement, paint on the
model. The flow around them has grown one checkbox at a time.

**Finding the paint mode.** To paint on the model an artist must (1) tick
*Canvas on the model*, (2) find *Dragging: paints it* among *turns it /
moves it / moves the light*, which stays disabled until (1). Painting is
filed as a kind of dragging, next to moving the light.

**Navigation fights painting.** Once Dragging is *paints it*, the primary
button paints and orbiting needs the middle button. A pen has no middle
button and the right button moves the light, so a pen user must go back to
the panel and switch Dragging to turn the model, then switch back.

**No brush tip on the model.** The picture shows the OS arrow. Nothing says
how large the brush is on the surface, where paint will land, or that the
pen is off the model and will paint nothing.

**Strokes are sampled once per frame.** `picture_ui` reads
`interact_pointer_pos()` once per egui frame. The canvas gets every pen
packet (`input::Packet`, with time, tilt, twist, eraser end); the model gets
about 60 points a second with pressure borrowed from
`input.diagnostics.pressure` and no tilt. Fast curves become polygons and
strokes that rely on speed or tilt behave differently on the model.

**Brush size changes across the model.** Dabs go to the canvas at
`zoom = 1.0` in canvas pixels. Where the layout gives a part more texture
(a face) the stroke looks thin, where it gives less (the back of a head)
the same brush looks fat, and at grazing angles a dab smears over a long
stretch of surface. Stabilizer and spacing work in canvas pixels too, not
in what the artist sees.

**Seams show.** A stroke crossing a seam stops and starts again on the
other side (`SEAM` in `model_paint.rs`). That avoids lines across the
canvas, but a dab that straddles the seam only paints one side, so every
stroke over a seam leaves a visible cut.

**Slow feedback while painting.** While the canvas changes, the model wears
a 512 px texture re-composited from the whole document every 90 ms, then the
fine one 350 ms after the pen stops. The stroke looks blurry, then sharpens.

**Hit testing is brute force.** `mesh_render::hit` projects every triangle
for every query. Fine for one click; too slow for a cursor that follows the
pen on a 1–2 million triangle model.

**One long control column.** View, Perspective and shading, Texture, Layout
lines and colors, Layout placement (Arrange, Turn, Mirror, Reset, At, Size),
Painting parts, Dim, Place as layer, Shading guide, Draw in its perspective:
about twenty controls, always shown, in a 340 pt column. The picture is
squeezed beside them and a help line is printed over the model.

**Small picture.** Painting happens in a preview inside a floating window
or a palette, while the canvas holds the space.

## Goals

1. Painting on the model feels like painting on the canvas: same brush,
   same pressure, tilt and stabilizer, a true tip cursor, one undo step.
2. Two clear jobs, never mixed up: **look at a model** (reference, light,
   place as layer, perspective) and **paint its texture**.
3. Navigation that works with a pen alone, and never needs the panel
   mid-stroke.
4. The panel shows what the current job needs and folds the rest away.
5. What you see on the model while painting is the final stroke, at once.

## The redesigned flow

### Opening a model

*View > 3D model* or a dropped `.glb`/`.obj` opens the 3D panel as today.
After loading, a one-line chooser over the picture, shown once per model:

```
  ┌──────────────────────────────────────────────┐
  │  What is this model for?                     │
  │  [ Draw from it ]   [ Paint its texture ]    │
  └──────────────────────────────────────────────┘
```

It only sets the starting mode; both stay one click away. A model without
texture coordinates skips the chooser and opens in Draw from it, with the
Paint button disabled and its tooltip saying why.

### Two modes, one switch

A segmented switch on the picture's own toolbar replaces *Dragging* and
*Canvas on the model*:

```
 ┌ 3D model · head.glb ─────────────────────────────────────────── ⋯ ┐
 │ [◎ Look | ✎ Paint]   Front Side Top ⟲   Surface: [Own|Canvas|Clay]│
 │ ┌──────────────────────────────────────────────────────┐ ┌──────┐ │
 │ │                                                      │ │ ⟳ ✋ │ │
 │ │                    (model)                           │ │ ⊕ ⊖ │ │
 │ │                      ◯  ← brush tip on the surface   │ └──────┘ │
 │ │                                                      │          │
 │ └──────────────────────────────────────────────────────┘          │
 │ ▸ Texture   ▸ Parts (3)   ▸ Light & camera   ▸ Use in drawing      │
 └────────────────────────────────────────────────────────────────────┘
```

- **Look**: the primary button turns the model, as today. A click on a
  part still picks it.
- **Paint**: the primary button paints with the tool in hand (any brush,
  the eraser, the pen's eraser end). Choosing Paint sets Surface to
  Canvas, so it is never disabled behind another switch.
- **P** toggles the mode while the pointer is over the picture (a command
  with an editable shortcut, like the others).
- **Surface** (*Own look / Canvas / Clay*) replaces *Canvas on the model*
  and *Plain gray*. Own look is the model's own textures, for reference.

### Navigation that never needs the panel

The same in both modes, so it is learned once:

| Action | Mouse | Pen | Touch |
|---|---|---|---|
| Turn | Look: drag. Paint: hold Space + drag, or Alt + drag | Space + drag, or drag the ⟳ puck | one finger in Look, two-finger drag in Paint |
| Move | middle drag, Shift + Space + drag | drag the ✋ puck | two-finger drag in Look |
| Zoom | wheel, Ctrl + Space + drag | ⊕ ⊖, or drag the ⊕ puck up/down | pinch |
| Light | right drag in Look; *Light* puck in the ⋯ menu | — | — |

Space + drag is how the canvas pans already, so a painter's hand is in the
right place. The pucks (a small column at the picture's edge, as in the
Navigator) give a pen-only user every movement without modifiers. The help
line printed over the model goes; tooltips on the pucks carry it.

### Painting on the model

- Pen packets go to the picture (below), so strokes have the canvas's
  sample rate, pressure, tilt, twist and timing.
- **Brush size is measured on screen by default**: an 18 px brush paints a
  stroke that looks 18 px wide on the model wherever it goes, as in
  Substance Painter and Blender. The *Texture* section offers *Brush size:
  On screen / In texture pixels* for artists who want texel-exact work
  (pixel art textures); In texture pixels is today's behavior.
- **The tip cursor** shows exactly what a dab will cover, on the surface
  (below). Off the model it becomes a small crossed ring: nothing will be
  painted there.
- **Facing**: surfaces turned more than about 80° from the view are not
  painted, and paint fades over the last 15°, so a stroke over the edge of
  a sphere doesn't smear a streak across its side. A slider in Texture
  sets the angle.
- **Across seams**: a dab that straddles a seam paints both sides (below);
  the line no longer breaks.
- **Ghost cursor on the canvas**: while the pen is over the model, the
  canvas shows the tip's outline where the texture point is, so the flat
  texture reads as the same surface. While the pen is over the canvas with
  Surface = Canvas, a small marker on the model shows the same point.
- **Alt + click** on the model picks the color seen there, as on the
  canvas.
- **Fill on a part**: the fill tool clicked on the model fills that UV
  island in the texture (on the active layer), the quickest way to lay base
  colors.

### The panel

Four sections, folded by default except the one the mode needs. Each
remembers being opened.

- **Texture** (open in Paint): Brush size On screen / In texture pixels ·
  Facing · Sharp pixels · Layout on canvas (toggle + color swatches) ·
  *Arrange layout…* with Turn, Mirror, At, Size, Reset folded under it.
- **Parts** (multi-part models): the list as today, each row with a small
  color chip of that part, a folder icon when it has one and a + when it
  doesn't (instead of "(no folder yet)"), and Dim the other parts.
- **Light & camera**: shading, light direction, field of view, No
  perspective, the view presets.
- **Use in drawing** (open in Look): Place as layer · Place shading guide ·
  Draw in its perspective.

In a narrow palette the sections stack under the picture; in a wide one
they sit in a column beside it, as today, but most of the column is folded.

### Room to paint: side by side

A **Side by side** button in the ⋯ menu (and *Window > Workspace > 3D
painting*) arranges the canvas and the 3D palette as two halves, the model
on the right, other palettes kept. In Classic (no dock) it sizes the 3D
window to the right half of the screen. The previous arrangement comes back
from the same button. This is a named workspace, so the artist can change
and keep it.

## How the brush tip works

**Hit buffer.** The renderer already finds the nearest triangle at every
pixel. In Paint mode it also writes, per picture pixel, the triangle index
(`u32`, `u32::MAX` for none) into a buffer kept with the picture
(`Drawn`, ≤ 1600 × 1600 × 4 bytes = 10 MB). `mesh_render::hit_at` then
reads one entry and solves the barycentric weights on that triangle with
perspective, as `hit` does now: O(1) instead of O(triangles). The buffer
belongs to one camera; while the camera moves the cursor is hidden, and the
full `hit` remains the fallback until the next picture arrives.

**Local mapping.** For the hit triangle, with screen positions `s0..s2` and
canvas positions `c0..c2` (UV through `Placement` to canvas pixels), the
affine map from screen to canvas is

```
J = [c1 - c0, c2 - c0] · [s1 - s0, s2 - s0]⁻¹      (2 × 2, canvas px per screen pt)
```

using the perspective-correct points at the hit, so it is exact at the
cursor and close nearby. From `J`:

- **Dab size**: On screen, `canvas_size = brush.size · sqrt(|det J|)`; In
  texture pixels, `canvas_size = brush.size`.
- **Stroke zoom**: `zoom = 1 / sqrt(|det J|)` is passed to
  `Stroke::sample_at_zoom`, so the stabilizer rope, spacing and speed work
  in screen points as on the canvas.
- **Facing**: the triangle's normal against the view ray gives the angle
  for the facing fade; `det J` blowing up is the same signal.

**Drawing the tip.** The tip's outline (`Brush::outline`, at the dab's
canvas size, angle and pressure scale) is mapped back through `J⁻¹` and drawn
over the picture with the canvas cursor's dark-and-light double line
(`tip_cursor.rs`), dashed when erasing. An image tip draws its texture on
the mapped quad, as on the canvas. The result is a circle lying on the
surface: round where the surface faces the viewer, an ellipse where it
turns away, stretched where the layout stretches, which is exactly what
the dab will paint. While stroking it follows the latest dab with its live
size and turn, as `tip_placement` does on the canvas. The OS cursor is
hidden over the picture in Paint mode.

The `Placement` code for the cursor is shared: factor `paint_tip_cursor`
into a function that takes a point transform, so the canvas passes its view
transform and the model passes `J⁻¹` around the hit point.

## Input and stroke quality

- **Packets to the picture.** `canvas.rs` already drops pen packets while
  `model_stroke_active()`. Instead of reading the egui pointer in
  `picture_ui`, a packet whose Start lands inside `picture_rect` on the
  model palette's layer begins a model stroke; every packet until End goes
  to it. Each sample keeps its time, pressure, tilt, twist and eraser flag;
  only `x, y` are replaced by the canvas point.
- **Following the surface between samples.** Two samples far apart on
  screen are joined in screen space: the segment is cut every 2 pt and each
  cut point is hit-tested (cheap with the hit buffer), so a quick stroke
  over a curve follows the surface instead of drawing a straight line in
  the texture.
- **Seams.** Each UV island under the stroke gets its own `Stroke`
  (spacing and smoothing carry on per island). For each sample, the hit
  buffer is read across the tip's screen footprint; every island found
  there gets a dab at the canvas point that its nearest triangle's affine
  map gives for the cursor position (extrapolated past its edge, by at most
  the tip's radius). All dabs go into the one stroke buffer: one undo step,
  masks, locks and selections as now. The `SEAM` break stays only for a
  jump inside one island (a texture that repeats).
- **Bleed**: *Texture > Bleed edges* (a command, later) extends each
  island's border colors outward by a few pixels on a new layer, for game
  engines whose mipmaps would pull in the background.

## Live feedback

- **Patch, don't rebuild.** `note_damage` already receives the damaged
  region. Keep the model's textures at their fine size and, while painting,
  re-composite only the damaged rectangle (`Document::composite_region`)
  into a copy-on-write texture, then redraw the model. The 512 px quick
  texture and the 350 ms settle go away; only a canvas larger than the
  fine size keeps a reduced texture.
- **Redraw cost.** A stroke changes the texture, not the camera, so the
  model's geometry pass (pieces per band) can be cached per camera and only
  shading re-run. Measure first: at 800 × 800 and 100,000 triangles the
  whole draw is 15 ms, which may already be enough once the texture update
  is cheap.
- **Budget**: from pen to visible stroke on the model within two screen
  refreshes on the 100,000-triangle test model with a 2048 px canvas,
  checked with a `--benchmark-model-paint` in the style of the animation
  benchmark.

## Phases

Each phase is shippable on its own and keeps today's tests passing.

**1. The tip and the input** (the owner's request first) — built
2026-11-29. As built: the dab's size multiplier is `Sample::surface`
(size only, unlike `taper`), the least stretch of the local mapping, so the
tip is never wider on screen than the brush; surfaces facing less than
`EDGE_ON` (about 80°) lift the pen instead of fading. Space or the right
button turns the model while painting. `--capture-model-paint` shows the
tip.
- Hit buffer in `mesh_render::render` + `hit_at`; `hit` kept as fallback.
- Pen packets routed to the picture; screen-space subdivision.
- Local `J`; brush size On screen (default) / In texture pixels; stroke
  zoom from `J`; facing fade.
- Tip cursor on the surface, crossed ring off the model, OS cursor hidden.
- Ghost tip on the canvas.
- Tests: a hit from the buffer equals `hit`; an 18 px brush paints a line
  18 ± 2 px wide on screen on two parts with different texel density; a
  stroke at 200 Hz packets gives as many samples as packets; the cursor's
  outline at the center of the ball is a circle of the brush size.

**2. The flow and the panel** — built 2026-11-29. As built: the bar over
the picture holds Look/Paint, the view buttons and Own/Canvas/Clay; the
⋯ menu holds Side by side (docked styles split the canvas's node, Float
floats the palette over the canvas's right half, Classic places the window
there; each puts back what was before). The light puck is the sparkle icon.
Alt also turns the model while painting. Brush size On screen / In texture
pixels is in Texture. In Classic the canvas does not refit to its half.
Screenshots: `--capture-model-chooser`, `--capture-model-side`,
`--capture-model-side-classic`.
- Look / Paint switch and P; Surface (Own / Canvas / Clay); Paint sets
  Canvas. *Dragging* and *Canvas on the model* go; old settings map over.
- Space/Alt navigation and the puck column; help line removed.
- The four folding sections; Parts rows with chips and folder icons.
- First-open chooser. Side by side workspace.
- Tests: from a fresh model, Paint then a stroke paints with no other
  setting touched; Space + drag in Paint turns the model and paints
  nothing; capture fixtures redone for the README screenshot.

**3. Seams and speed** — built 2026-11-29. As built: no UV islands. A
seam can join two edges of one island (the test ball's does), so instead
each triangle the hit buffer shows on a ring around the tip is followed on
its own plane to the pen (`mesh_render::hit_on`); points that land further
apart on the canvas than the tip's reach are other sides of a seam, each
painted by its own `SeamStroke` in the same stroke buffer (one undo step).
The main stroke still restarts on a jump. Textures: `Document::
composite_reduced_region` and `Texture::patched` remake only the damaged
box, at full size; the 512 px stand-in is gone and updates come at most
every 30 ms. A whole-canvas change, other folders, another size or layer
effects make them afresh. `cost_of_a_texture_update_while_painting`
(ignored test) measured on 100,352 triangles and a 2048 px canvas: model
alone 14-16 ms, patch + model 19-23 ms, made afresh + model 92-108 ms.
- Per-island strokes across seams; `SEAM` break kept for repeats.
- Damage-region texture patching; quick texture removed; benchmark.
- Tests: a stroke across the ball's seam leaves no gap in the texture on
  either side; painting a 2048 px canvas updates the model in ≤ 2 frames
  in the benchmark.

**4. Everyday extras** — built 2026-12-02. As built: islands are
triangles of one material joined by edges whose two corners share texture
points (`dudel_core::uv_islands`). Alt + click (Look or Paint) picks the
unlit color: the canvas, or a part folder's texture, under Canvas; the
material's texture times its color under Own; nothing in Clay. The Fill tool
in Paint fills the island under the pen through the new
`Edit::ShapePaint` (the lasso fill's path with a coverage mask: selection,
locks, one undo step); the island is grown by a pixel so it reaches under
the seam. The marker: the canvas point under the pointer, through a grid
index of the layout (built on a worker on first use), projected with
`Camera::project`; the picture keeps a hit buffer whenever it wears the
canvas, to tell points in view from hidden ones. Bleed edges (Texture, width
1-64 px, 8 by default) carries colors a ring at a time from all islands into
a new layer above the active one, wrapping at the canvas's sides.
- Alt + click color pick on the model; fill a UV island from the model;
  canvas-to-model marker; Bleed edges.
- Saving the model with the project (path or embedded, camera, placement,
  mode) belongs with the 0.8 *3D layers* item in the roadmap and is
  decided there.

## Questions for the owner

1. Brush size on the model: **On screen** as the default (recommended,
   what Substance and Blender do), with In texture pixels as the option?
2. Should Paint turn the model with Space + drag (like canvas panning,
   recommended) or with the right button (then the light moves only from
   the ⋯ menu)?
3. The first-open chooser: worth the extra click, or start every model in
   Look and let Paint be found on the toolbar?
4. Side by side: the model on the right (recommended, beside Layers) or
   on the left?

## Not planned here

Painting through to hidden surfaces, 3D symmetry (needs a closest-point
search on the mesh), projecting a picture onto the model as a stencil,
several models at once, FBX. Each can follow once phases 1–3 are in the
owner's hands.
