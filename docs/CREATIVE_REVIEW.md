# Creative review (advisory)

The QA worker now describes both the editable project and the real decoded export. It does **not** claim a single quality rating, semantic similarity, professional aesthetic judgment, speech recognition, or ground-truth readability. A quiet intentional hold can be a good edit; these are suggestions for the editor or director to inspect.

## Timeline metrics

The report uses export-frame timestamps, half-open clip ranges, and bounded input (at most 1,600 clips, 512 assets and 3,600 output frames). Larger projects retain normal export validation but skip this optional analysis.

* Scene changes and changes per minute describe scheduled active Scene clips, rather than visual pixel cuts. Base source switches count adjacent different scheduled base identities. Repeated source runs and dominant imported still share reveal how often one view is reused (asset IDs, not semantic or image-similarity judgment).
* The **scheduled base** is the first non-fully-hidden Media layer in renderer draw order (lowest layer/order). It may be covered by other Media, graphics or alpha overlays. Report percentages use the full project duration. Scheduled video on any layer does not establish motion; for example, an animated overlay above a long still leaves the base still classification intact.
* Nominal longest still hold describes continuity of the base asset across clips, even with crop or transform animation. The conservative unanimated base hold excludes clips with any authored motion preset or keyframe. Other layers can still change visually.
* Distinct composition signatures at visible scene midpoints describe presentation/layout/theme, scheduled base identity/crop/motion, and native graphic family/width. Text or clip ID changes alone are not a new signature. These quantized signatures are not decoded pixel hashes or subject uniqueness.
* Caption hold and non-space character counts per second are reading-load heuristics (20 chars/sec and at least 8 chars in less than 0.6s). They are not language-aware speech alignment or universal readability thresholds. Plate contrast below 4.5:1 is computed only for explicit typography plates; no OCR, image contrast inference, or claims about occlusion. Clean scene headlines are excluded because they are not rendered. Text baked into pixels is not independently assessed by the general creative reviewer; the optional scoped stock-video source-text veto is a separate sampled local guard.

## Decoded output

The existing visual audit still decodes the actual finished H.264 file at 2 samples/sec, scaled 64×114 grayscale. It adds mean, median and 90th-percentile absolute luma change (0–255) between sampled frames, longest contiguous low-change pair run (MAD below 1.5), and counts near-black samples approximately near versus outside scheduled **black dip** transitions. The dip windows use contiguous scenes with the renderer's capped half-duration and a half-sample-plus-frame uncertainty margin. Sparse sampling can miss rapid cuts, flashes, VFR motion, and short transitions; it cannot prove full-frame duplicates or diagnose exact glitches. A near-black frame outside the windows may be entirely intentional.

When the timeline completes, the QA worker emits a concise review and up to three suggestions. The finish API returns additive `creative_review` and `decoded_advisories` fields tied to the exported snapshot, while `quality` retains prior fields and adds `motion`. The collapsed export-panel Creative review shows metrics and actionable observations. Valid output is never rejected for these editorial heuristics; existing corruption/frame-count/decoder validation stays authoritative.

## Checks

`cargo test --release creative_qa` covers repeated base still with animated video overlay, varied image/video scenes, repeated source runs, scheduled versus actual movement distinction, caption reading load/explicit contrast, and valid/invalid transition windows. `cargo test --release quality` tests sample statistics and dip-near black counts. After a native build, `EG_TEST_BINARY=... EG_CHROMIUM=... python tests/creative_review_browser.py` checks actual local generation QA event, repeated versus varied native export, decoded motion statistics, and real read-only review panel through Chromium using original generated patterns/video.

### Decoded final audio (advisory)

The export also returns `audio_quality` and `audio_advisories`. A bounded
local FFmpeg pass streams native decoded sample-rate PCM from the completed
encoded AAC, without storing samples. It reports channel count, decoded
duration (including codec padding), sample peak, samples at or above full
scale, and active versus near-silent quarter-second RMS windows (−50 dBFS
threshold). A project with no scheduled audible audio and no encoded audio
stream is intentionally silent, not a warning. If audible audio was scheduled
and the decoder sees no stream or only near-silent windows, review the source
and levels. Sample peak is not measured true peak, integrated LUFS, or proof
of audible distortion. The pass does not modify audio, and the advisories do
not invalidate otherwise valid exports.
