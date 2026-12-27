# Verification — 2026-12-26

The code is an engineering MVP, tested on the cloud Linux development host (9 reported CPU cores, 9.7 GiB RAM, no dedicated GPU verified). Rust 1.101.0 and FFmpeg 7.1.6. Browser test used Chromium headless 158.0.8127.0, on a synthetic, private fixture. This is not a measurement on Ayush's physical laptop or a claim of commercial-editor parity.

| Test | Result |
|---|---|
| Cargo unit tests | 5 passed: atomic invalid edit, revision, local planning, strict provider JSON, Whisper segment parser |
| Backend integration | Passed: loopback write auth, all nine roles, stale revision rejection, manual edit, undo/redo, ordered JPEG frame upload, FFmpeg encode and frame verification |
| FreeLLMAPI and Antigravity adapters | Local mock gateway + mock CLI passed. No live account call, credentials or credit consumption. |
| MCP | Local stdio handshake, tool list, read/commit, worker attribution, stale-revision rejection, export-request event passed |
| Browser editing and export | 30-second test passed before the MCP UI-presence extension: 21 editable clips, 52 events, no browser JS errors; import, edit, undo and real Canvas export |
| Export validation | H.264 1080×1920, 30 fps, exactly 900 frames, AAC, video and audio both 30 s, 2,589,764 bytes. Full FFmpeg decode passed. |
| Media regression | An initial test exposed a stray canvas clipping path: fixed. Checked the repaired 30-second sample visually and exact sample pixels: image centre (186,238,87) and purple region (88,50,113), matching the imported synthetic fixture. |
| Rendering time | 282.89 s elapsed for that 30-second debug-build/browser export while other compilation was in progress; this is not an isolated speed benchmark and should not be extrapolated without testing the laptop. |

No copyrighted reference footage/audio, personal media, accounts or secrets are included in the repository. Test tone is a synthetic technical signal, not a production soundtrack. The browser test code reproduces the fixture. The optional local Whisper CLI and signed-in Antigravity integrations need real installation/account checks before declaring them verified. The MCP bridge's command protocol was verified against a local mock client, not an actual Antigravity client. The latest feature additions need physical Linux testing and a release performance benchmark.

## Editable motion milestone (v0.2)

| Test | Result |
|---|---|
| Rust and JS motion tests | 9 Rust tests and 4 Node tests passed, including cubic easing, exact split continuity, trim rebasing, range validation and deterministic sampling. |
| Backend / provider / MCP regression | All three integration scripts passed, including revision-aware incremental polling, undo/redo, actual FFmpeg encoding and mock provider/stdio MCP integration. |
| Browser motion editing | `tests/keyframes_browser.py` passed: generated worker keys, editable position keys, draggable Bézier handle, frame stepping, trim and undo, zero browser JS errors. |
| Render parity | Five-second 1080×1920 test, 150 frames at 30 fps, full decode; measured horizontal displacement in preview 149.9 px and decoded export 148.3 px at comparison resolution. |
| Export elapsed time | 25.7 s on this cloud host for this particular five-second synthetic debug-build scene. Not representative of arbitrary footage or laptop performance. |

No live AI provider or physical laptop was used. The new motion layer shares the Canvas evaluator between preview and export, rather than approximating motion with pre-rendered animations. Full low-spec performance validation, richer creative tools, and real account integrations remain outstanding.

## Streaming export and adjustable preview (v0.3)

Verified on the same cloud Linux host class, Rust debug build, FFmpeg 7.1.6. Physical laptop and release-build profiling remain outstanding.

| Test | Result |
|---|---|
| Rust and JS regression | 9 Rust and 4 JS tests passed; backend, mock provider and local MCP integration passed. |
| Browser motion regression | Real preview resolution switches (270×480, 540×960, 810×1440), worker keys, drag curves, frame stepping, trim/undo, 720p stream cancellation and successful 1080p retry. No staged JPEG files or orphaned scratch output. 150 frames decode successfully; matched preview/export motion 149.9/148.3 px. Five-second export elapsed 10.3 s. |
| Full browser export | 30-second original synthetic image and test-tone fixture: 21 editable clips, 52 worker events, 1080×1920 H.264, 900 frames, AAC, full decode, expected media sample pixels, no browser JS errors. Export elapsed 94.96 s. |
| Final verification cancellation | Real 150-frame FFmpeg encode then a controlled delayed ffprobe invocation: cancellation took 0.006 s, returned HTTP 409 to the finish request, no partial output remained, next export accepted. Tests the final-verification cancellation window; the image-stream cancellation is separately tested in the browser. |

### Fixed-input pipeline comparison

`tests/export_benchmark.py` supplied identical pre-encoded 150 JPEGs (87,422,608 bytes, 1080×1920, 30 fps, five seconds) to the previous v0.2 debug build (98db3e2) and the streaming debug build on one cloud host, two sequential trials each. Both outputs were 360,108 bytes, 150 frames and fully decoded successfully. Time excludes fixture generation and full decode check. Peak scratch size was sampled every 25 ms; transient output filesystem buffers are excluded. Browser compositor, actual laptop RAM, thermal behaviour and real video decoding are not measured.

| Metric | v0.2 file sequence | v0.3 streaming |
|---|---:|---:|
| Median start-to-verified-output | 4.855 s | 3.827 s |
| Trial times | 5.504, 4.206 s | 3.779, 3.875 s |
| Peak scratch bytes | 87,422,608 | 360,108 |
| Peak staged JPEG bytes | 87,422,608 | 0 |

For this fixed-input workload, elapsed time decreased by 21.2% and observed scratch storage by 99.6%. This is a small synthetic comparison, not a general claim about all exports; preview drawing, real media seeking, browser load, and laptop speed will affect results. Lower preview setting draws one quarter as many pixels as the default half-resolution preview (270×480 versus 540×960), without changing project coordinates or output resolution.

