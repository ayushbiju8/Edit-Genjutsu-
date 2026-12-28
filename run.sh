#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
for tool in ffmpeg ffprobe; do
  command -v "$tool" >/dev/null || { echo "Missing $tool. Install FFmpeg using your distro package manager." >&2; exit 1; }
done
if [[ -x ./edit-genjutsu ]]; then
  binary=./edit-genjutsu
else
  binary="${CARGO_TARGET_DIR:-target}/release/edit-genjutsu"
fi
if [[ ! -x "$binary" ]]; then
  command -v cargo >/dev/null || { echo "Install Rust stable from https://rustup.rs first." >&2; exit 1; }
  cargo build --locked --release
  binary="${CARGO_TARGET_DIR:-target}/release/edit-genjutsu"
fi
# Optional EFHub contextual capture uses a trusted bundled helper, never
# installs Python/browser dependencies on ordinary app launch.
if [[ "${EG_ENABLE_EFHUB_CAPTURE:-0}" == 1 && -z "${EG_EFHUB_CAPTURE_HELPER:-}" ]]; then
  export EG_EFHUB_CAPTURE_HELPER="$PWD/scripts/efhub-capture.py"
fi
if [[ "${EG_ENABLE_EFHUB_BROWSER_RESEARCH:-0}" == 1 && -z "${EG_EFHUB_BROWSER_RESEARCH_HELPER:-}" ]]; then
  export EG_EFHUB_BROWSER_RESEARCH_HELPER="$PWD/scripts/efhub-browser-research.py"
fi
# Prefer verified installed TinyCLIP, then verified MoViNet on default launch.
# Both require explicit setup first; no startup downloads.
# A complete operator-supplied environment is always left untouched.
if [[ -z "${EG_ACTION_PYTHON:-}${EG_ACTION_HELPER:-}${EG_ACTION_MODEL:-}${EG_ACTION_LABELS:-}" ]] &&
    command -v python3 >/dev/null; then
  if [[ ( -z "${EG_ACTION_BACKEND:-}" || "${EG_ACTION_BACKEND}" == clip ) &&
        -f .clip-venv/genjutsu-clip-ready && -f scripts/local-clip-analysis.py &&
        -f scripts/setup-local-clip.py ]] &&
      python3 -I scripts/setup-local-clip.py --check-ready >/dev/null 2>&1; then
    export EG_ACTION_BACKEND=clip
    export EG_ACTION_PYTHON="$PWD/.clip-venv/bin/python"
    export EG_ACTION_HELPER="$PWD/scripts/local-clip-analysis.py"
    export EG_ACTION_MODEL="$PWD/models/model_quantized.onnx"
    export EG_ACTION_LABELS="$PWD/models/tokenizer.json"
  elif [[ ( -z "${EG_ACTION_BACKEND:-}" || "${EG_ACTION_BACKEND}" == movinet || "${EG_ACTION_BACKEND}" == action ) &&
          -f .action-venv/genjutsu-action-ready && -f scripts/local-action-analysis.py &&
          -f scripts/setup-local-action.py ]] &&
      python3 -I scripts/setup-local-action.py --check-ready >/dev/null 2>&1; then
    export EG_ACTION_BACKEND=movinet
    export EG_ACTION_PYTHON="$PWD/.action-venv/bin/python"
    export EG_ACTION_HELPER="$PWD/scripts/local-action-analysis.py"
    export EG_ACTION_MODEL="$PWD/models/movinet_a0_stream_int8.tflite"
    export EG_ACTION_LABELS="$PWD/models/kinetics_600_labels.txt"
  fi
fi
# Optional detector shares the explicit, verified local TinyCLIP runtime.
# No automatic download and no external inference. Explicit environment wins.
if [[ -z "${EG_DETECTOR_PYTHON:-}${EG_DETECTOR_HELPER:-}${EG_DETECTOR_MODEL:-}" ]] &&
   [[ -x .clip-venv/bin/python && -f .clip-venv/genjutsu-clip-ready && -f scripts/local-nanodet-analysis.py &&
      -f models/object_detection_nanodet_2022nov.onnx && -f scripts/setup-local-clip.py ]] &&
   command -v python3 >/dev/null && python3 -I scripts/setup-local-clip.py --check-ready >/dev/null 2>&1; then
  export EG_DETECTOR_PYTHON="$PWD/.clip-venv/bin/python"
  export EG_DETECTOR_HELPER="$PWD/scripts/local-nanodet-analysis.py"
  export EG_DETECTOR_MODEL="$PWD/models/object_detection_nanodet_2022nov.onnx"
fi
# Explicit optional YOLOX installation only; never fetch on startup.
# The verified shared CPU runtime must already be configured, and an
# operator-supplied recovery setting is never replaced.
if [[ "${EG_DISABLE_YOLOX:-0}" != 1 && -z "${EG_YOLOX_HELPER:-}${EG_YOLOX_MODEL:-}" &&
      -n "${EG_DETECTOR_PYTHON:-}" && -f scripts/local-yolox-analysis.py &&
      -f scripts/setup-local-yolox.py && -f models/object_detection_yolox_2022nov.onnx ]] &&
   command -v python3 >/dev/null && python3 -I scripts/setup-local-yolox.py --check-ready >/dev/null 2>&1; then
  export EG_YOLOX_HELPER="$PWD/scripts/local-yolox-analysis.py"
  export EG_YOLOX_MODEL="$PWD/models/object_detection_yolox_2022nov.onnx"
fi
export EG_DATA="${EG_DATA:-${XDG_DATA_HOME:-$HOME/.local/share}/edit-genjutsu}"
url="http://127.0.0.1:${EG_PORT:-7878}"
"$binary" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' INT TERM EXIT
for _ in {1..30}; do
  kill -0 "$pid" 2>/dev/null || { wait "$pid"; exit 1; }
  if command -v curl >/dev/null && curl -fsS "$url/api/session" >/dev/null 2>&1; then break; fi
  sleep .2
done
echo "Open $url"
if [[ "${EG_OPEN_BROWSER:-1}" == 1 ]] && command -v xdg-open >/dev/null; then
  xdg-open "$url" >/dev/null 2>&1 || true
fi
wait "$pid"
