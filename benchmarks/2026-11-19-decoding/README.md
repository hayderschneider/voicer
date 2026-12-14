# Whisper decoding benchmark

Compare Whisper decoder settings on the same synthetic English and German clips, including short commands, long passages and noisy speech. The harness measures native recognition, not microphone capture or delivery to an application. Synthetic speech is useful for comparisons, not for estimating accuracy on a particular voice.

## Run

Install Python 3, eSpeak NG, GCC and the Vulkan development tools. Build voicer with Vulkan enabled and download the default Whisper Large v3 Turbo Q5 and Silero VAD models. The harness requires an accessible Vulkan GPU.

From the repository root, point `WHISPER_SOURCE` at the bundled whisper.cpp source tree and `WHISPER_LIB` at the static libraries in the matching Cargo build. The library directory must contain `libwhisper.a`, `libggml.a`, `libggml-base.a`, `libggml-cpu.a` and `libggml-vulkan.a`.

```bash
WHISPER_SOURCE=/path/to/whisper-rs-sys/whisper.cpp \
WHISPER_LIB=/path/to/whisper-rs-sys-build/out/lib64 \
BENCH_OUT="$PWD/target/decoding-benchmark" \
bash benchmarks/2026-11-19-decoding/run.sh
```

Set `MODEL` or `VAD_MODEL` to override the installed model paths. Use a separate output directory for each run. The [runner](run.sh) generates the [corpus](generate.py), compiles the [harness](bench.cpp) and writes timings, logs and [analysis](analyze.py) under `BENCH_OUT`. Keep generated files local: logs can contain absolute paths and hardware details.
