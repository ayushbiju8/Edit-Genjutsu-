# Native cinema / clean scene presentation

Each **Scene** clip can now choose its own typed presentation in the inspector.
The default **Legacy / framed** mode retains the previous layout, render order,
frame border, decorative paper and branded headline/footer. Old saved clips omit
the new field and behave exactly as before.

- **Cinema / headline:** imported media uses the entire 1080×1920 logical canvas,
  without a fixed framing card or automatic tilt. The scene's actual editable
  headline overlays the footage with a restrained directional dark scrim for
  readability. Legacy "A STORY IN MOTION", header, footer, timestamp and
  decorative paper are not rendered. Editorial/Poster position the headline at
  the lower third; Hero uses the upper third. Custom kinetic typography is
  supported alongside the default legible title.
- **Clean / footage only:** the same full-frame media geometry, but no automated
  headline, branding, footer, time or scrim at all. Existing typography remains
  stored (the inspector hides it until a visible title mode is selected).
  Actual manually added **Graphics** and **Captions** remain editable and render
  above footage; these are project content, not hidden template decorations.
- **Cover** fills the portrait frame at a neutral transform, cropping the
  original symmetrically when necessary. **Contain** preserves the entire
  source on the neutral dark matte. Existing media position/scale/rotation,
  opacity/effects and keyframes still apply; intentionally moving or shrinking
  a cover-fitted clip can reveal matte. The legacy accent frame is ignored in
  both full-bleed modes so the source is truly edge-to-edge. No extra source
  stretching or aspect distortion is introduced.
- A procedural Media template in cinema/clean becomes a full-screen original
  abstract visual rather than the framed card. It is not generated or retrieved
  real footage. A clean Scene without Media remains the neutral matte.
  Scene coverage is required for the intended presentation; timeline gaps with
  no active Scene retain the existing default behavior.

Select a Scene clip, choose **Presentation**, then **Apply**. Switching modes
preserves its stored text, typography, transition and timing; undo/redo,
splitting/trimming and workspace persistence follow the existing revision
mechanism. The new full-bleed geometry is also used for actual media-worker
cursor targets and exact preview/export; clean scenes have no title preview
cursor to pretend a hidden title is being drawn. Other named cursors still
represent committed actual timeline edits.

## Local Cinema and optional model planning

The existing **Cinema** local design explicitly selects full-bleed Cinema
scenes. It starts with **Cover** by default instead of silently converting to
Contain based on the previous framed-source inspector. An explicit user
contain request still wins. Motion adds a genuine editable scale push-in
(1.0 → 1.08 over the visible clip) to local cover-fitted still images, not
moving footage or contain-fitted assets. The normal original-source export,
quality audit, captions and effects still apply. No generic numbered Graphics
stamp is generated in Cinema/Clean scenes unless the plan actually requests
a sticker or native data card. Existing stamps on an edited project are
preserved as explicit Graphics clips, never silently removed. An empty detail in
a Cinema/Clean model scene intentionally omits the planned caption, avoiding a
blank caption plate; actual narration-aligned captions and explicit user
caption clips remain independent.

Optional model creative plans can set `creative.presentation` to `legacy`,
`cinema`, or `clean`. It is a typed enum, not arbitrary CSS or script; unknown
values fail before replacing the project. Video motion or crop settings are
still validated and stored using the existing clip fields.

To revise an already editable project, select a Scene in the Refine workflow
or scope the entire project. Positive local directives such as **Cinema
presentation**, **Clean presentation**, or **Legacy presentation** change only
Scene presentations atomically. The optional model revision contract also
supports typed `set_presentation` on existing Scene clips. No source media,
actual clip text or credentials are transmitted by this new field.

This is a footage-first composition mode, not a claim of automated
film-level artistry, semantic cropping, 3D generation or arbitrary effect graphs.

## Verification

- `node --test tests/presentation.test.mjs` checks exact legacy geometry,
  full-bleed dimensions, frame/tilt removal, anchor and cover/contain.
- Rust tests validate the typed field, omitted legacy serialization, Scene-only
  constraints, round trip, split/trim and transactional local/model refinement.
- `tests/presentation_browser.py` creates original synthetic source imagery,
  uses actual Scene and Media controls, compares legacy before/after and
  optionally a pre-feature release via `EG_LEGACY_BINARY`, checks 99%+
  source-color coverage in clean mode, title layering, contain matte, hidden
  typography preservation, undo/redo, split/trim, reload, scoped Refine,
  actual 60-frame 720p export and decoded source-color edges at first/last
  clean frames; it also runs a local mock model and native Cinema planner.
  No online provider or protected footage is required.

### Soft still-photo backdrop
For a Media clip using full-bleed **Contain / full source** (and no
explicit inset), `effects.ambient: true` fills the unused bars with a dim,
softly blurred source-derived matte. The Inspector exposes **Soft source
backdrop** and disables it for cover fit. The saved default
is off; old project defaults, cover and inset remain unchanged.
The original sharp foreground is not filtered by the backdrop; the matte only
fills the bars, respects the clip opacity/geometry, and introduces no
extra media layer. One low-resolution Canvas per decoded image (96 pixels on its
longest side) is weakly cached and reused in preview and export. No model,
separate asset, new network request, or per-frame blur is required.


### Opt-in source video backdrop
The same `effects.ambient: true` control also supports contained original
video with genuine letterbox/pillarbox bars in a full-bleed composition.
It is off by default, not a change to Reference Edit's default. The optional
Inspector checkbox is **Soft source backdrop**; Cover/explicit insets ignore
it. Protected contextual captures are not proposed in the Inspector.
The renderer samples only the very same currently presented video element
used for the foreground, including an optional preview proxy when chosen.
Strict export still uses the actual original. No reference frame, second
seek, external resource or generated filler is used. The source frame is
downsampled to a tiny scratch surface and blurred/dimmed in a second tiny
surface (each max 96px longest side, reused weakly per video element).
The foreground is drawn normally; only bars receive the backdrop and the
clip opacity/geometry is respected. Mismatched media is not stretched or
cropped in the foreground.

The independent moving-frame browser regression checks original and
lower-resolution proxy draws through the same seek/render functions,
backward/forward seeks, exact center pixels, opacity, cover/inset/legacy and
matching aspect no-ops; it decodes all 60 H.264 frames per aspect and checks
the matte color corresponds to the actual frame. Tiny Canvas submission
timings are not end-to-end performance guarantees.

Reference Edit has its own explicit **Soft backdrop for mismatched aspect
ratio (no crop)** option. It is unchecked when a project opens or switches.
Generation accepts that opt-in only in the local Reference Edit mode and
sets the ordinary editable Media ambient flag on raw-source clips, without
changing the separate raw-audio preference, cut intervals, grade, source
provenance or reference analysis. The actual Media effects store the applied
choice; the analysis snapshot need not duplicate it. If the raw and
composition aspect match, the renderer does nothing.
