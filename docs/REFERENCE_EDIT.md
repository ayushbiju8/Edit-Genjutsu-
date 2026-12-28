# Reference Edit

Import two distinct original local videos: the example/reference whose
general editing characteristics you want to study, and the raw footage
you want edited. Select the local **Reference Edit** theme, choose both
files and confirm you have permission to analyze the reference. Analysis
is local; the optional **Analyze reference** preview measures the same
bounded aggregate signals used by Generate.

The local FFmpeg analyzer estimates shot cadence (median/percentiles,
coarse duration bins and evidence strength), orientation, brightness,
contrast, saturation, global motion, and optional broad audio-energy
transient statistics, plus optional repeated-event estimates of abrupt cuts,
fades/dips and moving dissolves. Strong gradual evidence can consolidate
multiple cut-like samples into one approximate internal boundary; opening
and closing fades do not count as interior edits. It discards reference samples; no reference frames,
audio samples, melody, speech, titles, logos or exact timestamp sequence
enter the output. The optional raw look sample supports a gentle relative
exposure/color adjustment, bounded to conservative factors. A sparse
sample does not represent every scene. Dominant repeatedly supported abrupt versus gradual evidence takes priority
over cadence-only transition policy. Gradual evidence can request matched
real moving-frame dissolves where the raw source has usable handles. Weak
or ambiguous evidence falls back to cadence. The analyzer does not infer
exact transition effects, object identity, beat sequences or proprietary style.
Transition hypotheses are conservative and can miss complex/weak gradual
changes or overcount cut-like samples. They are not trained classifiers or
a guarantee of exact scene count on arbitrary references.

### Optional mixed transition matching

Strong, repeated evidence of both families (at least two abrupt and two
gradual interior boundaries, confidence at least 0.60, with the combined
count equal to the measured cut candidates) can select an unordered mixture.
The gradual fraction includes fade/dip and dissolve hypotheses; it does not
reconstruct the original fade or reproduce the reference effect. During
Generate, the native planner rounds that fraction times the number of raw
scene boundaries to a target dissolve count, then limits it to real safe
raw handles of at least three frames. It spreads the selected moving
dissolves across raw boundary indices, not the reference sequence; remaining
boundaries stay hard cuts. Existing moving-frame and complementary raw
audio crossfades are used only where handles permit.

**Analyze** reports the potential aggregate target, not the actual applied
transition count. Generate reports the actual and target counts in the
Motion worker log. Explicit hard-cut instructions override the mixture.
Weak/missing or single-family evidence retains the normal dominant-character
or cadence policy. A short or tightly cut raw source may support fewer
dissolves than the target, including none. A mixed reference never triggers
raw audio onset alignment, even if hard cuts are explicitly requested.
No reference transition order, clip, audio, or distinctive effect is reused.

Generate uses the raw footage's local salience/quality analysis and
adjusts preferred shot count and distribution based on the reference
cadence, only when evidence is sufficient. Low-confidence measurements
retain the existing Highlights selector. Actual selected windows remain
chronological, non-overlapping, frame-aligned and non-repeating; adjacent
windows merge, and short/near-full source ranges cannot be artificially
chopped just to match a cut count. The output uses the reference's broad
portrait or landscape orientation and contains the raw image rather than
cropping away people or objects. The optional soft backdrop uses only the
same raw frame in the unused side/top bars, leaving foreground containment
and source timing unchanged. Native effects are editable.

### Optional same-lag contained motion

The legacy global-motion proxy is descriptive only: the reference and
opening raw look can use different sampling rates, so their old scores are
not compared. The optional same-lag aggregate instead measures coherent
whole-image displacement at 8 fps on 48×48 samples. It excludes known
cuts and gradual transitions and needs at least four usable pairs and
60% reliable within-shot opportunities. Median and p75 are dimensionless
proxy values, not physical camera speed or a trajectory. A reliable mobile
reference requires median ≥0.14 and p75 ≥0.22. Analyze shows only this
reference support; it does not establish a raw shot's deficit or promise
animation.

