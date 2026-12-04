# 3D layers (0.8)

Agreed 2026-12-04: 3D layers come before the 0.8.0 release, which also
carries everything since 0.7.0.

## What there is today

A model (GLB, OBJ) opens in the 3D model window (`src/model_view.rs`).
**Place as layer** draws it once into a plain raster layer: after that the
camera, light and look are gone, and changing the pose means placing it
again. The window's model, view and texture placement are not saved with
the project either.

## What a 3D layer is

A layer that keeps a model and how it is seen: camera, light, shading and
which texture it wears. Its pixels are the model drawn at canvas size, as a
text layer's pixels are its words (`Layer.text`). It shows, blends, masks,
takes effects and exports like any layer; brushes are refused on it (with
**Rasterize** offered, as for text). Changing the view draws it again and is
one undo step.

- **Core** (`dudel-core`): `Layer.model: Option<ModelLayer>` with the
  model's key, `Camera`, shading, light, Own / Clay look and line options.
  Drawn by `mesh_render` on a worker; the stored pixels are the last drawing,
  so opening a project never needs to draw.
- **Storage:** models are embedded in the project, once per model however
  many layers use it, in Dudel's own compact form (points, triangles,
  materials, textures as PNG), so OBJ files with their MTL and texture files
  travel too. New header `DUDL\x09\r\n`; older builds refuse such files
  instead of losing the model. Recovery and autosave carry them.
- **Exports:** PSD, PNG and the rest get the drawn pixels.

## Changing the view on the canvas

With the 3D layer active and the **Pointer** tool (objects are moved with
the Pointer, never with drawing tools):

- drag turns the model around its center, Shift + drag (or Space) moves it,
  the wheel or a pinch zooms;
- a small bar over the canvas: Light, Shading, Look (Own / Clay), Frame,
  Reset, Open in 3D window, Rasterize;
- while the pen moves the layer is drawn at a lower resolution and in full
  when it stops, so turning stays smooth on big canvases (a 100,000-triangle
  model at 800 x 800 takes about 15 ms; a 4K canvas is about 25x the pixels).

The 3D model window works on the active 3D layer too: its view is the
layer's, and **Place as layer** makes a 3D layer (or plain pixels, from its
menu).

## The project remembers the 3D window

Saved with the project: the model shown for texture painting (embedded),
its view, the texture placement and Look / Paint. Reopening the project
brings the model back as it was.

## Also

- A perspective ruler can follow a 3D layer's camera (as it follows the
  window's view today).
- Animation: a 3D layer holds for frames like any layer. Camera keys are not
  planned here.

## Phases

All four built 2026-12-04 (tests in `model_layer` and `model_view`;
screenshot `--capture-model-layer`). As built, the view controls are in the
Pointer's panel rather than a bar over the canvas, and Ctrl + drag zooms
(the wheel keeps zooming the canvas).

1. Core layer type, embedded models, project format v9, drawing on a worker,
   Place as layer makes one, Rasterize, undo. Tests: save/load round trip,
   old builds refuse, drawing matches the window's.
2. Pointer controls and the bar on the canvas, preview while moving.
3. The project remembers the 3D window's model and view.
4. Ruler from a layer's camera, docs, release notes, screenshots.

## Owner's answers (2026-12-04)

1. Models are **embedded** in the project.
2. The view changes **on the canvas** (Pointer tool and bar) **and** from
   the 3D window.
3. Brushes are **refused** on a 3D layer; Rasterize is offered.
4. The project **remembers the 3D window's model** in 0.8.
