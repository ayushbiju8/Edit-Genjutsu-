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
