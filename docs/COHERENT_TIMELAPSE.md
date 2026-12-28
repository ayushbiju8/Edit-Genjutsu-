# Coherent time-lapse editing (development preview)

The local stock-video workflow can optionally choose one of up to three
distinct, explicitly approved original videos instead of constructing a
montage from all of them. Enable **Coherent transformation** and supply an
explicit time-lapse brief. Nothing is deleted from the project. The normal
multi-source montage remains the default.

The local planner searches for persistent, spatially localized visual-state
change in actual decoded grayscale samples. It rejects weak motion, camera
translation, flash/exposure changes, low-quality windows and windows that
cross measured abrupt source-change bands. At most two non-overlapping
chronological original intervals may be joined when a measured discontinuity
lies in the omitted gap and their combined visual evidence materially exceeds
a continuous interval. This is not species identification, action recognition,
biological-stage identification, or proof of uninterrupted life-cycle coverage.
The bounded evidence samples are approximate temporal observations; the export
uses the original source frame-time grid and native decoder.

The selected original must be silent and match the verified local stock
scope. Explicitly chosen audio roles, contradictory keep-all/uncut/order
instructions and invalid source identity cause rejection. Existing source
credits are retained for the media actually used. A failed evidence search
leaves the previous timeline in place. No source is generated, repeated,
sped up or downloaded during selection.

By default the requested duration is exact, and one original must support
that duration. There is no automatic fallback. With the separate **Concise
edit** option explicitly enabled, the planner can select a five-to-fifteen-
second result (never longer than the target) when enough positive evidence is found; it compares equivalent
durations across candidates before preferring shorter intervals. The
conservative sample budget may decline a long requested exact interval even
when its source has enough footage. Choose a shorter target if needed.
The optional smart subject-safe fit can independently use its verified local
saliency helper for eligible exact intervals; otherwise source context is
retained. No model download or cloud API is necessary for transformation
selection.

An independently supported two-interval result can win a narrow score
comparison only if it has greater measured state change and a later terminal
state independently shows substantial persistent localized change. The base
two-interval proof, measured discontinuity bounds and frame/quality guards
remain required. The reported terminal cue is separate evidence, not a
biological completion or continuous-identity claim.

An additional independent **Original source arc** option is an editorial
choice, not a more permissive measured transformation. After a positive
strict anchor has been found, it can retain one longer contiguous original
interval ending exactly at the anchor's last frame. Original internal cuts
or lighting changes remain intact. Earlier frames provide context, but are
not independently verified as the same identity or a continuous biological
progression. It adds no tail, no repeated frame, and no retiming. The exact
duration stays mandatory unless concise is explicitly enabled (then at most
15 seconds, never exceeding the target). A measured opening title and a
partial source-change band cannot be crossed. If no anchor supports the
requested context, the previous edit remains unchanged. Subject-safe framing
is evaluated for the complete retained interval rather than inherited from
the smaller anchor; uncertain full context is contained.

With smart framing explicitly enabled for a qualifying original source arc,
a same-frame **Context + detail** view can appear through the final verified
localized-change anchor. The entire original remains sharp and visible in
one view, while a larger square detail uses the very same decoded frame;
no second timeline clip, source seek, new footage, retime or inferred
identity is introduced. The square aperture is centered on the actual
verified temporal change patch and includes conservative contextual margin.
It is admitted only for supported wide original geometry with sufficient
source pixels and an exact independently checked terminal interval; a
local OCR veto/uncertainty or unsupported evidence keeps the prior full
context. This is a local detail view, not a claim that every subject is
inside the square. The inspector can turn it off, and changing source time,
fit, incompatible geometry, or splitting/trimming removes stale evidence.

Local text checking reuses the five verified grayscale source samples for
its second thresholded luminance representation. Both representations
retain the same sample timestamps and combined corroboration; the bounded
aggregate check allows additional scheduling time without bypassing any
required evidence. If the check cannot complete, the full-context fallback
remains unchanged. `EG_OCR_DIAGNOSTICS=1` optionally reports fixed reason
codes, phase counts and elapsed time only, never recognized text or paths.
