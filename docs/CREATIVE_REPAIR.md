# Improve edit: review source repetition

The optional **Improve edit** button beside Creative direction is a bounded, explicit follow-up to the scheduled creative review. It is available before export, always measures the *current* project/revision, and never changes the timeline just by opening the review.

## Scope

When one imported still accounts for at least 60% of scheduled base-layer time and the longest still hold is at least 3 seconds, the server evaluates at most eight eligible Media clips. A candidate clip must be a full scheduled base run, at least half a second long, and have zero source-in. The proposed replacement must reduce the overall dominant still share by at least ten **percentage points** without making the longest still hold longer. This threshold is intentionally meaningful for this narrow action, not a creative quality score.

The choices are distinct unused still-image assets already imported into the current project; no network retrieval, model invocation, semantic matching or automatic selection. The dialog displays the old image, target shot's start/end and existing cover/contain fit, candidate image thumbnails where supported, and exact before/after scheduled measurements. The user chooses an image and explicitly clicks **Apply selected replacement**. Source relevance, rights and image framing must be reviewed by the user. Existing fit, transforms, timing and keyframes are preserved; a differently shaped image may appear differently within that fit. Only a single Media clip's asset ID changes. All asset records and provenance, other clips, audio, text and durations remain intact.

The fix is unavailable when there is no unused still, a single hold cannot be improved by changing one clip, the selected base clip is ambiguous, or the project exceeds bounded review limits (96 clips / 30 assets). Video replacement and timing adjustment are deliberately outside this action.

## API / integrity

Authenticated POST `/api/creative-repair/preview` accepts exact `project_id, revision` and returns a read-only `review` with a proposed clip, current image metadata, explicit choices, and metrics. POST `/api/creative-repair/apply` accepts the same exact context plus `clip_id, asset_id`; the server recomputes the entire suggestion and rejects arbitrary targets, non-choice assets, changed projects/revisions, busy jobs, unavailable fixes, or insufficient improvement. It commits one ordinary validated update with one history entry, emits genuine Assets/QA events, and reports before/after measured scheduled dominance. One Undo restores the previous project. The prior export remains a separate snapshot; preview and export the revised timeline when satisfied.

This repair cannot guarantee a more attractive or semantically coherent video. It addresses only measured base-source reuse, without claiming pixel visibility or similarity, and leaves creative control with the user.

## Checks

`cargo test --release creative_repair` covers meaningful measured decrease, selection of a full base clip, no repair when a single long hold or no unused asset exists, and exact preservation of non-target fields. After integration, `EG_TEST_BINARY=... EG_CHROMIUM=... python tests/creative_repair_browser.py` uses real generated local images and audio: opens a genuine read-only suggestion, rejects invalid/stale requests, explicitly selects one image, verifies actual changed Canvas pixels, reads the native exported creative review, confirms one Undo and cross-project isolation. No external provider is used.
