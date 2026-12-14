#!/usr/bin/env bash
# Offline benchmark only. Never installs or modifies Voicer or its settings.
set -euo pipefail
benchmark_source=$(cd "$(dirname "$0")" && pwd)
: "${WHISPER_SOURCE:?Set WHISPER_SOURCE to the whisper.cpp directory bundled with whisper-rs-sys}"
: "${WHISPER_LIB:?Set WHISPER_LIB to the Vulkan library directory containing libwhisper.a and libggml-vulkan.a}"
benchmark_out="${BENCH_OUT:-/tmp/voicer-decoding-benchmark}"
benchmark_model="${MODEL:-${XDG_DATA_HOME:-$HOME/.local/share}/voicer/models/ggml-large-v3-turbo-q5_0.bin}"
benchmark_vad="${VAD_MODEL:-${XDG_DATA_HOME:-$HOME/.local/share}/voicer/models/ggml-silero-v5.1.2.bin}"
mkdir -p "$benchmark_out"
python3 "$benchmark_source/generate.py" "$benchmark_out/corpus"
g++ -O3 -std=c++17 "$benchmark_source/bench.cpp" \
    -I "$WHISPER_SOURCE/include" -I "$WHISPER_SOURCE/ggml/include" -L "$WHISPER_LIB" \
    -Wl,--start-group -lwhisper -lggml -lggml-cpu -lggml-vulkan -lggml-base -Wl,--end-group \
    -lvulkan -lgomp -ldl -pthread -o "$benchmark_out/bench"
"$benchmark_out/bench" "$benchmark_model" "$benchmark_vad" "$benchmark_out/corpus/manifest.tsv" 4 \
    "$benchmark_out/results.tsv" > "$benchmark_out/progress.log" 2> "$benchmark_out/profile.log"
python3 "$benchmark_source/analyze.py" "$benchmark_out" "$benchmark_out/analysis"
echo "Raw results, timings, synthetic audio and analysis: $benchmark_out"
