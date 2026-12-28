# Optional local subject tracking
The experimental subject-first Reference Edit workflow can run the Apache-2.0 OpenCV Zoo NanoDet model on CPU using the optional TinyCLIP Python/ONNX Runtime environment. No account, API key or network inference is involved. It yields bounded class/box hypotheses (person, bicycle, motorcycle, car for explicit corresponding topics), not identity or verified action recognition. Very small or obscured subjects can be missed; automatic crop selection and tracking require sufficient actual evidence and preserve the original source and editable timeline.
 
The optional detector-inclusive Linux archive bundles the verified 3.8 MB model, its license, and pinned provenance from scripts/nanodet-assets.json. From the extracted archive, run the existing explicit local TinyCLIP setup once: `python3 scripts/setup-local-clip.py`, then `./run.sh`. The launcher automatically configures the detector only when that trusted runtime and pinned model are present. Startup never downloads models or dependencies. The ordinary lightweight build remains usable without the detector.
 
To request subject-focused editing, choose Reference Edit, use an authorized reference, enable short-form polish and the user-controlled full-frame crop, and include "subject first" or "prioritize subject" in the brief. Current quality varies with source material and detection confidence; uncertain boxes do not justify claims of continuous tracking. Dynamic crop keyframes are independently editable from layer transforms. To opt out, use an ordinary reference edit or contain framing.
 
Source and model attribution: OpenCV Zoo NanoDet, pinned official artifact with Apache-2.0 terms in licenses/NANODET_APACHE-2.0.txt. See scripts/nanodet-assets.json.

For difficult portrait crops, enable **Smart subject-safe framing** below Fill. This opt-in preserves the full source foreground with a soft, source-derived backdrop when the corresponding core does not have a complete sampled focal-box track, or when the brief explicitly requests the full source. Paired rider/equipment topics also require paired visibility evidence before retaining a cover crop. Measured horizontal encoded bars may be removed from a verified cover crop only if the exact selected track keeps its sampled subject and companion coverage. These are sampled geometric checks, not guarantees of full anatomy or identity between observations.

For explicit cattle, bison or wisent topics in Smart Fit, NanoDet's COCO `cow` class is only a **bovine-like whole-scene presence proxy**; it does not identify the species or certify complete animal anatomy. Such footage uses full-source foreground framing rather than trusting potentially partial animal boxes for portrait cropping. The local subject-first hard-cut selection may improve whole-scene variety, subject support and source chronology. A bounded first-second check can consider alternatives to weak action openings, but must retain the edit when no stronger candidate passes the source, quality and sampled readability gates.

### Optional stronger person recovery (CPU)

For a near-full silent short-form Reference Edit with an explicit subject-priority request and verified existing source cuts, the optional OpenCV Zoo YOLOX-s FP32 model may recover strict subject framing if NanoDet could not verify any of the new exact source cores. It runs on CPU with the already configured local NumPy/ONNX Runtime, preserves original selected frame timing, and is never used to assert identity or activity. A crop must still pass the same complete sampled visibility tests; uncertain cores stay contained. The separate 35,858,002-byte model is **not bundled or automatically downloaded**, preserving the small editor installer. It can take longer on low-power computers.

After the existing verified CPU TinyCLIP runtime is ready, explicitly run `python3 -I scripts/setup-local-yolox.py --download` to download this separate exact model and validate its CPU graph. Normal `./run.sh` recognizes the installed verified model; `EG_DISABLE_YOLOX=1` skips automatic local recovery configuration. Alternatively, obtain the model from the pinned official URL below and verify the exact SHA-256 before supplying both environment variables alongside the already trusted `EG_DETECTOR_PYTHON`:

- https://huggingface.co/opencv/object_detection_yolox/resolve/78c368f74ce73ee28fc7a1be418a598c71b58b52/object_detection_yolox_2022nov.onnx
- SHA-256: `c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063`
- `EG_YOLOX_MODEL=/absolute/path/to/verified-model.onnx`
- `EG_YOLOX_HELPER=/absolute/path/to/Genjutsu/scripts/local-yolox-analysis.py`

The upstream files are Apache-2.0; see `licenses/YOLOX_MODEL_NOTICE.md`. Neither the quantized artifact nor a different ONNX graph is silently substituted. No prompt, source video or extracted text is sent to an external service.