During Generate, independently decode bounded centered one-second
windows of already-selected raw shot cores at the same lag/resolution.
At most 24 shots and 192 RGB frames are sampled, with a 30-second optional
analysis budget. Only an eligible, reliably stable raw shot with a measured
deficit may receive a gentle monotonic eased scale from 0.94–1.0 to 1.0
(maximum six percentage points; ramp duration can further reduce that).
Incoming and outgoing dissolve overlaps hold scale constant. No crop,
source interval change, speed change, extra frame, synthesized content,
reference motion path, or audio change. Short, already-mobile, weak,
unmeasured or unsupported shots remain unanimated. Explicit “no motion”,
“no zoom” or “static framing” also disables this adaptation. See the
[same-lag pilot details](REFERENCE_SAME_LAG_MOTION.md).

### Optional muted color matching

A low-saturation reference supported by at least 12 usable samples and half
the sampled frames (excluding fades, transitions and extreme brightness)
can trigger a selected-shot calibration: median saturation ≤0.10 and p75
≤0.16. The same bounded local raw-core samples used for motion analysis
are shared where possible. Analyze reports evidence, not an applied grade.

Generate selects constant, editable brightness (0.85–1.20), contrast
(0.85–1.15) and saturation (0.45–1.0) factors per selected clip, including
its moving dissolve handles. Candidates are compared with the original
raw core for sampled channel clipping, extreme luma and retained contrast.
Warm-midtones evidence raises the saturation floor to 0.60; this is not
skin or face recognition. Adjacent grade changes are bounded to 0.10
brightness, 0.10 contrast and 0.15 saturation. The bounded deterministic
search must improve its sampled weighted objective and median estimated
saturation relative to the baseline grade, or it abstains and retains the
existing grade. The estimate uses a simplified CSS-like color model; it is
not a perceptual guarantee. No LUT, hue mapping, exact reference palette,
frame, source interval or original raw audio is copied or changed.

“No grade”, “original colors” or equivalent explicit opt-outs retain raw
colors; “subtle grade” and “preserve skin” disable the stronger calibration;
“no desaturation” also retains the original saturation factor. The native Colour worker reports actual adoption or
fallback, and all selected grade factors remain editable. Results vary with
raw footage and source exposure.

### Quality-gated cadence fidelity

When a high-confidence reference cadence prefers more shots than the
canonical raw-footage selection actually contains (touching source
windows merge), the local non-rhythm planner may evaluate one strictly
separated alternative. It retains the aggregate preferred durations,
requires meaningful raw-source gaps and exact total frame coverage, and
checks source salience, poor-quality sample coverage, protected moments
and sampled boundary costs against the canonical plan. If the alternative
fails, the existing fewer-shot plan remains. No raw footage is repeated,
no fake cuts are inserted, and no exact reference shot times are copied.
Strong original-audio rhythm matching retains its existing canonical
shot-count contract. The Cut worker reports preferred, canonical and
selected counts; a reference analysis alone is not a guarantee of a
particular shot count.

### Dense abrupt-reference muted color support

When the normal exclusion around transition samples leaves too little
usable color evidence, a strongly corroborated fast all-abrupt reference
may evaluate color with only one adjacent sample excluded. This is not
used for motion, cadence or mixed/gradual references. Every detected
shot must have at least two valid interior samples and satisfy muted
median and p75 saturation limits; the global muted-evidence thresholds
and half-sample coverage gate still apply. Very brief inserts below the
sampling resolution may be missed.

The raw-clip sampler now distinguishes actual color frames from stable
motion frames. A source clip containing an internal cut or fade can
supply all of its actual sampled colors, but that window is not evidence
of stable motion. The constant per-clip grade is accepted only after
comparing each measured raw frame to its own candidate-grade result
for additional clipping, extreme luma and retained contrast. This avoids
a preclipped flash in one frame concealing clipping in another. It is a
sampled safety guard, not a guarantee for every unsampled source frame.

