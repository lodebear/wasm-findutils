#!/usr/bin/env bash
# Build find and xargs as WASI Preview 2 components for the Lodebear sandbox.
# See WASI-BUILD.md for the toolchain and the runtime contract.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
: "${WASI_SDK_PATH:?Set WASI_SDK_PATH to wasi-sdk 35}"
TARGET=wasm32-wasip2
BUILD_DIR="${FINDUTILS_BUILD_DIR:-$ROOT/build-wasip2}"
CARGO_CACHE="${CARGO_HOME:-$HOME/.cargo}"
RUSTUP_ROOT="${RUSTUP_HOME:-$HOME/.rustup}"

if [[ ! -x "$WASI_SDK_PATH/bin/clang" ]]; then
  echo "No clang in $WASI_SDK_PATH/bin." >&2
  exit 1
fi
if [[ ! -d "$(rustc --print sysroot)/lib/rustlib/$TARGET" ]]; then
  echo "The Rust toolchain has no $TARGET target. Run: rustup target add $TARGET" >&2
  exit 1
fi

mkdir -p "$BUILD_DIR"
BUILD_DIR="$(cd "$BUILD_DIR" && pwd -P)"

# Cargo builds the Oniguruma C sources for the -regex tests with this compiler.
# Rust links its own copy of wasi-libc, so the C code only needs the headers
# of the wasi-sdk.
export CC_wasm32_wasip2="$WASI_SDK_PATH/bin/clang"
export AR_wasm32_wasip2="$WASI_SDK_PATH/bin/llvm-ar"
export CFLAGS_wasm32_wasip2="${CFLAGS:--O2} -ffile-prefix-map=$ROOT=/src/findutils -ffile-prefix-map=$BUILD_DIR=/build -ffile-prefix-map=$CARGO_CACHE=/cargo"
unset CFLAGS

# Keep local paths out of the components.
RUSTFLAGS_LIST=(
  "--remap-path-prefix=$ROOT=/src/findutils"
  "--remap-path-prefix=$BUILD_DIR=/build"
  "--remap-path-prefix=$CARGO_CACHE=/cargo"
  "--remap-path-prefix=$RUSTUP_ROOT=/rustup"
)
CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; printf '%s' "${RUSTFLAGS_LIST[*]}")"
export CARGO_ENCODED_RUSTFLAGS

cd "$ROOT"
CARGO_TARGET_DIR="$BUILD_DIR" cargo build --locked --release --target "$TARGET" \
  -j "${JOBS:-8}" --bin find --bin xargs

for program in find xargs; do
  component="$BUILD_DIR/$program.wasm"
  cp -f "$BUILD_DIR/$TARGET/release/$program.wasm" "$component"
  # An older Rust toolchain links a C library that can only report success or
  # failure. xargs then loses the statuses 123 to 127.
  if ! grep -q 'exit-with-code' "$component"; then
    echo "$component cannot return a numeric exit status. Use a newer Rust toolchain." >&2
    exit 1
  fi
  echo "Built $TARGET $program component: $component"
done
