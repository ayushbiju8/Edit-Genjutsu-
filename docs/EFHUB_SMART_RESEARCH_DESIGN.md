# Explicit EFHub Smart browser reference research (optional prototype)

The "Smart" button is an ordinary visible site control, not a public build API.
Observed Benatia page: one Smart click populated 64/64 progression points,
displayed OVR 106 and selected Jürgen Klopp and two boosters. These are
an observed build, not an optimality guarantee or a base rating.

## Proposed workflow

* Existing Sports modal keeps the native base-reference research action.
  Separately, an explicit "Research Smart builds (local browser)" action
  requires optional local Playwright + Chromium. No automatic fallback after
  native connection errors. No login, challenge solve, private browser profile,
  raw art URL extraction, image download or external model. Browser normal
  navigation may render the public text/controls; block image/media/ad requests
  in data-only mode. Stop on denied/ambiguous/incomplete data, not guess.
* Accept precisely the existing canonical public campaign URL or 1–7 unique
  exact player IDs. Retain existing app auth/project/revision/request cancellation
  and global reference permit/rate limits. For BROWSER transport, acquire permit,
  reserve existing reference slot, read the fixed robots URL by the selected
  browser transport; feed bounded response to the same strict Rust robots policy
  parser. It is not enough to use a cached robots decision from another action.
  Check campaign and every exact player path against that policy. Same global
  pacing between all top-level requests, including robots, at least five seconds
  after completion conservatively. Respect HTTP429/503 Retry-After, no automatic
  retry, no alternate origin or network changes. Stop on challenge/redirect.
* Campaign: one exact normal page navigation, bounded public HTML response
  passed locally through existing strict parse_tier; derive unique roster and
  observed tiers/count from the public rendered evidence. No media URLs emitted.
* Card: one exact normal page navigation, bounded original HTML response parsed
  using existing strict parse_player for base facts (before Smart changes).
  Verify page heading/role/ID and visible zero-point base evidence. Click exactly
  one enabled visible Smart button, no Max or guessed progression math. Poll
  bounded actual UI until stable observed nonzero total, points used == total,
  all 10 allocations, exact OVR/role and all 26 stats. Require selected manager
  name/style/rating and two visible booster labels/control states; actual Skill FX
  state, condition and optional displayed stamina/level. Reject if any required
  facts ambiguous. Values may include bonuses already: record displayed number
  and bonus annotation independently, never add the bonus again.
* Only typed facts returned from local helper; any raw page response used by
  existing Rust parser must be bounded in local ephemeral memory/pipe, never
  logged, retained, sent to a model or returned via browser API. Full-page
  contextual screenshot is a distinct explicitly authorized action and not
  necessary for data-only research. It may need its own trained display
  provenance and must not falsely label a Smart screenshot as base.
* Recheck active project/revision before returning. Fill reviewed JSON field
  only. Explicit Apply then Generate. Do not persist/replace timeline on lookup.

## Dataset contract (coordinated with Sports theme)

Base SportsCard fields remain unchanged. Optional `trained_builds` map is keyed
by exact efhub_id, each value a strictly validated snapshot:

- build_mode="smart", source_url, checked_date, display_ovr
- level and max_level optional if actually displayed, distinct from point allocation; points_used >0, points_total and equal
- allocations exactly shooting, passing, dribbling, dexterity,
  lower_body_strength, aerial_strength, defending, gk1, gk2, gk3
- manager_name, manager_playstyle, manager_rating only when actually observed; manager_proficiencies is the observed list, not a selected-style inference
- boosters: up to two observed {label, enabled} records; unknown enabled state is null; skill_fx_on, condition,
  optional observed stamina_percent
- stats: exactly 26 actual displayed trained values; stat_bonuses only observed
  annotations (not calculated); optional capture_sha256 only when matching
  authorized contextual image evidence exists.

Do not silently mix base and trained cards in a ranked comparison. Per-card
manager/booster/build condition must be visible in final editorial content.
No claim that Smart is mathematically optimal.

## Current evidence and gates

Native parser verified seven public base cards previously. Native integrated GUI
lookup here failed on connection twice, including installed system trust; no
further native attempts. The one separately authorized actual UI observation
showed Smart operates without login on the inspected card. Browser transport
requires normal host connectivity; neither public success on another browser
nor synthetic test proves this app's final end-to-end transport.

Before integration, inspect actual selected manager style/rating and label-to-
booster pairs in DOM, then test a synthetic local original DOM that performs
Smart action (valid, duplicate controls, partial allocation, contradictory stats,
challenge, unexpected navigation, authorization and stale-scope cases). Test-only
loopback target strictly separate from production. No protected art in fixtures.

## Optional prototype setup

The explicit Browser Base/Smart buttons use `EG_ENABLE_EFHUB_BROWSER_RESEARCH=1`
on the local server. Python 3, Playwright and Chromium must already be installed.
Set `EG_EFHUB_CHROMIUM` to a locally installed executable when needed, and
`EG_EFHUB_BROWSER_RESEARCH_HELPER` to the absolute installed helper path if
running the repository binary outside the packaged layout. Optional locally
configured `EG_EFHUB_BROWSER_PROXY` is not taken from a request. A standard
trusted certificate setup is required; verification is never disabled.
The optional no-sandbox flag is the same explicit environment setting as
contextual capture for isolated QA environments; leave browser sandbox on
for real local use.

Production uses fixed exact origins/paths, browser resources limited to the
same EFHub origin and ordinary GET loads, blocks images/fonts/media and
WebSockets, caps original page response and subprocess output, and aborts on
redirect/error. The helper's loopback fixture argument is test-only and the
native app never passes it or the enabling environment variable. Existing
project auth, request IDs, review state, cancellation, shared reference permit
and server-side robots parsing are retained. Use manual verified JSON if
public markup, transport or required displayed facts are unavailable.
The native/browser route choice is explicit; no automatic retry or fallback.