### Corroborated fast-cadence alternative

For strongly evidenced (~0.75 or higher on both heuristic cadence and
transition measures) references with at least six observed abrupt interior
cuts, no admitted gradual candidates, a median of 0.65–1.30 s, a short
p75 and predominantly short durations, the normal confidence-weighted
planner may be overly slow. Generate can consider one faster strict
source plan targeting the larger of the measured median and measured
mean shot duration (minimum 0.75 s), only when those measurements
agree within 25%. This does not change the stored evidence or learn
individual cut times. The alternative must improve both median and
mean pacing against the already quality-gated standard edit, with
at least 1.5 sampled raw quality opportunities per proposed core,
genuine source gaps and unchanged salience, poor-quality, boundary
and protected-moment guards. If the comparison fails, the standard
edit remains. Explicit slower pacing requests and actionable retained
raw-audio rhythm keep their previous path. The Cut worker reports
actual adoption or rejection, not a promise of a cut count.

### Optional rhythm matching

If the reference contains repeatedly supported abrupt cut events associated
with regular audio-energy onsets, the analyzer can retain an aggregate
coupling estimate (matched cut count and chance-adjusted evidence).
It does not retain the onset sequence, phase, beat grid, audio samples,
melody, or individual cut times. This is a hypothesis about broad editing
rhythm, not beat or genre recognition.

For a hard-cut edit with original raw audio retained, strong evidence can
give a bounded preference to incoming cuts near the **raw recording's
own** energy transients. The planner compares that candidate against its
canonical visual-cadence plan. It accepts it only if there are more
supported incoming-cut matches, the shot count and exact duration are
unchanged, and visual quality remains within bounds. It does not change
source playback speed or add audio. Muted, silent, irregular, ambiguous
or insufficient footage retains the canonical plan. The actual worker
report distinguishes adopted alignment from fallback.

**Keep original raw audio** defaults on. Audio is derived only from the
raw footage and follows its source intervals with complementary fades
where needed. Turning it off makes a silent edit. Reference audio is never
copied. No soundtrack or generated footage is invented; this is not a
tool for cloning a copyrighted trend, music, hook or exact edit.

The aggregate style profile and distinct asset IDs are stored in the
editable project; the reference remains analysis-only and is absent from
the generated timeline. The native generation is one undoable revision.
The optional analysis response is project/revision-bound; it is not a
client-supplied edit plan. Invalid/same-file inputs, cancellation and
recordings outside bounded limits are rejected. Reference max 90s/200 MiB;
raw footage max 300s/200 MiB. Raw original audio extraction is bounded to
120s recordings; select shorter footage or explicitly mute. Edit duration
is a ceiling, not a promise to pad or repeat a short source.

**What this verifies:** measurable relative style adaptation on original
synthetic references and raw footage, with no reference-content reuse.
It does not establish indistinguishable editing quality for an arbitrary
Instagram trend. To test a specific trend, provide your authorized
reference video and raw footage; compare actual rendered outputs.

### Source-preserving natural grade

A brief requesting natural colours, a subtle or gentle look, preserved skin
tones, or no desaturation (without an explicit strong grading request) now
prioritizes the original footage over reference exposure matching. There is
one common, conservative adjustment across the selected shots. Brightness and
contrast cannot be reduced to match a dark reference, and sampled before/after
clipping and luminance separation checks guard small positive adjustments.
Incomplete evidence retains the neutral source look; no desaturation locks
saturation at 1. Explicit no-grading/original-colour instructions take
precedence, and explicitly strong grading without a conflicting natural-look
instruction continues to use the existing relative-grade path. Worker events
report the actual applied range. These are bounded whole-frame sample checks,
not object-region color correction or a guarantee against every clipped pixel.

