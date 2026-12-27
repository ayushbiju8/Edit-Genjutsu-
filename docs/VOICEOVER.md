# Optional local native voiceover
Voiceover is an explicit user action, separate from automatic editing and speech recognition. Local Piper mode has no bundled voice, paid model, cloud call or model downloader. Install a local Piper executable and an appropriate locally available licensed English eSpeak ONNX voice model/configuration; you are responsible for their licenses and installation. Configure absolute paths before starting the editor:

```sh
export EG_PIPER_BIN=/absolute/path/to/piper
export EG_PIPER_MODEL=/absolute/path/to/en_US-voice.onnx
./target/release/edit-genjutsu
```

The local child process sets the [ONNX Runtime process-lifetime telemetry opt-out](https://github.com/microsoft/onnxruntime/blob/main/docs/Privacy.md#disabling-telemetry) before model initialization. This applies to supported ONNX Runtime builds, including the tested local Piper runtime; a user-supplied executable is not an operating-system network sandbox.

The corresponding `en_US-voice.onnx.json` must already exist. This initial implementation intentionally supports installed English eSpeak voices only; other languages and model types may require additional phonemizers and are not claimed offline. Use a trusted executable; the editor never accepts a binary path, shell command or arbitrary argument from a browser/API request. Its fixed Piper invocation reads only the user-provided text on stdin and emits PCM WAV to stdout. Local Piper mode performs no network request. The environment-configured executable/model and their libraries must themselves be trusted and fully installed.

Click **Voiceover** in the Assets panel. The dialog shows availability, accepts one exact short plain-text paragraph (up to 500 characters and 1000 UTF-8 bytes, punctuation rather than newlines) and an explicit start/end frame range, initially the selected Scene interval or playhead to the project end. Click Generate locally. It does not automatically run when text changes or contact an external provider. The resulting original synthetic audio becomes a locally generated Asset plus a real **Voice** clip, inserted at the selected start with measured retained PCM duration and at most one timeline frame of trailing silence. Existing speech, Music and SFX are untouched. Overlap with an existing Voice clip is refused; choose a different start or explicitly edit/remove the existing clip yourself. If the generated speech will not fit, shorten the text or select additional time; no automatic speech truncation or tempo/pitch change. Cancel requests are scoped to the exact local job and accepted only before the atomic commit.

The app caps the body (4 KiB), text, actual decoded mono/stereo PCM16 WAV (8 MiB, 8–48 kHz, 0.05–60 seconds), and subprocess execution (75 s). It validates actual PCM samples and refuses silent or malformed output. All original audible sample frames and internal pause timing are retained, with bounded local Piper speech preparation described below; silence is appended to align the frame grid. A synthetic Piper provenance record stores sample-rate/channel/retained/padded counts and optional preparation measurements, but never the executable/model path. Generated media remains available for ordinary undo/redo. Asset and Voice clip are saved together in one durable project mutation and one undo; a cancelled, stale or failed request does not commit a project change. A private per-job scratch directory is removed on normal completion, cancellation or failure. Abnormal process/machine termination may leave a generated scratch folder or unreferenced media file; the editor does not delete arbitrary workspace files.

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

## Local Piper speech preparation

New locally generated Piper narration is prepared consistently before its
duration is checked against the scene. Imported recordings, existing
Voice/Music/SFX clips and user-selected ElevenLabs audio are **not** changed
by this preparation. No music is created.

Only leading/trailing digital near-silence (every channel within two
signed PCM16 LSBs of zero) may be removed, and only outside 60 ms onset
and 100 ms tail guards, with at most one second removed per edge. A sample
above this very low threshold is never cut; internal pauses and all
retained sample timing remain intact. The speech is not sped up, pitch
shifted, compressed dynamically or rewritten to fit a scene. When the
raw model has non-silent outer edges, no edge trimming occurs.

The editor measures an active-speech RMS amplitude proxy over 20 ms
blocks (relative and absolute quiet-block gates), and applies one static
gain toward **−18 dBFS active RMS** with a maximum boost of +6.02 dB
and a **−2 dBFS sample-peak ceiling**. The peak constraint takes
precedence; high crest-factor or very quiet cues may remain below the
RMS target. This is not a true-peak limiter, integrated LUFS
normalizer, denoiser or guarantee that every source has identical
perceived loudness. Static gain avoids dynamic pumping, and the
existing export mix/limiter still controls combined tracks.

New synthetic provenance records the raw input sample-frame count,
leading/trailing near-silence removed, active RMS before/after,
sample peak before/after and gain in centi-dBFS / centi-dB. For prepared
assets `original_samples` is the retained unpadded frame count and
`padded_samples` includes only final frame-grid silence. The validator
requires raw count = retained count + both removed edge counts; old
assets without processing metadata retain their previous semantics and
are not reprocessed. The resulting speech must still fit its authored
scene or the atomic operation fails without mutating any clips.

## Optional ElevenLabs BYOK cloud narration

Offline Piper remains the default; no account, API call or fallback occurs
automatically. To use an authorized ElevenLabs account, set these variables
on the editor host before launch (do not put the key in the project, source
code, command history, browser or screenshots):

- `EG_ELEVENLABS_API_KEY`: your API key with text-to-speech permission.
- `EG_ELEVENLABS_VOICE_ID`: an exact voice ID you are authorized to use, not
  its display name. Choose a voice from your account or permitted voice library.
- `EG_ELEVENLABS_MODEL_ID`: optional, defaults to `eleven_multilingual_v2`;
  permitted alternatives: `eleven_flash_v2_5`, `eleven_turbo_v2_5`, `eleven_v3`.

Restart the editor. Open **Voiceover**, select **ElevenLabs (BYOK cloud)**,
review text or saved scene scripts, and explicitly acknowledge the cloud
text/credit notice. Generate one voiceover or **Narrate this edit**. Each
script is sent only when you invoke the chosen action. The provider may
charge credits and process/retain text under its terms; do not submit
private text unless you accept this. Cancellation, failure, and speech
which doesn't fit the timeline may still consume credits; no retry, hidden
paid fallback, or automatic rewrite is performed.

The native backend uses the official
[Create speech API](https://elevenlabs.io/docs/api-reference/text-to-speech/convert)
with `output_format=pcm_24000`, fixed HTTPS destination, no redirects or
proxy, a bounded 75-second per-request/180-second batch time limit, and a
60-second raw PCM response cap. The resulting original 24 kHz mono PCM is
validated and wrapped into WAV, then uses the same atomic revision,
waveform, exact script, duration/overlap and cancellation checks as Piper.
Each new asset records the ElevenLabs engine as synthetic provenance, not
an API key or account/voice ID. No speech is cut off to make it fit. If
your plan does not permit the requested format/model/voice, the error is
reported without retrying or switching engine.

Without credentials, the cloud option explains setup and cannot submit a
job. The release is tested against an isolated localhost fake provider
(synthetic PCM, invalid content, auth/limit, redirect, timeout, cancellation).
No real paid ElevenLabs API request or specific cloud voice quality is
claimed by those tests.

## Optional one-run Fact Explainer narration and export

After reviewing an exact public Fact Explainer fact pack, the unchecked
**Automatically narrate the generated scenes with configured local Piper**
option is available only when the local Piper engine is configured.
It authorizes exactly that Generate run. When setup is missing, the
option stays unavailable; the existing local Piper setup instructions
above apply. Selecting this option does not authorize ElevenLabs,
automatic music, any new external provider, or rewriting the authored
scene scripts.

If the current timeline contains Voice clips, the auto-narration run
refuses before replacing it. A new Fact Explainer generation must finish
with a real QA completion and a newer saved revision. The editor then
uses the native atomic batch Voiceover endpoint for every exact authored
Scene script, under the same limits, overlap checks and audio-duration
validation as manual batch narration. A missing script or conflicting
Voice clip blocks the automated narration. No speech is cut to fit.

If **Automatically export after editing** was selected when Generate
started, export waits for the durable, verified local Voice batch and
uses that exact new narrated revision. The checkbox is read once, not
rechecked after the work starts. No automatic silent export substitutes
for narration if a script does not fit, Piper fails, a cancellation
arrives, the project changes, or the result is incomplete. The editor
reports the issue; the user can review the timeline, adjust scene/script
duration, use manual Voiceover, or explicitly export without narration.
Stop during synthesis requests cancellation of the exact native job;
if the batch committed before cancellation, the saved Voice clips remain
editable, but automated export does not start. Existing assets and
other tracks remain available. Ordinary Generate/Refine/Export without
this explicit option follow their existing workflows.
