#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
HARMONY_DIR="$ROOT_DIR/harmony"
DEVECO_HOME="${DEVECO_HOME:-/Applications/DevEco-Studio.app}"
NDK_DIR="${OHOS_NDK_HOME:-$DEVECO_HOME/Contents/sdk/default/openharmony/native}"
LLVM_BIN="$NDK_DIR/llvm/bin"
HVIGORW="$DEVECO_HOME/Contents/tools/hvigor/bin/hvigorw"
OHPM="$DEVECO_HOME/Contents/tools/ohpm/bin/ohpm"
DEVECO_NODE_BIN="$DEVECO_HOME/Contents/tools/node/bin"
export DEVECO_SDK_HOME="${DEVECO_SDK_HOME:-$DEVECO_HOME/Contents/sdk}"
export JAVA_HOME="${JAVA_HOME:-$DEVECO_HOME/Contents/jbr/Contents/Home}"
BUILD_MODE="${1:-release}"

export PATH="$HOME/.cargo/bin:$JAVA_HOME/bin:$DEVECO_NODE_BIN:$PATH"

if [[ ! -x "$LLVM_BIN/aarch64-unknown-linux-ohos-clang" ]]; then
  echo "Error: HarmonyOS NDK clang not found at $LLVM_BIN" >&2
  echo "Set DEVECO_HOME or OHOS_NDK_HOME to your DevEco Studio / OpenHarmony API 26 SDK." >&2
  exit 1
fi

echo "==> [1/4] Building BiliFM Web UI (dist/)"
cd "$ROOT_DIR"
npm run build

echo "==> [2/4] Cross-compiling Rust N-API server (aarch64-unknown-linux-ohos)"
export CC_aarch64_unknown_linux_ohos="$LLVM_BIN/aarch64-unknown-linux-ohos-clang"
export CXX_aarch64_unknown_linux_ohos="$LLVM_BIN/aarch64-unknown-linux-ohos-clang++"
export AR_aarch64_unknown_linux_ohos="$LLVM_BIN/llvm-ar"
export RANLIB_aarch64_unknown_linux_ohos="$LLVM_BIN/llvm-ranlib"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER="$LLVM_BIN/aarch64-unknown-linux-ohos-clang"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_AR="$LLVM_BIN/llvm-ar"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_RUSTFLAGS="-C link-arg=-Wl,-soname,libbilifm_ohos.so"

cargo build \
  --manifest-path "$HARMONY_DIR/native-rust/Cargo.toml" \
  --target aarch64-unknown-linux-ohos \
  --release

echo "==> [3/4] Installing stripped libbilifm_ohos.so into entry/libs/arm64-v8a/"
mkdir -p "$HARMONY_DIR/entry/libs/arm64-v8a"
cp "$HARMONY_DIR/native-rust/target/aarch64-unknown-linux-ohos/release/libbilifm_ohos.so" \
   "$HARMONY_DIR/entry/libs/arm64-v8a/libbilifm_ohos.so"
"$LLVM_BIN/llvm-strip" --strip-unneeded "$HARMONY_DIR/entry/libs/arm64-v8a/libbilifm_ohos.so"

echo "==> [4/4] Building HarmonyOS API 26 HAP ($BUILD_MODE)"
cd "$HARMONY_DIR"
"$OHPM" install --all
"$HVIGORW" assembleHap \
  -p product=default \
  -p buildMode="$BUILD_MODE" \
  --no-daemon

HAP_OUT="$HARMONY_DIR/entry/build/default/outputs/default/entry-default-unsigned.hap"
if [[ -f "$HAP_OUT" ]]; then
  ls -lh "$HAP_OUT"
  echo "Build succeeded: $HAP_OUT"
fi
