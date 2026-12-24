# Dudel release notes

Windows x64 is the supported platform; Linux builds are experimental. Each
release is a portable ZIP: extract it and run `dudel.exe` (see the
[README](README.md#download-and-install)).

## 0.8.5 (2026-12-24)

Cleaner shapes, a painted selection, retouching brushes, flats in one click,
speech balloons and comic panels, and files from Photoshop, GIMP and Aseprite.
Projects saved here still open in 0.8.0.

### Highlights

- **Clean shapes:** hold the pen still at the end of a stroke and it snaps to
  the line, circle, rectangle or triangle it looks like, or drag shapes out
  with your brush from the new **Shape** button.
- **Comics:** speech balloons that grow with their text, and comic panels laid
  out in a small preview of the page.
- **Flats in one click:** every area your line art closes off gets its own
  color on a layer under the lines.
- **Clone and Healing brushes** copy paint or texture from one part of the
  artwork to another.
- **Quick mask** (Q): paint a selection with any brush.
- **Bring your files:** Photoshop brushes and gradients, GIMP gradients, and
  Aseprite sprites, which can be exported too.
- **Textures from a graph:** build brush tips, grains and papers from nodes.

### Drawing and selecting

- **Hold to snap:** keep holding after the snap and move the pen to turn and
  size the shape. **Settings > Drawing** turns it off or changes how long to
  hold.
- **Shape** in the top bar draws lines, rectangles, ellipses and polylines with
  the Brush or the Eraser. **Shift** makes squares and circles and keeps lines
  to 15° steps. Each shape is one undo step.
- **Quick mask** turns what isn't selected red. Brushes select, the eraser
  deselects, and soft brushes make soft edges. Press **Q** again to finish.
- **Composition guide** (View menu): rule of thirds, golden ratio, golden
  spiral, diagonals or center lines over the canvas. Exports never show it.
- **Touch on the canvas:** pan, pinch, turn, and tap with two or three fingers
  to undo and redo. Fingers no longer paint unless you choose **Paint with one
  finger** in **Settings > Pen & tablet**. These gestures have been checked only
  with simulated touches; if you have a touch screen, please tell us how they
  behave.

### Comics and flats

- **Speech balloons:** Speech, Rounded box, Thought, Shout and Caption, with
  their own padding, fill and edge. While the text is open, drag the tail's tip
  to point it, or its middle to curve it. The options are in the Text tool's
  **Tool property** panel.
- **Comic panels:** **Layer > New comic panels…** sets the rows, the panels in
  each, the margin, gutters and border. Drag a gap in the preview to make
  panels wider, narrower, taller or shorter.
- **Make flats from line art** (Layer menu) colors under the lines without a
  seam and leaves the background empty. With a selection, only what it covers
  gets flats. **Make flats from visible layers** reads lines spread over several
  layers, panel borders included.

### Brushes, textures and color

- **Clone** copies paint from where you **Alt+click**. **Heal** brings only the
  texture and matches the color and light of where you paint, shading across
  the brush included. With **All layers** on, both copy from everything you see,
  so a repair can go on an empty layer of its own.
- **From a graph…** beside a brush's tip and grain and in the Paper dialog
  makes a repeating texture from noise, cells, stripes, weave and more. The
  brush or paper keeps its graph for later changes.
- **Gradients:** 14 built-in gradients, and your own kept beside them and in
  preset files.
- **Recent colors** sit in a row under the current color.
- **Picker:** take the color of the current layer alone, or the average of 3×3
  or 5×5 pixels. It also picks from reference images.

### Files

- **Photoshop brushes** (`.abr`) come in with their tip, name, size, spacing,
  angle, roundness and hardness. Dynamics, textures and dual brushes don't.
- **Gradients** from Photoshop (`.grd`) and GIMP (`.ggr`).
- **Aseprite** (`.aseprite`, `.ase`): sprites open with their layers, folders
  and frames, and pictures and animations export back.
- The **References** window opens JPEG, WebP, BMP and GIF images as well as PNG.

### Timeline, layout and help

- Drag a frame's cell to move the frame, or right-click it for **Move earlier**
  and **Move later**.
- **Thumbnails** in the timeline's controls sets how large frames show. Medium,
  the new default, is larger than before.
- In short windows, panels pile together as tabs and separate again when there
  is room.
- The main and secondary colors stay in view on the tool rail.
- **Help > Report lag…** records how long strokes take, to attach to a problem
  report. It holds no artwork, and nothing is sent.

### Fixes

- Reference images can be deleted where they are: the trash button, the
  **Delete** key, or the × on one of several images. **Undo** right afterward
  brings them back.

### Limits of this version

- Clone and Heal work on plain layers and masks, not on vector, watercolor, dry
  media or thick paint layers.
- Quick mask and comic panels aren't available in animations.
- Editing text that has a speech balloon in 0.8.0 removes the balloon.
- Preset files that hold gradients or texture graphs need 0.8.5 or later.
- Exported Aseprite sprites were checked by reading them back into Dudel, not
  in Aseprite itself.

## 0.8.0 (2026-12-04)

3D layers that keep their model, painting straight on a 3D model, paint that
dries the way you choose, presets and canvas templates, and a set of
optional helpers for painting. Projects with 3D models use a new file header
that earlier versions refuse rather than open without the models.

### Highlights

- **3D layers:** place a model on a layer that keeps it, and turn, move,
  zoom and light it on the canvas with the Pointer whenever you like, as one
  undo step each time.
- **Paint on the model:** in the 3D window's **Paint** mode the brush tip
  lies on the model's surface under the pen, and strokes follow it across
  seams onto the canvas.
- **Drying and glazing:** wet paint dries over time, after a number of
  strokes, or only when you say so, and watercolor washes glaze over dried
  paint.
- **Presets and templates:** keep your own papers and materials, start a
  canvas from a template such as Watercolor sheet or Oil study, make paper
  from any picture, and share them all in one file.
- **Pen & tablet settings:** choose what the side button does and set up
  the quick menu's commands, brushes and colors.
- **Optional helpers:** Value check and Squint, Focus mode, a Mixing
  palette, a History scrubber, a pressure curve fitted to your strokes, and
  projects that reopen where you left them. Each can be turned off in
  **Settings > Optional features**.

### 3D layers

- **Place as 3D layer** in the 3D model window puts the model on a layer
  that keeps it. With the Pointer, drag on the canvas to turn it, Shift +
  drag to move it and Ctrl + drag to zoom; Space + drag still pans the
  canvas. The Pointer's panel sets its shading, colors (its own or plain
  clay), light, light height and field of view, with **Front**, **Frame**
  and **Reset** views. A quick preview follows the pen and the layer is
  drawn in full when it lifts, off the frame, so the canvas never pauses.
- **Lock view** in the panel keeps the model from moving by accident: drags
  then pan the canvas.
- **Perspective ruler** adds a ruler with the layer's vanishing points, so
  what you draw around the model shares its perspective.
- Brushes, fills and transforms leave a 3D layer alone; **Rasterize** (in
  the panel or the Layer menu) makes it plain pixels to paint on. **Place
  as picture** keeps the old way of placing a model as pixels.
- **Open in 3D window** shows a layer's model and view there, and **Apply
  to selected 3D layer** gives the layer the window's view.
- Projects keep their 3D models inside, once each however many layers use
  them, and remember the model open in the 3D window with its view and
  texture placement.
- Turning keeps up on large canvases and slower computers: while the view
  moves, the model is drawn more coarsely when it has to be, then in full
  when it stops.

### Painting on 3D models

- **Look / Paint** (P) and **Own / Canvas / Clay** on a bar over the
  picture. In Paint, the canvas is on the model and the pen paints it: the
  brush tip's real shape lies on the surface under the pen (narrower where
  the surface turns away, a crossed ring where nothing would be painted),
  and the same tip shows on the canvas at that point. Pressure, tilt and
  the eraser end work as on the canvas.
