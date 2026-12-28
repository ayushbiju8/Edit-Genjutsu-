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
edit** option explicitly enabled, the planner can select a five-to-seven-
second result when enough positive evidence is found; it compares equivalent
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
