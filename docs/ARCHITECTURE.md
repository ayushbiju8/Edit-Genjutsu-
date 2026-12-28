# Edit Genjutsu architecture

## Local process boundaries
- Rust/Axum owns one active project in a local workspace. Atomic per-project JSON stores timeline and bounded undo/redo history; a separate active manifest handles safe switching and non-destructive migration. Revision and optional project-context checks reject stale edits. Project switches are blocked during jobs and imports.
- Browser UI is HTML/CSS and plain JavaScript, no frameworks or bundled browser. Canvas draws one scene with stable z-ordered media layers at a fixed timestamp for preview and export. Imported source fit, borders and bounded Canvas grading are real editable effects; fade presets author opacity keys. Preview frame staging is atomic during asynchronous source seeking. A shared pure motion evaluator samples local-frame position/scale/rotation/opacity keys and outgoing monotonic cubic Bézier curves. Rust validates keyframe bounds and duplicate property/frame pairs; split/trim subdivide curves so interpolation is preserved. The Motion worker writes actual keys; the inspector edits them and the timeline shows their frame locations. Static paper backgrounds are cached with a three-entry bound, media has a six-entry LRU, preview skips duplicate frames, and playback schedules animation only while playing. The user can select 270×480, 540×960 or 810×1440 preview independently of 720×1280 or 1080×1920 export. Status polling sends only new events and changed project state. Desktop timeline zoom and snapping use logical integer frames; horizontal geometry changes re-anchor presence without inventing worker movement. An optional local FFmpeg proxy cache supports low-resolution playback while the strict export path uses original source assets.
- FFmpeg and ffprobe are local subprocesses. Canvas sends ordered JPEG frames to a single FFmpeg image2pipe input while the encoder runs concurrently. Writes await backpressure, and only one request is outstanding from the browser. The Sound worker maps explicit imported audio roles to Voice/Music/SFX, assigns bounded gain and timing, and never invents a soundtrack. Independent bounded FFmpeg decoders provide waveform peak buckets over clip source ranges; optional local Whisper provides frame-grid caption segments or grouped lexical tokens with actual supplied timestamp offsets, with honest fallback. Audio clips have validated linear fades applied in preview and FFmpeg. FFmpeg mixes explicitly imported audio with bounded filter/encoder threads and encodes H.264 into one private temporary MP4. The server probes frame count and raster dimensions, then runs a bounded local decode sampling audit; near-black/uniform/low-change counts are advisory, a genuine decode failure blocks publication, timeout is explicitly marked unavailable. A verified file is atomically published. Cancellation signals interrupt capture/finalization; inactivity watchdog cleans abandoned captures. The full project is captured at a fixed revision.
- Provider adapters: local rule planner, loopback FreeLLMAPI JSON, official signed-in Antigravity CLI JSON. Provider output is parsed into a bounded scene plan, not run as code. Existing timelines can be refined with bounded alias-based operations; the entire proposed batch is validated on a copy, committed atomically against active project/revision, and emits actual worker events. The refine prompt excludes actual asset identifiers, paths, labels and existing clip text; it carries a user instruction and minimal settings/alias metadata. Creative fields specify relative frame allocation, editorial/hero/poster profile, paper/ink theme, accent, visual alias or original template, motion and sticker. Default inventory exposes at most 30 aliases, types and durations; UI opt-in permits filenames but never paths, IDs or media data. Input is untrusted; invalid creative output is rejected before mutation. User must verify quotas.
- Worker events carry sequential ID, author, phase, message, revision and clip target. The Assets worker uses an explicit validated alias or matches local keywords, clamps video source ranges to whole frames, and fills remaining frames with original motion graphics. QA verifies contiguous scene and media coverage in the generated edit. The compositor shares the chosen placement profile in preview and export. Manual inspector changes are serialized with revision refresh to avoid rapid-keyframe overwrite races. Browser animates actual committed target transitions on the timeline and highlights the corresponding clip. Preview pointers are resolved against rendered visible clip geometry; users can hold the playhead or follow edits. Presence is independent of Canvas export and does not replay historical commits. The cursor is visual presence, not a desktop mouse. Captions and motion tasks execute concurrently using Tokio and commit through a single writer; other workers have dependencies.

