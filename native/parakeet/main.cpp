// Private, versioned pipe protocol. Audio and text stay in memory; no files or
// sockets.
#include "transcribe.h"
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <stdexcept>
#include <string>
#include <vector>

static constexpr uint32_t max_samples = 16000 * 3600;
static constexpr uint32_t max_text = 1024 * 1024;

static void check(transcribe_status status) {
  if (status != TRANSCRIBE_OK)
    throw std::runtime_error("recognition failed");
}
static uint64_t read_le(size_t bytes) {
  uint64_t value = 0;
  for (size_t i = 0; i < bytes; ++i) {
    int c = std::cin.get();
    if (c == EOF)
      throw std::runtime_error("truncated request");
    value |= uint64_t(uint8_t(c)) << (8 * i);
  }
  return value;
}
static void write_le(uint64_t value, size_t bytes) {
  for (size_t i = 0; i < bytes; ++i)
    std::cout.put(char(value >> (8 * i)));
}
static void reply(uint64_t id, uint8_t status, const std::string &text,
                  const std::string &language) {
  if (text.size() > max_text || language.size() > 64)
    throw std::runtime_error("response too large");
  write_le(id, 8);
  write_le(status, 1);
  write_le(text.size(), 4);
  write_le(language.size(), 4);
  std::cout.write(text.data(), text.size());
  std::cout.write(language.data(), language.size());
  std::cout.flush();
  if (!std::cout)
    throw std::runtime_error("response pipe closed");
}

int main(int argc, char **argv) {
  std::ios::sync_with_stdio(false);
  std::cin.tie(nullptr);
  transcribe_model *model = nullptr;
  transcribe_session *session = nullptr;
  try {
    if (argc != 4 ||
        (std::string(argv[2]) != "cpu" && std::string(argv[2]) != "vulkan"))
      throw std::runtime_error("voicer-parakeet MODEL cpu|vulkan THREADS");
    int threads = std::stoi(argv[3]);
    if (threads < 1 || threads > 64)
      throw std::runtime_error("invalid thread count");
    // Suppress library logs too: they can include recognized text or prompts.
    transcribe_log_set(nullptr, nullptr);
    check(transcribe_init_backends_default());
    transcribe_model_load_params lp;
    transcribe_model_load_params_init(&lp);
    bool gpu = std::string(argv[2]) == "vulkan";
    lp.backend = gpu ? TRANSCRIBE_BACKEND_VULKAN : TRANSCRIBE_BACKEND_CPU;
    check(transcribe_model_load_file(argv[1], &lp, &model));
    if (std::string(transcribe_model_arch_string(model)) != "parakeet" ||
        std::string(transcribe_model_variant_string(model)) != "tdt-0.6b-v3")
      throw std::runtime_error("expected Parakeet TDT 0.6B v3");
    std::string actual = transcribe_model_backend(model);
    std::transform(actual.begin(), actual.end(), actual.begin(),
                   [](unsigned char c) {
                     return c >= 'A' && c <= 'Z' ? c + ('a' - 'A') : c;
                   });
    bool actual_gpu = actual.rfind("vulkan", 0) == 0;
    if (gpu != actual_gpu || (!gpu && actual != "cpu"))
      throw std::runtime_error("requested backend unavailable");
    transcribe_session_params sp;
    transcribe_session_params_init(&sp);
    sp.n_threads = threads;
    check(transcribe_session_init(model, &sp, &session));
    transcribe_run_params rp;
    transcribe_run_params_init(&rp);
    rp.timestamps = TRANSCRIBE_TIMESTAMPS_NONE;
    // Compile pipelines before reporting ready. No language hints/prompts:
    // unsupported.
    std::vector<float> warm(16000, 0.0f);
    check(transcribe_run(session, warm.data(), warm.size(), &rp));
    std::cout.write("VPK1", 4);
    write_le(actual_gpu, 1);
    std::cout.flush();
    while (std::cin.peek() != EOF) {
      uint64_t id = read_le(8);
      uint32_t count = uint32_t(read_le(4));
      if (!id || !count || count > max_samples)
        throw std::runtime_error("invalid audio length");
      std::vector<float> audio(count);
      std::cin.read(reinterpret_cast<char *>(audio.data()),
                    size_t(count) * sizeof(float));
      if (!std::cin)
        throw std::runtime_error("truncated audio");
      uint16_t endian = 1;
      if (*reinterpret_cast<char *>(&endian) != 1) {
        for (auto &sample : audio) {
          uint32_t bits;
          std::memcpy(&bits, &sample, sizeof(bits));
          bits = (bits >> 24) | ((bits >> 8) & 0xff00) |
                 ((bits << 8) & 0xff0000) | (bits << 24);
          std::memcpy(&sample, &bits, sizeof(sample));
        }
      }
      auto status = transcribe_run(session, audio.data(), audio.size(), &rp);
      if (status != TRANSCRIBE_OK) {
        reply(id, 1, "", "");
        continue;
      }
      const char *lang = transcribe_detected_language(session);
      reply(id, 0, transcribe_full_text(session), lang ? lang : "");
    }
    transcribe_session_free(session);
    transcribe_model_free(model);
    return 0;
  } catch (const std::exception &) {
    // Do not print library errors or transcript fragments into the journal.
    std::cerr << "Parakeet helper stopped: initialization, protocol or "
                 "recognition failure.\n";
    transcribe_session_free(session);
    transcribe_model_free(model);
    return 1;
  }
}
