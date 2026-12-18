# Texture graphs

Plan, 2026-12-05. Phase 2 of [EXTENSIBILITY_PLAN.md](EXTENSIBILITY_PLAN.md):
node graphs that generate a seamless grayscale texture, baked once into the
image a brush tip, a brush grain or a paper already uses.

## Owner's answers (2026-12-05)

1. **Made at each use.** "From a graph…" where a tip, a grain or a paper is
   chosen opens the texture editor. The brush or paper keeps its graph, so it
   can be opened and changed again; graphs can also be saved as presets and
   shared in `.dudelpresets` files.
2. **Tip, grain and paper** in the first version.
3. **Grayscale.** One value per pixel, 0 to 1. Color later, if a use needs it.
4. **Tips stay at most 128 × 128.**

## Principles

- **Bake, don't run** (extensibility principle 3). A graph runs when it is
  edited; the result is stored as today's `TipImage` or `PaperImage`, and
  painting reads only that. Painting costs exactly what it does now, and a
  brush or project made with a graph paints the same in a version that has
  never heard of graphs (it ignores the graph field and uses the image).
- **Seamless by construction.** Every generator repeats a whole number of
  times across the texture, and every modifier keeps that (wrapped blur,
  wrapped warp, whole-number repeats, quarter turns). A paper or grain made
  from a graph has no seam. Gradients are the one exception and say so.
- **Resolution free.** Nodes work in texture units (0 to 1 across), so the
  same graph bakes a 128 px tip and a 1024 px paper that look alike.
- **Data only.** A graph is nodes, wires and numbers, checked on reading
  (unknown fields refused, sizes bounded). The Formula node reuses the brush
  Formula language: arithmetic only.

## Engine (`dudel_core::texture_graph`)

A graph is nodes and links like a brush graph, with one Output node. Baking
works node by node over whole buffers of `f32`, each split in row bands
across the cores; a buffer is freed when its last reader is done.

Nodes in the first version:

| Group | Nodes |
|---|---|
| Generators | Noise (value or Perlin, octaves, roughness), Cells (distance, edges or flat), Stripes, Dots, Checker, Weave, Gradient (linear or radial; not seamless), Constant, X, Y |
| Change | Transform (repeat, offset, quarter turns, mirror), Warp (move one input by another), Blur |
| Shape | Levels, Curve, Threshold, Invert |
| Mix | Mix (with a factor or a mask), Multiply, Add, Subtract, Lighten, Darken, Difference, Screen; Formula (a, b, c) |

Results:

- **Paper:** gray heights, 256 to 1024 px, as a `PaperImage`.
- **Grain:** a `TipImage` of 128 × 128.
- **Tip:** a `TipImage` of up to 128 × 128, optionally faded into a round
  so a texture becomes a dab.

Gate: baking a 1024 px paper from a typical graph in under a second on the
development PC; the same graph bakes byte for byte the same everywhere.

### Milestone 1 status (2026-12-04)

Done in `crates/dudel-core/src/texture_graph.rs`: every node above, checks
(one Output, no loops, one wire per input, settings in range, unknown fields
refused, at most 64 nodes and 128 wires), baking with a stop check between
nodes, `tip(round)`, `grain()` and `paper(size)`, and seven templates
(Cold-pressed, Canvas, Wood grain, Cracked, Bristles, Splatter, Dots).

- 1024 px papers bake in 0.02–0.62 s on the development PC (Cold-pressed,
  five octaves of Perlin, is the slowest); the test allows 3 s.
- Tests check each generator gives the same value one texture across in
  either direction, so seams are ruled out exactly rather than by eye.
- Staggered Dots need an even count to tile; odd counts are refused.
- Cells lines are a tenth of a cell wide at any size (resolution free).
- **For milestone 2:** `PaperImage::new` keeps every distinct height map for
  the session, so the live preview must bake to plain gray buffers and only
  make a `PaperImage` when the graph is applied.

