# Native editable motion cards

Motion cards are original, reusable Canvas overlays with separate editable data,
layout and timing; they are not prerendered stickers or externally installed
animation templates. The same bounded renderer is used for the live preview,
frame capture, unattended export and worker-presence anchors.

## Authoring

Open **Elements** and select **Metric card** or **Data bars**. Each is a genuine
Graphics-track clip. The sample title/subtitle and numbers are explicitly marked
demo values; replace them with your own data before export. Selecting the clip
opens **Motion card · data & layout** in the existing inspector.

- **Text** is the card's real title (up to 42 characters). The subtitle, labels,
  numeric values, unit and card type can be changed individually.
- Metric cards display a single exact value. Only a value whose unit is `%`
  receives a zero-to-100 ring. Other metrics intentionally do not imply a
  percentage or a target.
- Comparison cards display 2–4 bars, with a common zero baseline and displayed
  scale. Percentage bars use a 100 maximum; otherwise the maximum is the
  largest supplied value (at least 1 for a zero dataset). Numeric labels are
  formatted with up to 2 decimal places; no hidden inferred totals.
- Choose high-contrast **Obsidian / dark** or **Ivory / light**. The ordinary
  clip accent controls the fills; insufficiently contrasting accent colors are
  shifted toward a readable shade. Title and numbers remain high-contrast.
- Center X/Y and width are normalized canvas coordinates. The base card must
  fit the safe area; the actual height is determined by its layout and row
  count. The Graphics layer order is stable: higher layer values draw above
  lower values, including existing stamp clips. Use the **Graphics clip** picker
  when layers overlap in the shared timeline lane; covered clips remain editable.
  Captions remain above graphics.
- Reveal frames control the ring/bar growth from zero, with linear, ease-out
  or ease-in/out curves. Exact displayed numeric text remains unchanged during
  reveal. Standard frame-relative position, scale, rotation and opacity keys
  remain editable. Splitting or trimming retains the original reveal elapsed
  time rather than restarting it. A shortened clip may end before its reveal
  completes; shorten entry frames as needed.
- Press **Apply** to save all card properties in one normal revision. Undo/redo,
  persistence, project isolation and export remain the existing editor paths.

The renderer is lightweight vector-style Canvas commands, not external HTML,
browser scripts, a video-generation model or a dependency on HyperFrames. It
does not claim an unrestricted graphic-design engine, arbitrary expressions,
motion blur or 3D chart support.

## AI-authored graphics

The optional creative plan accepts a typed `creative.graphic` object. Example
for a user brief explicitly supplying **35.5%** and **75%**:

```json
{
  "title": "Test comparison",
  "spec": {
    "kind": "comparison",
    "items": [
      {"label": "Test A", "value": 35.5},
      {"label": "Test B", "value": 75}
    ],
    "subtitle": "Original supplied test values",
    "unit": "%",
    "theme": "ink",
    "anchor_x": 0.5,
    "anchor_y": 0.63,
    "width": 0.78,
    "layer": 0,
    "entry_frames": 18,
    "entry_ease": "ease_out"
  }
}
```

The Motion worker creates the real card and editable Bézier position/opacity/
scale keys instead of the ordinary decorative stamp for that scene. The plan
is rejected before replacing the timeline if it contains invalid geometry,
unsupported fields, a number not explicitly present in the user's brief, or
a unit absent from the brief. The ordinary local rule planner does not invent
numerical statistics, and normal generation without cards remains unchanged.
Presence pointers use the actual transformed card geometry; no fake worker
events are introduced.

Numeric-token validation is a conservative anti-invention check, not a
fact-checker: it does not prove that a model associated the correct label,
unit, or statistic with the correct subject. Review and edit generated values
before publication.

## Verification

`node --test tests/graphics.test.mjs` checks bounds, stable layer order,
formatting, normalized geometry and continuity across split. Rust graphics
tests check typed validation, numeric grounding and serialized clip roundtrip.
`tests/graphics_browser.py` uses original generated test values, actual
inspector controls, pixel-level reveal, split, layer and restart tests, real
720p MP4 output decode and a local mock model. No live API keys or paid models.
