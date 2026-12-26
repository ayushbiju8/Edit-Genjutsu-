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