## Additional v0.7 components
- Scene transitions belong to the incoming Scene clip. Creative plans may request a validated black or white dip (1–60 integer frames per side); the first scene remains a hard cut. The renderer computes effective duration from adjacent scene lengths and paints the whole composite in both preview and export; no source playback overlap or fake cursor.
- Local visual inspection reads bounded original FFprobe metadata and RGB samples. In local generation, verified cached or up to three bounded aspect-only probes can choose contain when cover would crop substantially. The exact decision is committed by Assets; no raw inspection pixels or metrics enter a provider prompt. External creative effects and supported explicit local fit requests take precedence.
- Explicit topic web sourcing creates short-lived, revision-bound result IDs, verifies official provider metadata and locally validates bounded media before a single durable asset import. A sourced generation uses the selected inventory only; web use is opt-in. The optional Pexels stock path accepts silent local H.264 representations and the official YouTube reference path returns metadata links only; no YouTube downloading. Source provenance persists in assets and the fixed export's used-source credits sidecar.
- The optional local headless Python standard-library client owns a normal export ID, uses installed Chromium via a temporary loopback DevTools connection and runs the same browser frame loop. No native browser is bundled, no separate renderer, and no background cloud service.

## Roadmap
1. Cloud fixed-input export comparison, preview-resolution controls and optional bounded local proxies implemented; physical hardware and real-world codec/performance profiling remain.
2. Genuine local segment transcription, explicit audio roles and decoded waveforms implemented and verified on synthetic speech. Word-mode captions and audio fades implemented; broader speech language/timing evaluation and advanced mixing remain.
3. Three creative placement profiles, multi-layer media grading and fade presets implemented. Bounded scene dips and optional headless rendering implemented; expand toward arbitrary effect graphs, richer transitions and native GPU rendering. Test Tauri WebKitGTK compatibility before migrating.
4. Project switcher and bounded durable history implemented; extend and harden the scoped stdio MCP server with worker-specific permissions. Bounded refinement planner and actual output decode sampling implemented. Descriptive local media analysis and fit are implemented; broader semantic understanding and iterative creative QA remain.
5. Portable GNU and static musl Linux packaging; native shell, real-device smoke testing, model quota tests and release documentation remain.

The MVP is intentionally smaller than the complete product. No claim of commercial-editor parity, real provider verification or benchmark on the user's hardware.

## v0.14 — imported-footage autonomous workflow

The default local planner now routes a clear source-edit brief with one imported video, or an explicit Highlights/source selection, through the native footage-analysis path. A bounded local FFmpeg decoder measures image change, visual quality proxies and optional audio energy. Dynamic programming selects distinct chronological footage windows on the actual frame grid, covers the chosen duration and never loops or substitutes graphic filler. Runtime is a ceiling; short clips can produce a shorter edit. No semantic object or event recognition is asserted. The original audio stream is decoded to bounded, timestamp-aligned local PCM and matched to every Media clip's source range. The edit is validated and committed atomically, emits actual edit-target events, and one Undo restores the previous project. No source bytes are transmitted to a model or a remote service. Brief-derived title and subtle colour settings are editable, not inferred speech.

The Highlights path selects the closest supported source orientation, 1920×1080 or 1080×1920. Nonmatching aspect ratios are contained rather than stretched or face-cropped. Preview, live cursor anchors, strict render composition and native export dimensions use the selected orientation. The landscape mode is bounded to Clean/Cinema footage and basic text, rather than silently stretching legacy and Sports-specific portrait designs. Standard and Sports reset return to portrait. The already existing Automatically export after editing option runs the same verified native browser export after generation, with no manual Clip commands.

## v0.15 — brief-aware local context and action cues

The Highlights planner can optionally run a trusted, pinned local temporal model helper (MoViNet-A0 streaming Kinetics-600), or sampled visual-context helper (TinyCLIP). Both read only validated local source media; the child receives no API credentials, shareable URLs, user brief or user identity. Bounded JSON observations, model identifiers, time ranges, label counts and scores are checked before influencing the selection. The actual Rust planner compares supported label hypotheses to the local brief. TinyCLIP retains every fixed class score for the sampled window and can rank action-like *relative peaks within that source* even if a broad, relevant context has a stronger absolute resemblance. Neutral/graphic windows and low evidence are gated; context-only signals have low weight. Neither model's hypotheses are asserted as the actual actions displayed. No inferred labels become speech captions. Native cut selection combines measured image quality, audio energy, approximate coherent translation vs local change, chronology and event-window/cut-boundary penalties. Adjacent selected windows merge with no artificial internal cut. User can still Undo or refine the single atomic edit.