For explicit hard-cut, subject-first Reference Edit with the optional local
object detector, an additional bounded original-only source-change scan
measures high-scoring abrupt visual discontinuities. Candidate windows,
opening refinements, and diversity replacements cannot overlap a measured
discontinuity band. If the scan or exact-duration constraint cannot establish
that result, the job reports the limitation rather than claiming continuity.
Scene-change evidence is not semantics: foreground occlusion, a person in the
background, or an interrupted sports maneuver may still fail editorial QA.
Smooth-transition handle evaluation and legacy edit modes are unchanged.

A bounded second detector pass is available in the same explicit hard-cut
workflow. Candidate cores are checked for one spatially coherent sampled
track, coverage near both ends, and visible normalized cover-crop aperture.
Static safe framing is a positive result, not the absence of dynamic keys.
For unverified cores a deterministic, limited pool of alternate original
windows may be evaluated once; only measured safe alternatives preserving the
exact timeline length and source gaps can replace slots. The worker reports
the number of verified cores and replacements. Unverified cores may remain;
the check cannot establish identity, sport participation, unobstructed colour
or every frame's visibility between samples.

**Action readability refinement (local preview).** Explicit short action briefs
can run a bounded offline crop-specific visual check for supported surfing and
ice-climbing activity hypotheses. The TinyCLIP helper receives only numerical
interior timestamps and the prospective normalized display aperture; it uses
fixed competing visual labels, not the user's text. The first video/format
timestamp origin must be unambiguous. Positive corroboration requires a
majority of three near-frame probes; an empty/competing hypothesis is not
treated as an action probability. Candidate windows never borrow crop probe
evidence from a neighboring measured discontinuity. Unavailable or ambiguous
model evidence remains advisory.

For a weak ending, measured source scene starts and tails supply diverse
candidate phases. A separate bounded middle-slot retry prevents the closing
search from exhausting all candidates. A previously verified core is not
silently replaced when the additional middle probe is inconclusive. Scene
diversity, exact selected length, original source gaps and the prior visual
quality gates still apply. These local CPU checks are optional, can add
planning time, and are not proof of complete maneuvers, unobstructed framing,
or professional editorial quality.

For silent raw-source Reference Edit, an explicit instruction such as **avoid static title cards** or **skip the outro** can exclude a measured static graphic ending when the requested exact duration still fits before it. The bounded detector looks for a compact central bright graphic on a relatively smooth surrounding background, a distinct change from earlier moving footage, sustained static samples, and any final fade matching the same graphic; it does not recognize text, identity, or event meaning. Protected semantic evidence or a request to keep the ending prevents this alternate. If accepted, the complete timeline is replanned before the measured safe source end and prior shot-specific crop evidence is discarded rather than carried to different frames. No source material is altered.

For an explicitly subject-priority, near-full-length silent short with smart fit and no verified existing crop, a separate bounded fallback may expose corroborated original hard-cut boundaries as editable Media clip boundaries. The exact ordered source-frame sequence and requested duration remain identical. Low-threshold source change proposals require an isolated, persistent adjacent-frame picture change and flash/rapid-motion vetoes before splitting; each resulting crop is independently checked on its own sampled subject track, otherwise it stays contained. This does not claim new action or additional footage, and does not force a split merely to imitate a high edit count.

**Explicit quality over duration (experimental):** In a silent short-form smart-fit Reference Edit, specify both subject priority and “quality over duration” (or “allow shorter”), “hard cuts”, and “no sound”. The exact requested duration remains the default without this explicit opt-in. Only a near-full silent source with already verified earlier cores and a final unverified cut-separated core is eligible. The editor may keep those earlier cores and replace the final interval with a shorter, independently verified dominant-person portrait or 4:5 foreground aperture from within that original selected source. It does not infer a player identity or action, retime, repeat, fabricate footage, or remove protected local semantic evidence. A separate person-only panel proof requires persistent track dominance, complete sampled visibility, measurable subject-size gain and exact native clip preflight; the existing paired-equipment panel verifier is unchanged. If no qualifying candidate exists, the exact original plan remains. The actual shorter timeline is reported before commit.
