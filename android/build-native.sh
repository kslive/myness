#!/bin/sh
set -eu
cd "$(dirname "$0")"
: "${ANDROID_HOME:=$HOME/Library/Android/sdk}"
NDK=${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/27.1.12297006}
case "$(uname -s)" in
  Darwin) HOST=darwin-x86_64 ;;
  Linux) HOST=linux-x86_64 ;;
  *) echo "Use a macOS or Linux Android NDK" >&2; exit 1 ;;
esac
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK/toolchains/llvm/prebuilt/$HOST/bin/aarch64-linux-android28-clang"
# Strip machine-specific source locations, including Cargo's diagnostics strings.
# Use the encoded form to preserve spaces in the build root.
sep=$(printf '\037')
export CARGO_ENCODED_RUSTFLAGS="-Clink-arg=-Wl,-z,max-page-size=16384${sep}--remap-path-prefix=$HOME=/build${sep}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo${sep}--remap-path-prefix=$(cd .. && pwd -P)=/myness"
export CARGO_TARGET_DIR="$PWD/native/target"
cargo build --manifest-path native/Cargo.toml --lib --release --locked --target aarch64-linux-android
mkdir -p "$1/arm64-v8a"
cp "$CARGO_TARGET_DIR/aarch64-linux-android/release/libmyness_link.so" "$1/arm64-v8a/"