## Creative direction and media selection (v0.4)

All tests below used local synthetic media and mock provider responses, not a paid or signed-in model.

| Test | Result |
|---|---|
| Rust / JS | 12 Rust and 4 JS unit tests passed, including weighted integer-frame allocation, semantic filename matching, alias validation, legacy plan defaults and provider inventory privacy. |
| Provider and MCP regression | Local FreeLLMAPI and Antigravity mock tests passed. Local stdio MCP handshake, scoped edits, stale revision rejection and export request passed. |
| Creative browser regression | Mock-model plan drove three different layouts, pacing weights, colours, explicit asset selection, procedural graphic selection, motion keys and sticker labels. Default request omitted filenames, paths and actual IDs; explicit UI opt-in included filenames. An invented alias was rejected without modifying the existing project. |
| Real editable controls | Changed scene layout and actual imported media from the inspector, verified their preview pixels, then undid both edits. Changed audio source in and gain to 0.4, measured decoded AAC RMS ratio 0.420 relative to the original synthetic tone. |
| Creative export | 5 s, 720×1280, 150 H.264 frames + AAC, full decode, correct selected red/blue synthetic imagery at the two designated layout positions, zero JS errors; 7.3 s elapsed on the final cloud fixture. |
| Short media | Imported a real 0.7 s synthetic WebM; three source selections stayed within source bounds, three procedural fill clips covered the remainder, all 150 timeline frames were contiguous. This test checks source timing and selection, not browser decoding of that video. |
| Full browser regression | After layout and save-lock changes, 30 s, 1080×1920, 900 frames + AAC, 21 clips and 52 events, full decode and expected sample pixels; no JS errors, 79.32 s elapsed. Subsequent minor cursor-position and gain-range updates were verified by the short creative/motion tests. |

The model contract is constrained creative direction, not unrestricted autonomous editing. Asset decisions use aliases and optional metadata, not image understanding; local matching uses filename tokens. Actual Antigravity and FreeLLMAPI accounts, arbitrary source codecs, local Whisper transcription, and physical laptop performance remain unverified. Preview and output share one renderer; manual changes use a serialized save/revision refresh to prevent rapid key edits overwriting each other.

Final short motion regression: 150 frames, 11.8 s, preview/export movement 149.9/148.3 px, no JS errors, including cancellation and restart.

## Parallel integration milestone (v0.5)

Four independent development workstreams were merged into a single Rust/Canvas release and tested on one cloud Linux host; no additional runtime framework was introduced.

| Test | Result |
|---|---|
| Rust and JavaScript | 19 Rust release unit tests and 12 JS unit tests passed, including durable project migration, audio ranges/roles, caption frame grid, validated media effects, motion curves, and target-aware cursor geometry. |
| Project storage | Real API migration from legacy JSON, independent media/timeline access, stale revision rejection, switch blocking during jobs, persisted active project and undo/redo after process restart all passed. Real browser picker, new-project dialog, second-tab refresh and restart also passed. |
| Imported audio | Actual local WAV decoding returned 144 waveform peak buckets preserving silence and loudness in source ranges. Explicit Voice/Music/SFX and mute/ignore choices, gain validation and browser waveform paths passed. Invalid roles/ranges rejected. Only imported sound used. |
| Genuine local ASR | CPU-only whisper.cpp v1.9.6, quantized tiny.en-q5_1 model (~31 MiB), transcribed original 2.965 s machine-spoken English fixture “the quick brown fox jumps over the lazy dog.” correctly in integrated editor. Verified speech-aligned caption event and frame-bounded timestamps; no failed workers. Full multi-stage speech/audio test took 12.782 s including two editing runs and waveform checks. This validates one original utterance, not general accuracy or word-level alignment. |
| Layer effects | Actual browser selected/reordered overlapping media, applied contain geometry, saturation/brightness, and authored exact fade keys. 60-frame 720p export matched decoded preview samples at frames 0, 7, 15, 59; mock Assets worker applied requested grade; no JS errors. |
| Animated presence | Corrected final release processed 48 actual worker commit targets; browser verified at least two simultaneously painted named cursors, real in-flight CSS transitions, timeline target bounds, off-scene preview suppression, follow hold, no historical replay and no JS errors. |
| Motion and creative regression | Final release 150-frame 1080p motion export verified movement 150.7/148.4 px preview/export; trim/undo, frame step, export cancel/restart and editable keys passed. Final release 150-frame 720p creative export decoded correct planned assets and layouts; measured AAC gain ratio 0.420. No JS errors. |
| Additional backend regression | Auth, revisions, nine roles, FFmpeg frame verification, both mock providers, local stdio MCP, short WebM timing and final-verification cancellation passed. No live account credentials used. |
| Portable packaging | Baseline v0.4 source was 259,865 bytes (77,497 compressed); optimized x86-64 executable 5,886,536 bytes. Integrated v0.5 optimized binary 6,179,048 bytes; initial portable compressed archive 2,658,170 bytes. Archive unpacked and started without Cargo on PATH, served the UI and generated 12 clips locally. Requires compatible glibc (this build GLIBC_2.39), existing browser and system FFmpeg/ffprobe. Imported media and optional speech model are separate. |

The integrated release remains a lightweight local engineering MVP. Actual user hardware, live paid/free hosted model quotas, real-world multi-codec video seeking and advanced effects/creative QA need further testing. No copyrighted media, personal reference footage, model weights, third-party application accounts, or user secrets were pushed.

Final integrated 30-second browser regression: 21 clips, 52 genuine worker events, 1080×1920, 900 H.264 frames + AAC, complete decode and expected imported-media pixels, zero JS errors. Elapsed 88.35 s under concurrent development/test workload; not a laptop speed benchmark. A separate local Linux process-only memory spot check measured 4,956 KiB idle backend RSS and 5,420 KiB after creating a 12-clip edit; browser, FFmpeg, Whisper, OS cache and other processes are excluded.

