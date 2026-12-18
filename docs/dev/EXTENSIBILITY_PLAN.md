# Extensibility: customization, plugins and nodes

Proposal for review, 2026-12-02; phase 1's presets and templates built
2026-12-03 (see "Built so far" at the end). The owner asked for
"proper APIs for all these different systems", so users can customize and
share brushes, textures, papers, materials and more, and plugin developers
can build on them, and for the node system to reach procedural brushes and
textures.

## 1. Where each system stands

| System | Users can customize | Can be shared | Plugins can add | Fixed in code |
|---|---|---|---|---|
| Brushes | everything; Brush Studio; node graph | brush packs (v3), `.dudelbrush` | brush presets, with PNG tip and grain (API 2) | blend modes |
| Brush node graph | per-dab values: size, opacity, flow, rotation, scatter, color, water, pigment, thickness, paper, granulation; Formula and Group nodes | only inside a brush | no | node kinds |
| Tools | presets | in plugins | tool presets, scripted tools (points only) | tool engines |
| Filters | no | in plugins | Rhai or WASM per-pixel filters | built-in filters |
| Panels | dock layout | no | declarative panels (API 2) | |
| Papers | a per-project paper: 4 patterns, 5 sliders | no (only inside a project) | no | the 6 presets, the 4 patterns |
| Materials | per-layer kind + settings | no | no | the 3 kinds, their defaults |
| Drying | 3 modes per project | in a project | no | |
| New canvas | size presets | no | no | paper choices, starting layers |
| The document | | | **no access** (by design so far) | |

The pattern: brushes, tools and filters became open, but papers and
materials, the newest systems, are still closed lists in Rust
(`Paper::presets()`, `material::Kind`). The node graph drives brushes only,
and only with one number per dab.

## 2. Principles

1. **Data before code.** A paper, a material preset, a canvas template or
   a node group is only data. It needs no sandbox, cannot slow painting,
   still opens in ten years and can be shared in a file. Code (Rhai, WASM)
   only where data cannot say it.
2. **Built-ins go through the same door.** Dudel's own papers, materials,
   brushes and templates should load from the same formats users and
   plugins use. Then anything Dudel ships can be copied, edited and shared,
   and the formats cannot fall behind the app.
3. **Bake, don't run.** Anything procedural (a texture, a curve, a node an
   extension provides) is worked out when it is edited and stored as its
   result. Painting reads results. No user or plugin code runs per dab, per
   pixel, or inside drying: that is where every millisecond counts (see
   ENGINEERING_BACKLOG section 7).
4. **Versioned and permission-checked**, as API 1 and 2 already are:
   unknown fields refused, capabilities listed at install.

## 3. Proposal

### A. One asset library (engine side)

A registry in `dudel-core` of named, versioned assets, each with an id and
where it came from (built-in, the user, or a plugin by id): brushes, papers,
material presets, texture graphs and baked textures, node groups, canvas
templates. Lists in the interface (Paper menu, Material dialog, New canvas,
Add node) read from it; built-ins are registered from embedded files in
the same format as everything else. This is the internal API the rest
builds on.

### B. New kinds of shareable asset (no code)

- **Paper presets.** "Save as preset" in the Paper dialog; presets appear in
  the Paper button and New canvas. Besides the four procedural patterns, an
  **image paper**: a tileable grayscale height image (a scan or a texture
  graph, up to 1024 px), so any surface can be a paper. Paper heights are
  already kept per block (`paper::Heights`), so an image paper costs the
  same to paint on as a procedural one.
- **Material presets.** A kind with its settings ("Granulating watercolor",
  "Heavy impasto, light from the left"), listed in the Material dialog.
- **Canvas templates.** Size, DPI, paper, drying mode, starting layers with
  their materials, background and guides, as one choice in New canvas. They
  replace "Your presets" there, which are templates with only a size.
- **Node group files.** Groups shared on their own, not only inside brushes
  (milestone 5 decided "only inside brushes"; worth revisiting once there
  are texture graphs to share).
- **Asset packs.** One file holding any of the above, installed like a
  plugin but with only a low-risk "assets" permission.

### C. Nodes beyond brush dynamics