The optional local setup verifies pinned model/tokenizer and dependency files, with isolated verified runtime readiness; no internet dependency installation at app start or during analysis. See [local visual setup](LOCAL_CLIP.md) and [local action setup](LOCAL_ACTION.md) for exact constraints, model provenance, sizes and supported runtime. The portable package may carry the independently verified MIT TinyCLIP weights/tokenizer, but never private footage, unverified model weights or third-party runtime wheels. If setup is absent, data invalid, or classifier fails, the planner explicitly falls back to local signal-only selection rather than silently using an API.

## v0.16 — smooth native Highlights source transitions

For Highlights, each separated pair of chronological selected source segments may use a bounded unused **incoming** source handle. The nominal scene cut and selected core intervals are unchanged. The incoming editable Media clip starts earlier by the handle length, extends its duration by the same number of frames, and carries real ease-in opacity keys; the outgoing moving Media layer remains intact until the scene cut. Both layers use their respective advancing original source timestamps during the overlap. This is actual moving-image composition, not the existing opposite-boundary-frame held wipe/reveal mode. Source intervals still do not overlap in the original footage, but the two clips deliberately overlap in the timeline. The identical incoming Voice handle and matched outgoing fade-out/incoming fade-in produce a linear original-audio crossfade. No additional audio source, invented content, or output-duration increase is introduced.

For birthday, memories, gentle and similar prompts the target is about 0.42 s (13 frames at 30 fps); fast requests use about 0.24 s, other Highlights about 0.32 s. The handle is limited by actual skipped source and a quarter of both neighboring core scenes. If fewer than three frames remain, or a prompt explicitly requests no transitions/hard cuts/uncut footage, retain a direct cut and short click-prevention audio fades. Model and timeline validation and the single atomic Undo still apply; transitions are editable via existing Media/Voice fields.

## v0.18 — scoped photo montage quality

Explicit public-topic Commons search still uses the existing bounded,
license-revalidated import path. Search results retain upstream order;
a local lexical rank recommends up to three real candidate IDs while
penalizing similar filename/title tokens and excluding exact SHA-1
duplicates. User selection remains editable. This is metadata ranking,
not scene-level image recognition or factual research.

The local all-photo scoped path assigns exact asset aliases, exhausts the
selected inventory before non-adjacent reuse, and uses a single continuous
scene for one image. Clean presentation avoids placeholder captions and
slogans; the user's explicit topic supplies the editable opening title.
Gentle, bounded scale keys preserve the source with contain fit by default.
An optional source-derived dim ambient backdrop uses the same Canvas media
renderer, a 96-pixel cached still per decoded image and bar-only clipping;
it does not modify the foreground or add a second Media clip. Explicit
cover fit, insets, legacy compositions and video do not use the matte.
Existing ordinary unscoped and mixed/video/model-provider planning remain
unchanged. Source attribution continues in the export's credits sidecar.

## v0.19 — local skill library

Workspace-local skills remain data, separate from projects and media. A
bounded YAML frontmatter parser validates standard name/description fields
and informational metadata. The JSON and ZIP import paths require an
explicit authorized-copy confirmation; ZIP inspection validates the raw
directory, headers, sizes, paths and single manifest without extracting
files. Only supported text references are retained with Markdown; other
members are inventory metadata, never executed. Atomic local storage holds
bounded records with a monotonic revision and content digest, and a
metadata-only list supports cheap discovery by brief token overlap.

A selected skill is an immutable per-job snapshot with explicit consent.
Only the FreeLLMAPI tool-free chat planner can receive imported skill text
and bounded text references. No internal IDs, unavailable assets, scripts,
provider secrets or unsolicited library entries are added to the prompt.
The generated plan and revision remain subject to the existing typed
validation and transaction boundaries. Local deterministic planning cannot
interpret arbitrary instructions; the Antigravity CLI's independently
configured tool environment is not used for in-app untrusted skill
injection. Skill guides never confer execution privileges. External
authorized agents can use their own skill loader and opt into the existing
Genjutsu stdio MCP bridge; marketplace sign-in/content delivery is separate.

## v0.20 — public fact explainer

