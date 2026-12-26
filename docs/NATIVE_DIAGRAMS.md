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
