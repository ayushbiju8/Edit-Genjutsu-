# Edit Genjutsu

A local-first, lightweight, agent-driven short-form video editor for Linux. Rust owns the project state, command validation, jobs, persistence and FFmpeg export; the UI is served to your existing browser and uses Canvas for the live composition. The violet workspace, editable timeline, vertical player and named AI cursors are original interface design. No Electron bundle, Python runtime, account or subscription is required for basic local editing.

**Status: v0.36 engineering preview.** Not a complete CapCut/After Effects replacement. The local rule planner creates editable scenes, graphics and captions without an AI key. The optional model planner can choose pacing, layout, theme, palette, an imported visual alias or original shape, motion and sticker text. The nine workers turn those decisions into real editable commands. FreeLLMAPI and Antigravity CLI adapters are optional; actual account quotas and model behaviour must be tested by you. Without Whisper, captions are planned text, not speech-aligned. Optional local whisper.cpp produces frame-aligned speech segments; genuine CPU inference and word-timed token grouping were verified on one original English speech fixture (not broad accuracy). The motion inspector includes real frame-relative keyframes for X/Y position, scale, rotation and opacity with editable outgoing Bézier easing. Multi-layer compositing, clip-local colour filters and fade keyframes are available, with durable multi-project undo/redo and a portable Linux archive. Existing timelines can be refined by a bounded local or configured model planner without resetting the edit. Optional local preview proxies, desktop timeline zoom and magnetic frame snapping, word-timing mode and real audio fades are included. Scene-boundary dips, bounded local visual inspection and automatic source fit, optional installed-browser headless rendering, and opt-in topic-driven reusable web visual sourcing with credits are included. It does not yet provide arbitrary effects, semantic vision-model understanding of source footage, a native GPU renderer, general-purpose agent skill execution or a complete professional feature set.

**Original video export decoder:** Auto selects the export-only native exact-frame path from the first frame for eligible HD progressive square-pixel SDR VP8 WebM/MKV (Linux FFmpeg/FFprobe seekable fd support). Browser keeps the strict compositor-confirmed original video path; Native VP8 explicitly requests the native path for eligible sources (including lower resolutions). Native losslessly delivers decoded RGB8 PNG frames from the original, verifies decoded PTS/dimensions, and never uses preview proxies. Preview remains browser-based; its color conversion may differ slightly. Unsupported source geometry, timing or codecs do not silently switch into the native pilot. See [architecture](docs/ARCHITECTURE.md).

## Run on Linux

Install Rust stable, FFmpeg/ffprobe and a modern browser with Canvas, JPEG export and your media codecs. On Debian/Ubuntu/Kubuntu, the system FFmpeg package provides both executables.

```sh
git clone https://github.com/ayushbiju8/Edit-Genjutsu-.git
cd Edit-Genjutsu-
cargo build --release --locked
./target/release/edit-genjutsu
```

