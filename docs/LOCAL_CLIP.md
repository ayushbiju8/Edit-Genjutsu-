# Optional local TinyCLIP context alternative

This alternative is **visual context** over sampled frames and fixed prompts,
not temporal action recognition. Similar-looking scenes can be ranked
incorrectly; it must not be used to claim someone performed an event or
identify individuals. No user footage is uploaded, no API key or remote
model inference is used.

On Linux x86_64, glibc >= 2.28, CPython 3.12 with venv/ensurepip:

```bash
python3 scripts/setup-local-clip.py --download
./run.sh
```

If the package includes TinyCLIP's MIT-licensed pinned ONNX weight and
tokenizer, only the exact runtime wheels need downloading. Otherwise the
explicit setup downloads the two exact public model files from their
publisher. All hashes and sizes are verified; no startup or inference
downloads, external Python model code, paid calls, or model substitutions.
The setup uses a new isolated `.clip-venv`, verifies the CPU ONNX graph
and tokenizer, then writes the local readiness marker. Normal launches
prefer TinyCLIP when its explicitly installed runtime and assets verify,
otherwise MoViNet when its own setup verifies, otherwise the normal
non-semantic analyzer. Set `EG_ACTION_BACKEND=clip` or
`EG_ACTION_BACKEND=action` to explicitly select one backend for a launch.
Installing both does not combine their predictions. If the
chosen backend is unavailable, the editor uses the normal non-semantic
analyzer, not an undisclosed cloud model.

The exact model + tokenizer are 27,923,585 bytes (27.92 MB) uncompressed;
their gzip payload is about 17.4 MB. The tested complete clean-runtime
wheelhouse is **51,799,376 bytes (51.80 MB)**, including NumPy and all
transitive dependencies, and the tested installed isolated environment occupied **262 MiB** (du). This alternative
can exceed the user's 50 MB total download/installed-size target; do not
confuse a smaller portable archive with the runtime size. It is separately
optional, not bundled by default and not part of the basic editor. No
runtime wheels are publicly redistributed.

## Offline and build-time options

On a supported Python machine, prepare an exact local wheelhouse:

```bash
python3 -m pip download --index-url https://pypi.org/simple --only-binary=:all: \
  --no-deps --require-hashes -r scripts/clip-requirements.txt -d clip-wheels
```

Put the exact model/tokenizer in the editor's `models/` directory. See
the official pinned URLs in `scripts/clip-assets.json`. Then run:

```bash
python3 scripts/setup-local-clip.py --wheels-dir clip-wheels
./run.sh
```

The wheelhouse and model pins support only the verified CPython 3.12
Linux x86_64 configuration; other platforms are not promised. The
offline command does not access the network. A failed setup removes
only the new venv it created; an existing incomplete environment or
invalid asset must be moved aside manually.

For an explicitly requested local/private portable package, a builder may
set `EG_CLIP_ASSET_DIR` to a directory containing the exact pinned
`model_quantized.onnx`, `tokenizer.json`, `TINYCLIP_LICENSE.txt`,
`AUTHOR_PROVENANCE.json`, and `ONNX_PROVENANCE.json`. The packager
verifies all five hashes and includes the MIT notices. It never
includes the large Python wheels or local venv; source control contains
only code, documentation and verification manifests. No personal media
is included.

## Attribution and provenance

* Author model: [TinyCLIP ViT-8M-16-Text-3M-YFCC15M](https://huggingface.co/wkcn/TinyCLIP-ViT-8M-16-Text-3M-YFCC15M), MIT,
  revision `a2a8c6eaa2549ad66eb7c31b85022bf58273a26c`.
* [Author repository](https://github.com/wkcn/TinyCLIP), MIT, copyright
  Microsoft Corporation; Wu et al., ICCV 2023, *TinyCLIP: CLIP Distillation
  via Affinity Mimicking and Weight Inheritance*.
* [ONNX-community conversion](https://huggingface.co/onnx-community/TinyCLIP-ViT-8M-16-Text-3M-YFCC15M-ONNX),
  MIT, explicitly identifies the author model as its base, revision
  `9463a9c508a344c837ffefe9d724f3827bf2dc79`. This is a third-party
  conversion, not a separately validated official author quantized model.
* Exact ONNX SHA-256:
  `10921310ddef06557ec1598d1260470a0a4db53f70ffe0deb60b946dcad6d27a`.
* Exact tokenizer SHA-256:
  `6d9109cc838977f3ca94a379eec36aecc7c807e1785cd729660ca2fc0171fb35`.

The local helper only loads verified tensors/JSON and uses the pinned
ONNX Runtime 1.24.4, tokenizers 0.22.2, NumPy 2.3.5, and system FFmpeg.
Original unmodified dependency wheels are obtained directly from PyPI;
they keep their own package-license notices.
