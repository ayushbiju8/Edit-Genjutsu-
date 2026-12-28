# Optional local saliency framing (development preview)

For an explicitly enabled **Smart subject-safe fit** local stock montage with a narrow macro, plant, flower, seedling or blossom brief, verified local U²-Netp evidence can propose a square or 4:5, full-source-height foreground panel where a person/equipment detector has no reliable crop. It does not identify a species, person, action, or object identity. It cannot guarantee visibility between samples; it never promotes full 9:16 cover from a saliency mask alone. A broad, weak, ambiguous or side-truncated foreground, explicit wide/context/no-crop brief, uncertain OCR, invalid timestamps, or missing runtime retains full-source contain. Existing person/equipment proofs take precedence. The panel is still editable; source timing, speed, clip identity and original audio are unchanged.

The local helper admits only the bounded original silent VP8 WebM or H.264 MP4 source, keeps full source height, validates exact decoded timestamps and uses raw probability masks rather than per-image normalization. The sampled union must fit with horizontal margins and each sampled frame must retain at least 98% of soft mask mass and 95% of thresholded mask pixels. Independent local OCR must successfully check the static aperture and find no qualifying text veto. These are conservative observable-image checks, not semantic proof.

## Explicit opt-in configuration

There is no model install, network access, or automatic download at application startup. Default and portable builds do **not** include U²-Netp weights. You may provide the exact verified artifact locally after checking its license and intended use.

- Required artifact: U²-Netp ONNX, 4,574,861 bytes, SHA-256 `309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8`.
- Official distribution entry: [rembg release artifact](https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx); matching MD5 is listed in [rembg's U²-Netp session](https://github.com/danielgatis/rembg/blob/main/rembg/sessions/u2netp.py).
- [U²-Net authors' license clarification](https://github.com/xuebinqin/U-2-Net/issues/208) says the released model weights and code use Apache-2.0. Review the [DUTS dataset terms](https://saliencydetection.net/duts/) and your own intended use; the development preview does not bundle weights or give commercial licensing assurances.
- Local Python runtime with ONNX Runtime CPU and NumPy (tested with ONNX Runtime 1.24.4 and NumPy 2.3.5), local FFmpeg/ffprobe and Tesseract English OCR. You can reuse a suitable explicitly configured local runtime.

From the extracted app folder with the local model and runtime already prepared:

```bash
export EG_SALIENCY_PYTHON=/absolute/path/to/local-venv/bin/python
export EG_SALIENCY_HELPER="$PWD/scripts/local-saliency-analysis.py"
export EG_SALIENCY_MODEL=/absolute/path/to/verified/u2netp.onnx
./run.sh
```

Use the normal local stock workflow, select the relevant macro/plant topic, and enable Smart subject-safe fit. Unset the three variables to disable this optional path. The app works without the model and retains the established detector/full-context fallback. Longer footage or intervals outside the bounded helper limits remain contained.