Or run `./run.sh` to build if necessary, start the service and open your default browser. The launcher keeps projects under your XDG data directory. Open **http://127.0.0.1:7878**. Use the supplied sample brief or import local image/video/audio, enter a script, choose duration, select a backend and press Generate edit. To modify an existing edit rather than regenerate it, choose Refine edit and specify an instruction for the whole timeline or selected clip. All operations are validated as one transaction with one undo; invalid or stale plans leave the timeline untouched. Watch the nine logical roles and the labelled cursor overlays: each animated cursor comes from a committed real edit event. Timeline pointers follow their actual clip and preview pointers appear only when their target is on the rendered frame. Toggle Follow edits to stay with the workers, or disable it while inspecting the timeline. Cursor overlays are never rendered into the video. With local planner, text is assembled by transparent rules, not by an external model. Manual edits, frame-accurate trim/scale/motion, split, drag, undo/redo, and preview are available when the job finishes. Three composition profiles (editorial, hero and poster) change the placement of the headline, image/graphic, sticker and caption. Select a scene to edit its layout and theme; select a Media clip to swap imported assets or original shapes, or an audio clip to edit source in and gain (0–100%). The Motion worker commits actual editable keyframes to the Graphics lane. Select a visual clip, choose a property, enter a local frame and value, then click Set key. Select an existing key diamond (or navigate with the previous/next key buttons), drag a Bézier control handle to change the outgoing curve, and scrub to inspect motion. Drag clip edges inward to trim without changing the underlying animation; use the frame-step buttons or left/right arrow keys for precise seeking. Desktop timeline zoom, horizontal scroll, cursor-anchored Ctrl+wheel zoom, and magnetic clip/playhead snap support integer-frame moves and trims. Keyframes persist with the project, use clip-relative frame indices, and survive split/trim with Bézier subdivision. Select Low, Half or High preview resolution independently of the output resolution. Select 720p or 1080p export quality, or tick Automatically export after editing. For a supported local video, create an optional low-resolution proxy for preview. The original remains authoritative for export; an unsupported browser source fails explicitly rather than silently rendering reduced-quality proxy footage. Keep the browser tab open throughout frame capture. Export streams each frame from the shared Canvas compositor into FFmpeg while rendering, without staging thousands of JPEG files; the encoder applies backpressure and verifies the final frame count and dimensions. Cancel is available during capture and finalization. A bounded local decoding audit checks the actual encoded video and reports advisory near-black, low-variance and similar-frame samples; these may be intentional and never alone reject an edit. Audio assets mix from the Voice/Music/SFX tracks; absent assets mean silence. Use Audio roles to assign imported narration, a music bed and sound effects, or omit assets from automatic editing. Timeline waveforms are decoded from actual source ranges by FFmpeg. Editable audio-in and audio-out fades use the same linear envelope in preview and FFmpeg export (preview gain is sampled per visual frame; export is continuous). Select a Media clip to edit layer order, cover/contain fit, border, brightness, contrast, saturation and blur; select an overlapping clip via the layer picker. Fade presets author editable opacity keyframes.

## Topic-to-video and source research

Select **Find web media** in Assets & elements and enter an explicit public topic. The keyless Commons image path, with Openverse discovery fallback, finds conservatively licensed stills, rechecks original metadata and hashes, and can import and generate an edit scoped to those selected assets. The keyless Wikimedia Commons silent-video selector searches original VP8 WebM files only; explicit official single-video-stream metadata must pass before download, followed by original digest and local frame validation. The optional Pexels API (your own EG_PEXELS_KEY) searches bounded silent stock-video variants; accepted originals have one validated video track and no audio. Optional YouTube metadata search (EG_YOUTUBE_KEY) provides actual reference links when configured, not YouTube imports. Without the key, a manual reference search link is available. Keep the generated source-credit sidecar when publishing; automatic metadata is not a guarantee of every third-party right. Read [web sourcing](docs/WEB_SOURCES.md), [stock footage](docs/STOCK_VIDEO.md) and [YouTube references](docs/YOUTUBE_REFERENCES.md).

With the **Local planner** and an explicitly selected all-photo web scope, the editor now creates a source-grounded showcase: every chosen image appears, different images alternate without adjacent repeats, a single photo is held continuously, and gentle editable still-image movement preserves the full frame by default. A softly blurred, dimmed source-colour backdrop fills unused space instead of flat black bars and is editable in Media effects. This scoped photo path deliberately uses clean photo presentation rather than applying a generic local template preset; an explicit fit request still takes precedence. Only the supplied topic becomes an opening title; the editor does not make up facts from photo labels or add placeholder captions and decorative slogans. Reusing a small image set for a long edit is still a visual montage, not a researched factual explainer or semantic understanding of the photos. Mixed stock-video selections, unscoped editing and configured model planners retain their previous behavior. Keep the generated source credits.

In the Scene inspector, choose a frame-counted **dip to black** or **dip to white** centered at an adjacent, contiguous cut; the director can also plan a dip. It covers the entire composite without changing source timing. Short adjacent scenes clamp its span, and gaps/ambiguous overlaps disable it. [Local visual inspection](docs/VISUAL_INSPECTION.md) measures actual source samples and may recommend contain fit; local automatic generation uses bounded metadata-only aspect probes. No semantic recognition or sample data is sent to an external model.