- A stroke over a seam paints every side it covers, in one undo step.
- The brush keeps its size on screen, or **Texture px** keeps its size in
  canvas pixels for exact work on small textures.
- **Pucks** at the picture's edge turn, move, zoom and light the model with
  a pen alone; Space, Alt or the right button turn it while painting.
- **Layout placement:** where the model's texture lies on the canvas can be
  arranged by dragging on the canvas, turned, mirrored, or set exactly.
- **Alt + click** on the model picks the color seen there; the **Fill** tool
  fills the island clicked; **Bleed edges** carries each island's colors
  past its edges onto a new layer, for game engines.
- **Place shading guide** (optional) puts the shadows the window's light
  casts on a layer to paint light and shade from.
- **Side by side** (the ⋯ menu) shows the canvas and the model as two
  halves. In the palette styles the 3D window, References, Mixing palette
  and History are palettes that dock like the others.
- The 3D window's settings are labelled rows in four folding sections:
  Texture, Parts, Light & camera and Use in drawing.
- Painting with the model in view is several times quicker: only what
  changed on the canvas is brought to the model.

### Paint, paper and presets

- **Drying:** wet paint dries over time, after a set number of strokes (1
  to 20), or only when asked (**Keep wet** and **Dry now**), from **Canvas >
  Drying** or the Paper menu. Several layers can be wet at once.
- **Glazing:** a watercolor wash over dried paint tints it instead of mixing
  in, and thick paint standing resists thinner paint.
- **Paper button** beside a layer's Material switches paper in one click;
  New canvas has a paper row with a stroke preview.
- **Presets:** **Save as preset** in the Paper and Material dialogs keeps
  your own beside Dudel's. Dudel adds material variations (Soft and Blooming
  watercolor, Heavy tooth, Deep impasto, Glossy oil).
- **Templates:** New canvas starts with a Templates row (Watercolor sheet,
  Ink and wash, Oil study, Pastel drawing and your own), each setting size,
  paper, drying and starting layers. **Canvas > Save as template** keeps the
  open canvas's setup without its paint.
- **Paper from a picture:** **Paper > From a picture…** turns a photo, scan
  or texture into a tiling paper surface.
- **File > Import / Export > Presets and templates** shares them in one
  `.dudelpresets` file.
- **Big pixel brushes keep up:** a 300 px pixel pencil, and wet, smudge,
  blur and liquify pixel brushes, now follow a fast pen; a stroke that still
  falls far behind stops where it reached with a message instead of being
  lost.

### Optional helpers

**Settings > Optional features** lists these; each can be turned off.

- **Value check** (Y) shows the canvas in grays to judge light and dark;
  **Squint** (Shift+Y) blurs it to judge the big shapes. Display only.
- **Focus mode** (Ctrl+Shift+F) hides everything but the canvas and a small
  island with the paint and eraser, size, color, undo and redo.
- **Mixing palette** (View menu): mix paint on a pad by the pigment model,
  smudge it, and pick a mixed color.
- **History scrubber** (Ctrl+Shift+H): a slider over every undo step, to
  watch the artwork go back through its making.
