# Recognition latency benchmarks

Compare Whisper and Parakeet on synthetic English and German speech. Offline mode measures recognition of complete clips. Replay mode feeds audio over time to compare update intervals and detect revisions to earlier text. Replay is an experiment, not a simulation of GNOME paste latency or a guarantee of accuracy on real speech.

## Requirements

Python 3.11+ (standard library only), eSpeak NG, GCC, CMake, Ninja,
Vulkan headers/loader/driver and `glslc`. GPU runs require actual `/dev/dri` access.
The GPU workers reject missing Vulkan acceleration instead of silently using CPU.
No system install is performed. Model downloads total about 3.7 GB and are verified
by size and SHA-256 before atomic rename. The installed Q5 and Silero files are read
only. `fetch.py` resolves and records the Parakeet repository revision and file hash.

Build voicer with Vulkan first. The `--current` argument below is the Cargo whisper-rs-sys output directory containing `include/` and `lib64/`. Adjust `--installed-models` if your models are stored elsewhere.

Source pins:

- whisper.cpp `d1be6fde11ac6e0407606b4e42fe72d34add8037` (v1.9.5)
- transcribe.cpp `adfc50210a3f026a655a3e19937d90ef2bf0728c` (0.4.2)
- SPIRV-Headers `50184103b19027f5c7080060712d6a9470cf59ee`

Clone these repositories to `$BENCH_SOURCES/{whisper.cpp,transcribe.cpp,SPIRV-Headers}`
and check out the pins above. Then, from the Voicer repository root:

```bash
export BENCH_SOURCES=/path/to/benchmark-sources
export BENCH_BUILD="$PWD/target/latency-benchmark"
bash benchmarks/2026-11-19-latency/build-native.sh
python3 benchmarks/2026-11-19-latency/fetch.py "$BENCH_BUILD/models"
python3 benchmarks/2026-11-19-decoding/generate.py "$BENCH_BUILD/corpus"
python3 benchmarks/2026-11-19-latency/build-workers.py \
  --current /path/to/existing/whisper-rs-sys/out \
  --whisper-source "$BENCH_SOURCES/whisper.cpp" \
  --whisper-build "$BENCH_BUILD/whisper-build" \
  --transcribe-source "$BENCH_SOURCES/transcribe.cpp" \
  --transcribe-build "$BENCH_BUILD/transcribe-build" \
  --installed-models "$HOME/.local/share/voicer/models" \
  --models "$BENCH_BUILD/models" --corpus "$BENCH_BUILD/corpus" \
  --output "$BENCH_BUILD"
python3 benchmarks/2026-11-19-latency/benchmark.py "$BENCH_BUILD/config.json" \
  --mode offline --repeats 4 \
  --engines whisper-current-q5 whisper-new-q5 whisper-current-q8 \
    whisper-current-f16 whisper-current-small parakeet-vulkan-q8 parakeet-cpu-q8 \
  --output "$BENCH_BUILD/offline"
python3 benchmarks/2026-11-19-latency/report.py "$BENCH_BUILD/offline"
python3 benchmarks/2026-11-19-latency/benchmark.py "$BENCH_BUILD/config.json" \
  --mode offline --engines whisper-current-q5 whisper-new-q5 whisper-current-q8 \
  --repeats 2 --output "$BENCH_BUILD/confirmation"
python3 benchmarks/2026-11-19-latency/generate-replay.py \
  "$BENCH_BUILD/replay-corpus" "$BENCH_BUILD/config.json"
python3 benchmarks/2026-11-19-latency/benchmark.py "$BENCH_BUILD/replay-corpus/config.json" \
  --mode replay --engines whisper-current-q5 parakeet-vulkan-q8 \
  --cadences 1.5 3 --output "$BENCH_BUILD/replay"
python3 benchmarks/2026-11-19-latency/replay-report.py "$BENCH_BUILD/replay"
python3 benchmarks/2026-11-19-latency/benchmark.py "$BENCH_BUILD/config.json" \
  --mode replay --engines whisper-current-q5 parakeet-vulkan-q8 \
  --clips en-noisy de-noisy --cadences 1.5 --output "$BENCH_BUILD/replay-noisy"
python3 -m unittest discover -s benchmarks/2026-11-19-latency -p 'test_*.py'
```

Keep generated audio, transcripts, logs and configuration files under the ignored `target/` directory. They can contain local paths and machine details. Use a fresh build directory to preserve previous runs.

For tests without downloads or GPU access, run just the final unit test command. See the [development guide](../../docs/development.md) to test the Rust worker with synthetic audio.
