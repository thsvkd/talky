#!/usr/bin/env bash
# Build and verify on macOS (Apple Silicon) or Linux (x86_64, aarch64).
# `scripts/check.sh bundle` also builds the installable package.
set -euo pipefail
cd "$(dirname "$0")/.."

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
verify() { [ "$(sha256 "$1")" = "$2" ] || { echo "Checksum mismatch for $1" >&2; exit 1; }; }

version=1.32.0
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) base=onnxruntime-osx-arm64-$version lib=libonnxruntime.dylib
    digest=8ddca23f532b9d4fbb279ba9b08dab6c0ac94fdc9aec2eb44a1db7049216c043 ;;
  Linux-x86_64) base=onnxruntime-linux-x64-$version lib=libonnxruntime.so
    digest=bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503 ;;
  Linux-aarch64) base=onnxruntime-linux-aarch64-$version lib=libonnxruntime.so
    digest=81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939 ;;
  *) echo "Unsupported platform: $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac

verify assets/vad.onnx f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31

export CARGO_TARGET_DIR="$PWD/target"
ort=target/ort
mkdir -p "$ort"
archive="target/$base.tgz"
if [ ! -f "$archive" ]; then
  curl --fail --location --proto '=https' -o "$archive.part" \
    "https://github.com/microsoft/onnxruntime/releases/download/v$version/$base.tgz"
  mv "$archive.part" "$archive"
fi
verify "$archive" "$digest"
unpack=$(mktemp -d)
trap 'rm -rf "$unpack"' EXIT
tar -xzf "$archive" -C "$unpack"
root=$(find "$unpack" -maxdepth 2 -type d -name "$base" | head -n1)
# The versioned file is the real library; the plain name is a link to it.
if [ "$(uname -s)" = Darwin ]; then real=libonnxruntime.$version.dylib; else real=libonnxruntime.so.$version; fi
cp "$root/lib/$real" "$ort/$lib"
cp "$root/LICENSE" "$ort/ONNX-LICENSE"
cp "$root/ThirdPartyNotices.txt" "$ort/ONNX-ThirdPartyNotices.txt"

if [ -e .git ] && command -v node >/dev/null; then node scripts/check-docs.mjs; fi
if command -v node >/dev/null; then for f in web/*.js; do node --check "$f"; done; fi

cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked

run=(target/release/talky --self-test)
if [ "$(uname -s)" = Linux ] && [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
  run=(xvfb-run -a dbus-run-session -- "${run[@]}")
fi
out=$("${run[@]}" 2>/dev/null) || { echo "$out"; exit 1; }
echo "$out"
grep -q '^OK ' <<<"$out"

if [ "${1:-}" = bundle ]; then
  CI=true cargo tauri build --ci
  # The bundle loads the library from another place than the build tree.
  if [ "$(uname -s)" = Darwin ]; then target/release/bundle/macos/Talky.app/Contents/MacOS/talky --self-test; fi
fi