- **Pressure curve from your strokes:** the Tablet input window fits a
  curve to how you press, for the current brush or every brush.
- **Resume where you left off:** a saved project reopens at the zoom, view,
  tool and layer it had.
- A dragged layer resting on a closed folder opens it.

### Pen, windows and layout

- **Settings > Pen & tablet:** what the side button does on the canvas
  (quick menu, pick color, undo, eraser, nothing), the eraser end, native
  pen input and the pen test. The quick menu can be set up: one to eight
  commands, brushes from your starred ones or the group in hand, colors
  from recent ones or the palette, and its size.
- **New canvas** is in two columns: sizes, templates and recent sizes on
  the left; a larger preview with Width, Height, DPI, Portrait and
  Landscape on the right.
- **Welcome** lists recent projects as cards with a picture of the artwork;
  a moved or deleted project can be removed.
- **Brush Mode** is a list, with Liquify's warp in a second list beside it.
- **Timeline:** a **Close timeline** button on the strip; in the palette
  styles the timeline is the Timeline palette, which opens with an animated
  project.
- Dragging a layer to the edge of the list scrolls it.
- The window's Minimize, Maximize and Close buttons stay reachable on a
  small window or screen.

### Fixes

- The pen's side button opens menus in panels however long it is held.
- **Save As** of a project with a timelapse starts a branch of the
  recording for the new project; the original keeps its own.
- A copy updated from a version without an icon shows the icon on its
  shortcuts and files.
- Characters the interface font lacks no longer show as boxes.

### Limits of 3D models

- FBX, `.gltf` with separate files, compressed (Draco, meshopt) models,
  poses and animations are not read. Only the first texture layout is used.
- Models are drawn on the processor; very heavy models turn more coarsely.
- A project with 3D models opens only in 0.8.0 and later.

## 0.7.0 (2026-11-27)

3D models to draw from and to paint textures for, Liquify, a Color sphere,
and a window that shows what changed after an update. Projects and file
formats are unchanged from 0.6.2.

### Highlights

- **3D models:** open a GLB or OBJ file to turn, light and draw from, see the
  canvas on it as its texture while you paint, and give each part of the
  model a folder of its own.
- **Liquify:** push, twirl, pinch and swell pixels with a brush.
- **Color sphere:** pick shades of a color from a lit ball.
- **What's new** after every update, an icon, movable dialogs and a clearer
  Timelapse window.

### 3D models

- **3D models:** **View > 3D model** opens a GLB or OBJ file to turn, light and
  draw from. **Place as layer** draws the view on a new layer, and **Draw in
  its perspective** keeps a perspective ruler matched to the view, so lines
  around the model share its vanishing points; turning it off removes the
  ruler.
- **Texture preview:** **Canvas on the model** shows the canvas as the
  model's texture and updates while you paint; **Layout on the canvas** draws
  the model's UV layout over it, in a color you choose. The model sits beside
  its controls when the window is wide enough.
- **Parts:** for a model with several materials, pick a part under
  **Painting**, or click it on the model, to paint it alone: it gets a
  folder of its name in Layers, and what is in that folder paints only that
  part. **Whole model** goes back to the layers that paint every part. While
  one part is painted, the others are dimmed and only its layout is shown.

### Painting

- **Liquify:** a new brush mode beside Smudge and Blur, and a **Liquify**
  brush in the Brush tool. **Push** moves the pixels along with the stroke;
  **Twirl right** and **Twirl left** turn them around the brush (circle over
  a spot to turn it further); **Pinch** and **Swell** make what is under the
  brush smaller or larger. Opacity sets the strength, and a stroke undoes in
  one step.
- **Color sphere:** under the color wheel, the current color on a lit ball.
  Click or drag on it to pick a shade, from the highlight to the core shadow,
  with warm light and cool shadows or plain light.
- **No pale rims on wet paint:** a wet brush carrying paint no longer lifts
  the paint under it, and drying washes no longer thin the paint beneath
  them, so washes over a filled or painted area keep it opaque instead of
  showing the canvas as a white halo. Only nearly clear water lifts paint.

### Windows and timelapse

- **What's new:** the first start after an update lists what changed in every
  version since the one you had, so skipped versions are not missed. **Help >
  What's new** shows it any time, for every version, without a connection.
- **Check for updates** shows the notes of every version you would skip, not
  only the newest, and formats them.
- **An icon:** Dudel's window, shortcuts and `.dudel` files have an icon of
  their own. Windows may show the old one until it refreshes its icon cache.
- **Movable dialogs:** Welcome, Updates, What's new, questions and the other
  small windows can be dragged by their title. They open centered each time.
- **Canvas notices** (a hidden or locked layer, an active selection) float
  over the top of the canvas instead of pushing it down, so the view stays
  still when they come and go.
- **Welcome and first-time setup** have a clearer layout: the icon, quieter
  section headings, shortcuts shown as keys, and numbered setup steps.
- **A clearer Timelapse window:** what is being recorded and the next step
  first, labelled speed and length, MP4 as the main export, and a list of
  your recent recordings, each with a picture of its last frame, to view or
  to continue on the canvas.
- **Timelapses survive recovery:** restoring a recovery backup continues the
  canvas's timelapse instead of starting without it. For a canvas that was
  never saved, this works for recordings made from this version on.
  **Continue on this canvas**, after opening an earlier recording in the
  Timelapse window, picks up any recording of the canvas's size by hand,
  such as one lost in a crash before this version.

### Fixes

