# Optional local native voiceover
Voiceover is an explicit user action, separate from automatic editing and speech recognition. The editor has no bundled voice, paid model, cloud call or model downloader. Install a local Piper executable and an appropriate locally available licensed English eSpeak ONNX voice model/configuration; you are responsible for their licenses and installation. Configure absolute paths before starting the editor:

```sh
export EG_PIPER_BIN=/absolute/path/to/piper
export EG_PIPER_MODEL=/absolute/path/to/en_US-voice.onnx
./target/release/edit-genjutsu
```

The corresponding `en_US-voice.onnx.json` must already exist. This initial implementation intentionally supports installed English eSpeak voices only; other languages and model types may require additional phonemizers and are not claimed offline. Use a trusted executable; the editor never accepts a binary path, shell command or arbitrary argument from a browser/API request. Its fixed Piper invocation reads only the user-provided text on stdin and emits PCM WAV to stdout. The native core performs no network request. The environment-configured executable/model and their libraries must themselves be trusted and fully installed.

Click **Voiceover** in the Assets panel. The dialog shows availability, accepts one exact short plain-text paragraph (up to 500 characters and 1000 UTF-8 bytes, punctuation rather than newlines) and an explicit start/end frame range, initially the selected Scene interval or playhead to the project end. Click Generate locally. It does not automatically run when text changes or contact an external provider. The resulting original synthetic audio becomes a locally generated Asset plus a real **Voice** clip, inserted at the selected start with measured duration and at most one timeline frame of trailing silence. Existing speech, Music and SFX are untouched. Overlap with an existing Voice clip is refused; choose a different start or explicitly edit/remove the existing clip yourself. If the generated speech will not fit, shorten the text or select additional time; no automatic speech truncation or tempo/pitch change. Cancel requests are scoped to the exact local job and accepted only before the atomic commit.

The app caps the body (4 KiB), text, actual decoded mono/stereo PCM16 WAV (8 MiB, 8–48 kHz, 0.05–60 seconds), and subprocess execution (75 s). It validates actual PCM samples and refuses silent or malformed output. The original audible samples are preserved, only silence appended to align the frame grid. A synthetic Piper provenance record stores sample-rate/channel/original/padded counts but never the executable/model path. Generated media remains available for ordinary undo/redo. Asset and Voice clip are saved together in one durable project mutation and one undo; a cancelled, stale or failed request does not commit a project change. A private per-job scratch directory is removed on normal completion, cancellation or failure. Abnormal process/machine termination may leave a generated scratch folder or unreferenced media file; the editor does not delete arbitrary workspace files.

The same audio waveform, preview and FFmpeg mix paths used for imported audio handle this voice clip. Captions are not automatically fabricated. Use actual local Whisper recognition if desired, or author separate captions. A whole-project Generate edit is a separate operation and can reset the timeline as documented; existing voiceovers are assets you can select in Audio roles.

Run actual offline integration test (requires local Piper/model, Chromium, Playwright and FFmpeg):
```sh
EG_PIPER_BIN=/absolute/piper EG_PIPER_MODEL=/absolute/en_US-voice.onnx EG_BINARY=target/release/edit-genjutsu EG_CHROMIUM=/path/to/chromium python3 tests/voiceover_browser.py
```
The test uses a short original sentence, technical sine calibration WAV and no external model service. It verifies unavailable setup, explicit action, measured PCM waveform, one revision/undo/redo, overlap/stale/short-scope refusal, real cancellation, restart persistence and decoded AAC/H.264 export. No synthetic voice imitation or broad language/voice-accuracy claim.

## Narrate a scripted edit
A supported theme can persist exact factual Scene narration scripts separately from its displayed headline. After generating and reviewing that edit, open Voiceover, expand **Review exact scene scripts**, then explicitly choose **Narrate this edit**. The local configured English Piper speaks those stored scripts verbatim; it does not propose new facts, call a provider, or use background music. The batch has a 12-scene / 60-second range / 2000-character (4000 UTF-8 byte) limit, 32 MiB aggregate validated WAV limit and 180-second total time limit. All narrated scene edges must lie on the frame grid and their ranges must not overlap. Other scenes remain silent.

The batch synthesizes each scene sequentially, reports actual completed scene count, and checks measured audio duration. If a later cue cannot fit, the entire batch is rejected with the affected scene and timing; no hidden shortening, speed change or partial insertion. Extend that scene (without overlap), regenerate a longer theme edit, or use the explicit single-voiceover action for individual text. An existing Voice clip intersecting any scripted scene range blocks the batch; the app does not replace or delete Voice, Music or SFX tracks. Cancel is exact to the active job. Every generated WAV and Voice clip is committed together in one project revision and one Undo; any cancellation, stale project edit, excessive cue or failure drops all staged files. A split Scene retains its exact script on the left half only, so splitting cannot duplicate narration; the new range may need adjustment before narrating.

Actual end-to-end integration test using already configured local Piper and Chromium:
```sh
EG_PIPER_BIN=/absolute/piper EG_PIPER_MODEL=/absolute/en_US-voice.onnx EG_BINARY=target/release/edit-genjutsu EG_CHROMIUM=/path/to/chromium python3 tests/theme_narration_browser.py
```
Original synthetic sports scripts only. Tests persisted exact scene text, all audible clips and waveforms, one undo/redo, 180-frame AAC/H.264 export, later-scene fit failure, exact job progress/cancellation and stale-project rollback after staged scene files.
