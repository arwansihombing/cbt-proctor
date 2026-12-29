#!/usr/bin/env bash
set -euo pipefail

BUILD_TYPE="${1:-debug}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUST_DIR="$REPO_ROOT/rust-core"
ANDROID_DIR="$REPO_ROOT/android"
JNILIBS_DIR="$ANDROID_DIR/app/src/main/jniLibs"

echo "=== 1. Pastikan target Android Rust terpasang ==="
rustup target add aarch64-linux-android armv7-linux-androideabi

echo "=== 2. Pastikan cargo-ndk terpasang ==="
if ! command -v cargo-ndk >/dev/null 2>&1; then
  cargo install cargo-ndk
fi

echo "=== 3. Compile Rust cdylib (arm64-v8a & armeabi-v7a) ==="
mkdir -p "$JNILIBS_DIR"
(
  cd "$RUST_DIR"
  cargo ndk -t arm64-v8a -t armeabi-v7a -o "$JNILIBS_DIR" build --release
)

echo "=== 4. Build Android APK ($BUILD_TYPE) ==="
TASK="assembleDebug"
if [[ "$BUILD_TYPE" == "release" ]]; then
  TASK="assembleRelease"
fi

(
  cd "$ANDROID_DIR"
  if [[ -x "./gradlew" ]]; then
    ./gradlew "$TASK"
  else
    gradle "$TASK"
  fi
)

echo "=== SELESAI! Cek APK di: $ANDROID_DIR/app/build/outputs/apk/$BUILD_TYPE ==="
