#!/usr/bin/env bash
# Build a portable Linux bundle using the existing browser and system FFmpeg.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
version="${EG_RELEASE_TAG:-$(git rev-parse --short HEAD 2>/dev/null || echo dev)}"
[[ "$version" =~ ^[a-zA-Z0-9._-]+$ ]] || { echo 'Invalid release tag' >&2; exit 1; }
arch="$(uname -m)"
[[ "$arch" == x86_64 || "$arch" == aarch64 ]] || { echo "Unsupported architecture: $arch" >&2; exit 1; }
target="${EG_TARGET:-}"
variant=""
cargo_args=()
target_root="${CARGO_TARGET_DIR:-target}"
if [[ -n "$target" ]]; then
  case "$target" in
    "$arch-unknown-linux-musl") variant="-musl" ;;
    "$arch-unknown-linux-gnu") variant="-gnu" ;;
    *) echo "Only a native-architecture GNU or musl Linux target is supported by this script." >&2; exit 1 ;;
  esac
  cargo_args=(--target "$target")
  target_root="$target_root/$target"
fi
cargo build --release --locked "${cargo_args[@]}" "${@}"
out="${EG_DIST_DIR:-$PWD/dist}"
mkdir -p -- "$out"
out="$(realpath "$out")"
stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT
name="edit-genjutsu-$version-linux-$arch$variant"
if [[ -n "${EG_ACTION_ASSET_DIR:-}" ]]; then name="$name-action"; fi
if [[ -n "${EG_CLIP_ASSET_DIR:-}" ]]; then name="$name-clip"; fi
if [[ -n "${EG_DETECTOR_ASSET_DIR:-}" ]]; then name="$name-detector"; fi
mkdir -p "$stage/$name"
install -m 755 "$target_root/release/edit-genjutsu" "$stage/$name/edit-genjutsu"
install -m 755 run.sh "$stage/$name/run.sh"
mkdir -p "$stage/$name/scripts"
install -m 755 scripts/headless-export.py "$stage/$name/scripts/headless-export.py"
install -m 755 scripts/efhub-capture.py "$stage/$name/scripts/efhub-capture.py"
install -m 755 scripts/efhub-browser-research.py "$stage/$name/scripts/efhub-browser-research.py"
install -m 755 scripts/setup-local-action.py "$stage/$name/scripts/setup-local-action.py"
install -m 644 scripts/action-assets.json scripts/action-requirements.txt "$stage/$name/scripts/"
install -m 755 scripts/setup-local-clip.py "$stage/$name/scripts/setup-local-clip.py"
install -m 644 scripts/clip-assets.json scripts/clip-requirements.txt "$stage/$name/scripts/"
install -m 755 scripts/local-nanodet-analysis.py "$stage/$name/scripts/local-nanodet-analysis.py"
install -m 755 scripts/local-yolox-analysis.py scripts/setup-local-yolox.py "$stage/$name/scripts/"
install -m 755 scripts/local-saliency-analysis.py "$stage/$name/scripts/"
install -m 644 scripts/nanodet-assets.json "$stage/$name/scripts/"
mkdir -p "$stage/$name/licenses"
install -m 644 licenses/NANODET_APACHE-2.0.txt licenses/YOLOX_MODEL_NOTICE.md "$stage/$name/licenses/"

if [[ -f scripts/local-clip-analysis.py ]]; then
  install -m 755 scripts/local-clip-analysis.py "$stage/$name/scripts/local-clip-analysis.py"
fi
if [[ -f scripts/local-action-analysis.py ]]; then
  install -m 755 scripts/local-action-analysis.py "$stage/$name/scripts/local-action-analysis.py"
fi
if [[ -n "${EG_ACTION_ASSET_DIR:-}" ]]; then
  [[ -f scripts/local-action-analysis.py ]] || { echo 'Local action helper missing' >&2; exit 1; }
  python3 -I scripts/setup-local-action.py --stage-models "$EG_ACTION_ASSET_DIR" "$stage/$name"
fi
if [[ -n "${EG_CLIP_ASSET_DIR:-}" ]]; then
  [[ -f scripts/local-clip-analysis.py ]] || { echo 'Local TinyCLIP helper missing' >&2; exit 1; }
  python3 -I scripts/setup-local-clip.py --stage-models "$EG_CLIP_ASSET_DIR" "$stage/$name"
fi
if [[ -n "${EG_DETECTOR_ASSET_DIR:-}" ]]; then
  [[ -n "${EG_CLIP_ASSET_DIR:-}" ]] || { echo 'The optional detector shares the TinyCLIP runtime; stage the clip assets too.' >&2; exit 1; }
  detector="$EG_DETECTOR_ASSET_DIR/object_detection_nanodet_2022nov.onnx"
  if [[ ! -f "$detector" ]]; then detector="$EG_DETECTOR_ASSET_DIR/model.onnx"; fi
  [[ -f "$detector" && ! -L "$detector" && "$(wc -c < "$detector")" -eq 3800954 ]] || { echo 'Pinned NanoDet asset missing or size mismatch' >&2; exit 1; }
  [[ "$(sha256sum "$detector" | awk '{print $1}')" == "4b82da9944b88577175ee23a459dce2e26e6e4be573def65b1055dc2d9720186" ]] || { echo 'Pinned NanoDet model hash mismatch' >&2; exit 1; }
  mkdir -p "$stage/$name/models"
  install -m 644 "$detector" "$stage/$name/models/object_detection_nanodet_2022nov.onnx"
fi
install -m 644 README.md LICENSE "$stage/$name/"
cp -R docs "$stage/$name/docs"
command -v python3 >/dev/null || { echo "Python 3 is needed on the build computer to collect third-party notices." >&2; exit 1; }
platform="${target:-$(rustc -vV | awk '/^host:/{print $2}')}"
cargo metadata --locked --format-version 1 --filter-platform "$platform" |
  python3 scripts/collect-licenses.py "$stage/$name/THIRD-PARTY"
rust_docs="$(rustc --print sysroot)/share/doc/rust"
if [[ -f "$rust_docs/COPYRIGHT-library.html" ]]; then
  cp "$rust_docs/COPYRIGHT-library.html" "$stage/$name/THIRD-PARTY/RUST-COPYRIGHT-library.html"
fi
if [[ -d "$rust_docs/licenses" ]]; then
  cp -R "$rust_docs/licenses" "$stage/$name/THIRD-PARTY/rust-licenses"
fi
printf 'version=%s\ntarget=%s\n' "$version" "${target:-native}" > "$stage/$name/BUILD"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "Portable package: $out/$name.tar.gz"
du -h "$out/$name.tar.gz"
