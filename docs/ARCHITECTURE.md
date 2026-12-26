# Edit Genjutsu architecture

## Local process boundaries
- Rust/Axum owns one local project, persisted atomically to JSON, revision-based manual edit validation, command history, event sequence, asset checks, render jobs.
- Browser UI is HTML/CSS and plain JavaScript, no frameworks or bundled browser. Canvas draws one scene at a fixed timestamp for preview and export. A shared pure motion evaluator samples local-frame position/scale/rotation/opacity keys and outgoing monotonic cubic Bézier curves. Rust validates keyframe bounds and duplicate property/frame pairs; split/trim subdivide curves so interpolation is preserved. The Motion worker writes actual keys; the inspector edits them and the timeline shows their frame locations. Static paper backgrounds are cached with a three-entry bound, media has a six-entry LRU, preview skips duplicate frames, and playback schedules animation only while playing. The user can select 270×480, 540×960 or 810×1440 preview independently of 720×1280 or 1080×1920 export. Status polling sends only new events and changed project state.
- FFmpeg and ffprobe are local subprocesses. Canvas sends ordered JPEG frames to a single FFmpeg image2pipe input while the encoder runs concurrently. Writes await backpressure, and only one request is outstanding from the browser. FFmpeg mixes explicitly imported audio with bounded filter/encoder threads and encodes H.264 into one private temporary MP4. The server probes frame count and raster dimensions, then atomically publishes the verified file. Cancellation signals interrupt capture/finalization; inactivity watchdog cleans abandoned captures. The full project is captured at a fixed revision.
- Provider adapters: local rule planner, loopback FreeLLMAPI JSON, official signed-in Antigravity CLI JSON. Provider output is parsed into a bounded scene plan, not run as code. User must verify quotas.
- Worker events carry sequential ID, author, phase, message, revision and clip target. Browser maps target/track to preview region and highlights true timeline clip. The cursor is visual presence, not a desktop mouse. Captions and motion tasks execute concurrently using Tokio and commit through a single writer; other workers have dependencies.

## Roadmap
1. Benchmark resource use on target Linux laptop. Cloud fixed-input export comparison and preview-resolution controls implemented; physical hardware and video proxy profiling remain.
2. Validate the optional whisper.cpp segment transcription with real narration, add word-level alignment, audio waveform and trims, test real speech alignment and improve audio controls.
3. Expand the implemented transform-keyframe model into a general compositor/effect graph, more motion presets, text wrapping, native GPU rendering, proxy creation/headless renderer. Test Tauri WebKitGTK compatibility before migrating.
4. Project switcher and durable journal; extend and harden the scoped stdio MCP server with worker-specific permissions. Add real model-based asset decisions and richer visual/creative QA with frame inspection.
5. Native Linux packaging; real-device smoke testing; model quota tests; release documentation.

The MVP is intentionally smaller than the complete product. No claim of commercial-editor parity, real provider verification or benchmark on the user's hardware.