- **Minimizing:** minimizing Dudel squeezed the palette columns, which stayed
  squeezed after restoring, and could close Dudel at the next pen stroke. The
  window now keeps its layout while minimized. An arrangement already squeezed
  comes back with **Window > Reset to the … arrangement**.
- **Fewer crashes:** should any part of the window still be laid out at an
  impossible position, Dudel repairs it and writes a problem report instead
  of closing.

### Limits of 3D models

- FBX, `.gltf` with separate files, compressed (Draco, meshopt) models, poses
  and animations are not read. Only the first texture layout is used.
- Painting happens on the canvas, not on the model itself. The model is not
  saved with the project.

### For developers

- A development build can click through an update from a
  local folder before anything is published.

## 0.6.2 (2026-11-23)

A fix for restarting after an update. Projects and file formats are unchanged
from 0.6.1.

- **Restart now** after an update (and after Install on this PC) reopens
  Dudel also when nothing is unsaved. Before, it only closed. The version being replaced does the
  restart, so updating from 0.6.1 or earlier to this one can still need
  opening Dudel again by hand.

## 0.6.1 (2026-11-23)

MP4 export without FFmpeg on Windows, and timelapses that stay with their
project. Projects and file formats are unchanged from 0.6.0.

- **MP4 without FFmpeg:** on Windows, timelapses and animations export to MP4
  with Windows' own encoder; nothing needs installing. FFmpeg is used only
  when Windows cannot encode a video (a very large one, or an N edition
  without Microsoft's Media Feature Pack) and it is installed. Videos under 64
  pixels on a side are enlarged by a whole number. Linux still needs FFmpeg.
- **Timelapses stay with their project:** saving a canvas for the first time
  while starting a new canvas, closing its tab or quitting left its recording
  as "Untitled", and reopening the project started a second one.
- **About Dudel** names the commit the program was built from.

### For developers

- **Building from source:** a build not made by the packaging scripts is a
  development build. It keeps its own settings, recovery copies and
  extensions (starting from a copy of the installed Dudel's) and cannot
  install itself. Set `DUDEL_PACKAGED=1` while building to make an ordinary
  Dudel.

### Limits in 0.6.1

- MP4 files were 1.5 to 1.9 times as large as FFmpeg's in two test
  recordings, at slightly lower measured quality.
- A never-saved canvas brought back by crash recovery starts a new timelapse,
  and recordings split by earlier versions are not rejoined.
- MP4 export has not been tried on an N edition of Windows.

## 0.6.0 (2026-11-23)

Pixel art tools, frame-by-frame animation and three new workspace styles with
movable palettes. Projects from 0.5.0 open unchanged, and Classic stays the
default style.

### Highlights

- **Animation:** layers become frames on a timeline with holds and onion skin;
  export as GIF, PNG frames, a sprite sheet or MP4.
- **Pixel art:** the Pixel pencil, a pixel grid, pixel art canvas sizes,
  wrap-around painting for seamless tiles, and sharp scaled export.
- **Four workspace styles (preview):** Classic, Slate, Float and Atelier, in
  **View > Theme > Style**, with palettes that dock, float and close.
- **Layer > Merge:** merge up, selected or visible, or flatten.
- **First-time setup**, a searchable Settings window, timelapses that follow
  their project, and a lighter pen quick menu.

### Animation

- **Frames are layers:** **Canvas > Animation timeline** turns a project
  into an animation in which each top-level layer or folder is a frame,
  bottom first, as in Procreate's Animation Assist. A folder makes a frame
  of several layers. The layers never change, so older versions open an
  animation as ordinary layers, and turning the timeline off keeps them.
- **Timeline:** play and pause, step between frames, frames per second
  (1 to 60), Loop, Ping-pong or Once, new and duplicated frames, and a hold
  for each frame (how many frame periods it shows for). The bottom and top
  layers can stay under and over every frame as a background and a
  foreground.
- **Onion skin:** faint copies of the frames before (red) and after (green)
  while drawing, with their number and opacity adjustable.
- **Keys:** tap **Space** to play or pause (holding Space still pans);
  **,** and **.** step to the previous and next frame. Both, and New frame,
  can be changed in the shortcut settings.
- **Smooth playback on large canvases:** playing shows each frame as one
  picture rendered at its on-screen size, so a 4K animation plays at full
  speed once its frames are ready (about a second for twelve frames; the
  first loop starts at once and waits for a frame only if it is not ready).
- **Export animation:** an animated GIF (with transparency, holds as
  delays), numbered PNG frames, a sprite sheet in rows of any number of
  columns, or an MP4 video through FFmpeg, scaled up by a whole number for
  pixel art if wanted.

### Pixel art

- **Pixel pencil:** a new built-in preset in the Pencil tool. Any brush can
  paint pixel art with **Pixel art** in its settings: whole pixels with no
  soft edge, a dab on every pixel the stroke crosses, and one-pixel lines
  that drop the doubled pixel at each corner. The eraser erases whole
  pixels too while such a brush is chosen. Existing libraries get the
  preset with **Library > Add built-in brushes**.
- **Pixel grid:** **View > Pixel grid when zoomed in** outlines every pixel
  from 800% zoom.
- **Pixel art canvases:** the New canvas window has a Pixel art row (16 to
  256 px squares and 320 × 180). Creating one turns on the pixel grid, picks
  the Pixel pencil, and sets fill and the magic wand to exact colors and
  free transform to Pixel quality.
- **Seamless tiles:** **View > Wrap around edges** continues strokes that
  cross an edge on the opposite side and shows dimmed copies of the canvas
  around it.
- **Scaled export:** Export image has a **Scale** from 1× to 16× that writes
  each pixel as a sharp square.
- **Limit to palette:** **Filter > Limit to palette** turns every pixel into
  the nearest swatch of the Color panel's palette, optionally making
  half-transparent pixels fully solid or clear.
- **Palette files:** palette import reads Lospec `.hex` lists and GIMP `.gpl`
  palettes.

### First-time setup

- On a new install, Dudel first asks where to keep art (Documents\Dudel or a
  chosen folder), which style and colors to use (shown live behind the
  window), the control size, and offers a pen test and, for a portable copy,
  Install on this PC. It ends in the welcome window. Existing preferences
  skip it; **Help > First-time setup** runs it again.

### Workspace styles (preview)

- **Four styles:** **View > Theme > Style** switches between Classic (the
  interface as before, still the default), **Slate** (a compact dark layout:
  the tool bar at the left edge, brushes and tool property beside it, color
  and layers on the right), **Float** (the canvas fills the window, with tool
  islands, a slider rail and touch-sized controls) and **Atelier** (light
  colors, the tool bar and brush drawer on the left, navigator, color and
  layers on the right, with Draw, Paint and Animate modes). Palette tabs
  are as wide as their names, and the canvas's tab names the layer being
  painted.
  Existing preferences open in Classic.
- **Palettes:** in Slate, Float and Atelier every panel is a palette, as in
  Clip Studio Paint and Photoshop. Drag a tab onto another group to join it,
  onto an edge to split the area, or off to float it inside the window.
  The new **Window** menu opens and closes each palette, and has **Lock
  palettes** (no dragging, closing or floating, for a pen) and **Reset to
  the arrangement**. Each style remembers your changes, and **View >
  Workspaces** saves the style with its arrangement.
- **Colors:** the themes (Dudel Dark, Paper, Graphite and your own) color
  every style; each style also has its own colors. **Settings > Interface**
  changes layout, icons, density, corners and colors one by one.
- **Settings window:** categories down the side, a search over every
  setting, and **Reset this page**.
- **Dialogs fit the window:** New canvas and Canvas size scroll when the
  window is small or the interface is large, and a menu cut off at the
  window's edge shows its scroll bar.

### Layers, timelapse and the pen menu

- **Layer > Merge:** merge up, merge the selected layers (**Ctrl+E** with
  several selected), merge visible, merge visible to a new layer, and flatten.
  Each is one undo step.
- **Sharp pixel art timelapses:** recordings of small canvases preview and
  export enlarged by whole numbers.
- **Timelapse length:** an export can be fitted into one minute, 30 seconds
  or 15 seconds.
- **Recordings follow their project:** a recording takes the saved project's
  name, and reopening a project brings back its latest recording.
- **Lighter pen quick menu:** thin bands around an open middle, so the canvas
  stays in view. Hold the side button, slide onto an item and let go to pick
  it, or tap it.

### Limits in 0.6.0

- Updating from 0.5.0: its update code was run against the published 0.6.0
  and replaced a portable copy correctly. Clicking through the window and
  restarting has not been tried. If it fails, extract the new ZIP and choose
  **Install on this PC**.
- The new workspace styles are a preview: their arrangements may change.
- Using two versions of Dudel on one account shares settings, and an older
  version may drop the settings it does not know. Run one copy at a time.
- MP4 export needs FFmpeg.

## 0.5.0 (2026-11-13)

Dudel can install itself and update itself, and large wet, smudge and thick
paint brushes keep up with the pen. Projects and file formats are unchanged
from 0.4.0.

### Highlights

- **Install on this PC** from the portable copy, and update from inside Dudel
  with **Help > Check for updates**.
- **Large wet, smudge, blur and palette knife brushes** keep up with the pen.
- **One undo** takes back a wet stroke and its drying.
- **Brush graphs** reach water, pigment, thickness, paper texture and
  granulation.

### Installing and updating

- **Install on this PC:** the welcome window and the Help menu offer to install
  the portable copy for your Windows account: Dudel copies itself to your
  programs folder, adds Start menu and desktop shortcuts, opens `.dudel`
  projects when you double-click them, turns on their File Explorer previews
  and appears under **Windows Settings > Apps**, which removes it again. No
  administrator rights are needed, each extra is a checkbox, and the portable
  ZIP keeps working exactly as before.
- **Updates from inside Dudel:** **Help > Check for updates** asks GitHub for a
  newer release and shows what is new. On Windows, **Download and install**
  fetches it, checks it against its published checksum and replaces the copy
  you are running (installed or portable), then offers to restart, asking
  about unsaved work first. If anything fails, the files are left as they
  were. Dudel still never connects to the internet by itself: this check runs
  only when you ask for it. On Linux the check links to the download.
- **Open projects from File Explorer:** `dudel.exe` opens the project files it
  is started with, each in its own tab.

### Painting

- **Large wet brushes keep up with the pen:** large wet, smudge, blur and
  palette knife dabs now use every processor core, as plain paint already
  did, and a wide wet dab does far less work for the same look. A 300 px wet
  brush on a 2048 px canvas now finishes its stroke as you lift the pen;
  before, it fell further and further behind on a long stroke.
- **Thick paint under a big brush:** building the paint's height takes about
  a tenth of the time it did, and a 300 px palette knife no longer trails
  behind the pen.
- **Tips that turn with the stroke start turned:** the Palette knife, Flat
  bristle, Dry gouache and Impasto brushes, and graph brushes that turn the
  same way, no longer begin each stroke with a flat mark before they find
  their direction.
- **No flicker around a large brush:** zoomed out on a large canvas, the area
  around a big brush no longer flickers in square patches while you paint.
- **One undo for a wet stroke:** Undo takes back a wet stroke together with
  the drying that followed it. Before, it took two.
- **Black on watercolor:** pure black painted into another color on
  watercolor and thick paint layers darkens it strongly, as any near-black
  already did. Before, it could seem to vanish.
- **Brush graphs reach the material settings:** new **Water**, **Pigment**,
  **Thickness**, **Paper texture** and **Granulation** outputs set how much
  of each a dab gets: paint that piles up where you press, a brush that gets
  wetter the lighter you touch, granulation that comes and goes.
- **Drying no longer stalls the window:** a drying wash is worked out in the
  background, so panning and zooming stay smooth while a large wash dries.
- **Small fixes:** Brush Studio's section list fits beside the test pad on a
  small window, and Settings opens in the middle of the window.

### Limits in 0.5.0

- 0.4.0 and earlier cannot update themselves, so install this version by
  downloading its ZIP once. Updating has been tested against a published
  package but not yet from one published release to the next; that becomes
  possible with the release after this one.
- Dudel has no icon of its own yet, so shortcuts and `.dudel` files show the
  generic program icon.
- Builds are still unsigned. An update is trusted because it comes from the
  project's GitHub releases over a secure connection and matches the checksum
  published there.
- A 300 px wet brush is still the most expensive brush; very fast strokes
  with it can trail briefly and catch up when the pen slows.

## 0.4.0 (2026-11-12)

Painting essentials: gradients, filters, smudge and blur brushes, a
node-based brush graph with its own Studio tab, and a canvas that behaves
like a material, with paper, wet paint, and watercolor, dry media and thick
paint layers whose colors mix like paint. Projects from 0.3.0 open unchanged;
projects that use material layers need 0.4.0.

### Highlights

- **Gradients and filters:** the Fill tool's Gradient mode, Gaussian blur,
  Sharpen, Add noise, and every adjustment applied directly.
- **Smudge, blur and wet brushes**, with clear water and a palette knife.
- **Paper and material layers:** Watercolor, Dry media and Thick paint, with
  colors that mix like paint.
- **Brush graphs:** wire pen inputs into a brush's settings, in Brush Studio's
  own tab.
- **Named workspaces** and brushes shared as single files.

### All changes

- **Gradients:** the Fill tool has a Gradient mode (tap **G** again). Drag
  across the canvas for a linear, radial, angle, reflected or diamond gradient
  from the main to the secondary color, the main color to transparent, or your
  own stops. Selections and Lock transparency apply, and on a mask a gradient
  makes a soft fade.
- **New filters:** **Filter > Gaussian blur**, **Sharpen** (unsharp mask) and
  **Add noise**, with a live preview, inside the selection, as one undo step.
- **Filter > More adjustments:** every adjustment-layer type (Curves, Gradient
  Map, Color Balance, Selective Color, Posterize, Threshold and the rest) can
  also change the layer's pixels directly, with the same editor and a live
  preview.
- **Named workspaces:** **View > Workspaces** saves the panel arrangement under
  a name and switches between saved arrangements.
- **Smudge and blur brushes:** a brush's new **Mode** setting smudges (drags the
  paint under the brush along the stroke) or blurs instead of painting, with
  Opacity as the strength, and built-in **Smudge** and **Blur** presets (in an
  existing library: **Library > Add built-in brushes**).
- **Brush graphs:** Brush Studio's new **Brush graph** section wires pen
  inputs (pressure, speed, tilt, twist, distance, random) through curves and
  math nodes into a brush's size, opacity, flow and spacing, with a live
  preview and its own undo. **Make graph from current settings** starts from
  the brush as it is and paints identically. Brush packs that contain a graph
  are written as version 3, which older Dudel refuses rather than importing
  without the graph.
- **Brush Studio in its own tab:** the Studio opens as a tab beside your
  projects and uses the whole canvas area, so the graph editor has room.
  **Float as window** brings back the floating window.
- **Sharing brushes:** **Export brush…** saves a `.dudelbrush` file with your
  name, a license and a description. **Import brush…** (or dropping a file)
  shows the brush, who made it and its license before adding it.
- **Color in brush graphs:** Hue shift, Saturation, Brightness and Color mix
  outputs change each dab's color: color jitter, pressure toward the
  secondary color, darker or paler by speed or tilt.
- **More brush graph nodes and templates:** Rotation and Scatter outputs;
  Direction, Tilt direction, Wave, Noise and Steps nodes; and templates for
  effects the plain settings cannot make: Downstroke ink, Twisting ribbon,
  Dashed line, Wobbly ink, Color jitter, Pressure color, Speed spray, Stipple
  and Tilt shading.
- **Groups and formulas in brush graphs:** pack nodes into a named group that
  opens to edit and travels with the brush (and appears under Add node ›
  Groups in your other brushes), or write a **Formula** such as
  `clamp(a * 2 - b, 0, 1)`. Groups take up to eight inputs and give up to
  eight outputs. Select several nodes with Ctrl-click or a Shift-drag box;
  Delete, Ctrl+Z, Ctrl+G and the other editor keys work while the pointer is
  over the graph. Graphs hold up to 128 nodes.
- **Paper:** **Canvas > Paper…** gives the canvas a surface (Hot-pressed,
  Cold-pressed, Rough, Canvas, Washi, Pastel paper, or custom) that breaks
  light and soft strokes into grain while firm strokes cover. Saved with the
  project; each brush has a Paper texture amount. Older Dudel opens such
  projects without the paper.
- **Wet paint:** a new **Wet** brush mode with **Watercolor wash** and
  **Watercolor round** presets. Wet strokes blend into paint that is still
  wet, stay crisp on dry paint, and keep spreading and drying for a few
  seconds after the stroke. A **Granulation** setting lets paint settle into
  the paper's valleys.
- **Test pad in view:** Brush Studio keeps a true-size test pad below its
  settings, with Undo, color stripes for trying smudge and blur, and a choice
  of paper.
- **Material layers:** **Layer > New material layer** and **Layer > Layer
  material…** make a layer Watercolor (washes dry with darker rims, fresh
  water pushes drying paint into blooms), Dry media (every brush catches on
  the paper's tooth) or Thick paint (paint stands up with bristle streaks,
  lit by a light you place; a brush's new **Thickness** setting says how
  thick). New **Impasto**, **Palette knife** and **Soft pastel** presets.
  Thick paint's height moves with the paint, a selection's or the whole
  layer's. Where a brush setting needs a material (water, thickness), the
  brush settings offer to make the layer that kind. Projects with material
  layers are refused by older Dudel.
- **Paint that mixes like paint:** on watercolor and thick paint layers,
  wet-on-wet, smudging and blending mix colors as pigments (a small
  spectral model with Kubelka–Munk mixing): blue and yellow make green, red
  and blue purple, white tints. Wet paint running together as it dries
  mixes the same way.
- **Clear water and the palette knife:** a Wet brush's new **Pigment**
  setting at 0% is clear water (**Water brush** preset) that re-wets dried
  paint so it runs again and lifts a little of it; on thick paint, Smudge
  carries the paint's height with its color like a palette knife, and Blur
  smooths it.
- **Paper on the canvas:** the canvas's paper now shows on the canvas, its
  grain lined up with what strokes catch; view only (**View > Paper
  texture**).
- **Brush graph editor:** every node shows its value for a pen input you set
  in **Try inputs**, or for your latest dab on the test pad; letting a new
  wire go over empty canvas opens a node search that adds the node already
  wired; **Add node** has a search; hovering a node, input or output explains
  it. Values show inside groups too. In the Brush graph section the preview strip gives its room to the
  graph while the test pad is shown.

## 0.3.0 (2026-11-10)

A polish release for the first outside testers: a friendlier start, clearer
panels and dialogs, and a report when something goes wrong. Projects and file
formats are unchanged from 0.2.0.

- A **welcome window** on startup: start a new canvas, open a file or a recent
  project, and see the few keys worth learning first. Untick *Show this window
  when Dudel starts* to skip it; **Help > Welcome screen** brings it back.
- If Dudel ever has to close because of an internal error, it now says so
  instead of vanishing, keeps a short problem report and reminds you that
  unsaved work can be restored from the recovery snapshot on the next start.
  **Help > Problem reports folder** opens the reports; nothing is sent anywhere.
- The **Help** menu links to the quick start guide, the problem report form and
  the releases page (**Check for updates…**). Dudel still never connects to the
  internet by itself.
- Empty checkboxes and radio buttons are clearly visible in dark themes; before,
  they blended into dialog backgrounds.
- **Dialogs share one layout:** a title with a close button, and the buttons
  at the bottom right with the main action highlighted and Cancel last. Esc or
  the close button cancels. Unsaved-changes questions offer **Save**, **Don't
  save** and **Cancel**.
- **A tidier layer toolbar:** new layer, folder, duplicate, merge, delete, add
  mask and the three locks stay; layer effects, adjustment layers, reference
  images and every mask command are in its **⋯** menu. The Artwork/Mask row
  appears only for layers that have a mask, leaving room for another layer.
  **Layer > Layer mask** has the mask commands too.
- **Color and Navigator are tabs** above the Layers panel, so the color wheel
  always has room and no longer scrolls out of sight on smaller screens. Dudel
  remembers the tab you chose. When the tool settings panel is open, color sits
  there as before.
- The Layers panel starts taller, showing more layers on laptop screens. The
  Navigator no longer repeats the zoom and rotation sliders of the status bar.
- **Color ideas:** **Palette > Extract from canvas** (or **from layer**) finds
  the main colors of the artwork, or of the selection, and the palette suggests
  shading ramps and related hues built from the current color. Suggestions
  become swatches only when you save them.
- Brush names in the pen quick menu are no longer cut short.
- The blend mode list uses the whole window height, so every mode stays visible
  wherever the Layers panel sits.

## 0.2.0 (2026-11-09)

Editable text, an export window that remembers its settings, and a quick menu
under the pen. Projects with text layers are saved as format v8, which 0.1.0
can't open; it refuses them instead of dropping the text. Everything else in
0.1.0 is unchanged.

### Text

- A **Text tool** (T) for typing straight onto the canvas: click to type on one
  line, or drag a box for text that wraps. The box has handles to resize it, and
  text layers move, scale and rotate with the usual transform.
- Fonts installed on Windows, with proper kerning and ligatures, Japanese and
  other scripts through the system's input methods, and vertical text.
- Formatting: font and style, size, color, bold, italic, underline,
  strikethrough, letter and line spacing, alignment and justify, and an outline.
  With part of the text selected, bold, italic, underline, strikethrough and
  color apply to the selection alone.
- **Fit text to box** (Format menu) shrinks text that would overflow its box,
  never past the size you chose, and re-fits it as you type or resize.
- Hebrew and Arabic read right to left, with Latin words and numbers among
  them kept left to right.
- Text stays editable after saving and reopening. Clip Studio Paint text opens
  as editable text where its settings are supported.
- **Done** never freezes on large text. While the final drawing finishes, the
  bar shows **Keep editing** (Esc), and large text draws about 7x faster than
  before. If the text's font is missing, Done keeps your typing and asks you
  to choose an installed font.

### Exporting images

- **File > Export > Export image…** (Ctrl+Shift+E) opens one window for PNG,
  WebP, JPEG, BMP and GIF, with JPEG quality, a background color for flattening
  and transparency where the format can keep it. A preview shows the result,
  including JPEG quality loss and GIF color limits, before you pick a file.
- **Export again** (Ctrl+Shift+R) writes the project's last export to the same
  file with the same settings, with no questions asked.
- Timelapses also export as MP4 if FFmpeg is installed.

### Pen quick menu

- Press the pen's side button, or right-click, on the canvas. A ring opens under
  the tip with your starred brushes, recent colors and up to four commands of
  your choice (**View > Settings > Drawing**). One tap picks; the side button
  again, Esc or a tap outside closes it without painting.
- On Windows the side button now works as a right-click everywhere in the app,
  for example in the Layers panel menus.

### Smaller changes

- **Add mask** adds a mask in one click: showing everything, or only the
  selection when there is one. The menu beside it still offers a mask hiding
  everything.
- One mouse-wheel notch over the blend mode moves exactly one mode; it used to
  skip a mode at times.
- Dropping or pasting a file that only looks like an image, such as a web page
  saved as `.webp`, now says so instead of reporting a decoding error.

### Limits in 0.2.0

- Each text layer has one font, size and spacing; only bold, italic, underline,
  strikethrough and color can differ within it.
- Text exports as pixels to PSD, and SVG export leaves text out. Text on a path
  isn't supported, and plugins can't create text.
- Each line takes its direction from its first letter, so a wrapped line of
  Hebrew that starts with a Latin word reads left to right. Justify doesn't
  stretch lines that mix directions.
- Switching tabs, closing a project, undo and save still wait for a large
  text's final drawing (about half a second at worst on a 100 MP canvas).
- The export preview is reduced to 256 pixels, so fine detail can differ from
  the file. Only PNG keeps the project's DPI.

## 0.1.0 (2026-11-05)

The first public pre-release.

- **Drawing:** Pencil, Pen, Brush and Airbrush with pen pressure, pressure
  curves and dynamics; a Smooth or Rope stabilizer; custom tips, paper grain,
  scatter and tapers; Brush Studio with a test pad; low-latency drawing on by
  default.
- **Fill and shapes:** fill with *Fill to edges* and gap closing, lasso fill and
  erase, mirror and radial symmetry, rulers, guides and a grid with snapping.
- **Layers:** raster and vector layers, folders, clipping, blend modes (including
  glow modes and Pass through), locks, layer masks, editable layer effects and
  adjustment layers; up to 1,000 layers.
- **Editing:** rectangle, lasso, polygon and magic wand selections; free
  transform with distort, perspective and mesh; mirror-pair edits; editable
  vector lines.
- **Workflow:** tabs, command search (Ctrl+K), custom shortcuts, a preview
  window, reference images and boards, timelapse recording with GIF and PNG
  export, and UI themes.
- **Files:** `.dudel` projects with atomic saves and crash recovery; PNG import
  and export; layered PSD/PSB import and export; Clip Studio Paint import for
  the subsets in [format support](docs/FORMAT_SUPPORT.md); SVG export of
  vector lines.
- **Extensions:** Rhai and WebAssembly filters and API 2 plugins for brush
  presets, tool presets, commands and panels.
- **Packaging:** a portable ZIP with the C runtime built in and optional
  `.dudel` thumbnails in File Explorer.

## Known limits

- Canvases are up to 16,384 pixels per side and 100 megapixels in total.
  Documents hold up to 1,000 raster layers, 2,000 layer and folder entries and
  ten folder levels, with 2 GiB of stored pixels including masks.
- Newer projects need a matching Dudel: text layers need 0.2.0 and material
  layers 0.4.0, and older versions refuse such files instead of dropping what
  they can't read.
- Paint-like color mixing happens on watercolor and thick paint layers only,
  and is an approximation of real pigments. Timelapse replays do not include
  the drying of wet paint.
- CSP and PSD import cover the subsets in [format support](docs/FORMAT_SUPPORT.md).
  Unsupported content opens from the file's saved preview or composite and is
  listed in **Import details**.
- PSD export writes vector and text layers as pixels. SVG export holds vector
  lines only.
- There is no color management for print work.
- Builds are not code-signed yet, so Windows SmartScreen may ask before the
  first start (**More info > Run anyway**).

## Tested systems

Dudel is tested on Windows 11 x64 with a desktop RTX 3060 and an Intel UHD
laptop, and with an XP-Pen Artist 12 pen display. Minimum Windows, memory and
graphics requirements have not been established yet; Windows 10, Windows on ARM
and other tablets have not been tested. Linux builds pass automated checks but
lack hands-on tablet testing. Reports from other systems are very welcome.

## Reporting a problem

Use **Help > Report a problem…** or the
[issue form](https://github.com/swimmingyoshi/dudel/issues/new/choose). Include
the version from **Help > About Dudel**, your Windows version, graphics and
tablet drivers, display scaling and the steps that lead to the problem. If Dudel
closed unexpectedly, attach the newest file from **Help > Problem reports
folder**. Attach artwork only if you're happy for it to be public.
