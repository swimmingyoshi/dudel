# Dudel

**A pen-first drawing and painting app for Windows, written in Rust.**
Pressure-sensitive brushes with stabilization, wet paint and material layers
that behave like watercolor, pastel and thick paint, liquify, pixel art and
frame-by-frame animation, 3D models to draw from and paint textures for,
layers and masks, selections and transforms, and native project saving with
crash recovery, built for illustrating on a pen display or tablet.

![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue)
![Platform: Windows x64](https://img.shields.io/badge/platform-Windows%20x64-0078d4)
![Linux: experimental](https://img.shields.io/badge/Linux-experimental-lightgrey)
![Rust 1.97.1](https://img.shields.io/badge/rust-1.97.1-orange)

![The Dudel workspace: tool rail, brush options bar, canvas with a symmetry guide, color wheel and layers](docs/images/workspace.png)

**Contents:** [Features](#features) · [Download](#download-and-install) ·
[First steps](#first-steps) · [Pen tablets](#pen-tablets-and-latency) ·
[Documentation](#documentation) · [Limits](#current-limits) ·
[Build from source](#build-from-source) · [Contributing](#reporting-problems-and-contributing) ·
[License](#license)

## Features

**Drawing**
- Pencil, Pen, Brush and Airbrush tools, each with its own presets, size and settings.
- Pen pressure for size and opacity, editable pressure curves and brush dynamics.
- Stabilizer with two follow modes: **Smooth** eases toward the pen, **Rope**
  trails it on a string for steady curves and straight runs.
- **Clean shapes:** hold the pen still at the end of a stroke and it snaps to a
  line, circle, rectangle or triangle, or drag lines, rectangles, ellipses and
  polylines with your brush.
- Custom image tips, paper grain, scatter and tapers; an editable brush library
  and **Brush Studio** with a test pad. Brushes are shared as `.dudelbrush` files,
  and Photoshop `.abr` brushes can be imported.
- **Brush graphs:** wire pen pressure, speed, tilt and randomness through curves
  and math nodes into a brush's size, flow, color, rotation, scatter, water and
  thickness, with templates, groups and formulas.
- **Texture graphs:** build repeating brush tips, grains and papers from noise,
  cells, stripes, weave and other nodes.
- **Clone** and **Healing** brushes for retouching, on the layer itself or on an
  empty layer of their own.
- Fill with gap-friendly *Fill to edges*, **gradients** (built in, your own, or
  imported from Photoshop and GIMP), Lasso fill/erase, color
  picker, symmetry (mirror and radial), rulers and guides with stroke snapping.

**Painting**
- **Wet, Smudge, Blur and Liquify** brush modes: wet strokes blend into paint
  that is still wet and keep spreading; paint dries over time, after a set
  number of strokes, or only when you ask, and clear water re-wets dried
  paint. Watercolor washes **glaze** over dried paint. **Liquify** pushes, twirls, pinches and swells the
  pixels under the brush.
- A **color sphere** beside the color wheel: the current color on a lit ball,
  to pick shades from the highlight to the core shadow.
- A **paper** for the canvas (hot-pressed, cold-pressed, rough, canvas, washi,
  pastel paper, your own, or one made from any picture) that breaks light
  strokes into grain.
- **Presets and templates:** keep your own papers and materials, start a canvas
  from a template (Watercolor sheet, Ink and wash, Oil study, Pastel drawing or
  your own), and share them in one `.dudelpresets` file.
- **Material layers:** Watercolor (washes dry with darker rims and bloom), Dry
  media (every brush catches on the paper's tooth) and Thick paint (paint
  stands up with bristle streaks under a light you place, and a palette knife
  moves it).
- On watercolor and thick paint, colors **mix like paint**: blue and yellow
  make green.

**3D models**
- Open a **GLB or OBJ** model to turn, light and draw from, or keep a
  perspective ruler matched to it.
- **3D layers** keep their model inside the project: turn, move and relight it
  on the canvas with the Pointer at any time.
- **Paint on the model:** the canvas is the model's texture, and the brush tip
  lies on the surface under the pen; strokes follow it across seams. The UV
  layout can be shown and arranged on the canvas. Each part of a model can
  paint from its own layer folder: pick it in the list or click it on the model.

**Comics and line art**
- **Speech balloons** that grow with their text: speech, thought, shout and
  caption, with a tail you drag and curve on the canvas.
- **Comic panels** laid out in a small preview of the page, with margins, gutters
  and borders.
- **Flats in one click:** every area the line art closes off gets its own color on
  a layer under the lines.

**Pixel art and animation**
- A **pixel pencil** with pixel-perfect lines, a pixel grid, small-canvas presets,
  wrap-around painting for seamless tiles, palette limits and sharp scaled export.
- **Frame-by-frame animation** with layers as frames: timeline, holds, onion skin,
  playback, and GIF, PNG, sprite sheet or MP4 export.
- **Aseprite** sprites open with their layers and frames, and export back.

**Layers and editing**
- Raster layers, **vector layers**, folders, clipping, blend modes and nondestructive **layer masks**.
- Vector lines stay editable: pick them, then move, reshape, scale, rotate, smooth
  or recolor them. Fill can run under line art to the line centres.
- Editable **layer effects** (shadows, glows, strokes, overlays, bevel) and
  **adjustment layers** (levels, curves, hue/saturation and more, from PSD).
- Selections (rectangle, lasso, polygon, magic wand, or painted with any brush
  in **quick mask**) and free transform with
  scale/rotate, distort, perspective and mesh, plus *mirror pair* edits for
  symmetric features such as eyes.
- Adjustments and filters (Gaussian blur, sharpen, noise, curves and the rest)
  with live previews, including Rhai and WebAssembly extensions; API 2
  plugins contribute brush presets, tool presets, commands and panels.
- **Editable text** typed on the canvas: installed fonts with kerning, vertical
  and right-to-left text, styles for selected words and *fit text to box*.
- A **pen quick menu**: the side button opens a ring of favorite brushes, recent
  colors and your chosen commands under the tip; **Settings > Pen & tablet**
  sets what the side button does and what the menu holds.
- **Optional helpers:** Value check and Squint, Focus mode, a Mixing palette,
  a History scrubber, a pressure curve fitted to your strokes, and projects
  that reopen where you left them. Each can be turned off.
- **Command search** (`Ctrl+K`), custom keyboard shortcuts and named
  **workspaces** for your panel arrangements.
- Four **workspace styles** (Classic, and Slate, Float and Atelier as a preview);
  the new ones have palettes you can dock, float and close.

**Your work stays safe**
- Editable `.dudel` projects with atomic saves, cancelable background saves and
  recovery copies; undo/redo throughout.
- Tabs for several projects, a separate preview window, reference images and
  boards that never become part of the artwork.
- Per-canvas **timelapse** recording that plays back in the app and exports as GIF, MP4
  or PNG frames, with your recent recordings to view or continue; portable UI themes.
- **What's new** after each update, and updates from inside the app.
- PNG import/export; one **Export image** window for PNG, JPEG, lossless WebP,
  BMP and GIF with a preview and *Export again*; layered PSD export and SVG export
  of vector lines; [CSP and PSD import](docs/FORMAT_SUPPORT.md) with editable layers
  (PSD shapes, gradient fills, layer effects and adjustment layers included) and
  clearly identified flattened fallbacks.

| | |
|---|---|
| ![Brush settings with the Rope stabilizer, its Distance and follow mode](docs/images/brush-settings-rope.png) | ![Brush Studio in its own tab, editing a brush's stabilizer above the test pad](docs/images/brush-studio.png) |
| **Brush settings**: mode, size, opacity, stabilizer and Rope distance in the tool panel | **Brush Studio**: every brush setting with a live preview and test pad |
| ![A brush graph wiring pressure and speed through a curve into size and flow](docs/images/brush-graph.png) | ![Watercolor, dry media and thick paint strokes on a paper, with the Layer material dialog](docs/images/material-layers.png) |
| **Brush graphs**: nodes show their values for the pen input you set | **Material layers**: watercolor, dry media and thick paint on a paper |
| ![A layer mask fading half of the artwork, with the mask thumbnail in the layer row](docs/images/layer-mask.png) | ![Free transform with scale, rotate, distort, perspective and mesh options](docs/images/free-transform.png) |
| **Layer masks**: paint, fill, lasso and transform masks without touching pixels | **Free transform**: numeric fields, flips, quality and mirror-pair editing |
| ![Reference boards grouped in a folder beside the layer list](docs/images/reference-boards.png) | ![The timelapse window with playback, speed and length, and export](docs/images/timelapse.png) |
| **References**: organize study images into boards; they never print or export | **Timelapse**: record a canvas and export an MP4, a GIF or its PNG frames |
| ![Pixel art on a small canvas with the pixel grid](docs/images/pixel-art.png) | ![The animation timeline with onion skin](docs/images/animation.png) |
| **Pixel art**: whole-pixel brushes, grid and seamless tiles | **Animation**: layers as frames, with a timeline and onion skin |
| ![The 3D model window in Paint mode, the brush tip lying on a ball that wears the canvas as its texture, with the UV layout over the canvas](docs/images/3d-model.png) | ![A checkerboard pushed, twirled, pinched and swelled with the Liquify brush](docs/images/liquify.png) |
| **3D models**: draw from a model and see the canvas on it as you paint | **Liquify**: push, twirl, pinch and swell with a brush |
| ![A checkered ball on a 3D layer, with the Pointer's 3D layer panel: view, shading, colors, light and field of view](docs/images/3d-layer.png) | ![New canvas with templates, size presets, your presets, recent sizes and a paper row with a stroke preview](docs/images/new-canvas.png) |
| **3D layers**: the model stays in the project; turn and relight it with the Pointer | **New canvas**: templates, sizes and paper in one place |
| ![Speech, thought, shout, caption and rounded balloons behind their text](docs/images/speech-balloons.png) | ![A page divided into five comic panels of different sizes over a drawing](docs/images/comic-panels.png) |
| **Speech balloons**: part of the text, with a tail you can point and curve | **Comic panels**: borders and gutters on a layer over your art |
| ![A line drawing of a face with a separate color in every closed area](docs/images/flats.png) | ![Quick mask, with everything outside the selection tinted red](docs/images/quick-mask.png) |
| **Flats**: a color for every closed area, under the lines | **Quick mask**: paint what is selected; red is not |

## Download and install

Dudel runs straight from its folder, and can install itself if you want it in
the Start menu.

Dudel is free. On Gumroad you can enter 0 to download it, or pay what you
want to support its development.

1. Download `dudel-<version>-windows-x64.zip` from the
   [Releases page](https://github.com/swimmingyoshi/dudel/releases) or from
   [Gumroad](https://swimmingyoshi.gumroad.com/l/dudel). Both carry the same
   files. Optionally compare the ZIP's SHA-256 with the `.sha256` file on the
   Releases page.
2. Extract the **whole** ZIP anywhere (even a USB stick). Running `dudel.exe`
   from inside the ZIP only runs a temporary copy.
3. Run `dudel.exe`. Builds are not code-signed yet, so Windows SmartScreen may say
   "Windows protected your PC": choose **More info > Run anyway**.
4. Optional: choose **Install on this PC** in the welcome window or the Help
   menu. Dudel copies itself to your programs folder, adds Start menu and
   desktop shortcuts, opens `.dudel` projects when you double-click them and
   shows their previews in File Explorer. It needs no administrator rights.
   Skip this step to keep Dudel portable.

**Updating:** **Help > Check for updates** asks GitHub whether a newer release
exists. On Windows it then downloads the release, checks it against its
published checksum and replaces the copy you are running, installed or
portable; on Linux it links to the download. Dudel connects to the internet
only when you ask for this check. Versions up to 0.4.0 are updated by
downloading the new ZIP.

The Visual C++ runtime is built in; nothing else needs installing. Keep
`dudel_thumbnails.dll` beside `dudel.exe` for optional `.dudel` thumbnails in File
Explorer. Artwork goes to `Documents\Dudel`; settings stay in
`%APPDATA%\Dudel — Drawing Studio`, recovery snapshots in `%LOCALAPPDATA%\Dudel`. To remove a portable copy, delete its folder; remove
an installed copy from **Windows Settings > Apps**. Your projects stay.

Each release also publishes a matching **source ZIP** with vendored dependencies
and build instructions.

**Linux (experimental):** download `dudel-<version>-linux-x64.tar.gz`, extract it
and run `./dudel`. Pen pressure needs a Wayland session.

**Tested on** Windows 11 x64 (desktop RTX 3060 and an Intel UHD laptop) with an
XP-Pen Artist 12. Minimum Windows, RAM and GPU requirements have not been
established yet; see [tested systems](RELEASE_NOTES.md#tested-systems).

## First steps

**File > New canvas** opens presets (Sketch, Square, 4K and more), pixel dimensions
and DPI (300 by default). **Canvas > Canvas size** changes DPI on an existing
project and shows its print size. Changing DPI leaves pixel dimensions and artwork
unchanged. Resolution is saved in projects and PNG exports; older projects without
resolution metadata use 72 DPI.

Then:

| Action | Shortcut |
|---|---|
| Paint tools (tap again to cycle Pencil / Pen / Brush / Airbrush) | **B** |
| Eraser (hold and release to return to the previous tool) | **E** |
| Brush size smaller / larger | **[** / **]** |
| Swap foreground and background colors | **X** |
| Undo / Redo | **Ctrl+Z** / **Ctrl+Shift+Z** |
| Pan / zoom | Hold **Space** and drag / scroll |
| Fit canvas / actual pixels / flip view | **Ctrl+0** / **Ctrl+1** / **H** |
| Fill, Lasso, Selection, Move, Picker | **G**, **L**, **M**, **V**, **I** |
| New layer / duplicate layer | **Ctrl+Shift+N** / **Ctrl+J** |
| Free transform / deselect / invert selection | **Ctrl+T** / **Ctrl+D** / **Ctrl+Shift+I** |
| Quick mask: paint the selection | **Q** |
| Pointer (move references, guides and rulers) | **O** |
| Save / Save as / Open | **Ctrl+S** / **Ctrl+Shift+S** / **Ctrl+O** |
| Next / previous tab, close tab | **Ctrl+Tab** / **Ctrl+Shift+Tab**, **Ctrl+W** |
| Hide or show the side panels | **Tab** |

**Help > Keyboard shortcuts** lists every binding. The [quick start](docs/QUICK_START.md)
walks through drawing, layers, selections, saving, recovery and export.

## Pen tablets and latency

Enable **Windows Ink** in your tablet driver and pick a pressure-sensitive brush.
**View > Tablet input** shows the pressure and pen data Dudel receives.

**Low latency drawing is on by default.** Dudel shows each frame without waiting
for the display refresh, so ink keeps up with the pen; waiting for vsync with two
queued frames adds roughly 35-50 ms on a 60 Hz screen. If your display shows
brief tearing, untick **Low latency** in **View > Settings > Display > Graphics API and latency...** and
restart; Dudel keeps your choice. The same window chooses OpenGL (default),
DirectX 12 or Vulkan. With the stabilizer at 0 the stroke itself follows the pen
exactly; details are in the [quick start](docs/QUICK_START.md#if-the-line-lags-behind-the-pen).

## Documentation

| I want to... | Read |
|---|---|
| Learn the app step by step | [Quick start](docs/QUICK_START.md) |
| See what changed and what the limits are | [Release notes](RELEASE_NOTES.md) |
| Check which files Dudel opens and saves | [File format support](docs/FORMAT_SUPPORT.md) · [Export options](docs/EXPORT_OPTIONS.md) |
| Use timelapse, themes and references | [Creator features](docs/CREATOR_FEATURES.md) |
| Write or install extensions | [Plugin development](docs/PLUGIN_DEVELOPMENT.md) · [Rhai SDK](plugins/SDK.md) · [WASM SDK](plugins/WASM_SDK.md) |
| Try Dudel and send feedback | [30-minute tester guide](docs/TESTER_GUIDE.md) |
| Build, test or contribute | [Contributing](CONTRIBUTING.md) · [All documentation](docs/README.md) |

## Current limits

- Canvases are up to 16,384 pixels per side and 100 megapixels in total (for
  example 10,000 x 10,000, Clip Studio Paint's limit, or a 800 x 16,384 strip).
  Documents hold up to 1,000 raster layers, 2,000 layer/folder entries and
  folder depth ten, with 2 GiB of stored pixels including masks (only painted
  tiles count).
  Projects using more than 32 layers or the newer blend modes need this
  version or later.
- Native saves use project format v4, v5 when layer masks are used, or v6 when
  layer effects, adjustment layers or fill opacity are used, or v7 for vector
  layers, v8 for text layers; projects with material layers need 0.4.0 or
  later. Newer files need a compatible Dudel (older builds refuse them rather
  than drop that data). Indexed `.didx` storage is experimental.
- CSP/PSD import is bounded to the documented subsets. Unsupported CSP
  files can open their saved preview, often at lower resolution. Unsupported PSD
  layer features use the saved composite when available. Color-managed print
  workflows and universal format compatibility are not supported.
- Paint-like color mixing is an approximation of real pigments and happens on
  watercolor and thick paint layers only.
- Windows x64 is the supported platform; Linux builds are experimental.
- MP4 export needs FFmpeg in 0.6.0 and earlier, and on Linux. Since 0.6.1,
  Windows versions use Windows' own encoder.

See [release notes](RELEASE_NOTES.md#known-limits) for the full list.

## Build from source

Install [Rust](https://rustup.rs) and the Visual Studio C++ build tools with the
Windows SDK. The verified compiler is Rust 1.97.1 (pinned in `rust-toolchain.toml`).

```powershell
cargo build --locked --release --bin dudel
.\target\release\dudel.exe
```

While working on a change, `cargo run --profile fast` builds with the same
optimization but rebuilds in seconds.

**Disk space:** the release build takes about 1.5 GB, and with a development
build and the test suite about 6 GB (measured 2026-11-26). Cargo never removes
old build output itself, so the `target` folder grows over months of updates
to Rust or to the build settings. `cargo clean` frees it at any time; the next
build just takes longer. On Windows, `.\scripts\Clean.ps1` lists only the caches
that rebuild quickly, and `-Apply` removes them.

A build you make is a **development build**: it keeps its own settings, recovery
copies and extensions, apart from an installed Dudel's (it starts with a copy of
them), and cannot install itself. To build an ordinary Dudel for your own use, set
the environment variable `DUDEL_PACKAGED` to `1` first.

Development checks (Python 3.11+ is required for the script's extra checks):

```powershell
.\scripts\Verify.ps1              # formatting, tests, clippy, Python checks
.\scripts\Verify.ps1 -Mode Full   # adds the diagnostic features and release builds
```

The script also enables a pre-push hook that refuses unformatted Rust and
personal paths in tracked files. `.\scripts\Package.ps1` builds the binary and
matching-source ZIPs with checksums and third-party notices; see
[distribution](docs/DISTRIBUTION.md). Linux instructions are in [testing](docs/dev/TESTING.md)
and [the Linux port](docs/dev/LINUX_PORT.md).

## Reporting problems and contributing

Trying Dudel for the first time? The [30-minute test](docs/TESTER_GUIDE.md) says
what to try and how to send feedback.

To report a bug, use **Help > Report a problem…** in the app or open an issue
with the bug-report template. Include the version from **Help > About Dudel**,
your Windows version, graphics and tablet drivers, display scaling and the steps
to reproduce it. If Dudel closed unexpectedly, attach the newest report from
**Help > Problem reports folder**.

Code contributions are welcome; [CONTRIBUTING.md](CONTRIBUTING.md) explains how
the project is organized and which checks to run.

## License

Dudel is **GPL-3.0-only**; see [LICENSE](LICENSE). Official builds may be sold,
and the matching source is always available so you can build it yourself.
Third-party components keep their own licenses; packaged builds include their
notices and identify the corresponding source archive.