### Milestone 2 status (2026-12-05)

- `src/node_canvas.rs` holds what both node editors share: the view (pan,
  zoom, fit), the grid, wires, node frames, ports and footers. Brush
  Studio's graph editor now draws with it; its captures (`--capture-brush-graph`,
  `--capture-brush-group`) are byte-identical to before.
- `src/texture_editor.rs` is the texture editor: one level (no groups), node
  positions kept in the graph, add/wire/move/box-select/delete, a wire let go
  on empty canvas offers a node, templates, its own undo, keys while the
  pointer is over the canvas, and node settings for every kind.
- Preview: baked on the UI thread at 96 px while the pointer is held and
  256 px once it rests (a few ms to ~40 ms); tiled two by two to check
  seams, tips shown as ink and optionally rounded, and "Selected node" shows
  one node's result. Plain gray only: no `PaperImage` until Apply.
- The editor is per project (in `project_session!`), opened by
  `open_texture_editor(target, graph)`; Apply hands the graph back. Capture:
  `--capture-texture-graph`.

### Milestone 3 status (2026-12-18)

- **Tip and grain:** "From a graph…" beside Import PNG tip… and Import PNG
  grain… (Brush settings and Brush Studio share the section). Apply bakes
  into `Brush::image` (tip set to Image) or `Brush::grain` (amount 50% when
  it was 0) and keeps the graph in `Brush::tip_graph` (a `TipSource` with
  Round) or `Brush::grain_graph`; the editor stays open to try it. The
  button then reads "Edit graph…". Importing a PNG, or Built-in grain,
  drops the graph.
- **Paper:** "From a graph…" in the Paper dialog. The dialog waits hidden
  while the editor is open (a modal would cover it); Apply bakes a 1024 px
  `PaperImage` into the dialog's paper and returns to it. The graph is a
  `KeptGraph` on `Paper::graph`, interned like `PaperImage` so `Paper`
  stays `Copy`. It sits beside the image, not in it: 0.8 reads the image
  with unknown fields refused, the paper with them ignored, so a project
  with a graph paper opens in 0.8 and paints the same. The paper is named
  "Graph" where a picture paper is named "Picture".
- **Presets:** `Library::textures` (`TexturePreset`), Save as preset… in
  the editor, listed under Templates as "Yours" (right-click deletes).
  Preset files are version 2 only when they hold graphs, so other files
  still open in 0.8.
- Tests: `kept_graphs_are_one_handle_per_graph_and_checked`,
  `a_paper_from_a_graph_keeps_it_beside_an_image_earlier_versions_read`,
  `a_brush_keeps_the_graphs_of_its_tip_and_grain`,
  `texture_graphs_are_kept_and_only_their_files_say_version_2`, and the
  workflows `a_paper_made_from_a_graph_keeps_it_and_opens_it_again` and
  `a_brush_tip_and_grain_made_from_graphs_keep_them_and_graphs_become_presets`.
- Not done: baking off the interface thread (a 1024 px paper takes up to
  about 0.6 s on Apply); release notes come with the next version.

## Interface

- The node canvas from Brush Studio (`graph_editor.rs`) is shared: the
  texture editor uses the same nodes look, wiring, selection and undo, with
  its own node list and a live preview baked small while editing and in
  full when the graph rests.
- Tip and grain: "From a graph…" beside "Import image" in Brush settings and
  Brush Studio. Paper: "From a graph…" beside "From a picture…".
- Starting graphs (templates): canvas weave, cold-press noise, bristle
  cluster, splatter, cells, wood grain, and others.
- Presets: Save as preset in the editor; they join the artist's library and
  preset files.

## Milestones

1. Engine: nodes, checks, baking, the three results, tests (seamless edges,
   identical bakes, the speed gate).
2. Editor: the shared node canvas, the texture node list, the preview.
3. Uses: tip, grain and paper from a graph, kept with the brush or paper;
   templates; presets and preset files; quick start and release notes.
