# Refine the existing edit

The creative direction panel now has **Refine** alongside Generate. It works on
the existing active project rather than regenerating the timeline. Write an
instruction, choose a planner, and optionally constrain it to the selected
clip. The local deterministic planner supports poster/hero/editorial,
dark/paper, contain/cover, rise/pop/drift, mute and quieter. It is not a general
language model: use positive requests with one choice per category. Negative,
conditional, preservation and competing-choice instructions are rejected rather
than guessed. Configured FreeLLMAPI or Antigravity may propose other bounded
revision actions. Use only an already configured, verified-free provider.

The backend requires the exact project ID and revision, checks active-job
locks, and creates a 1–16 edit plan. Allowed operations: text, layout, theme,
accent color, motion, transform, frame-aligned trim/move, existing media
assignment, media effects and audio gain. It cannot reset a project, add/delete
clips, invent an asset, or execute arbitrary code. It validates the whole plan
on a disposable copy and checks identity and revision again before committing.
Repeated/conflicting assignments to the same clip property and plans with no
lasting change are rejected. An invalid, cancelled or stale plan does not change
the timeline or history and emits no committed cursor events.
One undo reverts the entire accepted batch. Worker events and cursor targets
come from actual committed changes, never from the proposed plan alone.

The optional external planner receives only the explicit revision instruction
and bounded alias/timing/settings metadata for up to 96 selected/project clips
and 30 visual assets. Clip contents, filenames, project title, previous brief,
actual IDs/paths, audio, video and raw media are not sent. Select one clip for
very large timelines. The other creative-generation sharing settings are
unchanged. Cancellation prevents commit even if the provider finishes after
the stop request.

Local API: POST /api/revise with project_id, revision, brief, provider, and
optional clip_id (actual local selected ID). Auth and active project context
follow existing local editor APIs. Poll /api/state for real progress.

Tests: cargo test revision; python3 tests/revision_smoke.py (actual service and
loopback mock provider); python3 tests/revision_browser.py (browser dialog).
No paid model is required for these tests.