1. **Texture graphs.** A second kind of node graph whose values are a field
   over the image, not one number per dab: generators (value and Perlin
   noise, cells, fractal noise, ridges, lines, dots, weave, gradients, an
   image), modifiers (scale, rotate, tile, offset, warp by another field),
   shaping (levels, curve, threshold, blur, a Formula with x, y) and mixing.
   Its result is baked to a tileable image on all cores when the graph
   changes, and used as a **brush tip**, a **brush grain**, or a **paper**.
   The same editor, a new port type (Field) that cannot be wired into a
   per-dab Amount by mistake. Painting cost is the same as today's PNG tips.
2. **Brush graph additions.** Pick a tip or grain from a texture graph;
   several tips per dab (a scatter layer of a second tip); a "stroke
   progress" input (0 at the start, 1 at the lift, for tapers and color
   runs).
3. **Material parameters, later.** Letting nodes set how a material behaves
   (how fast edges darken, how far blooms push, by water or by paper
   height), as parameters of the existing simulation. Not arbitrary
   per-pixel programs, which would make drying unpredictable in cost.

### D. Code plugins: API 3

- **Texture generator nodes** in Rhai or WASM: safe because they run once
  when baking, under the existing filter limits.
- **Document access** behind new permissions (`document.read`,
  `document.write`): list layers, read a layer or region, add a layer, and
  write pixels through the normal undoable edit, in a background job that
  commits all at once or not at all, like filters now. This is what batch
  tools, pattern fills and generators need, and what plugins cannot do
  today.
- **Kept out:** code per dab or in drying, plugin code drawing interface
  (panels stay declarative), files and network.

### E. For plugin developers

A JSON Schema per format under `plugins/schema/`, `dudel --validate` for any
asset or package, one SDK example per asset kind, and `plugin_tool.py`
packing asset packs.

## 4. Phases

| Phase | Delivers | Gate |
|---|---|---|
| 1. Library and presets | registry; paper presets, image papers; material presets; canvas templates; built-ins loaded through it | built-ins unchanged pixel for pixel; round-trip and malformed-file tests |
| 2. Texture graphs | Field nodes, baking, tip / grain / paper outputs, templates | baking a 1024 px texture under a second; painting cost unchanged |
| 3. API 3 | asset packs; document read and write permissions; generator nodes | security review like API 2's; cancellation and undo tests |
| 4. Later | material parameter nodes; optional GPU baking | |

## 5. Questions for the owner

1. Start with phase 1 (presets and templates: quick and visible) or
   texture graphs first?
2. Image papers from scans or photos: wanted?
3. Should plugins get read and write access to the document (with the
   install prompt saying so), or stay limited to points, filters and
   assets?
4. Node groups as files of their own?
5. Any place to share assets beyond files (Gumroad, a gallery), or files
   only for now?

## 6. Built so far (2026-12-03)

The owner chose presets and templates first. In `dudel_core::library`:

- `PaperPreset`, `MaterialPreset`, `CanvasTemplate` (size, DPI and a
  `Setup`: paper, drying, starting layers with a name, material and optional
  solid fill) and `Library`, the artist's own, kept in the settings
  (`Preferences::presets`) and shared by every tab.
- Dudel's own (`built_in_papers`, `built_in_materials`,
  `built_in_templates`) are the same types, listed first everywhere.
- A preset file (`.dudelpresets`): JSON with `format` and `version`, unknown
  fields refused, 1 MiB at most, 64 of each kind, read all or nothing.

In the app (`src/presets.rs`): Save as preset in the Paper and Material
dialogs, presets in the Paper button, New canvas and New material layer,
right-click to delete; Templates in New canvas and Canvas › Save as
template…; File › Import and Export › Presets and templates….

Image papers: `dudel_core::paper_image` turns a picture into a tiling
height map (gray, scaled to 1024 px at most, lighting evened out with a
large wrapped blur, edges crossfaded with a half-offset copy, stretched
between its 1st and 99th percentiles) and `Pattern::Image` paints with it.
`Paper::image` is a `PaperImage`, an interned handle compared by content,
stored as a grayscale PNG in base64, so projects, presets, preset files and
settings carry the picture. In the app: Paper › From a picture…, with Even
out lighting, Hide tile edges, Invert and Size.

Phase 2, texture graphs, is built (2026-12-18): tips, grains and papers
from a graph, kept with the brush or paper, and graph presets in the
library and preset files. See [TEXTURE_GRAPH_PLAN.md](TEXTURE_GRAPH_PLAN.md).

Not yet: the built-ins loaded from embedded files, plugins
adding presets, guides and backgrounds in templates, and an asset registry
with ids and sources.