A bounded fixed-host Wikidata research manager resolves an exact reviewed
entity into an opaque, expiring project/revision-bound fact pack. It
materializes only supported structured values with statement and source
revision metadata, rejecting qualified/conflicting/unsupported values.
The local Fact Explainer planner validates and atomically replaces the
timeline using a source-backed duration budget, exact editable factual
cards, restrained native motion and plain source-derived narration scripts.
Credits persist the actual selected research rows and are exported even
without a web photo. Existing ordinary reset removes research provenance.
Optional explicit Commons photo lookup is revision-aware and rechecks
the same complete entity snapshot before generating with imported image
IDs. Optional local Piper authored-script narration runs after the native
generation commits and before auto-export; measured batch-fit failure,
cancel or stale snapshot prevents a misleading silent narrated export.

## v0.21 — reference-driven raw footage editing

Two distinct authorized original local videos are bound to Reference
Edit. Bounded FFmpeg samples create a coarse immutable reference profile
(cadence distribution and strength, appearance, motion, optional broad
energy statistics; comparative raw look when available), without
retaining reference sample content or exact cut sequence. The raw-video
planner uses measured cadence only when strong enough, while preserving
chronological source-only windows, bounded semantic/salience and
cut-boundary checks. Native composition uses conservative relative color
and motion, reference orientation category with contain fit, and crisp
or restrained real-frame transitions based on broad pace. An optional
raw audio derivative is source-aligned; reference sound is never used.
The validated native timeline commits atomically with one Undo. Existing
Highlights and other themes clear reference metadata when reset.

## v0.22 — editorial quality and preview reliability

The existing Improve Edit dialog can propose bounded native scale keys for
long, untouched cover-fit cinema stills. The plan is rederived on the
exact active revision, requires explicit approval of the modest additional
crop, and preserves the source, audio, text, timing and other properties.
One atomic save provides one undo. It never modifies protected factual,
sports, or Reference Edit compositions.

Local generated Piper speech is prepared with conservative near-digital
edge trimming and bounded static gain toward an active-speech RMS target,
with sample-peak headroom and auditable retained sample counts. Existing
imported audio, ElevenLabs audio and the user's mix remain unchanged.
A separate advisory audit decodes the final AAC output to measure sample
peak and near-silent windows, distinguishing intentionally absent audio
from unexpected silence. Neither measurement is a loudness or aesthetic
rating, nor a guarantee against true-peak overshoot on arbitrary content.

Factual explainers now use multiple original editorial layouts with exact
structured values and preserved photo apertures. The revised native duration
budget prioritizes actual factual beats over a long introduction. Preview
composes into a reusable private Canvas and publishes a completed frame
atomically; cold loads, stopped scrubs and unavailable local sources show
explicit status instead of blank or misleading placeholder imagery. Strict
export continues to use the same validated composition and original sources.
For original video, the native start-export step now preflights bounded local
packet presentation timestamps from the exact source snapshot. A separate
strict browser cache confirms the expected source PTS through actual
video-frame presentation callbacks, then waits for compositor publication.
A proven same-source interval may be reused for low-FPS/VFR footage; missing
or ambiguous evidence stops export instead of silently using a previous
frame. Supported original timing formats are MP4/MOV/WebM/MKV with bounded,
unambiguous timestamps, container origin within ±2 ms of zero, and
browser-compatible video decoding. Other origins stop in preflight with
explicit guidance to prepare a zero-based original rather than silently
shift the edit timeline. A video stream beginning later inside a zero-based
container is supported when presentation timestamps match.

## v0.23 — richer reference-style evidence and raw-video framing

Reference analysis estimates dominant abrupt versus gradual transition
character only from repeated bounded local visual evidence. Strong detected
gradual windows consolidate cut-like sample candidates into approximate
interior boundaries; edge fades are not interior cuts. No exact reference
sequence or visual/audio content is persisted. When evidence is dominant,
the raw-only editor chooses direct cuts or native moving-frame dissolves
with available source handles. Low-confidence evidence retains the prior
selection policy, and the user's explicit hard-cut instruction wins.

An optional default-off Reference Edit soft backdrop fills the unused aspect
bars with a tiny blurred, dimmed copy of the same displayed raw video frame.
It keeps the original foreground visible, does not seek again or use a
reference frame, and remains an ordinary editable Media effect. The support
works with original and preview proxy video while strict export always uses
the original.


## v0.24 — reviewed Data Story and reference detail

