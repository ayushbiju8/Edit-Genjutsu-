# Optional contextual EFHub page capture

The Sports theme can use ordinary full public EFHub player-page screenshots
when the user explicitly requests them and confirms the intended use rights.
This is an optional **local browser** capability, not an artwork extractor
or a licence to republish any game image, logo or site graphic. No account,
login, CAPTCHA handling, raw artwork URL request, image extraction, model
input, screenshot crop or AI alteration is involved. The core editor and
the factual research adapter work without this capability.

## Optional local setup (Linux)

Use your already installed trusted Chromium/Chrome browser. Install the
optional Playwright **Python library** into a local environment you control:

```bash
python3 -m venv .efhub-capture-env
. .efhub-capture-env/bin/activate
python -m pip install playwright
# Use your actual installed browser executable path:
export EG_EFHUB_CHROMIUM="$(command -v chromium)"
export EG_ENABLE_EFHUB_CAPTURE=1
export EG_ENABLE_EFHUB_BROWSER_RESEARCH=1
./run.sh
```

If Chromium is named differently, set `EG_EFHUB_CHROMIUM` to its actual
trusted absolute path (e.g. your system Chrome executable). There is no
automatic browser download, Playwright browser install or mandatory Python
dependency for ordinary editing. The optional helper is packaged in
`scripts/efhub-capture.py`; `run.sh` resolves it relative to installation.
When launching the binary directly from its normal package, the app looks
next to the executable for `scripts/efhub-capture.py`. For a dev/custom
installation explicitly set `EG_EFHUB_CAPTURE_HELPER` to the trusted absolute
path of that same shipped script. The helper runs with a restricted local
runtime environment, normal HTTPS certificate verification, fresh browser
context, no saved account/cookies or model keys. If you use a locally
configured HTTP(S) browser proxy, `EG_EFHUB_BROWSER_PROXY` can supply the
server URL (no embedded credentials). The app does not change trust stores
or bypass invalid TLS. Use a trusted system browser with its sandbox; the
no-sandbox switch is solely for explicit isolated test environments.

## One explicit capture action

1. Select **Sports / Player Card Analysis**. Research or provide the exact
   base-card dataset and review the player IDs, facts and source URLs.
2. In the dataset dialog select one to seven exact player IDs, confirm
   intended contextual capture rights and click **Capture selected full
   pages**. The optional "observed display" checkbox must additionally be
   enabled if you accept separately labelled boosted/uncertain displays.
3. The explicitly selected browser transport reads the fixed public EFHub robots page using the installed browser research helper; both optional setup flags are required. This is not an automatic fallback from native reference failure or denial. The app checks the same strict Rust policy and shares the factual
   adapter's single-operation pacing/cooldown. No retries, no challenge
   solving. Each normal browser navigation is at least five seconds apart
   and has a bounded deadline. Only the exact canonical player URL is
   allowed as top-level navigation; ordinary HTTPS first-party/observed
   EFHub image CDN subresources render inside that page, unrelated hosts,
   subframes, downloads and websockets are blocked.
4. The helper verifies the exact visible player name/role/OVR, canonical
   URL, zero progression, normal booster controls, one fully visible
   observed stat row, loaded in-viewport full card image and visible
   heading. "Base verified" requires both boosters visibly off, manager 70,
   Skill FX off, displayed OVR and all 26 visible stats matching the
   supplied base snapshot, and no bonus. If normal public controls still
   show differences, an explicitly accepted screenshot is labelled
   boosted observed (visible booster or bonus) or uncertain observed.
   The displayed OVR and observed attribute/bonus are recorded. No pixel
   correction or fake base claim is made.
5. The ordinary 1440×1080 viewport JPEG is staged unchanged. Rust checks
   exact ID, source URL, bounded bytes, SHA-256, dimensions and actual image
   decoding. All selected pages must pass; any mismatch, challenge, rate
   limit, timeout, project revision change or cancellation discards staged
   files. Capture commits the imported assets as one undoable operation,
   without resetting the timeline. Cancel stops after the current bounded
   page. Captured asset provenance is separate from a media licence.
6. Review the proposed exact player-to-asset mappings, each observed
   display condition (and source page if necessary), confirm and **Apply
   dataset**. Then Generate explicitly. Captures remain full-source
   contain in the native analysis inset. The visible separate label
   indicates "EFHub display: base/boosted/uncertain · overlay: base"; the
   overlay always comes from the reviewed base dataset, not inferred image
   stats. A capture cannot be reassigned to a different player or changed
   factual snapshot. Original neutral role cards remain available for
   unmapped players.

Site layout and display defaults can change; a refused page is not a
signal to circumvent the site. If rights/access/verification are unclear,
use your own authorized locally imported full card-screen capture or the
original neutral cards. This feature has no independent evidence of
game-art reuse permissions, an actual gameplay ranking, or a guarantee
that all public pages always have a base display.

## Regression proof

Run the local original-page fixture without a real EFHub capture:

```bash
EG_CHROMIUM=/path/to/chromium python tests/efhub_capture_helper.py
```

This explicit direct test-only fixture mode is never passed by the app.
It checks real Chromium full-viewport screenshots, base and separately
observed boosted metadata, and refusal of a mismatched player. Rust tests
check strict provenance and one atomic decoded asset import plus stale
revision cleanup. Runtime availability and actual public layout/rights
must be checked separately on the user's machine.
