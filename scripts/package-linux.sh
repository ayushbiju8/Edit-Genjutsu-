#!/usr/bin/env bash
# Build a portable Linux bundle using the existing browser and system FFmpeg.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
version="${EG_RELEASE_TAG:-$(git rev-parse --short HEAD 2>/dev/null || echo dev)}"
[[ "$version" =~ ^[a-zA-Z0-9._-]+$ ]] || { echo 'Invalid release tag' >&2; exit 1; }
arch="$(uname -m)"
[[ "$arch" == x86_64 || "$arch" == aarch64 ]] || { echo "Unsupported architecture: $arch" >&2; exit 1; }
cargo build --release --locked "${@}"
out="${EG_DIST_DIR:-$PWD/dist}"
mkdir -p -- "$out"
out="$(realpath "$out")"
stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT
name="edit-genjutsu-$version-linux-$arch"
mkdir -p "$stage/$name"
install -m 755 "${CARGO_TARGET_DIR:-target}/release/edit-genjutsu" "$stage/$name/edit-genjutsu"
install -m 755 run.sh "$stage/$name/run.sh"
install -m 644 README.md LICENSE "$stage/$name/"
cp -R docs "$stage/$name/docs"
printf '%s\n' "$version" > "$stage/$name/BUILD"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "Portable package: $out/$name.tar.gz"
du -h "$out/$name.tar.gz"
