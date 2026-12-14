#!/usr/bin/env bash
# Build downloaded sources in isolation. No installation into the app or system.
set -euo pipefail
: "${BENCH_SOURCES:?Directory containing whisper.cpp, transcribe.cpp and SPIRV-Headers}"
: "${BENCH_BUILD:?Benchmark build directory}"
mkdir -p "$BENCH_BUILD"
benchmark_build=$(cd "$BENCH_BUILD" && pwd)
cmake -S "$BENCH_SOURCES/SPIRV-Headers" -B "$benchmark_build/spirv-build" \
    -DCMAKE_INSTALL_PREFIX="$benchmark_build/deps" \
    -DSPIRV_HEADERS_ENABLE_TESTS=OFF -DSPIRV_HEADERS_ENABLE_EXAMPLES=OFF
cmake --install "$benchmark_build/spirv-build"
cmake -S "$BENCH_SOURCES/transcribe.cpp" -B "$benchmark_build/transcribe-build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DTRANSCRIBE_VULKAN=ON -DTRANSCRIBE_BUILD_TESTS=OFF \
    -DTRANSCRIBE_USE_SYSTEM_BLAS=OFF -DGGML_NATIVE=ON -DCMAKE_PREFIX_PATH="$benchmark_build/deps"
# ggml finds SPIRV-Headers' CMake package but does not add its non-system include
# directory to every Vulkan compilation unit. Supply it without patching upstream.
CPLUS_INCLUDE_PATH="$benchmark_build/deps/include${CPLUS_INCLUDE_PATH:+:$CPLUS_INCLUDE_PATH}" \
    cmake --build "$benchmark_build/transcribe-build" --target transcribe-cli -j 6
cmake -S "$BENCH_SOURCES/whisper.cpp" -B "$benchmark_build/whisper-build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DGGML_VULKAN=ON -DGGML_NATIVE=ON -DBUILD_SHARED_LIBS=OFF \
    -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_EXAMPLES=OFF -DCMAKE_PREFIX_PATH="$benchmark_build/deps"
CPLUS_INCLUDE_PATH="$benchmark_build/deps/include${CPLUS_INCLUDE_PATH:+:$CPLUS_INCLUDE_PATH}" \
    cmake --build "$benchmark_build/whisper-build" --target whisper -j 4
