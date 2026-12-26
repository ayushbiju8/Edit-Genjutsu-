# Sports / Player Card Analysis

Choose **Local planner → Sports / Player Card Analysis**. Import (or paste)
a structured eFHUB base-card snapshot in the dataset dialog and apply it.
The default duration is 45 seconds (60 for nine or ten cards), with a minimum of three seconds per
generated scene. Additional integer frames favor longer exact player-name,
attribute and skill narration phrases; the opening, closing and same-role
comparison use concise speech. The actual local voiceover action measures
each cue and will not truncate or speed it up. One Generate action creates an original opening, one
role-specific base-card scene per supplied card, one same-role comparison
when there is a group of two to four and room in the scene budget, and a
conditional role-choice matrix. A ten-card dataset omits the extra comparison
so scene count stays at most twelve. All visual layers are actual editable
native Graphics primitives; no static template or model call.

The supplied data must match the strict `SportsDataset` / `SportsCard`
fields (see `tests/fixtures/sports_synthetic.json` for a **fictional test-only**
example). Fields include checked date, condition note explicitly stating
zero progression and boosters off, optional exact eFHUB community pack URL
and observed submission count, and 1–10 exact player cards. Each player
has an ID, exact matching eFHUB player page URL, role, base OVR, playstyle,
height, weight, age, foot, condition, 26 bounded integer base attributes,
semicolon-separated listed skills, and optional community tier within its
pack. Duplicate cards, bad routes, malformed/unknown keys and out-of-range
values fail before generation resets the timeline. Import validation does
not independently establish that supplied data is true; verify the snapshot
or use an explicit source research workflow. Ratings are base, not
max-level, and community ranks are labeled as observed snapshot data.

The theme chooses role-specific attributes and a listed skill, and uses a
common 0–100 bar scale (0–120 if a supplied attribute exceeds 100). Each
numeric value is taken directly from the dataset, not invented. Very small
values below the native shape minimum retain the exact numeric label.
The final matrix picks the highest **one specified attribute within the
same listed role**, not a universal ranking or game-performance claim; ties
are labeled. If more than five distinct roles exist, it shows the first
five listed roles and advises reviewing remaining cards. Scenes, actual
graphics and revealed bar layers are committed by the normal worker history.

## Optional exact full in-game card-screen captures

Import your own authorized **complete** local screenshot or video with
the normal Import button first. In the Sports Data dialog, explicitly map
the imported asset to the exact player ID and confirm it is your authorized
full card screen. No artwork is fetched, traced, extracted, recreated or
altered. The complete image/video is contained in an original normalized
inset aperture with no crop or filters; native stat analysis appears below
it. Full context and original aspect ratio are retained. Unmapped cards
use original neutral role badges and dark role colors.

A mapped capture must be a distinct active local image/video asset with
the original safe file route (not a web-sourced asset or generated voice).
Videos must be at least as long as their allocated scene; no automatic loop,
freeze, crop or replacement occurs. The shared Media inset geometry supports
preview, strict export, and the worker's real cursor. Existing position,
scale and opacity keys remain editable. Source fit and color filters are
locked for full-source inset assets; explicit user transforms remain
possible. The software cannot verify that a particular image displays the
selected player: the user's mapping confirmation is required. Only use
captures you are authorized to use for your intended publication.

## Source credits and narration

The project persists the supplied dataset, explicit asset-ID mapping and
exact factual scene narration. The export includes a local source-credits
sidecar with each card's exact page URL, date, condition and optional
community count. Credits do not claim verification of user-supplied values
or licensing of user captures. Visible cards credit eFHUB base and boosters
off; no game art is fetched.

Use the optional **Narrate this edit** action if local Piper is configured.
It reads the exact saved scene scripts; the Sports theme itself does not
synthesize voice or make paid calls. If a measured cue is too long for its
scene, choose a longer duration or manually adjust instead of truncating
speech. Explicitly selected existing imported audio may be used by the
normal local Sound worker. No music is fetched.

## regression

`cargo test sports_snapshot_schema_and_exact_role_analysis`,
`cargo test sports_full_capture_mapping_bounds_and_aperture`.
Actual browser/native export:
```
EG_TEST_BINARY=/path/to/edit-genjutsu EG_CHROMIUM=/path/to/chromium \
  python tests/sports_theme_browser.py
```
The test uses a synthetic dataset and original four-color full landscape
image, never downloads an actual game image. For a user-authorized data
snapshot provide `EG_SPORTS_FIXTURE=/path/to/festive_cards.json`. It checks
native timeline/narration, editable layers/undo, full capture inset pixels,
decoded export, source-credit sidecar and atomic invalid-input rejection.
