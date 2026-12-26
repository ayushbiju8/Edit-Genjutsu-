# Edit Genjutsu

A local-first, lightweight, agent-driven short-form video editor for Linux. Rust owns the project state, command validation, jobs, persistence and FFmpeg export; the UI is served to your existing browser and uses Canvas for the live composition. The violet workspace, editable timeline, vertical player and named AI cursors are original interface design. No Electron bundle, Python runtime, account or subscription is required for basic local editing.

**Status: v0.1 engineering MVP.** Not a complete CapCut/After Effects replacement. The local rule planner creates editable scenes, graphics and captions without an AI key. FreeLLMAPI and Antigravity CLI adapters are optional; actual account quotas and model behaviour must be tested by you. Local captions are currently planned text, not guaranteed word-aligned transcription. The motion inspector offers timing/scale/presets rather than a full arbitrary keyframe editor. Full Tauri packaging, ASR, broader media/effects and multi-project management are follow-up milestones.

## Run on Linux

Install Rust stable, FFmpeg/ffprobe and a modern browser with Canvas, JPEG export and your media codecs. On Debian/Ubuntu/Kubuntu, the system FFmpeg package provides both executables.

```sh
git clone https://github.com/ayushbiju8/Edit-Genjutsu-.git
cd Edit-Genjutsu-
cargo build --release --locked
./target/release/edit-genjutsu
```

Open **http://127.0.0.1:7878**. Use the supplied sample brief or import local image/video/audio, enter a script, choose duration, select a backend and press Generate edit. Watch the nine logical roles and the labelled cursor overlays: each cursor comes from a committed real edit event. With local planner, text is assembled by transparent rules, not by an external model. Manual edits, trim/scale/motion, split, drag, undo/redo, and preview are available when the job finishes. Tick Automatically export after editing for an automatic 1080×1920 MP4. Keep the browser tab open throughout frame capture. Export captures the same Canvas scene at fixed frame timestamps, then FFmpeg encodes and verifies the number and dimensions of frames. Audio assets mix from the Voice/Music/SFX tracks; absent assets mean silence.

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

Antigravity receives the brief and returns a constrained scene-plan JSON. The editor uses its own Rust commands to apply the changes. No credential extraction, screen automation or quota bypass. The CLI runs in plan mode in a disposable working directory. It does not directly edit the video or receive local media. It may still access tools exposed by your CLI configuration: keep built-in/other MCP tools disabled for this workload and review its settings. With an API-key session, Gemini API quota is separate from signed-in Antigravity credits. The adapters do not verify that an upstream model is free, so configure only known-free models.

Sources: [FreeLLMAPI](https://github.com/tashfeenahmed/freellmapi), [Antigravity headless mode](https://antigravity.google/docs/cli/headless/), [FFmpeg](https://ffmpeg.org/documentation.html).

## Project data and safety

Data lives in `.edit-genjutsu/` by default (or set `EG_DATA` to a private absolute folder). Originals are copied during import; committed projects use atomic JSON replacement. History is in memory for the current process. The saved current project resumes after restart. The app binds only loopback and rejects other Host headers; writes require a per-process token. Do not expose the port publicly. Keep large media and exports on a disk with adequate space. Media uploads are limited to 200 MB; short projects 5–60 seconds through automatic generation. For export, each JPEG frame is stored temporarily in the job directory then encoded. Do not close the browser during export. If a process is interrupted, remove only its abandoned scratch frame directory after confirming it is not running.

## Architecture and verification

See [architecture](docs/ARCHITECTURE.md) and [upstream baseline](docs/BASELINE.md).

```sh
cargo test --locked
cargo build --locked
python3 tests/smoke.py
node --check web/app.js
```

Smoke test uses synthetic frames and no external AI account. To test the visual workflow separately, use the documented browser end-to-end test. Rendering performance depends on your laptop and codecs. No dedicated GPU is required for the basic 2D workflow, but 1080p export is CPU-intensive.

## License

Independent source code is MIT. FFmpeg, browsers, models and other dependencies have separate licenses. Use only media you own or are authorized to edit; do not distribute copyrighted sample clips or tracks.
