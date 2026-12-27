# Reference Edit: same-lag contained-motion pilot

The previously stored look.global_motion and raw_look.global_motion are descriptive
only. Reference sampling is normally 8 fps, but the opening raw look samples at
a different rate, often 1 fps. A confidence-weighted bounded translation search
cannot be safely divided by the elapsed time to obtain camera speed. Comparing
those two scores could add the same push/pull to all footage, including moving
subjects or a camera whose search exceeded the available displacement.

This experimental feature measures adjacent frames at the same 8 fps and
48×48 resolution. It is a coherent whole-image translation proxy, not a camera
trajectory, speed estimate, face tracker, stabilization or subject-recognition
system. A pair must have enough luminance texture, low local/uncompensated
residual, low abruptness and no search-edge saturation. A near-identical pair
is a reliable still; otherwise require a supported coherent fit. Known cuts and
gradual transition envelopes are excluded from reference aggregation. A minimum
of four usable pairs and 60% reliable within-shot opportunities is required.
Persist only median, p75 and support counts, not any pixel, translation vector,
timing or sequence. Legacy profiles remain valid but cannot establish motion.

After the ordinary source planner selects actual core intervals, optionally
decode the centered one-second window of each eligible raw shot at the same
sampling lag/resolution. At most 24 shots / 192 returned RGB frames and 30
seconds total optional analysis; process timeout and cancellation apply,
original files are revalidated before/after. If the reference shows reliable
mobile evidence and the raw shot is itself reliably stable, bounded deficit
mapping authors a gentle monotonic contained scale from 0.94–1.0 to 1.0.
Magnitude is limited by both evidence and ramp duration. No extra source
time, crop, speed change, camera rotation, synthesized frame or copied motion
path. Native incoming/outgoing dissolve overlaps hold scale constant, and
remaining core ramp has a smooth curve. Short, unreliable, already mobile,
unmeasured or explicitly no-motion/no-zoom framing receives no scale keys.
All existing cut and original audio intervals remain unchanged.

## Cheap native verification

- Actual synthetic high-detail textures translated two pixels per 8fps sample
  versus stationary texture yield separated same-lag motion evidence; using
  1fps against the 8fps reference abstains. Beyond-search, flat texture,
  foreground-local changes, weak support and too-short intervals must abstain.
- Encode an original 4s synthetic RGB fixture (first two seconds stable,
  second two seconds translated) losslessly via FFmpeg, sample two selected
  raw core windows through native local bounded decode and compare the
  resulting aggregates. Confirm the original bytes hash/equality and real
  cancellation.
- Native composition uses exact same canonical Scene, Media, Voice source_in,
  duration and transitions; only the eligible Media scale keyframes differ.
  Source scale ≤1, monotone easing, incoming/outgoing overlap endpoints equal,
  no unsupported legacy keys and explicit opt-out.

## Future full application QA (not run in this pilot)

Use only original technical patterns with embedded frame numbers and distinct
colored edge markers, not private or downloaded references. Generate a
reference consisting of a reliably trackable moderate pan and separate raw
source alternating still and already-mobile sections. Include enough source
duration for actual native gaps and a longer source whose legacy sparse look
would sample at a slower rate. Import through UI, review same-lag aggregate,
generate reference edit, inspect actual native Media keyframes and worker
counts. Compare no-motion toggle with ordinary generation: exact source
intervals, fades, audio and output duration must match; only eligible scale
keys change. Decode full export and confirm raw frame barcodes and all four
corners remain visible with the contained transform. For overlap fixtures,
decode scale throughout the cross-dissolve and verify no keyframe motion in
either overlapping window. Compare sampled preview/export pixels and raw
audio correlation; no outside requests. The original reference media remains
analysis-only. This does not establish similarity for natural footage,
semantic motion interpretation, or matching a protected reference's sequence.
