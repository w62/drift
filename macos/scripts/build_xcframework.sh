#!/usr/bin/env bash
set -euo pipefail

# Build `DriftCore.xcframework` for native macOS (arm64 / macOS 27.0+).

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
HEADER_DIR="$ROOT_DIR/crates/drift-core/include"
OUT_XCFRAMEWORK="$ROOT_DIR/macos/Frameworks/DriftCore.xcframework"
XCODE_DEV="/Applications/Xcode.app/Contents/Developer"

unset LIBRARY_PATH

if [[ -d "$XCODE_DEV" ]]; then
  export DEVELOPER_DIR="$XCODE_DEV"
fi

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-27.0}"

echo "==> Building drift-core (staticlib) for aarch64-apple-darwin..."
cargo build \
  --manifest-path "$ROOT_DIR/Cargo.toml" \
  -p drift-core \
  --release \
  --target aarch64-apple-darwin \
  --offline

mkdir -p "$ROOT_DIR/macos/Frameworks"
rm -rf "$OUT_XCFRAMEWORK"

echo "==> Packaging $OUT_XCFRAMEWORK..."
xcodebuild -create-xcframework \
  -library "$ROOT_DIR/target/aarch64-apple-darwin/release/libdrift_core.a" \
  -headers "$HEADER_DIR" \
  -output "$OUT_XCFRAMEWORK"

echo "==> Done: $OUT_XCFRAMEWORK"