A genuine Chromium compositor capture additionally recorded 41 unique displayed frames in 5.30 s (~7.7 sampled frames/s), not an application playback-rate measurement. No interpolated capture frames. The visible animated cursor test verifies actual transition motion independently.

## Advanced local editing and static Linux compatibility (v0.6)

The four independent workstreams were integrated into the same lightweight editor. All tests use original synthetic imagery, video, speech and technical audio signals, or local mock provider responses. No real account keys or personal media were used.

| Test | Result |
|---|---|
| Rust and JavaScript | 26 Rust optimized-profile unit tests and 20 JS tests passed, covering atomic revision scope, aliases, word-offset grouping, clip fades, proxy metadata/path bounds, decoded QA analysis, timeline zoom/frame snapping, and prior regressions. |
| Real iterative refinement | Local rules and mock model changed existing clips with alias-only metadata, no reset or deletion. Invalid, stale, cancelled and out-of-scope plans left the project intact. One undo/redo restored the whole batch; real committed worker events targeted the modified clips. Browser Refine dialog and selected-clip scope passed; stdio MCP refinement also passed. No live provider call. |
| Real moving video and proxy | Imported original 960×540 synthetic 30 fps 2 s WebM with 60 distinct moving marker frames. Created an actual local 640×360 VP8 preview proxy. In repeated forward/backward seeks, source/proxy canvas marker centroids at timeline frames 14/29/44/0 differed by less than 0.06 px. All 45 720p export Canvas draws used the original source URL with correct 0.2 s source offset and frame timestamp; decoded exported frames 0/14/29/44 matched expected markers. Full decode, 45 frame count, source SHA unchanged, range serving, cancellation cleanup, cross-project URL isolation and reopening cached proxy passed; no JS errors. An initial fixed-time test could inspect the display before a staged frame was published; actual-pixel bounded waiting and an independent backward decoder test resolved this test race. |
| Real speech timing | CPU whisper.cpp v1.9.6 with tiny.en-q5_1 transcribed the original 2.965 s English fixture exactly. Word-timing mode used genuine full-JSON lexical token offsets, emitted eight frame-snapped groups (first two short tokens coalesced), preserved natural gaps, and did not invent offsets. Browser role and word-timing controls and real waveform paths passed. This is a one-utterance check, not general word-alignment accuracy. |
| Audio fades | Browser inspector saved 1 s fade-in, 1.5 s fade-out and 0.65 gain. Actual HTMLAudio preview gain measured 0.362, 0.650, 0.301 at 0.567, 2.133, 4.300 s respectively. Decoded 720p AAC relative RMS at early/plateau/late intervals was 0.131/0.650/0.111, matching the intended linear envelope within test tolerances. Preview frame sampling and export's limiter can cause small differences. |
| Timeline/presence | Real desktop timeline at 2× width, Ctrl+wheel zoom anchor, horizontal scroll, exact frame navigation, +12-frame move, +5-frame inward trim, snapped boundary frame 112, delete and undo/redo passed. 73 genuine worker cursor samples remained within actual visible targets on the scrolled timeline; geometry-only changes re-anchored stationary targets without simulating worker movement. No historical replay or JS errors. |
| Decoded QA | 5 s synthetic black/purple JPEG fixture exported and actually decoded into ten bounded grayscale samples. Near-black and low-change flags matched expected fixture structure; valid intentional black/static video remained publishable. Invalid decode is rejected; audit timeout is advisory. The prior final-verification cancellation test also passed. |
| Native regressions | Project migration and independent asset access, busy-job switch locks, saved undo history, real FreeLLMAPI/Antigravity mocks, stdio MCP, short video timing, 150-frame 1080p motion export (150.7 vs 148.4 px preview/export movement), 150-frame 720p creative export and decoded audio gain 0.400 passed. No JS errors. |
| Packaging | Optimized native x86-64 executable 6,591,432 bytes. Separately built static musl x86-64 executable 6,724,080 bytes; ELF is static PIE and has no dynamic NEEDED libraries. Third-party Cargo notices and Rust library copyright files are included in portable archives. This removes the editor executable's GLIBC_2.39 dependency, but FFmpeg, browser and optional Whisper still require the host's compatible installations. |

The preview proxy is optional/manual per local video up to 300 s, with a 640-pixel long edge at nominal 30 fps, 64 MiB maximum output, 512 MiB derived cache budget and one local encoder job. Source timestamps may vary across VFR codecs; the real test verifies a known 30 fps fixture, not arbitrary video. Strict export never substitutes the reduced-quality proxy. Refinement is constrained and transactional, not unrestricted agent automation; semantic analysis of footage and live provider/laptop checks remain outstanding.

Static musl integrated binary regression: both mock provider adapters and stdio MCP refinement passed, as did generated edit/export with decoded visual audit, and browser project switching/restart. A full static-release browser test generated 21 clips and 52 worker events and exported 900 actual 1080×1920 H.264 frames with AAC; full decode and expected imported-image pixels passed, zero browser JS errors. Elapsed 130.11 s while other development tests/builds were active, not a performance comparison. Independent clean-build/install and exploratory QA is a separate follow-up, not a claim that every feature has been tested on the intended laptop.

## Independent installation QA and fix–retest loop

A QA agent independently compiled and installed the native Linux package from a fresh checkout rather than exercising the development checkout. Round 1 found seven reproducible defects; separate developers repaired them. Round 2 used exact repaired source 4479ac9, recompiled it (1m 28.936s, two jobs), packaged the 6,675,000-byte native release (3,019,837-byte archive), freshly extracted it and launched without Cargo on PATH. All seven reproduction tests passed, and the full clean-install harness reported 32 passes, zero failures. A 15 s real moving-video/Whisper-narration/audio-role edit exported 450 frames at 720×1280 H.264 plus 15 s AAC, complete decode, 267 original-source draws and no uncaught JS errors. Export elapsed 34.73 s on this host. See [QA report](QA_REPORT.md) for defects, exact repairs and independent verification.

