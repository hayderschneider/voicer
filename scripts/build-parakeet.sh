#!/usr/bin/env bash
# Build the private Parakeet helper; never install it or modify Voicer's settings.
# Optional offline sources: TRANSCRIBE_SOURCE_DIR and SPIRV_HEADERS_SOURCE_DIR.
set -euo pipefail
cd "$(dirname "$0")/.."
parakeet_vulkan=ON
case "${1:-}" in
  '') ;;
  --cpu) parakeet_vulkan=OFF ;;
  *) echo "usage: scripts/build-parakeet.sh [--cpu]" >&2; exit 2 ;;
esac
parakeet_root="$PWD/target/parakeet-native"
mkdir -p "$parakeet_root/sources" "$PWD/target/release"
transcribe_pin=adfc50210a3f026a655a3e19937d90ef2bf0728c
spirv_pin=50184103b19027f5c7080060712d6a9470cf59ee

source_at_pin() {
  local path=$1 url=$2 pin=$3
  if [ ! -d "$path/.git" ]; then
    git init --quiet "$path"
    git -C "$path" remote add origin "$url"
  fi
  if [ "$(git -C "$path" rev-parse HEAD 2>/dev/null || true)" != "$pin" ]; then
    git -C "$path" fetch --depth 1 origin "$pin"
    git -C "$path" checkout --quiet --detach FETCH_HEAD
  fi
}

if [ -z "${TRANSCRIBE_SOURCE_DIR:-}" ]; then
  TRANSCRIBE_SOURCE_DIR="$parakeet_root/sources/transcribe.cpp"
  source_at_pin "$TRANSCRIBE_SOURCE_DIR" https://github.com/handy-computer/transcribe.cpp.git "$transcribe_pin"
fi
if [ "$(git -C "$TRANSCRIBE_SOURCE_DIR" rev-parse HEAD)" != "$transcribe_pin" ]; then
  echo "transcribe.cpp must be pinned to $transcribe_pin" >&2; exit 1
fi
git -C "$TRANSCRIBE_SOURCE_DIR" diff --exit-code --quiet
git -C "$TRANSCRIBE_SOURCE_DIR" diff --cached --exit-code --quiet
TRANSCRIBE_SOURCE_DIR=$(cd "$TRANSCRIBE_SOURCE_DIR" && pwd)

if [ "$parakeet_vulkan" = ON ]; then
  if [ -z "${SPIRV_HEADERS_SOURCE_DIR:-}" ]; then
    SPIRV_HEADERS_SOURCE_DIR="$parakeet_root/sources/SPIRV-Headers"
    source_at_pin "$SPIRV_HEADERS_SOURCE_DIR" https://github.com/KhronosGroup/SPIRV-Headers.git "$spirv_pin"
  fi
  if [ "$(git -C "$SPIRV_HEADERS_SOURCE_DIR" rev-parse HEAD)" != "$spirv_pin" ]; then
    echo "SPIRV-Headers must be pinned to $spirv_pin" >&2; exit 1
  fi
  cmake -S "$SPIRV_HEADERS_SOURCE_DIR" -B "$parakeet_root/spirv" \
    -DCMAKE_INSTALL_PREFIX="$parakeet_root/deps" -DSPIRV_HEADERS_ENABLE_TESTS=OFF \
    -DSPIRV_HEADERS_ENABLE_EXAMPLES=OFF
  cmake --install "$parakeet_root/spirv"
fi
cmake -S native/parakeet -B "$parakeet_root/build" -DCMAKE_BUILD_TYPE=Release \
  -DTRANSCRIBE_SOURCE_DIR="$TRANSCRIBE_SOURCE_DIR" -DTRANSCRIBE_VULKAN="$parakeet_vulkan" \
  -DGGML_NATIVE=ON -DCMAKE_PREFIX_PATH="$parakeet_root/deps" \
  -DCMAKE_RUNTIME_OUTPUT_DIRECTORY="$PWD/target/release"
# ggml requires this for SPIRV headers in a non-system prefix.
CPLUS_INCLUDE_PATH="$parakeet_root/deps/include${CPLUS_INCLUDE_PATH:+:$CPLUS_INCLUDE_PATH}" \
  cmake --build "$parakeet_root/build" --target voicer-parakeet -j "${VOICER_BUILD_JOBS:-6}"
echo "Built target/release/voicer-parakeet"
