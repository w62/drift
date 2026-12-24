#!/usr/bin/env bash
set -euo pipefail

# Build `DriftCore.xcframework` containing static libraries for:
#   - aarch64-apple-ios     (physical iPhone 16 / arm64 iOS devices)
#   - aarch64-apple-ios-sim (Apple Silicon iOS Simulator)
#
# Uses prebuilt rustup targets when installed, or falls back to
# `cargo +nightly -Z build-std=std,panic_abort` using the toolchain's bundled
# `rust-src` and `library/vendor` crates (so it even works completely offline).

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
HEADER_DIR="$ROOT_DIR/crates/drift-core/include"
OUT_XCFRAMEWORK="$ROOT_DIR/ios/Frameworks/DriftCore.xcframework"
XCODE_DEV="/Applications/Xcode.app/Contents/Developer"

# Prevent macOS Homebrew/CLT LIBRARY_PATH from leaking into iOS cross-links
unset LIBRARY_PATH

if [[ -d "$XCODE_DEV" ]]; then
  export DEVELOPER_DIR="$XCODE_DEV"
fi

# Minimum iOS deployment target for iPhone 16 / modern SwiftUI
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"

build_target() {
  local target="$1"
  local sdk="$2"
  local sdk_path
  sdk_path="$(xcrun --sdk "$sdk" --show-sdk-path)"

  echo "==> Building drift-core for $target (SDK: $sdk_path)..."

  if rustup target list --installed | grep -qx "$target"; then
    SDKROOT="$sdk_path" \
    cargo build \
      --manifest-path "$ROOT_DIR/Cargo.toml" \
      -p drift-core \
      --release \
      --target "$target" \
      --offline
  else
    echo "    Target $target not pre-installed; building std via nightly -Z build-std..."
    local sysroot vendor_dir
    sysroot="$(rustc +nightly --print sysroot)"
    vendor_dir="$sysroot/lib/rustlib/src/rust/library/vendor"

    local patch_args=()
    if [[ -d "$vendor_dir" ]]; then
      for crate_dir in "$vendor_dir"/*; do
        [[ -f "$crate_dir/Cargo.toml" ]] || continue
        local crate_name
        crate_name="$(awk -F'"' '/^name[[:space:]]*=/ { print $2; exit }' "$crate_dir/Cargo.toml")"
        [[ -n "$crate_name" ]] || continue
        patch_args+=(--config "patch.crates-io.${crate_name}.path=\"${crate_dir}\"")
      done
    fi

    SDKROOT="$sdk_path" \
    cargo +nightly build \
      -Z build-std=std,panic_abort \
      --manifest-path "$ROOT_DIR/Cargo.toml" \
      -p drift-core \
      --release \
      --target "$target" \
      --offline \
      "${patch_args[@]}"
  fi
}

build_target "aarch64-apple-ios" "iphoneos"
build_target "aarch64-apple-ios-sim" "iphonesimulator"

mkdir -p "$ROOT_DIR/ios/Frameworks"
rm -rf "$OUT_XCFRAMEWORK"

echo "==> Packaging $OUT_XCFRAMEWORK..."
xcodebuild -create-xcframework \
  -library "$ROOT_DIR/target/aarch64-apple-ios/release/libdrift_core.a" \
  -headers "$HEADER_DIR" \
  -library "$ROOT_DIR/target/aarch64-apple-ios-sim/release/libdrift_core.a" \
  -headers "$HEADER_DIR" \
  -output "$OUT_XCFRAMEWORK"

echo "==> Done: $OUT_XCFRAMEWORK"