For a saved edit, the optional [headless export CLI](docs/HEADLESS.md) reuses your installed Chromium/Chrome, local FFmpeg and the same Canvas compositor, rather than requiring you to keep an interactive browser tab open. Python 3 is only required for this optional CLI, not basic editor use. No browser runtime or paid service is bundled.

## Portable Linux package

Build a local distributable bundle:

```sh
./scripts/package-linux.sh
```

The archive contains only the compiled editor, launch script and documentation. It uses your existing browser and system FFmpeg/ffprobe; Rust/Cargo is required only on the build computer. Extract the archive and run ./run.sh. The default executable is built for the host architecture and glibc. To build a static x86-64 musl variant without a glibc runtime requirement for the editor itself, install the local musl C toolchain (for example musl-tools), then:

```sh
rustup target add x86_64-unknown-linux-musl
EG_TARGET=x86_64-unknown-linux-musl CC_x86_64_unknown_linux_musl=musl-gcc CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=musl-gcc ./scripts/package-linux.sh
```

The archive includes dependency notices and Rust copyright files when available. Python 3 is needed on the build computer for collecting notices and on the target only for the optional headless CLI. The host still needs its own compatible browser, FFmpeg and ffprobe. Optional AI/Whisper models and imported media are not included.

## How the workers use AI

A single optional director request creates a structured scene plan. The nine named worker roles apply and verify real project commands locally; they are not nine independently billed LLM sessions. Independent caption and motion work can run concurrently, while timeline writes are serialized and ordered. Local mode uses no external LLM request. Model mode uses your configured FreeLLMAPI key/model or the explicitly enabled Antigravity CLI, not both. A gateway error such as HTTP 429 stops generation before resetting the current edit; there is no automatic paid fallback. The shared-planner smoke test verifies zero gateway requests in local mode, one in a successful model-mode generation, all nine actual worker roles, and no retry or timeline mutation on a synthetic quota failure.

## Optional AI

Use **your own quota**; never add a credential to git. Enable only models/providers whose free pricing and terms you've verified. The app does not automatically fall back to a paid provider.

```sh
export EG_LLM_URL=http://127.0.0.1:3001/v1
read -rsp 'FreeLLMAPI key: ' EG_LLM_KEY; echo
export EG_LLM_KEY
export EG_LLM_MODEL='YOUR_VERIFIED_FREE_MODEL_ID'
./target/release/edit-genjutsu
```

For Antigravity, install/authenticate the official CLI locally first, confirm your quota and disable paid credit overage in its settings. Try a small synthetic headless prompt before enabling it.

```sh
agy --version
agy usage
export EG_ALLOW_AGY=1
./target/release/edit-genjutsu
```

Antigravity receives the brief and returns a constrained scene-plan JSON. Both optional external planners receive the brief, requested duration, and up to 30 visual asset aliases with type and duration by default; filenames are included only when you explicitly tick Share visual filenames with AI. FreeLLMAPI can additionally receive explicitly approved imported skill text/references for that run (see Skills library below). No local media bytes, file paths or actual asset IDs are sent. Local matching can use names without transmitting them. Invalid aliases and unsupported creative settings are rejected before the project is reset. Old providers that return only headline/detail still work with defaults. The local planner is deterministic and may use original procedural graphics rather than footage. No generative image/video service is included. The editor uses its own Rust commands to apply the changes. No credential extraction, screen automation or quota bypass. The CLI runs in plan mode in a disposable working directory. It does not directly edit the video or receive local media. It may still access tools exposed by your CLI configuration: keep built-in/other MCP tools disabled for this workload and review its settings. With an API-key session, Gemini API quota is separate from signed-in Antigravity credits. The adapters do not verify that an upstream model is free, so configure only known-free models.

