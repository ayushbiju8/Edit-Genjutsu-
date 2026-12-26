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