Root independently verified 30 Rust optimized-profile unit tests and 21 JS unit tests, plus targeted static musl release browser/API tests of persisted roles, exact Canvas caption boundaries after restart, compact desktop controls, real worker counting, local negation/conflicting revision rejection, workspace exclusive lock and safe interrupted-export scratch recovery. Fixed static x86-64 ELF is 6,806,000 bytes and has no dynamic NEEDED libraries. The pre-documentation portable archive was 3,128,115 bytes, extracted and ran with Cargo absent. Browser/FFmpeg/optional Whisper are separate system requirements. The final static release package includes the full QA report; the source-build toolchain is current Rust stable (workspace locking requires Rust File::try_lock, stabilized in Rust 1.89). Remaining limitations require broader real-device or live-model testing, not extrapolation from this QA result.

## v0.7 development verification (pre-final QA)

- Live keyless visual sourcing on native code candidate `ebacefb`: the explicit public query `Apollo 11 Buzz Aldrin on the moon NASA` returned 12 eligible CC0 images using official Openverse discovery and authoritative Wikimedia Commons metadata (10.72 s). One [Commons CC0 Apollo command-module archive image](https://commons.wikimedia.org/wiki/File:Command_Module,_Apollo_11_-_DPLA_-_9067f80bf4b578fd99973ba6a8581923_(page_12).jpg) was actually fetched after current source metadata, restrictions, license and SHA-1 recheck. The exact 755,943 original bytes had SHA-1 `8ccffcb37cf9298a8aa031a0cf1b1dcf09687af8`; actual local decoding and persistent provenance passed. Import/recheck elapsed 27.89 s; a subsequent scoped local generation produced 20 editable clips using the fetched image. These are one-host, one-topic observations, not a search quality or speed guarantee. No paid account or audio fetch.
- Native source API smoke verified auth, stale context and arbitrary URL rejection; synthetic source scoped generation excludes an unrelated prior asset; actual 150-frame export created the source credits sidecar and persistence passed on restart. Rust handler mocks test true import, changed license rejection, file limits, malformed media, and atomicity. Pexels and YouTube optional credentialed upstream calls were not tested; real no-key browser paths and synthetic/mock metadata behavior passed. Pexels silent H.264 local fixture and audio-bearing rejection exercised real FFprobe/FFmpeg.
- One shared gateway request created a genuine nine-worker model edit, local mode made zero gateway requests, and a synthetic HTTP 429 stopped without retry, fallback, or timeline mutation. No live model account.
- Actual transition UI and decoded 60-frame 720p export tested black/white composited dips across exact boundary frames, undo/redo/restart, real model-directed worker target/seq and malformed-plan rejection. Local visual inspection measured actual red PNG and black-to-white WebM samples (33.07% average RGB change); cached and bounded metadata-only local fit changes, explicit fit, file-change invalidation, and mock prompt privacy passed.
- Optional headless native parity: 5 s, 150 actual decoded video frames all identical MD5s to interactive export. Initial SIGINT acquisition race reproduced and fixed; early/mid SIGINT and late SIGTERM each exited 130 without orphan scratch or published partial file. Connected project and unrelated competing export preserved. These development tests precede the independent final clean-install retest.

### Final independent QA and static package
Full fix-and-reinstall evidence is in [QA_REPORT.md](QA_REPORT.md#v07-independent-clean-installed-package-qa). Two new independently reproduced defects (compact header accessibility and an intermittently stale presented video frame) plus the development-detected CLI acquisition signal bug were repaired. Exact clean native candidate bfa1b01: 78 granular PASS assertions, zero FAIL; a duplicate live external query was intentionally omitted because a separate actual CC0 import/generation already passed. Static musl: 7,404,048-byte executable, 45 optimized Rust and 27 Node tests passed, candidate package 3,370,405 bytes compressed, clean launcher without Cargo, actual static proxy all45 original-source decoded markers max .449px, static compact controls, source/credits export and one-request/429 behavior all passed. Full 150 decoded frame MD5 interactive/headless parity and three cancellation timing cases passed on independently installed native package. No commercial-quality parity claim; the [native creative quality roadmap](NATIVE_QUALITY_ROADMAP.md) defines further original work and evidence.

## v0.8 native motion-design verification

No new runtime framework was introduced. The original horizontal data-card and legacy framed scene behavior remain available. The exact tested runtime is local candidate `2ff5e3c405ae9df1d760aab29b12fdd99c6d328f`; subsequent `e3d2570` alters only the browser-test context.

| Test | Verified outcome |
|---|---|
| Rust/JavaScript | 54 optimized Rust unit tests and 38 Node tests passed. Native style and graphic fields are bounded and typed; conflicting same-clip styles are rejected atomically. |
| Styled text | Actual worker-created native typography, inspector edit, hard-cut legibility, overflow refusal, undo/redo/restart and speech-caption timing verified. Independent actual 150-frame preview/CLI decoded MD5 equality after resolving platform font fallback; explicit system font stacks and canonical text measurement. |
| Data graphic | Real zero/half/full progress or comparison pixels, layer selection/reordering, split, undo/reload, 60-frame decoded export parity. Mock planner uses supplied 35.5/75 values and rejects an invented 90 before mutation. This validates number membership, not semantic fact-checking or source credibility. |
| Clean/Cinema | Full-bleed cover and contain, layered title after media, actual color target 6,068 matching pixels, hidden style preservation, trim/split, undo/redo/reload, scoped refinement, 60 decoded frames with correct clean source edges, and explicit provider overlays retained. Short local cinema plans omit synthetic stamps and duplicate captions; longer supplied details are preserved. Classic retains legacy defaults. Four old-schema preview frames compared byte-identical to the shipped v0.7, then styled text restored and rechecked. |
| Three local styles | Actual original fixture browser check 19/19, distinguishable editorial/technical/cinema layouts, actual Script/Motion commits, no credential or external requests, decimal fact retained, no JS errors. |
| Independent installation | Fresh native rebuild of exact runtime 2m46s, archive 3,300,652 B, executable 7,289,680 B, 130 dependency notices; launched via clean extracted package. Separate full pre-fix regression and post-fix targeted independent retest, documented in QA report. |
| Static package | x86_64 musl ELF 7,420,432 B with no dynamic NEEDED entries; pre-documentation archive 3,407,690 B, launch 0.069 s without Cargo on PATH, 12 editable clips. System browser and FFmpeg/ffprobe remain required. |

Visual inspection of the original local presets was useful engineering evidence, not a comparative benchmark. Native clean presentation removes automatic decoration; actual user-directed motion-design output still depends on the source diversity, factual visual explanation, composition, pacing and model/planner behavior. No commercial-product parity, fully autonomous professional production, real-account performance or physical laptop speed is claimed.

## v0.9 native creative diagnostics, diagrams and portrait comparison cards

The release extends the existing Rust data model and Canvas renderer, without importing another editing framework. Creative review is an advisory measurement of scheduled content and sampled decoded motion; it is not an aesthetic quality score, a factual/relevance assessment, or a guarantee of audience engagement.

| Check | Actual evidence |
|---|---|
| Native test suite | 61 optimized Rust and 44 JavaScript tests passed on final runtime; earlier independent package suite on prefinal runtime reported 109 granular PASS and zero FAIL, one deliberate non-repeat of a live upstream source query. |
| Repeated versus varied exports | Two native 120-frame exports. Repeated sequence: one still, 100% dominance, 4 s scheduled unanimated hold, 1/4 distinct midpoint signatures, sampled decoded median change 0, low-change span 3.5 s. Varied sequence: three distinct imports, three switches, 25% scheduled base video, 50% dominant still, 3/4 signatures, decoded median grayscale change 4.788/255, mean 29.291/255, low-change span 0.5 s. Actual export report and QA events, readback, UI panel, nonmutation and project-switch isolation verified. Sparse 2 Hz samples can miss brief transitions. |
| Editable native diagrams | Native typed rect/ellipse/line/arrow/label elements, bounded geometry and reveal, actual layer/selection/GUI editing, invalid-state atomic rejection, keyframes, split, undo/reload. Final embedded actual 60-frame decoded output and mixed native portrait/diagram 90-frame output verified. Mixed fixture changed geometry between otherwise similar scenes; creative review measured 2/3 signatures and no imported base media. |
| Diagram label legibility | Actual narrow box and small animated scale strict export rejections; positive 24px nominal label scaled 1.5× = 36 logical px accepted, invisible tiny label does not block. Actual 30-frame decoded text output, no JS or network errors. Final embedded suite plus static package label test passed. |
| Portrait chart | Native supply-only source/labels and values, zero baseline, actual 0/half/full reveal, save/reload and minimum size refusal. Decoded 20,000/40,000 bars measured 217/434 pixels (2:1), all 60 GUI/CLI decoded MD5s identical. Independent native package and static package tests passed. |
| Package | Static x86-64 musl final runtime 7,809,552 bytes, no dynamic NEEDED libraries. Pre-documentation archive 3,521,731 bytes, extracted and launched without Cargo in 0.015 s, generated 12 editable clips. System browser/FFmpeg remain required. |

Diagram labels and chart source strings are supplied content and must not be treated as verified facts by the editor. The diagram authoring surface is native and editable; this version does not claim an unbounded model can create arbitrary engineering drawings. The proof cases are original controlled fixtures, not live-provider benchmark comparisons.

## v0.10 native factual diagram planning, measured review repair and optional offline narration

The core remains Rust/Canvas with no bundled model, browser or new mandatory dependency.

| Check | Verified result |
|---|---|
| Root units | 67 optimized Rust tests and 44 JavaScript tests passed. |
| Model-directed conceptual diagram | Actual one-request local mock model produced a guarded, editable 12-primitive conceptual diagram with explicit disclosure and actual Motion worker target. Inspector modified the node; strict actual 150-frame 720p decoded output preserved the edit and disclosure. Six invalid responses (unprovided label, competing card, geometry, HTML-like unsupported primitive, excess count, unsupported verified intent) were atomically rejected before existing timeline mutation. Local deterministic planning does not invent diagrams. No live model claim or independent verification of technical relationships. |
| Explicit review-guided repair | Actual user selected an unused already-imported still and applied one revision: dominant scheduled still 100→75%, hold 4→2 s, one undo. Decoded output red (214,36,30) → selected blue (24,56,221) → unchanged red (214,36,30); all unrelated project fields retained. Stale, cross-project, invalid and unauthenticated preview/apply rejected. No model calls or new media fetch. This is a user-selected structural improvement, not semantic relevance or aesthetic verification. |
| Optional local Piper | Real configured local English executable and model produced PCM mono 22,050 Hz; native waveform and saved local synthetic provenance, exact frame-grid duration, one atomic asset+Voice clip revision, undo/redo, overlap/stale/too-long/cancel rejection without mutation, restart exact bytes. Actual 150-frame H.264/AAC 5s decode, no external request or paid account. Same test on actual static executable passed with 39,168 original /39,690 padded samples, measured waveform peak .977. No bundled voice weights. |
| Static package | Initial 8,043,024-byte x86_64 musl static ELF, no dynamic NEEDED dependencies, 3,618,727-byte compressed archive. Actual clean extraction/launcher without Cargo, 0.069s, 12 generated editable local clips. System browser, FFmpeg and optional configured executable/voice model remain separate. |

Actual speech is user-supplied text, not voice cloning or automatic fact verification. Creative Repair requires an explicit human choice and does not imply an unused image is semantically appropriate. These original fixtures provide bounded functional evidence rather than full autonomous editorial or commercial quality parity.

## v0.14 — autonomous source editor (local, no model calls)

Exact integrated runtime 933d95b; 97 Rust tests and 47 JavaScript tests passed on the final code/test tree. The separate QA agent exercised the actual UI's Import and Generate controls with the default local planner and original synthetic video. No manually authored clip commands were used for the autonomous fixture.

| Test | Actual verified result |
| --- | --- |
| Sounded landscape input | 16-second synthetic moving H.264/AAC source; 30-second request yielded 12 seconds, two chronological distinct original-source clips, matched Voice clips and two brief-derived birthday titles; zero inferred captions, filler scenes or outside browser requests. Native H.264/AAC 1280×720, 360 decoded frames, full decode clean; original-window PCM correlations 0.9998956, 0.9999507, both peak lag 0 samples at 8 kHz. |
| Silent portrait input | Actual rotated 9:16 synthetic input automatically selected portrait; two distinct source intervals, generic Highlights title and no Voice or invented captions. Native H.264 720×1280, 360 frames / 12 seconds, verified no audio stream and full decode clean. |
| Real audio offset fixture | Delayed input speech-independent calibration onset 0.65s and end 1.85s, exactly 144000 samples at 48kHz in a 3s stereo WAV; untouched source bytes, no orphan staging, invalid input and cancellation rejected. |
| Format and old modes | Landscape marker geometry + cinema title, exact 48-frame real browser 1280×720 and headless 1920×1080; existing portrait UI/clean/cinema/undo/redo/refine and 60-frame decode passed. 150 decoded headless vs interactive frame hashes match, early/mid/late cancellation and competing-export protection passed on integrated candidate. |
| Local workflow | Ambiguous multi-source request rejected before mutation; explicit selection accepted, repeat generation creates exactly one matching source-sound clip per video interval, single Undo restores prior project. Project lifecycle and busy-switch gates passed. |

Static x86-64 Linux musl runtime: 9,276,336 bytes, SHA-256 `7b04f7489c70e4650289e8ebac3ec259957c38c5199a6f43eb46c3479507a809`; ELF static PIE, stripped, no dynamic NEEDED entries. The exact executable launched in a clean data directory without Cargo. Build includes no new mandatory model, browser bundle, or runtime service. These tests verify repeatable bounded local editing and source sound, not semantic recognition of a birthday or comparative artistic quality. The user chooses the local source and brief; no personal videos are distributed in these tests.

## v0.15 — improved independent cutting, local semantic observations

Final runtime fd9c8af was tested with real model inference and intentionally controlled synthetic evidence. 105 Rust tests and 47 JavaScript tests passed; no claim of labelled real-world accuracy from synthetic patterns or of perfect editing.

- Measured approximate coherent translation versus localized residual/change in a dependency-free local motion helper. Synthetic translation, moving patch, severe discontinuity and boundary-penalty tests passed. The implementation is a simple pixel diagnostic, not a tracker, identity detector or optical-flow model.
- Original synthetic 16s moving-video/audio fixture, native browser import + exact brief + local Generate + checked Auto-export. In the mock semantic condition, a 4s previously unselected relevant interval was selected in full (0→4 seconds); artificial stronger neutral/graphic-frame hypothesis was rejected. All output source ranges remain ordered and nonoverlapping and original audio ranges align exactly. Actual decoded 1280×720 H.264/AAC, 360 frames / 12s, sampled PCM source correlation 0.999790 at zero lag.
- Real official MoViNet-A0 int8, tested local LiteRT CPU inference on synthetic 16s motion. The native 720p export was fully decoded (360 frames / 12s, original audio correlations 0.999951, 0.999798, 0.999770 with zero lag). Synthetic video does not depict meaningful human activities; incidental class predictions are not validated event recognition.
- Real pinned TinyCLIP INT8 local ONNX (49 fixed visual hypotheses, 6 temporal windows/36 sampled timestamps in synthetic 16s fixture). Neutral patterns yielded no usable visual evidence and explicit signal-only fallback. Actual native landscape Auto-export 1280×720, 360 frames / 12s, original audio correlations 0.999951 and 0.999836 with zero lag. All browser requests remained loopback; no user/source media supplied to the model outside the local process. Mock and actual helper tests are distinct.
- Missing/partial configuration, bad JSON or model score and helper failure produced explicit fallback and identical baseline ranges. Local helper cancel killed its process and left the previous timeline unchanged. Runtime readiness markers protect automatic local selection.
- Separate clean Python setup verified isolated wheels, file/model hashes, real CPU inference on synthetic fixtures and both default/explicit backend selection. No startup downloads. Native app archive size is different from separately installed Python/model runtime footprint; see LOCAL_ACTION.md and LOCAL_CLIP.md.

Neural scores serve as brief-aware selection hints, not confirmed action labels, and even real small classifiers can make wrong contextual predictions. General object/action/scene quality across arbitrary videos remains a separate evaluation target.

## v0.16 — moving source cross-dissolves and matching audio

Exact automatic Highlights runtime 3f8f83d, 105 Rust and 47 JS tests passed. Native synthetic API verified an identical 360-frame core selection with smooth and hard-cut briefs; generated smooth edit added 13-frame handles with chronological original source intervals, matching Video/Voice offsets and original sound fades, one Undo restored prior timeline exactly. No manual clip calls were used to author the generated sequence.

Independent browser acceptance test: original synthetic 20s moving calibration fixture with a dark stretch and nonperiodic source audio, ordinary Import and Generate, 450 real decoded H.264 frames / 15s at 1280×720, two 13-frame real moving overlaps. At one checked boundary the decoded RGB mean absolute error against the actual advancing blend was 2.71/255, compared with 15.06 and 16.46 for incorrect held outgoing and held incoming hypotheses. At another boundary a source was genuinely static dark by fixture construction, while the moving incoming expected blend error was 2.15 vs 15.19 for the held incoming hypothesis. Decoded crossfade audio correlated 0.99544 and 0.99557 against the intended triangular source mix at 48 kHz, both zero measured lag, peaks below 0.95. Hard-cut opt-out, exact undo restoration and the 4s silent one-scene/no-handle path passed. Test script `tests/highlights_transition_browser.py` uses only original synthetic fixture imagery and calibration audio.

Transitions add brief unused source pre-roll rather than fabricate frames. The edit's scene union and output frame count, not the sum of overlapping Media durations, are the project length. This is a tested source-edit transition mode, not evidence of universal professional aesthetics or a requirement to add a dissolve at every cut.

## v0.21 — native Reference Edit

The local app accepted distinct original synthetic reference and raw videos through the UI. A fast eight-second reference had nine detected cut candidates, median shot 0.781 s (known 0.8 s), while a slow reference had three detected cuts and median 3.0 s. The same 32-second original raw footage became two independent 15-second edits: 13 and four chronologically ordered scenes, respectively. Both decoded all 450 frames; sampled source-time barcodes were exact, preview/export sample MAE was 0.78–1.10/255 after waiting for source decode, and three actual slow cross-dissolves blended distinct advancing raw-source timestamps. Decoded audio correlated 0.99995 and 0.99993 with the expected raw-only audio mix. Explicit mute and persisted exact undo/redo passed; references were never timeline assets, and all original file hashes remained unchanged.

The independent portable Linux package also imported two original synthetic clips and performed native Analyze → Generate → auto-export with 225 fully decoded 720 × 1280 video frames and four chronological source segments, visual/source correlation 0.938–0.982 and raw audio/source correlation 0.988–1.000. These are fixture-based functional tests of relative style adaptation, not a claim of indistinguishable trend reproduction. The analysis retains broad aggregate cadence/appearance/motion signals, not reference media or exact cut/audio sequences. See [Reference Edit](REFERENCE_EDIT.md).

## v0.22 — quality and reliability verification

The five independent workstreams were integrated and tested together, with a separate immutable static release-candidate build. Synthetic fixtures are original calibration imagery and audio, not a real trend or a competitor's work.

- **Optional photo motion**: actual native browser Improve edit, explicit consent, unauthorized/tampered/stale plan rejection and one Undo passed. Both 240-frame outputs decoded; motion on a textured still changed first/last sample gray MAE from 0.006 to 35.71/255 and native sampled longest low-change span from 3.5 to 0 seconds. The measured scheduled longest unanimated hold went from 4 to 0 seconds; source/text/audio/timing unchanged.
- **Fact editorial compositions**: exact native test-planner snapshots (not live new Wikidata research) in both aspects, each 450 decoded frames. Opening, poster, and hero text remained readable and photo apertures preserved entire original borders. Forged pack rejected; exact facts and photo credits persisted. Actual native portrait local Piper generated three processed cues with decoded AAC sample peak −2.036 dBFS, no full-scale samples, exact 15s decoded audio duration, and cue correlations 0.9946–0.99994. Landscape no-audio was intentional.
- **Local generated speech and final audio diagnostics**: three original real Piper utterances in the independent native preparation test reduced sample peaks from 0 dBFS to −3.16 through −4.88 dBFS; active RMS reached −18 dBFS where peak-headroom bounds permitted. This is not LUFS normalization; source samples and internal timing were not removed. Final static candidate's five real native browser exports verified absent audio, active source, expressly muted source, near-silent scheduled source and high-level input with limiter headroom, with unchanged saved project revision. Reference Edit raw-only regression also decoded all 225 frames from the same original synthetic fixture.
- **Preview**: observed a blank cold frame, stale stopped scrub, and immediate backing-canvas clear on quality changes in the old preview. Atomic private painting eliminated those states in the independent browser fixture; while waiting, the ready previous image is labeled, and missing source displays explicit unavailable state. Settled underlying Canvas pixels matched the previous correct composition exactly at both tested preview resolutions. A separate intermittent strict-seek issue was discovered during repeated exports: one rendered source barcode was the previous frame even after a seek settled. The new original-only packet presentation index and browser confirmation explicitly distinguish same-frame variable-frame-rate intervals from a stale texture. Independent native CFR and VFR fixtures each rendered two byte-identical 120-frame exports; all 108/110 ordinary frames respectively had exact source barcodes, and moving blends/directional transition frames matched their expected source timestamps. The VFR fixture intentionally held the same source interval for 27 samples. A separate audio-leading-offset 120-frame fixture also passed 110 exact ordinary source barcodes. These bounded fixtures establish the corrected seek path on tested source formats, not universal codec support.

A live native Wikidata package run separately resolved the reviewed public Eiffel Tower item Q243, selected three source-backed cards (lattice tower, France and Champ de Mars), produced an actual 450-frame/15s abstract portrait export with no photos or audio requested, decoded all frames, retained exact source credits, and passed Undo/Redo and stale/fabricated pack rejection. Sampled preview/export MAE was 0.588–1.195/255. This was one successful public topic query, not general web-research or visual-quality accuracy.

## v0.23 — reference transition evidence and soft source framing

Original synthetic FFmpeg reference fixtures checked repeated abrupt cuts,
actual moving dissolves, fade-to-black changes, opening/closing fades, and
camera pan plus a short flash. In the tested gradual fixtures, supported
interior-boundary estimates improved from five to two for actual two
dissolves, six to two for two dips, and six to zero for edge-only fades.
The explicit hard-cut baseline remained two. A more complex four-shot
gradual fixture still overcounted some cut-like samples: the detector is
conservative, misses weaker cases, and does not establish scene-boundary
accuracy across real-world trends.

The optional native Reference Edit soft backdrop was tested with actual
portrait reference and landscape raw footage. Two independent 150-frame
exports used identical source intervals, grade, and synchronized original
audio, with only the editable ambient flag changed. Sharp foreground
mean decoded RGB MAE was 0.056/255 (worst sampled frame 0.102/255);
unused bars changed while all 150 source-color checks corresponded to
the actual raw frame. Decoded on/off audio correlation was 1.0, and
reference-only calibration tone power was negligible. Default off,
project-switch reset, and non-reference option rejection passed.

An independent actual native strict-render A/B used comparable measured
median reference cadence (3.34375 versus 3.3125 seconds), with three
abrupt detected changes versus two genuine moving dissolves. The same
original 32-second raw footage produced two 15-second, four-scene
1280 × 720 outputs. Hard reference output had no overlapping Media
intervals; gradual reference output had three 13-frame genuine moving
overlaps and matched audio fades, with the same selected core source
ranges. All 450 frames per output decoded, independent sampled source
barcodes were exact, all three overlap samples combined distinct
advancing raw-source frames, and preview/export MAE was 0.914–1.008/255.
Original-audio mix correlations were 0.999952 and 0.999933; synthetic
reference-only tone power ratios were about 2e−9. This verifies a native
difference driven by measured transition character rather than cadence
alone. It does not demonstrate exact arbitrary reference reproduction.

## v0.24 development — corroborated gradual-boundary correction

A previous actual four-shot synthetic reference exposed a weak final
moving dissolve for which the conservative cadence stage left multiple
cut-like sample firings. An additional narrowly constrained correction
requires a corroborating shifted-endpoint blend hypothesis, at least two
existing sample firings inside the accepted envelope, and no independently
supported hard cut inside it. It does not insert a cut in the absence of
duplicate evidence or remove firings outside that envelope. In the exact
original diagnostic the prior six estimated boundaries became three
(the known interior count); median estimated intervals changed from
2.625 to 3.219 seconds (nominal ~3.25s), while measured transition character
remained three dissolves with heuristic confidence .621. Independent prior
hard/dissolve/dip/edge-fade/pan-flash behavior remained unchanged. A short
global exposure gradient still had weak abrupt evidence and no pacing
target; adjacent genuine blend and hard cut remained distinct. This is
bounded synthetic regression evidence, not real-world accuracy. Full
integrated native/package QA is required before release.

### Reviewed Data Story and source lookup

The local Data Story workflow was independently exercised with original
synthetic measurements, not invented or externally verified real-world
claims. Native malformed-input, wrong mode, unconfirmed, stale
project/revision, remote scope and unsupported landscape requests were
rejected without mutation. An actual three-row silent native generation
produced all 1,155 decoded frames (38.5 seconds in that initial
candidate), exact supplied numeric cards and a common-zero-axis chart;
preview/export image mean absolute error was 1.33–2.03/255. A separate
actual four-row native export used 45 seconds and 1,350 decoded frames;
the adaptive chart preserved long labels and full large decimal numbers,
with actual settled horizontal bar lengths 565, 424, 283 and 140 pixels
against the proportional zero-axis predictions 567.06, 425.29, 283.53 and
141.76. No unrelated image or external request entered either output.

Actual local Piper exposed an opening-script duration mismatch in the
first Data Story candidate (9.37 seconds of speech versus 8.50 seconds
available). The existing atomic batch correctly refused the entire
narration and did not start automatic export. The revised planner keeps
the exact supplied date visible in the card and credits without spelling
arbitrary date strings aloud, reserves numeric speech time, and uses
available time for the opener and row scripts rather than an overly
short cap. A subsequent actual native local batch produced all five
scene voices contained in their exact scenes and exported 1,350 frames
and 45 seconds of audio without full-scale decoded samples. Independent
sample-accurate waveform checks found all five matching source cues
within 5 samples at 16 kHz (0.313 ms), minimum correlation .95587
after AAC encoding. This is an authored data-card workflow, not
a claim of cinematic or human-narration quality.

The portrait chart renderer was also checked in eight actual Chrome
Canvas fixtures including two to four rows, ordinary/sub-unit decimals,
all zeros, percentage units, long labels and values near one billion.
Legible original column charts are unchanged; other cases use the
editable zero-based adaptive row layout. Exact values were not elided.

Explicit Wikidata QID identity lookup passed six native topic tests,
five browser/Node workflows, and one actual public Q243 identity lookup
returning Eiffel Tower (one official request, no retry). The user still
must select and review the real entity and facts. This does not establish
a successful live facts/photos/narration chain. Initial text search
failure in a separate live test remained a safe, visible upstream error.

A further actual post-narration restart exposed an ordinary-generation
audio-role regression: the UI inferred all five previously generated
scene cues as separate narration inputs, so the generic API rejected
the new edit. Generated voiceover assets now default to Ignore for new
generation (including the legacy omitted-roles API path), while explicit
user role selections and existing clips are preserved. Actual native
restart of the five-cue workspace confirmed five Ignore defaults, explicit
one-cue reuse remained selectable, and a subsequent Classic generation
succeeded with no stale Voice clips or Data Story snapshot reused.

The corrected Reference Edit analyzer was separately exercised with
actual comparably paced four-shot abrupt and four-shot moving-dissolve
original references. Both 15-second outputs fully decoded 450 frames.
The gradual reference now yielded exactly three interior dissolve
boundaries, median 3.21875 seconds, and three 13-frame moving raw
cross-dissolves with matched original audio fades. The abrupt reference
median 3.34375 seconds produced direct cuts. All sampled source barcodes
matched exact raw frames; independent mixed transition probes confirmed
real advancing source frames, preview/export MAE was below 1.01/255,
and raw audio correlation exceeded .99993 with negligible reference-only
tone. This is a specific corrected synthetic fixture, not universal trend
recognition.