Sources: [FreeLLMAPI](https://github.com/tashfeenahmed/freellmapi), [Antigravity headless mode](https://antigravity.google/docs/cli/headless/), [FFmpeg](https://ffmpeg.org/documentation.html).

## Review and improve an edit

Use **Improve edit** to review conservative source/repetition or static-photo-motion proposals before applying an undoable change. Motion polish is limited to qualifying cover-fit still images and requires explicit approval of a modest extra crop. Final export's Creative review shows measured visual and audio advisories; these are diagnostic signals, not an aesthetic score. See [Photo-motion polish](docs/AUTO_POLISH.md) and [Creative review](docs/CREATIVE_REVIEW.md).

## Make a Data Story from reviewed comparable values

Choose the local **Data Story** theme for two to four comparable numeric
rows using one metric and common unit. Enter the values in the review
form or import a small local JSON file, supply a source title for each
row, and explicitly review the exact data. The native planner makes
editable value cards, original motion and a zero-based comparison
chart with exact supplied numbers. An optional local Piper voice can
narrate the authored scene scripts before automatic export.

This workflow uses **user-supplied, not independently verified** data;
the app does not fetch the supplied source URLs or claim that the
values are current, independently researched, or comparable without
your review. Source titles and optional public HTTPS URLs are recorded
in the project and the export credits. The sidecar warns if the original
chart or row cards no longer match the reviewed input. It does not verify
other edits or source truth. Never paste private/authenticated
URLs or credentials. Data Story uses vertical 9:16 format; it requires
enough duration for all rows and may cap surplus time rather than add
unsupported filler. For public topic research, use Fact Explainer; if name search is unavailable,
explicitly enter a known exact Wikidata QID as a separately approved lookup.

### Optional row-specific illustrations

Import local images you own or are authorized to use. In the Data Story
review, explicitly select an illustration for each desired row; unrelated
images are not chosen automatically. Changing the mapping invalidates the
review. The native planner preserves each image's aspect ratio and the
exact reviewed values, labels illustrations as user-selected, and records
the association in source credits.

## Make a Research Comparison from reviewed public quantities

Choose **Research Comparison**, enter two to four exact public Wikidata
entity QIDs, approve one bounded official API lookup, and select a common
supported quantity from the returned candidates. Review the full exact
values, source statements, units, and revisions before generating. No
automatic retry, name guessing, unit conversion or independently verified
factual claim is made. The native timeline contains editable value cards,
a zero-axis chart and optional locally generated Piper narration. A
missing, ambiguous, mismatched-unit or incomplete comparison is refused
rather than estimated. This workflow is distinct from manually entered
Data Story values and does not upload footage or use a paid model.

## Edit your footage using a reference

Import an authorized reference video and distinct raw footage, choose **Reference Edit** with the local planner, then authorize analysis. Genjutsu measures broad cadence, motion, orientation and color and uses those aggregates to choose native raw-source cuts and editable effects. Strong mixed transition evidence may target an unordered proportion of native moving dissolves and hard cuts, limited by available raw handles; explicit hard cuts override the mix. Raw original audio is optional; when strong reference cut/onset coupling is measured and no mixed transition policy applies, the bounded hard-cut planner may align cuts to the raw audio’s own transients. Reliable same-lag coherent-motion evidence can guide up to 6% eased, contained scale movement only on eligible stable raw-shot cores; it does not estimate camera speed, crop, retime, or copy motion paths. Say “no motion” or “no zoom” to disable adaptation. Repeated strongly abrupt short-shot evidence may test a faster genuine raw-cut alternative against the already quality-gated edit; sparse raw sampling, protected moments or poor source quality retain the standard edit. Corroborated dense hard-cut references can recover sufficient muted-color evidence without changing the motion or rhythm analysis. Strong consistently-muted reference evidence can also select bounded per-shot exposure, contrast and desaturation, checked against sampled raw-shot detail and clipping and limited across adjacent scenes. Say “no grade” or “original colors” to retain raw colors. Reference clips, music, exact captions and logos are never copied. See [Reference Edit](docs/REFERENCE_EDIT.md) for supported inputs and honest limits.

## Research a public topic into an editable Fact Explainer

Select the local **Fact Explainer** theme and **Research public topic**. Review the exact Wikidata entity and supported source values; the native planner creates source-attributed, editable cards and exact narration scripts without inventing facts. Optional licensed Commons photos and configured local Piper narration can run before automatic export. Source credits are saved alongside the MP4. See [Fact Explainer](docs/FACT_EXPLAINER.md) for source limits, review and optional voice setup.

## Extend editing with local skills

Open **Skills** beside Creative direction to add an authorized Agent Skills-style `SKILL.md`, folder or ZIP. Search/review the local library, select up to two instruction guides, choose the configured FreeLLMAPI planner and explicitly approve sharing their reviewed text for that run. Generate and Refine still accept only validated native edit plans. Scripts/other binary assets are inventoried, not executed; arbitrary imported instructions are not supported by the deterministic Local planner or Antigravity CLI. Use an authorized external agent's own connector for marketplace-only skills. See [Skills library](docs/SKILLS.md) for compatibility and safe import.

## Optional MCP agent control

For agents with the supported stdio MCP handshake, run the editor with `EG_ALLOW_MCP=1`. Register the built binary using the argument `--mcp`. For example, with the documented Antigravity CLI syntax and your actual checkout path:

```sh
EG_ALLOW_MCP=1 ./target/release/edit-genjutsu
# in a separate terminal, after you have signed in:
agy mcp add edit-genjutsu -- /absolute/path/to/Edit-Genjutsu-/target/release/edit-genjutsu --mcp
```

The local tool server can read the current project, apply a revision-checked clip edit as a named worker, refine the current timeline with an atomic bounded plan, start/cancel the editor pipeline and request an export while the browser tab is open. Its output is restricted to JSON-RPC over stdio; it cannot execute arbitrary commands. The server is verified with the local mock client, not yet against a live Antigravity account. Configure only the MCP clients you trust, because they can inspect your project and make edits. By default MCP is disabled.

## Automatically edit an imported video

1. Import your original MP4, MOV, WebM or MKV.
2. Keep **Local planner** selected and enter a source-editing brief such as `Edit this video. Birthday video.`. With one local video, **Classic** automatically uses the footage editor for a clear source-editing request. You can also explicitly choose **Highlights · imported video**. If several videos are imported, choose the specific recording in **Footage source** instead of relying on import order.
3. Press **Generate edit**. Check **Automatically export after editing** before generating if you want the opened browser to render the saved timeline immediately; otherwise preview the timeline and Export when ready. No manual timeline or trim entry is required.

The local analyzer samples the original and uses measurable image changes, brightness/detail and, where available, audio energy to select chronological source ranges. The duration selector is an upper limit; a highlights edit can be shorter, never pads with generic scenes, and preserves an uncut source range if requested. The timeline contains real, independently editable Media, Scene, title and original-audio clips. By default, a source edit uses a matching landscape or portrait canvas and contains the entire selected frame rather than cropping faces or groups to fill it. It does not identify people, recognize birthdays, choose lyrics, or claim to transcribe what happened; a birthday title is triggered by the brief, not by the footage. Source video is unchanged, and the completed timeline is saved in one undoable revision.

For an explicit local **Highlights · imported video** edit, select **Portrait short (9:16) · subject-safe framing** to create a vertical version directly from the original. No reference video or external AI service is required. The portrait preset targets the selected duration up to the original's available frames; it does not repeat or retime footage. For supported, explicitly named subject topics, an optional configured local detector can guide selection; exact source-core focal tracking and successful local source-text clearance are required before a crop is applied. Uncertain or unsupported crops retain the whole original, and a requested wide ending stays wide. A completed original source-change scan can be reused only within the same direct portrait analysis after identity and exact timing-grid checks; every selected core still requires its own local focal and source-text evidence. Without the optional detector or OCR, full-context framing remains available. For verified zero-origin, square-pixel, unrotated single-stream VP8 WebM/Matroska, the same five original source-text sample frames are decoded together to reduce repeated seeks; each actual PTS, image size and raster is still checked, and any uncertainty retains context. On the verified batch route with the locally tested Tesseract 5.5.0, up to five exact images per grayscale/white representation can be recognized together using a bounded in-memory uncompressed TIFF, disabled adaptive learning, and strict output-page identity/geometry checks. Any uncertain result retains context. Other versions retain unchanged individual recognition; the whole source-text check still stops after 25 seconds, with no reduced evidence or retry. For explicit hard-cut portrait edits, up to six nearby original-window proposals can be checked for otherwise unreadable interior cores. An alternative is accepted only with meaningful independently verified subject-size gain, source quality and protected-range clearance, and successful local OCR; the previous approved crops, first and last shots, durations, and chronological nonoverlap remain unchanged. No alternate is selected simply because a valid crop failed text clearance. If a separately configured optional local YOLOX-s model is available, an explicit hard-cut person portrait edit may independently recheck up to three unreadable interior original cores without changing their source timing or moving approved crops; source-cut, complete focal and source-text checks still apply. This optional model is not included in the base archive. Its independently verified same-core text check can add a fixed white border around the thresholded representation without changing original pixels, then map every recognized box back to original coordinates; any box crossing the border or other verification uncertainty keeps context. Optional recovery divides the existing 20-second recognition allowance between its two required representations, within the unchanged 25-second total text-check limit; a cancelled or timed-out local child is stopped and reaped before another child can launch. For silent hard-cut edits explicitly preserving the wide ending, a missing-person penultimate core may retain a short full-context entry and independently reveal a verified closer suffix without skipping, repeating, or retiming any source frames. The separate final wide context is unchanged; uncertain tracking or text clearance keeps the whole original core. For an explicit silent subject-first hard-cut brief asking to keep the final context, a positively measured weak and long ending may retain at least 1.2 seconds of the full original wide view at its exact endpoint, transferring only 1.2–1.4 seconds to one independently verified, visually distinct unused earlier source interval. Exact total duration and earlier approved source ranges/crops are preserved. The new interval must clear chronology, protected spans, source continuity, quality, distinct boundaries, complete subject tracking, and local OCR; uncertainty leaves the previous plan unchanged. The portrait preset does not add the generic Highlights title over the picture; brief-directed birthday effects remain editable. The original Highlights preset is unchanged.

Highlights automatically use short moving-video cross-dissolves at source jumps when enough unused pre-roll is available. The incoming Media clip overlaps the previous one and has editable opacity keyframes; the matching original audio uses complementary linear fades. The selected core cuts and output duration do not change. Birthday, memory and smooth briefs use slightly longer dissolves; fast/action briefs use shorter ones. Say `hard cuts` or `no transitions` to keep direct cuts. Adjacent source ranges or gaps too short for a valid dissolve stay direct, and uncut edits do not add transitions. No frozen opposing frame or invented footage is used.

Supported input is bounded to 200 MB and five minutes for analysis, with a two-minute bound when the video contains original sound. Audio is extracted and aligned locally to the selected intervals; no external planner, transcription request, cloud upload, or synthetic music is required. An unsupported input, ambiguous source, extraction failure or cancellation does not replace the previous timeline.

## Optional local speech recognition

Install [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and download a compatible quantized model. Set `EG_WHISPER_MODEL` to its local file path and optionally `EG_WHISPER_BIN` to your `whisper-cli` executable. Import narration and choose Narration in Audio roles (the first imported audio is the default, which you can change), plus a short script. The captions worker converts narration to 16 kHz mono WAV with FFmpeg and invokes Whisper locally, then validates the JSON segment times and writes editable captions. Review its accuracy and alignment. A CPU-only whisper.cpp v1.9.6 with a tiny.en-q5_1 quantized model correctly transcribed one original 2.965-second English speech fixture in the integrated release. The optional model is approximately 31 MiB and is not included in the package. Audio roles includes a word-caption mode that requests Whisper full token JSON. Only actual token timestamps are grouped and snapped to the frame grid; absent or unusable offsets fall back to segment timestamps, and failed recognition falls back to marked planned text. Timing accuracy varies by model and language.

## Optional local voiceover
Install a local Piper executable and a licensed English eSpeak ONNX voice with its matching configuration, set absolute `EG_PIPER_BIN` and `EG_PIPER_MODEL` paths, and restart the editor. Use **Voiceover** in Assets to explicitly speak a short supplied paragraph at a chosen timeline range. Generated synthetic WAV and Voice clip are saved together as one undoable edit; existing voice overlaps are refused. No bundled model, network request, paid service or automatic narration. See [offline voiceover](docs/VOICEOVER.md) for setup, supported configurations and real integration testing.

## Project data and safety

Data lives in `.edit-genjutsu/` by default (or set `EG_DATA` to a private absolute folder). Originals are copied during import; committed projects use atomic JSON replacement. The project picker creates and opens independent named projects. Up to 64 undo and redo snapshots per project survive restart. Existing single-project data is migrated without deleting the original. Read [local project storage](docs/PROJECTS.md) before moving data. The app binds only loopback and rejects other Host headers; writes require a per-process token. Do not expose the port publicly. Keep large media and exports on a disk with adequate space. Media uploads are limited to 200 MB; short projects 5–60 seconds through automatic generation. Export uses one temporary MP4 per active job; only verified output is moved into the exports directory. No per-frame files are staged. Cancelling tears down the encoder and removes temporary output. A stalled capture is reaped after approximately two to three minutes without progress. Do not close the browser during export. The editor now locks EG_DATA for one process at a time and, after a successful startup lock, cleans only recognized abandoned frame-job scratch (empty generated UUID folders or a regular render.mp4). Unexpected files, symlinks, projects, originals and completed exports are preserved. Stop all older versions of the editor before starting this version (older builds do not take this lock). The retained .workspace.lock file is normal: the operating system releases the lock when the app exits, so do not delete the file.

## Architecture and verification

See [architecture](docs/ARCHITECTURE.md), [local project storage](docs/PROJECTS.md), [refinement contract](docs/REVISION.md), [clean Linux QA and retest report](docs/QA_REPORT.md), [upstream baseline](docs/BASELINE.md) and [verified test results](docs/TEST_RESULTS.md).

```sh
cargo test --locked
cargo build --locked
python3 tests/smoke.py
python3 tests/provider_smoke.py
python3 tests/mcp_smoke.py
python3 tests/short_media_smoke.py
python3 tests/export_cancel.py
python3 tests/projects_smoke.py
python3 tests/audio_smoke.py
python3 tests/revision_smoke.py
node --test tests/*.test.mjs
node --check web/app.js
# Optional fixed-input export benchmark (requires Pillow)
python3 tests/export_benchmark.py target/debug/edit-genjutsu
```

Smoke test uses synthetic frames and no external AI account. For the visual workflow install Python Playwright and Pillow, then run `EG_CHROMIUM=/path/to/chromium python3 tests/browser_smoke.py`. This fixture verifies real imported imagery in a 30-second export, not just a file header. Run `EG_CHROMIUM=/path/to/chromium python3 tests/keyframes_browser.py` for the shorter test of worker-authored keys, draggable Bézier controls, frame stepping, trim+undo, and exported motion. Run the creative browser test (tests/creative_browser.py) with the same EG_CHROMIUM setting to verify mock-model creative settings, privacy controls, manual layout/asset/audio edits and rendered media placement. Additional real-browser tests cover project switching (projects_browser.py), audio roles and waveforms (audio_browser.py), layers/filters and export parity (effects_browser.py), and cursor movement (presence_browser.py). See docs/TEST_RESULTS.md. Rendering performance depends on your laptop and codecs. No dedicated GPU is required for the basic 2D workflow, but 1080p export is CPU-intensive.

## License

Independent source code is MIT. FFmpeg, browsers, models and other dependencies have separate licenses. Use only media you own or are authorized to edit; do not distribute copyrighted sample clips or tracks.
