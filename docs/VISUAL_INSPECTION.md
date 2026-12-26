# Local source inspection and automatic fit

Open **Local visual inspection** in Assets, choose an imported image or video,
and select **Inspect source**. This is an explicit local computation, not
semantic image recognition. FFprobe reads coded dimensions, codec, display
aspect (including quarter-turn orientation), and video frame rate. FFmpeg
tries one sample for stills or up to eight evenly distributed bin-start seeks
for video, scaling each decoded RGB image to 64×64 for measurement. The UI
shows the actual decoded/requested count, mean gamma-encoded luma, luma
spread, HSV-like saturation, fractions of dark/highlight pixels, mean color
and average RGB change between sampled frames. Requested seek timestamps
are not verified exact presentation timestamps. A partial result is
identified as such; sample changes are not continuous motion or scene-cut
analysis, and dark/low-change samples are not necessarily defects.

The suggested fit compares source display aspect to the current media
aperture (746:600). If covering it would crop more than 20% of source area,
the deterministic recommendation is **contain** (show full source);
otherwise **cover**. Local generation reuses a still-unchanged explicit
inspection when available, or performs a metadata-only FFprobe fallback of
at most two seconds each for up to three distinct selected unknown sources.
No full RGB decoding occurs during generation. Cancellation stops an
in-flight metadata probe. When the default changes to contain, the Assets
worker records exactly which local measurement justified it. A narrowly
positive local instruction such as "Use contain fit" or "Set fit to cover"
overrides auto-fit; other fit/crop cues suppress automatic recommendations
rather than guessing. Manual editing and external provider effects remain
authoritative. If a probe fails or the three-source budget is exhausted,
the existing default fit stays unchanged.

All measurements stay in local memory; no pictures, sample values or
inspection metrics enter provider prompts. The 32-entry bounded LRU report
cache is per process and keyed by asset identity and unchanged source size/
mtime. A project switch prevents access to another project's media. Analysis
requires an authenticated local request for an active imported asset. The
source and all timeline/history data are unchanged by inspection. Only a
subsequent accepted local generation can use fit metadata.

Limits: one explicit inspection at a time; only regular imported files up
to 200 MiB, coded dimensions at most 8192 per axis and 32 MiPixels, videos
up to six hours. Metadata probe is bounded at five seconds, each requested
sample at three seconds, whole inspection at 32 seconds; source protocol/
format whitelist, bounded output frames and FFmpeg threads, no paid calls.
Failed scans explicitly report errors or partial samples. Estimated crop is
geometric; placement may still be altered by a user transform.

API: authenticated POST /api/visual/{id}/inspect, response {report,cached}.
Tests: python3 tests/visual_smoke.py and python3 tests/visual_browser.py
with the built binary; existing EG_TEST_BINARY override and browser fixture
settings apply.
