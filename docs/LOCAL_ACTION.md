# Optional local action recognition (MoViNet)

Edit Genjutsu's original footage analyzer works without this optional
component. To also use the actual local temporal action classifier,
extract the portable package on **Linux x86_64 with glibc >= 2.27 and
CPython 3.12 with venv/ensurepip**, then explicitly run:

```bash
python3 scripts/setup-local-action.py --download
./run.sh
```

The setup makes a private `.action-venv` beside the editor. It downloads
the exact pinned official MoViNet model and label assets if absent, plus
eight exact pinned PyPI wheels (~38.03 MB), checks their size/SHA-256,
installs only those local wheels with pip's offline/hash-check options,
checks dependency integrity and loads the CPU model. No API key, GPU,
subscription, billing or media upload is involved. The model weights are
3,276,048 bytes (3.28 MB). The tested installed Python environment occupied
145 MiB on disk (in addition to the editor, OS Python and model); the
small portable app archive is **not** a promise of under 50 MB installed
size. Other Python versions, ARM, Windows, musl and other runtime
combinations are not covered by these exact wheel pins.

The editor's normal startup never downloads dependencies or models. The
verified setup marker allows the launcher to select the local environment
automatically when the alternative TinyCLIP backend is not installed.
Set `EG_ACTION_BACKEND=action ./run.sh` to explicitly select MoViNet if
both were installed. Unconfigured or unavailable semantic recognition falls back
to the original non-semantic analyzer. Models are not fetched from a
random search result, and inference does not send private media anywhere.
The classifier produces probabilistic hypotheses over the Kinetics-600
label vocabulary, not verified identities, a guarantee of event detection,
or a general-purpose visual language model. Review automatic cuts.

## Offline setup and exact assets

On a CPython 3.12 x86_64 Linux machine with internet access, a user can
prepare an offline wheelhouse from the exact manifest (no extra packages):

```bash
python3 -m pip download --index-url https://pypi.org/simple --only-binary=:all: \
  --no-deps --require-hashes -r scripts/action-requirements.txt -d action-wheels
```

Place the exact verified model and labels in the extracted editor's
`models/` directory:

* [Official TFHub MoViNet A0 Stream Kinetics-600 int8 v1 weight](https://tfhub.dev/tensorflow/lite-model/movinet/a0/stream/kinetics-600/classification/tflite/int8/1?lite-format=tflite)
  saved as `movinet_a0_stream_int8.tflite`; 3,276,048 bytes,
  SHA-256 `6125b36e2485eeb5cc1fd6206cf5e5d70235593fbc84610d1dce97fe3aa9c2ac`.
  The official link can redirect to Kaggle/Google storage. If it fails,
  manually use the publisher's official entry, don't substitute weights.
* [Official pinned TensorFlow label file](https://raw.githubusercontent.com/tensorflow/models/f8af2291cced43fc9f1d9b41ddbf772ae7b0d7d2/official/projects/movinet/files/kinetics_600_labels.txt)
  saved as `kinetics_600_labels.txt`; 9,209 bytes,
  SHA-256 `8dfca4202520ea8291ce0242ef33b006d0a0772b409663c090a2876bc1978dcf`.
* [Label license](https://raw.githubusercontent.com/tensorflow/models/f8af2291cced43fc9f1d9b41ddbf772ae7b0d7d2/LICENSE)
  saved as `TENSORFLOW_MODELS_LICENSE.txt`; the pinned repository explicitly
  licenses its `/official` files under Apache-2.0.

Copy the exact wheelhouse/model assets to the offline machine and run:

```bash
python3 scripts/setup-local-action.py --wheels-dir action-wheels
./run.sh
```

The model/label and wheel hashes are hard-pinned in
`scripts/action-assets.json` and `scripts/action-requirements.txt`.
If setup fails, it removes only the new environment it created. It will
not overwrite an existing invalid/incomplete environment or asset;
move that item aside yourself before retrying. After moving an installed
portable directory, re-create its local venv as normal Python virtual
environments use absolute entrypoint paths.

## Provenance and redistribution

MoViNet is described in [Kondratyuk et al., MoViNets: Mobile Video Networks
for Efficient Video Recognition](https://arxiv.org/abs/2103.11511), 2021.
Version 1 of the exact quantized model was published January 28, 2022 in
the [official archived TFHub model card](https://github.com/tensorflow/tfhub.dev/blob/master/assets/docs/tensorflow/models/movinet/a0/stream/kinetics-600/classification/tflite/int8/lite/1.md).
The official model card does not explicitly give a weight redistribution
license. Public Genjutsu packages therefore do **not** redistribute the
weight file. The user initiates download directly from its publisher.
The optional build-time `EG_ACTION_ASSET_DIR` copies only the exact
Apache-2.0 label file and its pinned license, never weights. No wheels
are redistributed in the release; the setup gets the original unmodified
wheels directly from PyPI or a user-supplied offline wheelhouse. Package
license texts remain in their original installed wheel metadata, including
the third-party notices supplied by NumPy/LiteRT. See each exact package's
PyPI link in the manifest for source and licensing information.