The local Data Story planner accepts a bounded, explicitly reviewed
comparison of two to four user-supplied values for a common metric/unit.
The review request is bound to the current project and exact revision;
unknown fields, invalid values/labels, ambiguous context, and external
model or unrelated media scopes fail without changing the project.
Optional source URLs are recorded as user-provided citations and are
never fetched by this workflow. All row values and source titles remain
in a persisted snapshot and sidecar credits, which flag missing/changed
original chart or row cards without claiming verification of later edits, with explicit
not-independently-verified disclosure. The planner authors an eligible
portrait sequence of exact value cards, original motion and a native
zero-based comparison graphic. It budgets readable duration for all
rows, does not invent a winner, and rejects insufficient duration.
One atomic project save and one Undo preserve the existing workflow.
Generic AI Refine is not offered for this reviewed source snapshot; manual
clip editing, review/regeneration and Undo remain available. Ordinary
generation clears the data snapshot; the same local authored
scene script batch narration and strict export checks apply.

The separate reference analyzer consolidates ambiguous gradual-boundary
duplicate firings only when independently fitted overlapping blend
windows corroborate the hypothesis. This corrects a known original
four-shot fixture without lowering the global thresholds or removing
independently supported hard cuts. Weak/ambiguous cases can still
abstain or be inaccurate; it remains aggregate visual evidence rather
than an exact trend classifier.

Dense portrait charts now choose an original adaptive horizontal-row layout
when exact columns cannot fit the minimum legible text geometry. Both
layouts use the same editable source values, unit, original order and
zero-based comparison baseline. Existing legible columns stay unchanged.
The fallback neither truncates numbers nor pads values; actual Canvas
legibility and bar geometry are tested for ordinary decimals, zero rows,
percentages and long labels/large values.

Public Fact Explainer has an explicit exact-QID identity lookup alongside
the existing name search. It uses the fixed official Wikidata API with
separate user authorization, verifies returned identity and label, and
still requires explicit candidate selection and reviewed revision-bound
source facts. It is not an automatic retry, an alternate provider, or a
source truth guarantee.

## v0.25 — reviewed source comparison and row illustration

Data Story can persist a separate explicitly reviewed local image-to-row
mapping. The planner uses a contained, separately labeled illustration
aperture; the numeric cards and chart remain derived from the same
validated input. No unselected image participates.

Research Comparison is a separate typed snapshot. A single authorized
fixed-official-origin Wikidata batch fetch builds short-lived,
project/revision-bound review candidates for common supported scalar
quantities. Confirmation chooses one server-side property candidate by
opaque review ID; client-edited quantities cannot substitute for the
source snapshot. Only exact comparable decimal quantities with identical
supported units are accepted. Source statements, revisions, exact values
and provenance survive persistence/export. The composer builds native
cards, zero-based charts, and optional local narration; the provenance
sidecar validates rendered numeric content against the snapshot, not the
truth of Wikidata. No automatic retries, guessed values or claims of
independent verification.

## v0.26 — bounded reference rhythm alignment

The local reference analyzer derives an optional aggregate count-based,
chance-adjusted association between supported abrupt cuts and regular
audio-energy transients. The event lists are ephemeral and never persisted
or passed as target cut times. The raw-footage planner detects independent
transients in its own bounded local PCM only when the original raw audio
is retained and the edit uses hard cuts. A capped preference at separated
incoming source starts competes against the canonical cadence planner;
acceptance requires improved onset proximity, same shot count and exact
frame coverage, and bounded salience cost. Source intervals remain
chronological and original audio follows them without stretching. Weak
evidence, poor source quality, uncut or muted footage retain the original
deterministic plan. The worker report describes the observed fallback
or adoption, not a copied beat grid or exact transition sequence.

## v0.27 — confidence-gated mixed reference transitions

An optional aggregate mixed transition policy requires at least two abrupt
and two gradual interior candidates, confidence ≥0.60, and matching the
combined candidate count to the measured cadence count. No exact source
boundary order or time survives. The selected gradual fraction (fade/dip
plus dissolve hypotheses) determines the rounded native moving-dissolve
quota over raw scene boundaries. The quota is capped by independently
available safe raw handles of at least three frames; even raw-index targets,
then longer-handle and earlier-boundary tie breaks, make selection
deterministic. Remaining cuts are hard. Existing moving-image and
complementary original-audio fades retain selected raw intervals and
frame coverage. Explicit hard-cut instructions override this policy; weak
or single-family evidence retains the prior transition policy. Mixed
profiles cannot activate raw-onset adjustment, even under a hard-cut
override. Analyze only shows aggregate eligibility and a potential target;
the worker log states actual applied versus requested counts after planning.
This is bounded style adaptation, not copying transition timing or fidelity
to an arbitrary trend.

