# Edit Genjutsu architecture

## Local process boundaries
- Rust/Axum owns one local project, persisted atomically to JSON, revision-based manual edit validation, command history, event sequence, asset checks, render jobs.
- Browser UI is HTML/CSS/TypeScript-free plain JavaScript, no frameworks or bundled browser. Canvas draws one scene at a fixed timestamp for preview and export.
- FFmpeg and ffprobe are local subprocesses. Capture encodes JPEG frames via browser Canvas, then FFmpeg mixes explicitly imported audio and encodes H.264, probes the final stream, verifies expected frame count and raster dimensions.
- Provider adapters: local rule planner, loopback FreeLLMAPI JSON, official signed-in Antigravity CLI JSON. Provider output is parsed into a bounded scene plan, not run as code. User must verify quotas.
- Worker events carry sequential ID, author, phase, message, revision and clip target. Browser maps target/track to preview region and highlights true timeline clip. The cursor is visual presence, not a desktop mouse. Captions and motion tasks execute concurrently using Tokio and commit through a single writer; other workers have dependencies.

## Roadmap
1. Benchmark resource use on target Linux laptop. Profile low-resolution preview, timeline scrubbing and 1080p export.
2. Validate the optional whisper.cpp segment transcription with real narration, add word-level alignment, audio waveform and trims, render cancellation while FFmpeg runs.
3. General compositing/keyframe tracks, more motion presets, text wrapping, native GPU rendering, proxy creation/headless renderer. Test Tauri WebKitGTK compatibility before migrating.
4. Project switcher and durable journal; extend and harden the scoped stdio MCP server with worker-specific permissions. Add real model-based asset decisions and richer visual/creative QA with frame inspection.
5. Native Linux packaging; real-device smoke testing; model quota tests; release documentation.

The MVP is intentionally smaller than the complete product. No claim of commercial-editor parity, real provider verification or benchmark on the user's hardware.
