# File format support

Use `.dudel` for editable projects, PNG for sharing flattened artwork and PSD
for taking layers to Photoshop, Live2D and other editors.
This describes the current version. See [release notes](../RELEASE_NOTES.md) for its
changes and [the release decision](release/RELEASE_DECISION.md) for packaged-build evidence.

| Format | Open/import | Save/export | What is retained |
| --- | --- | --- | --- |
| Dudel `.dudel` | Yes, including supported older native readers | Yes | Editable layers, folders, masks and document state supported by this build |
| PNG | Image import | Flattened opaque or transparent export | Pixels and print resolution; no editable layer hierarchy |
| SVG | No | Vector line export | Each line of the shown vector layers as a path: stroked center lines for even widths, outlines for lines shaped by pressure or taper. Raster layers, masks, effects and brush texture are left out |
| Clip Studio Paint `.clip` | Supported raster and vector subsets; optional saved-preview fallback | No | Raster and Gray layers, supported vector strokes, folders, clipping, standard blends, locks, saved animation frame; unsupported layers skipped and listed |
| JPEG, WebP, BMP, GIF images | Drop or paste copied files as raster layers | Flattened export from the [Export image](EXPORT_OPTIONS.md) window: JPEG with a quality setting, lossless WebP, BMP, single-image GIF | Import: static decoded image, scaled down to fit the current canvas; no animation editing. Export: no layers; JPEG and BMP are always opaque |
| Project package `.zip` | Yes | Yes | Exact embedded project plus editable layer/mask PNGs, folder paths, references, preview and manifest |
| Aseprite `.aseprite`, `.ase` | Yes (File > Open, File > Import, or drop the file) | Yes (File > Export > Export Aseprite sprite…) | Layers, groups, visibility, opacity and blend modes; several frames become an animation with one folder per frame and each frame's duration as a hold at one frame rate, rounded where durations do not divide evenly. Linked cels share pixels. Indexed and grayscale sprites become RGB. Tilemap layers become pixels and cel z-index order is kept per frame. Tags (listed in Import details), slices and user data are not kept. Export writes layers, folders, locks and frame timings; layers matching by name and place across frames share one Aseprite layer, and unchanged ones become linked cels. Masks, effects, clipping and adjustment layers are drawn into pixels, missing blend modes get the nearest one, a frame with its own layer order adds extra layers, and ping-pong or play-once playback becomes a tag (which import reads back). Checked against the 20 test sprites in Aseprite's own repository, both ways |
| Photoshop brushes `.abr` | Yes (Library > Import brush…, or drop the file) | No | Each brush's tip, name, size, spacing, angle, roundness and hardness, from Photoshop 6 and older files and from current ones (version 6 and later). From version 6 and later files also size, opacity and flow by pressure and jitter, angle by direction, tilt or rotation, scatter, and color jitter. Tips are scaled to 128 px. Not read: textures, dual brushes, dab count, roundness and flip jitter, fade and wheel controls; the review lists them. Checked against one current-format file, Krita's brush test file, which has no color settings |
| Photoshop gradients `.grd`, GIMP gradients `.ggr`, Krita gradients `.svg` | Yes (Gradient options > Import gradients…, or drop the file) | No | Become your own gradient swatches. Photoshop files of versions 3 and 5: names, color and opacity stops with midpoints; stops using the editor's foreground or background color become black and white; noise gradients are skipped. GIMP: every segment, with curved, sine, sphere, step and hue-wheel blends cut into short straight pieces. Checked against six of GIMP's own gradients and one version 5 sample file from another project; version 3 not yet checked against a real file. Krita: names, stops and opacity; only gradients are read from an SVG, up to 4 MB, and a drawing must be opened with Import gradients…; not yet checked against a file saved by Krita |
| Theme `.dudeltheme` | Yes | Yes | Workspace theme colors; separate from artwork |
| Presets `.dudelpresets` | Yes (File > Import > Presets and templates) | Yes (File > Export > Presets and templates) | Your paper and material presets, canvas templates, texture graphs and gradients, papers made from pictures included; checked whole on reading. Separate from artwork |
| 3D models (GLB, glTF, OBJ, binary FBX 2011 and later, STL, PLY) | File > Import > 3D model, File > Open, or drop the file | Inside projects that use them | Shapes, colors, the first texture layout and color textures (PNG, JPEG, WebP, BMP, GIF), read only from the model's folder and below it. No bones, poses or animation, and no Draco or meshopt compression. STL and PLY are read with Z up unless you choose Y up in the 3D window, and have no parts. Kept in a project once each, in Dudel's own compact form, for 3D layers and the 3D window. Checked against files exported from Blender 4.2; Maya, 3ds Max and ZBrush files not yet tried |
| Photoshop `.psd`, `.psb` | RGB, grayscale, CMYK and Lab layers at 8, 16 and 32 bits; indexed, bitmap, duotone and multichannel images | 8-bit RGB layered export, as PSD or PSB | Import: layers, groups, artboards, masks, vector shapes, gradient and pattern fills, layer effects and adjustment layers; saved composite for other features. Export: layers, folders, masks, blend modes, opacity, clipping, visibility, locks, adjustment layers, layer effects (editable styles, or drawn as layers for Live2D) and the flattened image |
| Indexed `.didx` | Experimental opt-in | Experimental opt-in | Development format; use ordinary `.dudel` for normal work |