## v0.28 — shot-local same-lag contained-motion pilot

Legacy global-motion scores from unequal sample lags remain descriptive.
The optional reference motion aggregate retains only normalized median/p75
and usable/total pair support from adjacent 48×48 frames at 8 fps,
excluding recognized transition envelopes. At least four usable pairs and
60% opportunity support are required; reliable mobile reference evidence
needs median ≥0.14 and p75 ≥0.22. It is a coherent whole-image displacement
proxy, not camera velocity, direction, or trajectory. No reference sample,
motion path, or per-pair timestamp persists.

Only after canonical raw shot windows have been selected can the optional
same-lag sampler measure centered raw cores (at most 24 shots, 192 RGB
frames and 30 seconds optional analysis time). Stable, reliable shots
with a measured deficit can receive monotonic eased contained scale
within 0.94–1.0, bounded by ramp duration and holding incoming/outgoing
dissolve overlaps constant. No source selection, source-time or audio
mutation, crop, speed change, or synthesized frames. Short, already mobile,
legacy, ambiguous, unreliable and unmeasured shots, or explicit
no-motion/no-zoom instructions, receive no adaptation. Analyze reports
reference evidence only; generation decides per raw core. See
[REFERENCE_SAME_LAG_MOTION.md](REFERENCE_SAME_LAG_MOTION.md).

## v0.30 — bounded strict export upload overlap

A strict export captures original frames in serial painter order and
awaits each JPEG93 callback as before. While one immutable JPEG is being
acknowledged by the native encoder pipe, the browser may prepare the
next strict frame. At most one frame POST is in flight and one next JPEG
is prepared; the next POST is not issued until the previous accepted
index is checked. Finalization waits for the last acknowledgement.
The exact original PTS/compositor barriers, frame ordering, JPEG quality,
native audio/FFmpeg encoder and frame-count validation are unchanged.
Any capture error, rejected/mismatched acknowledgement or cancellation
aborts the native stream and discards the prepared next frame without
retrying a partial frame. This overlaps transport wait only, not video
seeks or simultaneous rendering. Measured wall-clock results must be
reported for specific source/host conditions; the overlap alone does
not establish a universal speedup.

## v0.31 — quality-gated separated reference cadence

A reliable non-rhythm reference may prefer more aggregate cadence windows
than the canonical raw-source optimizer can realize as distinct shots
because touching windows merge. One alternate native DP reuses the
preferred ordered window lengths with at least half a second of genuine
source separation. It competes against the canonical result on weighted
selection salience, poor-quality sample coverage, high-confidence
protected intervals and per-edge sampled costs. Only a bounded
quality-comparable alternative with exact source bounds and total frame
coverage is accepted. No reference frame/timestamp is retained or copied.
If evidence or footage is insufficient, the canonical result remains.
Raw-audio rhythm alignment retains the existing actual merged-duration
contract; this non-rhythm alternative does not loosen that proof.

## v0.32 — bounded selected-shot muted color calibration

The local reference analyzer adds an optional validated muted-look aggregate
from usable non-transition frames. No pixels or reference hue sequences are
persisted. When the aggregate is strongly and consistently muted, the
existing limited raw-core sampler supplies shared local RGB windows for
motion and color. A bounded deterministic candidate search compares
selected-core color statistics, clipping and retained contrast; adjacent
factor differences are limited by a dynamic-programming path. Work runs
off the async worker, checks cancellation, and either applies editable
per-clip factors or retains the conservative previous grade. Native
clip timing, original audio, transitions, containment and source references
remain unchanged. See REFERENCE_EDIT.md for scope and opt-outs.


## v0.33 — corroborated fast cadence and bounded strict decoder recovery

The reference editor can evaluate a single faster source-only plan when
repeated strongly abrupt short-duration evidence agrees with the aggregate
mean. The standard already quality-gated selection is the comparator;
the alternative must preserve raw quality and protected intervals,
have sufficient sample density, real non-overlap gaps, and improve
the aggregate median/mean pacing. Existing audio rhythm behavior is unchanged.

Strict export still uses the native original PTS index and fresh browser
frame-presentation evidence. A pending slow original decoder may wait
up to a hard 12-second deadline rather than interrupting an in-progress
seek at four seconds. When a recovery is needed, it chooses a distinct
known interval excluding the current and last observed presentation,
then confirms the intended original frame again. Missing confirmation
still aborts the export; no timer-only or proxy fallback is allowed.


