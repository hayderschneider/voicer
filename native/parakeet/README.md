# Parakeet helper

`voicer-parakeet MODEL cpu|vulkan THREADS` is a private child of Voicer, not a network
service. Only the selected recognition engine stays loaded. It uses transcribe.cpp
at `adfc50210a3f026a655a3e19937d90ef2bf0728c` (0.4.2); the model must be Parakeet TDT
0.6B v3. Its separate process prevents symbol collisions between transcribe.cpp's
ggml build and whisper-rs' bundled ggml. No Rust dependencies are added.

Build with `bash scripts/build-parakeet.sh` (or `--cpu`). The script pins its sources,
builds in `target/parakeet-native` and writes `target/release/voicer-parakeet`. Setup
installs that binary beside `voicer`; a plain Cargo build remains Whisper-capable
without fetching or compiling Parakeet. A missing helper produces an actionable
load error and preserves the previous loaded engine.

## Protocol v1

All integers and PCM samples are little endian. No files or shell commands carry
audio or text. Stdout is protocol-only; library logging is disabled.

- Ready: four bytes `VPK1`, then one byte for the actual backend (`0` CPU, `1` Vulkan).
  This is emitted after model loading and a one-second silence warmup. The parent
  rejects a version mismatch or a device different from the requested one.
- Request: `u64 request_id`, `u32 sample_count`, then that many `f32` mono 16 kHz samples.
  IDs start at one. Sample count is bounded by one hour, matching Voicer's schema cap.
  The parent replaces non-finite samples with silence.
- Response: `u64 request_id`, `u8 status`, `u32 text_bytes`, `u32 language_bytes`, then
  the two UTF-8 strings. Status zero means success. Text is bounded to 1 MiB and the
  language to 64 bytes; mismatched IDs, malformed frames and UTF-8 fail the request.

A dedicated I/O thread handles potentially blocking pipe writes. The recognition
worker polls cancellation every 25 ms, including when the child stopped reading.
On error/cancel/timeout the child is killed and reaped and its I/O thread joined.
The next request starts the same selected model/device again; late responses never
cross process instances. Audio retained for retry belongs to the existing Rust
worker, not the helper. Model startup has a 180-second deadline; recognition has
an audio-length-based deadline capped at ten minutes.

## Verification

`cargo test --release` covers protocol bounds/UTF-8, a crashed child, a stale response,
cancellation while pipe writes are blocked, model routing and settings persistence.
The child-process mocks use Python 3, without microphone, GPU or model access.

The ignored native test uses the actual built helper and synthetic 16 kHz PCM WAVs:

```bash
VOICER_PARAKEET_MODEL=/path/to/parakeet-tdt-0.6b-v3-Q8_0.gguf \
VOICER_CLIPS=/path/to/replay-corpus VOICER_TEST_GPU=1 \
cargo test --release native_helper_transcribes -- --ignored
```

Use the corpus from `benchmarks/2026-11-19-latency/generate-replay.py`. Omit
`VOICER_TEST_GPU=1` to check CPU execution. The test recognizes English and German
through one process, interrupts recognition, and verifies restart/recovery afterward.

Sources/attribution: [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp)
and its ggml dependency are MIT licensed; NVIDIA's
[Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) model is
CC-BY-4.0. We use the Q8 conversion at Hugging Face revision
`d8d8c32cb2017c57e5307767343e97870f8a7f53`, pinned by SHA-256 in `src/models.rs`.