Native saves use v4, v5 when layer masks are present, or v6 when layer effects,
adjustment layers or non-default fill opacity are present, or v7 when vector
layers are present, or v8 when text layers are present, or v9 when 3D models are
kept (3D layers, or the model open in the 3D window). Older readers reject
unsupported headers instead of silently dropping those features on resave.
The supported document envelope is 1-16,384 pixels per side, at most 100,000,000 pixels
in total (Clip Studio Paint's 10,000 x 10,000), 1,000 raster layers, 2,000 total layer/folder
entries and folder depth ten (Photoshop's nesting limit). Stored pixels (painted tiles only)
are capped at 2 GiB, raster and layer masks combined; builds before 2026-10-29 accept at
most 4096 x 4096 and 512 MiB in mask-aware projects. Builds before this change open at most 32 raster layers.
These limits also apply to PNG, CSP and PSD document imports. Builds before
2026-10-22 accept at most 4,194,304 pixels and cannot open larger native projects.

## Print resolution

Projects store a resolution from 1 to 12,000 DPI. New canvases default to 300 DPI;
older native files without this metadata open at 72 DPI. Changing DPI in
**Canvas > Canvas size** changes print size without resampling pixels and supports undo.
Native saves, recovery, indexed saves and project package manifests preserve DPI.
PNG exports write physical pixel density (rounded to whole pixels per metre),
which PNG document import reads back. Dropping an image as a layer keeps the
receiving project's DPI.

Layered CSP imports retain CanvasResolution. Reduced saved-preview imports adjust
DPI proportionally to preserve physical width where the source geometry is readable.
Photoshop PSD/PSB imports read the [ResolutionInfo image resource](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/),
for both layered and flattened imports. Dudel uses one DPI value for both axes;
Photoshop files with unequal horizontal/vertical values use the horizontal value
and get an import note. PNG imports likewise use horizontal density. Missing or
invalid image resolution metadata uses 72 DPI.

## Clip Studio Paint import

Open or drop a `.clip`, or choose File > Import > CSP raster canvas. Successful
imports create an **unsaved copy**. Save as `.dudel`; native saving protects CSP
and PSD source files, including renamed files recognized by their signatures.

| Source feature | Current behavior |
| --- | --- |
| Supported 8-bit RGBA tiles, partial alpha, names and offsets | Editable raster layers |
| Gray expression-color layers | Editable raster layers (gray expanded to RGB) |
| Image material layers (placed pictures) | Editable raster layers: the stored original is resized and placed where CSP shows it (CSP saves only the original). Distorted (non-rectangular) placements are skipped |
| Layer pixels beyond the canvas edge | Kept in CSP; Dudel imports the part on the canvas |
| Canvases set in inches or millimetres | Converted at the canvas resolution (millimetres round to the nearest pixel, as CSP does); other physical units are unsupported |
| Layer masks on raster layers | Imported as editable Dudel layer masks; matches CSP's saved preview exactly on the owner's test file |
| Color proofing or canvas color adjustment that is switched off | Ignored (only switched-on settings change the picture) |
| Ordinary folders, nested folders, clipping | Native hierarchy/compositor |
| Standard blend modes, edit/alpha locks, opacity, visibility | Mapped to native properties |
| Plain paper | Rasterized color layer |
| Timelines | The frame the file was saved on; other frames and keyframed layer changes are not imported |
| Animation folders | Every cel kept as a layer; only the cel shown on the saved frame is visible |
| Editing rulers, guides and light-table overlays | Omitted, listed in Import details |
| Glow dodge, Add (glow), Through (pass-through folders) | Native Color dodge (glow), Add (glow) and Pass through |
| Layer palette color labels | Ignored (a Layers-panel label; it does not change the picture) |
| Vector layers drawn with plain round brushes | Imported as editable vector strokes with a raster display cache (CSP saves strokes, not pixels). Width follows each point's pen pressure and the brush's anti-aliasing level fades light strokes as CSP does. Earlier raster-import comparisons matched the owner's vector previews within one level on average; retaining strokes does not establish broader brush compatibility. Strokes using textured, spray or watercolor brushes skip the layer |
| Screentone (Tone) layers, as made by line-and-tone conversion or the Tone layer effect | Round dots, squares and lines at a set density are drawn as CSP draws them (each matched CSP's saved preview pixel for pixel on the owner's samples: round at 300 dpi, squares and lines at 600 dpi); other dot shapes, densities taken from the layer's colors, and dots under 2 px apart are drawn as black at the tone's dot density. Either way the tone shows through the layer's mask, which imports as an editable Dudel layer mask (Dudel draws no live screentone) |
| Correction layers: Tone Curve (master curve with up to one middle point), Brightness/Contrast (contrast 0 or more), and Hue/Saturation/Luminosity | Imported as editable Dudel adjustment layers with their masks (Hue/Saturation/Luminosity uses CSP's own color model, also available as a Dudel adjustment); matched CSP's saved previews within half a level on the owner's gradient samples. Other settings and correction kinds skip the layer |
| Text layers in one style | Editable Dudel text layers that keep CSP's layout until first edited (text too large for a text layer stays pixels). Drawn by Dudel with the system font they name, at their size and color, using CSP's own layout: wrapping to the text box, left, right or centered lines, vertical text and text turned half a turn (CSP does not save text pixels). On the owner's samples lines land within a pixel of CSP's preview; a right-aligned line in a box shorter than the line sat 3-4 px off. Several styles in one layer, missing fonts, other rotations and unchecked spacing settings skip the layer |
| Balloon, material and effect layers; other correction settings; masks on folders, monochrome | That layer (or folder and its contents) is skipped and named in Import details |
| Layer color settings | Pixels keep their stored colors; noted in Import details |
| Profiles, proofing and color adjustments | Layered conversion rejected |
| Unknown channel layouts, damaged references or more than 1,000 raster layers | Layered conversion rejected |

The Import details window opens by itself only when something was left out or may
look different (a skipped layer, an effect Dudel cannot draw). Background that does
not change the picture (the saved timeline frame, animation cels, drawing aids, how
the file was read) waits behind the **Import details** button in the status bar.

A skipped layer never has its stored pixels misread as ordinary raster art; it
is left out and listed by name. If CSP's selected layer was skipped, the first
imported raster layer is selected instead.

The cel shown on the saved frame comes from the animation folder's track
keyframes (constant interpolation over the track's time base). If they cannot be
read, Dudel uses the cel name the track stores and says so, since that value can
lag behind the saved frame. A cel name that is not inside the folder shows
nothing, as in CSP.

Folders without a mask no longer fail solely because of their folder masking
flag. Standard blend identifiers and edit/alpha-lock flags are mapped using the
observed file representation and the independent
[clip_to_psd reader](https://github.com/dobrokot/clip_to_psd). Group and blend
rendering uses Dudel's compositor; this is not a promise of CSP rendering parity.

If layered import fails, **CSP import options** offers **Open saved preview**.
This explicitly imports one flattened saved image at its actual pixel dimensions;
it never silently upscales it to claim original resolution. Many CSP previews
are only 1000 × 1000 even for larger canvases. Animation previews represent one
saved frame. To retain full resolution when layered conversion is unavailable,
export PNG from CSP and keep the original `.clip` for editing.

## Photoshop import

Open/drop `.psd` or `.psb` (Photoshop's large document format) or use File > Import >
Photoshop document. The bounded reader
implements PSD and PSB, with raw/PackBits/ZIP and ZIP prediction. Supported
raster layers retain offsets, alpha, opacity, visibility, clipping, blends (including
Dissolve, and Linear/Color dodge saved with Transparency Shapes off as their glow
forms), locks, isolated and pass-through groups, and simple raster masks. Plain RGB
solid fills become raster layers. Text and smart-object layers import as the pixels
Photoshop stored for them (named in Import details); fill opacity applies except on the
dodge/burn family, where it behaves differently. Grayscale documents expand to RGB.
Vector shapes with solid fills are drawn from their paths (Photoshop marks their stored
pixels as not matching what it draws): all four path operations, even-odd and non-zero
winding, and solid strokes inside, centred or outside the combined outline. Vector
masks on ordinary layers and folders become layer masks. Strokes use round joins
(Photoshop's miter corners differ slightly) and stroke anti-aliasing is approximate.
Gradient fill layers and gradient-filled shapes are drawn too (linear, radial, angle,
reflected and diamond; angle, scale, offset, reverse, align with layer; color and
opacity stops with midpoints); the ramp runs edge to edge along the line through the
box's center at the gradient's angle, as Photoshop's does. Pattern fill layers draw the
file's pattern from the layer's corner. Stops blend linearly, where Photoshop smooths them, so
gradients can differ by up to about 16 levels. Noise gradients, stops using the
editor's foreground/background colors, dashed strokes and other
unsupported descriptors use the saved composite with an explicit Import details report.
Layer and vector masks keep their density and feather (a Gaussian blur of the feather
radius); when a layer has both, the user mask Photoshop stores separately is used. They are not silently approximated as editable layers.

Layer effects (layer styles) on ordinary layers import as Dudel layer effects, so they
stay editable (fx in the layer properties), including their fill opacity. Supported
folder effects also remain editable when folder fill is 100%. Effects that follow
a separate shape/fill outline, and folder effects with reduced fill, become separate
layers instead, as Photoshop's Layer > Layer Style > Create Layers does. Either
way they are drawn the same: drop shadows and outer glows under their layer, color and
gradient overlays, inner shadows, inner glows and inside strokes clipped to it, and
strokes (outside, inside or centred; color, gradient or pattern fill) where Photoshop draws
them; bevel and emboss (inner, outer, emboss and pillow; smooth or chisel) becomes a
highlight and a shadow layer lit from the effect's angle and altitude. Effects on
folders follow the folder's composited contents: their outer effects go under the
contents and inner ones clip to the folder. Separate effect layers are named after
their layer ("Layer's Drop Shadow") and no longer follow edits to it. Several effects of one kind, the light angle (global or own),
knockout and fill opacity are respected; shape and fill layers' effects follow the
shape's outline. Shadows and glows use a Gaussian blur fitted to Photoshop's output
(Photoshop does not document its blur), within about 5 levels on average in the test
files; bevels are approximate (about 3 to 18 levels). Satin, pattern overlays and
pattern strokes are supported. Stroke emboss and noise gradients are skipped and
named in Import details; contours other than linear, bevel textures and effect noise are drawn
without and noted.
Adjustment layers import as Dudel adjustment layers, which recolor everything below them
(or only their clipping base when clipped; inside a pass-through folder they reach
below it, inside an isolated folder only its contents), faded by their opacity and
mask: invert, posterize, threshold, levels, curves, brightness/contrast (current and
legacy), exposure, hue/saturation (including colorize and hue ranges) and gradient
maps. The curve shapes follow Photoshop as measured by the MIT-licensed psd-tools
project; in its adjustment test files invert, threshold, posterize, curves, levels,
exposure and gradient maps match within a few levels, brightness/contrast within
about 13, and hue/saturation within a few levels except where several hue ranges
change saturation together. Color balance, vibrance, black & white, photo filter
(RGB, Lab or XYZ colors), channel mixer and selective color import too, but no
reference implementation measures them, so they are Dudel's own approximations: the
psd-tools single-layer files and the ag-psd adjustment stack match, while strong
settings can differ from Photoshop. Color lookup (3D LUT) layers import with the
table stored in the file: a device link or abstract profile, or `.cube`, `.3dl` or
`.look` text. In psd-tools' three color lookup files every pixel is within one level
of Photoshop's saved image. Tables over 65 entries a side are resampled; 1D and
damaged tables, lookup layers with no table chosen, and the color-only
kinds on grayscale documents, are left out and named in Import details. Imported adjustment layers are ordinary Dudel adjustment layers:
their settings open in the Adjustment window. Hue/saturation color ranges and
gradient-map middle stops are editable; Levels includes a histogram. The Layer
menu also exposes adjustment creation and editing.
Document-wide blocks after the layer list (patterns, text engine data, linked files)
no longer block layered import; files with only a background open as one layer.

Photoshop saves a transparent document's flattened image blended with white. Dudel
detects this (no semi-transparent pixel can be darker than its white share) and
removes it, so flattened imports keep their true edge colors; plain-color images from
other writers are left as they are.

Writers disagree on layer order: Photoshop lists the bottom layer first, others the
top. Group markers only nest one way, so grouped files decide it themselves. For flat
files Dudel renders a sample grid both ways and keeps the order matching the file's
saved image, saying so in Import details when it reads a file top first. A 146-layer
4096 x 2249 rig PSD written top first imported with every pixel within one level of
its saved image.

Public Photoshop-saved test files from the MIT-licensed
[ag-psd](https://github.com/Agamnentzar/ag-psd) and
[psd-tools](https://github.com/psd-tools/psd-tools) projects were checked (not
distributed). ag-psd: 70 of 89 files (PSD and PSB) import with layers and 6 are
background-only; psd-tools, which concentrates on edge features: 223 of 316 with layers
and 11 background-only (counted 2026-10-30). Layered imports match the
saved image except anti-aliased text edges (Photoshop renders text slightly differently
for the flattened image), a writer that flattened onto white without a background layer,
and two small pass-through/fill cases. The rest fall back to the flattened image.
Counted again 2026-11-02 after 32-bit, color mode, artboard and pattern fill support:
83 of 89 ag-psd files and 273 of 316 psd-tools files open without falling back
(PSD and PSB). A layer with
knockout imports with its layers when the knockout changes nothing (Normal mode, 100%
fill, no effects). Most remaining fallbacks are knockout that shows through, CMYK files with
adjustment layers, noise gradients, Blend If and dashed strokes.

Artboards become folders: a mask shows only the artboard's area and a layer named
after it holds its background color (none when transparent).

16-bit RGB and grayscale files import their layers (Photoshop keeps them in the Lr16
block), converted to 8-bit channels; the saved composite is converted the same way. Extra
alpha channels are not mistaken for transparency; merged transparency uses the
PSD layer-count marker. Embedded profiles are reported but not converted.
PSB files read the same way as PSD. CMYK files (8 and 16 bit) open in RGB: colors go
through the file's embedded CMYK profile as Photoshop displays them (within about 2 levels
of Photoshop's own preview on the test files), or through the plain ink formula with a note
when there is none. Layers then blend in RGB, so soft overlapping edges can differ a little;
CMYK files with adjustment layers use the saved composite (Photoshop applies them to the
CMYK channels). 32-bit files import their layers (from the Lr32 block): linear-light
samples and setting colors are encoded as sRGB and clipped at white, and since
Photoshop blends 32-bit layers in linear light, soft edges and blend modes can differ.
Lab files convert to sRGB, indexed files go through their color table (with the
transparent entry), bitmap files expand to black and white, duotone files show their
gray channel without the inks, and multichannel files show their channels as cyan,
magenta, yellow and black inks, each with a note where colors are approximate.
Files are capped at 2 GB (the PSD limit; larger PSB files are refused) and decoded layer payload shares the 2 GiB
document budget. A PSD without
a usable compatibility composite cannot fall back when layer conversion fails;
save it with Maximize Compatibility enabled in the source editor.

The reader follows [Adobe's PSD specification](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/).
Failed, canceled and stale background loads preserve current artwork.

### Photoshop export

Native vector layers export their rendered pixels; PSD export does not preserve
Dudel's stroke recordings. Keep a `.dudel` project for editable native strokes.

**File > Export > Export Photoshop document** writes an 8-bit RGB PSD, or a PSB
(Photoshop's large document format) when you choose that type or type a `.psb`
filename, with every
layer and folder bottom first, as Photoshop does: names (Unicode), blend modes,
opacity, clipping, visibility, transparency and pixel locks, open or closed
folders (pass-through included), and layer masks (disabled ones stay disabled).
Each layer stores only its painted area, RLE-compressed, with color kept under
transparent pixels. Color dodge (glow) and Add (glow) are written as Photoshop's
Color Dodge and Linear Dodge with Transparency Shapes off, which blend the same
way. Layer effects are written as Photoshop layer styles, editable there: drop
and inner shadows, outer and inner glows, strokes (color or gradient), color
and gradient overlays, satin, pattern overlays and pattern strokes, and bevel and
emboss, with the keys Photoshop writes.
Photoshop draws them with its own engine, so they can look slightly different
from Dudel's drawing. A layer whose effects Photoshop cannot show (an effect in
a glow blend mode, a glow or shadow painted with a gradient, or two glows or
bevels of one kind) has its effects written as the layers they draw instead,
like Photoshop's Create Layers, and the status line names it. **File > Export >
Export PSD for Live2D** draws every layer's effects that way, for
apps that ignore layer styles, such as Live2D Cubism.
When reduced fill and inside effects are drawn as pixels, they are combined with
their owning layer and mask so the soft edge is applied once. The export report
names these layers. Editable-style export retains the original fill and mask when
Photoshop can represent the styles.
Adjustment layers are written as Photoshop's own, editable there: levels,
curves, brightness/contrast, exposure, hue/saturation, gradient map, color
balance, vibrance, black & white, photo filter, channel mixer, selective color,
invert, posterize and threshold, laid out as Photoshop writes them. Settings
Photoshop stores as whole numbers are rounded (CSP's brightness 29.8 becomes
30). Clip Studio Paint's two kinds have no exact Photoshop form, and the status
line names them: tone curves become Photoshop curves through nine points of the
CSP curve (within 1-2 levels), and Hue/Saturation/Luminosity becomes
Hue/Saturation with the same values. Hue and darkening match within a level,
but CSP works in HSV, where lightening also drains saturation, and Photoshop in
HSL; no Photoshop adjustment or combination of them works in HSV, so
saturation changes and lightening can move colors by tens of levels (the
owner's +60/-40/+20 sample: mean 3.7, at most 20 levels). Exposure from a grayscale PSD acts on gray's tone curve in Dudel but on
sRGB's in the RGB export. The flattened image is stored blended against white,
as Photoshop stores it. The file's resolution is the project's DPI. Opacity is stored in
1/255 steps, so a CSP layer at 66% comes back at 168/255; low-opacity Hard Mix
layers can change visibly from that alone. Export never replaces a file that is
not already a PSD.

Live2D Cubism Editor 5.2 opens these exports. It is stricter than Photoshop
about three things, checked by the owner on 2026-10-31 with test copies that
each changed one thing: it does not load a PSD without a resolution record
(ResolutionInfo), it cannot read ZIP-compressed layers (uncompressed or RLE
layers load), and it assumes layers are stored bottom first, so files written
top first load with the stacking reversed. Dudel's export always writes the
resolution, RLE and bottom-first order, and its import reads either order, so
opening such a PSD in Dudel and exporting it again gives a file Cubism loads.
The owner also opened exports in Affinity and Photopea.

## Verification scope

Regression tests cover container/tile validation, PSD raw/RLE/ZIP decoding,
layer offsets/order/alpha/masks, truncated streams, cancellation, source protection
and background publication. `--verify-import INPUT [NEW_REPORT.json]` exercises
the same editable import path without opening the editor;
`--verify-clip-preview INPUT [NEW_REPORT.json]` validates the explicit preview path.
Reports include dimensions, layer counts, notes and per-layer pixel hashes.
For PSD input the report also compares Dudel's rendering of the import with the
file's saved composite (`saved_composite`: exact, differing and mean difference;
layer effects and adjustment layers are included, as they are in exports)
and lists the imported stack (`stack`). With `DUDEL_VERIFY_IMAGES` set, the
rendering, the saved image and each layer are also written as PNGs next to the report.
`--roundtrip-psd INPUT OUTPUT.psd [NEW_REPORT.json]` exports a PSD, PSB, CSP or
Dudel file to PSD and opens the result again: it lists any layer whose settings,
pixels, mask or adjustment came back different (`mismatches`; adjustments are
compared by what they do to sample colors), and compares the reopened
render and the saved flattened image with the original (`reopened`,
`saved_composite`; `reopened_with_written_opacity` allows for opacity steps).
On 2026-10-31 a 146-layer VTuber model, a private 30-file CSP corpus and the 366
public Photoshop-saved files (ag-psd and psd-tools, MIT) that Dudel imports came
back with no mismatches and an exact flattened image. With adjustment layers
written, renders were exact apart from opacity steps (at most 2 levels, and
Dissolve pixels that flip with them), except one grayscale-exposure sample;
CSP correction-layer samples came back within 1 level, except
Hue/Saturation/Luminosity (up to 20, mean 3.7). With effects written as
layer styles (the default; `--roundtrip-psd-effect-layers` checks the Live2D
form), every public file with effects reopened with the same effects and an
exact render, and psd-tools read every style back. The independent
psd-tools reader opened every exported file, and its own render of the layers
matched the flattened image to within 2 levels, except where it differs from
Photoshop (glow modes).

A PSD converted from a 2000 × 2000 CSP sample with two folders and Subtract
layers imported with all 15 entries; 89% of pixels matched exactly, with a mean
channel difference of 1.2, and the differences lie along anti-aliased line art.

A local 30-file CSP corpus was checked during this change: 29 layered imports
succeeded (up from 9) and all 30 saved previews decoded. The remaining file has
more raster layers than Dudel allows. Nine layers were skipped across the corpus
(4 vector, 1 text, 4 unsupported layer types or blend modes). Downscaled renders
of animation, Gray-layer and skipped-layer samples were compared by eye with
CSP's saved previews and showed the same frame. Source hashes stayed unchanged.
These private samples are not distributed. Unknown formats and full application
rendering parity remain outside this verification claim.

## Image layers and reference boards

File > Import > PNG as canvas creates a document from PNG pixels. Dropping a PNG,
JPEG, WebP, BMP or GIF, or pasting image files copied from a file manager, instead
adds raster layers to the current project. Incoming layer images are bounded to
16,384 pixels per side and 67,108,864 pixels total; larger-than-canvas images are scaled
down to fit. This exchange path is distinct from the supported document envelope.
GIF is decoded as a static image here. Timelapse export writes a separate GIF;
Dudel does not reopen that file as an editable animation timeline.

Reference boards accept added PNG files, up to twelve images per board and eight
boards per project. New imports are reduced to a 1536-pixel longest edge and share
a 128 MiB RGBA import budget. Placements, folder membership and order are saved
with the project. REFS1 preserves legacy single-image above/below placements;
REFS2 marks multi-image or explicitly ordered boards. Older readers reject REFS2
instead of silently dropping its placement data. References do not enter normal
artwork exports or timelapse.

## Portable project packages

File > Export > Export project package writes a ZIP with project.dudel, manifest.json, a
flattened preview, reference images, and layer/mask PNGs in directories matching
the layer folders. Import validates and stages a new project in the configured
Projects folder and never replaces an existing project.

Keep project.dudel for an exact native restore. Removing that entry selects
reconstruction from edited layer PNGs and manifest metadata. Version 2 manifests
retain masks (including enabled/link state), layer locks, folder collapse, guides
and reference-board metadata/placements. Keep PNG canvas dimensions and paths.
This route does not recreate native data absent from that manifest, such as the
active selection. Older manifests without reference placement metadata require
their embedded project to preserve references. This is an interchange ZIP,
not a general archive extractor.