## v0.34 — bounded fresh original decoder recovery

If a strict original video presentation is still actively seeking at its
hard deadline, issuing another seek on the same stalled element can
interrupt decoding again. A strict presentation failure can discard that
one failed decoder from the export-only cache and load the same original
asset once more. The fresh element must independently verify the intended
original PTS, precise readiness and the existing compositor barrier.
No retry is granted for missing or malformed timing, unsupported codecs,
or a cancelled job. A second failed presentation aborts the export.
Preview sources and the strict frame encoder are unchanged.


## v0.35 — export-only native original VP8 path

A qualifying high-resolution progressive SDR VP8 WebM/MKV asset uses a
single native decoder policy from the first export frame in Auto mode,
avoiding an intermittent browser long-GOP seek stall and any mid-asset
decoder/color switch. Browser mode retains strict rVFC original seeking.
Native VP8 mode requests the pilot explicitly for compatible sources.
A Linux FFmpeg and FFprobe seekable fd protocol are required.

The immutable export snapshot carries original packet PTS, rational time
base and validated native stream geometry. For each eligible active media
clip, an authenticated export-only frame request is bounded to the current
encoder ACK or its single permitted lookahead composition. An opposing
boundary frame is allowed only for the actual active composite transition.
The server independently derives the desired presentation index from the
clip/source timing; client index is a consistency check. File identity,
including device/inode/size/mtime/ctime, is checked before/after decode and
cache hits. A pinned regular-file descriptor, forced Matroska demuxer and
fd-only protocol avoid arbitrary file paths or external references.

A small bounded batch of original frames is decoded using exact integer PTS
selection; actual showinfo integer PTS/time-base equality, frame count,
SDR geometry, and lossless RGB8 PNG stream structure are checked. No
wrong/missing presentation is returned. One response permit spans the
image body lifetime; duplicate composition requests are refused, one
bounded in-memory batch is retained, and cancellation kills the decoder.
The browser draws that decoded original image with the normal original
video effects and matte, verifies dimensions, then revokes the Blob URL.
Preview proxy assets are never consulted. Output audio and timeline
timing are unchanged. Native and browser RGB conversion may differ; this
pilot deliberately avoids switching an eligible asset's decoder mid-export.

If a speculative multi-frame native batch times out, a single bounded
recovery attempt may seek from a nearby previously verified original cache
start (at most eight presentation indices and half a second earlier) and
decode only the exact requested frame. If that prior verified position is
unavailable, the original reduced-batch same-seek recovery remains. Both
attempts share the existing decoder budget and recheck exact PTS, image
geometry and source identity; cancellation, rejection, corruption or PTS
mismatch does not retry. No proxy/browser decoder, frame substitution or
synthesized timestamp is introduced. `EG_NATIVE_DECODE_DIAGNOSTICS=1`
optionally records bounded relative seek steps, counts, outcome and elapsed
time without file paths or media contents.

For direct imported portrait highlights, explicitly choosing the Native
original decoder enables the same bounded chronological stream transport
only for a structurally verified snapshot: one qualified local original,
4–24 contiguous exact-frame Media cores with matching Clean hard-cut
Scenes, chronological nonoverlapping original ranges, and no special
project or stock provenance. The server binds the decoder option at export
creation; no editable claim of how the timeline was generated is trusted.
Each request remains restricted to its exact active composition and source
index/timestamp/image geometry, with pinned identity, one response permit
and bounded cache. Each stream terminates at its core boundary; repeat/skip,
cancellation, timeout recovery and reaping retain existing guards. Auto
mode and the existing Reference Edit stream path remain unchanged.


## v0.36 — muted color evidence for dense abrupt cuts

When normal reference color exclusion leaves insufficient coverage,
strong repeated abrupt-only short-shot evidence can use a narrower
color-only margin. Per-detected-shot muted median/p75 and minimum
interior coverage, global muted aggregate, and unchanged gradual/mixed
abstention guard the fallback. Raw sampled color evidence is independent
from the stable-motion eligibility mask. Paired same-frame clipping,
extreme luma and contrast preservation replace independent extrema
comparison, so already clipped raw frames cannot mask a newly clipped
different frame. The constant per-clip grade, raw timing, source audio,
motion and strict original decoder contracts remain unchanged.
