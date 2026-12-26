# Native diagrams

In the Assets/graphics shelf, choose **Diagram** to place an editable original
three-step signal-flow design on the Graphics timeline. Select the clip and
open **Native diagram · primitive layers**. Select an individual primitive,
edit normalized start/end coordinates (0–1 of the 1080×1920 logical stage),
fill/stroke, label text, opacity and reveal frames. Add or delete primitives,
and move layers forward/back. The later list items paint over earlier ones;
the diagram's clip layer controls its order among all Graphics clips,
including motion cards. Apply persists the complete diagram as one undoable
operation. Use the existing clip keyframes for position/scale/rotation/opacity.
Split retains per-primitive reveal phase. All labels are plain text; the font
is local system UI. No URL, external asset, HTML, SVG, script or dependencies
are accepted. Diagram clip names appear on the timeline, not in the rendered
art; edit an actual Label primitive to change the visible words.

Rect/ellipse/label bounds require a positive rectangle with minimum size;
line/arrow endpoints may run in any direction. Rects are rounded; labels
are centered and fitted proportionally to their box using measured text width.
The inspector shows effective label size at the current paused frame. Strict
export checks every visible label at its animated clip scale, refusing below
28 logical pixels rather than squeezing tiny unreadable text. Enlarge the
label box, shorten the text, or adjust label/clip scale (including keys).
Effectively transparent or fully off-screen frames are not checked. Fill/stroke must be
a six-digit hex or 'none'; labels require a visible fill and text. Up to 24
primitives per diagram, 48 Unicode characters per label. Reveal timing uses
clip-relative integer frames, with a delay of up to 180 and fade up to 60;
an entry extending beyond a very short clip will not fully appear. Existing
whole-clip transformations may intentionally leave the screen.

Stored as optional typed `Clip.diagram` in project JSON, mutually exclusive
with Motion card/typography and restricted to Graphics without a media asset.
Old projects have no new field. The exact same Canvas renderer is used for
preview and strict export. Diagram authoring uses a local template or the
existing validated project edit API/MCP; the autonomous AI planner does not
yet infer arbitrary diagram structure or factual relationships from a brief.

Tests: `node --test tests/diagram.test.mjs`, `cargo test diagram_validated_and_round_trips`,
`EG_CHROMIUM=/path/to/chromium EG_TEST_BINARY=/path/to/edit-genjutsu python tests/diagram_browser.py`.

## Model-directed conceptual diagrams

When using a configured FreeLLMAPI or Antigravity model provider, the
director can return a typed optional `creative.diagram` instead of a Motion
card or sticker. This is not supported by the local rule planner, which does
not invent factual diagrams. The model can select a clean scene with up to
12 native primitives and two to six distinct labels. The title and every
label must be a contiguous case-insensitive phrase from the explicit user's
brief; numeric substrings cannot be extracted from signed, decimal or
percentage tokens. No user file contents or extra media are sent for this
purpose. Invalid diagram schema, unsupported intent, unprovided words, or
conflicting card/sticker is rejected before the existing timeline is reset.

The only model intent is `conceptual`. Every generated diagram has a visible
app-authored **Conceptual illustration** badge; the top band is reserved for
the badge, bottom room remains for captions. A diagram's connections,
direction, geometry and technical accuracy are **not verified facts**. A
model is instructed to illustrate relationships already described in the
brief, not infer mechanisms. Exact textual label grounding does not prove
those relationships. Review and edit the diagram before publication.

The Motion worker commits the actual editable Graphics clip and targets it
with the normal worker cursor. Per-primitive reveal delay/fade is bounded
to the scene duration; no generic clip pop, unintended stamp, or scaled-down
disclosure. The scene's native media layer remains separately editable.
The disclosure and primitives can be changed after generation like other
user edits; strict export still checks measured visible label size.

Minimal conceptual plan example (the user's brief must include “Signal
flow”, “Input” and “Output” verbatim, case-insensitive):

```json
{
  "presentation": "clean",
  "diagram": {
    "title": "Signal flow",
    "intent": "conceptual",
    "spec": {
      "layer": 0,
      "primitives": [
        {"kind":"rect","x":0.15,"y":0.25,"x2":0.85,"y2":0.68,"fill":"#142033","stroke":"#95a6b9","stroke_width":3,"text":"","font_size":40,"opacity":1,"enter_frame":0,"enter_frames":6},
        {"kind":"label","x":0.2,"y":0.30,"x2":0.8,"y2":0.40,"fill":"#ffffff","stroke":"none","stroke_width":2,"text":"Input","font_size":48,"opacity":1,"enter_frame":0,"enter_frames":8},
        {"kind":"arrow","x":0.5,"y":0.4,"x2":0.5,"y2":0.53,"fill":"none","stroke":"#83e6d1","stroke_width":6,"text":"","font_size":40,"opacity":1,"enter_frame":8,"enter_frames":6},
        {"kind":"label","x":0.2,"y":0.53,"x2":0.8,"y2":0.63,"fill":"#ffffff","stroke":"none","stroke_width":2,"text":"Output","font_size":48,"opacity":1,"enter_frame":12,"enter_frames":6}
      ]
    }
  }
}
```

Model input constraints: up to two diagrams per plan, primitives x=.04–.96
and y=.15–.82, distinct visible labels (opacity ≥.8 and nominal size ≥28),
valid typed paint/geometry/timing. Actual label size is measured during
strict encoding, including the final animation scale.

The actual mock-provider regression is `EG_CHROMIUM=/path/to/chromium
EG_TEST_BINARY=/path/to/edit-genjutsu python tests/diagram_planner_browser.py`.
It uses only the loopback gateway and an original synthetic solid image.
